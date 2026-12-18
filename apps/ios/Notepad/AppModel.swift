import Combine
import Foundation
import SwiftUI
import UIKit

struct NoteRoute: Hashable {
    let id: String
}

@MainActor
final class AppModel: ObservableObject {
    @Published private(set) var core: NotepadCore?
    /// 開啟時算好；在 body 裡呼叫 core.vaultPath() 會等核心的鎖
    private(set) var vaultPath = ""
    /// 目前開著的筆記編輯器，用來協調非同步存檔與磁碟變更
    weak var activeEditor: NoteEditorController?
    @Published private(set) var notebooks: [NotebookInfo] = []
    @Published private(set) var notes: [NoteSummary] = []
    @Published var selectedNoteID: String? = UserDefaults.standard.string(forKey: "selectedNoteID") {
        didSet {
            UserDefaults.standard.set(selectedNoteID, forKey: "selectedNoteID")
            if selectedNoteID != pendingNewNoteFocusID { pendingNewNoteFocusID = nil }
        }
    }
    @Published var notePath: [NoteRoute] = []
    @Published var themeFamily: String = UserDefaults.standard.string(forKey: "themeFamily") ?? "default" {
        didSet { UserDefaults.standard.set(themeFamily, forKey: "themeFamily") }
    }
    @Published var editorFontSize: Double = UserDefaults.standard.object(forKey: "editorFontSize") as? Double ?? 17 {
        didSet { UserDefaults.standard.set(editorFontSize, forKey: "editorFontSize") }
    }
    @Published var previewPreferences: PreviewPreferences = PreviewPreferences.load(
        legacySize: UserDefaults.standard.object(forKey: "editorFontSize") as? Double ?? 17
    ) {
        didSet { previewPreferences.save() }
    }
    @Published private(set) var vaultRevision = 0
    @Published private(set) var isOpeningVault = false
    @Published private(set) var todos: [TodoEntry] = []
    @Published private(set) var isWritingTodo = false
    @Published private(set) var isActivating = false
    @Published var errorMessage: String?

    let sync = SyncController()

    private var syncChanges: AnyCancellable?
    private var syncStatusChanges: AnyCancellable?
    private var lastSyncStatus: SyncController.Status = .idle
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var listRefresh: Task<Void, Never>?
    private var todoWrite: Task<Void, Never>?
    private var activationTask: Task<Void, Never>?
    private var scenePhase: ScenePhase = .inactive
    private var pendingNewNoteFocusID: String?

    init() {
        syncChanges = sync.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }
        // 同步結束（包含中途失敗、已下載部分檔案）都重新整理列表和編輯器
        syncStatusChanges = sync.$status.sink { [weak self] status in
            guard let self else { return }
            if status == .syncing {
                NoteEditorController.isSyncLocked = true
            } else if self.lastSyncStatus == .syncing {
                Task {
                    await self.sync.waitForCurrentSync()
                    guard self.sync.status != .syncing else { return }
                    NoteEditorController.isSyncLocked = false
                    await self.activeEditor?.reconcileAfterSync()
                    self.refreshList(incrementRevision: true)
                }
            }
            self.lastSyncStatus = status
        }
    }

    func openVault() async {
        guard core == nil, !isOpeningVault else { return }
        isOpeningVault = true
        defer { isOpeningVault = false }

        do {
            let (openedCore, listing, path, recoveryError) = try await Task.detached(priority: .userInitiated) {
                let directory = URL.documentsDirectory.appendingPathComponent("Notes", isDirectory: true)
                let core = try NotepadCore.open(vaultPath: directory.path)
                _ = try core.purgeTrash()
                let recoveryError: Error?
                do {
                    try NoteEditorController.recoverDrafts(core: core)
                    recoveryError = nil
                } catch {
                    recoveryError = error
                }
                return (core, try core.listVault(order: .title), core.vaultPath(), recoveryError)
            }.value
            if let recoveryError { report(recoveryError) }
            notebooks = listing.notebooks
            notes = listing.notes
            vaultPath = path
            if let selectedNoteID, summary(id: selectedNoteID) == nil {
                self.selectedNoteID = nil
            }
            core = openedCore
            activateVault()
        } catch {
            report(error)
        }
    }

    func scenePhaseChanged(_ phase: ScenePhase) {
        guard scenePhase != phase else { return }
        scenePhase = phase
        switch phase {
        case .active:
            endBackgroundTask()
            activateVault()
        case .background:
            endBackgroundTask()
            let editor = activeEditor
            if let editor {
                do {
                    try editor.writeRecoveryDraft()
                } catch {
                    report(error)
                }
            }
            // 保留同步狀態（例如已按「稍後」的大量刪除），並向系統要時間讓進行中的同步安全結束
            let drain = sync.pause()
            backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Sync and Todos") { [weak self] in
                MainActor.assumeIsolated { self?.endBackgroundTask() }
            }
            let backgroundTask = self.backgroundTask
            let activation = activationTask
            let write = todoWrite
            Task { [weak self] in
                await drain?.value
                await activation?.value
                await write?.value
                guard let self, self.scenePhase == .background else { return }
                if let editor {
                    // 同步已結束，但解除鎖定的工作可能還沒輪到執行
                    if self.sync.status != .syncing { NoteEditorController.isSyncLocked = false }
                    await editor.reconcileAfterSync()
                    if !(await editor.flushSaveAsync()) { editor.preserveUnsavedDraft() }
                }
                await self.refreshList(incrementRevision: true)?.value
                if self.backgroundTask == backgroundTask { self.endBackgroundTask() }
            }
        case .inactive:
            break
        @unknown default:
            break
        }
    }

    private func activateVault() {
        guard let core else { return }
        isActivating = true
        let previous = activationTask
        previous?.cancel()
        let drain = sync.pause()
        let write = todoWrite
        activationTask = Task {
            await previous?.value
            await drain?.value
            await write?.value
            guard !Task.isCancelled else { return }
            await applyPendingTodoChanges(core: core)
            guard !Task.isCancelled else { return }
            await refreshList(incrementRevision: true)?.value
            guard !Task.isCancelled else { return }
            activationTask = nil
            isActivating = false
            restartSync()
        }
    }

    func restartSync() {
        guard scenePhase == .active, !isActivating, let core else { return }
        sync.start(core: core, settings: SyncSettings.load())
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    func refreshNotes() async {
        while let activation = activationTask { await activation.value }
        guard scenePhase == .active else { return }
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
        await refreshList(incrementRevision: true)?.value
    }

    func resolveSyncDeletion(_ policy: DeletionPolicy) {
        Task {
            while let activation = activationTask { await activation.value }
            guard scenePhase == .active else { return }
            sync.resolveDeletion(policy)
        }
    }

    func themeID(dark: Bool) -> String {
        resolveTheme(family: themeFamily, dark: dark)
    }

    func summary(id: String) -> NoteSummary? {
        notes.first { $0.id == id }
    }

    func pushNote(_ id: String) {
        let route = NoteRoute(id: id)
        guard notePath.last != route else { return }
        notePath.append(route)
    }

    func openNoteLink(_ href: String, from editor: NoteEditorController) {
        guard let core else { return }
        let previousPath = notePath
        let previousSelection = selectedNoteID
        Task { [weak editor] in
            let id = await Task.detached(priority: .userInitiated) {
                let prefix = "notepad-note:"
                if href.prefix(prefix.count).lowercased() == prefix {
                    let target = String(href.dropFirst(prefix.count))
                    return (try? core.readNote(id: target))?.summary.id
                }
                return core.resolveNoteLink(href: href)?.id
            }.value
            guard let id, let editor, activeEditor === editor, id != editor.noteID,
                  selectedNoteID == previousSelection, notePath == previousPath else { return }
            pushNote(id)
        }
    }

    func noteSaved(_ summary: NoteSummary) {
        refreshList(incrementRevision: true)
        sync.noteEdited()
    }

    func createNote(in notebook: String) {
        guard let core else { return }
        Task {
            do {
                let id = try await Task.detached(priority: .userInitiated) {
                    try core.createNote(title: "Untitled Note", notebook: notebook).id
                }.value
                await refreshList(incrementRevision: true)?.value
                sync.noteEdited()
                pendingNewNoteFocusID = id
                selectedNoteID = id
            } catch {
                report(error)
            }
        }
    }

    func createDailyNote(on date: String) async -> String? {
        guard !isWritingTodo, !isActivating, sync.status != .syncing, core != nil else { return nil }
        isWritingTodo = true
        let write = Task { () -> String? in
            defer {
                isWritingTodo = false
                todoWrite = nil
            }
            guard !isActivating, sync.status != .syncing else { return nil }
            var createdID: String?
            await runVaultChange(incrementRevision: true, refreshOnError: true) { core in
                try core.openDailyNote(date: date, notebook: "")
            } onSuccess: { summary in
                createdID = summary.id
            }
            await listRefresh?.value
            return createdID
        }
        todoWrite = Task { _ = await write.value }
        return await write.value
    }

    func takeNewNoteFocus(for id: String) -> Bool {
        guard pendingNewNoteFocusID == id, selectedNoteID == id else { return false }
        pendingNewNoteFocusID = nil
        return true
    }

    func createNotebook(title: String) {
        changeVault { core in
            _ = try core.createNotebook(title: title)
        }
    }

    func renameNote(
        _ id: String, title: String, editor: NoteEditorController? = nil,
        expectedTitle: String? = nil,
        onCompletion: ((Bool) -> Void)? = nil
    ) {
        mutateNote(id, editor: editor, expectedTitle: expectedTitle, clearsTitleDraft: true,
                   onCompletion: onCompletion) { core in
            _ = try core.renameNote(id: id, title: title)
        }
    }

    func moveNote(_ id: String, to notebook: String) {
        mutateNote(id) { core in
            _ = try core.moveNote(id: id, notebook: notebook)
        }
    }

    func setNotePinned(_ id: String, pinned: Bool) {
        mutateNote(id) { core in
            _ = try core.setNotePinned(id: id, pinned: pinned)
        }
    }

    func deleteNote(_ id: String) {
        Task {
            let editor = activeEditor
            // 先非同步存下編輯中的內容，垃圾桶裡才是最新版本，也不阻塞主執行緒
            guard await flushOpenNoteIfNeeded(matching: [id]) else { return }
            await runVaultChange(incrementRevision: true) { core in
                try core.deleteNote(id: id)
            } onSuccess: { _ in
                if editor?.noteID == id { editor?.pendingTitleDraft = nil }
                if self.activeEditor?.noteID == id { self.activeEditor?.pendingTitleDraft = nil }
                if self.selectedNoteID == id {
                    self.selectedNoteID = nil
                }
            }
        }
    }

    func renameNotebook(_ id: String, title: String) {
        changeVault { core in
            _ = try core.renameNotebook(id: id, title: title)
        }
    }

    func deleteNotebook(_ id: String, noteIDs: [String]) {
        let confirmed = Set(noteIDs)
        Task {
            guard await flushOpenNoteIfNeeded(matching: confirmed) else { return }
            await runVaultChange(incrementRevision: true, refreshOnError: true) { core in
                try core.deleteNotebook(id: id, notes: noteIDs)
            } onSuccess: { _ in
                if let selected = self.selectedNoteID, confirmed.contains(selected) {
                    self.selectedNoteID = nil
                }
            }
        }
    }

    func report(_ error: Error) {
        errorMessage = Self.message(for: error)
    }

    static func message(for error: Error) -> String {
        guard let error = error as? CoreError else {
            return "The operation failed: \(error.localizedDescription)"
        }
        switch error {
        case .NotFound(let message): return "Item not found: \(message)"
        case .InvalidInput(let message): return "Invalid input: \(message)"
        case .Io(let message): return "File error: \(message)"
        case .Auth(let message): return "Authentication failed: \(message)"
        case .Sync(let message): return "Sync failed: \(message)"
        case .MassDeletion(let message, _, _, _, _, _): return message
        case .Unsupported(let message): return "Unsupported on this platform: \(message)"
        }
    }

    /// 存不了檔時不繼續操作，衝突提示會留在畫面上
    private func flushOpenNoteIfNeeded(matching ids: Set<String>) async -> Bool {
        guard let editor = activeEditor, ids.contains(editor.noteID) else { return true }
        return await editor.flushSaveAsync()
    }

    func performTodoWrite<Value: Sendable>(
        noteID: String? = nil,
        onSuccess: @escaping (Value) -> Void = { _ in },
        onFailure: @escaping (Error) -> Void = { _ in },
        _ change: @escaping @Sendable (NotepadCore) throws -> Value
    ) {
        guard !isWritingTodo, !isActivating, sync.status != .syncing else { return }
        isWritingTodo = true
        todoWrite = Task {
            defer {
                isWritingTodo = false
                todoWrite = nil
            }
            if let noteID, !(await flushOpenNoteIfNeeded(matching: [noteID])) { return }
            guard !isActivating, sync.status != .syncing else { return }
            await runVaultChange(
                incrementRevision: true, refreshOnError: true, change,
                onSuccess: onSuccess, onFailure: onFailure
            )
            await listRefresh?.value
        }
    }

    private func mutateNote(
        _ id: String,
        editor suppliedEditor: NoteEditorController? = nil,
        expectedTitle: String? = nil,
        clearsTitleDraft: Bool = false,
        onCompletion: ((Bool) -> Void)? = nil,
        _ change: @escaping @Sendable (NotepadCore) throws -> Void
    ) {
        guard let core else {
            onCompletion?(false)
            return
        }
        if let editor = suppliedEditor ?? activeEditor, editor.noteID == id {
            Task {
                do {
                    guard try await editor.performCoordinatedMutation(
                        core: core, requiresIdleSync: suppliedEditor != nil,
                        expectedTitle: expectedTitle, clearsTitleDraft: clearsTitleDraft, change
                    ) else {
                        if expectedTitle != nil { refreshList(incrementRevision: true) }
                        onCompletion?(false)
                        return
                    }
                    refreshList(incrementRevision: true)
                    sync.noteEdited()
                    onCompletion?(true)
                } catch {
                    refreshList(incrementRevision: true)
                    report(error)
                    onCompletion?(false)
                }
            }
            return
        }
        changeVault(incrementRevision: true) { core in
            try change(core)
        }
    }

    private func changeVault<Value: Sendable>(
        incrementRevision: Bool = false,
        refreshOnError: Bool = false,
        _ change: @escaping @Sendable (NotepadCore) throws -> Value,
        onSuccess: @escaping (Value) -> Void = { _ in }
    ) {
        Task {
            await runVaultChange(
                incrementRevision: incrementRevision,
                refreshOnError: refreshOnError,
                change,
                onSuccess: onSuccess
            )
        }
    }

    private func runVaultChange<Value: Sendable>(
        incrementRevision: Bool = false,
        refreshOnError: Bool = false,
        _ change: @escaping @Sendable (NotepadCore) throws -> Value,
        onSuccess: @escaping (Value) -> Void = { _ in },
        onFailure: (Error) -> Void = { _ in }
    ) async {
        guard let core else { return }
        do {
            let result = try await Task.detached(priority: .userInitiated) {
                try change(core)
            }.value
            onSuccess(result)
            refreshList(incrementRevision: incrementRevision)
            sync.noteEdited()
        } catch {
            onFailure(error)
            if refreshOnError {
                refreshList(incrementRevision: incrementRevision)
            }
            report(error)
        }
    }

    @discardableResult
    func refreshList(incrementRevision: Bool = false) -> Task<Void, Never>? {
        guard let core else { return nil }
        let previous = listRefresh
        let refresh = Task { [weak self] in
            await previous?.value
            do {
                let (listing, todoResult) = try await Task.detached(priority: .userInitiated) {
                    let listing = try core.listVault(order: .title)
                    let todos = Result { try TodoEntry.load(core: core, notes: listing.notes.filter(\.isTodo)) }
                    if case .success(let entries) = todos {
                        Self.publishTodoWidgetSnapshot(entries)
                    }
                    return (listing, todos)
                }.value
                guard let self else { return }
                self.notebooks = listing.notebooks
                self.notes = listing.notes
                switch todoResult {
                case .success(let todos): self.todos = todos
                case .failure(let error): self.report(error)
                }
                // 開著的筆記被同步刪除時關閉；畫面消失時會保留未存的草稿
                if let selected = self.selectedNoteID, self.summary(id: selected) == nil {
                    self.selectedNoteID = nil
                }
                if !self.notePath.isEmpty {
                    let ids = Set(listing.notes.map(\.id))
                    if let firstMissing = self.notePath.firstIndex(where: { !ids.contains($0.id) }) {
                        self.notePath.removeSubrange(firstMissing...)
                    }
                }
            } catch {
                self?.report(error)
            }
            if incrementRevision { self?.vaultRevision += 1 }
        }
        listRefresh = refresh
        return refresh
    }
}
