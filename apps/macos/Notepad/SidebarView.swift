import SwiftUI

private enum SidebarPrompt: Identifiable {
    case newNotebook
    case renameNote(NoteSummary)
    case renameNotebook(NotebookInfo)
    case moveNote(NoteSummary)

    var id: String {
        switch self {
        case .newNotebook:
            return "newNotebook"
        case .renameNote(let note):
            return "renameNote:\(note.id)"
        case .renameNotebook(let notebook):
            return "renameNotebook:\(notebook.id)"
        case .moveNote(let note):
            return "moveNote:\(note.id)"
        }
    }

    typealias TextFields = (
        title: String, placeholder: String, initialValue: String, confirm: String, requiresNonempty: Bool
    )

    var textFields: TextFields? {
        switch self {
        case .newNotebook:
            return ("新增筆記本", "輸入筆記本名稱", "", "建立", false)
        case .renameNote(let note):
            return ("重新命名筆記", "輸入新標題", note.title, "重新命名", true)
        case .renameNotebook(let notebook):
            return ("重新命名筆記本", "輸入新筆記本名稱", notebook.title, "重新命名", false)
        case .moveNote:
            return nil
        }
    }
}

private enum NotebookConfirmation {
    case delete(NotebookInfo, Set<String>)
    case merge(from: NotebookInfo, into: NotebookInfo)

    var title: String {
        switch self {
        case .delete(let notebook, _):
            return "刪除「\(notebook.title)」？"
        case .merge(let source, let destination):
            return "合併「\(source.title)」到「\(destination.title)」？"
        }
    }
}

struct SidebarView: View {
    @EnvironmentObject private var appState: AppState

    @State private var filterText: String = ""
    @State private var activePrompt: SidebarPrompt?
    @State private var notebookConfirmation: NotebookConfirmation?
    @State private var isRootDropTargeted: Bool = false
    @State private var collapsedNotebooks: Set<String> = []
    @FocusState private var isTreeFocused: Bool

    private var trimmedFilter: String {
        filterText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var notesByNotebook: [String: [NoteSummary]] {
        let query = trimmedFilter
        let notebookIDs = Set(appState.notebooks.map(\.id))
        let notes = appState.notes.filter { note in
            let title = note.title.isEmpty ? "未命名筆記" : note.title
            return query.isEmpty || title.localizedCaseInsensitiveContains(query)
        }
        return Dictionary(grouping: notes) { note in
            notebookIDs.contains(note.notebook) ? note.notebook : ""
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            treeContent
            Divider()
            footerBar
        }
        .sheet(item: $activePrompt) { prompt in
            if case .moveNote(let note) = prompt {
                NotebookPickerSheet(note: note, notebooks: appState.notebooks) { notebook in
                    appState.moveNote(id: note.id, toNotebook: notebook)
                }
            } else if let fields = prompt.textFields {
                SidebarTextPromptSheet(fields: fields) { submittedValue in
                    handlePromptSubmit(prompt: prompt, value: submittedValue)
                }
            }
        }
        .alert(
            notebookConfirmation?.title ?? "",
            isPresented: Binding(
                get: { notebookConfirmation != nil },
                set: { if !$0 { notebookConfirmation = nil } }
            ),
            presenting: notebookConfirmation
        ) { confirmation in
            Button("取消", role: .cancel) {}
            switch confirmation {
            case .delete(let notebook, let noteIDs):
                Button("刪除筆記本", role: .destructive) {
                    appState.deleteNotebook(id: notebook.id, noteIDs: noteIDs)
                }
            case .merge(let source, let destination):
                Button("合併") {
                    appState.mergeNotebook(from: source.id, into: destination.id)
                }
            }
        } message: { confirmation in
            if case .delete(_, let noteIDs) = confirmation {
                Text("其中的 \(noteIDs.count) 則筆記將移到垃圾桶。")
            }
        }
        .onChange(of: appState.vaultPath) {
            collapsedNotebooks.removeAll()
            activePrompt = nil
            notebookConfirmation = nil
        }
    }

    // MARK: - Header

    private var headerBar: some View {
        HStack(spacing: 6) {
            HStack(spacing: 4) {
                Image(systemName: "magnifyingglass")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                TextField("篩選標題…", text: $filterText)
                    .textFieldStyle(.plain)
                    .font(.callout)

                if !filterText.isEmpty {
                    Button {
                        filterText = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help("清除篩選")
                    .accessibilityLabel("清除篩選")
                }
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 4)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Color(nsColor: .textBackgroundColor).opacity(0.7))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.1), lineWidth: 1)
            )

            Menu {
                Button {
                    appState.setTreeOrder(.title)
                } label: {
                    if appState.treeOrder == .title {
                        Label("依標題排序", systemImage: "checkmark")
                    } else {
                        Text("依標題排序")
                    }
                }

                Button {
                    appState.setTreeOrder(.created)
                } label: {
                    if appState.treeOrder == .created {
                        Label("依建立時間排序", systemImage: "checkmark")
                    } else {
                        Text("依建立時間排序")
                    }
                }

                Button {
                    appState.setTreeOrder(.modified)
                } label: {
                    if appState.treeOrder == .modified {
                        Label("依修改時間排序", systemImage: "checkmark")
                    } else {
                        Text("依修改時間排序")
                    }
                }
            } label: {
                Image(systemName: "arrow.up.arrow.down")
                    .font(.callout)
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help("排序方式")
            .accessibilityLabel("排序方式")

            Button {
                activePrompt = .newNotebook
            } label: {
                Image(systemName: "book.closed")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("新增筆記本")
            .accessibilityLabel("新增筆記本")

            Button {
                appState.createNote()
            } label: {
                Image(systemName: "square.and.pencil")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("新增筆記 (⌘N)")
            .accessibilityLabel("新增筆記")

            Button {
                appState.createBoard()
            } label: {
                Image(systemName: "rectangle.split.3x1")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("新增看板 (⌘⇧N)")
            .accessibilityLabel("新增看板")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
    }

    // MARK: - Tree Content

    private var treeContent: some View {
        let groups = notesByNotebook
        let notebooks = appState.notebooks.filter { trimmedFilter.isEmpty || groups[$0.id] != nil }

        return GeometryReader { geometry in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        LazyVStack(alignment: .leading, spacing: 2) {
                            if notebooks.isEmpty && groups.isEmpty {
                                if appState.isLoadingTree && appState.notes.isEmpty && appState.notebooks.isEmpty {
                                    ProgressView()
                                        .frame(maxWidth: .infinity)
                                        .padding(.top, 28)
                                } else {
                                    emptyTreePlaceholder
                                }
                            }
                            ForEach(notebooks, id: \.id) { notebook in
                                notebookSection(notebook, notes: groups[notebook.id] ?? [])
                            }
                            if let uncategorized = groups[""] {
                                notebookSection(nil, notes: uncategorized)
                            }
                        }
                        .padding(.top, 6)
                        emptyDropArea
                    }
                    .padding(.horizontal, 8)
                    .frame(minHeight: geometry.size.height)
                }
                .focusable()
                .focused($isTreeFocused)
                .onMoveCommand { direction in
                    let sectionIDs = notebooks.map(\.id) + [""]
                    let visibleNotes = sectionIDs
                        .filter { !trimmedFilter.isEmpty || !collapsedNotebooks.contains($0) }
                        .flatMap { groups[$0] ?? [] }
                    if let note = adjacentVisibleNote(direction, notes: visibleNotes) {
                        selectNote(note)
                        proxy.scrollTo(note.id)
                    }
                }
            }
        }
        .contentShape(Rectangle())
        .contextMenu {
            Button("新增筆記") {
                appState.createNote(in: "")
            }
            Button("新增看板") {
                appState.createBoard(in: "")
            }
            Button("新增筆記本") {
                activePrompt = .newNotebook
            }
            Divider()
            Button("在 Finder 中顯示") {
                appState.revealVaultInFinder()
            }
        }
    }

    private var emptyDropArea: some View {
        Rectangle()
            .fill(isRootDropTargeted ? Color.accentColor.opacity(0.08) : Color.clear)
            .frame(minHeight: 8)
            .contentShape(Rectangle())
            .dropDestination(for: String.self) { items, _ in
                let noteIDs = items.compactMap { DragPayload.parseNoteID(from: $0) }
                for noteID in noteIDs {
                    appState.moveNote(id: noteID, toNotebook: "")
                }
                return !noteIDs.isEmpty
            } isTargeted: { targeted in
                isRootDropTargeted = targeted
            }
    }

    private var emptyTreePlaceholder: some View {
        VStack(spacing: 8) {
            if trimmedFilter.isEmpty {
                Text("尚無筆記")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                Button("新增第一則筆記") {
                    appState.createNote()
                }
                .buttonStyle(.link)
                .font(.callout)

                Button("新增看板") {
                    appState.createBoard()
                }
                .buttonStyle(.link)
                .font(.callout)
            } else {
                Text("找不到符合「\(trimmedFilter)」的筆記")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 28)
    }

    // MARK: - Footer

    private var footerBar: some View {
        HStack(spacing: 8) {
            Button {
                appState.isShowingTrash = true
            } label: {
                Label("垃圾桶", systemImage: "trash")
                    .font(.callout)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            .help("檢視已刪除的筆記")

            Spacer()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    // MARK: - Helpers

    private func selectNote(_ note: NoteSummary) {
        isTreeFocused = true
        appState.openNote(note)
    }

    private func adjacentVisibleNote(_ direction: MoveCommandDirection, notes: [NoteSummary]) -> NoteSummary? {
        guard direction == .up || direction == .down else { return nil }
        guard let index = notes.firstIndex(where: { $0.id == appState.selectedTabID }) else {
            return direction == .up ? notes.last : notes.first
        }
        let target = index + (direction == .up ? -1 : 1)
        return notes.indices.contains(target) ? notes[target] : nil
    }

    private func notebookSection(_ notebook: NotebookInfo?, notes: [NoteSummary]) -> some View {
        NotebookSectionView(
            notebook: notebook,
            notes: notes,
            forceExpanded: !trimmedFilter.isEmpty,
            collapsedNotebooks: $collapsedNotebooks,
            onPrompt: { activePrompt = $0 },
            onConfirm: { notebookConfirmation = $0 },
            onOpenNote: selectNote
        )
    }

    private func handlePromptSubmit(prompt: SidebarPrompt, value: String) {
        switch prompt {
        case .newNotebook:
            appState.createNotebook(title: value)
        case .renameNote(let note):
            appState.renameNote(id: note.id, newTitle: value)
        case .renameNotebook(let notebook):
            appState.renameNotebook(id: notebook.id, title: value)
        case .moveNote:
            break
        }
    }
}

// MARK: - Notebook Section

private struct NotebookSectionView: View {
    @EnvironmentObject private var appState: AppState

    let notebook: NotebookInfo?
    let notes: [NoteSummary]
    let forceExpanded: Bool
    @Binding var collapsedNotebooks: Set<String>
    let onPrompt: (SidebarPrompt) -> Void
    let onConfirm: (NotebookConfirmation) -> Void
    let onOpenNote: (NoteSummary) -> Void

    @State private var isDropTargeted: Bool = false

    private var notebookID: String { notebook?.id ?? "" }

    private var expandedBinding: Binding<Bool> {
        Binding(
            get: { forceExpanded || !collapsedNotebooks.contains(notebookID) },
            set: { isExpanded in
                guard !forceExpanded else { return }
                if isExpanded {
                    collapsedNotebooks.remove(notebookID)
                } else {
                    collapsedNotebooks.insert(notebookID)
                }
            }
        )
    }

    var body: some View {
        DisclosureGroup(isExpanded: expandedBinding) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(notes, id: \.id) { note in
                    NoteRowView(note: note, onPrompt: onPrompt, onOpenNote: onOpenNote)
                        .id(note.id)
                }
            }
            .padding(.leading, 6)
        } label: {
            Group {
                if let notebook {
                    header.draggable(DragPayload.notebook(notebook.id)) {
                        Label(notebook.title, systemImage: "book.closed")
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                } else {
                    header
                }
            }
            .contextMenu {
                Button("新增筆記") {
                    appState.createNote(in: notebookID)
                }
                Button("新增看板") {
                    appState.createBoard(in: notebookID)
                }
                if let notebook {
                    Divider()
                    Button("重新命名筆記本") {
                        onPrompt(.renameNotebook(notebook))
                    }
                    Button("刪除筆記本…", role: .destructive) {
                        let noteIDs = Set(appState.notes.lazy.filter { $0.notebook == notebook.id }.map(\.id))
                        onConfirm(.delete(notebook, noteIDs))
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .dropDestination(for: String.self) { items, _ in
            if let notebook, items.count == 1,
               let sourceID = DragPayload.parseNotebookID(from: items[0]),
               sourceID != notebook.id,
               let source = appState.notebooks.first(where: { $0.id == sourceID }) {
                onConfirm(.merge(from: source, into: notebook))
                return true
            }

            let noteIDs = items.compactMap { DragPayload.parseNoteID(from: $0) }
            for noteID in noteIDs {
                appState.moveNote(id: noteID, toNotebook: notebookID)
            }
            return !noteIDs.isEmpty
        } isTargeted: { targeted in
            isDropTargeted = targeted
        }
    }

    private var header: some View {
        HStack(spacing: 6) {
            Image(systemName: expandedBinding.wrappedValue ? "book.fill" : "book.closed")
                .font(.callout)
                .foregroundStyle(.secondary)

            Text(notebook?.title ?? "未分類")
                .font(.callout)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(isDropTargeted ? Color.accentColor.opacity(0.22) : Color.clear)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .strokeBorder(
                    isDropTargeted ? Color.accentColor : Color.clear,
                    lineWidth: 1
                )
        )
    }
}

// MARK: - Note Row

private struct NoteRowView: View {
    @EnvironmentObject private var appState: AppState

    let note: NoteSummary
    let onPrompt: (SidebarPrompt) -> Void
    let onOpenNote: (NoteSummary) -> Void

    private var displayTitle: String {
        note.title.isEmpty ? "未命名筆記" : note.title
    }

    private var isSelected: Bool {
        appState.selectedTabID == note.id
    }

    private var isConflictCopy: Bool {
        note.title.contains("(衝突 ")
    }

    private var iconName: String {
        if isConflictCopy {
            return "exclamationmark.triangle.fill"
        }
        return note.isKanban ? "rectangle.split.3x1" : "doc.text"
    }

    var body: some View {
        // 不用 Button：macOS 的 Button 會吃掉滑鼠拖曳，.draggable 永遠拖不起來
        HStack(spacing: 6) {
            Image(systemName: iconName)
                .font(.callout)
                .accessibilityHidden(true)
                .foregroundStyle(
                    isConflictCopy
                        ? Color.orange
                        : (isSelected ? Color.accentColor : Color.secondary)
                )

            Text(displayTitle)
                .font(.callout)
                .foregroundStyle(isSelected ? Color.primary : Color.primary.opacity(0.9))
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(isSelected ? Color.accentColor.opacity(0.18) : Color.clear)
        )
        .onTapGesture {
            onOpenNote(note)
        }
        // 開啟「鍵盤導覽」時可用 Tab 移到此列、空白鍵開啟（與原本 Button 相同）；平常點擊不會搶走列表焦點
        .focusable(interactions: .activate)
        .onKeyPress(.space) {
            onOpenNote(note)
            return .handled
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction {
            onOpenNote(note)
        }
        .help(isConflictCopy ? "同步衝突副本：\(displayTitle)" : displayTitle)
        .draggable(DragPayload.note(note.id)) {
            Label(displayTitle, systemImage: note.isKanban ? "rectangle.split.3x1" : "doc.text")
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .contextMenu {
            Button("新增筆記") {
                appState.createNote(in: note.notebook)
            }
            Button("新增看板") {
                appState.createBoard(in: note.notebook)
            }
            Button("重新命名") {
                onPrompt(.renameNote(note))
            }
            Button("移至筆記本…") {
                onPrompt(.moveNote(note))
            }
            Divider()
            Button("在 Finder 中顯示") {
                appState.revealNoteInFinder(note)
            }
            Divider()
            Button("刪除（移到垃圾桶）", role: .destructive) {
                appState.deleteNote(id: note.id)
            }
        }
    }
}

private struct NotebookPickerSheet: View {
    let note: NoteSummary
    let notebooks: [NotebookInfo]
    let onMove: (String) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("移至筆記本")
                .font(.headline)
            List {
                destination("未分類", id: "")
                ForEach(notebooks, id: \.id) { notebook in
                    destination(notebook.title, id: notebook.id)
                }
            }

            HStack {
                Spacer()
                Button("取消", role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
            }
        }
        .padding(20)
        .frame(width: 340, height: 280)
    }

    private func destination(_ title: String, id: String) -> some View {
        Button(title) {
            onMove(id)
            dismiss()
        }
        .disabled(id == note.notebook)
    }
}

// MARK: - Text Prompt Sheet

private struct SidebarTextPromptSheet: View {
    let fields: SidebarPrompt.TextFields
    let onSubmit: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var text: String
    @FocusState private var isFocused: Bool

    init(fields: SidebarPrompt.TextFields, onSubmit: @escaping (String) -> Void) {
        self.fields = fields
        self.onSubmit = onSubmit
        self._text = State(initialValue: fields.initialValue)
    }

    private var canSubmit: Bool {
        !fields.requiresNonempty || !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(fields.title)
                .font(.headline)

            TextField(fields.placeholder, text: $text)
                .textFieldStyle(.roundedBorder)
                .focused($isFocused)
                .onSubmit {
                    submit()
                }

            HStack {
                Spacer()
                Button("取消", role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button(fields.confirm) {
                    submit()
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

    private func submit() {
        guard canSubmit else { return }
        dismiss()
        onSubmit(text)
    }
}
