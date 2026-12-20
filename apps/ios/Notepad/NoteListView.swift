import Foundation
import SwiftUI

@MainActor
struct NoteListView: View {
    @EnvironmentObject private var model: AppModel
    @ScaledMetric(relativeTo: .largeTitle) private var titleSize: CGFloat = 30
    @Binding var isShowingSettings: Bool
    @Binding var selection: String?
    /// 由外層判斷：iPad 左欄內的 horizontalSizeClass 一律是 compact
    let isCompact: Bool
    let openTodo: () -> Void
    let openCalendar: () -> Void
    @State private var scope: NoteListScope = .all
    @State private var showSkippedFiles = false
    @State private var nameRequest: NameRequest?
    @State private var name = ""
    @State private var isNaming = false
    @State private var deletingNotebook: (notebook: NotebookInfo, noteIDs: [String])?
    @State private var isConfirmingDeletion = false
    @State private var searchText = ""
    @State private var searchHits: [SearchHit] = []
    @State private var searchedQuery = ""
    @FocusState private var isSearchFocused: Bool
    @State private var noteAction: NoteActionRequest?
    @State private var newNoteTitle = ""

    private var skippedFilesNotice: some View {
        Button {
            showSkippedFiles = true
        } label: {
            Label(
                model.skippedFiles.count == 1 ? "1 file couldn’t be opened" : "\(model.skippedFiles.count) files couldn’t be opened",
                systemImage: "exclamationmark.triangle"
            )
                .font(.footnote)
                .foregroundStyle(Color("SidebarMuted"))
        }
        .buttonStyle(.plain)
        .padding(.bottom, 8)
        .popover(isPresented: $showSkippedFiles) {
            NavigationStack {
                List(model.skippedFiles, id: \.path) { file in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(file.path)
                        Text(skippedReason(file.reason))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .navigationTitle("Skipped Files")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { showSkippedFiles = false }
                    }
                }
            }
            .frame(minWidth: 280, minHeight: 240)
        }
    }

    private func skippedReason(_ reason: SkipReason) -> String {
        switch reason {
        case .notUtf8: return "Not UTF-8"
        case .unreadable: return "Could not read file"
        case .duplicate: return "Duplicate note ID"
        }
    }

    var body: some View {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        let notebookNames = Dictionary(uniqueKeysWithValues: model.notebooks.map { ($0.id, $0.title) })
        let notebookIDs = Set(notebookNames.keys)
        let currentScope = scope.available(in: notebookIDs)
        let rows = query.isEmpty
            ? NoteListData.filteredNotes(model.notes, scope: currentScope, notebookIDs: notebookIDs)
                .map { NoteListData.Row(note: $0, snippet: nil) }
            : NoteListData.searchRows(searchHits, in: model.notes)

        List(selection: $selection) {
            ForEach(rows) { row in
                noteRow(row.note, notebookName: notebookNames[row.note.notebook] ?? "Unfiled", snippet: row.snippet)
                    .listRowBackground(selection == row.id ? Color("SidebarSelection") : Color("SidebarBackground"))
                    .listRowSeparatorTint(Color("SidebarLine"))
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .overlay {
            Group {
                if !query.isEmpty && searchedQuery == query && rows.isEmpty {
                    ContentUnavailableView.search
                } else if query.isEmpty && model.notes.isEmpty {
                    emptyVault
                }
            }
            // 讓空白列表仍可下拉重新整理
            .allowsHitTesting(false)
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            VStack(spacing: 0) {
                header(scope: currentScope)
                searchField
                    .padding(.horizontal, 20)
                    .padding(.bottom, 8)
                if !model.skippedFiles.isEmpty {
                    skippedFilesNotice
                }
            }
            .background(Color("SidebarBackground"))
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            footer(notebook: currentScope.newNoteNotebook)
        }
        .background(Color("SidebarBackground").ignoresSafeArea())
        .modifier(NoteActionPresentation(request: $noteAction, newTitle: $newNoteTitle))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(isCompact ? .hidden : .automatic, for: .navigationBar)
        .toolbarBackground(Color("SidebarBackground"), for: .navigationBar)
        .task(id: "\(model.vaultRevision) \(query)") {
            guard !query.isEmpty, let core = model.core else {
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
        .onChange(of: notebookIDs) { _, ids in
            let available = scope.available(in: ids)
            if scope != available { scope = available }
        }
        .refreshable { await model.refreshNotes() }
        .alert(nameRequest?.title ?? "", isPresented: $isNaming, presenting: nameRequest) { request in
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
                switch request {
                case .newNotebook:
                    model.createNotebook(title: trimmed)
                case .renameNotebook(let notebook):
                    model.renameNotebook(notebook.id, title: trimmed)
                }
            }
            // 在提示框裡再跳錯誤提示會被系統略過，所以空白名稱直接不能按
            .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .alert("Delete this item?", isPresented: $isConfirmingDeletion, presenting: deletingNotebook) { item in
            Button("Cancel", role: .cancel) {}
            Button("Delete", role: .destructive) {
                model.deleteNotebook(item.notebook.id, noteIDs: item.noteIDs)
            }
        } message: { item in
            if !item.noteIDs.isEmpty {
                Text("Delete “\(item.notebook.title)”? \(item.noteIDs.count) \(item.noteIDs.count == 1 ? "note" : "notes") will move to Trash.")
            } else {
                Text("Delete “\(item.notebook.title)”?")
            }
        }
    }

    private func header(scope currentScope: NoteListScope) -> some View {
        let notebook = model.notebooks.first { $0.id == currentScope.newNoteNotebook }
        let title: String
        switch currentScope {
        case .all: title = "All Notes"
        case .notebook: title = notebook?.title ?? "All Notes"
        case .unfiled: title = "Unfiled"
        case .kanban: title = "Kanban"
        }

        return HStack(spacing: 8) {
            Menu {
                scopeButton("All Notes", for: .all, current: currentScope)
                ForEach(model.notebooks, id: \.id) { notebook in
                    scopeButton(notebook.title, for: .notebook(notebook.id), current: currentScope)
                }
                scopeButton("Unfiled", for: .unfiled, current: currentScope)
                Divider()
                Button("New Notebook…") { prompt(.newNotebook) }
                if let notebook {
                    Button("Rename…") { prompt(.renameNotebook(notebook)) }
                    Button("Delete…", role: .destructive) {
                        let noteIDs = model.notes.filter { $0.notebook == notebook.id }.map(\.id)
                        confirmNotebookDeletion(notebook, noteIDs: noteIDs)
                    }
                }
            } label: {
                HStack(spacing: 7) {
                    Text(title)
                        .font(.system(size: titleSize, weight: .bold))
                        .lineLimit(1)
                    Image(systemName: "chevron.down")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color("SidebarMuted"))
                }
                .frame(minHeight: 44)
                .foregroundStyle(Color("SidebarInk"))
                .contentShape(Rectangle())
            }
            .menuOrder(.fixed)
            .accessibilityLabel(title)
            .accessibilityHint("Switch or manage notebooks")
            .layoutPriority(1)

            Spacer(minLength: 0)

            Menu {
                Button("Todo", action: openTodo)
                Button("Calendar", action: openCalendar)
                scopeButton("Kanban", for: .kanban, current: currentScope)
                Button("Settings") { isShowingSettings = true }
                    .keyboardShortcut(",", modifiers: .command)
            } label: {
                Image(systemName: "ellipsis")
                    .font(.title3.weight(.semibold))
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .menuOrder(.fixed)
            .accessibilityLabel("More")
        }
        .padding(.leading, 20)
        .padding(.trailing, 12)
        .padding(.vertical, 6)
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(Color("SidebarMuted"))
                .accessibilityHidden(true)

            TextField("Search", text: $searchText)
                .textFieldStyle(.plain)
                .foregroundStyle(Color("SidebarInk"))
                .textInputAutocapitalization(.never)
                .submitLabel(.search)
                .focused($isSearchFocused)
                .onSubmit { isSearchFocused = false }
                .accessibilityLabel("Search")

            if !searchText.isEmpty {
                Button {
                    searchText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(Color("SidebarMuted"))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear Search")
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, searchText.isEmpty ? 12 : 0)
        .frame(minHeight: 44)
        .background(Color("SidebarSearchBackground"), in: RoundedRectangle(cornerRadius: 12))
    }

    private func scopeButton(_ title: String, for option: NoteListScope, current: NoteListScope) -> some View {
        Button {
            scope = option
            searchText = ""
            isSearchFocused = false
        } label: {
            if current == option {
                Label(title, systemImage: "checkmark")
            } else {
                Text(title)
            }
        }
        .accessibilityAddTraits(current == option ? .isSelected : [])
    }

    private func footer(notebook: String) -> some View {
        VStack(alignment: .trailing, spacing: 0) {
            Button {
                model.createNote(in: notebook)
            } label: {
                Image(systemName: "square.and.pencil")
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Color("AccentForeground"))
                    .frame(width: 60, height: 60)
                    .background(Color.accentColor, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("New Note")
            .keyboardShortcut("n", modifiers: .command)
            .padding(.trailing, 20)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .trailing)

            if let syncAttention {
                Button {
                    isShowingSettings = true
                } label: {
                    Text(syncAttention)
                        .font(.footnote)
                        .foregroundStyle(Color("SidebarMuted"))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: 44)
                        .padding(.horizontal, 12)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Opens Settings")
                .background(Color("SidebarBackground"))
            }
        }
    }

    private var syncAttention: String? {
        let status: String?
        switch model.sync.status {
        case .idle, .syncing: status = nil
        case .offline, .pausedForDeletion: status = model.sync.statusText
        case .error: status = "Sync failed"
        }
        let count = model.sync.conflicts.count
        let conflicts = count == 0 ? nil : "\(count) sync \(count == 1 ? "conflict" : "conflicts")"
        let items = [status, conflicts].compactMap { $0 }
        return items.isEmpty ? nil : items.joined(separator: " · ")
    }

    private var emptyVault: some View {
        ContentUnavailableView {
            VStack(spacing: 12) {
                Image("Hamster")
                    .resizable()
                    .scaledToFit()
                    .frame(width: 112, height: 112)
                    .accessibilityHidden(true)
                Text("Nothing stashed yet")
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Color("SidebarInk"))
            }
        } description: {
            Text("Write something down. I’ll keep it safe.")
                .foregroundStyle(Color("SidebarMuted"))
        }
    }

    private func noteRow(_ note: NoteSummary, notebookName: String, snippet: String?) -> some View {
        NoteActionRow(
            note: note,
            notebookName: notebookName,
            snippet: snippet,
            onRename: { requestAction(.rename, for: note) },
            onMove: { requestAction(.move, for: note) },
            onDelete: { requestAction(.delete, for: note) }
        )
    }

    private func requestAction(_ kind: NoteActionKind, for note: NoteSummary) {
        if kind == .rename { newNoteTitle = note.title }
        noteAction = NoteActionRequest(kind: kind, note: note)
    }

    private func prompt(_ request: NameRequest) {
        nameRequest = request
        switch request {
        case .renameNotebook(let notebook): name = notebook.title
        case .newNotebook: name = ""
        }
        isNaming = true
    }

    private func confirmNotebookDeletion(_ notebook: NotebookInfo, noteIDs: [String]) {
        deletingNotebook = (notebook, noteIDs)
        isConfirmingDeletion = true
    }
}

private enum NameRequest {
    case newNotebook, renameNotebook(NotebookInfo)

    var title: String {
        switch self {
        case .newNotebook: "New Notebook"
        case .renameNotebook: "Rename Notebook"
        }
    }
}

@MainActor
struct MoveNoteSheet: View {
    let note: NoteSummary
    let notebooks: [NotebookInfo]
    let onSelect: (String) -> Void
    let onCancel: () -> Void

    private var isUncategorized: Bool {
        note.notebook.isEmpty || !notebooks.contains { $0.id == note.notebook }
    }

    var body: some View {
        NavigationStack {
            List {
                ForEach(notebooks, id: \.id) { notebook in
                    Button {
                        onSelect(notebook.id)
                    } label: {
                        HStack {
                            Label(notebook.title, systemImage: "book.closed")
                            Spacer()
                            if note.notebook == notebook.id {
                                Image(systemName: "checkmark")
                                    .foregroundStyle(.tint)
                            }
                        }
                    }
                    .foregroundStyle(.primary)
                }
                Button {
                    onSelect("")
                } label: {
                    HStack {
                        Label("Unfiled", systemImage: "tray")
                        Spacer()
                        if isUncategorized {
                            Image(systemName: "checkmark")
                                .foregroundStyle(.tint)
                        }
                    }
                }
                .foregroundStyle(.primary)
            }
            .navigationTitle("Move to Notebook")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", action: onCancel)
                }
            }
        }
    }
}
