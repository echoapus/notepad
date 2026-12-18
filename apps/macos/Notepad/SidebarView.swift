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

enum SidebarList: Equatable {
    case allNotes
    case notebook(String)
    case unfiled
    case kanban
}

struct SidebarView: View {
    private struct SearchKey: Equatable {
        let query: String
        let notes: [NoteSummary]
        let vaultPath: String?
    }

    @EnvironmentObject private var appState: AppState
    @AppStorage("notepad.sidebar.moreExpanded") private var isMoreExpanded = false

    @State private var filterText = ""
    @State private var searchHits: [SearchHit] = []
    @State private var searchedQuery = ""
    @State private var activePrompt: SidebarPrompt?
    @State private var notebookConfirmation: NotebookConfirmation?
    @FocusState private var isListFocused: Bool
    @FocusState private var isSearchFocused: Bool

    private var trimmedFilter: String {
        filterText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var selectedNotebook: NotebookInfo? {
        guard case .notebook(let id) = appState.sidebarList else { return nil }
        return appState.notebooks.first { $0.id == id }
    }

    private var listTitle: String {
        switch appState.sidebarList {
        case .allNotes: return "All Notes"
        case .notebook: return selectedNotebook?.title ?? "All Notes"
        case .unfiled: return "Unfiled"
        case .kanban: return "Kanban"
        }
    }

    var body: some View {
        VStack(spacing: 8) {
            headerBar
            searchField
            shortcutBar
            noteList
            moreDisclosure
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
            Menu {
                listMenuItem("All Notes", list: .allNotes)
                ForEach(appState.notebooks, id: \.id) { notebook in
                    listMenuItem(notebook.title, list: .notebook(notebook.id))
                }
                listMenuItem("Unfiled", list: .unfiled)

                Divider()
                Button("New Notebook…") {
                    activePrompt = .newNotebook
                }
                if let notebook = selectedNotebook {
                    notebookActions(notebook)
                }

                Divider()
                Menu("Sort By") {
                    sortMenuItem("Title", order: .title)
                    sortMenuItem("Date Created", order: .created)
                    sortMenuItem("Date Modified", order: .modified)
                }
                Button("New Kanban Board") {
                    appState.createBoard()
                }
                Button("Show in Finder") {
                    appState.revealVaultInFinder()
                }
            } label: {
                HStack(spacing: 6) {
                    Text(listTitle)
                        .font(.system(size: 17, weight: .semibold))
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(Color("SidebarMuted"))
                }
                .foregroundStyle(Color("SidebarInk"))
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .accessibilityLabel("Note List")
            .accessibilityValue(Text(listTitle))

            Spacer(minLength: 0)

            Button {
                appState.createNote()
            } label: {
                Image(systemName: "square.and.pencil")
                    .font(.system(size: 16))
                    .foregroundStyle(Color.accentColor)
                    .frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help("New Note")
            .accessibilityLabel("New Note")
        }
        .padding(.leading, 5)
    }

    private func listMenuItem(_ title: String, list: SidebarList) -> some View {
        Button {
            selectList(list)
        } label: {
            checkedMenuLabel(title, isSelected: appState.sidebarList == list)
        }
        .accessibilityAddTraits(appState.sidebarList == list ? .isSelected : [])
    }

    @ViewBuilder
    private func notebookActions(_ notebook: NotebookInfo) -> some View {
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
            let noteIDs = Set(appState.notes.lazy.filter { $0.notebook == notebook.id }.map(\.id))
            notebookConfirmation = .delete(notebook, noteIDs)
        }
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
            ForEach([TabMode.todo, .calendar], id: \.self) { mode in
                shortcutButton(
                    mode.shortcutTitle ?? "", icon: mode.shortcutIcon ?? "",
                    isSelected: appState.selectedTab?.mode == mode, showTitle: showTitles
                ) {
                    appState.openShortcut(mode)
                }
            }
            shortcutButton(
                "Kanban", icon: "rectangle.split.3x1",
                isSelected: appState.sidebarList == .kanban, showTitle: showTitles
            ) {
                selectList(.kanban)
            }
        }
    }

    private func shortcutButton(
        _ title: String, icon: String, isSelected: Bool, showTitle: Bool, action: @escaping () -> Void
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
        .help(title)
        .accessibilityLabel(Text(title))
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    // MARK: - Note List

    private var listedNotes: [NoteSummary] {
        // 核心已將釘選筆記排在前面，並依 treeOrder 排好。
        switch appState.sidebarList {
        case .allNotes: return appState.notes
        case .notebook(let id): return appState.notes.filter { $0.notebook == id }
        case .unfiled: return appState.notes.filter { $0.notebook.isEmpty }
        case .kanban: return appState.notes.filter(\.isKanban)
        }
    }

    private var noteList: some View {
        let isSearching = !trimmedFilter.isEmpty
        let hits = isSearching ? currentSearchHits : []
        let snippets = Dictionary(uniqueKeysWithValues: hits.map { ($0.note.id, $0.snippet) })
        let notes = isSearching ? hits.map(\.note) : listedNotes
        let showsNotebookNames = appState.sidebarList == .allNotes || isSearching
        let notebookNames = Dictionary(uniqueKeysWithValues: appState.notebooks.map { ($0.id, $0.title) })

        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if notes.isEmpty {
                        emptyList(isSearching: isSearching)
                    }
                    ForEach(notes, id: \.id) { note in
                        NoteRowView(
                            note: note,
                            snippet: snippets[note.id],
                            notebookName: showsNotebookNames ? (notebookNames[note.notebook] ?? "Unfiled") : nil,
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
    private func emptyList(isSearching: Bool) -> some View {
        if isSearching {
            if searchedQuery == trimmedFilter {
                Text("No notes match “\(trimmedFilter)”")
                    .font(.callout)
                    .foregroundStyle(Color("SidebarMuted"))
                    .padding(8)
            }
        } else if appState.isLoadingTree && appState.notes.isEmpty && appState.notebooks.isEmpty {
            ProgressView()
                .frame(maxWidth: .infinity)
                .padding(.top, 28)
        } else {
            Text(appState.sidebarList == .kanban ? "No kanban boards" : "No notes")
                .font(.callout)
                .foregroundStyle(Color("SidebarMuted"))
                .frame(maxWidth: .infinity)
                .padding(.top, 28)
        }
    }

    // MARK: - More

    private var moreDisclosure: some View {
        VStack(spacing: 2) {
            shortcutRow("More", icon: isMoreExpanded ? "chevron.down" : "chevron.right") {
                isMoreExpanded.toggle()
            }
            .accessibilityValue(Text(isMoreExpanded ? "Expanded" : "Collapsed"))

            if isMoreExpanded {
                shortcutRow("Trash", icon: "trash") {
                    appState.isShowingTrash = true
                }
            }
        }
    }

    private func shortcutRow(
        _ title: String, icon: String, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Image(systemName: icon)
                    .foregroundStyle(Color("SidebarMuted"))
                    .frame(width: 16)
                    .accessibilityHidden(true)
                Text(title)
                    .foregroundStyle(Color("SidebarInk"))
                Spacer(minLength: 0)
            }
            .font(.callout)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(title))
    }

    // MARK: - Helpers

    private func selectList(_ list: SidebarList) {
        appState.sidebarList = list
        filterText = ""
    }

    private func selectNote(_ note: NoteSummary) {
        isListFocused = true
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

// MARK: - Note Row

private struct NoteRowView: View {
    @EnvironmentObject private var appState: AppState

    let note: NoteSummary
    let snippet: String?
    let notebookName: String?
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

    private var detail: String {
        let excerpt = snippet.flatMap { $0.isEmpty ? nil : $0 } ?? note.excerpt
        let preview = excerpt.isEmpty && note.isKanban ? "Kanban" : excerpt
        return [modifiedDate, preview].filter { !$0.isEmpty }.joined(separator: "  ")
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

    var body: some View {
        let detail = self.detail
        let value = [notebookName ?? "", detail].filter { !$0.isEmpty }.joined(separator: ", ")

        // macOS 的 Button 會攔截拖曳手勢，筆記列用點擊與鍵盤事件開啟。
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 5) {
                Text(displayTitle)
                    .font(.system(size: 14.5, weight: .medium))
                    .foregroundStyle(Color("SidebarInk"))
                    .lineLimit(1)
                    .truncationMode(.tail)
                if note.isPinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 9))
                        .foregroundStyle(Color.accentColor)
                }
                if isConflictCopy {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(Color.accentColor)
                }
            }
            Text(detail.isEmpty ? " " : detail)
                .font(.system(size: 12.5))
                .foregroundStyle(Color("SidebarMuted"))
                .lineLimit(1)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            isSelected ? Color("SidebarSelection") : .clear,
            in: RoundedRectangle(cornerRadius: 9)
        )
        .contentShape(Rectangle())
        .onTapGesture {
            onOpenNote(note)
        }
        // 開啟「鍵盤導覽」時可用 Tab 移到此列、空白鍵開啟（與原本 Button 相同）；平常點擊不會搶走列表焦點
        .focusable(interactions: .activate)
        .onKeyPress(.space) {
            onOpenNote(note)
            return .handled
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(
            [displayTitle, note.isPinned ? "Pinned" : "", isConflictCopy ? "Sync conflict copy" : ""]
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
        .contextMenu {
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
