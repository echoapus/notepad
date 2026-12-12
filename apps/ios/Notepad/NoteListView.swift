import Foundation
import SwiftUI

@MainActor
struct NoteListView: View {
    @EnvironmentObject private var model: AppModel
    @Binding var isShowingSettings: Bool
    @State private var nameRequest: NameRequest?
    @State private var name = ""
    @State private var isNaming = false
    @State private var deletion: Deletion?
    @State private var isConfirmingDeletion = false
    @State private var movingNote: NoteSummary?
    @State private var collapsedNotebooks: Set<String> = []
    @State private var isUncategorizedExpanded = true

    var body: some View {
        let groups = groupedNotes
        List(selection: $model.selectedNoteID) {
            ForEach(model.notebooks, id: \.id) { notebook in
                let notebookNotes = groups.byNotebook[notebook.id] ?? []
                DisclosureGroup(isExpanded: isExpandedBinding(for: notebook.id)) {
                    ForEach(notebookNotes, id: \.id) { note in
                        noteRow(note)
                    }
                } label: {
                    Label(notebook.title, systemImage: "book.closed")
                        .contextMenu {
                            Button { prompt(.newNote(notebook.id)) } label: {
                                Label("新增筆記", systemImage: "plus")
                            }
                            Button { prompt(.renameNotebook(notebook)) } label: {
                                Label("重新命名", systemImage: "pencil")
                            }
                            Button(role: .destructive) {
                                confirm(.notebook(notebook, noteIDs: notebookNotes.map(\.id)))
                            } label: {
                                Label("刪除", systemImage: "trash")
                            }
                        }
                }
                .swipeActions(allowsFullSwipe: false) {
                    Button(role: .destructive) {
                        confirm(.notebook(notebook, noteIDs: notebookNotes.map(\.id)))
                    } label: {
                        Label("刪除", systemImage: "trash")
                    }
                    Button { prompt(.renameNotebook(notebook)) } label: {
                        Label("重新命名", systemImage: "pencil")
                    }
                    .tint(.blue)
                }
            }

            if !groups.uncategorized.isEmpty {
                DisclosureGroup(isExpanded: $isUncategorizedExpanded) {
                    ForEach(groups.uncategorized, id: \.id) { note in
                        noteRow(note)
                    }
                } label: {
                    Label("未分類", systemImage: "tray")
                        .contextMenu {
                            Button { prompt(.newNote("")) } label: {
                                Label("新增筆記", systemImage: "plus")
                            }
                        }
                }
            }
        }
        .navigationTitle("筆記")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Menu {
                    Button { prompt(.newNote("")) } label: {
                        Label("新增筆記", systemImage: "note.text")
                    }
                    Button { prompt(.newNotebook) } label: {
                        Label("新增筆記本", systemImage: "book.closed")
                    }
                } label: {
                    Label("新增", systemImage: "plus")
                }
                Button { isShowingSettings = true } label: {
                    Label("設定", systemImage: "gearshape")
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
            TextField("名稱", text: $name)
            Button("取消", role: .cancel) {}
            Button("儲存") {
                let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
                switch request {
                case .newNote(let notebook):
                    if !notebook.isEmpty {
                        collapsedNotebooks.remove(notebook)
                    } else {
                        isUncategorizedExpanded = true
                    }
                    model.createNote(in: notebook, title: trimmed)
                case .newNotebook:
                    model.createNotebook(title: trimmed)
                case .renameNote(let note):
                    model.renameNote(note.id, title: trimmed)
                case .renameNotebook(let notebook):
                    model.renameNotebook(notebook.id, title: trimmed)
                }
            }
            // 在提示框裡再跳錯誤提示會被系統略過，所以空白名稱直接不能按
            .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .alert("確認刪除", isPresented: $isConfirmingDeletion, presenting: deletion) { item in
            Button("取消", role: .cancel) {}
            Button("刪除", role: .destructive) {
                switch item {
                case .note(let note): model.deleteNote(note.id)
                case .notebook(let notebook, let noteIDs):
                    model.deleteNotebook(notebook.id, noteIDs: noteIDs)
                }
            }
        } message: { item in
            switch item {
            case .note(let note):
                Text("要將「\(note.title)」移到垃圾桶嗎？")
            case .notebook(let notebook, let noteIDs):
                if !noteIDs.isEmpty {
                    Text("要刪除筆記本「\(notebook.title)」嗎？裡面的 \(noteIDs.count) 篇筆記會移到垃圾桶。")
                } else {
                    Text("要刪除筆記本「\(notebook.title)」嗎？")
                }
            }
        }
        .sheet(isPresented: Binding(
            get: { movingNote != nil },
            set: { if !$0 { movingNote = nil } }
        )) {
            if let note = movingNote {
                MoveNoteSheet(note: note, notebooks: model.notebooks) { targetNotebook in
                    movingNote = nil
                    if targetNotebook != note.notebook {
                        if !targetNotebook.isEmpty {
                            collapsedNotebooks.remove(targetNotebook)
                        } else {
                            isUncategorizedExpanded = true
                        }
                        model.moveNote(note.id, to: targetNotebook)
                    }
                } onCancel: {
                    movingNote = nil
                }
                .presentationDetents([.medium, .large])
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

    private func noteRow(_ note: NoteSummary) -> some View {
        NavigationLink(value: note.id) {
            Label(note.title, systemImage: note.isKanban ? "rectangle.split.3x1" : "note.text")
        }
        .contextMenu {
            Button { movingNote = note } label: {
                Label("移到筆記本…", systemImage: "book.closed")
            }
            Button { prompt(.renameNote(note)) } label: {
                Label("重新命名", systemImage: "pencil")
            }
            Button(role: .destructive) { confirm(.note(note)) } label: {
                Label("刪除", systemImage: "trash")
            }
        }
        .swipeActions(allowsFullSwipe: false) {
            Button(role: .destructive) { confirm(.note(note)) } label: {
                Label("刪除", systemImage: "trash")
            }
            Button { prompt(.renameNote(note)) } label: {
                Label("重新命名", systemImage: "pencil")
            }
            .tint(.blue)
            Button { movingNote = note } label: {
                Label("移動", systemImage: "book.closed")
            }
            .tint(.indigo)
        }
    }

    private func prompt(_ request: NameRequest) {
        nameRequest = request
        switch request {
        case .renameNote(let note): name = note.title
        case .renameNotebook(let notebook): name = notebook.title
        case .newNote, .newNotebook: name = ""
        }
        isNaming = true
    }

    private func confirm(_ item: Deletion) {
        deletion = item
        isConfirmingDeletion = true
    }
}

private enum NameRequest {
    case newNote(String), newNotebook, renameNote(NoteSummary), renameNotebook(NotebookInfo)

    var title: String {
        switch self {
        case .newNote: "新增筆記"
        case .newNotebook: "新增筆記本"
        case .renameNote: "重新命名筆記"
        case .renameNotebook: "重新命名筆記本"
        }
    }
}

private enum Deletion {
    case note(NoteSummary), notebook(NotebookInfo, noteIDs: [String])
}

@MainActor
private struct MoveNoteSheet: View {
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
                        Label("未分類", systemImage: "tray")
                        Spacer()
                        if isUncategorized {
                            Image(systemName: "checkmark")
                                .foregroundStyle(.tint)
                        }
                    }
                }
                .foregroundStyle(.primary)
            }
            .navigationTitle("移到筆記本")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消", action: onCancel)
                }
            }
        }
    }
}
