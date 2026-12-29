import AppKit
import Combine
import Foundation
import SwiftUI
import UniformTypeIdentifiers

enum TabMode: String, Codable, Equatable, Sendable {
    case edit
    case preview
    case board
    case calendar

    var shortcutTitle: String? {
        switch self {
        case .calendar: return "Calendar"
        default: return nil
        }
    }

    var shortcutIcon: String? {
        switch self {
        case .calendar: return "calendar"
        default: return nil
        }
    }

    var isShortcut: Bool { shortcutTitle != nil }
}

/// 拖曳傳遞的純文字負載格式，避免筆記、分頁與看板卡片拖曳互相干擾
enum DragPayload {
    struct CardLocation: Equatable, Sendable {
        let noteID: String
        let column: Int
        let index: Int
    }

    private static let notePrefix = "notepad-note:"
    private static let tabPrefix = "notepad-tab:"
    private static let cardPrefix = "notepad-card:"

    static func note(_ id: String) -> String {
        "\(notePrefix)\(id)"
    }

    static func tab(_ id: String) -> String {
        "\(tabPrefix)\(id)"
    }

    static func card(noteID: String, column: Int, index: Int) -> String {
        "\(cardPrefix)\(noteID):\(column):\(index)"
    }

    static func parseNoteID(from payload: String) -> String? {
        guard payload.hasPrefix(notePrefix) else { return nil }
        let id = String(payload.dropFirst(notePrefix.count))
        return id.isEmpty ? nil : id
    }

    static func parseTabID(from payload: String) -> String? {
        guard payload.hasPrefix(tabPrefix) else { return nil }
        let id = String(payload.dropFirst(tabPrefix.count))
        return id.isEmpty ? nil : id
    }

    static func parseCardLocation(from payload: String) -> CardLocation? {
        guard payload.hasPrefix(cardPrefix) else { return nil }
        let body = payload.dropFirst(cardPrefix.count)
        let parts = body.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 3,
              !parts[0].isEmpty,
              let column = Int(parts[1]),
              let index = Int(parts[2]),
              column >= 0,
              index >= 0
        else {
            return nil
        }
        return CardLocation(noteID: String(parts[0]), column: column, index: index)
    }
}

/// 單一開啟的筆記分頁（命名為 NoteTab 以避免與 Xcode 16 / macOS 15 SDK 的 SwiftUI.Tab 衝突）
struct NoteTab: Identifiable, Equatable, Codable, Sendable {
    let noteID: String
    var title: String
    var mode: TabMode
    var scrollPosition: Double

    var id: String { noteID }

    init(
        noteID: String,
        title: String,
        mode: TabMode = .edit,
        scrollPosition: Double = 0
    ) {
        self.noteID = noteID
        self.title = title
        self.mode = mode
        self.scrollPosition = scrollPosition
    }
}

private struct PersistedTabsPayload: Codable {
    let vaultPath: String
    let tabs: [NoteTab]
    let selectedTabID: String?
}

private final class VaultWatcherBridge: VaultListener, @unchecked Sendable {
    private let onChange: @Sendable ([String]) -> Void

    init(onChange: @escaping @Sendable ([String]) -> Void) {
        self.onChange = onChange
    }

    func onVaultChanged(paths: [String]) {
        onChange(paths)
    }
}

@MainActor
final class AppState: ObservableObject {
    // MARK: - Published State

    @Published var core: NotepadCore?
    @Published var settingsTab = SettingsTab.sync
    /// App 開著時資料夾不見了，或正在重新連線；畫面改用選擇資料夾的畫面，編輯器內容先留著
    @Published private(set) var isVaultMissing = false
    @Published var vaultPath: String? {
        didSet {
            if vaultPath != oldValue { selectedNotebookID = nil }
        }
    }
    @Published private(set) var notebooks: [NotebookInfo] = [] {
        didSet {
            if let id = selectedNotebookID, !id.isEmpty, notebookTitle(for: id) == nil {
                selectedNotebookID = nil
            }
        }
    }
    @Published var selectedNotebookID: String?
    @Published private(set) var notes: [NoteSummary] = []
    @Published private(set) var skippedFiles: [SkippedFile] = []
    @Published private(set) var windowsIncompatiblePaths: [String] = []
    @Published private(set) var vaultRevision = 0
    @Published var treeOrder: TreeOrder = .title
    @Published var tabs: [NoteTab] = []
    @Published var selectedTabID: String?
    @Published var recentlyClosedTabs: [NoteTab] = []

    @Published var columnVisibility: NavigationSplitViewVisibility = .all
    @Published var isLoadingTree: Bool = false
    @Published var isShowingTrash: Bool = false
    @Published var isShowingQuickOpen: Bool = false
    @Published private(set) var searchFocusRequest = 0

    func focusSearch() {
        columnVisibility = .all
        searchFocusRequest += 1
    }

    weak var quickOpenPreviousResponder: NSResponder?
    var quickOpenShouldRestoreFocus = true

    func showQuickOpen() {
        guard core != nil, !isShowingTrash, !isShowingQuickOpen,
              NSApp.keyWindow?.attachedSheet == nil else { return }
        quickOpenPreviousResponder = NSApp.keyWindow?.firstResponder
        quickOpenShouldRestoreFocus = true
        isShowingQuickOpen = true
    }

    func restoreFocusAfterQuickOpen() {
        if quickOpenShouldRestoreFocus,
           let view = quickOpenPreviousResponder as? NSView,
           let window = view.window {
            window.makeFirstResponder(view)
        }
        quickOpenPreviousResponder = nil
    }

    @Published var errorMessage: String?
    @Published var isShowingError: Bool = false

    static let defaultEditorFontSize = Double(EditorController.defaultFontSize)
    static let minEditorFontSize: Double = 10
    static let maxEditorFontSize: Double = 32
    static let defaultEditorLineSpacing = Double(EditorController.defaultLineSpacing)
    static let editorLineSpacingChoices: [Double] = [1.0, 1.3, 1.6]
    static let defaultEditorMaxLineWidth: Int = 80
    static let minEditorMaxLineWidth: Int = 60
    static let maxEditorMaxLineWidth: Int = 140
    static let editorMaxLineWidthStep: Int = 10

    @Published var themeFamily: String = "default" {
        didSet {
            let normalized = Self.normalizedThemeFamily(themeFamily)
            if themeFamily != normalized {
                themeFamily = normalized
                return
            }
            if UserDefaults.standard.string(forKey: DefaultsKey.themeFamily) != normalized {
                UserDefaults.standard.set(normalized, forKey: DefaultsKey.themeFamily)
            }
            refreshThemeID()
        }
    }
    @Published var appearance: String = "system" {
        didSet {
            let normalized = Self.normalizedAppearance(appearance)
            if appearance != normalized {
                appearance = normalized
                return
            }
            if UserDefaults.standard.string(forKey: DefaultsKey.appearance) != normalized {
                UserDefaults.standard.set(normalized, forKey: DefaultsKey.appearance)
            }
            recomputeEffectiveAppearance()
        }
    }
    @Published var editorFontFamily: String = "" {
        didSet {
            let trimmed = editorFontFamily.trimmingCharacters(in: .whitespacesAndNewlines)
            if editorFontFamily != trimmed {
                editorFontFamily = trimmed
                return
            }
            if (UserDefaults.standard.string(forKey: DefaultsKey.editorFontFamily) ?? "") != trimmed {
                UserDefaults.standard.set(trimmed, forKey: DefaultsKey.editorFontFamily)
            }
            for controller in editorControllers.values {
                controller.editorFontFamily = trimmed
            }
        }
    }
    @Published var limitLineWidth: Bool = true {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.limitLineWidth) as? Bool
            if stored != limitLineWidth {
                UserDefaults.standard.set(limitLineWidth, forKey: DefaultsKey.limitLineWidth)
            }
            for controller in editorControllers.values {
                controller.updateLineWidthLimit(limitLineWidth)
            }
        }
    }
    @Published var editorMaxLineWidth: Int = defaultEditorMaxLineWidth {
        didSet {
            let clamped = Self.clampedEditorMaxLineWidth(editorMaxLineWidth)
            if editorMaxLineWidth != clamped {
                editorMaxLineWidth = clamped
                return
            }
            let stored = (UserDefaults.standard.object(forKey: DefaultsKey.editorMaxLineWidth) as? NSNumber)?.intValue
            if stored != clamped {
                UserDefaults.standard.set(clamped, forKey: DefaultsKey.editorMaxLineWidth)
            }
            for controller in editorControllers.values {
                controller.maxLineWidth = clamped
            }
        }
    }
    @Published var editorFontSize: Double = defaultEditorFontSize {
        didSet {
            let clamped = Self.clampedEditorFontSize(editorFontSize)
            if abs(editorFontSize - clamped) >= 0.001 {
                editorFontSize = clamped
                return
            }
            let stored = (UserDefaults.standard.object(forKey: DefaultsKey.editorFontSize) as? NSNumber)?.doubleValue
            if stored == nil || abs((stored ?? 0) - clamped) >= 0.001 {
                UserDefaults.standard.set(clamped, forKey: DefaultsKey.editorFontSize)
            }
            for controller in editorControllers.values {
                controller.baseFontSize = CGFloat(clamped)
            }
        }
    }
    @Published var previewPreferences = PreviewPreferences(font: "system", size: 17, width: "medium") {
        didSet {
            if oldValue != previewPreferences { previewPreferences.save() }
        }
    }
    @Published var editorLineSpacing: Double = defaultEditorLineSpacing {
        didSet {
            let normalized = Self.normalizedEditorLineSpacing(editorLineSpacing)
            if abs(editorLineSpacing - normalized) >= 0.001 {
                editorLineSpacing = normalized
                return
            }
            let stored = (UserDefaults.standard.object(forKey: DefaultsKey.editorLineSpacing) as? NSNumber)?.doubleValue
            if stored == nil || abs((stored ?? 0) - normalized) >= 0.001 {
                UserDefaults.standard.set(normalized, forKey: DefaultsKey.editorLineSpacing)
            }
            for controller in editorControllers.values {
                controller.lineSpacing = CGFloat(normalized)
            }
        }
    }
    @Published var defaultOpenMode: String = TabMode.edit.rawValue {
        didSet {
            let normalized = Self.normalizedDefaultOpenMode(defaultOpenMode)
            if defaultOpenMode != normalized {
                defaultOpenMode = normalized
                return
            }
            if UserDefaults.standard.string(forKey: DefaultsKey.defaultOpenMode) != normalized {
                UserDefaults.standard.set(normalized, forKey: DefaultsKey.defaultOpenMode)
            }
        }
    }
    @Published var kanbanAutoDone: Bool = true {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool
            if stored != kanbanAutoDone {
                UserDefaults.standard.set(kanbanAutoDone, forKey: DefaultsKey.kanbanAutoDone)
            }
        }
    }
    @Published var kanbanDefaultColumns: String = "" {
        didSet {
            if (UserDefaults.standard.string(forKey: DefaultsKey.kanbanDefaultColumns) ?? "") != kanbanDefaultColumns {
                UserDefaults.standard.set(kanbanDefaultColumns, forKey: DefaultsKey.kanbanDefaultColumns)
            }
        }
    }
    @Published var editorSmartQuotes: Bool = false {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.editorSmartQuotes) as? Bool
            if stored != editorSmartQuotes {
                UserDefaults.standard.set(editorSmartQuotes, forKey: DefaultsKey.editorSmartQuotes)
            }
            for controller in editorControllers.values {
                controller.smartQuotes = editorSmartQuotes
            }
        }
    }
    @Published var editorSmartDashes: Bool = false {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.editorSmartDashes) as? Bool
            if stored != editorSmartDashes {
                UserDefaults.standard.set(editorSmartDashes, forKey: DefaultsKey.editorSmartDashes)
            }
            for controller in editorControllers.values {
                controller.smartDashes = editorSmartDashes
            }
        }
    }
    @Published var editorSpellCheck: Bool = false {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.editorSpellCheck) as? Bool
            if stored != editorSpellCheck {
                UserDefaults.standard.set(editorSpellCheck, forKey: DefaultsKey.editorSpellCheck)
            }
            for controller in editorControllers.values {
                controller.spellCheck = editorSpellCheck
            }
        }
    }
    @Published private(set) var isDarkAppearance: Bool = false
    @Published private(set) var themeID: String = "default-light"
    @Published private var kanbanOverrides: [String: Bool] = [:]

    var preferredColorScheme: ColorScheme? {
        switch appearance {
        case "light":
            return .light
        case "dark":
            return .dark
        default:
            return nil
        }
    }

    var selectedTab: NoteTab? {
        guard let selectedTabID else { return nil }
        return tabs.first { $0.id == selectedTabID }
    }

    var activeEditorController: EditorController? {
        guard let tab = selectedTab, !tab.mode.isShortcut else { return nil }
        return editorController(for: tab.noteID)
    }

    @Published private var isEditorFocused = false

    var canFormatActiveEditor: Bool {
        core != nil && selectedTab?.mode == .edit && isEditorFocused
            && NSApp.keyWindow?.firstResponder is MarkdownNSTextView
    }

    func updateEditorFocus() {
        let isFocused = NSApp.keyWindow?.firstResponder is MarkdownNSTextView
        if isEditorFocused != isFocused {
            isEditorFocused = isFocused
        }
    }

    // MARK: - Persistence Keys

    private enum DefaultsKey {
        // 目前 App 未啟用 App Sandbox（ENABLE_APP_SANDBOX = NO），
        // 仍嘗試寫入 bookmark（支援安全範圍時優先使用，否則退回一般 bookmark），
        // 並同時儲存路徑字串作為備援，未來啟用 Sandbox 時可無縫銜接。
        static let vaultBookmark = "notepad.vault.bookmark"
        static let vaultBookmarkIsSecurityScoped = "notepad.vault.bookmark.securityScoped"
        static let vaultPath = "notepad.vault.path"
        static let treeOrder = "notepad.tree.order"
        static let openTabs = "notepad.tabs.open"
        static let themeFamily = "themeFamily"
        static let appearance = "appearance"
        static let editorFontFamily = "editorFontFamily"
        static let limitLineWidth = "limitLineWidth"
        static let editorMaxLineWidth = "editorMaxLineWidth"
        static let editorFontSize = "editorFontSize"
        static let editorLineSpacing = "editorLineSpacing"
        static let defaultOpenMode = "defaultOpenMode"
        static let kanbanAutoDone = "kanbanAutoDone"
        static let kanbanDefaultColumns = "kanbanDefaultColumns"
        static let editorSmartQuotes = "editorSmartQuotes"
        static let editorSmartDashes = "editorSmartDashes"
        static let editorSpellCheck = "editorSpellCheck"
    }

    private static let maxRecentlyClosedTabs = 30

    // MARK: - Internal Bookkeeping

    private weak var syncController: SyncController?
    private var syncStatusChanges: AnyCancellable?
    private var lastSyncStatus: SyncController.Status = .idle
    private var hasAttemptedRestore = false
    private var isResetting = false
    private var activeSecurityScopedURL: URL?
    private var vaultWatcher: VaultWatcherBridge?
    private var watcherDebounceTask: Task<Void, Never>?
    private var vaultOpenGeneration: UInt64 = 0
    private var treeReloadGeneration: UInt64 = 0
    private var systemIsDark: Bool = false
    private var terminateObserver: NSObjectProtocol?
    private var becomeActiveObserver: NSObjectProtocol?
    private var defaultsObserver: NSObjectProtocol?
    private var editorControllers: [String: EditorController] = [:]
    private var notebookChangeTask: Task<Void, Never>?
    private var pendingVaultChanges = 0
    private var vaultFolderNumber: Int?
    private var vaultReopenTask: Task<Void, Never>?
    private var unsavedDrafts: [UnsavedDraft] = []
    private var notebookChangeIncludesNote: ((String) -> Bool)?
    private var pendingPrintTabID: String?
    private var activePreviewPrintHandler: (tabID: String, trigger: @MainActor () -> Bool)?

    init() {
        if let savedOrder = UserDefaults.standard.string(forKey: DefaultsKey.treeOrder) {
            self.treeOrder = Self.treeOrder(from: savedOrder)
        }

        let storedFamily = UserDefaults.standard.string(forKey: DefaultsKey.themeFamily) ?? "default"
        let normalizedFamily = Self.normalizedThemeFamily(storedFamily)
        let storedAppearance = UserDefaults.standard.string(forKey: DefaultsKey.appearance) ?? "system"
        let normalizedAppearance = Self.normalizedAppearance(storedAppearance)
        let storedFontFamily = (UserDefaults.standard.string(forKey: DefaultsKey.editorFontFamily) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let initialSystemDark: Bool
        if let appAppearance = NSApp?.effectiveAppearance {
            initialSystemDark = appAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        } else {
            initialSystemDark = NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        }
        let initialDark: Bool
        switch normalizedAppearance {
        case "light":
            initialDark = false
        case "dark":
            initialDark = true
        default:
            initialDark = initialSystemDark
        }
        self.themeFamily = normalizedFamily
        self.appearance = normalizedAppearance
        self.editorFontFamily = storedFontFamily
        self.limitLineWidth = (UserDefaults.standard.object(forKey: DefaultsKey.limitLineWidth) as? Bool) ?? true
        let storedMaxLineWidth = (UserDefaults.standard.object(forKey: DefaultsKey.editorMaxLineWidth) as? NSNumber)?.intValue
            ?? Self.defaultEditorMaxLineWidth
        self.editorMaxLineWidth = Self.clampedEditorMaxLineWidth(storedMaxLineWidth)
        let storedFontSize = (UserDefaults.standard.object(forKey: DefaultsKey.editorFontSize) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorFontSize
        self.editorFontSize = Self.clampedEditorFontSize(storedFontSize)
        self.previewPreferences = PreviewPreferences.load()
        let storedLineSpacing = (UserDefaults.standard.object(forKey: DefaultsKey.editorLineSpacing) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorLineSpacing
        self.editorLineSpacing = Self.normalizedEditorLineSpacing(storedLineSpacing)
        let storedOpenMode = UserDefaults.standard.string(forKey: DefaultsKey.defaultOpenMode) ?? TabMode.edit.rawValue
        self.defaultOpenMode = Self.normalizedDefaultOpenMode(storedOpenMode)
        self.kanbanAutoDone = (UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool) ?? true
        self.kanbanDefaultColumns = UserDefaults.standard.string(forKey: DefaultsKey.kanbanDefaultColumns) ?? ""
        self.editorSmartQuotes = (UserDefaults.standard.object(forKey: DefaultsKey.editorSmartQuotes) as? Bool) ?? false
        self.editorSmartDashes = (UserDefaults.standard.object(forKey: DefaultsKey.editorSmartDashes) as? Bool) ?? false
        self.editorSpellCheck = (UserDefaults.standard.object(forKey: DefaultsKey.editorSpellCheck) as? Bool) ?? false
        self.systemIsDark = initialSystemDark
        self.isDarkAppearance = initialDark
        self.themeID = resolveTheme(family: normalizedFamily, dark: initialDark)

        #if DEBUG
        assert(Self.parseKanbanColumns("").isEmpty)
        assert(Self.parseKanbanColumns(" , ， ").isEmpty)
        assert(Self.parseKanbanColumns("To Do, In Progress，Done, ") == ["To Do", "In Progress", "Done"])
        assert(Self.parseKanbanColumns("To Do\nIn Progress") == ["To Do", "In Progress"])
        EditorKeyHandler.checkListIndent()
        #endif

        terminateObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.shutdown()
            }
        }

        becomeActiveObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.checkVaultOnActivation()
            }
        }

        defaultsObserver = NotificationCenter.default.addObserver(
            forName: UserDefaults.didChangeNotification,
            object: UserDefaults.standard,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.syncPreferencesFromDefaults()
            }
        }
    }

    // MARK: - Sync Integration

    func bindSyncController(_ syncController: SyncController) {
        guard self.syncController !== syncController else { return }
        self.syncController = syncController
        syncStatusChanges = syncController.$status.sink { [weak self, weak syncController] status in
            guard let self, let syncController else { return }
            if status == .syncing {
                EditorController.isSyncLocked = true
            } else if self.lastSyncStatus == .syncing {
                Task {
                    await syncController.waitForCurrentSync()
                    guard syncController.status != .syncing else { return }
                    EditorController.isSyncLocked = false
                    await self.reconcileEditorsAfterSync()
                }
            }
            self.lastSyncStatus = status
        }
        if let core, let vaultPath {
            syncController.start(core: core, vaultPath: vaultPath, settings: SyncSettings.load())
        }
    }

    func handleTrashChanged() {
        reloadTree()
        syncController?.noteEdited()
    }

    func reconcileEditorsAfterSync() async {
        await syncController?.waitForCurrentSync()
        let tasks = editorControllers.values.map { controller in
            Task { await controller.reconcileAfterSync() }
        }
        for task in tasks { await task.value }
        reloadTree()
    }

    func waitForSyncAndSaveBeforeTermination() async -> Bool {
        for controller in editorControllers.values { controller.commitCompositionIfNeeded() }
        while syncController?.status == .syncing || EditorController.isSyncLocked {
            try? await Task.sleep(nanoseconds: 25_000_000)
        }
        await reconcileEditorsAfterSync()
        await finishVaultChanges()
        return saveBeforeTermination()
    }

    func commitTitleEditing() {
        for controller in editorControllers.values { controller.commitTitleEditing() }
    }

    var hasPendingVaultChanges: Bool { pendingVaultChanges > 0 }

    /// 等排隊中的改名、搬移等變更寫完，結束 App 或更換資料夾才不會遺失
    private func finishVaultChanges() async {
        while hasPendingVaultChanges { await notebookChangeTask?.value }
    }

    var isSyncing: Bool {
        syncController?.status == .syncing || EditorController.isSyncLocked
            || editorControllers.values.contains { $0.isReconcilingSync }
    }

    // MARK: - Vault Lifecycle

    func restoreSavedVaultIfNeeded() {
        guard !hasAttemptedRestore else { return }
        hasAttemptedRestore = true

        guard let resolved = resolveSavedVaultURL() else { return }
        openVault(at: resolved.url, isSecurityScoped: resolved.isSecurityScoped)
    }

    private enum VaultFolder { case available, missing, replaced }

    private var vaultFolder: VaultFolder {
        guard let vaultPath else { return .available }
        guard let number = Self.folderNumber(vaultPath) else { return .missing }
        let isSame = number == vaultFolderNumber && FileManager.default.fileExists(atPath: vaultPath + "/.notepad")
        return isSame ? .available : .replaced
    }

    /// 資料夾的檔案系統編號；不存在或不是資料夾時回 nil
    private static func folderNumber(_ path: String) -> Int? {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: path),
              attributes[.type] as? FileAttributeType == .typeDirectory else { return nil }
        return attributes[.systemFileNumber] as? Int
    }

    /// 寫入前確認資料夾還在：不見了就請使用者選位置，補回來了就重新連線（此時也回 false）
    private func isVaultReady() -> Bool {
        guard core != nil, let vaultPath, vaultReopenTask == nil else { return false }
        switch vaultFolder {
        case .available where !isVaultMissing:
            return true
        case .missing:
            showVaultMissing(vaultPath)
        default:
            reopenVault(vaultPath)
        }
        return false
    }

    private func vaultReady() async -> Bool {
        if isVaultReady() { return true }
        await vaultReopenTask?.value
        return core != nil && !isVaultMissing
    }

    private func checkVaultOnActivation() {
        // 已經提示過，還沒補回來就不重複跳訊息。
        if isVaultMissing, vaultFolder == .missing { return }
        if isVaultReady() { syncController?.syncIfRunning() }
    }

    private func showVaultMissing(_ path: String) {
        if core != nil, !isVaultMissing {
            isVaultMissing = true
            isShowingTrash = false
            isShowingQuickOpen = false
            syncController?.stop()
            commitTitleEditing()
        }
        let retry = core == nil ? "reopen HamsterNut" : "return to HamsterNut"
        presentError(message: "Your notes folder can’t be found: \(path)\n\nIt may have been moved or deleted, or its disk may not be connected. Put it back or reconnect the disk and \(retry), or choose the folder’s new location.")
    }

    private func reopenVault(_ path: String) {
        // 資料夾補回來了，「找不到」的訊息已過時。
        let closesMessage = isVaultMissing && isShowingError
        if closesMessage { isShowingError = false }
        // 重新連線時不顯示編輯器，避免建立仍連著舊資料夾的編輯器。
        isVaultMissing = true
        syncController?.stop()
        vaultReopenTask = Task {
            defer { self.vaultReopenTask = nil }
            // 等訊息收起，開啟後的新訊息才顯示得出來。
            if closesMessage { try? await Task.sleep(nanoseconds: 400_000_000) }
            await self.finishVaultChanges()
            guard self.vaultPath == path, self.isVaultMissing else { return }
            await self.openVault(at: URL(fileURLWithPath: path, isDirectory: true))?.value
        }
        commitTitleEditing()
    }

    private func collectUnsavedDrafts() -> [UnsavedDraft] {
        editorControllers.values.compactMap { controller in
            controller.unsavedDraft(title: tabs.first { $0.id == controller.noteID }?.title ?? "Untitled Note")
        }
    }

    func chooseVault() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.title = "Choose Notes Folder"
        panel.prompt = "Choose"
        panel.message = "Choose a folder for your Markdown notes. Empty folders are set up automatically."

        if let currentPath = vaultPath {
            panel.directoryURL = URL(fileURLWithPath: currentPath, isDirectory: true)
        }

        guard panel.runModal() == .OK, let url = panel.url else { return }
        commitTitleEditing()
        Task {
            await vaultReopenTask?.value
            await finishVaultChanges()
            openVault(at: url, isSecurityScoped: false)
        }
    }

    @discardableResult
    func openVault(at url: URL, isSecurityScoped: Bool = false) -> Task<Void, Never>? {
        // 核心開啟時會建立不存在的資料夾；這裡先擋下，避免用空資料夾取代找不到的筆記。
        guard Self.folderNumber(url.path) != nil else {
            showVaultMissing(url.path)
            return nil
        }
        if isVaultMissing || vaultFolder != .available {
            // 舊資料夾已不能寫入：先留下未存的文字，開啟後再寫回。
            unsavedDrafts += collectUnsavedDrafts()
            if core != nil { isVaultMissing = true }
            stopVaultResources()
        } else {
            guard stopActiveVaultResources() else { return nil }
        }
        let drafts = unsavedDrafts
        if !isSecurityScoped { saveVaultBookmark(for: url) }
        vaultOpenGeneration &+= 1
        let openGeneration = vaultOpenGeneration

        var accessedSecurityScope = false
        if isSecurityScoped {
            accessedSecurityScope = url.startAccessingSecurityScopedResource()
            if accessedSecurityScope {
                activeSecurityScopedURL = url
            }
        }

        let targetPath = url.path
        let order = treeOrder
        isLoadingTree = true

        return Task {
            do {
                let (openedCore, canonicalPath, listing, incompatiblePaths, remainingDrafts) = try await Task.detached(
                    priority: .userInitiated
                ) {
                    let core = try NotepadCore.open(vaultPath: targetPath)
                    _ = try? core.purgeTrash()
                    let canonical = core.vaultPath()
                    let remaining = drafts.filter { !$0.write(to: core) }
                    let listing = try core.listVault(order: order)
                    let incompatible = (try? core.windowsIncompatiblePaths()) ?? []
                    return (core, canonical, listing, incompatible, remaining)
                }.value

                guard openGeneration == self.vaultOpenGeneration else {
                    if accessedSecurityScope {
                        url.stopAccessingSecurityScopedResource()
                    }
                    return
                }

                self.core = openedCore
                self.vaultPath = canonicalPath
                self.vaultFolderNumber = Self.folderNumber(canonicalPath)
                self.isVaultMissing = false
                self.unsavedDrafts = remainingDrafts
                self.notebooks = listing.notebooks
                self.notes = listing.notes
                self.skippedFiles = listing.skipped
                self.windowsIncompatiblePaths = incompatiblePaths
                self.vaultRevision &+= 1
                self.kanbanOverrides.removeAll()
                self.isLoadingTree = false

                // 確保路徑備援與最新位置同步
                UserDefaults.standard.set(canonicalPath, forKey: DefaultsKey.vaultPath)

                self.syncController?.start(core: openedCore, vaultPath: canonicalPath, settings: SyncSettings.load())
                if self.syncController?.isVaultInTrash == true {
                    self.presentError(message: "Your notes folder is in the Trash: \(canonicalPath)\n\nEmptying the Trash will delete your notes. Sync is paused. In Finder, move the folder somewhere else, then choose it in Settings → Notes Folder.")
                }
                if !remainingDrafts.isEmpty {
                    self.presentError(message: "Some unsaved changes couldn’t be written to this folder. HamsterNut will try again the next time you choose a notes folder. Don’t quit before then.")
                }
                self.restoreTabs(forVaultPath: canonicalPath, using: listing.notes)
                self.startWatchingVault(openedCore)
            } catch {
                guard openGeneration == self.vaultOpenGeneration else {
                    if accessedSecurityScope {
                        url.stopAccessingSecurityScopedResource()
                    }
                    return
                }
                if accessedSecurityScope {
                    url.stopAccessingSecurityScopedResource()
                    if activeSecurityScopedURL == url {
                        activeSecurityScopedURL = nil
                    }
                }
                self.core = nil
                self.vaultPath = nil
                self.isVaultMissing = false
                self.notebooks = []
                self.notes = []
                self.skippedFiles = []
                self.windowsIncompatiblePaths = []
                self.kanbanOverrides.removeAll()
                self.tabs = []
                self.selectedTabID = nil
                self.recentlyClosedTabs = []
                self.isLoadingTree = false
                self.syncController?.stop()
                self.presentError(error)
            }
        }
    }

    @discardableResult
    func reloadTree() -> Task<Void, Never>? {
        guard let core else { return nil }
        let order = treeOrder
        treeReloadGeneration &+= 1
        let generation = treeReloadGeneration
        isLoadingTree = true

        return Task {
            do {
                let (listing, incompatiblePaths) = try await Task.detached(priority: .userInitiated) {
                    let listing = try core.listVault(order: order)
                    let incompatible = (try? core.windowsIncompatiblePaths()) ?? []
                    return (listing, incompatible)
                }.value

                guard generation == self.treeReloadGeneration, self.core === core else { return }
                self.notebooks = listing.notebooks
                self.notes = listing.notes
                self.skippedFiles = listing.skipped
                self.windowsIncompatiblePaths = incompatiblePaths
                self.vaultRevision &+= 1
                self.kanbanOverrides.removeAll()
                self.isLoadingTree = false
                self.syncTabs(with: listing.notes)
                self.syncController?.refreshConflicts(core: core)
            } catch {
                guard generation == self.treeReloadGeneration, self.core === core else { return }
                self.isLoadingTree = false
                self.presentError(error)
            }
        }
    }

    func setTreeOrder(_ order: TreeOrder) {
        guard treeOrder != order else { return }
        treeOrder = order
        UserDefaults.standard.set(Self.storageValue(for: order), forKey: DefaultsKey.treeOrder)
        reloadTree()
    }

    func toggleSidebar() {
        withAnimation(.easeInOut(duration: 0.18)) {
            if columnVisibility == .detailOnly {
                columnVisibility = .all
            } else {
                columnVisibility = .detailOnly
            }
        }
    }

    // MARK: - Theme & Editor Controllers

    func updateAppearance(isDark: Bool) {
        if appearance == "system" {
            systemIsDark = isDark
        }
        recomputeEffectiveAppearance()
    }

    private func recomputeEffectiveAppearance() {
        let effectiveDark: Bool
        switch appearance {
        case "light":
            effectiveDark = false
        case "dark":
            effectiveDark = true
        default:
            effectiveDark = systemIsDark
        }
        if isDarkAppearance != effectiveDark {
            isDarkAppearance = effectiveDark
        }
        refreshThemeID()
    }

    func resolvedThemeID(isDark: Bool? = nil) -> String {
        resolveTheme(family: themeFamily, dark: isDark ?? isDarkAppearance)
    }

    func increaseEditorFontSize() {
        editorFontSize = Self.clampedEditorFontSize(editorFontSize + 1)
    }

    func decreaseEditorFontSize() {
        editorFontSize = Self.clampedEditorFontSize(editorFontSize - 1)
    }

    func resetEditorFontSize() {
        editorFontSize = Self.defaultEditorFontSize
    }

    func editorController(for noteID: String) -> EditorController? {
        if let existing = editorControllers[noteID] {
            return existing
        }
        guard let core, !isVaultMissing else { return nil }
        let controller = EditorController(
            noteID: noteID,
            core: core,
            themeID: themeID,
            editorFontFamily: editorFontFamily,
            baseFontSize: CGFloat(editorFontSize),
            lineSpacing: CGFloat(editorLineSpacing),
            limitLineWidth: limitLineWidth,
            maxLineWidth: editorMaxLineWidth,
            smartQuotes: editorSmartQuotes,
            smartDashes: editorSmartDashes,
            spellCheck: editorSpellCheck,
            isFolderAvailable: { [weak self] in self?.vaultFolder == .available },
            onError: { [weak self] error in
                self?.presentError(error)
            },
            onSaved: { [weak self] summary in
                self?.handleNoteSaved(summary)
            }
        )
        controller.isNotebookChangeLocked = notebookChangeIncludesNote?(noteID) == true
        editorControllers[noteID] = controller
        return controller
    }

    private func refreshThemeID() {
        let resolved = resolveTheme(family: themeFamily, dark: isDarkAppearance)
        guard themeID != resolved else { return }
        themeID = resolved
        for controller in editorControllers.values {
            controller.updateTheme(themeID: resolved)
        }
    }

    private func syncPreferencesFromDefaults() {
        let storedFamily = UserDefaults.standard.string(forKey: DefaultsKey.themeFamily) ?? "default"
        let normalized = Self.normalizedThemeFamily(storedFamily)
        if themeFamily != normalized {
            themeFamily = normalized
        }

        let storedAppearance = UserDefaults.standard.string(forKey: DefaultsKey.appearance) ?? "system"
        let normalizedApp = Self.normalizedAppearance(storedAppearance)
        if appearance != normalizedApp {
            appearance = normalizedApp
        }

        let storedFontFamily = (UserDefaults.standard.string(forKey: DefaultsKey.editorFontFamily) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if editorFontFamily != storedFontFamily {
            editorFontFamily = storedFontFamily
        }

        let storedLimit = (UserDefaults.standard.object(forKey: DefaultsKey.limitLineWidth) as? Bool) ?? true
        if limitLineWidth != storedLimit {
            limitLineWidth = storedLimit
        }

        let storedMaxLineWidth = (UserDefaults.standard.object(forKey: DefaultsKey.editorMaxLineWidth) as? NSNumber)?.intValue
            ?? Self.defaultEditorMaxLineWidth
        let clampedMaxLineWidth = Self.clampedEditorMaxLineWidth(storedMaxLineWidth)
        if editorMaxLineWidth != clampedMaxLineWidth {
            editorMaxLineWidth = clampedMaxLineWidth
        }

        let storedSize = (UserDefaults.standard.object(forKey: DefaultsKey.editorFontSize) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorFontSize
        let clampedSize = Self.clampedEditorFontSize(storedSize)
        if abs(editorFontSize - clampedSize) >= 0.001 {
            editorFontSize = clampedSize
        }

        let storedPreview = PreviewPreferences.load()
        if previewPreferences != storedPreview {
            previewPreferences = storedPreview
        }

        let storedLineSpacing = (UserDefaults.standard.object(forKey: DefaultsKey.editorLineSpacing) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorLineSpacing
        let normalizedLineSpacing = Self.normalizedEditorLineSpacing(storedLineSpacing)
        if abs(editorLineSpacing - normalizedLineSpacing) >= 0.001 {
            editorLineSpacing = normalizedLineSpacing
        }

        let storedOpenMode = UserDefaults.standard.string(forKey: DefaultsKey.defaultOpenMode) ?? TabMode.edit.rawValue
        let normalizedOpenMode = Self.normalizedDefaultOpenMode(storedOpenMode)
        if defaultOpenMode != normalizedOpenMode {
            defaultOpenMode = normalizedOpenMode
        }

        let storedKanbanAutoDone = (UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool) ?? true
        if kanbanAutoDone != storedKanbanAutoDone {
            kanbanAutoDone = storedKanbanAutoDone
        }

        let storedKanbanColumns = UserDefaults.standard.string(forKey: DefaultsKey.kanbanDefaultColumns) ?? ""
        if kanbanDefaultColumns != storedKanbanColumns {
            kanbanDefaultColumns = storedKanbanColumns
        }

        let storedSmartQuotes = (UserDefaults.standard.object(forKey: DefaultsKey.editorSmartQuotes) as? Bool) ?? false
        if editorSmartQuotes != storedSmartQuotes {
            editorSmartQuotes = storedSmartQuotes
        }

        let storedSmartDashes = (UserDefaults.standard.object(forKey: DefaultsKey.editorSmartDashes) as? Bool) ?? false
        if editorSmartDashes != storedSmartDashes {
            editorSmartDashes = storedSmartDashes
        }

        let storedSpellCheck = (UserDefaults.standard.object(forKey: DefaultsKey.editorSpellCheck) as? Bool) ?? false
        if editorSpellCheck != storedSpellCheck {
            editorSpellCheck = storedSpellCheck
        }
    }

    static func parseKanbanColumns(_ raw: String) -> [String] {
        raw
            .split(whereSeparator: { $0 == "," || $0 == "，" || $0.isNewline })
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    private static func clampedEditorFontSize(_ raw: Double) -> Double {
        let finite = raw.isFinite ? raw : defaultEditorFontSize
        return min(max(finite, minEditorFontSize), maxEditorFontSize)
    }

    private static func normalizedEditorLineSpacing(_ raw: Double) -> Double {
        guard raw.isFinite, raw > 0 else { return defaultEditorLineSpacing }
        for choice in editorLineSpacingChoices where abs(raw - choice) < 0.05 {
            return choice
        }
        return defaultEditorLineSpacing
    }

    private static func clampedEditorMaxLineWidth(_ raw: Int) -> Int {
        let clamped = min(max(raw, minEditorMaxLineWidth), maxEditorMaxLineWidth)
        let offset = clamped - minEditorMaxLineWidth
        let stepped = ((offset + editorMaxLineWidthStep / 2) / editorMaxLineWidthStep) * editorMaxLineWidthStep
        return min(max(minEditorMaxLineWidth + stepped, minEditorMaxLineWidth), maxEditorMaxLineWidth)
    }

    private static func normalizedDefaultOpenMode(_ raw: String) -> String {
        raw == TabMode.preview.rawValue ? TabMode.preview.rawValue : TabMode.edit.rawValue
    }

    private static func treeOrder(from raw: String) -> TreeOrder {
        switch raw {
        case "created":
            return .created
        case "modified":
            return .modified
        default:
            return .title
        }
    }

    private static func storageValue(for order: TreeOrder) -> String {
        switch order {
        case .title:
            return "title"
        case .created:
            return "created"
        case .modified:
            return "modified"
        }
    }

    private static func normalizedThemeFamily(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "default" : trimmed
    }

    private static func normalizedAppearance(_ raw: String) -> String {
        switch raw {
        case "light", "dark":
            return raw
        default:
            return "system"
        }
    }

    private func handleNoteSaved(_ summary: NoteSummary) {
        let latestTitle = summary.title.isEmpty ? "Untitled Note" : summary.title
        let previous = findNote(id: summary.id)
        if let index = notes.firstIndex(where: { $0.id == summary.id }) {
            notes[index] = summary
        }
        vaultRevision &+= 1
        kanbanOverrides[summary.id] = summary.isKanban

        var tabsChanged = false
        if let index = tabs.firstIndex(where: { $0.id == summary.id }) {
            if tabs[index].title != latestTitle {
                tabs[index].title = latestTitle
                tabsChanged = true
            }
            if !summary.isKanban && tabs[index].mode == .board {
                tabs[index].mode = .edit
                tabsChanged = true
            }
        }
        if tabsChanged {
            persistTabs()
        }
        if treeOrder == .modified || previous?.isKanban != summary.isKanban
            || previous?.isPinned != summary.isPinned
            || previous?.notebook != summary.notebook || previous?.title != summary.title {
            reloadTree()
        }
        syncController?.noteEdited()
    }

    private func flushEditor(for noteID: String?) {
        guard let noteID else { return }
        editorControllers[noteID]?.commitTitleEditing()
        editorControllers[noteID]?.commitCompositionIfNeeded()
        editorControllers[noteID]?.flushSave()
    }

    // MARK: - Tabs

    func openShortcut(_ mode: TabMode) {
        guard let title = mode.shortcutTitle, core != nil else { return }
        let id = "shortcut:\(mode.rawValue)"
        if !tabs.contains(where: { $0.id == id }) {
            tabs.append(NoteTab(noteID: id, title: title, mode: mode))
        }
        selectTab(id: id)
    }

    func isKanbanNote(id: String) -> Bool {
        if let override = kanbanOverrides[id] {
            return override
        }
        if let summary = findNote(id: id) {
            return summary.isKanban
        }
        return tabs.first(where: { $0.id == id })?.mode == .board
    }

    func openNote(id: String, title: String? = nil, isKanban: Bool? = nil, initialMode requestedMode: TabMode? = nil) {
        if let currentID = selectedTabID, currentID != id {
            flushEditor(for: currentID)
            if pendingPrintTabID == currentID {
                pendingPrintTabID = nil
            }
        }

        if let isKanban {
            kanbanOverrides[id] = isKanban
        }

        if tabs.contains(where: { $0.id == id }) {
            selectedTabID = id
            persistTabs()
            return
        }

        let existingSummary = findNote(id: id)
        let resolvedTitle: String
        if let title, !title.isEmpty {
            resolvedTitle = title
        } else if let existingSummary {
            resolvedTitle = existingSummary.title.isEmpty ? "Untitled Note" : existingSummary.title
        } else {
            resolvedTitle = "Untitled Note"
        }

        let openAsBoard = isKanban ?? kanbanOverrides[id] ?? existingSummary?.isKanban ?? false
        let noteMode: TabMode? = requestedMode.flatMap { $0.isShortcut ? nil : $0 }
        let initialMode: TabMode = openAsBoard
            ? .board
            : noteMode ?? (defaultOpenMode == TabMode.preview.rawValue ? .preview : .edit)

        let tab = NoteTab(noteID: id, title: resolvedTitle, mode: initialMode, scrollPosition: 0)
        tabs.append(tab)
        selectedTabID = id
        persistTabs()
    }

    func openNote(_ note: NoteSummary, initialMode: TabMode? = nil) {
        openNote(id: note.id, title: note.title, isKanban: note.isKanban, initialMode: initialMode)
    }

    func selectTab(id: String) {
        guard tabs.contains(where: { $0.id == id }) else { return }
        if selectedTabID != id {
            flushEditor(for: selectedTabID)
            if pendingPrintTabID != id {
                pendingPrintTabID = nil
            }
            selectedTabID = id
            persistTabs()
        }
    }

    func selectAdjacentTab(forward: Bool) {
        guard let index = tabs.firstIndex(where: { $0.id == selectedTabID }) else { return }
        let target = (index + (forward ? 1 : -1) + tabs.count) % tabs.count
        selectTab(id: tabs[target].id)
    }

    func closeTab(id: String) {
        guard let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        if pendingPrintTabID == id {
            pendingPrintTabID = nil
        }
        if activePreviewPrintHandler?.tabID == id {
            activePreviewPrintHandler = nil
        }
        if let controller = editorControllers[id] {
            controller.commitTitleEditing()
            guard controller.flushSaveSync() else {
                revealConflict(controller)
                return
            }
            tabs[index].scrollPosition = controller.currentScrollPosition
            editorControllers.removeValue(forKey: id)
        }
        let removed = tabs.remove(at: index)

        recentlyClosedTabs.removeAll { $0.id == removed.id }
        recentlyClosedTabs.append(removed)
        if recentlyClosedTabs.count > Self.maxRecentlyClosedTabs {
            recentlyClosedTabs.removeFirst(recentlyClosedTabs.count - Self.maxRecentlyClosedTabs)
        }

        if selectedTabID == id {
            if tabs.isEmpty {
                selectedTabID = nil
            } else if index < tabs.count {
                selectedTabID = tabs[index].id
            } else {
                selectedTabID = tabs[tabs.count - 1].id
            }
        }

        persistTabs()
    }

    func closeSelectedTab() {
        guard let selectedTabID else { return }
        closeTab(id: selectedTabID)
    }

    func reopenClosedTab() {
        while let candidate = recentlyClosedTabs.popLast() {
            if candidate.mode.isShortcut {
                openShortcut(candidate.mode)
                return
            }
            if let existingSummary = findNote(id: candidate.noteID) {
                var restored = candidate
                restored.title = existingSummary.title.isEmpty ? "Untitled Note" : existingSummary.title
                if !existingSummary.isKanban && restored.mode == .board {
                    restored.mode = .edit
                }
                if let currentID = selectedTabID, currentID != restored.id {
                    flushEditor(for: currentID)
                }
                if tabs.contains(where: { $0.id == restored.id }) {
                    selectedTabID = restored.id
                } else {
                    tabs.append(restored)
                    selectedTabID = restored.id
                }
                persistTabs()
                return
            }
        }
    }

    func moveTab(fromID: String, toID: String) {
        guard fromID != toID,
              let fromIndex = tabs.firstIndex(where: { $0.id == fromID }),
              let toIndex = tabs.firstIndex(where: { $0.id == toID })
        else { return }

        withAnimation(.easeInOut(duration: 0.15)) {
            let moved = tabs.remove(at: fromIndex)
            tabs.insert(moved, at: toIndex)
        }
        persistTabs()
    }

    func updateTabMode(id: String, mode: TabMode) {
        guard !mode.isShortcut, let index = tabs.firstIndex(where: { $0.id == id }),
              !tabs[index].mode.isShortcut else { return }
        let targetMode = (mode == .board && !isKanbanNote(id: id)) ? .edit : mode
        if tabs[index].mode != targetMode {
            if tabs[index].mode == .edit || tabs[index].mode == .board {
                flushEditor(for: id)
            }
            if targetMode != .preview && pendingPrintTabID == id {
                pendingPrintTabID = nil
            }
            tabs[index].mode = targetMode
            persistTabs()
        }
    }

    func toggleSelectedTabMode() {
        guard let tab = selectedTab, !tab.mode.isShortcut else { return }
        let isKanban = isKanbanNote(id: tab.id)
        let nextMode: TabMode
        if isKanban {
            switch tab.mode {
            case .board:
                nextMode = .edit
            case .edit:
                nextMode = .preview
            case .preview:
                nextMode = .board
            case .calendar:
                return
            }
        } else {
            nextMode = tab.mode == .edit ? .preview : .edit
        }
        updateTabMode(id: tab.id, mode: nextMode)
    }

    // MARK: - Export and Printing

    func exportSelectedTabAsHTML() {
        guard let core, let tab = selectedTab, !tab.mode.isShortcut else { return }
        let panel = NSSavePanel()
        panel.title = "Export as HTML"
        panel.nameFieldStringValue = "\(tab.title).html"
        panel.allowedContentTypes = [.html]
        guard panel.runModal() == .OK, let url = panel.url, self.core === core else { return }
        if let controller = editorControllers[tab.noteID], !controller.flushSaveSync() { return }

        let id = tab.noteID
        let theme = themeID
        let style = previewPreferences.style
        Task {
            do {
                try await Task.detached(priority: .userInitiated) {
                    let html = try core.exportHtmlWithStyle(id: id, themeId: theme, style: style)
                    try html.write(to: url, atomically: true, encoding: .utf8)
                }.value
            } catch {
                self.presentError(error)
            }
        }
    }

    func printSelectedTab() {
        guard let tab = selectedTab, !tab.mode.isShortcut else { return }
        pendingPrintTabID = tab.id

        if tab.mode != .preview {
            updateTabMode(id: tab.id, mode: .preview)
            return
        }

        if let active = activePreviewPrintHandler,
           active.tabID == tab.id,
           active.trigger()
        {
            pendingPrintTabID = nil
        }
    }

    func registerPreviewPrintHandler(for tabID: String, handler: @escaping @MainActor () -> Bool) {
        activePreviewPrintHandler = (tabID, handler)
        if pendingPrintTabID == tabID,
           selectedTabID == tabID,
           selectedTab?.mode == .preview,
           handler()
        {
            pendingPrintTabID = nil
        }
    }

    func unregisterPreviewPrintHandler(for tabID: String) {
        if activePreviewPrintHandler?.tabID == tabID {
            activePreviewPrintHandler = nil
        }
    }

    func hasPendingPrint(for tabID: String) -> Bool {
        pendingPrintTabID == tabID && selectedTabID == tabID && selectedTab?.mode == .preview
    }

    func consumePendingPrint(for tabID: String) -> Bool {
        guard hasPendingPrint(for: tabID) else { return false }
        pendingPrintTabID = nil
        return true
    }

    func applyFormatToActiveEditor(_ command: FormatCommand) {
        guard canFormatActiveEditor,
              let controller = activeEditorController
        else {
            return
        }
        controller.applyFormatCommand(command)
    }

    func applyCodeBlockWithLastLanguage() {
        applyFormatToActiveEditor(.codeBlock(language: FormatPreferences.lastCodeLanguage))
    }

    func updateTabScrollPosition(id: String, scrollPosition: Double) {
        guard let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        let clamped = scrollPosition.isFinite ? max(0, scrollPosition) : 0
        guard abs(tabs[index].scrollPosition - clamped) >= 0.5 else { return }
        tabs[index].scrollPosition = clamped
        persistTabs()
    }

    // MARK: - Note & Notebook Operations

    func createDailyNote(on date: String) async {
        let task = performVaultChange(
            noteIDs: [], refreshEditors: false,
            onSuccess: { [weak self] summary in
                guard let self, self.selectedTab?.mode == .calendar else { return }
                self.openNote(summary, initialMode: .edit)
            }
        ) { core in
            try core.openDailyNote(date: date, notebook: "")
        }
        await task?.value
    }

    func createNote(title: String = "Untitled Note") {
        let targetNotebook = selectedNotebook
        Task {
            guard await vaultReady(), let core else { return }
            do {
                let summary = try await Task.detached(priority: .userInitiated) {
                    try core.createNote(title: title, notebook: targetNotebook)
                }.value
                guard self.core === core else { return }
                if self.findNote(id: summary.id) == nil { self.notes.append(summary) }
                // 新筆記是空白的，一律用編輯模式開啟
                if summary.title == "Untitled Note" {
                    self.editorController(for: summary.id)?.shouldFocusNewNoteTitle = true
                }
                self.openNote(summary, initialMode: .edit)
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func createBoard(title: String = "Untitled Kanban Board") {
        let targetNotebook = selectedNotebook
        let columns = Self.parseKanbanColumns(kanbanDefaultColumns)
        Task {
            guard await vaultReady(), let core else { return }
            do {
                let summary = try await Task.detached(priority: .userInitiated) {
                    try core.createBoard(title: title, notebook: targetNotebook, columns: columns)
                }.value
                guard self.core === core else { return }
                if self.findNote(id: summary.id) == nil { self.notes.append(summary) }
                self.kanbanOverrides[summary.id] = summary.isKanban
                self.openNote(summary)
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func createLinkedNote(title: String, in notebook: String) async throws -> String {
        guard let core else {
            throw CoreError.InvalidInput(message: "No notes folder is open")
        }
        let link = try await Task.detached(priority: .userInitiated) {
            let summary = try core.createNote(title: title, notebook: notebook)
            return try core.noteLink(noteId: summary.id)
        }.value
        if self.core === core {
            self.reloadTree()
            self.syncController?.noteEdited()
        }
        return link
    }

    func openNoteLink(href: String, allowExternalHTTP: Bool = true) {
        guard let core else { return }
        let trimmed = href.trimmingCharacters(in: .whitespacesAndNewlines)

        Task {
            let resolved = await Task.detached(priority: .userInitiated) {
                core.resolveNoteLink(href: trimmed)
            }.value

            guard self.core === core else { return }
            if let summary = resolved {
                self.openNote(summary)
                return
            }

            if let url = URL(string: trimmed),
               let scheme = url.scheme?.lowercased(),
               scheme == "http" || scheme == "https"
            {
                if allowExternalHTTP { NSWorkspace.shared.open(url) }
                return
            }

            self.presentError(message: "The linked note couldn’t be found. It may have moved or been deleted.")
        }
    }

    func createNotebook(title: String) {
        guard let core else { return }

        Task {
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.createNotebook(title: title)
                }.value
                guard self.core === core else { return }
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                if self.core === core { self.presentError(error) }
            }
        }
    }

    func renameNote(id: String, newTitle: String, onFailure: (() -> Void)? = nil) {
        let trimmed = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        var didRename = false
        let task = performVaultChange(
            noteIDs: [id], refreshEditors: true,
            onSuccess: { updated in
                didRename = true
                if let controller = self.editorControllers[id] {
                    controller.pendingTitleDraft = nil
                }
                if let index = self.tabs.firstIndex(where: { $0.id == id }) {
                    self.tabs[index].title = updated.title
                    self.persistTabs()
                }
                if let closedIndex = self.recentlyClosedTabs.firstIndex(where: { $0.id == id }) {
                    self.recentlyClosedTabs[closedIndex].title = updated.title
                }
            }
        ) { core in
            try core.renameNote(id: id, title: trimmed)
        }
        if let onFailure {
            Task {
                await task?.value
                if !didRename { onFailure() }
            }
        }
    }

    func renameNotebook(id: String, title: String) {
        guard let core else { return }

        Task {
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.renameNotebook(id: id, title: title)
                }.value
                guard self.core === core else { return }
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                if self.core === core { self.presentError(error) }
            }
        }
    }

    func moveNote(id: String, toNotebook notebook: String) {
        // 已在目標筆記本時核心不會寫檔；這裡不能用側欄快照判斷，佇列中的移動還沒反映在快照上
        guard findNote(id: id) != nil else { return }
        performVaultChange(noteIDs: [id], refreshEditors: true) { core in
            _ = try core.moveNote(id: id, notebook: notebook)
        }
    }

    func setNotePinned(id: String, pinned: Bool) {
        guard findNote(id: id) != nil else { return }
        performVaultChange(noteIDs: [id], refreshEditors: true) { core in
            _ = try core.setNotePinned(id: id, pinned: pinned)
        }
    }

    func deleteNote(id: String) {
        guard let core else { return }

        Task {
            do {
                try await Task.detached(priority: .userInitiated) {
                    try core.deleteNote(id: id)
                }.value

                self.removeDeletedNoteFromTabs(id: id)
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func deleteNotebook(id: String, noteIDs: Set<String>) {
        performVaultChange(noteIDs: noteIDs, refreshEditors: false) { core in
            try core.deleteNotebook(id: id, notes: noteIDs.sorted())
        }
    }

    func mergeNotebook(from sourceID: String, into destinationID: String) {
        guard sourceID != destinationID else { return }
        // 同步可能已改變筆記所屬的筆記本，側欄清單不能用來判斷哪些編輯器要更新。
        performVaultChange(noteIDs: nil, refreshEditors: true) { core in
            _ = try core.mergeNotebook(from: sourceID, into: destinationID)
        }
    }

    @discardableResult
    private func performVaultChange<Value: Sendable>(
        noteIDs: Set<String>?,
        refreshEditors: Bool,
        canWrite: @escaping @MainActor () -> Bool = { true },
        onSuccess: @escaping (Value) -> Void = { _ in },
        _ operation: @escaping @Sendable (NotepadCore) throws -> Value
    ) -> Task<Void, Never>? {
        guard isVaultReady(), let core else { return nil }
        let generation = vaultOpenGeneration
        let previousTask = notebookChangeTask
        pendingVaultChanges += 1
        let task = Task {
            defer { self.pendingVaultChanges -= 1 }
            await previousTask?.value
            guard self.core === core, self.vaultOpenGeneration == generation else { return }
            guard canWrite() else { return }

            let includesNote: (String) -> Bool = { noteIDs?.contains($0) ?? true }
            // 未存的修改要等同步結束合併後才能寫入；先等再鎖，避免編輯器和看板整段同步期間都不能用。
            while self.isSyncing, self.editorControllers.values.contains(where: {
                includesNote($0.noteID) && $0.isDirty
            }) {
                try? await Task.sleep(nanoseconds: 25_000_000)
                // 同步剛結束時合併可能還沒開始，先做完合併才能鎖定。
                if !self.isSyncing { await self.reconcileEditorsAfterSync() }
            }
            guard self.core === core, self.vaultOpenGeneration == generation, canWrite() else { return }
            self.notebookChangeIncludesNote = includesNote
            let controllers = self.editorControllers.values.filter { includesNote($0.noteID) }
            for controller in controllers {
                controller.isNotebookChangeLocked = true
            }
            defer {
                self.notebookChangeIncludesNote = nil
                for controller in self.editorControllers.values where includesNote(controller.noteID) {
                    controller.isNotebookChangeLocked = false
                }
            }

            var didSaveAll = true
            for controller in controllers {
                if !(await controller.flushSaveForNotebookChange()) {
                    didSaveAll = false
                    self.revealConflict(controller)
                }
            }
            guard didSaveAll, canWrite() else { return }

            let result = await Task.detached(priority: .userInitiated) {
                Result { try operation(core) }
            }.value
            if refreshEditors {
                for controller in self.editorControllers.values.filter({ includesNote($0.noteID) }) {
                    await controller.reloadAfterNotebookChange()
                }
            }
            switch result {
            case .success(let value):
                await self.reloadTree()?.value
                self.syncController?.noteEdited()
                onSuccess(value)
            case .failure(let error):
                self.presentError(error)
                if refreshEditors { self.reloadTree() }
            }
        }
        notebookChangeTask = task
        return task
    }

    // MARK: - Finder Integration

    func revealVaultInFinder() {
        guard let vaultPath else { return }
        let url = URL(fileURLWithPath: vaultPath, isDirectory: true)
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    func revealNoteInFinder(_ note: NoteSummary) {
        revealFileInFinder(note.path)
    }

    func revealFileInFinder(_ path: String) {
        guard let vaultPath else { return }
        let baseURL = URL(fileURLWithPath: vaultPath, isDirectory: true)
        if !path.isEmpty {
            let directURL = baseURL.appendingPathComponent(path, isDirectory: false)
            if FileManager.default.fileExists(atPath: directURL.path) {
                NSWorkspace.shared.activateFileViewerSelecting([directURL])
                return
            }
        }
        NSWorkspace.shared.activateFileViewerSelecting([baseURL])
    }

    // MARK: - Error Presentation

    func presentError(_ error: Error) {
        // 資料夾不見或被換掉時，底層的檔案錯誤沒有意義，改顯示原因或重新連線。
        guard core == nil || isVaultReady() else { return }
        presentError(message: formatError(error))
    }

    private func presentError(message: String) {
        errorMessage = message
        isShowingError = true
    }

    func formatError(_ error: Error, fallback: String? = nil) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "Item not found: \(message)"
            case .InvalidInput(let message):
                return "Invalid input: \(message)"
            case .Io(let message):
                return "File error: \(message)"
            case .Sync(let message):
                return "Sync failed: \(message)"
            case .Auth(let message):
                return "Authentication failed: \(message)"
            case .EncryptionLocked(let message), .WrongPassword(let message):
                return message
            case .MassDeletion(let message, _, _, _, _, _):
                return "Sync paused: \(message)"
            case .Unsupported(let message):
                return "Unsupported on this platform: \(message)"
            }
        }
        return fallback ?? error.localizedDescription
    }

    // MARK: - Private Helpers

    func saveBeforeTermination() -> Bool {
        guard notebookChangeIncludesNote == nil else { return false }
        let isUnavailable = isVaultMissing || vaultFolder != .available
        if !unsavedDrafts.isEmpty || (isUnavailable && !collectUnsavedDrafts().isEmpty)
            || editorControllers.values.contains(where: { $0.pendingTitleDraft != nil }) {
            let alert = NSAlert()
            alert.alertStyle = .warning
            alert.messageText = "Quit without saving?"
            alert.informativeText = "Some changes couldn’t be saved. Cancel to resolve the issue and keep your changes."
            alert.addButton(withTitle: "Cancel")
            alert.addButton(withTitle: "Quit Without Saving").hasDestructiveAction = true
            return alert.runModal() == .alertSecondButtonReturn
        }
        return isUnavailable || saveEditors()
    }

    /// 備份前等同步結束，並存好編輯中的內容；有內容存不了時回 false
    func saveBeforeBackup() async -> Bool {
        commitTitleEditing()
        repeat {
            for controller in editorControllers.values { controller.commitCompositionIfNeeded() }
            while syncController?.status == .syncing || EditorController.isSyncLocked {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            // 等待同步期間可能又開始組字
            for controller in editorControllers.values { controller.commitCompositionIfNeeded() }
            await reconcileEditorsAfterSync()
            await finishVaultChanges()
            guard !isVaultMissing, vaultFolder == .available, unsavedDrafts.isEmpty, saveEditors() else {
                return false
            }
            commitTitleEditing()
        } while isSyncing || hasPendingVaultChanges
        // 改名失敗的標題還留在編輯器裡，沒有寫進檔案
        return editorControllers.values.allSatisfy { $0.pendingTitleDraft == nil }
    }

    /// 登出同步、清除所有設定後結束 App；筆記檔案與同步端的資料不動。失敗時回傳原因，設定維持不變
    func resetAndQuit() async -> String? {
        await vaultReopenTask?.value
        commitTitleEditing()
        // 等待期間仍可編輯，也可能又開始同步；都處理完才繼續。
        repeat {
            guard await waitForSyncAndSaveBeforeTermination() else {
                return "Reset canceled. Some changes aren’t saved yet."
            }
            commitTitleEditing()
        } while isSyncing || hasPendingVaultChanges
        // 以下不再 await：存檔後到結束前不能再有新的修改。
        let account = SyncSettings.load()
        if !account.webdavURL.isEmpty, !account.webdavUsername.isEmpty {
            try? removeWebdavPassword(url: account.webdavURL, username: account.webdavUsername)
            guard !hasWebdavPassword(url: account.webdavURL, username: account.webdavUsername) else {
                return "Couldn’t remove the WebDAV password from Keychain. Nothing was reset."
            }
        }
        stopVaultResources()
        // 作廢進行中的開啟資料夾工作，免得又寫回資料夾位置。
        vaultOpenGeneration &+= 1
        unsavedDrafts = []
        core = nil
        isResetting = true
        NSApp.terminate(nil)
        return nil
    }

    private func saveEditors() -> Bool {
        guard notebookChangeIncludesNote == nil else { return false }
        for controller in editorControllers.values {
            guard controller.flushSaveSync() else {
                revealConflict(controller)
                return false
            }
        }
        return true
    }

    // MARK: - Disk Conflicts

    /// 衝突擋住操作時切到該分頁，讓使用者看到提示列
    private func revealConflict(_ controller: EditorController) {
        if controller.diskConflict != nil { selectTab(id: controller.noteID) }
    }

    /// 保留編輯器內容：覆蓋磁碟版本；筆記已被刪除時另存成新筆記
    func keepMine(_ controller: EditorController) async {
        guard await waitToResolveConflict(controller), let core else { return }
        guard controller.diskConflict == .deleted else {
            controller.overwriteDiskVersion()
            return
        }
        do {
            controller.commitCompositionIfNeeded()
            let title = tabs.first { $0.id == controller.noteID }?.title ?? "Untitled Note"
            let created = try core.createNote(title: title, notebook: "")
            let document = try core.readNote(id: created.id)
            let saved = try core.saveNoteIfUnchanged(id: created.id, text: controller.text, expected: document.text)
            if findNote(id: created.id) == nil { notes.append(saved.summary) }
            removeDeletedNoteFromTabs(id: controller.noteID)
            openNote(saved.summary, initialMode: .edit)
            reloadTree()
            syncController?.noteEdited()
        } catch {
            presentError(error)
        }
    }

    /// 放棄編輯器內容：改用磁碟版本；筆記已被刪除時關閉分頁
    func discardMine(_ controller: EditorController) async {
        guard await waitToResolveConflict(controller) else { return }
        if controller.diskConflict == .deleted {
            removeDeletedNoteFromTabs(id: controller.noteID)
        } else {
            controller.loadDiskVersion()
        }
    }

    /// 等同步與筆記本變更結束；期間衝突可能已自動合併
    private func waitToResolveConflict(_ controller: EditorController) async -> Bool {
        while isSyncing || notebookChangeIncludesNote != nil {
            try? await Task.sleep(nanoseconds: 25_000_000)
        }
        return editorControllers[controller.noteID] === controller && controller.diskConflict != nil
    }

    private func shutdown() {
        stopActiveVaultResources()
        // 重設時到最後一刻才清除，執行中的物件才不會把舊設定寫回去。
        if isResetting, let domain = Bundle.main.bundleIdentifier {
            UserDefaults.standard.removePersistentDomain(forName: domain)
        } else {
            persistTabs()
        }
    }

    @discardableResult
    private func stopActiveVaultResources() -> Bool {
        guard saveEditors() else { return false }
        stopVaultResources()
        return true
    }

    private func stopVaultResources() {
        syncController?.stop()

        for idx in tabs.indices {
            if let controller = editorControllers[tabs[idx].id] {
                tabs[idx].scrollPosition = controller.currentScrollPosition
            }
        }
        editorControllers.removeAll()
        pendingPrintTabID = nil
        activePreviewPrintHandler = nil

        watcherDebounceTask?.cancel()
        watcherDebounceTask = nil
        core?.stopWatching()
        vaultWatcher = nil

        if let scopedURL = activeSecurityScopedURL {
            scopedURL.stopAccessingSecurityScopedResource()
            activeSecurityScopedURL = nil
        }
    }

    private func startWatchingVault(_ core: NotepadCore) {
        let bridge = VaultWatcherBridge { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.scheduleDebouncedTreeReload()
            }
        }
        vaultWatcher = bridge
        do {
            try core.startWatching(listener: bridge)
        } catch {
            // 檔案監看非致命功能，失敗時不阻擋使用者操作
            vaultWatcher = nil
        }
    }

    private func scheduleDebouncedTreeReload() {
        watcherDebounceTask?.cancel()
        watcherDebounceTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)
            guard !Task.isCancelled else { return }
            self?.reloadTree()
        }
    }

    private func saveVaultBookmark(for url: URL) {
        let defaults = UserDefaults.standard
        defaults.set(url.path, forKey: DefaultsKey.vaultPath)

        // App 目前非 sandbox，優先嘗試安全範圍 bookmark，失敗時退回標準 bookmark
        if let scopedData = try? url.bookmarkData(
            options: [.withSecurityScope],
            includingResourceValuesForKeys: nil,
            relativeTo: nil
        ) {
            defaults.set(scopedData, forKey: DefaultsKey.vaultBookmark)
            defaults.set(true, forKey: DefaultsKey.vaultBookmarkIsSecurityScoped)
        } else if let plainData = try? url.bookmarkData(
            options: [],
            includingResourceValuesForKeys: nil,
            relativeTo: nil
        ) {
            defaults.set(plainData, forKey: DefaultsKey.vaultBookmark)
            defaults.set(false, forKey: DefaultsKey.vaultBookmarkIsSecurityScoped)
        } else {
            defaults.removeObject(forKey: DefaultsKey.vaultBookmark)
            defaults.set(false, forKey: DefaultsKey.vaultBookmarkIsSecurityScoped)
        }
    }

    private func resolveSavedVaultURL() -> (url: URL, isSecurityScoped: Bool)? {
        let defaults = UserDefaults.standard

        if let bookmarkData = defaults.data(forKey: DefaultsKey.vaultBookmark) {
            let wasSecurityScoped = defaults.bool(forKey: DefaultsKey.vaultBookmarkIsSecurityScoped)
            let options: URL.BookmarkResolutionOptions = wasSecurityScoped ? [.withSecurityScope] : []
            var isStale = false

            if let resolvedURL = try? URL(
                resolvingBookmarkData: bookmarkData,
                options: options,
                relativeTo: nil,
                bookmarkDataIsStale: &isStale
            ) {
                if isStale {
                    saveVaultBookmark(for: resolvedURL)
                }
                return (resolvedURL, wasSecurityScoped)
            }
        }

        if let savedPath = defaults.string(forKey: DefaultsKey.vaultPath), !savedPath.isEmpty {
            return (URL(fileURLWithPath: savedPath, isDirectory: true), false)
        }

        return nil
    }

    private func persistTabs() {
        guard let vaultPath else { return }
        let payload = PersistedTabsPayload(
            vaultPath: vaultPath,
            tabs: tabs,
            selectedTabID: selectedTabID
        )
        if let data = try? JSONEncoder().encode(payload) {
            UserDefaults.standard.set(data, forKey: DefaultsKey.openTabs)
        }
    }

    private func restoreTabs(forVaultPath currentVaultPath: String, using notes: [NoteSummary]) {
        guard let data = UserDefaults.standard.data(forKey: DefaultsKey.openTabs),
              let payload = try? JSONDecoder().decode(PersistedTabsPayload.self, from: data),
              payload.vaultPath == currentVaultPath
        else {
            tabs = []
            selectedTabID = nil
            recentlyClosedTabs = []
            return
        }

        let notesByID = indexNotes(in: notes)
        var restored: [NoteTab] = []
        var seen = Set<String>()

        for var tab in payload.tabs {
            guard seen.insert(tab.noteID).inserted else { continue }
            if let title = tab.mode.shortcutTitle {
                tab.title = title
                restored.append(tab)
                continue
            }
            guard let summary = notesByID[tab.noteID] else { continue }
            tab.title = summary.title.isEmpty ? "Untitled Note" : summary.title
            if !summary.isKanban && tab.mode == .board {
                tab.mode = .edit
            }
            restored.append(tab)
        }

        tabs = restored
        if let savedSelected = payload.selectedTabID, restored.contains(where: { $0.id == savedSelected }) {
            selectedTabID = savedSelected
        } else {
            selectedTabID = restored.first?.id
        }
        recentlyClosedTabs = []
        persistTabs()
    }

    private func syncTabs(with notes: [NoteSummary]) {
        let notesByID = indexNotes(in: notes)
        var changed = false

        var updatedTabs: [NoteTab] = []
        for var tab in tabs {
            if tab.mode.isShortcut {
                updatedTabs.append(tab)
                continue
            }
            if let summary = notesByID[tab.noteID] {
                let latestTitle = summary.title.isEmpty ? "Untitled Note" : summary.title
                if tab.title != latestTitle {
                    tab.title = latestTitle
                    changed = true
                }
                if !summary.isKanban && tab.mode == .board {
                    tab.mode = .edit
                    changed = true
                }
                updatedTabs.append(tab)
            } else if let controller = editorControllers[tab.noteID], controller.isDirty || controller.pendingTitleDraft != nil {
                updatedTabs.append(tab)
            } else {
                changed = true
            }
        }

        if changed {
            let remainingIDs = Set(updatedTabs.map(\.id))
            for id in Array(editorControllers.keys) where !remainingIDs.contains(id) {
                editorControllers.removeValue(forKey: id)?.cancelPendingSave()
            }
            tabs = updatedTabs
            if let selected = selectedTabID, !tabs.contains(where: { $0.id == selected }) {
                selectedTabID = tabs.first?.id
            }
            persistTabs()
        }
    }

    private func removeDeletedNoteFromTabs(id: String) {
        if pendingPrintTabID == id {
            pendingPrintTabID = nil
        }
        if activePreviewPrintHandler?.tabID == id {
            activePreviewPrintHandler = nil
        }
        editorControllers.removeValue(forKey: id)?.cancelPendingSave()
        recentlyClosedTabs.removeAll { $0.id == id }

        guard let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        tabs.remove(at: index)

        if selectedTabID == id {
            if tabs.isEmpty {
                selectedTabID = nil
            } else if index < tabs.count {
                selectedTabID = tabs[index].id
            } else {
                selectedTabID = tabs[tabs.count - 1].id
            }
        }
        persistTabs()
    }

    private var selectedNotebook: String {
        selectedNotebookID ?? ""
    }

    func notebookTitle(for id: String) -> String? {
        notebooks.first { $0.id == id }?.title
    }

    func findNote(id: String) -> NoteSummary? {
        notes.first { $0.id == id }
    }

    private func indexNotes(in notes: [NoteSummary]) -> [String: NoteSummary] {
        Dictionary(notes.map { ($0.id, $0) }, uniquingKeysWith: { _, latest in latest })
    }
}
