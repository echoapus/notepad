import Combine
import Foundation

@MainActor
final class SyncController: ObservableObject {
    enum Status: Equatable, Sendable {
        case idle, syncing, offline, error(String)
    }

    @Published private(set) var status: Status = .idle
    @Published private(set) var lastReport: SyncReport?
    @Published private(set) var lastSyncDate: Date?
    @Published private(set) var conflicts: [ConflictInfo] = []
    @Published private(set) var isEnabled = false
    /// 自動同步因大量刪除而暫停，等待使用者選擇處理方式。
    @Published private(set) var pendingDeletion: PendingDeletion?

    struct PendingDeletion: Equatable {
        let deleted: UInt32
        let total: UInt32
    }

    var onSyncFinished: ((SyncReport) -> Void)?

    private var core: NotepadCore?
    private var settings = SyncSettings()
    private var generation: UInt64 = 0
    private var lifecycleTask: Task<Void, Never>?
    private var conflictTask: Task<Void, Never>?
    private var isStarting = false
    private var isRunning = false

    var statusText: String {
        switch status {
        case .idle:
            if !isEnabled { return "未啟用同步" }
            return lastSyncDate == nil ? "尚未同步" : "已同步"
        case .syncing:
            return "同步中"
        case .offline:
            return "離線"
        case .error(let message):
            return message
        }
    }

    init() {
        #if DEBUG
        assert(Self.failureStatus(CoreError.Sync(message: "WebDAV: error sending request for url (…)")) == .offline)
        assert(Self.failureStatus(CoreError.Sync(message: "WebDAV: PROPFIND /: server error (503 Service Unavailable)")) != .offline)
        #endif
    }

    func start(core: NotepadCore, settings: SyncSettings) {
        let sameVault = self.core === core
        let sameTarget = self.settings.targetMatches(settings)
        stopScheduler()
        if !sameVault {
            conflicts = []
        }
        if !sameVault || !sameTarget {
            lastReport = nil
            lastSyncDate = nil
        }

        self.core = core
        self.settings = settings
        isEnabled = settings.kind != .none
        refreshConflicts(core: core)
        guard isEnabled else { return }

        let generation = self.generation
        let previous = lifecycleTask
        let target = settings.target
        let listener = SyncListenerBridge { [weak self] event in
            guard let self, self.generation == generation else { return }
            switch event {
            case .started:
                self.status = .syncing
            case .finished(let report):
                self.lastReport = report
                self.lastSyncDate = Date(timeIntervalSince1970: TimeInterval(report.finishedUnix))
                self.status = .idle
                if let core = self.core {
                    self.refreshConflicts(core: core)
                }
                self.onSyncFinished?(report)
            case .failed(let error):
                self.handleFailure(error)
            }
        }

        isStarting = true
        lifecycleTask = Task { [weak self] in
            await previous?.value
            guard self?.generation == generation else { return }
            do {
                try await Task.detached(priority: .userInitiated) {
                    try core.startAutoSync(target: target, listener: listener)
                }.value
                guard let self, self.generation == generation else { return }
                self.isStarting = false
                self.isRunning = true
                core.triggerSync()
            } catch {
                guard let self, self.generation == generation else { return }
                self.isStarting = false
                self.status = Self.failureStatus(error)
            }
        }
    }

    func stop() {
        stopScheduler()
        core = nil
        settings = SyncSettings()
        isEnabled = false
        lastReport = nil
        lastSyncDate = nil
        conflicts = []
    }

    func syncNow() {
        guard let core, isEnabled, !isStarting else { return }
        if isRunning {
            core.triggerSync()
        } else {
            start(core: core, settings: settings)
        }
    }

    /// 依使用者選擇處理大量刪除：`.allow` 照常刪除、`.restore` 還原檔案。
    func resolveDeletion(_ policy: DeletionPolicy) {
        pendingDeletion = nil
        guard let core, isEnabled, isRunning else { return }
        let generation = self.generation
        let target = settings.target
        status = .syncing
        Task { [weak self] in
            do {
                let report = try await Task.detached(priority: .userInitiated) {
                    try core.syncNow(target: target, deletions: policy)
                }.value
                guard let self, self.generation == generation else { return }
                self.lastReport = report
                self.lastSyncDate = Date(timeIntervalSince1970: TimeInterval(report.finishedUnix))
                self.status = .idle
                self.refreshConflicts(core: core)
                self.onSyncFinished?(report)
            } catch {
                guard let self, self.generation == generation else { return }
                self.handleFailure(error)
            }
        }
    }

    /// 這次先不同步；下一次自動同步會再詢問。
    func dismissDeletion() {
        pendingDeletion = nil
    }

    private func handleFailure(_ error: Error) {
        if case .MassDeletion(_, let deleted, let total) = error as? CoreError {
            pendingDeletion = PendingDeletion(deleted: deleted, total: total)
        }
        status = Self.failureStatus(error)
    }

    func syncIfRunning() {
        guard let core, isEnabled, isRunning, status != .syncing else { return }
        core.triggerSync()
    }

    func noteEdited() {
        guard isRunning else { return }
        core?.notifyEdited()
    }

    func refreshConflicts() {
        guard let core else {
            conflicts = []
            return
        }
        refreshConflicts(core: core)
    }

    func refreshConflicts(core: NotepadCore) {
        if let currentCore = self.core, currentCore !== core { return }
        conflictTask?.cancel()
        conflictTask = Task { [weak self] in
            let worker = Task.detached(priority: .utility) { try core.conflicts() }
            guard let latest = try? await worker.value, !Task.isCancelled else { return }
            guard let self, self.core === core else { return }
            self.conflicts = latest
        }
    }

    nonisolated static func failureStatus(_ error: Error) -> Status {
        if let coreError = error as? CoreError {
            switch coreError {
            case .Auth:
                return .error("WebDAV 驗證失敗，請確認帳號、密碼與存取權限。")
            case .Sync(let message):
                // shortcut: FFI 只回傳錯誤字串，提供結構化網路錯誤後改用錯誤類別。
                let detail = message.lowercased()
                if detail.hasPrefix("webdav: error sending request") ||
                    detail.contains("connection reset by peer") ||
                    detail.contains("network is unreachable") ||
                    detail.contains("operation timed out") {
                    return .offline
                }
                if detail.contains("expected an http(s) webdav collection url") ||
                    detail.hasPrefix("webdav: relative url without a base") {
                    return .error("WebDAV 伺服器網址無效。")
                }
                if detail.contains("vault and remote folders overlap") {
                    return .error("同步資料夾與 Vault 不可位於彼此的路徑內。")
                }
                return .error("同步失敗，請確認同步設定與遠端資料夾。")
            case .MassDeletion:
                return .error("同步已暫停：這次同步會刪除大量檔案。")
            case .Io:
                return .error("無法讀寫同步所需的資料，請確認存取權限。")
            case .InvalidInput:
                return .error("同步設定有誤，請確認輸入的資料。")
            case .NotFound:
                return .error("找不到同步所需的項目。")
            case .Unsupported:
                return .error("目前的系統不支援這項同步操作。")
            }
        }
        if let networkError = error as? URLError {
            switch networkError.code {
            case .notConnectedToInternet, .networkConnectionLost, .cannotFindHost,
                 .cannotConnectToHost, .dnsLookupFailed, .timedOut:
                return .offline
            default:
                break
            }
        }
        return .error("同步失敗，請稍後再試。")
    }

    private func stopScheduler() {
        generation &+= 1
        conflictTask?.cancel()
        conflictTask = nil
        isStarting = false
        isRunning = false
        pendingDeletion = nil
        status = .idle
        guard let core, isEnabled else { return }

        // Rust 會等待同步執行緒結束，下一次啟動必須等這次停止完成。
        let previous = lifecycleTask
        lifecycleTask = Task {
            await previous?.value
            await Task.detached(priority: .utility) { core.stopAutoSync() }.value
        }
    }
}

private final class SyncListenerBridge: SyncListener {
    enum Event: @unchecked Sendable {
        case started, finished(SyncReport), failed(CoreError)
    }

    private let receive: @MainActor @Sendable (Event) -> Void

    init(receive: @escaping @MainActor @Sendable (Event) -> Void) {
        self.receive = receive
    }

    func onSyncStarted() { deliver(.started) }
    func onSyncFinished(report: SyncReport) { deliver(.finished(report)) }
    func onSyncFailed(error: CoreError) { deliver(.failed(error)) }

    private func deliver(_ event: Event) {
        DispatchQueue.main.async { [receive] in
            MainActor.assumeIsolated {
                receive(event)
            }
        }
    }
}

private extension SyncSettings {
    func targetMatches(_ other: Self) -> Bool {
        guard kind == other.kind else { return false }
        switch kind {
        case .none:
            return true
        case .webdav:
            return webdavURL == other.webdavURL && webdavUsername == other.webdavUsername
        case .localDir:
            return localDirPath == other.localDirPath
        }
    }
}
