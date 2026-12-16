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
            return ("New Notebook", "Notebook Name", "", "Create", false)
        case .renameNote(let note):
            return ("Rename Note", "New Title", note.title, "Rename", true)
        case .renameNotebook(let notebook):
            return ("Rename Notebook", "New Notebook Name", notebook.title, "Rename", false)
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
            return "Delete “\(notebook.title)”?"
        case .merge(let source, let destination):
            return "Merge “\(source.title)” into “\(destination.title)”?"
        }
    }
}

struct SidebarView: View {
    private struct SearchKey: Equatable {
        let query: String
        let notes: [NoteSummary]
        let vaultPath: String?
    }

    private enum FlatList: Equatable {
        case allNotes
        case kanban
    }

    @EnvironmentObject private var appState: AppState

    @State private var filterText: String = ""
    @State private var searchHits: [SearchHit] = []
    @State private var searchedQuery = ""
    @State private var activePrompt: SidebarPrompt?
    @State private var notebookConfirmation: NotebookConfirmation?
    @State private var isRootDropTargeted: Bool = false
    @State private var collapsedNotebooks: Set<String> = []
    @State private var flatList: FlatList?
    @FocusState private var isTreeFocused: Bool
    @FocusState private var isSearchFocused: Bool

    private var trimmedFilter: String {
        filterText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            shortcuts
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
            Button("Cancel", role: .cancel) {}
            switch confirmation {
            case .delete(let notebook, let noteIDs):
                Button("Delete Notebook", role: .destructive) {
                    appState.deleteNotebook(id: notebook.id, noteIDs: noteIDs)
                }
            case .merge(let source, let destination):
                Button("Merge") {
                    appState.mergeNotebook(from: source.id, into: destination.id)
                }
            }
        } message: { confirmation in
            if case .delete(_, let noteIDs) = confirmation {
                Text("\(noteIDs.count) \(noteIDs.count == 1 ? "note" : "notes") will move to Trash.")
            }
        }
        .onChange(of: appState.vaultPath) {
            searchHits = []
            searchedQuery = ""
            collapsedNotebooks.removeAll()
            flatList = nil
            activePrompt = nil
            notebookConfirmation = nil
        }
        .onChange(of: appState.searchFocusRequest) {
            // 側邊欄剛展開時，搜尋欄要到下一輪才能取得焦點
            Task { @MainActor in isSearchFocused = true }
        }
        .task(id: SearchKey(query: trimmedFilter, notes: appState.notes, vaultPath: appState.vaultPath)) {
            guard !trimmedFilter.isEmpty, let core = appState.core else {
                searchHits = []
                searchedQuery = ""
                return
            }
            try? await Task.sleep(nanoseconds: 200_000_000)
            guard !Task.isCancelled else { return }
            let query = trimmedFilter
            let result = try? await Task.detached(priority: .userInitiated) {
                try core.searchNotes(query: query, limit: 200)
            }.value
            guard !Task.isCancelled else { return }
            searchHits = result ?? []
            searchedQuery = query
        }
    }

    // MARK: - Header

    private var headerBar: some View {
        HStack(spacing: 6) {
            HStack(spacing: 4) {
                Image(systemName: "magnifyingglass")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                TextField("Search notes…", text: $filterText)
                    .textFieldStyle(.plain)
                    .font(.callout)
                    .accessibilityLabel("Search notes")
                    .focused($isSearchFocused)

                if !filterText.isEmpty {
                    Button {
                        filterText = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help("Clear Filter")
                    .accessibilityLabel("Clear Filter")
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
                        Label("Sort by Title", systemImage: "checkmark")
                    } else {
                        Text("Sort by Title")
                    }
                }

                Button {
                    appState.setTreeOrder(.created)
                } label: {
                    if appState.treeOrder == .created {
                        Label("Sort by Date Created", systemImage: "checkmark")
                    } else {
                        Text("Sort by Date Created")
                    }
                }

                Button {
                    appState.setTreeOrder(.modified)
                } label: {
                    if appState.treeOrder == .modified {
                        Label("Sort by Date Modified", systemImage: "checkmark")
                    } else {
                        Text("Sort by Date Modified")
                    }
                }
            } label: {
                Image(systemName: "arrow.up.arrow.down")
                    .font(.callout)
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .disabled(flatList != nil)
            .help("Sort Options")
            .accessibilityLabel("Sort Options")

            Button {
                activePrompt = .newNotebook
            } label: {
                Image(systemName: "book.closed")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("New Notebook")
            .accessibilityLabel("New Notebook")

            Button {
                appState.createNote()
            } label: {
                Image(systemName: "square.and.pencil")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("New Note (⌘N)")
            .accessibilityLabel("New Note")

            Button {
                appState.createBoard()
            } label: {
                Image(systemName: "rectangle.split.3x1")
                    .font(.callout)
            }
            .buttonStyle(.borderless)
            .help("New Kanban Board (⌘⇧N)")
            .accessibilityLabel("New Kanban Board")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
    }

    // MARK: - Tree Content

    private var shortcuts: some View {
        VStack(spacing: 2) {
            shortcutRow("All Notes", icon: "doc.on.doc", isSelected: flatList == .allNotes) {
                flatList = flatList == .allNotes ? nil : .allNotes
            }
            shortcutRow("Kanban", icon: "rectangle.split.3x1", isSelected: flatList == .kanban) {
                flatList = flatList == .kanban ? nil : .kanban
            }
            ForEach([TabMode.todo, .calendar], id: \.self) { mode in
                shortcutRow(
                    mode.shortcutTitle ?? "", icon: mode.shortcutIcon ?? "",
                    isSelected: appState.selectedTab?.mode == mode
                ) {
                    appState.openShortcut(mode)
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Shortcuts")
    }

    private func shortcutRow(_ title: String, icon: String, isSelected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .foregroundStyle(isSelected ? Color.accentColor : Color.secondary)
                    .accessibilityHidden(true)
                Text(title)
                Spacer(minLength: 0)
            }
            .font(.callout)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
            .background(
                isSelected ? Color.accentColor.opacity(0.18) : Color.clear,
                in: RoundedRectangle(cornerRadius: 6)
            )
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    @ViewBuilder
    private var treeContent: some View {
        if trimmedFilter.isEmpty {
            notebookTree
        } else {
            searchContent
        }
    }

    private var notebookTree: some View {
        let notebookIDs = Set(appState.notebooks.map(\.id))
        let groups = Dictionary(grouping: appState.notes) { notebookIDs.contains($0.notebook) ? $0.notebook : "" }
        let notebooks = appState.notebooks
        let flatNotes = flatList.map { mode in
            appState.notes.filter { mode == .allNotes || $0.isKanban }
                .sorted {
                    if $0.isPinned != $1.isPinned { return $0.isPinned }
                    if $0.modifiedUnix != $1.modifiedUnix { return $0.modifiedUnix > $1.modifiedUnix }
                    if $0.title != $1.title { return $0.title < $1.title }
                    return $0.id < $1.id
                }
        }

        return GeometryReader { geometry in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(spacing: 0) {
                        LazyVStack(alignment: .leading, spacing: 2) {
                            if let flatNotes {
                                if flatNotes.isEmpty {
                                    emptyTreePlaceholder
                                }
                                ForEach(flatNotes, id: \.id) { note in
                                    NoteRowView(note: note, onPrompt: { activePrompt = $0 }, onOpenNote: selectNote)
                                        .id(note.id)
                                }
                                Divider().padding(.vertical, 4)
                            } else if notebooks.isEmpty && groups.isEmpty {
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
                            if groups[""] != nil || flatList != nil {
                                notebookSection(nil, notes: groups[""] ?? [])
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
                    let visibleNotes = flatNotes ?? sectionIDs
                        .filter { !collapsedNotebooks.contains($0) }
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
            Button("New Note") {
                appState.createNote(in: "")
            }
            Button("New Kanban Board") {
                appState.createBoard(in: "")
            }
            Button("New Notebook") {
                activePrompt = .newNotebook
            }
            Divider()
            Button("Show in Finder") {
                appState.revealVaultInFinder()
            }
        }
    }

    private var searchContent: some View {
        // 用列表裡的最新摘要，改名立即更新，刪除立即消失
        let notesByID = Dictionary(uniqueKeysWithValues: appState.notes.map { ($0.id, $0) })
        let hits = searchHits.compactMap { hit in
            notesByID[hit.note.id].map { SearchHit(note: $0, snippet: hit.snippet) }
        }
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(hits, id: \.note.id) { hit in
                        NoteRowView(
                            note: hit.note,
                            searchDetail: (appState.notebookTitle(for: hit.note.notebook) ?? "Unfiled", hit.snippet),
                            onPrompt: { activePrompt = $0 },
                            onOpenNote: selectNote
                        )
                        .id(hit.note.id)
                    }
                    if hits.isEmpty && searchedQuery == trimmedFilter {
                        Text("No notes match “\(trimmedFilter)”")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .padding(8)
                    }
                }
                .padding(8)
            }
            .focusable()
            .focused($isTreeFocused)
            .onMoveCommand { direction in
                if let note = adjacentVisibleNote(direction, notes: hits.map(\.note)) {
                    selectNote(note)
                    proxy.scrollTo(note.id)
                }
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
            Text(flatList == .kanban ? "No kanban boards" : "No notes")
                .font(.callout)
                .foregroundStyle(.secondary)
            if flatList != .kanban {
                Button("New Note") {
                    appState.createNote()
                }
                .buttonStyle(.link)
                .font(.callout)
            }

            Button("New Kanban Board") {
                appState.createBoard()
            }
            .buttonStyle(.link)
            .font(.callout)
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
                Label("Trash", systemImage: "trash")
                    .font(.callout)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            .help("View deleted notes")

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
            onReturnToGrouped: flatList == nil ? nil : {
                collapsedNotebooks.remove(notebook?.id ?? "")
                flatList = nil
            },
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
    let onReturnToGrouped: (() -> Void)?
    @Binding var collapsedNotebooks: Set<String>
    let onPrompt: (SidebarPrompt) -> Void
    let onConfirm: (NotebookConfirmation) -> Void
    let onOpenNote: (NoteSummary) -> Void

    @State private var isDropTargeted: Bool = false

    private var notebookID: String { notebook?.id ?? "" }

    private var expandedBinding: Binding<Bool> {
        Binding(
            get: { onReturnToGrouped == nil && !collapsedNotebooks.contains(notebookID) },
            set: { isExpanded in
                if let onReturnToGrouped {
                    onReturnToGrouped()
                    return
                }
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
                Button("New Note") {
                    appState.createNote(in: notebookID)
                }
                Button("New Kanban Board") {
                    appState.createBoard(in: notebookID)
                }
                if let notebook {
                    Divider()
                    Button("Rename Notebook") {
                        onPrompt(.renameNotebook(notebook))
                    }
                    Button("Delete Notebook…", role: .destructive) {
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

    @ViewBuilder
    private var header: some View {
        let label = HStack(spacing: 6) {
            Image(systemName: expandedBinding.wrappedValue ? "book.fill" : "book.closed")
                .font(.callout)
                .foregroundStyle(.secondary)

            Text(notebook?.title ?? "Unfiled")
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

        if let onReturnToGrouped {
            label
                .onTapGesture { onReturnToGrouped() }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { onReturnToGrouped() }
        } else {
            label
        }
    }
}

// MARK: - Note Row

private struct NoteRowView: View {
    @EnvironmentObject private var appState: AppState

    let note: NoteSummary
    var searchDetail: (notebook: String, snippet: String)? = nil
    let onPrompt: (SidebarPrompt) -> Void
    let onOpenNote: (NoteSummary) -> Void

    private var displayTitle: String {
        note.title.isEmpty ? "Untitled Note" : note.title
    }

    private var isSelected: Bool {
        appState.selectedTabID == note.id
    }

    private var isConflictCopy: Bool {
        // \z 確保英文標記位於標題的絕對結尾。
        note.title.range(
            of: #"\(conflict [0-9]{4}-[0-9]{2}-[0-9]{2}\)\z|\(衝突 [0-9]{4}-[0-9]{2}-[0-9]{2}\)"#,
            options: .regularExpression
        ) != nil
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

            VStack(alignment: .leading, spacing: 2) {
                Text(displayTitle)
                    .font(.callout)
                    .foregroundStyle(isSelected ? Color.primary : Color.primary.opacity(0.9))
                    .lineLimit(1)
                    .truncationMode(.tail)
                if let searchDetail {
                    Text(searchDetail.notebook)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                    if !searchDetail.snippet.isEmpty {
                        Text(searchDetail.snippet)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
            }

            Spacer(minLength: 0)
            if note.isPinned {
                Image(systemName: "pin.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Pinned")
            }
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
        .help(isConflictCopy ? "Sync conflict copy: \(displayTitle)" : displayTitle)
        .draggable(DragPayload.note(note.id)) {
            Label(displayTitle, systemImage: note.isKanban ? "rectangle.split.3x1" : "doc.text")
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .contextMenu {
            Button("New Note") {
                appState.createNote(in: note.notebook)
            }
            Button("New Kanban Board") {
                appState.createBoard(in: note.notebook)
            }
            Button("Rename") {
                onPrompt(.renameNote(note))
            }
            Button(note.isPinned ? "Unpin" : "Pin") {
                appState.setNotePinned(id: note.id, pinned: !note.isPinned)
            }
            Button("Move to Notebook…") {
                onPrompt(.moveNote(note))
            }
            Divider()
            Button("Show in Finder") {
                appState.revealNoteInFinder(note)
            }
            Divider()
            Button("Move to Trash", role: .destructive) {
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
            Text("Move to Notebook")
                .font(.headline)
            List {
                destination("Unfiled", id: "")
                ForEach(notebooks, id: \.id) { notebook in
                    destination(notebook.title, id: notebook.id)
                }
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) {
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
                Button("Cancel", role: .cancel) {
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
