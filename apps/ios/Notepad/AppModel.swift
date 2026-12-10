import Combine
import Foundation
import SwiftUI
import UIKit

@MainActor
final class AppModel: ObservableObject {
    @Published private(set) var core: NotepadCore?
    /// 開啟時算好；在 body 裡呼叫 core.vaultPath() 會等核心的鎖
    private(set) var vaultPath = ""
    /// 目前開著的筆記畫面提供：存檔成功（或不是這篇）回傳 true
    var flushOpenNote: ((String) -> Bool)?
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
    private var syncStatusChanges: AnyCancellable?
    private var lastSyncStatus: SyncController.Status = .idle
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var treeRefresh: Task<Void, Never>?
    private var isInForeground = false

    init() {
        syncChanges = sync.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }
        // 同步結束（包含中途失敗、已下載部分檔案）都重新整理列表和編輯器
        syncStatusChanges = sync.$status.sink { [weak self] status in
            guard let self else { return }
            NoteEditorController.isSyncLocked = status == .syncing
            if self.lastSyncStatus == .syncing, status != .syncing {
                self.refreshTree(incrementRevision: true)
            }
            self.lastSyncStatus = status
        }
    }

    func openVault() async {
        guard core == nil, !isOpeningVault else { return }
        isOpeningVault = true
        defer { isOpeningVault = false }

        do {
            let (openedCore, initialTree, path) = try await Task.detached(priority: .userInitiated) {
                let directory = URL.documentsDirectory.appendingPathComponent("Notes", isDirectory: true)
                let core = try NotepadCore.open(vaultPath: directory.path)
                _ = try core.purgeTrash()
                return (core, try core.tree(order: .title), core.vaultPath())
            }.value
            tree = initialTree
            vaultPath = path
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
            endBackgroundTask()
            refreshTree(incrementRevision: true)
            restartSync()
        case .background:
            isInForeground = false
            // 保留同步狀態（例如已按「稍後」的大量刪除），並向系統要時間讓進行中的同步安全結束
            let drain = sync.pause()
            backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "同步") { [weak self] in
                MainActor.assumeIsolated { self?.endBackgroundTask() }
            }
            Task { [weak self] in
                await drain?.value
                self?.endBackgroundTask()
            }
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

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    func refreshNotes() async {
        if sync.isEnabled {
            sync.syncNow()
            // 等這次同步跑完（最多約 60 秒），下拉的轉圈才收起；同步結束時會自動重新整理列表
            for _ in 0..<5 where sync.status != .syncing {
                try? await Task.sleep(nanoseconds: 200_000_000)
            }
            for _ in 0..<300 where sync.status == .syncing {
                try? await Task.sleep(nanoseconds: 200_000_000)
            }
        }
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
        guard saveOpenNote(id) else { return }
        changeVault(incrementRevision: true) { core in
            _ = try core.renameNote(id: id, title: title)
        }
    }

    func deleteNote(_ id: String) {
        // 先存下編輯中的內容，垃圾桶裡才是最新版本
        guard saveOpenNote(id) else { return }
        changeVault { core in
            try core.deleteNote(id: id)
        } onSuccess: { _ in
            if self.selectedNoteID == id {
                self.selectedNoteID = nil
            }
        }
    }

    func renameFolder(_ path: String, name: String) {
        // 資料夾改名會改變外部 .md 筆記的 id，先存下開著的筆記
        if let selectedNoteID, !saveOpenNote(selectedNoteID) { return }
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

    /// 存不了檔時不繼續操作，衝突提示會留在畫面上
    private func saveOpenNote(_ id: String) -> Bool {
        flushOpenNote?(id) ?? true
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
                guard let self else { return }
                self.tree = latest
                // 開著的筆記被同步刪除或搬走時關閉；畫面消失時會保留未存的草稿
                if let selected = self.selectedNoteID, self.summary(id: selected) == nil {
                    self.selectedNoteID = nil
                }
            } catch {
                self?.report(error)
            }
            if incrementRevision { self?.vaultRevision += 1 }
        }
        treeRefresh = refresh
        return refresh
    }
}
