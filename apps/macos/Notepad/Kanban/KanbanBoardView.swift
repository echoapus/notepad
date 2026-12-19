import AppKit
import SwiftUI

private struct KanbanCardTarget: Identifiable, Equatable {
    let id = UUID()
    let column: Int
    let index: Int
    let originalText: String
}

private struct KanbanColumnDeletion: Identifiable {
    let id = UUID()
    let index: Int
    let title: String
    let cardCount: Int
}

private struct KanbanColumnOption: Identifiable {
    let index: Int
    let title: String
    var id: Int { index }
}

private struct IndexedKanbanColumn: Identifiable {
    struct Identity: Hashable {
        let title: String
        let occurrence: Int
    }

    let id: Identity
    let index: Int
    let column: KanbanColumn
}

private struct IndexedKanbanCard: Identifiable {
    struct Identity: Hashable {
        let text: String
        let occurrence: Int
    }

    let id: Identity
    let index: Int
    let card: KanbanCard
}

private struct KanbanStaleContentError: LocalizedError {
    var errorDescription: String? {
        "The board changed. Try again."
    }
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
    @State private var editingCardDraft: String = ""
    @State private var editingColumnIndex: Int?
    @State private var linkedNoteTarget: KanbanCardTarget?
    @State private var pendingColumnDeletion: KanbanColumnDeletion?
    @State private var activeDraggedCard: KanbanCardTarget?
    @State private var clearAddCardFocusGeneration: Int = 0

    private var themeBackground: Color {
        Color(nsColor: NSColor(hex: controller.palette.background) ?? .textBackgroundColor)
    }

    private var cardFontSize: CGFloat {
        let scale = appState.editorFontSize / AppState.defaultEditorFontSize
        return max(10, CGFloat(12.0 * scale))
    }

    var body: some View {
        Group {
            if let board = controller.kanbanBoard {
                boardContent(board)
            } else {
                ContentUnavailableView {
                    Label("This note isn’t a kanban board", systemImage: "rectangle.split.3x1")
                } description: {
                    Text("Keep “kanban: true” in the front matter or switch to the editor to view the Markdown.")
                } actions: {
                    Button("Switch to Editor") {
                        appState.updateTabMode(id: tabID, mode: .edit)
                    }
                    .buttonStyle(.borderedProminent)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .disabled(controller.isNotebookChangeLocked)
        .background(themeBackground)
        .sheet(item: $linkedNoteTarget) { target in
            KanbanLinkedNoteSheet { title in
                createLinkedNoteAndAttach(title: title, target: target)
            }
        }
        .alert(
            "Delete the “\(pendingColumnDeletion?.title ?? "")” column?",
            isPresented: Binding(
                get: { pendingColumnDeletion != nil },
                set: { if !$0 { pendingColumnDeletion = nil } }
            ),
            presenting: pendingColumnDeletion
        ) { deletion in
            Button("Cancel", role: .cancel) {
                pendingColumnDeletion = nil
            }
            Button("Delete", role: .destructive) {
                pendingColumnDeletion = nil
                deleteColumn(at: deletion.index, expectedTitle: deletion.title)
            }
            .disabled(controller.isNotebookChangeLocked)
        } message: { deletion in
            Text("Deleting “\(deletion.title)” removes all its text and cards (\(deletion.cardCount)). Press ⌘Z to undo.")
        }
    }

    private func boardContent(_ board: KanbanBoard) -> some View {
        let columns = indexedColumns(from: board.columns)
        let columnOptions = board.columns.enumerated().map {
            KanbanColumnOption(index: $0.offset, title: $0.element.title)
        }

        return VStack(alignment: .leading, spacing: 0) {
            if !board.columns.isEmpty && board.columns.allSatisfy({ $0.cards.isEmpty }) {
                Text("Type in “Add a card” and press Return. Double-click a column title to rename it. Right-click a card to edit it, or drag cards and sidebar notes onto a column.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding([.horizontal, .top], 16)
            }
            boardColumns(board, columns: columns, columnOptions: columnOptions)
        }
    }

    private func boardColumns(
        _ board: KanbanBoard, columns: [IndexedKanbanColumn], columnOptions: [KanbanColumnOption]
    ) -> some View {
        ScrollView(.horizontal) {
            HStack(alignment: .top, spacing: 14) {
                ForEach(columns) { item in
                    let colIndex = item.index
                    let column = item.column
                    KanbanColumnView(
                        noteID: noteID,
                        columnIndex: colIndex,
                        columnCount: board.columns.count,
                        allColumns: columnOptions,
                        column: column,
                        cardFontSize: cardFontSize,
                        background: themeBackground,
                        isRenaming: editingColumnIndex == colIndex,
                        editingCardIndex: editingCard?.column == colIndex ? editingCard?.index : nil,
                        editingCardDraft: $editingCardDraft,
                        activeDraggedCard: activeDraggedCard,
                        clearAddCardFocusGeneration: clearAddCardFocusGeneration,
                        onBeginRename: {
                            commitActiveCardEditIfNeeded()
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
                            commitActiveCardEditIfNeeded()
                            editingColumnIndex = nil
                            moveColumn(from: from, to: to)
                        },
                        onRequestDeleteColumn: {
                            commitActiveCardEditIfNeeded()
                            editingColumnIndex = nil
                            pendingColumnDeletion = KanbanColumnDeletion(
                                index: colIndex,
                                title: column.title,
                                cardCount: column.cards.count
                            )
                        },
                        onAddCard: { cardText in
                            commitActiveCardEditIfNeeded()
                            addCard(to: colIndex, text: cardText)
                        },
                        onToggleCardDone: { cardIndex, done in
                            commitActiveCardEditIfNeeded()
                            setCardDone(column: colIndex, index: cardIndex, done: done)
                        },
                        onBeginEditCard: { cardIndex, cardText in
                            commitActiveCardEditIfNeeded()
                            editingColumnIndex = nil
                            editingCardDraft = cardText
                            editingCard = KanbanCardTarget(
                                column: colIndex,
                                index: cardIndex,
                                originalText: cardText
                            )
                        },
                        onCommitEditCard: {
                            commitActiveCardEditIfNeeded()
                        },
                        onCancelEditCard: { cardIndex in
                            if editingCard?.column == colIndex && editingCard?.index == cardIndex {
                                editingCard = nil
                                editingCardDraft = ""
                            }
                        },
                        onDeleteCard: { cardIndex in
                            commitActiveCardEditIfNeeded()
                            deleteCard(column: colIndex, index: cardIndex)
                        },
                        onAddLinkedNote: { cardIndex, cardText in
                            commitActiveCardEditIfNeeded()
                            linkedNoteTarget = KanbanCardTarget(
                                column: colIndex,
                                index: cardIndex,
                                originalText: cardText
                            )
                        },
                        onMoveCardUp: { cardIndex, cardText in
                            commitActiveCardEditIfNeeded()
                            moveCardWithinColumn(
                                target: KanbanCardTarget(column: colIndex, index: cardIndex, originalText: cardText),
                                toIndex: cardIndex - 1
                            )
                        },
                        onMoveCardDown: { cardIndex, cardText in
                            commitActiveCardEditIfNeeded()
                            moveCardWithinColumn(
                                target: KanbanCardTarget(column: colIndex, index: cardIndex, originalText: cardText),
                                toIndex: cardIndex + 1
                            )
                        },
                        onMoveCardToColumn: { cardIndex, cardText, targetColumn in
                            commitActiveCardEditIfNeeded()
                            moveCardToColumn(
                                target: KanbanCardTarget(column: colIndex, index: cardIndex, originalText: cardText),
                                toColumn: targetColumn
                            )
                        },
                        onOpenLink: { href in
                            appState.openNoteLink(href: href, allowExternalHTTP: true)
                        },
                        onBeginDragCard: { cardIndex, cardText in
                            commitActiveCardEditIfNeeded()
                            editingColumnIndex = nil
                            activeDraggedCard = KanbanCardTarget(
                                column: colIndex,
                                index: cardIndex,
                                originalText: cardText
                            )
                        },
                        onDropCard: { source, rawSlot in
                            let expectedText: String?
                            if let dragged = activeDraggedCard,
                               dragged.column == source.column,
                               dragged.index == source.index
                            {
                                expectedText = dragged.originalText
                            } else {
                                expectedText = nil
                            }
                            activeDraggedCard = nil
                            commitActiveCardEditIfNeeded()
                            editingColumnIndex = nil
                            moveCard(
                                from: source,
                                expectedText: expectedText,
                                toColumn: colIndex,
                                rawSlot: rawSlot
                            )
                        },
                        onDropSidebarNote: { droppedNoteID, slot in
                            activeDraggedCard = nil
                            commitActiveCardEditIfNeeded()
                            addNoteLinkCard(noteID: droppedNoteID, toColumn: colIndex, slot: slot)
                        }
                    )
                }

                KanbanAddColumnView { title in
                    commitActiveCardEditIfNeeded()
                    addColumn(title: title)
                }
            }
            .padding(16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onHover { _ in
            if activeDraggedCard != nil && NSEvent.pressedMouseButtons == 0 {
                activeDraggedCard = nil
            }
        }
    }

    private func indexedColumns(from columns: [KanbanColumn]) -> [IndexedKanbanColumn] {
        var counts: [String: Int] = [:]
        return columns.enumerated().map { index, column in
            let occurrence = counts[column.title, default: 0]
            counts[column.title] = occurrence + 1
            return IndexedKanbanColumn(
                id: .init(title: column.title, occurrence: occurrence),
                index: index,
                column: column
            )
        }
    }

    // MARK: - Kanban Mutations

    private func clearTextInputFocus() {
        clearAddCardFocusGeneration &+= 1
        if let window = NSApp.keyWindow, window.firstResponder is NSTextView {
            window.makeFirstResponder(nil)
        }
    }

    private func cardMatches(column: Int, index: Int, expectedText: String, in text: String) -> Bool {
        guard let board = kanbanParse(text: text),
              column >= 0,
              column < board.columns.count,
              index >= 0,
              index < board.columns[column].cards.count
        else {
            return false
        }
        return board.columns[column].cards[index].text == expectedText
    }

    private func commitActiveCardEditIfNeeded() {
        guard !controller.isNotebookChangeLocked, let target = editingCard else { return }
        let draft = editingCardDraft
        editingCard = nil
        editingCardDraft = ""
        let sanitized = sanitizeSingleLine(draft)
        guard !sanitized.isEmpty, sanitized != target.originalText else { return }
        editCard(target: target, text: sanitized)
    }

    private func applyKanbanMutation(actionName: String, _ transform: (String) throws -> String) {
        guard controller.isLoaded else { return }
        do {
            let updatedText = try transform(controller.text)
            controller.replaceFullText(updatedText, undoManager: undoManager, actionName: actionName)
            clearTextInputFocus()
        } catch {
            appState.presentError(error)
        }
    }

    private func addCard(to columnIndex: Int, text rawText: String) {
        let sanitized = sanitizeSingleLine(rawText)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "Add Card") { current in
            try addingCard(sanitized, to: columnIndex, in: current)
        }
    }

    /// 加在欄尾；自動完成開啟時，最後一欄的新卡片直接打勾，與拖曳移入的結果一致
    private func addingCard(_ cardText: String, to columnIndex: Int, in text: String) throws -> String {
        let column = UInt32(clamping: columnIndex)
        let added = try kanbanAddCard(text: text, column: column, cardText: cardText)
        guard appState.kanbanAutoDone, let columns = kanbanParse(text: added)?.columns,
              columns.count > 1, columnIndex == columns.count - 1 else { return added }
        return try kanbanSetCardDone(
            text: added, column: column,
            index: UInt32(clamping: columns[columnIndex].cards.count - 1), done: true
        )
    }

    private func editCard(target: KanbanCardTarget, text rawText: String) {
        let sanitized = sanitizeSingleLine(rawText)
        guard !sanitized.isEmpty else { return }
        guard cardMatches(
            column: target.column,
            index: target.index,
            expectedText: target.originalText,
            in: controller.text
        ) else {
            appState.presentError(KanbanStaleContentError())
            return
        }
        applyKanbanMutation(actionName: "Edit Card") { current in
            try kanbanEditCard(
                text: current,
                column: UInt32(clamping: target.column),
                index: UInt32(clamping: target.index),
                cardText: sanitized
            )
        }
    }

    private func deleteCard(column columnIndex: Int, index cardIndex: Int) {
        applyKanbanMutation(actionName: "Delete Card") { current in
            try kanbanDeleteCard(
                text: current,
                column: UInt32(clamping: columnIndex),
                index: UInt32(clamping: cardIndex)
            )
        }
    }

    private func setCardDone(column columnIndex: Int, index cardIndex: Int, done: Bool) {
        applyKanbanMutation(actionName: done ? "Mark Card Complete" : "Mark Card Incomplete") { current in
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
        expectedText: String?,
        toColumn targetColumn: Int,
        rawSlot: Int
    ) {
        guard source.noteID == noteID else { return }
        if let expectedText {
            guard cardMatches(
                column: source.column,
                index: source.index,
                expectedText: expectedText,
                in: controller.text
            ) else {
                appState.presentError(KanbanStaleContentError())
                return
            }
        } else {
            guard let board = controller.kanbanBoard,
                  source.column >= 0,
                  source.column < board.columns.count,
                  source.index >= 0,
                  source.index < board.columns[source.column].cards.count
            else {
                appState.presentError(KanbanStaleContentError())
                return
            }
        }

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
        applyKanbanMutation(actionName: "Move Card") { current in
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

    private func moveCardWithinColumn(target: KanbanCardTarget, toIndex newIndex: Int) {
        guard newIndex >= 0, newIndex != target.index else { return }
        guard cardMatches(
            column: target.column,
            index: target.index,
            expectedText: target.originalText,
            in: controller.text
        ),
              let board = controller.kanbanBoard,
              newIndex < board.columns[target.column].cards.count
        else {
            appState.presentError(KanbanStaleContentError())
            return
        }

        let autoDone = appState.kanbanAutoDone
        applyKanbanMutation(actionName: "Move Card") { current in
            try kanbanMoveCard(
                text: current,
                fromColumn: UInt32(clamping: target.column),
                fromIndex: UInt32(clamping: target.index),
                toColumn: UInt32(clamping: target.column),
                toIndex: UInt32(clamping: newIndex),
                autoDone: autoDone
            )
        }
    }

    private func moveCardToColumn(target: KanbanCardTarget, toColumn targetColumn: Int) {
        guard target.column != targetColumn else { return }
        guard cardMatches(
            column: target.column,
            index: target.index,
            expectedText: target.originalText,
            in: controller.text
        ),
              let board = controller.kanbanBoard,
              targetColumn >= 0,
              targetColumn < board.columns.count
        else {
            appState.presentError(KanbanStaleContentError())
            return
        }

        let destinationIndex = board.columns[targetColumn].cards.count
        let autoDone = appState.kanbanAutoDone
        applyKanbanMutation(actionName: "Move Card") { current in
            try kanbanMoveCard(
                text: current,
                fromColumn: UInt32(clamping: target.column),
                fromIndex: UInt32(clamping: target.index),
                toColumn: UInt32(clamping: targetColumn),
                toIndex: UInt32(clamping: destinationIndex),
                autoDone: autoDone
            )
        }
    }

    private func addColumn(title rawTitle: String) {
        let sanitized = sanitizeSingleLine(rawTitle)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "Add Column") { current in
            try kanbanAddColumn(text: current, title: sanitized)
        }
    }

    private func renameColumn(at columnIndex: Int, to rawTitle: String) {
        let sanitized = sanitizeSingleLine(rawTitle)
        guard !sanitized.isEmpty else { return }
        applyKanbanMutation(actionName: "Rename Column") { current in
            try kanbanRenameColumn(
                text: current,
                column: UInt32(clamping: columnIndex),
                title: sanitized
            )
        }
    }

    private func deleteColumn(at columnIndex: Int, expectedTitle: String) {
        guard let board = controller.kanbanBoard,
              columnIndex >= 0,
              columnIndex < board.columns.count,
              board.columns[columnIndex].title == expectedTitle
        else {
            appState.presentError(KanbanStaleContentError())
            return
        }
        applyKanbanMutation(actionName: "Delete Column") { current in
            try kanbanDeleteColumn(text: current, column: UInt32(clamping: columnIndex))
        }
    }

    private func moveColumn(from fromIndex: Int, to toIndex: Int) {
        guard fromIndex != toIndex, fromIndex >= 0, toIndex >= 0 else { return }
        applyKanbanMutation(actionName: "Move Column") { current in
            try kanbanMoveColumn(
                text: current,
                from: UInt32(clamping: fromIndex),
                to: UInt32(clamping: toIndex)
            )
        }
    }

    private func addNoteLinkCard(noteID droppedNoteID: String, toColumn columnIndex: Int, slot: Int) {
        guard let core = appState.core else { return }
        Task {
            do {
                let link = try await Task.detached(priority: .userInitiated) {
                    try core.noteLink(noteId: droppedNoteID)
                }.value
                applyKanbanMutation(actionName: "Add Note Card") { current in
                    let added = try addingCard(link, to: columnIndex, in: current)
                    guard let board = kanbanParse(text: added),
                          columnIndex >= 0,
                          columnIndex < board.columns.count
                    else {
                        return added
                    }
                    let lastIndex = board.columns[columnIndex].cards.count - 1
                    let clampedSlot = max(0, min(slot, lastIndex))
                    guard clampedSlot < lastIndex else {
                        return added
                    }
                    return try kanbanMoveCard(
                        text: added,
                        fromColumn: UInt32(clamping: columnIndex),
                        fromIndex: UInt32(clamping: lastIndex),
                        toColumn: UInt32(clamping: columnIndex),
                        toIndex: UInt32(clamping: clampedSlot),
                        autoDone: false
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
        guard cardMatches(
            column: target.column,
            index: target.index,
            expectedText: target.originalText,
            in: controller.text
        ) else {
            appState.presentError(KanbanStaleContentError())
            return
        }
        let notebook = appState.findNote(id: noteID)?.notebook ?? ""

        Task {
            do {
                let link = try await appState.createLinkedNote(title: trimmed, in: notebook)
                guard cardMatches(
                    column: target.column,
                    index: target.index,
                    expectedText: target.originalText,
                    in: controller.text
                ) else {
                    appState.presentError(KanbanStaleContentError())
                    return
                }
                let updatedCardText = target.originalText.isEmpty ? link : "\(target.originalText) \(link)"
                applyKanbanMutation(actionName: "Add Linked Note") { current in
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
    let noteID: String
    let columnIndex: Int
    let columnCount: Int
    let allColumns: [KanbanColumnOption]
    let column: KanbanColumn
    let cardFontSize: CGFloat
    let background: Color
    let isRenaming: Bool
    let editingCardIndex: Int?
    @Binding var editingCardDraft: String
    let activeDraggedCard: KanbanCardTarget?
    let clearAddCardFocusGeneration: Int

    let onBeginRename: () -> Void
    let onCommitRename: (String) -> Void
    let onCancelRename: () -> Void
    let onMoveColumn: (Int, Int) -> Void
    let onRequestDeleteColumn: () -> Void
    let onAddCard: (String) -> Void
    let onToggleCardDone: (Int, Bool) -> Void
    let onBeginEditCard: (Int, String) -> Void
    let onCommitEditCard: () -> Void
    let onCancelEditCard: (Int) -> Void
    let onDeleteCard: (Int) -> Void
    let onAddLinkedNote: (Int, String) -> Void
    let onMoveCardUp: (Int, String) -> Void
    let onMoveCardDown: (Int, String) -> Void
    let onMoveCardToColumn: (Int, String, Int) -> Void
    let onOpenLink: (String) -> Void
    let onBeginDragCard: (Int, String) -> Void
    let onDropCard: (DragPayload.CardLocation, Int) -> Void
    let onDropSidebarNote: (String, Int) -> Void

    @State private var draftTitle: String = ""
    @State private var hasRenameFieldFocused: Bool = false
    @FocusState private var isRenameFocused: Bool

    @State private var newCardText: String = ""
    @FocusState private var isNewCardFocused: Bool

    @State private var targetedSlot: Int?
    @State private var isColumnDropTargeted: Bool = false

    private enum ActiveDragKind {
        case sameBoardCard(DragPayload.CardLocation)
        case sidebarNote
        case incompatible
        case unknown
    }

    private var trimmedNewCard: String {
        newCardText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var otherColumns: [KanbanColumnOption] {
        allColumns.filter { $0.index != columnIndex }
    }

    private var currentDragKind: ActiveDragKind {
        if let raw = NSPasteboard(name: .drag).string(forType: .string) {
            if let loc = DragPayload.parseCardLocation(from: raw) {
                return loc.noteID == noteID ? .sameBoardCard(loc) : .incompatible
            }
            if DragPayload.parseNoteID(from: raw) != nil {
                return .sidebarNote
            }
            return .incompatible
        }
        if let activeDraggedCard {
            return .sameBoardCard(
                DragPayload.CardLocation(
                    noteID: noteID,
                    column: activeDraggedCard.column,
                    index: activeDraggedCard.index
                )
            )
        }
        return .unknown
    }

    private var shouldHighlightColumnBorder: Bool {
        guard isColumnDropTargeted && targetedSlot == nil else { return false }
        switch currentDragKind {
        case .incompatible:
            return false
        case .sameBoardCard, .sidebarNote, .unknown:
            return true
        }
    }

    private func shouldShowDropIndicator(forSlot slot: Int) -> Bool {
        guard targetedSlot == slot else { return false }
        switch currentDragKind {
        case .sameBoardCard(let dragged):
            if dragged.column == columnIndex && (slot == dragged.index || slot == dragged.index + 1) {
                return false
            }
            return true
        case .sidebarNote, .unknown:
            return true
        case .incompatible:
            return false
        }
    }

    private func indexedCards(from cards: [KanbanCard]) -> [IndexedKanbanCard] {
        var counts: [String: Int] = [:]
        return cards.enumerated().map { index, card in
            let occurrence = counts[card.text, default: 0]
            counts[card.text] = occurrence + 1
            return IndexedKanbanCard(
                id: .init(text: card.text, occurrence: occurrence),
                index: index,
                card: card
            )
        }
    }

    var body: some View {
        let cards = indexedCards(from: column.cards)

        VStack(alignment: .leading, spacing: 8) {
            headerView

            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(cards) { item in
                        let cardIndex = item.index
                        let card = item.card
                        VStack(alignment: .leading, spacing: 4) {
                            dropIndicator(visible: shouldShowDropIndicator(forSlot: cardIndex))

                            KanbanCardView(
                                noteID: noteID,
                                columnIndex: columnIndex,
                                cardIndex: cardIndex,
                                cardCountInColumn: column.cards.count,
                                otherColumns: otherColumns,
                                card: card,
                                cardFontSize: cardFontSize,
                                background: background,
                                isEditing: editingCardIndex == cardIndex,
                                editingDraft: $editingCardDraft,
                                onToggleDone: {
                                    onToggleCardDone(cardIndex, !card.done)
                                },
                                onBeginEdit: {
                                    onBeginEditCard(cardIndex, card.text)
                                },
                                onCommitEdit: {
                                    onCommitEditCard()
                                },
                                onCancelEdit: {
                                    onCancelEditCard(cardIndex)
                                },
                                onDelete: {
                                    onDeleteCard(cardIndex)
                                },
                                onAddLinkedNote: {
                                    onAddLinkedNote(cardIndex, card.text)
                                },
                                onMoveUp: {
                                    onMoveCardUp(cardIndex, card.text)
                                },
                                onMoveDown: {
                                    onMoveCardDown(cardIndex, card.text)
                                },
                                onMoveToColumn: { targetColumn in
                                    onMoveCardToColumn(cardIndex, card.text, targetColumn)
                                },
                                onOpenLink: onOpenLink,
                                onBeginDrag: {
                                    onBeginDragCard(cardIndex, card.text)
                                }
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
                        dropIndicator(visible: shouldShowDropIndicator(forSlot: column.cards.count))
                        if column.cards.isEmpty {
                            Text("Drag cards here")
                                .font(.callout)
                                .foregroundStyle(.tertiary)
                                .frame(maxWidth: .infinity, minHeight: 72, alignment: .center)
                        } else {
                            Color.clear
                                .frame(maxWidth: .infinity, minHeight: 32)
                        }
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
                .fill(Color.primary.opacity(0.05))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(
                    shouldHighlightColumnBorder
                        ? Color.accentColor
                        : Color.primary.opacity(0.08),
                    lineWidth: shouldHighlightColumnBorder ? 1.5 : 1
                )
        )
        .dropDestination(for: String.self) { items, _ in
            handleDrop(items: items, slot: column.cards.count)
        } isTargeted: { targeted in
            isColumnDropTargeted = targeted
        }
        .onChange(of: clearAddCardFocusGeneration) { _, _ in
            if isNewCardFocused {
                isNewCardFocused = false
            }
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
                TextField("Column Name", text: $draftTitle)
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
            .help("Column Options")
            .accessibilityLabel("Column Options")
        }
        .padding(.horizontal, 2)
        .contentShape(Rectangle())
        .contextMenu {
            columnMenuItems
        }
    }

    @ViewBuilder
    private var columnMenuItems: some View {
        Button("Rename") {
            onBeginRename()
        }
        Button("Move Left") {
            onMoveColumn(columnIndex, columnIndex - 1)
        }
        .disabled(columnIndex == 0)

        Button("Move Right") {
            onMoveColumn(columnIndex, columnIndex + 1)
        }
        .disabled(columnIndex >= columnCount - 1)

        Divider()

        Button("Delete Column", role: .destructive) {
            onRequestDeleteColumn()
        }
    }

    private var addCardFooter: some View {
        HStack(spacing: 6) {
            TextField("Add a card", text: $newCardText)
                .textFieldStyle(.plain)
                .font(.system(size: cardFontSize))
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
                .help("Add Card")
                .accessibilityLabel("Add Card")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(background)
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
        newCardText = ""
        isNewCardFocused = false
        onAddCard(trimmed)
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
                guard source.noteID == noteID else { continue }
                onDropCard(source, slot)
                handled = true
            } else if let droppedNoteID = DragPayload.parseNoteID(from: payload) {
                onDropSidebarNote(droppedNoteID, slot)
                handled = true
            }
        }
        return handled
    }
}

// MARK: - Card View

private struct KanbanCardView: View {
    let noteID: String
    let columnIndex: Int
    let cardIndex: Int
    let cardCountInColumn: Int
    let otherColumns: [KanbanColumnOption]
    let card: KanbanCard
    let cardFontSize: CGFloat
    let background: Color
    let isEditing: Bool
    @Binding var editingDraft: String

    let onToggleDone: () -> Void
    let onBeginEdit: () -> Void
    let onCommitEdit: () -> Void
    let onCancelEdit: () -> Void
    let onDelete: () -> Void
    let onAddLinkedNote: () -> Void
    let onMoveUp: () -> Void
    let onMoveDown: () -> Void
    let onMoveToColumn: (Int) -> Void
    let onOpenLink: (String) -> Void
    let onBeginDrag: () -> Void

    @State private var hasEditFieldFocused: Bool = false
    @FocusState private var isEditFocused: Bool

    private func makeDragPayload() -> String {
        onBeginDrag()
        return DragPayload.card(noteID: noteID, column: columnIndex, index: cardIndex)
    }

    var body: some View {
        Group {
            if isEditing {
                editingCardBody
            } else {
                displayCardBody
                    .draggable(makeDragPayload()) {
                        Text(KanbanCardMarkdown.attributedString(from: card.text))
                            .font(.system(size: cardFontSize))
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
                hasEditFieldFocused = false
                DispatchQueue.main.async {
                    isEditFocused = true
                }
            } else {
                isEditFocused = false
                hasEditFieldFocused = false
            }
        }
        .onChange(of: isEditFocused) { _, focused in
            if focused {
                hasEditFieldFocused = true
            } else if hasEditFieldFocused && isEditing {
                onCommitEdit()
            }
        }
    }

    private var displayCardBody: some View {
        HStack(alignment: .top, spacing: 8) {
            Button {
                onToggleDone()
            } label: {
                Image(systemName: card.done ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: cardFontSize))
                    .foregroundStyle(card.done ? Color.accentColor : Color.secondary)
                    .padding(.top, 1)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(card.done ? "Mark “\(card.text)” incomplete" : "Mark “\(card.text)” complete")

            Text(KanbanCardMarkdown.attributedString(from: card.text))
                .font(.system(size: cardFontSize))
                .strikethrough(card.done)
                .foregroundStyle(card.done ? .secondary : .primary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .environment(\.openURL, OpenURLAction { url in
                    onOpenLink(url.absoluteString)
                    return .handled
                })

            if card.hasDetails {
                Image(systemName: "text.alignleft")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.top, 2)
                    .help("This card has more content. Switch to Edit to see it.")
                    .accessibilityLabel("Has more content")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(background)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.08), lineWidth: 1)
        )
        .contentShape(Rectangle())
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(card.text), \(card.done ? "complete" : "incomplete")")
        .accessibilityAction(named: "Edit", onBeginEdit)
        .accessibilityAction(named: "Add Linked Note", onAddLinkedNote)
        .accessibilityAction(named: "Delete", onDelete)
        .accessibilityActions {
            if cardIndex > 0 {
                Button("Move Up", action: onMoveUp)
            }
            if cardIndex < cardCountInColumn - 1 {
                Button("Move Down", action: onMoveDown)
            }
            ForEach(otherColumns) { target in
                Button("Move to “\(target.title)”") {
                    onMoveToColumn(target.index)
                }
            }
        }
        .onTapGesture(count: 2) {
            onBeginEdit()
        }
        .contextMenu {
            Button("Edit") {
                onBeginEdit()
            }
            Button("Add Linked Note…") {
                onAddLinkedNote()
            }
            Divider()
            Button("Move Up") {
                onMoveUp()
            }
            .disabled(cardIndex == 0)
            Button("Move Down") {
                onMoveDown()
            }
            .disabled(cardIndex >= cardCountInColumn - 1)
            if !otherColumns.isEmpty {
                Menu("Move to Column") {
                    ForEach(otherColumns) { target in
                        Button(target.title) {
                            onMoveToColumn(target.index)
                        }
                    }
                }
            }
            if !card.links.isEmpty {
                Divider()
                ForEach(Array(card.links.enumerated()), id: \.offset) { _, href in
                    Button("Open Link: \(KanbanCardMarkdown.displayLabel(for: href))") {
                        onOpenLink(href)
                    }
                }
            }
            Divider()
            Button("Delete", role: .destructive) {
                onDelete()
            }
        }
    }

    private var editingCardBody: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Card text", text: $editingDraft, axis: .vertical)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: cardFontSize))
                .lineLimit(1...6)
                .focused($isEditFocused)
                .onSubmit {
                    onCommitEdit()
                }
                .onExitCommand {
                    onCancelEdit()
                }

            HStack(spacing: 6) {
                Spacer()
                Button("Cancel") {
                    onCancelEdit()
                }
                .controlSize(.small)

                Button("Save") {
                    onCommitEdit()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(editingDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(background)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color.accentColor.opacity(0.6), lineWidth: 1)
        )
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
                    TextField("Column Name", text: $title)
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
                        Button("Cancel") {
                            cancel()
                        }
                        .controlSize(.small)

                        Button("Add") {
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
                        Text("Add Column")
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
            Text("Add Linked Note")
                .font(.headline)

            TextField("Note Title", text: $title)
                .textFieldStyle(.roundedBorder)
                .focused($isFocused)
                .onSubmit {
                    submitIfValid()
                }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button("Create") {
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
