import Combine
import Foundation
import SwiftUI

@MainActor
final class AppModel: ObservableObject {
    @Published private(set) var core: NotepadCore?
    @Published private(set) var tree: FolderNode?
    @Published var selectedNoteID: String? = UserDefaults.standard.string(forKey: "selectedNoteID") {
        didSet { UserDefaults.standard.set(selectedNoteID, forKey: "selectedNoteID") }
    }
    @Published var themeFamily: String = UserDefaults.standard.string(forKey: "themeFamily") ?? "default" {
        didSet { UserDefaults.standard.set(themeFamily, forKey: "themeFamily") }
    }
    @Published var editorFontSize: Double = UserDefaults.standard.object(forKey: "editorFontSize") as? Double ?? 17 {
        didSet { UserDefaults.standard.set(editorFontSize, forKey: "editorFontSize") }
    }
    @Published private(set) var vaultRevision = 0
    @Published private(set) var isOpeningVault = false
    @Published var errorMessage: String?

    let sync = SyncController()

    private var syncChanges: AnyCancellable?
    private var treeRefresh: Task<Void, Never>?
    private var isInForeground = false

    init() {
        syncChanges = sync.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }
        sync.onSyncFinished = { [weak self] _ in
            self?.refreshTree(incrementRevision: true)
        }
    }

    func openVault() async {
        guard core == nil, !isOpeningVault else { return }
        isOpeningVault = true
        defer { isOpeningVault = false }

        do {
            let (openedCore, initialTree) = try await Task.detached(priority: .userInitiated) {
                let directory = URL.documentsDirectory.appendingPathComponent("Notes", isDirectory: true)
                let core = try NotepadCore.open(vaultPath: directory.path)
                _ = try core.purgeTrash()
                return (core, try core.tree(order: .title))
            }.value
            tree = initialTree
            if let selectedNoteID, summary(id: selectedNoteID) == nil {
                self.selectedNoteID = nil
            }
            core = openedCore
            restartSync()
        } catch {
            report(error)
        }
    }

    func scenePhaseChanged(_ phase: ScenePhase) {
        switch phase {
        case .active:
            guard !isInForeground else { return }
            isInForeground = true
            refreshTree(incrementRevision: true)
            restartSync()
        case .background:
            isInForeground = false
            sync.stop()
        case .inactive:
            break
        @unknown default:
            break
        }
    }

    func restartSync() {
        guard isInForeground, let core else { return }
        sync.start(core: core, settings: SyncSettings.load())
    }

    func refreshNotes() async {
        sync.syncNow()
        await refreshTree(incrementRevision: true)?.value
    }

    func themeID(dark: Bool) -> String {
        resolveTheme(family: themeFamily, dark: dark)
    }

    func summary(id: String) -> NoteSummary? {
        func find(in folder: FolderNode) -> NoteSummary? {
            if let note = folder.notes.first(where: { $0.id == id }) {
                return note
            }
            for child in folder.folders {
                if let note = find(in: child) { return note }
            }
            return nil
        }
        return tree.flatMap { find(in: $0) }
    }

    func openNoteLink(_ href: String) {
        guard let core else { return }
        let previousSelection = selectedNoteID
        Task {
            let note = await Task.detached(priority: .userInitiated) {
                core.resolveNoteLink(href: href)
            }.value
            guard let note, selectedNoteID == previousSelection else { return }
            selectedNoteID = note.id
        }
    }

    func noteSaved(_ summary: NoteSummary) {
        refreshTree()
        sync.noteEdited()
    }

    func createNote(in folder: String, title: String) {
        changeVault { core in
            try core.createNote(title: title, folder: folder).id
        } onSuccess: { id in
            self.selectedNoteID = id
        }
    }

    func createFolder(in parent: String, name: String) {
        changeVault { core in
            _ = try core.createFolder(parent: parent, name: name)
        }
    }

    func renameNote(_ id: String, title: String) {
        changeVault(incrementRevision: true) { core in
            _ = try core.renameNote(id: id, title: title)
        }
    }

    func deleteNote(_ id: String) {
        changeVault { core in
            try core.deleteNote(id: id)
        } onSuccess: { _ in
            if self.selectedNoteID == id {
                self.selectedNoteID = nil
            }
        }
    }

    func renameFolder(_ path: String, name: String) {
        changeVault(incrementRevision: true) { core in
            _ = try core.renameFolder(path: path, newName: name)
        }
    }

    func deleteFolder(_ path: String) {
        changeVault { core in
            try core.deleteFolder(path: path)
        }
    }

    func report(_ error: Error) {
        guard let error = error as? CoreError else {
            errorMessage = "操作失敗：\(error.localizedDescription)"
            return
        }
        switch error {
        case .NotFound(let message): errorMessage = "找不到項目：\(message)"
        case .InvalidInput(let message): errorMessage = "輸入無效：\(message)"
        case .Io(let message): errorMessage = "檔案讀寫失敗：\(message)"
        case .Auth(let message): errorMessage = "驗證失敗：\(message)"
        case .Sync(let message): errorMessage = "同步失敗：\(message)"
        case .MassDeletion(let message, _, _, _, _, _): errorMessage = message
        case .Unsupported(let message): errorMessage = "目前的系統不支援這項操作：\(message)"
        }
    }

    private func changeVault<Value: Sendable>(
        incrementRevision: Bool = false,
        _ change: @escaping @Sendable (NotepadCore) throws -> Value,
        onSuccess: @escaping (Value) -> Void = { _ in }
    ) {
        guard let core else { return }
        Task {
            do {
                let result = try await Task.detached(priority: .userInitiated) {
                    try change(core)
                }.value
                onSuccess(result)
                refreshTree(incrementRevision: incrementRevision)
                sync.noteEdited()
            } catch {
                report(error)
            }
        }
    }

    @discardableResult
    private func refreshTree(incrementRevision: Bool = false) -> Task<Void, Never>? {
        guard let core else { return nil }
        let previous = treeRefresh
        let refresh = Task { [weak self] in
            await previous?.value
            do {
                let latest = try await Task.detached(priority: .userInitiated) {
                    try core.tree(order: .title)
                }.value
                self?.tree = latest
            } catch {
                self?.report(error)
            }
            if incrementRevision { self?.vaultRevision += 1 }
        }
        treeRefresh = refresh
        return refresh
    }
}
