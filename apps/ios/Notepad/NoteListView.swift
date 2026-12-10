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

    var body: some View {
        List(selection: $model.selectedNoteID) {
            if let tree = model.tree {
                FolderRows(folder: tree, prompt: prompt, confirm: confirm)
            }
        }
        .navigationTitle("筆記")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button { prompt(.newNote("")) } label: {
                    Label("新增筆記", systemImage: "plus")
                }
                Button { prompt(.newFolder("")) } label: {
                    Label("新增資料夾", systemImage: "folder.badge.plus")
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
                let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !name.isEmpty else {
                    model.report(CoreError.InvalidInput(message: "請輸入名稱。"))
                    return
                }
                switch request {
                case .newNote(let folder): model.createNote(in: folder, title: name)
                case .newFolder(let parent): model.createFolder(in: parent, name: name)
                case .renameNote(let note): model.renameNote(note.id, title: name)
                case .renameFolder(let folder): model.renameFolder(folder.path, name: name)
                }
            }
        }
        .alert("確認刪除", isPresented: $isConfirmingDeletion, presenting: deletion) { item in
            Button("取消", role: .cancel) {}
            Button("刪除", role: .destructive) {
                switch item {
                case .note(let note): model.deleteNote(note.id)
                case .folder(let folder): model.deleteFolder(folder.path)
                }
            }
        } message: { item in
            switch item {
            case .note(let note): Text("要將「\(note.title)」移到垃圾桶嗎？")
            case .folder(let folder): Text("要刪除「\(folder.name)」嗎？僅可刪除空資料夾。")
            }
        }
    }

    private func prompt(_ request: NameRequest) {
        nameRequest = request
        switch request {
        case .renameNote(let note): name = note.title
        case .renameFolder(let folder): name = folder.name
        case .newNote, .newFolder: name = ""
        }
        isNaming = true
    }

    private func confirm(_ item: Deletion) {
        deletion = item
        isConfirmingDeletion = true
    }
}

private enum NameRequest {
    case newNote(String), newFolder(String), renameNote(NoteSummary), renameFolder(FolderNode)

    var title: String {
        switch self {
        case .newNote: "新增筆記"
        case .newFolder: "新增資料夾"
        case .renameNote: "重新命名筆記"
        case .renameFolder: "重新命名資料夾"
        }
    }
}

private enum Deletion {
    case note(NoteSummary), folder(FolderNode)
}

@MainActor
private struct FolderRows: View {
    let folder: FolderNode
    let prompt: (NameRequest) -> Void
    let confirm: (Deletion) -> Void

    var body: some View {
        ForEach(folder.folders, id: \.path) { child in
            DisclosureGroup {
                FolderRows(folder: child, prompt: prompt, confirm: confirm)
            } label: {
                Label(child.name, systemImage: "folder")
                    .contextMenu {
                        Button { prompt(.newNote(child.path)) } label: {
                            Label("新增筆記", systemImage: "plus")
                        }
                        Button { prompt(.newFolder(child.path)) } label: {
                            Label("新增資料夾", systemImage: "folder.badge.plus")
                        }
                    }
            }
            .swipeActions(allowsFullSwipe: false) {
                Button(role: .destructive) { confirm(.folder(child)) } label: {
                    Label("刪除", systemImage: "trash")
                }
                Button { prompt(.renameFolder(child)) } label: {
                    Label("重新命名", systemImage: "pencil")
                }
                .tint(.blue)
            }
        }
        ForEach(folder.notes, id: \.id) { note in
            NavigationLink(value: note.id) {
                Label(note.title, systemImage: note.isKanban ? "rectangle.split.3x1" : "note.text")
            }
            .swipeActions(allowsFullSwipe: false) {
                Button(role: .destructive) { confirm(.note(note)) } label: {
                    Label("刪除", systemImage: "trash")
                }
                Button { prompt(.renameNote(note)) } label: {
                    Label("重新命名", systemImage: "pencil")
                }
                .tint(.blue)
            }
        }
    }
}
