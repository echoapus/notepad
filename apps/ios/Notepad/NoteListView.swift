import Foundation
import SwiftUI

@MainActor
struct NoteListView: View {
    @EnvironmentObject private var model: AppModel
    @Binding var isShowingSettings: Bool
    @Binding var selection: String?
    let openAllNotes: () -> Void
    let openTodo: () -> Void
    let openCalendar: () -> Void
    @State private var nameRequest: NameRequest?
    @State private var name = ""
    @State private var isNaming = false
    @State private var deletingNotebook: (notebook: NotebookInfo, noteIDs: [String])?
    @State private var isConfirmingDeletion = false
    @State private var collapsedNotebooks: Set<String> = []
    @State private var isUncategorizedExpanded = true
    @State private var searchText = ""
    @State private var searchHits: [SearchHit] = []
    @State private var searchedQuery = ""
    @State private var noteAction: NoteActionRequest?
    @State private var newNoteTitle = ""

    var body: some View {
        let groups = groupedNotes
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        let notebookNames = Dictionary(uniqueKeysWithValues: model.notebooks.map { ($0.id, $0.title) })
        let notesByID = Dictionary(uniqueKeysWithValues: model.notes.map { ($0.id, $0) })
        List(selection: $selection) {
            if !query.isEmpty {
                ForEach(searchHits, id: \.note.id) { hit in
                    // 用列表裡的最新摘要，改名立即更新，刪除立即消失
                    if let note = notesByID[hit.note.id] {
                        noteRow(note, notebookName: notebookNames[note.notebook] ?? "Unfiled", snippet: hit.snippet)
                    }
                }
            } else {
                Button(action: openAllNotes) {
                    Label("All Notes", systemImage: "doc.on.doc")
                }
                .accessibilityLabel("All Notes")
                Button(action: openTodo) {
                    Label("Todo", systemImage: "checklist")
                }
                Button(action: openCalendar) {
                    Label("Calendar", systemImage: "calendar")
                }
                ForEach(model.notebooks, id: \.id) { notebook in
                    let notebookNotes = groups.byNotebook[notebook.id] ?? []
                    DisclosureGroup(isExpanded: isExpandedBinding(for: notebook.id)) {
                        ForEach(notebookNotes, id: \.id) { note in
                            noteRow(note)
                        }
                    } label: {
                        Label(notebook.title, systemImage: "book.closed")
                            .contextMenu {
                                Button { createNote(in: notebook.id) } label: {
                                    Label("New Note", systemImage: "plus")
                                }
                                Button { prompt(.renameNotebook(notebook)) } label: {
                                    Label("Rename", systemImage: "pencil")
                                }
                                Button(role: .destructive) {
                                    confirmNotebookDeletion(notebook, noteIDs: notebookNotes.map(\.id))
                                } label: {
                                    Label("Delete", systemImage: "trash")
                                }
                            }
                    }
                    .swipeActions(allowsFullSwipe: false) {
                        Button(role: .destructive) {
                            confirmNotebookDeletion(notebook, noteIDs: notebookNotes.map(\.id))
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                        Button { prompt(.renameNotebook(notebook)) } label: {
                            Label("Rename", systemImage: "pencil")
                        }
                        .tint(Color.accentColor)
                    }
                }

                if !groups.uncategorized.isEmpty {
                    DisclosureGroup(isExpanded: $isUncategorizedExpanded) {
                        ForEach(groups.uncategorized, id: \.id) { note in
                            noteRow(note)
                        }
                    } label: {
                        Label("Unfiled", systemImage: "tray")
                            .contextMenu {
                                Button { createNote(in: "") } label: {
                                    Label("New Note", systemImage: "plus")
                                }
                            }
                    }
                }
            }
        }
        .modifier(NoteActionPresentation(
            request: $noteAction,
            newTitle: $newNoteTitle,
            onMoved: { expandNotebook($0) }
        ))
        .navigationTitle("Notes")
        .searchable(text: $searchText, prompt: "Search notes…")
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
        .overlay {
            if !query.isEmpty && searchedQuery == query && searchHits.isEmpty {
                ContentUnavailableView.search
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Menu {
                    Button { createNote(in: "") } label: {
                        Label("New Note", systemImage: "note.text")
                    }
                    Button { prompt(.newNotebook) } label: {
                        Label("New Notebook", systemImage: "book.closed")
                    }
                } label: {
                    Label("Add", systemImage: "plus")
                }
                Button { isShowingSettings = true } label: {
                    Label("Settings", systemImage: "gearshape")
                }
            }
        }
        .refreshable { await model.refreshNotes() }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            Text(model.sync.statusText)
                .font(.footnote)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity)
                .padding(8)
                .background(.bar)
        }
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

    private var groupedNotes: (byNotebook: [String: [NoteSummary]], uncategorized: [NoteSummary]) {
        let notebookIDs = Set(model.notebooks.map(\.id))
        var byNotebook: [String: [NoteSummary]] = [:]
        var uncategorized: [NoteSummary] = []
        for note in model.notes {
            if !note.notebook.isEmpty, notebookIDs.contains(note.notebook) {
                byNotebook[note.notebook, default: []].append(note)
            } else {
                uncategorized.append(note)
            }
        }
        return (byNotebook, uncategorized)
    }

    private func noteRow(_ note: NoteSummary, notebookName: String? = nil, snippet: String? = nil) -> some View {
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

    private func isExpandedBinding(for notebookID: String) -> Binding<Bool> {
        Binding(
            get: { !collapsedNotebooks.contains(notebookID) },
            set: { expanded in
                if expanded {
                    collapsedNotebooks.remove(notebookID)
                } else {
                    collapsedNotebooks.insert(notebookID)
                }
            }
        )
    }

    private func prompt(_ request: NameRequest) {
        nameRequest = request
        switch request {
        case .renameNotebook(let notebook): name = notebook.title
        case .newNotebook: name = ""
        }
        isNaming = true
    }

    private func createNote(in notebook: String) {
        expandNotebook(notebook)
        model.createNote(in: notebook)
    }

    private func expandNotebook(_ notebook: String) {
        if notebook.isEmpty {
            isUncategorizedExpanded = true
        } else {
            collapsedNotebooks.remove(notebook)
        }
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
