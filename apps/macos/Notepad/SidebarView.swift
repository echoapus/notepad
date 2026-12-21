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

    var textFields: SidebarTextPromptSheet.Fields? {
        switch self {
        case .newNotebook:
            return ("New Notebook", "Notebook Name", "", "Create", false)
        case .renameNote(let note):
            return SidebarTextPromptSheet.renameNoteFields(title: note.title)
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

/// 側欄與行事曆共用的筆記順序
enum NoteOrder {
    /// 與 Finder 相同的標題順序（不分大小寫）；相同時回 nil
    static func title(_ a: String, _ b: String) -> Bool? {
        switch a.localizedStandardCompare(b) {
        case .orderedAscending: return true
        case .orderedDescending: return false
        case .orderedSame: return nil
        }
    }

    static func sorted(_ notes: [NoteSummary], by order: TreeOrder) -> [NoteSummary] {
        let creationDates = order == .created ? VaultDates.creationDates(notes) : [:]
        return notes.sorted { a, b in
            switch order {
            case .title:
                if let isBefore = title(a.title, b.title) { return isBefore }
            case .created:
                let left = creationDates[a.id] ?? .distantPast
                let right = creationDates[b.id] ?? .distantPast
                if left != right { return left < right }
            case .modified:
                if a.modifiedUnix != b.modifiedUnix { return a.modifiedUnix > b.modifiedUnix }
                if let isBefore = title(a.title, b.title) { return isBefore }
            }
            return a.path < b.path
        }
    }
}

private struct SidebarGroup: Identifiable {
    let id: String
    let title: String
    let icon: String
    let notebook: NotebookInfo?
    let notes: [NoteSummary]

    static let pinnedID = "pinned"
    static let unfiledID = "unfiled"

    var destination: String? {
        id == Self.pinnedID ? nil : notebook?.id ?? ""
    }

    static func groups(
        notebooks: [NotebookInfo], notes: [NoteSummary], order: TreeOrder, kanbanOnly: Bool
    ) -> [SidebarGroup] {
        let sorted = NoteOrder.sorted(notes.filter { !kanbanOnly || $0.isKanban }, by: order)
        let grouped = Dictionary(grouping: sorted, by: \.notebook)
        let pinned = sorted.filter(\.isPinned)
        var result: [SidebarGroup] = []
        if !pinned.isEmpty {
            result.append(SidebarGroup(id: pinnedID, title: "Pinned", icon: "pin.fill", notebook: nil, notes: pinned))
        }
        for notebook in notebooks.sorted(by: { NoteOrder.title($0.title, $1.title) ?? ($0.id < $1.id) }) {
            let children = grouped[notebook.id] ?? []
            if !kanbanOnly || !children.isEmpty {
                result.append(SidebarGroup(
                    id: "notebook:\(notebook.id)", title: notebook.title, icon: "folder",
                    notebook: notebook, notes: children
                ))
            }
        }
        let unfiled = grouped[""] ?? []
        result.append(SidebarGroup(id: unfiledID, title: "Unfiled", icon: "tray", notebook: nil, notes: unfiled))
        return result
    }
}

private enum SidebarTreeRow: Hashable {
    case group(String)
    case note(group: String, id: String)
}

struct SidebarView: View {
    private struct SearchKey: Equatable {
        let query: String
        let notes: [NoteSummary]
        let vaultPath: String?
    }

    @EnvironmentObject private var appState: AppState
    @AppStorage("notepad.sidebar.collapsedIDs") private var collapsedJSON = "[]"
    @State private var kanbanOnly = false
    @State private var showSkippedFiles = false
    @State private var treeSelection: SidebarTreeRow?

    @State private var filterText = ""
    @State private var searchHits: [SearchHit] = []
    @State private var searchedQuery = ""
    @State private var activePrompt: SidebarPrompt?
    @State private var notebookConfirmation: NotebookConfirmation?
    @State private var showWindowsIncompatibleFiles = false
    @FocusState private var isListFocused: Bool
    @Environment(\.controlActiveState) private var controlActiveState
    @FocusState private var isSearchFocused: Bool

    private var skippedFilesNotice: some View {
        Button {
            showSkippedFiles = true
        } label: {
            Label(
                appState.skippedFiles.count == 1 ? "1 file couldn’t be opened" : "\(appState.skippedFiles.count) files couldn’t be opened",
                systemImage: "exclamationmark.triangle"
            )
                .font(.caption)
                .foregroundStyle(Color("SidebarMuted"))
        }
        .buttonStyle(.plain)
        .popover(isPresented: $showSkippedFiles) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(appState.skippedFiles, id: \.path) { file in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(file.path)
                                .font(.callout)
                                .textSelection(.enabled)
                            Text(skippedReason(file.reason))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Button("Show in Finder") {
                                appState.revealFileInFinder(file.path)
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .frame(width: 340, height: min(320, CGFloat(appState.skippedFiles.count) * 100))
        }
    }

    private func skippedReason(_ reason: SkipReason) -> String {
        switch reason {
        case .notUtf8: return "Not UTF-8"
        case .unreadable: return "Could not read file"
        case .duplicate: return "Duplicate note ID"
        }
    }

    private var windowsIncompatibleNotice: some View {
        Button {
            showWindowsIncompatibleFiles = true
        } label: {
            Label(
                appState.windowsIncompatiblePaths.count == 1
                    ? "1 item can’t sync to Windows"
                    : "\(appState.windowsIncompatiblePaths.count) items can’t sync to Windows",
                systemImage: "exclamationmark.triangle"
            )
                .font(.caption)
                .foregroundStyle(Color("SidebarMuted"))
        }
        .buttonStyle(.plain)
        .popover(isPresented: $showWindowsIncompatibleFiles) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Rename these files or folders to sync with Windows. Names can’t end with a period or space, contain < > : \" / \\ | ? *, or be reserved names like CON or NUL.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    ForEach(appState.windowsIncompatiblePaths, id: \.self) { path in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(path)
                                .font(.callout)
                                .textSelection(.enabled)
                            Button("Show in Finder") {
                                appState.revealFileInFinder(path)
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .frame(width: 340, height: min(320, 80 + CGFloat(appState.windowsIncompatiblePaths.count) * 64))
        }
    }

    private var trimmedFilter: String {
        filterText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(spacing: 8) {
            headerBar
            searchField
            shortcutBar
            if trimmedFilter.isEmpty {
                if kanbanOnly && !appState.notes.contains(where: \.isKanban) {
                    ContentUnavailableView {
                        Label("No Kanban Boards", systemImage: "rectangle.split.3x1")
                    } actions: {
                        Button("New Kanban Board") {
                            appState.createBoard()
                        }
                    }
                    .frame(maxHeight: .infinity)
                } else {
                    noteTree
                }
            } else {
                noteList
            }
            if !appState.skippedFiles.isEmpty {
                skippedFilesNotice
            }
            if !appState.windowsIncompatiblePaths.isEmpty {
                windowsIncompatibleNotice
            }
            HStack(spacing: 4) {
                trashButton
                SyncStatusButton()
            }
        }
        .padding(10)
        .background(Color("SidebarBackground").ignoresSafeArea())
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
            kanbanOnly = false
            treeSelection = nil
            activePrompt = nil
            notebookConfirmation = nil
        }
        .onChange(of: appState.searchFocusRequest) {
            // 側邊欄剛展開時，搜尋欄要到下一輪才能取得焦點
            Task { @MainActor in isSearchFocused = true }
        }
        .task(id: SearchKey(query: trimmedFilter, notes: appState.notes, vaultPath: appState.vaultPath)) {
            let query = trimmedFilter
            guard !query.isEmpty, let core = appState.core else {
                searchHits = []
                searchedQuery = ""
                return
            }
            try? await Task.sleep(nanoseconds: 200_000_000)
            guard !Task.isCancelled else { return }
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
        HStack(spacing: 8) {
            Text("Notes")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(Color("SidebarInk"))
            Spacer(minLength: 0)

            Menu {
                Menu("Sort By") {
                    sortMenuItem("Title", order: .title)
                    sortMenuItem("Date Created", order: .created)
                    sortMenuItem("Date Modified", order: .modified)
                }
                Divider()
                Button("New Notebook…") {
                    activePrompt = .newNotebook
                }
                Button("New Kanban Board") {
                    appState.createBoard()
                }
                Button("Show in Finder") {
                    appState.revealVaultInFinder()
                }
            } label: {
                Image(systemName: "arrow.up.arrow.down")
                    .foregroundStyle(Color("SidebarMuted"))
                    .frame(width: 30, height: 30)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .accessibilityLabel("Note Options")
            .help("Note Options")

            Button {
                if kanbanOnly {
                    appState.createBoard()
                } else {
                    appState.createNote()
                }
            } label: {
                Image(systemName: kanbanOnly ? "rectangle.split.3x1" : "square.and.pencil")
                    .font(.system(size: 16))
                    .foregroundStyle(Color.accentColor)
                    .frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help(kanbanOnly ? "New Kanban Board" : "New Note")
            .accessibilityLabel(kanbanOnly ? "New Kanban Board" : "New Note")
        }
        .padding(.leading, 5)
    }

    @ViewBuilder
    private func notebookActions(_ notebook: NotebookInfo) -> some View {
        Button("New Note in Notebook") {
            appState.selectedNotebookID = notebook.id
            appState.createNote()
        }
        Button("Rename Notebook…") {
            activePrompt = .renameNotebook(notebook)
        }
        Menu("Merge Into…") {
            ForEach(appState.notebooks.filter { $0.id != notebook.id }, id: \.id) { destination in
                Button(destination.title) {
                    notebookConfirmation = .merge(from: notebook, into: destination)
                }
            }
        }
        .disabled(appState.notebooks.count < 2)

        Button("Delete Notebook…", role: .destructive) {
            confirmDeleteNotebook(notebook)
        }
    }

    @ViewBuilder
    private func groupActions(_ group: SidebarGroup) -> some View {
        if let notebook = group.notebook {
            notebookActions(notebook)
        } else if group.destination != nil {
            Button("New Note in Unfiled") {
                appState.selectedNotebookID = ""
                appState.createNote()
            }
        }
    }

    private func deletableNotebook(_ groups: [SidebarGroup]) -> NotebookInfo? {
        guard case .group(let id) = treeSelection else { return nil }
        return groups.first { $0.id == id }?.notebook
    }

    private func confirmDeleteNotebook(_ notebook: NotebookInfo) {
        let noteIDs = Set(appState.notes.lazy.filter { $0.notebook == notebook.id }.map(\.id))
        notebookConfirmation = .delete(notebook, noteIDs)
    }

    private func sortMenuItem(_ title: String, order: TreeOrder) -> some View {
        Button {
            appState.setTreeOrder(order)
        } label: {
            checkedMenuLabel(title, isSelected: appState.treeOrder == order)
        }
        .accessibilityAddTraits(appState.treeOrder == order ? .isSelected : [])
    }

    @ViewBuilder
    private func checkedMenuLabel(_ title: String, isSelected: Bool) -> some View {
        if isSelected {
            Label(title, systemImage: "checkmark")
        } else {
            Text(title)
        }
    }

    private var searchField: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Color("SidebarMuted"))
                .accessibilityHidden(true)

            TextField("Search", text: $filterText)
                .textFieldStyle(.plain)
                .foregroundStyle(Color("SidebarInk"))
                .accessibilityLabel("Search")
                .focused($isSearchFocused)

            if !filterText.isEmpty {
                Button {
                    filterText = ""
                    isSearchFocused = true
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(Color("SidebarMuted"))
                }
                .buttonStyle(.borderless)
                .help("Clear Search")
                .accessibilityLabel("Clear Search")
            }
        }
        .font(.callout)
        .padding(.horizontal, 9)
        .frame(height: 34)
        .background(Color("SidebarSearchBackground"), in: RoundedRectangle(cornerRadius: 9))
    }

    private var shortcutBar: some View {
        ViewThatFits(in: .horizontal) {
            shortcutButtons(showTitles: true)
            shortcutButtons(showTitles: false)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Shortcuts")
    }

    private func shortcutButtons(showTitles: Bool) -> some View {
        HStack(spacing: 4) {
            shortcutButton(
                TabMode.calendar.shortcutTitle ?? "", icon: TabMode.calendar.shortcutIcon ?? "",
                isSelected: appState.selectedTab?.mode == .calendar && !kanbanOnly, showTitle: showTitles
            ) {
                // Kanban 是篩選，開 Calendar 時關掉，避免兩顆按鈕同時亮著。
                kanbanOnly = false
                appState.openShortcut(.calendar)
            }
            shortcutButton(
                "Kanban",
                icon: kanbanOnly
                    ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle",
                help: kanbanOnly ? "Show All Notes" : "Show Only Kanban Boards",
                isSelected: kanbanOnly, showTitle: showTitles
            ) {
                kanbanOnly.toggle()
                filterText = ""
                treeSelection = nil
            }
        }
    }

    private func shortcutButton(
        _ title: String, icon: String, help: String? = nil, isSelected: Bool, showTitle: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(systemName: icon)
                    .font(.system(size: 16))
                    .accessibilityHidden(true)
                if showTitle {
                    Text(title)
                        .font(.caption)
                        .fixedSize(horizontal: true, vertical: false)
                }
            }
            .foregroundStyle(isSelected ? Color.accentColor : Color("SidebarMuted"))
            .padding(.horizontal, 6)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity)
            .background(
                isSelected ? Color("SidebarSelection") : .clear,
                in: RoundedRectangle(cornerRadius: 9)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help ?? title)
        .accessibilityLabel(Text(title))
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    // MARK: - Note List

    private var collapsedIDs: Set<String> {
        (try? JSONDecoder().decode(Set<String>.self, from: Data(collapsedJSON.utf8))) ?? []
    }

    private func setExpanded(_ expanded: Bool, group: SidebarGroup) {
        var collapsed = collapsedIDs
        if expanded {
            collapsed.remove(group.id)
        } else {
            collapsed.insert(group.id)
        }
        if let data = try? JSONEncoder().encode(collapsed.sorted()),
           let json = String(data: data, encoding: .utf8) {
            collapsedJSON = json
        }
    }

    /// List 只在取得焦點且視窗作用中時用強調色當選取底色，這時文字與圖示要改用強調色上的前景色
    private func isHighlighted(_ row: SidebarTreeRow) -> Bool {
        treeSelection == row && isListFocused && controlActiveState == .key
    }

    private var noteTree: some View {
        let groups = SidebarGroup.groups(
            notebooks: appState.notebooks, notes: appState.notes,
            order: appState.treeOrder, kanbanOnly: kanbanOnly
        )
        return ScrollViewReader { proxy in
            List(selection: $treeSelection) {
                ForEach(groups) { group in
                    DisclosureGroup(isExpanded: Binding(
                        get: { !collapsedIDs.contains(group.id) },
                        set: {
                            setExpanded($0, group: group)
                            selectGroup(group)
                        }
                    )) {
                        ForEach(group.notes, id: \.id) { note in
                            NoteRowView(
                                note: note, snippet: nil, notebookName: nil, compact: true,
                                highlighted: isHighlighted(.note(group: group.id, id: note.id)),
                                onPrompt: { activePrompt = $0 },
                                onOpenNote: {
                                    treeSelection = .note(group: group.id, id: $0.id)
                                    isListFocused = true
                                    appState.selectedNotebookID = $0.notebook
                                    appState.openNote($0)
                                }
                            )
                            .tag(SidebarTreeRow.note(group: group.id, id: note.id))
                            .id(SidebarTreeRow.note(group: group.id, id: note.id))
                            .listRowInsets(EdgeInsets(top: 0, leading: 4, bottom: 0, trailing: 4))
                        }
                    } label: {
                        SidebarGroupLabel(
                            group: group,
                            selected: treeSelection == .group(group.id),
                            highlighted: isHighlighted(.group(group.id))
                        )
                        .onTapGesture {
                            setExpanded(collapsedIDs.contains(group.id), group: group)
                            selectGroup(group)
                        }
                    }
                    .tag(SidebarTreeRow.group(group.id))
                    .id(SidebarTreeRow.group(group.id))
                    .listRowInsets(EdgeInsets(top: 0, leading: 4, bottom: 0, trailing: 4))
                }
            }
            .listStyle(.sidebar)
            .focused($isListFocused)
            .scrollContentBackground(.hidden)
            .environment(\.defaultMinListRowHeight, 28)
            .accessibilityLabel("Notes")
            // macOS 的 List 不會顯示掛在 DisclosureGroup 標題上的右鍵選單，改由 List 依列的 tag 提供。
            .contextMenu(forSelectionType: SidebarTreeRow.self) { rows in
                switch rows.first {
                case .group(let id):
                    if let group = groups.first(where: { $0.id == id }) {
                        groupActions(group)
                    }
                case .note(_, let id):
                    if let note = appState.findNote(id: id) {
                        NoteActions(note: note, appState: appState, onPrompt: { activePrompt = $0 })
                    }
                case nil:
                    EmptyView()
                }
            }
            // 選取筆記本時按 Delete 鍵，與右鍵選單的 Delete Notebook… 相同；其他選取不啟用。
            .onDeleteCommand(perform: deletableNotebook(groups).map { notebook in
                { confirmDeleteNotebook(notebook) }
            })
            .onChange(of: treeSelection) { _, selection in
                if let selection { proxy.scrollTo(selection) }
                switch selection {
                case .group(let id):
                    if let group = groups.first(where: { $0.id == id }), let destination = group.destination {
                        appState.selectedNotebookID = destination
                    }
                case .note(_, let id):
                    if let note = appState.findNote(id: id) {
                        appState.selectedNotebookID = note.notebook
                        if appState.selectedTabID != id {
                            appState.openNote(note)
                        }
                    }
                case nil:
                    break
                }
            }
            .onChange(of: appState.selectedTabID, initial: true) { syncTreeSelection(groups) }
            .onChange(of: kanbanOnly) { syncTreeSelection(groups) }
            // 只在選的是筆記時重新對齊，避免存檔或同步搶走筆記本的選取。
            .onChange(of: appState.notes) {
                if case .note = treeSelection { syncTreeSelection(groups) }
            }
            .onMoveCommand { direction in
                switch (direction, treeSelection) {
                case (.left, .note(let group, _)):
                    treeSelection = .group(group)
                case (.left, .group(let id)), (.right, .group(let id)):
                    guard let group = groups.first(where: { $0.id == id }) else { return }
                    if direction == .right, !collapsedIDs.contains(id), let note = group.notes.first {
                        treeSelection = .note(group: id, id: note.id)
                    } else {
                        setExpanded(direction == .right, group: group)
                    }
                case (.up, _), (.down, _):
                    let rows = groups.flatMap { group in
                        [SidebarTreeRow.group(group.id)] + (collapsedIDs.contains(group.id) ? [] :
                            group.notes.map { SidebarTreeRow.note(group: group.id, id: $0.id) })
                    }
                    if let selection = treeSelection, let index = rows.firstIndex(of: selection) {
                        let target = index + (direction == .up ? -1 : 1)
                        if rows.indices.contains(target) { treeSelection = rows[target] }
                    } else {
                        treeSelection = direction == .up ? rows.last : rows.first
                    }
                default:
                    break
                }
            }
        }
    }

    /// 樹狀列只用 List 的系統選取色，讓選取跟著目前開啟的筆記。
    private func syncTreeSelection(_ groups: [SidebarGroup]) {
        let selected = appState.selectedTabID
        func shows(_ groupID: String) -> Bool {
            !collapsedIDs.contains(groupID)
                && groups.contains { $0.id == groupID && $0.notes.contains { $0.id == selected } }
        }
        // 釘選筆記同時出現在 Pinned 與筆記本，已選的那一列仍有效就保留。
        if case .note(let current, let id) = treeSelection, id == selected, shows(current) { return }
        if let selected, let group = groups.first(where: { shows($0.id) }) {
            treeSelection = .note(group: group.id, id: selected)
        } else if case .note = treeSelection {
            treeSelection = nil
        }
    }

    private func selectGroup(_ group: SidebarGroup) {
        treeSelection = .group(group.id)
        isListFocused = true
        if let destination = group.destination {
            appState.selectedNotebookID = destination
        }
    }

    private var noteList: some View {
        let hits = currentSearchHits
        let snippets = Dictionary(uniqueKeysWithValues: hits.map { ($0.note.id, $0.snippet) })
        let notes = hits.map(\.note)
        let notebookNames = Dictionary(uniqueKeysWithValues: appState.notebooks.map { ($0.id, $0.title) })

        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if notes.isEmpty {
                        emptySearchResults
                    }
                    ForEach(notes, id: \.id) { note in
                        NoteRowView(
                            note: note,
                            snippet: snippets[note.id],
                            notebookName: notebookNames[note.notebook] ?? "Unfiled",
                            compact: false,
                            searchTerms: searchedQuery.split(whereSeparator: \.isWhitespace).map(String.init),
                            onPrompt: { activePrompt = $0 },
                            onOpenNote: selectNote
                        )
                        .id(note.id)
                    }
                }
            }
            .focusable()
            .focused($isListFocused)
            .onMoveCommand { direction in
                if let note = adjacentVisibleNote(direction, notes: notes) {
                    selectNote(note)
                    proxy.scrollTo(note.id)
                }
            }
        }
        .frame(maxHeight: .infinity)
    }

    private var currentSearchHits: [SearchHit] {
        // 用最新摘要更新改名後的結果，並移除已刪除的筆記。
        let notesByID = Dictionary(uniqueKeysWithValues: appState.notes.map { ($0.id, $0) })
        return searchHits.compactMap { hit in
            notesByID[hit.note.id].map { SearchHit(note: $0, snippet: hit.snippet) }
        }
    }

    @ViewBuilder
    private var emptySearchResults: some View {
        if searchedQuery == trimmedFilter {
            Text("No notes match “\(trimmedFilter)”")
                .font(.callout)
                .foregroundStyle(Color("SidebarMuted"))
                .padding(8)
        }
    }

    // MARK: - Trash

    private var trashButton: some View {
        Button {
            appState.isShowingTrash = true
        } label: {
            HStack(spacing: 7) {
                Image(systemName: "trash")
                    .foregroundStyle(Color("SidebarMuted"))
                    .frame(width: 16)
                    .accessibilityHidden(true)
                Text("Trash")
                    .foregroundStyle(Color("SidebarInk"))
                Spacer(minLength: 0)
            }
            .font(.callout)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: - Helpers

    private func selectNote(_ note: NoteSummary) {
        isListFocused = true
        appState.selectedNotebookID = note.notebook
        let group = note.notebook.isEmpty ? SidebarGroup.unfiledID : "notebook:\(note.notebook)"
        if kanbanOnly && !note.isKanban {
            treeSelection = nil
        } else {
            treeSelection = collapsedIDs.contains(group) ? .group(group) : .note(group: group, id: note.id)
        }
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

private struct SidebarGroupLabel: View {
    @EnvironmentObject private var appState: AppState
    @State private var isDropTargeted = false

    let group: SidebarGroup
    let selected: Bool
    let highlighted: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: group.icon)
                .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarMuted"))
            Text(group.title)
                .fontWeight(.semibold)
                .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarInk"))
                .lineLimit(1)
            Spacer(minLength: 0)
            Text("(\(group.notes.count))")
                .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarMuted"))
                .font(.caption)
        }
        .frame(height: 28)
        .padding(.horizontal, 4)
        .background(
            isDropTargeted ? Color("SidebarSelection") : .clear,
            in: RoundedRectangle(cornerRadius: 5)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 5)
                .strokeBorder(isDropTargeted ? Color.accentColor : .clear, lineWidth: 1)
        )
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(group.title), \(group.notes.count) notes")
        .accessibilityAddTraits(selected ? .isSelected : [])
        .dropDestination(for: String.self) { items, _ in
            guard let destination = group.destination else { return false }
            let ids = items.compactMap { DragPayload.parseNoteID(from: $0) }
            for id in ids {
                // 核心以最新筆記本判斷是否需要移動。
                appState.moveNote(id: id, toNotebook: destination)
            }
            return !ids.isEmpty
        } isTargeted: { targeted in
            isDropTargeted = targeted && group.destination != nil
        }
    }
}

// MARK: - Note Row

/// 搜尋結果列用點擊與鍵盤開啟。樹狀列交給 List 的選取開啟：
/// 列上的點擊手勢會攔下 List 的滑鼠事件，使筆記無法拖曳。
private struct NoteRowActivation: ViewModifier {
    let enabled: Bool
    let open: () -> Void

    func body(content: Content) -> some View {
        if enabled {
            content
                .onTapGesture(perform: open)
                // 開啟「鍵盤導覽」時可用 Tab 移到此列、空白鍵開啟（與原本 Button 相同）；平常點擊不會搶走列表焦點
                .focusable(interactions: .activate)
                .onKeyPress(.space) {
                    open()
                    return .handled
                }
        } else {
            content
        }
    }
}

private struct NoteRowView: View {
    @EnvironmentObject private var appState: AppState

    let note: NoteSummary
    let snippet: String?
    let notebookName: String?
    let compact: Bool
    var highlighted = false
    var searchTerms: [String] = []
    let onPrompt: (SidebarPrompt) -> Void
    let onOpenNote: (NoteSummary) -> Void

    private var displayTitle: String {
        note.title.isEmpty ? "Untitled Note" : note.title
    }

    private var isSelected: Bool {
        appState.selectedTabID == note.id
    }

    private var isConflictCopy: Bool {
        // \z 確保標記位於標題的絕對結尾。
        note.title.range(
            of: #"\(conflict [0-9]{4}-[0-9]{2}-[0-9]{2}\)\z"#,
            options: .regularExpression
        ) != nil
    }

    private var detail: String {
        let excerpt = snippet.flatMap { $0.isEmpty ? nil : $0 } ?? note.excerpt
        let preview = excerpt.isEmpty && note.isKanban ? "Kanban" : excerpt
        return [modifiedDate, preview].filter { !$0.isEmpty }.joined(separator: "  ")
    }

    /// 標出搜尋結果中符合的文字
    private func marked(_ text: String, size: CGFloat) -> AttributedString {
        var result = AttributedString(text)
        for term in searchTerms {
            var start = text.startIndex
            while let match = text.range(of: term, options: .caseInsensitive, range: start..<text.endIndex) {
                // 零寬字元可能得到空的結果，繼續找會停在原地。
                if match.isEmpty { break }
                if let range = Range(match, in: result) {
                    result[range].foregroundColor = Color("AccentColor")
                    result[range].font = .system(size: size, weight: .semibold)
                }
                start = match.upperBound
            }
        }
        return result
    }

    private var modifiedDate: String {
        guard note.modifiedUnix > 0 else { return "" }
        let date = Date(timeIntervalSince1970: TimeInterval(note.modifiedUnix))
        let calendar = VaultDates.calendar
        if calendar.isDateInToday(date) { return "Today" }
        if calendar.isDateInYesterday(date) { return "Yesterday" }
        let format = Date.FormatStyle.dateTime.month(.abbreviated).day()
        return calendar.isDate(date, equalTo: .now, toGranularity: .year)
            ? date.formatted(format)
            : date.formatted(format.year())
    }

    private var shortDate: String {
        guard note.modifiedUnix > 0 else { return "" }
        return Date(timeIntervalSince1970: TimeInterval(note.modifiedUnix))
            .formatted(.dateTime.month(.defaultDigits).day())
    }

    var body: some View {
        let detail = compact ? shortDate : self.detail
        let value = [notebookName ?? "", compact ? modifiedDate : detail].filter { !$0.isEmpty }.joined(separator: ", ")

        // macOS 的 Button 會攔截拖曳手勢：搜尋結果列用點擊與鍵盤開啟，樹狀列用 List 選取開啟。
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 5) {
                if compact {
                    Image(systemName: note.isKanban ? "rectangle.split.3x1" : "doc.text")
                        .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarMuted"))
                        .frame(width: 16)
                }
                Text(marked(displayTitle, size: 14.5))
                    .font(.system(size: compact ? 13 : 14.5, weight: compact ? .regular : .medium))
                    .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarInk"))
                    .lineLimit(1)
                    .truncationMode(.tail)
                if note.isPinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 9))
                        .foregroundStyle(highlighted ? Color("AccentForeground") : Color("AccentColor"))
                }
                if isConflictCopy {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(highlighted ? Color("AccentForeground") : Color("AccentColor"))
                }
                if compact {
                    Spacer(minLength: 0)
                    Text(detail)
                        .font(.caption)
                        .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarMuted"))
                        .fixedSize()
                }
            }
            if !compact {
                Text(marked(detail.isEmpty ? " " : detail, size: 12.5))
                    .font(.system(size: 12.5))
                    .foregroundStyle(highlighted ? Color("AccentForeground") : Color("SidebarMuted"))
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, compact ? 4 : 9)
        .padding(.vertical, compact ? 0 : 7)
        .frame(minHeight: compact ? 28 : nil)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            // 樹狀（compact）列由 List 畫選取色，避免兩層底色。
            isSelected && !compact ? Color("SidebarSelection") : .clear,
            in: RoundedRectangle(cornerRadius: 9)
        )
        .contentShape(Rectangle())
        .modifier(NoteRowActivation(enabled: !compact) { onOpenNote(note) })
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(
            [displayTitle, compact && note.isKanban ? "Kanban board" : "",
             note.isPinned ? "Pinned" : "", isConflictCopy ? "Sync conflict copy" : ""]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        ))
        .accessibilityValue(Text(value))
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
        // 樹狀列的選單由 List 的 contextMenu(forSelectionType:) 提供，兩者不能並存。
        .modifier(SearchRowMenu(
            enabled: !compact,
            actions: NoteActions(note: note, appState: appState, onPrompt: onPrompt)
        ))
    }
}

private struct SearchRowMenu: ViewModifier {
    let enabled: Bool
    let actions: NoteActions

    func body(content: Content) -> some View {
        if enabled {
            content.contextMenu { actions }
        } else {
            content
        }
    }
}

private struct NoteActions: View {
    let note: NoteSummary
    let appState: AppState
    let onPrompt: (SidebarPrompt) -> Void

    var body: some View {
        Button("New Note") {
            appState.createNote()
        }
        Button("New Kanban Board") {
            appState.createBoard()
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

@MainActor
struct SidebarTextPromptSheet: View {
    typealias Fields = (
        title: String, placeholder: String, initialValue: String, confirm: String, requiresNonempty: Bool
    )

    nonisolated static func renameNoteFields(title: String) -> Fields {
        ("Rename Note", "New Title", title, "Rename", true)
    }

    let fields: Fields
    let onSubmit: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var text: String
    @FocusState private var isFocused: Bool

    init(fields: Fields, onSubmit: @escaping (String) -> Void) {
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
