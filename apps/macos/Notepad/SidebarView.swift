import SwiftUI

private enum SidebarPrompt: Identifiable {
    case newFolder(parentPath: String)
    case renameNote(NoteSummary)
    case renameFolder(FolderNode)
    case moveNote(NoteSummary)

    var id: String {
        switch self {
        case .newFolder(let parentPath):
            return "newFolder:\(parentPath)"
        case .renameNote(let note):
            return "renameNote:\(note.id)"
        case .renameFolder(let folder):
            return "renameFolder:\(folder.path)"
        case .moveNote(let note):
            return "moveNote:\(note.id)"
        }
    }

    typealias TextFields = (title: String, placeholder: String, initialValue: String, confirm: String)

    var textFields: TextFields? {
        switch self {
        case .newFolder:
            return ("新增筆記本", "輸入筆記本名稱", "", "建立")
        case .renameNote(let note):
            return ("重新命名筆記", "輸入新標題", note.title, "重新命名")
        case .renameFolder(let folder):
            return ("重新命名筆記本", "輸入新筆記本名稱", folder.name, "重新命名")
        case .moveNote:
            return nil
        }
    }
}

struct SidebarView: View {
    @EnvironmentObject private var appState: AppState

    @State private var filterText: String = ""
    @State private var activePrompt: SidebarPrompt?
    @State private var isRootDropTargeted: Bool = false
    @State private var collapsedFolders: Set<String> = []
    @FocusState private var isTreeFocused: Bool

    private var trimmedFilter: String {
        filterText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var displayedTree: FolderNode? {
        guard let root = appState.tree else { return nil }
        if trimmedFilter.isEmpty {
            return root
        }
        return filterFolder(root, query: trimmedFilter)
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
                FolderPickerSheet(note: note, root: appState.tree) { folder in
                    handlePromptSubmit(prompt: prompt, value: folder)
                }
            } else if let fields = prompt.textFields {
                SidebarTextPromptSheet(fields: fields) { submittedValue in
                    handlePromptSubmit(prompt: prompt, value: submittedValue)
                }
            }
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
                activePrompt = .newFolder(parentPath: "")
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
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if let root = displayedTree {
                        if root.folders.isEmpty && root.notes.isEmpty {
                            emptyTreePlaceholder
                        } else {
                            ForEach(root.folders, id: \.path) { folder in
                                FolderBranchView(
                                    folder: folder,
                                    forceExpanded: !trimmedFilter.isEmpty,
                                    collapsedFolders: $collapsedFolders,
                                    onPrompt: { activePrompt = $0 },
                                    onOpenNote: selectNote
                                )
                            }

                            if !root.notes.isEmpty {
                                FolderBranchView(
                                    folder: FolderNode(name: "未分類", path: "", folders: [], notes: root.notes),
                                    forceExpanded: !trimmedFilter.isEmpty,
                                    collapsedFolders: $collapsedFolders,
                                    onPrompt: { activePrompt = $0 },
                                    onOpenNote: selectNote
                                )
                            }
                        }
                    } else if appState.isLoadingTree {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .padding(.top, 28)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .focusable()
            .focused($isTreeFocused)
            .onMoveCommand { direction in
                if let note = adjacentVisibleNote(direction) {
                    selectNote(note)
                    proxy.scrollTo(note.id)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(
            isRootDropTargeted
                ? Color.accentColor.opacity(0.08)
                : Color.clear
        )
        .dropDestination(for: String.self) { items, _ in
            var movedAny = false
            for payload in items {
                if let noteID = DragPayload.parseNoteID(from: payload) {
                    appState.moveNote(id: noteID, toFolder: "")
                    movedAny = true
                }
            }
            return movedAny
        } isTargeted: { targeted in
            isRootDropTargeted = targeted
        }
        .contextMenu {
            Button("新增筆記") {
                appState.createNote(in: "")
            }
            Button("新增看板") {
                appState.createBoard(in: "")
            }
            Button("新增筆記本") {
                activePrompt = .newFolder(parentPath: "")
            }
            Divider()
            Button("在 Finder 中顯示") {
                appState.revealVaultInFinder()
            }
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

    private func adjacentVisibleNote(_ direction: MoveCommandDirection) -> NoteSummary? {
        guard let root = displayedTree, direction == .up || direction == .down else { return nil }
        let notes = visibleNotes(in: root)
        guard let index = notes.firstIndex(where: { $0.id == appState.selectedTabID }) else {
            return direction == .up ? notes.last : notes.first
        }
        let target = index + (direction == .up ? -1 : 1)
        return notes.indices.contains(target) ? notes[target] : nil
    }

    private func visibleNotes(in folder: FolderNode) -> [NoteSummary] {
        let children = folder.folders.filter { !trimmedFilter.isEmpty || !collapsedFolders.contains($0.path) }
        return children.flatMap { visibleNotes(in: $0) } + ((folder.path.isEmpty && collapsedFolders.contains("") && trimmedFilter.isEmpty) ? [] : folder.notes)
    }

    private func filterFolder(_ folder: FolderNode, query: String) -> FolderNode? {
        let matchedNotes = folder.notes.filter { note in
            let title = note.title.isEmpty ? "未命名筆記" : note.title
            return title.localizedCaseInsensitiveContains(query)
        }
        let matchedFolders = folder.folders.compactMap { child in
            filterFolder(child, query: query)
        }

        if !matchedNotes.isEmpty || !matchedFolders.isEmpty || folder.path.isEmpty {
            return FolderNode(
                name: folder.name,
                path: folder.path,
                folders: matchedFolders,
                notes: matchedNotes
            )
        }
        return nil
    }

    private func handlePromptSubmit(prompt: SidebarPrompt, value: String) {
        switch prompt {
        case .newFolder(let parentPath):
            appState.createFolder(in: parentPath, name: value)
        case .renameNote(let note):
            appState.renameNote(id: note.id, newTitle: value)
        case .renameFolder(let folder):
            appState.renameFolder(path: folder.path, newName: value)
        case .moveNote(let note):
            appState.moveNote(id: note.id, toFolder: value)
        }
    }
}

// MARK: - Recursive Folder Row

private struct FolderBranchView: View {
    @EnvironmentObject private var appState: AppState

    let folder: FolderNode
    let forceExpanded: Bool
    @Binding var collapsedFolders: Set<String>
    let onPrompt: (SidebarPrompt) -> Void
    let onOpenNote: (NoteSummary) -> Void

    @State private var isDropTargeted: Bool = false

    private var expandedBinding: Binding<Bool> {
        Binding(
            get: { forceExpanded || !collapsedFolders.contains(folder.path) },
            set: { isExpanded in
                guard !forceExpanded else { return }
                if isExpanded {
                    collapsedFolders.remove(folder.path)
                } else {
                    collapsedFolders.insert(folder.path)
                }
            }
        )
    }

    private var isEmptyOnDisk: Bool {
        guard folder.folders.isEmpty, folder.notes.isEmpty, let vaultPath = appState.vaultPath else {
            return false
        }
        let url = URL(fileURLWithPath: vaultPath, isDirectory: true)
            .appendingPathComponent(folder.path, isDirectory: true)
        return (try? FileManager.default.contentsOfDirectory(atPath: url.path))?.isEmpty == true
    }

    var body: some View {
        DisclosureGroup(isExpanded: expandedBinding) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(folder.folders, id: \.path) { childFolder in
                    FolderBranchView(
                        folder: childFolder,
                        forceExpanded: forceExpanded,
                        collapsedFolders: $collapsedFolders,
                        onPrompt: onPrompt,
                        onOpenNote: onOpenNote
                    )
                }

                ForEach(folder.notes, id: \.id) { note in
                    NoteRowView(
                        note: note,
                        onPrompt: onPrompt,
                        onOpenNote: onOpenNote
                    )
                    .id(note.id)
                }
            }
            .padding(.leading, 6)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: expandedBinding.wrappedValue ? "book.fill" : "book.closed")
                    .font(.callout)
                    .foregroundStyle(.secondary)

                Text(folder.name)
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
            .dropDestination(for: String.self) { items, _ in
                var movedAny = false
                for payload in items {
                    if let noteID = DragPayload.parseNoteID(from: payload) {
                        appState.moveNote(id: noteID, toFolder: folder.path)
                        movedAny = true
                    }
                }
                return movedAny
            } isTargeted: { targeted in
                isDropTargeted = targeted
            }
            .contextMenu {
                Button("新增筆記") {
                    appState.createNote(in: folder.path)
                }
                Button("新增看板") {
                    appState.createBoard(in: folder.path)
                }
                if !folder.path.isEmpty {
                    Button("重新命名") {
                        onPrompt(.renameFolder(folder))
                    }
                }
                Divider()
                Button("在 Finder 中顯示") {
                    appState.revealFolderInFinder(folder)
                }
                Divider()
                if !folder.path.isEmpty {
                    Button("刪除筆記本", role: .destructive) {
                        appState.deleteFolder(path: folder.path)
                    }
                    .disabled(!isEmptyOnDisk)
                }
            }
        }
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
        Button {
            onOpenNote(note)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: iconName)
                    .font(.callout)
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
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .help(isConflictCopy ? "同步衝突副本：\(displayTitle)" : displayTitle)
        .draggable(DragPayload.note(note.id)) {
            Label(displayTitle, systemImage: note.isKanban ? "rectangle.split.3x1" : "doc.text")
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .contextMenu {
            Button("新增筆記") {
                appState.createNote(in: note.folder)
            }
            Button("新增看板") {
                appState.createBoard(in: note.folder)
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

private struct FolderPickerSheet: View {
    let note: NoteSummary
    let root: FolderNode?
    let onMove: (String) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("移至筆記本")
                .font(.headline)
            List(root.map { folders(in: $0) } ?? [], id: \.path) { folder in
                Button(folder.path.isEmpty ? "未分類" : folder.path) {
                    onMove(folder.path)
                    dismiss()
                }
                .disabled(folder.path == note.folder)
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

    private func folders(in folder: FolderNode) -> [FolderNode] {
        [folder] + folder.folders.flatMap { folders(in: $0) }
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
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(fields.title)
                .font(.headline)

            TextField(fields.placeholder, text: $text)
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

                Button(fields.confirm) {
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
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        onSubmit(trimmed)
        dismiss()
    }
}
