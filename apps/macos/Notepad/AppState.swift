import AppKit
import Foundation
import SwiftUI

enum TabMode: String, Codable, Equatable, Sendable {
    case edit
    case preview
    case board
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
    @Published var vaultPath: String?
    @Published var tree: FolderNode?
    @Published var treeOrder: TreeOrder = .title
    @Published var tabs: [NoteTab] = []
    @Published var selectedTabID: String?
    @Published var recentlyClosedTabs: [NoteTab] = []

    @Published var columnVisibility: NavigationSplitViewVisibility = .all
    @Published var isLoadingTree: Bool = false
    @Published var isShowingTrash: Bool = false

    @Published var errorMessage: String?
    @Published var isShowingError: Bool = false

    static let defaultEditorFontSize: Double = 14
    static let minEditorFontSize: Double = 10
    static let maxEditorFontSize: Double = 32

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
    @Published var kanbanAutoDone: Bool = true {
        didSet {
            let stored = UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool
            if stored != kanbanAutoDone {
                UserDefaults.standard.set(kanbanAutoDone, forKey: DefaultsKey.kanbanAutoDone)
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
        guard let selectedTabID else { return nil }
        return editorController(for: selectedTabID)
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
        static let editorFontSize = "editorFontSize"
        static let kanbanAutoDone = "kanbanAutoDone"
    }

    private static let maxRecentlyClosedTabs = 30

    // MARK: - Internal Bookkeeping

    private weak var syncController: SyncController?
    private var hasAttemptedRestore = false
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
    private var pendingPrintTabID: String?
    private var activePreviewPrintHandler: (tabID: String, trigger: @MainActor () -> Bool)?

    init() {
        if let savedOrder = UserDefaults.standard.string(forKey: DefaultsKey.treeOrder) {
            self.treeOrder = savedOrder == "created" ? .created : .title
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
        let storedFontSize = (UserDefaults.standard.object(forKey: DefaultsKey.editorFontSize) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorFontSize
        self.editorFontSize = Self.clampedEditorFontSize(storedFontSize)
        self.kanbanAutoDone = (UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool) ?? true
        self.systemIsDark = initialSystemDark
        self.isDarkAppearance = initialDark
        self.themeID = resolveTheme(family: normalizedFamily, dark: initialDark)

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
                self?.syncController?.syncIfRunning()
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
        syncController.onSyncFinished = { [weak self] report in
            self?.handleSyncFinished(report)
        }
        if let core {
            syncController.start(core: core, settings: SyncSettings.load())
        }
    }

    func handleTrashChanged() {
        reloadTree()
        syncController?.noteEdited()
    }

    private func handleSyncFinished(_ report: SyncReport) {
        if report.downloaded > 0 || report.merged > 0 || report.conflicts > 0 || report.deleted > 0 {
            reloadTree()
            for controller in editorControllers.values {
                controller.reloadFromDiskIfClean()
            }
        }
    }

    // MARK: - Vault Lifecycle

    func restoreSavedVaultIfNeeded() {
        guard !hasAttemptedRestore else { return }
        hasAttemptedRestore = true

        guard let resolved = resolveSavedVaultURL() else { return }
        openVault(at: resolved.url, isSecurityScoped: resolved.isSecurityScoped)
    }

    func chooseVault() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.title = "選擇筆記資料夾"
        panel.prompt = "選擇"
        panel.message = "選擇存放 Markdown 筆記的資料夾（若為空資料夾將會自動初始化）"

        if let currentPath = vaultPath {
            panel.directoryURL = URL(fileURLWithPath: currentPath, isDirectory: true)
        }

        guard panel.runModal() == .OK, let url = panel.url else { return }
        openVault(at: url, isSecurityScoped: false)
    }

    func openVault(at url: URL, isSecurityScoped: Bool = false) {
        guard stopActiveVaultResources() else { return }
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

        Task {
            do {
                let (openedCore, canonicalPath, rootNode) = try await Task.detached(
                    priority: .userInitiated
                ) {
                    let core = try NotepadCore.open(vaultPath: targetPath)
                    _ = try? core.purgeTrash()
                    let canonical = core.vaultPath()
                    let tree = try core.tree(order: order)
                    return (core, canonical, tree)
                }.value

                guard openGeneration == self.vaultOpenGeneration else {
                    if accessedSecurityScope {
                        url.stopAccessingSecurityScopedResource()
                    }
                    return
                }

                self.core = openedCore
                self.vaultPath = canonicalPath
                self.tree = rootNode
                self.kanbanOverrides.removeAll()
                self.isLoadingTree = false

                // 確保路徑備援與最新位置同步
                UserDefaults.standard.set(canonicalPath, forKey: DefaultsKey.vaultPath)

                self.restoreTabs(forVaultPath: canonicalPath, using: rootNode)
                self.startWatchingVault(openedCore)
                self.syncController?.start(core: openedCore, settings: SyncSettings.load())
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
                self.tree = nil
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

    func reloadTree() {
        guard let core else { return }
        let order = treeOrder
        treeReloadGeneration &+= 1
        let generation = treeReloadGeneration
        isLoadingTree = true

        Task {
            do {
                let rootNode = try await Task.detached(priority: .userInitiated) {
                    try core.tree(order: order)
                }.value

                guard generation == self.treeReloadGeneration, self.core === core else { return }
                self.tree = rootNode
                self.kanbanOverrides.removeAll()
                self.isLoadingTree = false
                self.syncTabs(with: rootNode)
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
        UserDefaults.standard.set(order == .created ? "created" : "title", forKey: DefaultsKey.treeOrder)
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
        guard let core else { return nil }
        let controller = EditorController(
            noteID: noteID,
            core: core,
            themeID: themeID,
            editorFontFamily: editorFontFamily,
            baseFontSize: CGFloat(editorFontSize),
            limitLineWidth: limitLineWidth,
            onError: { [weak self] error in
                self?.presentError(error)
            },
            onSaved: { [weak self] summary in
                self?.handleNoteSaved(summary)
            }
        )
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

        let storedSize = (UserDefaults.standard.object(forKey: DefaultsKey.editorFontSize) as? NSNumber)?.doubleValue
            ?? Self.defaultEditorFontSize
        let clampedSize = Self.clampedEditorFontSize(storedSize)
        if abs(editorFontSize - clampedSize) >= 0.001 {
            editorFontSize = clampedSize
        }

        let storedKanbanAutoDone = (UserDefaults.standard.object(forKey: DefaultsKey.kanbanAutoDone) as? Bool) ?? true
        if kanbanAutoDone != storedKanbanAutoDone {
            kanbanAutoDone = storedKanbanAutoDone
        }
    }

    private static func clampedEditorFontSize(_ raw: Double) -> Double {
        let finite = raw.isFinite ? raw : defaultEditorFontSize
        return min(max(finite, minEditorFontSize), maxEditorFontSize)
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
        let latestTitle = summary.title.isEmpty ? "未命名筆記" : summary.title
        let previousKanban = findNote(id: summary.id)?.isKanban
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
        if previousKanban != nil && previousKanban != summary.isKanban {
            reloadTree()
        }
        syncController?.noteEdited()
    }

    private func flushEditor(for noteID: String?) {
        guard let noteID else { return }
        editorControllers[noteID]?.flushSave()
    }

    // MARK: - Tabs

    func isKanbanNote(id: String) -> Bool {
        if let override = kanbanOverrides[id] {
            return override
        }
        if let summary = findNote(id: id) {
            return summary.isKanban
        }
        return tabs.first(where: { $0.id == id })?.mode == .board
    }

    func openNote(id: String, title: String? = nil, isKanban: Bool? = nil) {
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
            resolvedTitle = existingSummary.title.isEmpty ? "未命名筆記" : existingSummary.title
        } else {
            resolvedTitle = "未命名筆記"
        }

        let openAsBoard = isKanban ?? kanbanOverrides[id] ?? existingSummary?.isKanban ?? false
        let initialMode: TabMode = openAsBoard ? .board : .edit

        let tab = NoteTab(noteID: id, title: resolvedTitle, mode: initialMode, scrollPosition: 0)
        tabs.append(tab)
        selectedTabID = id
        persistTabs()
    }

    func openNote(_ note: NoteSummary) {
        openNote(id: note.id, title: note.title, isKanban: note.isKanban)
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
            guard controller.flushSaveSync() else { return }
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
            if let existingSummary = findNote(id: candidate.noteID) {
                var restored = candidate
                restored.title = existingSummary.title.isEmpty ? "未命名筆記" : existingSummary.title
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
            } else if tree == nil {
                if let currentID = selectedTabID, currentID != candidate.id {
                    flushEditor(for: currentID)
                }
                tabs.append(candidate)
                selectedTabID = candidate.id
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
        guard let index = tabs.firstIndex(where: { $0.id == id }) else { return }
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
        guard let tab = selectedTab else { return }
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
            }
        } else {
            nextMode = tab.mode == .edit ? .preview : .edit
        }
        updateTabMode(id: tab.id, mode: nextMode)
    }

    // MARK: - Preview Printing

    func printSelectedTab() {
        guard let tab = selectedTab else { return }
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

    func consumePendingPrint(for tabID: String) -> Bool {
        guard pendingPrintTabID == tabID,
              selectedTabID == tabID,
              selectedTab?.mode == .preview
        else {
            return false
        }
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

    // MARK: - Note & Folder Operations

    func createNote(in folder: String = "", title: String = "未命名筆記") {
        guard let core else { return }
        Task {
            do {
                let summary = try await Task.detached(priority: .userInitiated) {
                    try core.createNote(title: title, folder: folder)
                }.value
                self.openNote(summary)
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func createBoard(in folder: String = "", title: String = "未命名看板") {
        guard let core else { return }
        Task {
            do {
                let summary = try await Task.detached(priority: .userInitiated) {
                    try core.createBoard(title: title, folder: folder)
                }.value
                self.kanbanOverrides[summary.id] = summary.isKanban
                self.openNote(summary)
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func createLinkedNote(title: String, in folder: String) async throws -> String {
        guard let core else {
            throw CoreError.InvalidInput(message: "尚未開啟筆記資料夾")
        }
        let link = try await Task.detached(priority: .userInitiated) {
            let summary = try core.createNote(title: title, folder: folder)
            return try core.noteLink(noteId: summary.id)
        }.value
        self.reloadTree()
        self.syncController?.noteEdited()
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

            self.presentError(message: "找不到連結的筆記，可能已移動或刪除。")
        }
    }

    func createFolder(in parent: String = "", name: String) {
        guard let core else { return }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        Task {
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.createFolder(parent: parent, name: trimmed)
                }.value
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func renameNote(id: String, newTitle: String) {
        guard let core else { return }
        let trimmed = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        Task {
            do {
                let updated = try await Task.detached(priority: .userInitiated) {
                    try core.renameNote(id: id, title: trimmed)
                }.value

                if let index = self.tabs.firstIndex(where: { $0.id == id }) {
                    self.tabs[index].title = updated.title
                    self.persistTabs()
                }
                if let closedIndex = self.recentlyClosedTabs.firstIndex(where: { $0.id == id }) {
                    self.recentlyClosedTabs[closedIndex].title = updated.title
                }
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func renameFolder(path: String, newName: String) {
        guard let core else { return }
        let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        Task {
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.renameFolder(path: path, newName: trimmed)
                }.value
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    func moveNote(id: String, toFolder folder: String) {
        guard let core else { return }
        if let existing = findNote(id: id), existing.folder == folder {
            return
        }

        Task {
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.moveNote(id: id, folder: folder)
                }.value
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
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

    func deleteFolder(path: String) {
        guard let core else { return }

        Task {
            do {
                try await Task.detached(priority: .userInitiated) {
                    try core.deleteFolder(path: path)
                }.value
                self.reloadTree()
                self.syncController?.noteEdited()
            } catch {
                self.presentError(error)
            }
        }
    }

    // MARK: - Finder Integration

    func revealVaultInFinder() {
        guard let vaultPath else { return }
        let url = URL(fileURLWithPath: vaultPath, isDirectory: true)
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    func revealFolderInFinder(_ folder: FolderNode) {
        guard let vaultPath else { return }
        let baseURL = URL(fileURLWithPath: vaultPath, isDirectory: true)
        let targetURL = folder.path.isEmpty
            ? baseURL
            : baseURL.appendingPathComponent(folder.path, isDirectory: true)
        NSWorkspace.shared.activateFileViewerSelecting([targetURL])
    }

    func revealNoteInFinder(_ note: NoteSummary) {
        guard let vaultPath else { return }
        let baseURL = URL(fileURLWithPath: vaultPath, isDirectory: true)
        if !note.path.isEmpty {
            let directURL = baseURL.appendingPathComponent(note.path, isDirectory: false)
            if FileManager.default.fileExists(atPath: directURL.path) {
                NSWorkspace.shared.activateFileViewerSelecting([directURL])
                return
            }
        }
        let folderURL = note.folder.isEmpty
            ? baseURL
            : baseURL.appendingPathComponent(note.folder, isDirectory: true)
        let noteURL = folderURL.appendingPathComponent("\(note.id).md", isDirectory: false)

        if FileManager.default.fileExists(atPath: noteURL.path) {
            NSWorkspace.shared.activateFileViewerSelecting([noteURL])
        } else {
            NSWorkspace.shared.activateFileViewerSelecting([folderURL])
        }
    }

    // MARK: - Error Presentation

    func presentError(_ error: Error) {
        presentError(message: formatError(error))
    }

    private func presentError(message: String) {
        errorMessage = message
        isShowingError = true
    }

    private func formatError(_ error: Error) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "找不到項目：\(message)"
            case .InvalidInput(let message):
                return "輸入無效：\(message)"
            case .Io(let message):
                return "檔案讀寫錯誤：\(message)"
            case .Sync(let message):
                return "同步失敗：\(message)"
            case .Auth(let message):
                return "驗證失敗：\(message)"
            case .MassDeletion(let message, _, _, _, _, _):
                return "同步已暫停：\(message)"
            case .Unsupported(let message):
                return "目前平台不支援：\(message)"
            }
        }
        return error.localizedDescription
    }

    // MARK: - Private Helpers

    func saveBeforeTermination() -> Bool {
        for controller in editorControllers.values {
            guard controller.flushSaveSync() else { return false }
        }
        return true
    }

    private func shutdown() {
        stopActiveVaultResources()
        persistTabs()
    }

    @discardableResult
    private func stopActiveVaultResources() -> Bool {
        guard saveBeforeTermination() else { return false }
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
        return true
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

    private func restoreTabs(forVaultPath currentVaultPath: String, using rootNode: FolderNode) {
        guard let data = UserDefaults.standard.data(forKey: DefaultsKey.openTabs),
              let payload = try? JSONDecoder().decode(PersistedTabsPayload.self, from: data),
              payload.vaultPath == currentVaultPath
        else {
            tabs = []
            selectedTabID = nil
            recentlyClosedTabs = []
            return
        }

        let notesByID = indexNotes(in: rootNode)
        var restored: [NoteTab] = []
        var seen = Set<String>()

        for var tab in payload.tabs {
            guard !seen.contains(tab.noteID), let summary = notesByID[tab.noteID] else { continue }
            seen.insert(tab.noteID)
            tab.title = summary.title.isEmpty ? "未命名筆記" : summary.title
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

    private func syncTabs(with rootNode: FolderNode) {
        let notesByID = indexNotes(in: rootNode)
        var changed = false

        var updatedTabs: [NoteTab] = []
        for var tab in tabs {
            if let summary = notesByID[tab.noteID] {
                let latestTitle = summary.title.isEmpty ? "未命名筆記" : summary.title
                if tab.title != latestTitle {
                    tab.title = latestTitle
                    changed = true
                }
                if !summary.isKanban && tab.mode == .board {
                    tab.mode = .edit
                    changed = true
                }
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

    func findNote(id: String) -> NoteSummary? {
        guard let tree else { return nil }
        return findNote(id: id, in: tree)
    }

    private func findNote(id: String, in folder: FolderNode) -> NoteSummary? {
        if let found = folder.notes.first(where: { $0.id == id }) {
            return found
        }
        for child in folder.folders {
            if let found = findNote(id: id, in: child) {
                return found
            }
        }
        return nil
    }

    private func indexNotes(in folder: FolderNode) -> [String: NoteSummary] {
        var result: [String: NoteSummary] = [:]
        collectNotes(from: folder, into: &result)
        return result
    }

    private func collectNotes(from folder: FolderNode, into dict: inout [String: NoteSummary]) {
        for note in folder.notes {
            dict[note.id] = note
        }
        for child in folder.folders {
            collectNotes(from: child, into: &dict)
        }
    }
}
