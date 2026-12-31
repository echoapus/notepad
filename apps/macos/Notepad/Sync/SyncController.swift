import Combine
import Foundation
import SwiftUI

@MainActor
final class SyncController: ObservableObject {
    enum Status: Equatable, Sendable {
        case idle, syncing, offline, pausedForDeletion, error(String)
    }

    @Published private(set) var status: Status = .idle {
        didSet {
            guard status != oldValue else { return }
            if status == .syncing, let core {
                progress.start(core: core)
            } else {
                progress.stop()
            }
        }
    }
    let progress = SyncProgressMonitor()
    @Published private(set) var lastSyncDate: Date?
    @Published private(set) var conflicts: [ConflictInfo] = []
    @Published private(set) var encryptionStatus: SyncEncryptionStatus?
    @Published private(set) var isWorkingOnEncryption = false
    @Published private(set) var encryptionError: String?
    @Published private(set) var isEnabled = false
    /// 筆記資料夾在垃圾桶裡：清空垃圾桶會刪掉筆記，同步可能把刪除擴散到另一端，所以不啟動同步
    @Published private(set) var isVaultInTrash = false
    @Published private(set) var deletionAlert: PendingDeletion?
    @Published private(set) var pendingDeletion: PendingDeletion?
    /// 定期同步間隔（分鐘）；變更後立即以新間隔重啟排程
    @Published var intervalMinutes: Int = SyncController.storedIntervalMinutes() {
        didSet {
            guard intervalMinutes != oldValue else { return }
            UserDefaults.standard.set(intervalMinutes, forKey: Self.intervalKey)
            restartSchedulerIfActive()
        }
    }
    /// 大量刪除警告門檻（百分比）；變更後以新門檻重啟排程
    @Published var deletionPercent: Int = SyncController.storedDeletionPercent() {
        didSet {
            let normalized = Self.deletionPercentChoices.contains(deletionPercent) ? deletionPercent : 30
            if deletionPercent != normalized {
                deletionPercent = normalized
                return
            }
            guard Self.storedDeletionPercent() != normalized else { return }
            UserDefaults.standard.set(normalized, forKey: Self.deletionPercentKey)
            restartSchedulerIfActive()
        }
    }
    /// 大量刪除警告最少刪除檔案數；變更後以新門檻重啟排程
    @Published var deletionMinFiles: Int = SyncController.storedDeletionMinFiles() {
        didSet {
            let clamped = min(max(deletionMinFiles, Self.minDeletionFiles), Self.maxDeletionFiles)
            if deletionMinFiles != clamped {
                deletionMinFiles = clamped
                return
            }
            guard Self.storedDeletionMinFiles() != clamped else { return }
            UserDefaults.standard.set(clamped, forKey: Self.deletionMinFilesKey)
            restartSchedulerIfActive()
        }
    }

    static let intervalChoices = [1, 5, 15, 30, 60]
    static let deletionPercentChoices = [20, 30, 50]
    static let minDeletionFiles = 1
    static let maxDeletionFiles = 50
    private static let intervalKey = "syncIntervalMinutes"
    private static let deletionPercentKey = "syncDeletionPercent"
    private static let deletionMinFilesKey = "syncDeletionMinFiles"

    private static func storedIntervalMinutes() -> Int {
        let stored = UserDefaults.standard.integer(forKey: intervalKey)
        return intervalChoices.contains(stored) ? stored : 5
    }

    private static func storedDeletionPercent() -> Int {
        let stored = UserDefaults.standard.integer(forKey: deletionPercentKey)
        return deletionPercentChoices.contains(stored) ? stored : 30
    }

    private static func storedDeletionMinFiles() -> Int {
        let stored = UserDefaults.standard.integer(forKey: deletionMinFilesKey)
        guard stored >= minDeletionFiles else { return minDeletionFiles }
        return min(stored, maxDeletionFiles)
    }

    var deletionLimit: DeletionLimit {
        DeletionLimit(percent: UInt32(deletionPercent), minFiles: UInt32(deletionMinFiles))
    }

    /// 等待刪除確認時不重啟：確認完成後的啟動流程本來就會讀取最新設定
    /// 重啟會取消排程中的編輯後同步，所以啟動後立即同步一次補上
    private func restartSchedulerIfActive() {
        if isRunning || isStarting, pendingDeletion == nil, let core {
            stopScheduler()
            startScheduler(core: core, triggerImmediately: true)
        }
    }

    struct PendingDeletion: Equatable {
        let total: UInt32
        let localMissing: UInt32
        let remoteMissing: UInt32
        let fingerprint: UInt64
    }

    private var core: NotepadCore?
    private var vaultPath = ""
    private var settings = SyncSettings()
    private var generation: UInt64 = 0
    private var lifecycleTask: Task<Void, Never>?
    private var conflictTask: Task<Void, Never>?
    private var isStarting = false
    private var isRunning = false
    private var isPerformingEncryptionAction = false
    private var encryptionStatusNeedsRefresh = false
    private var lastActivationSync = Date.distantPast
    private var dismissedDeletionFingerprints: Set<UInt64> = []
    private var conversionDeletionPending = false
    private(set) var conversionDeletionPolicy: DeletionPolicy = .ask

    var lastSyncText: String? {
        guard let lastSyncDate else { return nil }
        let calendar = Calendar(identifier: .gregorian)
        return lastSyncDate.formatted(Date.FormatStyle(
            locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone
        ).year().month().day().hour().minute())
    }

    var statusText: String {
        if isVaultInTrash { return "Sync paused. The notes folder is in the Trash." }
        switch status {
        case .idle:
            if !isEnabled { return "Sync is off" }
            return lastSyncDate == nil ? "Never synced" : "Synced"
        case .syncing:
            return "Syncing"
        case .offline:
            return "Offline"
        case .pausedForDeletion:
            return "Sync paused. Review pending deletions."
        case .error(let message):
            return message
        }
    }

    init() {
        #if DEBUG
        assert(Self.failureStatus(CoreError.Sync(message: "WebDAV: error sending request for url (…)")) == .offline)
        assert(Self.failureStatus(CoreError.Sync(message: "WebDAV: PROPFIND /: server error (503 Service Unavailable)")) != .offline)
        assert(Self.failureStatus(CoreError.MassDeletion(
            message: "", deleted: 3, total: 10, localMissing: 1, remoteMissing: 2, fingerprint: 1
        )) == .pausedForDeletion)
        #endif
    }

    func start(core: NotepadCore, vaultPath: String, settings: SyncSettings) {
        let sameVault = self.core === core
        let sameTarget = self.settings.targetMatches(settings)
        stopScheduler()
        if !sameVault {
            conflicts = []
        }
        if !sameVault || !sameTarget {
            conversionDeletionPending = false
            conversionDeletionPolicy = .ask
            lastSyncDate = nil
            encryptionStatus = nil
            encryptionError = nil
            clearPendingDeletion()
            status = .idle
        }

        self.core = core
        self.vaultPath = vaultPath
        self.settings = settings
        isVaultInTrash = FileManager.default.fileExists(atPath: vaultPath)
            && !URL(fileURLWithPath: vaultPath).pathComponents.allSatisfy { $0 != ".Trash" && $0 != ".Trashes" }
        isEnabled = settings.kind != .none && !isVaultInTrash
        refreshConflicts(core: core)
        guard isEnabled else { return }
        refreshEncryptionStatus()
        startScheduler(core: core, triggerImmediately: true)
    }

    private func startScheduler(core: NotepadCore, triggerImmediately: Bool) {
        let generation = self.generation
        let previous = lifecycleTask
        let target = settings.target
        let interval = UInt32(intervalMinutes)
        let limit = deletionLimit
        let listener = SyncListenerBridge { [weak self] event in
            guard let self, self.generation == generation else { return }
            switch event {
            case .started:
                self.status = .syncing
            case .finished(let report):
                self.lastSyncDate = Date(timeIntervalSince1970: TimeInterval(report.finishedUnix))
                self.status = .idle
                if let core = self.core {
                    self.refreshConflicts(core: core)
                }
            case .failed(let error):
                self.handleFailure(error)
            }
        }

        isStarting = pendingDeletion == nil
        lifecycleTask = Task { [weak self] in
            await previous?.value
            // 停止舊排程期間，正在完成的刪除確認可能已清除 pendingDeletion。
            guard self?.generation == generation, self?.pendingDeletion == nil else { return }
            self?.isStarting = true
            do {
                try await Task.detached(priority: .userInitiated) {
                    try core.startAutoSync(target: target, intervalMinutes: interval, limit: limit, listener: listener)
                }.value
                guard let self, self.generation == generation else { return }
                self.isStarting = false
                self.isRunning = true
                if triggerImmediately { core.triggerSync() }
            } catch {
                guard let self, self.generation == generation else { return }
                self.isStarting = false
                self.handleFailure(error)
            }
        }
    }

    func stop() {
        stopScheduler()
        conversionDeletionPending = false
        conversionDeletionPolicy = .ask
        clearPendingDeletion()
        status = .idle
        core = nil
        vaultPath = ""
        settings = SyncSettings()
        encryptionStatus = nil
        encryptionError = nil
        isEnabled = false
        isVaultInTrash = false
        lastSyncDate = nil
        conflicts = []
    }

    /// 停止排程但保留同步狀態（iOS 進入背景時用）；回傳的工作在同步執行緒結束後完成
    func pause() -> Task<Void, Never>? {
        stopScheduler()
        return lifecycleTask
    }

    func waitForCurrentSync() async {
        await lifecycleTask?.value
    }

    func syncNow() {
        guard let core, isEnabled, !isStarting, !isPerformingEncryptionAction else { return }
        if pendingDeletion != nil {
            showDeletionAlert()
            return
        }
        if isRunning {
            core.triggerSync()
        } else {
            start(core: core, vaultPath: vaultPath, settings: settings)
        }
    }

    /// 依使用者選擇處理大量刪除：`.allow` 照常刪除、`.restore` 還原檔案。
    func resolveDeletion(_ policy: DeletionPolicy) {
        guard let core, isEnabled, deletionAlert != nil, !isPerformingEncryptionAction else { return }
        if conversionDeletionPending {
            conversionDeletionPending = false
            conversionDeletionPolicy = policy
            clearPendingDeletion()
            encryptionError = "Deletion choice saved. Enter the encryption password and retry the change."
            status = .idle
            return
        }
        deletionAlert = nil
        let generation = self.generation
        let settings = self.settings
        let target = settings.target
        let limit = deletionLimit
        let previous = lifecycleTask
        isStarting = true
        status = .syncing
        lifecycleTask = Task { [weak self] in
            await previous?.value
            guard self?.generation == generation else { return }
            do {
                let report = try await Task.detached(priority: .userInitiated) {
                    try core.syncNow(target: target, deletions: policy, limit: limit)
                }.value
                guard let self, self.core === core, self.isEnabled,
                      self.settings.targetMatches(settings) else { return }
                self.clearPendingDeletion()
                self.lastSyncDate = Date(timeIntervalSince1970: TimeInterval(report.finishedUnix))
                self.status = .idle
                self.refreshConflicts(core: core)
                if self.generation == generation {
                    self.startScheduler(core: core, triggerImmediately: false)
                }
            } catch {
                guard let self, self.core === core, self.isEnabled,
                      self.settings.targetMatches(settings) else { return }
                if self.generation == generation { self.isStarting = false }
                self.handleFailure(error)
            }
        }
    }

    func dismissDeletion() {
        guard let deletionAlert else { return }
        conversionDeletionPolicy = .ask
        dismissedDeletionFingerprints.insert(deletionAlert.fingerprint)
        self.deletionAlert = nil
    }

    private func showDeletionAlert() {
        deletionAlert = pendingDeletion
    }

    private func clearPendingDeletion() {
        pendingDeletion = nil
        deletionAlert = nil
        dismissedDeletionFingerprints.removeAll()
    }

    func refreshEncryptionStatus() {
        guard let core, settings.kind != .none, !isWorkingOnEncryption else { return }
        let settings = self.settings
        isWorkingOnEncryption = true
        encryptionError = nil
        Task {
            await readEncryptionStatus(core: core, settings: settings)
            finishEncryptionWork(core: core, settings: settings)
        }
    }

    private func readEncryptionStatus(core: NotepadCore, settings: SyncSettings) async {
        do {
            let target = settings.target
            let result = try await Task.detached(priority: .userInitiated) {
                try core.syncEncryptionStatus(target: target)
            }.value
            guard self.core === core, self.settings.targetMatches(settings) else { return }
            encryptionStatus = result
        } catch {
            guard self.core === core, self.settings.targetMatches(settings) else { return }
            if encryptionStatus != .locked { encryptionStatus = nil }
            if encryptionError == nil { encryptionError = Self.encryptionErrorMessage(error) }
        }
    }

    private func finishEncryptionWork(core: NotepadCore, settings: SyncSettings) {
        isWorkingOnEncryption = false
        if encryptionStatusNeedsRefresh || self.core !== core || !self.settings.targetMatches(settings) {
            encryptionStatusNeedsRefresh = false
            refreshEncryptionStatus()
        }
    }

    func performEncryptionAction(
        for settings: SyncSettings,
        migrating: Bool = false,
        markPlain: Bool = false,
        onSuccess: (@MainActor () -> Void)? = nil,
        _ action: @escaping @Sendable (NotepadCore, SyncTarget) throws -> Void
    ) {
        guard let core, isEnabled, self.settings.targetMatches(settings),
              !isWorkingOnEncryption else { return }
        isWorkingOnEncryption = true
        isPerformingEncryptionAction = true
        encryptionError = nil
        // 等現有同步完成，避免轉換期間有其他同步寫入遠端。
        stopScheduler()
        let generation = self.generation
        let previous = lifecycleTask
        if migrating { status = .syncing }
        lifecycleTask = Task {
            await previous?.value
            if self.generation == generation {
                do {
                    let target = settings.target
                    try await Task.detached(priority: .userInitiated) {
                        try action(core, target)
                    }.value
                    // 執行期間可能已換成其他 vault 或同步目標，不能改到新目標的設定。
                    if self.core === core, self.settings.targetMatches(settings) {
                        if markPlain {
                            var plain = self.settings
                            plain.requiresEncryption = false
                            try plain.save()
                            self.settings = plain
                        }
                        if migrating {
                            conversionDeletionPending = false
                            conversionDeletionPolicy = .ask
                            clearPendingDeletion()
                        }
                        onSuccess?()
                    }
                } catch {
                    if self.core === core, self.settings.targetMatches(settings) {
                        encryptionError = Self.encryptionErrorMessage(error)
                        if case .MassDeletion = error as? CoreError {
                            conversionDeletionPending = true
                            conversionDeletionPolicy = .ask
                            // 使用者主動重試，先前按過 Later 也要再次詢問。
                            dismissedDeletionFingerprints.removeAll()
                            handleFailure(error)
                        }
                    }
                }
            }
            await readEncryptionStatus(core: core, settings: self.settings)
            if self.generation == generation {
                status = pendingDeletion == nil ? .idle : .pausedForDeletion
                if pendingDeletion == nil {
                    startScheduler(
                        core: core, triggerImmediately: encryptionStatus == .unlocked || encryptionStatus == .off
                    )
                }
            }
            isPerformingEncryptionAction = false
            finishEncryptionWork(core: core, settings: self.settings)
        }
    }

    private static func encryptionErrorMessage(_ error: Error) -> String {
        switch error as? CoreError {
        case .WrongPassword: return "Incorrect password."
        case .InvalidInput(let message): return message
        default:
            switch failureStatus(error) {
            case .offline: return "Couldn’t connect. Check your network connection."
            case .error(let message): return message
            case .pausedForDeletion: return "Sync paused. Review pending deletions."
            default: return "The operation failed. Try again later."
            }
        }
    }

    private func handleFailure(_ error: Error) {
        if case .EncryptionLocked = error as? CoreError {
            if encryptionStatus != .encrypting, encryptionStatus != .decrypting,
               encryptionStatus != .locked, encryptionStatus != .missingKey {
                encryptionStatus = .locked
                if isWorkingOnEncryption {
                    encryptionStatusNeedsRefresh = true
                } else if encryptionError == nil {
                    refreshEncryptionStatus()
                }
            }
        }
        if case .MassDeletion(_, _, let total, let localMissing, let remoteMissing, let fingerprint) = error as? CoreError {
            // 暫停排程，等使用者確認後再用目前的刪除範圍比對指紋。
            if isRunning || isStarting { stopScheduler() }
            pendingDeletion = PendingDeletion(
                total: total,
                localMissing: localMissing,
                remoteMissing: remoteMissing,
                fingerprint: fingerprint
            )
            if deletionAlert == nil, !dismissedDeletionFingerprints.contains(fingerprint) {
                showDeletionAlert()
            }
        }
        status = Self.failureStatus(error)
    }

    /// 切回 App 時呼叫；間隔太短就略過，避免頻繁切換時一直停在同步中
    func syncIfRunning() {
        guard let core, isEnabled, isRunning, status != .syncing,
              Date().timeIntervalSince(lastActivationSync) >= 60 else { return }
        lastActivationSync = Date()
        core.triggerSync()
    }

    func noteEdited() {
        guard isRunning else { return }
        core?.notifyEdited()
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
                return .error("WebDAV authentication failed. Check your username, password, and permissions.")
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
                    return .error("The WebDAV server URL is invalid.")
                }
                if detail.contains("vault and remote folders overlap") {
                    return .error("The sync folder and notes folder must be separate, with neither inside the other.")
                }
                return .error("Sync failed. Check your sync settings and remote folder.")
            case .MassDeletion:
                return .pausedForDeletion
            case .EncryptionLocked(let message), .WrongPassword(let message):
                return .error(message)
            case .Io:
                return .error("Sync couldn’t access the files it needs. Check folder permissions.")
            case .InvalidInput:
                return .error("Sync settings are invalid. Check the values you entered.")
            case .NotFound:
                return .error("An item needed for sync couldn’t be found.")
            case .Unsupported:
                return .error("This sync operation is unsupported on this platform.")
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
        return .error("Sync failed. Try again later.")
    }

    private func stopScheduler() {
        generation &+= 1
        conflictTask?.cancel()
        conflictTask = nil
        isStarting = false
        isRunning = false
        if pendingDeletion == nil {
            status = .idle
        } else if status == .syncing {
            status = .pausedForDeletion
        }
        guard let core, isEnabled else { return }

        // Rust 會等待同步執行緒結束，下一次啟動必須等這次停止完成。
        let previous = lifecycleTask
        lifecycleTask = Task {
            await previous?.value
            await Task.detached(priority: .utility) { core.stopAutoSync() }.value
        }
    }
}

/// 同步期間定時讀取核心的進度。獨立成一個物件，避免進度更新讓觀察 SyncController 的整個畫面重繪
@MainActor
final class SyncProgressMonitor: ObservableObject {
    struct Progress: Equatable {
        /// 左欄圖示旁的短文字
        let short: String
        let detail: String
        let isStalled: Bool
    }

    /// 沒有同步，或同步剛開始時為 nil
    @Published private(set) var current: Progress?

    private static let stallSeconds = 15
    private var task: Task<Void, Never>?

    func start(core: NotepadCore) {
        stop()
        task = Task { [weak self] in
            var lastDetail = ""
            // 不受系統時間調整影響，電腦睡眠期間也不計入
            let clock = SuspendingClock()
            var lastChange = clock.now
            while true {
                do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
                guard let self else { return }
                let (short, detail) = Self.describe(core.syncProgress())
                if detail != lastDetail {
                    lastDetail = detail
                    lastChange = clock.now
                }
                // 每 5 秒更新一次停留時間
                let idle = Int(lastChange.duration(to: clock.now).components.seconds) / 5 * 5
                let isStalled = idle >= Self.stallSeconds
                let latest = Progress(
                    short: isStalled ? "Waiting…" : short,
                    detail: isStalled ? "\(detail) No progress for \(idle) seconds." : detail,
                    isStalled: isStalled
                )
                if latest != self.current { self.current = latest }
            }
        }
    }

    func stop() {
        task?.cancel()
        task = nil
        if current != nil { current = nil }
    }

    private static func describe(_ progress: SyncProgress) -> (short: String, detail: String) {
        switch progress {
        case .connecting:
            return ("Connecting…", "Connecting…")
        case .listing(let found):
            return ("Checking…", "Checking remote files… \(found) found.")
        case .syncing(let done, let total):
            let percent = total == 0 ? 100 : Int(UInt64(done) * 100 / UInt64(total))
            return ("\(percent)%", "Syncing \(percent)% (\(done) of \(total) items).")
        }
    }
}

/// 設定頁的同步狀態文字；同步中顯示進度
struct SyncStatusText: View {
    @ObservedObject var sync: SyncController
    @ObservedObject var progress: SyncProgressMonitor

    init(sync: SyncController) {
        self.sync = sync
        progress = sync.progress
    }

    var body: some View {
        Text(progress.current?.detail ?? sync.statusText)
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
                && requiresEncryption == other.requiresEncryption
        case .localDir:
            return localDirPath == other.localDirPath && requiresEncryption == other.requiresEncryption
        }
    }
}
