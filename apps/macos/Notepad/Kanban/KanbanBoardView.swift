import AppKit
import SwiftUI

private struct KanbanCardTarget: Identifiable, Equatable {
    let id = UUID()
    let column: Int
    let index: Int
}

private struct KanbanColumnDeletion: Identifiable {
    let id = UUID()
    let index: Int
    let title: String
    let cardCount: Int
}

/// 卡片 Markdown 文字與連結顯示輔助
private enum KanbanCardMarkdown {
    static func attributedString(from markdown: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        guard var attributed = try? AttributedString(markdown: markdown, options: options) else {
            return AttributedString(markdown)
        }

        // SwiftUI Text 的 OpenURLAction 對無 scheme 的相對路徑 URL 較不可靠，
        // 先轉成 vault:// 讓點擊事件一律穩定進入 OpenURLAction，再交由 core.resolveNoteLink 解析。
        var rewrites: [(Range<AttributedString.Index>, URL)] = []
        for run in attributed.runs {
            guard let url = run.link, url.scheme == nil else { continue }
            let raw = url.absoluteString
            if let vaultURL = URL(string: "vault://\(raw)") {
                rewrites.append((run.range, vaultURL))
            }
        }
        for (range, vaultURL) in rewrites {
            attributed[range].link = vaultURL
        }
        return attributed
    }

    static func displayLabel(for href: String) -> String {
        var display = href
        let vaultPrefix = "vault://"
        if display.count > vaultPrefix.count,
           display.prefix(vaultPrefix.count).caseInsensitiveCompare(vaultPrefix) == .orderedSame
        {
            display = String(display.dropFirst(vaultPrefix.count))
        }
        if let decoded = display.removingPercentEncoding, !decoded.isEmpty {
            display = decoded
        }
        return display
    }
}

/// 看板檢視：從 `EditorController.text` 即時解析欄位與卡片，所有變更皆經由純函式與 `EditorController` 套用
struct KanbanBoardView: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.undoManager) private var undoManager

    let tabID: String
    let noteID: String
    @ObservedObject var controller: EditorController

    @State private var editingCard: KanbanCardTarget?
    @State private var editingColumnIndex: Int?
    @State private var linkedNoteTarget: KanbanCardTarget?
    @State private var pendingColumnDeletion: KanbanColumnDeletion?

    var body: some View {
        Group {
            if let board = kanbanParse(text: controller.text) {
                boardContent(board)
            } else {
                ContentUnavailableView {
                    Label("此筆記目前不是看板格式", systemImage: "rectangle.split.3x1")
                } description: {
                    Text("請在 front matter 中保留「kanban: true」，或切換至 Markdown 編輯模式檢視原文。")
                } actions: {
                    Button("切換至編輯") {
                        appState.updateTabMode(id: tabID, mode: .edit)
                    }
                    .buttonStyle(.borderedProminent)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Color(nsColor: .textBackgroundColor))
        .onDisappear {
            undoManager?.removeAllActions(withTarget: controller)
        }
        .sheet(item: $linkedNoteTarget) { target in
            KanbanLinkedNoteSheet { title in
                createLinkedNoteAndAttach(title: title, target: target)
            }
        }
        .alert(
            "刪除欄位「\(pendingColumnDeletion?.title ?? "")」？",
            isPresented: Binding(
                get: { pendingColumnDeletion != nil },
                set: { if !$0 { pendingColumnDeletion = nil } }
            ),
            presenting: pendingColumnDeletion
        ) { deletion in
            Button("取消", role: .cancel) {
                pendingColumnDeletion = nil
            }
            Button("刪除", role: .destructive) {
                pendingColumnDeletion = nil
                deleteColumn(at: deletion.index)
            }
        } message: { deletion in
            Text("此欄位內共有 \(deletion.cardCount) 張卡片，將會一併刪除（可使用 ⌘Z 復原）。")
        }
    }

    private func boardContent(_ board: KanbanBoard) -> some View {
        ScrollView(.horizontal) {
            HStack(alignment: .top, spacing: 14) {
                ForEach(Array(board.columns.enumerated()), id: \.offset) { colIndex, column in
                    KanbanColumnView(
                        columnIndex: colIndex,
                        columnCount: board.columns.count,
                        column: column,
                        isRenaming: editingColumnIndex == colIndex,
                        editingCardIndex: editingCard?.column == colIndex ? editingCard?.index : nil,
                        onBeginRename: {
                            editingCard = nil
                            editingColumnIndex = colIndex
                        },
                        onCommitRename: { newTitle in
                            editingColumnIndex = nil
                            renameColumn(at: colIndex, to: newTitle)
                        },
                        onCancelRename: {
                            if editingColumnIndex == colIndex {
                                editingColumnIndex = nil
                            }
                        },
                        onMoveColumn: { from, to in
                            editingColumnIndex = nil
                            editingCard = nil
                            moveColumn(from: from, to: to)
                        },
                        onRequestDeleteColumn: {
                            editingColumnIndex = nil
                            editingCard = nil
                            if column.cards.isEmpty {
                                deleteColumn(at: colIndex)
                            } else {
                                pendingColumnDeletion = KanbanColumnDeletion(
                                    index: colIndex,
                                    title: column.title,
                                    cardCount: column.cards.count
                                )
                            }
                        },
                        onAddCard: { cardText in
                            addCard(to: colIndex, text: cardText)
                        },
                        onToggleCardDone: { cardIndex, done in
                            setCardDone(column: colIndex, index: cardIndex, done: done)
                        },
                        onBeginEditCard: { cardIndex in
                            editingColumnIndex = nil
                            editingCard = KanbanCardTarget(column: colIndex, index: cardIndex)
                        },
                        onCommitEditCard: { cardIndex, newText in
                            editingCard = nil
                            editCard(column: colIndex, index: cardIndex, text: newText)
                        },
                        onCancelEditCard: { cardIndex in
                            if editingCard?.column == colIndex && editingCard?.index == cardIndex {
                                editingCard = nil
                            }
                        },
                        onDeleteCard: { cardIndex in
                            editingCard = nil
                            deleteCard(column: colIndex, index: cardIndex)
                        },
                        onAddLinkedNote: { cardIndex in
                            editingCard = nil
                            linkedNoteTarget = KanbanCardTarget(column: colIndex, index: cardIndex)
                        },
                        onOpenLink: { href in
                            appState.openNoteLink(href: href, allowExternalHTTP: true)
                        },
                        onDropCard: { source, rawSlot in
                            editingCard = nil
                            editingColumnIndex = nil
                            moveCard(from: source, toColumn: colIndex, rawSlot: rawSlot)
                        },
                        onDropSidebarNote: { droppedNoteID in
                            addNoteLinkCard(noteID: droppedNoteID, toColumn: colIndex)
                        }
                    )
                }

                KanbanAddColumnView { title in
                    addColumn(title: title)
                }
            }
            .padding(16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Kanban Mutations

    private func applyKanbanMutation(actionName: String, _ transform: (String) throws -> String) {
        guard controller.isLoaded else { return }
        do {
            let updatedText = try transform(controller.text)
            controller.replaceFullText(updatedText, undoManager: undoManager, actionName: actionName)
        } catch {
            appState.presentError(error)
        }
    }

    private func addCard(to columnIndex: Int, text rawText: String) {
        let sanitized = sanitizeSingleLine(rawText)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "新增卡片") { current in
            try kanbanAddCard(
                text: current,
                column: UInt32(clamping: columnIndex),
                cardText: sanitized
            )
        }
    }

    private func editCard(column columnIndex: Int, index cardIndex: Int, text rawText: String) {
        let sanitized = sanitizeSingleLine(rawText)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "編輯卡片") { current in
            try kanbanEditCard(
                text: current,
                column: UInt32(clamping: columnIndex),
                index: UInt32(clamping: cardIndex),
                cardText: sanitized
            )
        }
    }

    private func deleteCard(column columnIndex: Int, index cardIndex: Int) {
        applyKanbanMutation(actionName: "刪除卡片") { current in
            try kanbanDeleteCard(
                text: current,
                column: UInt32(clamping: columnIndex),
                index: UInt32(clamping: cardIndex)
            )
        }
    }

    private func setCardDone(column columnIndex: Int, index cardIndex: Int, done: Bool) {
        applyKanbanMutation(actionName: done ? "標記卡片完成" : "取消卡片完成") { current in
            try kanbanSetCardDone(
                text: current,
                column: UInt32(clamping: columnIndex),
                index: UInt32(clamping: cardIndex),
                done: done
            )
        }
    }

    private func moveCard(
        from source: DragPayload.CardLocation,
        toColumn targetColumn: Int,
        rawSlot: Int
    ) {
        let targetIndex: Int
        if source.column == targetColumn {
            if rawSlot == source.index || rawSlot == source.index + 1 {
                return
            }
            targetIndex = rawSlot > source.index ? rawSlot - 1 : rawSlot
        } else {
            targetIndex = rawSlot
        }

        let autoDone = appState.kanbanAutoDone
        applyKanbanMutation(actionName: "移動卡片") { current in
            try kanbanMoveCard(
                text: current,
                fromColumn: UInt32(clamping: source.column),
                fromIndex: UInt32(clamping: source.index),
                toColumn: UInt32(clamping: targetColumn),
                toIndex: UInt32(clamping: targetIndex),
                autoDone: autoDone
            )
        }
    }

    private func addColumn(title rawTitle: String) {
        let sanitized = sanitizeSingleLine(rawTitle)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "新增欄位") { current in
            try kanbanAddColumn(text: current, title: sanitized)
        }
    }

    private func renameColumn(at columnIndex: Int, to rawTitle: String) {
        let sanitized = sanitizeSingleLine(rawTitle)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "重新命名欄位") { current in
            try kanbanRenameColumn(
                text: current,
                column: UInt32(clamping: columnIndex),
                title: sanitized
            )
        }
    }

    private func deleteColumn(at columnIndex: Int) {
        applyKanbanMutation(actionName: "刪除欄位") { current in
            try kanbanDeleteColumn(text: current, column: UInt32(clamping: columnIndex))
        }
    }

    private func moveColumn(from fromIndex: Int, to toIndex: Int) {
        guard fromIndex != toIndex, fromIndex >= 0, toIndex >= 0 else { return }
        applyKanbanMutation(actionName: "移動欄位") { current in
            try kanbanMoveColumn(
                text: current,
                from: UInt32(clamping: fromIndex),
                to: UInt32(clamping: toIndex)
            )
        }
    }

    private func addNoteLinkCard(noteID droppedNoteID: String, toColumn columnIndex: Int) {
        guard let core = appState.core else { return }
        Task {
            do {
                let link = try await Task.detached(priority: .userInitiated) {
                    try core.noteLink(noteId: droppedNoteID)
                }.value
                applyKanbanMutation(actionName: "新增筆記卡片") { current in
                    try kanbanAddCard(
                        text: current,
                        column: UInt32(clamping: columnIndex),
                        cardText: link
                    )
                }
            } catch {
                appState.presentError(error)
            }
        }
    }

    private func createLinkedNoteAndAttach(title: String, target: KanbanCardTarget) {
        let trimmed = sanitizeSingleLine(title)
        guard !trimmed.isEmpty else { return }
        let folder = appState.findNote(id: noteID)?.folder ?? ""

        Task {
            do {
                let link = try await appState.createLinkedNote(title: trimmed, in: folder)
                guard let board = kanbanParse(text: controller.text),
                      target.column >= 0,
                      target.column < board.columns.count,
                      target.index >= 0,
                      target.index < board.columns[target.column].cards.count
                else {
                    return
                }
                let currentCardText = board.columns[target.column].cards[target.index].text
                let updatedCardText = currentCardText.isEmpty ? link : "\(currentCardText) \(link)"
                applyKanbanMutation(actionName: "新增連結筆記") { current in
                    try kanbanEditCard(
                        text: current,
                        column: UInt32(clamping: target.column),
                        index: UInt32(clamping: target.index),
                        cardText: updatedCardText
                    )
                }
            } catch {
                appState.presentError(error)
            }
        }
    }

    private func sanitizeSingleLine(_ text: String) -> String {
        text
            .replacingOccurrences(of: "\r\n", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\r", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

// MARK: - Column View

private struct KanbanColumnView: View {
    let columnIndex: Int
    let columnCount: Int
    let column: KanbanColumn
    let isRenaming: Bool
    let editingCardIndex: Int?

    let onBeginRename: () -> Void
    let onCommitRename: (String) -> Void
    let onCancelRename: () -> Void
    let onMoveColumn: (Int, Int) -> Void
    let onRequestDeleteColumn: () -> Void
    let onAddCard: (String) -> Void
    let onToggleCardDone: (Int, Bool) -> Void
    let onBeginEditCard: (Int) -> Void
    let onCommitEditCard: (Int, String) -> Void
    let onCancelEditCard: (Int) -> Void
    let onDeleteCard: (Int) -> Void
    let onAddLinkedNote: (Int) -> Void
    let onOpenLink: (String) -> Void
    let onDropCard: (DragPayload.CardLocation, Int) -> Void
    let onDropSidebarNote: (String) -> Void

    @State private var draftTitle: String = ""
    @State private var hasRenameFieldFocused: Bool = false
    @FocusState private var isRenameFocused: Bool

    @State private var newCardText: String = ""
    @FocusState private var isNewCardFocused: Bool

    @State private var targetedSlot: Int?
    @State private var isColumnDropTargeted: Bool = false

    private var trimmedNewCard: String {
        newCardText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            headerView

            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(column.cards.enumerated()), id: \.offset) { cardIndex, card in
                        VStack(alignment: .leading, spacing: 4) {
                            dropIndicator(visible: targetedSlot == cardIndex)

                            KanbanCardView(
                                columnIndex: columnIndex,
                                cardIndex: cardIndex,
                                card: card,
                                isEditing: editingCardIndex == cardIndex,
                                onToggleDone: {
                                    onToggleCardDone(cardIndex, !card.done)
                                },
                                onBeginEdit: {
                                    onBeginEditCard(cardIndex)
                                },
                                onCommitEdit: { updated in
                                    onCommitEditCard(cardIndex, updated)
                                },
                                onCancelEdit: {
                                    onCancelEditCard(cardIndex)
                                },
                                onDelete: {
                                    onDeleteCard(cardIndex)
                                },
                                onAddLinkedNote: {
                                    onAddLinkedNote(cardIndex)
                                },
                                onOpenLink: onOpenLink
                            )
                        }
                        .dropDestination(for: String.self) { items, _ in
                            handleDrop(items: items, slot: cardIndex)
                        } isTargeted: { targeted in
                            if targeted {
                                targetedSlot = cardIndex
                            } else if targetedSlot == cardIndex {
                                targetedSlot = nil
                            }
                        }
                    }

                    // 欄尾放置區：支援將卡片拖至欄尾或拖入空欄
                    VStack(alignment: .leading, spacing: 0) {
                        dropIndicator(visible: targetedSlot == column.cards.count)
                        Color.clear
                            .frame(maxWidth: .infinity, minHeight: column.cards.isEmpty ? 72 : 32)
                    }
                    .contentShape(Rectangle())
                    .dropDestination(for: String.self) { items, _ in
                        handleDrop(items: items, slot: column.cards.count)
                    } isTargeted: { targeted in
                        if targeted {
                            targetedSlot = column.cards.count
                        } else if targetedSlot == column.cards.count {
                            targetedSlot = nil
                        }
                    }
                }
                .padding(.horizontal, 2)
                .padding(.vertical, 2)
            }
            .frame(maxHeight: .infinity)

            addCardFooter
        }
        .padding(10)
        .frame(width: 280)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(Color(nsColor: .controlBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(
                    (isColumnDropTargeted && targetedSlot == nil)
                        ? Color.accentColor
                        : Color.primary.opacity(0.08),
                    lineWidth: (isColumnDropTargeted && targetedSlot == nil) ? 1.5 : 1
                )
        )
        .dropDestination(for: String.self) { items, _ in
            handleDrop(items: items, slot: column.cards.count)
        } isTargeted: { targeted in
            isColumnDropTargeted = targeted
        }
        .onChange(of: isRenaming, initial: true) { _, active in
            if active {
                draftTitle = column.title
                hasRenameFieldFocused = false
                DispatchQueue.main.async {
                    isRenameFocused = true
                }
            } else {
                isRenameFocused = false
                hasRenameFieldFocused = false
            }
        }
        .onChange(of: isRenameFocused) { _, focused in
            if focused {
                hasRenameFieldFocused = true
            } else if hasRenameFieldFocused && isRenaming {
                commitRenameIfChanged()
            }
        }
    }

    private var headerView: some View {
        HStack(spacing: 6) {
            if isRenaming {
                TextField("欄位名稱", text: $draftTitle)
                    .textFieldStyle(.roundedBorder)
                    .font(.headline)
                    .focused($isRenameFocused)
                    .onSubmit {
                        commitRenameIfChanged()
                    }
                    .onExitCommand {
                        onCancelRename()
                    }
            } else {
                Text(column.title)
                    .font(.headline)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .onTapGesture(count: 2) {
                        onBeginRename()
                    }

                Text("\(column.cards.count)")
                    .font(.caption.weight(.medium))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        Capsule()
                            .fill(Color.primary.opacity(0.07))
                    )
            }

            Spacer(minLength: 4)

            Menu {
                columnMenuItems
            } label: {
                Image(systemName: "ellipsis")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("欄位選項")
            .accessibilityLabel("欄位選項")
        }
        .padding(.horizontal, 2)
        .contentShape(Rectangle())
        .contextMenu {
            columnMenuItems
        }
    }

    @ViewBuilder
    private var columnMenuItems: some View {
        Button("重新命名") {
            onBeginRename()
        }
        Button("向左移") {
            onMoveColumn(columnIndex, columnIndex - 1)
        }
        .disabled(columnIndex == 0)

        Button("向右移") {
            onMoveColumn(columnIndex, columnIndex + 1)
        }
        .disabled(columnIndex >= columnCount - 1)

        Divider()

        Button("刪除欄位", role: .destructive) {
            onRequestDeleteColumn()
        }
    }

    private var addCardFooter: some View {
        HStack(spacing: 6) {
            TextField("＋ 新增卡片", text: $newCardText)
                .textFieldStyle(.plain)
                .font(.callout)
                .focused($isNewCardFocused)
                .onSubmit {
                    submitNewCard()
                }
                .onExitCommand {
                    newCardText = ""
                    isNewCardFocused = false
                }

            if !trimmedNewCard.isEmpty {
                Button {
                    submitNewCard()
                } label: {
                    Image(systemName: "plus.circle.fill")
                        .font(.callout)
                        .foregroundStyle(Color.accentColor)
                }
                .buttonStyle(.plain)
                .help("新增卡片")
                .accessibilityLabel("新增卡片")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(Color(nsColor: .textBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(
                    isNewCardFocused ? Color.accentColor.opacity(0.6) : Color.primary.opacity(0.1),
                    lineWidth: 1
                )
        )
    }

    private func dropIndicator(visible: Bool) -> some View {
        RoundedRectangle(cornerRadius: 1)
            .fill(visible ? Color.accentColor : Color.clear)
            .frame(height: 2)
    }

    private func submitNewCard() {
        let trimmed = trimmedNewCard
        guard !trimmed.isEmpty else { return }
        onAddCard(trimmed)
        newCardText = ""
    }

    private func commitRenameIfChanged() {
        let trimmed = draftTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || trimmed == column.title {
            onCancelRename()
        } else {
            onCommitRename(trimmed)
        }
    }

    private func handleDrop(items: [String], slot: Int) -> Bool {
        var handled = false
        for payload in items {
            if let source = DragPayload.parseCardLocation(from: payload) {
                onDropCard(source, slot)
                handled = true
            } else if let noteID = DragPayload.parseNoteID(from: payload) {
                onDropSidebarNote(noteID)
                handled = true
            }
        }
        return handled
    }
}

// MARK: - Card View

private struct KanbanCardView: View {
    let columnIndex: Int
    let cardIndex: Int
    let card: KanbanCard
    let isEditing: Bool

    let onToggleDone: () -> Void
    let onBeginEdit: () -> Void
    let onCommitEdit: (String) -> Void
    let onCancelEdit: () -> Void
    let onDelete: () -> Void
    let onAddLinkedNote: () -> Void
    let onOpenLink: (String) -> Void

    @State private var draftText: String = ""
    @FocusState private var isEditFocused: Bool

    var body: some View {
        Group {
            if isEditing {
                editingCardBody
            } else {
                displayCardBody
                    .draggable(DragPayload.card(column: columnIndex, index: cardIndex)) {
                        Text(KanbanCardMarkdown.attributedString(from: card.text))
                            .font(.callout)
                            .lineLimit(2)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .frame(maxWidth: 250, alignment: .leading)
                            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }
            }
        }
        .onChange(of: isEditing, initial: true) { _, active in
            if active {
                draftText = card.text
                DispatchQueue.main.async {
                    isEditFocused = true
                }
            } else {
                isEditFocused = false
            }
        }
    }

    private var displayCardBody: some View {
        HStack(alignment: .top, spacing: 8) {
            Button {
                onToggleDone()
            } label: {
                Image(systemName: card.done ? "checkmark.circle.fill" : "circle")
                    .font(.callout)
                    .foregroundStyle(card.done ? Color.accentColor : Color.secondary)
                    .padding(.top, 1)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(card.done ? "標記為未完成" : "標記為完成")

            Text(KanbanCardMarkdown.attributedString(from: card.text))
                .font(.callout)
                .strikethrough(card.done)
                .foregroundStyle(card.done ? .secondary : .primary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .environment(\.openURL, OpenURLAction { url in
                    onOpenLink(url.absoluteString)
                    return .handled
                })
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(Color(nsColor: .textBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.08), lineWidth: 1)
        )
        .contentShape(Rectangle())
        .onTapGesture(count: 2) {
            onBeginEdit()
        }
        .contextMenu {
            Button("編輯") {
                onBeginEdit()
            }
            Button("新增連結筆記…") {
                onAddLinkedNote()
            }
            if !card.links.isEmpty {
                Divider()
                ForEach(Array(card.links.enumerated()), id: \.offset) { _, href in
                    Button("開啟連結：\(KanbanCardMarkdown.displayLabel(for: href))") {
                        onOpenLink(href)
                    }
                }
            }
            Divider()
            Button("刪除", role: .destructive) {
                onDelete()
            }
        }
    }

    private var editingCardBody: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("卡片內容", text: $draftText)
                .textFieldStyle(.roundedBorder)
                .font(.callout)
                .focused($isEditFocused)
                .onSubmit {
                    commitEditIfChanged()
                }
                .onExitCommand {
                    onCancelEdit()
                }

            HStack(spacing: 6) {
                Spacer()
                Button("取消") {
                    onCancelEdit()
                }
                .controlSize(.small)

                Button("儲存") {
                    commitEditIfChanged()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(Color(nsColor: .textBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color.accentColor.opacity(0.6), lineWidth: 1)
        )
    }

    private func commitEditIfChanged() {
        let trimmed = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || trimmed == card.text {
            onCancelEdit()
        } else {
            onCommitEdit(trimmed)
        }
    }
}

// MARK: - Add Column Control

private struct KanbanAddColumnView: View {
    let onAddColumn: (String) -> Void

    @State private var isAdding: Bool = false
    @State private var title: String = ""
    @FocusState private var isFocused: Bool

    private var trimmedTitle: String {
        title.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        Group {
            if isAdding {
                VStack(alignment: .leading, spacing: 8) {
                    TextField("輸入欄位名稱", text: $title)
                        .textFieldStyle(.roundedBorder)
                        .font(.callout)
                        .focused($isFocused)
                        .onSubmit {
                            submit()
                        }
                        .onExitCommand {
                            cancel()
                        }

                    HStack(spacing: 6) {
                        Spacer()
                        Button("取消") {
                            cancel()
                        }
                        .controlSize(.small)

                        Button("新增") {
                            submit()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                        .disabled(trimmedTitle.isEmpty)
                    }
                }
                .padding(10)
                .frame(width: 240)
                .background(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Color(nsColor: .controlBackgroundColor))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(Color.primary.opacity(0.08), lineWidth: 1)
                )
            } else {
                Button {
                    isAdding = true
                    DispatchQueue.main.async {
                        isFocused = true
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "plus")
                            .font(.callout.weight(.medium))
                        Text("新增欄位")
                            .font(.callout.weight(.medium))
                    }
                    .foregroundStyle(.secondary)
                    .frame(width: 240, height: 42)
                    .background(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(Color(nsColor: .controlBackgroundColor).opacity(0.6))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(
                                Color.primary.opacity(0.12),
                                style: StrokeStyle(lineWidth: 1, dash: [4, 3])
                            )
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func submit() {
        let value = trimmedTitle
        guard !value.isEmpty else { return }
        onAddColumn(value)
        title = ""
        isAdding = false
        isFocused = false
    }

    private func cancel() {
        title = ""
        isAdding = false
        isFocused = false
    }
}

// MARK: - Linked Note Title Sheet

private struct KanbanLinkedNoteSheet: View {
    let onSubmit: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var title: String = ""
    @FocusState private var isFocused: Bool

    private var canSubmit: Bool {
        !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("新增連結筆記")
                .font(.headline)

            TextField("輸入筆記標題", text: $title)
                .textFieldStyle(.roundedBorder)
                .focused($isFocused)
                .onSubmit {
                    submitIfValid()
                }

            HStack {
                Spacer()
                Button("取消", role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button("建立") {
                    submitIfValid()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(!canSubmit)
            }
        }
        .padding(20)
        .frame(width: 340)
        .onAppear {
            isFocused = true
        }
    }

    private func submitIfValid() {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        onSubmit(trimmed)
        dismiss()
    }
}
