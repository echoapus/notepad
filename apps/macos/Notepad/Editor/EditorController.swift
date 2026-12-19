import AppKit
import Combine
import Foundation

/// 封裝 `NotificationCenter` 觀察者權杖，確保 `EditorController` 釋放時自動移除觀察者，不觸及 `@MainActor` 隔離限制
private final class NotificationToken {
    private let center: NotificationCenter
    private let token: NSObjectProtocol

    init(center: NotificationCenter = .default, token: NSObjectProtocol) {
        self.center = center
        self.token = token
    }

    deinit {
        center.removeObserver(token)
    }
}

private final class SaveState: @unchecked Sendable {
    let queue = DispatchQueue(label: "notepad.editor.save", qos: .utility)
    var diskText = ""

    func save(core: NotepadCore, id: String, text: String) throws -> NoteDocument {
        let document = try core.saveNoteIfUnchanged(id: id, text: text, expected: diskText)
        diskText = document.text
        return document
    }
}

/// 筆記資料夾消失時還沒存到的文字與標題，等下一次開啟資料夾再寫回
struct UnsavedDraft: Sendable {
    let id: String
    let title: String
    /// 只改標題時是 nil
    let text: String?
    let expected: String
    let newTitle: String?

    /// 筆記還在且沒被改過就存回原筆記，否則另存成新筆記
    func write(to core: NotepadCore) -> Bool {
        var target = id
        if let text, (try? core.saveNoteIfUnchanged(id: id, text: text, expected: expected)) == nil {
            guard let created = try? core.createNote(title: title, notebook: ""),
                  let document = try? core.readNote(id: created.id),
                  (try? core.saveNoteIfUnchanged(id: created.id, text: text, expected: document.text)) != nil
            else { return false }
            target = created.id
        }
        if let newTitle, (try? core.renameNote(id: target, title: newTitle)) == nil {
            // 原筆記不在這個資料夾時，沒有內容可寫，只剩標題就不另建筆記。
            return text != nil || (try? core.readNote(id: target)) == nil
        }
        return true
    }
}

/// 封裝全域 FFI 函式 `formatState(text:cursor:)`，避免在 `EditorController` 內被同名屬性遮蔽
private func queryFormatState(text: String, cursor: UInt32) -> FormatStateInfo {
    formatState(text: text, cursor: cursor)
}

/// 單一開啟分頁的編輯器控制器：負責載入／自動儲存、非同步語法上色、主題配色與字數統計
@MainActor
final class EditorController: ObservableObject {
    /// 同步期間只延後存檔；文字仍可編輯。
    static var isSyncLocked = false

    // MARK: - Published State

    @Published private(set) var text: String = "" {
        didSet {
            bodyStart = Int(bodyStartUtf16(text: text))
            firstHeadingTitle = nil
        }
    }
    private(set) var bodyStart = 0
    private var firstHeadingTitle: String?
    @Published private(set) var showsNoteProperties = false
    var shouldFocusNewNoteTitle = false
    @Published var pendingTitleDraft: String?
    weak var titleField: NSTextField?

    /// 結束標題欄的編輯並送出改名。點分頁不會移走焦點，標題欄移除前要先呼叫，否則修改會遺失。
    func commitTitleEditing() {
        guard let field = titleField, let editor = field.currentEditor() as? NSTextView else { return }
        if editor.hasMarkedText() { editor.unmarkText() }
        field.window?.makeFirstResponder(nil)
    }
    private var hiddenBodyStart: Int { showsNoteProperties ? 0 : bodyStart }
    @Published var selection: NSRange = NSRange(location: 0, length: 0) {
        didSet {
            guard !isSyncingSelectionFromTextView else { return }
            syncSelectionToTextView()
            scheduleSelectionStats()
            scheduleFormatState()
        }
    }

    @Published private(set) var formatState: FormatStateInfo = FormatStateInfo(
        bold: false,
        italic: false,
        strikethrough: false,
        inlineCode: false,
        heading: 0,
        list: nil,
        quote: false
    )

    @Published private(set) var lastSaved: Date?
    @Published private(set) var isLoading: Bool = false
    @Published private(set) var isLoaded: Bool = false
    @Published private(set) var loadError: String?
    @Published private(set) var isDirty: Bool = false
    @Published private(set) var isSaving: Bool = false
    @Published private(set) var diskConflict: DiskConflict?

    /// 有未儲存的修改，但磁碟上的筆記已被改過或刪除；由使用者選擇保留哪一份
    enum DiskConflict {
        case modified
        case deleted
    }

    @Published private(set) var themeID: String
    @Published private(set) var palette: EditorPalette
    @Published private(set) var codeBoxes: [CodeBoxRange] = []

    @Published private(set) var documentStats: WordStats = WordStats(total: 0, cjk: 0, words: 0, chars: 0)
    @Published private(set) var selectionStats: WordStats?
    @Published private(set) var displayedWordStats: WordStats = WordStats(total: 0, cjk: 0, words: 0, chars: 0)
    @Published private(set) var hasSelection: Bool = false

    // MARK: - Configuration & Dependencies

    static let defaultFontSize: CGFloat = 16
    static let minFontSize: CGFloat = 10
    static let maxFontSize: CGFloat = 32
    static let defaultLineSpacing: CGFloat = 1.6
    static let lineSpacingChoices: [CGFloat] = [1.0, 1.3, 1.6]
    static let defaultMaxLineWidth: Int = 80
    static let minMaxLineWidth: Int = 60
    static let maxMaxLineWidth: Int = 140
    static let maxLineWidthStep: Int = 10

    let noteID: String
    var editorFontFamily: String = "" {
        didSet {
            let trimmed = editorFontFamily.trimmingCharacters(in: .whitespacesAndNewlines)
            if editorFontFamily != trimmed {
                editorFontFamily = trimmed
                return
            }
            guard oldValue != editorFontFamily else { return }
            fontCache.removeAll()
            fontKeyByFont.removeAll()
            restoreBodyTypingAttributes()
            applyLineWidthConfigurationToTextView()
            if isLoaded {
                scheduleHighlight(delayNanoseconds: 0)
            }
        }
    }
    var baseFontSize: CGFloat = defaultFontSize {
        didSet {
            let clamped = Self.clampedFontSize(baseFontSize)
            if abs(baseFontSize - clamped) >= 0.01 {
                baseFontSize = clamped
                return
            }
            guard abs(oldValue - baseFontSize) >= 0.01 else { return }
            fontCache.removeAll()
            fontKeyByFont.removeAll()
            restoreBodyTypingAttributes()
            applyLineWidthConfigurationToTextView()
            if isLoaded {
                scheduleHighlight(delayNanoseconds: 0)
            }
        }
    }

    var lineSpacing: CGFloat = defaultLineSpacing {
        didSet {
            let normalized = Self.normalizedLineSpacing(lineSpacing)
            if abs(lineSpacing - normalized) >= 0.001 {
                lineSpacing = normalized
                return
            }
            guard abs(oldValue - lineSpacing) >= 0.001 else { return }
            restoreBodyTypingAttributes()
            applyParagraphStyleToExistingText()
            if isLoaded, textView?.hasMarkedText() == true {
                scheduleHighlight(delayNanoseconds: 0)
            }
        }
    }

    var limitLineWidth: Bool = true {
        didSet {
            guard oldValue != limitLineWidth else { return }
            applyLineWidthConfigurationToTextView()
        }
    }

    var maxLineWidth: Int = defaultMaxLineWidth {
        didSet {
            let clamped = Self.clampedMaxLineWidth(maxLineWidth)
            if maxLineWidth != clamped {
                maxLineWidth = clamped
                return
            }
            guard oldValue != maxLineWidth else { return }
            applyLineWidthConfigurationToTextView()
        }
    }

    var smartQuotes: Bool = false {
        didSet {
            guard oldValue != smartQuotes else { return }
            applyTextInputOptionsToTextView()
        }
    }

    var smartDashes: Bool = false {
        didSet {
            guard oldValue != smartDashes else { return }
            applyTextInputOptionsToTextView()
        }
    }

    var spellCheck: Bool = false {
        didSet {
            guard oldValue != spellCheck else { return }
            applyTextInputOptionsToTextView()
        }
    }

    private let core: NotepadCore
    private let isFolderAvailable: () -> Bool
    private let onError: ((Error) -> Void)?
    private let onSaved: ((NoteSummary) -> Void)?

    // MARK: - Attached AppKit Views

    private weak var textView: MarkdownNSTextView?
    private weak var scrollView: NSScrollView?
    private var savedScrollPosition: Double = 0
    private var scrollRestoreTask: Task<Void, Never>?

    var currentScrollPosition: Double {
        // 還原尚未完成時畫面仍在頂端，回報要還原的位置，免得把它存成 0
        if scrollRestoreTask == nil, let clipView = scrollView?.contentView {
            return Double(max(0, clipView.bounds.origin.y))
        }
        return savedScrollPosition
    }

    // MARK: - Async Tasks & Versioning

    private static let highlightDebounceNanoseconds: UInt64 = 50_000_000
    private static let defaultSaveDelaySeconds: Double = 1.0
    private static let minSaveDelaySeconds: Double = 0.5
    private static let maxSaveDelaySeconds: Double = 10.0
    private static let formatStateOffMainThresholdUTF16: Int = 4_096

    private var loadTask: Task<Void, Never>?
    private var diskReloadTask: Task<Void, Never>?
    private var highlightTask: Task<Void, Never>?
    private var saveDebounceTask: Task<Void, Never>?
    private var selectionStatsTask: Task<Void, Never>?
    private var formatStateTask: Task<Void, Never>?

    private var highlightGeneration: UInt64 = 0
    private var selectionStatsGeneration: UInt64 = 0
    private var formatStateGeneration: UInt64 = 0
    private var editVersion: UInt64 = 0
    private var lastSavedVersion: UInt64 = 0
    private let saveState = SaveState()
    private var inFlightSaveVersion: UInt64?
    @Published private(set) var isReconcilingSync = false
    private var needsLoadAfterNotebookChange = false
    @Published var isNotebookChangeLocked = false {
        didSet {
            guard oldValue != isNotebookChangeLocked else { return }
            if isNotebookChangeLocked {
                if textView?.hasMarkedText() == true { textView?.unmarkText() }
                diskReloadTask?.cancel()
            }
            textView?.isEditable = isLoaded && !isNotebookChangeLocked
            if !isNotebookChangeLocked, needsLoadAfterNotebookChange {
                needsLoadAfterNotebookChange = false
                loadIfNeeded()
            }
        }
    }

    private var isApplyingLoadedText: Bool = false
    private var isSyncingSelectionFromTextView: Bool = false
    private var pendingHighlightResult: (text: String, result: HighlightResult)?
    /// 最近一次上色結果；切回分頁時直接套用，不必等核心重新上色
    private var lastHighlight: (text: String, themeID: String, result: HighlightResult)?
    /// 目前文字檢視上已套用的上色狀態；下次只重設有變動的範圍，避免大檔每次打字都整篇重排
    private var appliedHighlight: AppliedHighlight?
    /// 自上次套用上色後，文字實際被改動的範圍（目前座標）與長度變化
    private var editedSinceHighlight: (range: NSRange, delta: Int)?
    private var storageEditToken: NotificationToken?
    private var cachedBoard: (text: String, board: KanbanBoard?)?

    private struct AppliedHighlight {
        let textView: ObjectIdentifier
        let length: Int
        let spans: [StyledSpan]
        let styleKey: String
    }
    private let registeredUndoManagers = NSHashTable<UndoManager>.weakObjects()

    private var resignActiveToken: NotificationToken?

    // MARK: - Font Cache

    private struct FontKey: Hashable {
        let sizeTenths: Int
        let monospace: Bool
        let bold: Bool
        let italic: Bool
    }

    private var fontCache: [FontKey: NSFont] = [:]
    private var fontKeyByFont: [NSFont: FontKey] = [:]

    // MARK: - Initialization

    init(
        noteID: String,
        core: NotepadCore,
        themeID: String,
        editorFontFamily: String? = nil,
        baseFontSize: CGFloat? = nil,
        lineSpacing: CGFloat? = nil,
        limitLineWidth: Bool? = nil,
        maxLineWidth: Int? = nil,
        smartQuotes: Bool? = nil,
        smartDashes: Bool? = nil,
        spellCheck: Bool? = nil,
        isFolderAvailable: @escaping () -> Bool = { true },
        onError: ((Error) -> Void)? = nil,
        onSaved: ((NoteSummary) -> Void)? = nil
    ) {
        self.noteID = noteID
        self.core = core
        self.themeID = themeID
        self.palette = editorColors(themeId: themeID)
        let rawFontFamily = editorFontFamily ?? UserDefaults.standard.string(forKey: "editorFontFamily") ?? ""
        self.editorFontFamily = rawFontFamily.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedFontSize: CGFloat
        if let baseFontSize {
            resolvedFontSize = Self.clampedFontSize(baseFontSize)
        } else if let stored = UserDefaults.standard.object(forKey: "editorFontSize") as? NSNumber {
            resolvedFontSize = Self.clampedFontSize(CGFloat(stored.doubleValue))
        } else {
            resolvedFontSize = Self.defaultFontSize
        }
        self.baseFontSize = resolvedFontSize
        if let lineSpacing {
            self.lineSpacing = Self.normalizedLineSpacing(lineSpacing)
        } else if let stored = UserDefaults.standard.object(forKey: "editorLineSpacing") as? NSNumber {
            self.lineSpacing = Self.normalizedLineSpacing(CGFloat(stored.doubleValue))
        } else {
            self.lineSpacing = Self.defaultLineSpacing
        }
        if let limitLineWidth {
            self.limitLineWidth = limitLineWidth
        } else {
            self.limitLineWidth = (UserDefaults.standard.object(forKey: "limitLineWidth") as? Bool) ?? true
        }
        if let maxLineWidth {
            self.maxLineWidth = Self.clampedMaxLineWidth(maxLineWidth)
        } else if let stored = UserDefaults.standard.object(forKey: "editorMaxLineWidth") as? NSNumber {
            self.maxLineWidth = Self.clampedMaxLineWidth(stored.intValue)
        } else {
            self.maxLineWidth = Self.defaultMaxLineWidth
        }
        self.smartQuotes = smartQuotes
            ?? (UserDefaults.standard.object(forKey: "editorSmartQuotes") as? Bool)
            ?? false
        self.smartDashes = smartDashes
            ?? (UserDefaults.standard.object(forKey: "editorSmartDashes") as? Bool)
            ?? false
        self.spellCheck = spellCheck
            ?? (UserDefaults.standard.object(forKey: "editorSpellCheck") as? Bool)
            ?? false
        self.isFolderAvailable = isFolderAvailable
        self.onError = onError
        self.onSaved = onSaved

        let token = NotificationCenter.default.addObserver(
            forName: NSApplication.willResignActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.flushSave()
            }
        }
        self.resignActiveToken = NotificationToken(token: token)
    }

    private static func clampedFontSize(_ value: CGFloat) -> CGFloat {
        min(max(value, minFontSize), maxFontSize)
    }

    private static func normalizedLineSpacing(_ value: CGFloat) -> CGFloat {
        guard value.isFinite, value > 0 else { return defaultLineSpacing }
        for choice in lineSpacingChoices where abs(value - choice) < 0.05 {
            return choice
        }
        return defaultLineSpacing
    }

    private static func clampedMaxLineWidth(_ value: Int) -> Int {
        let clamped = min(max(value, minMaxLineWidth), maxMaxLineWidth)
        let offset = clamped - minMaxLineWidth
        let stepped = ((offset + maxLineWidthStep / 2) / maxLineWidthStep) * maxLineWidthStep
        return min(max(minMaxLineWidth + stepped, minMaxLineWidth), maxMaxLineWidth)
    }

    // MARK: - View Attachment

    func attach(
        textView: MarkdownNSTextView,
        scrollView: NSScrollView,
        initialScrollPosition: Double
    ) {
        self.textView = textView
        self.scrollView = scrollView
        textView.onSelectCodeBoxLanguage = { [weak self] codeBox, token in
            self?.updateCodeBoxLanguage(for: codeBox, to: token)
        }
        textView.onImportImageFiles = { [weak self] urls, dropOffset in
            self?.insertImages(fromURLs: urls, at: dropOffset)
        }
        textView.onImportImageData = { [weak self] image, dropOffset in
            self?.insertImage(pngData: image.data, ext: image.ext, at: dropOffset)
        }
        if let storage = textView.textStorage {
            let token = NotificationCenter.default.addObserver(
                forName: NSTextStorage.didProcessEditingNotification,
                object: storage,
                queue: nil
            ) { [weak self] notification in
                guard let storage = notification.object as? NSTextStorage,
                      storage.editedMask.contains(.editedCharacters)
                else { return }
                let edited = storage.editedRange
                let delta = storage.changeInLength
                MainActor.assumeIsolated {
                    self?.recordStorageEdit(edited, delta: delta)
                }
            }
            storageEditToken = NotificationToken(token: token)
        }
        if savedScrollPosition == 0 && initialScrollPosition > 0 {
            savedScrollPosition = initialScrollPosition
        }

        applyPaletteToViews()
        restoreBodyTypingAttributes()
        applyLineWidthConfigurationToTextView()
        applyTextInputOptionsToTextView()

        if isLoaded {
            applyLoadedTextToTextView(resetUndo: true)
            restoreSelectionAndScroll()
            scheduleHighlight(delayNanoseconds: 0)
            scheduleFormatState(delayNanoseconds: 0)
        } else {
            textView.isEditable = false
            Task { @MainActor [weak self] in
                self?.loadIfNeeded()
            }
        }
    }

    @discardableResult
    func detach() -> Double {
        let scrollY = currentScrollPosition
        savedScrollPosition = scrollY
        scrollRestoreTask?.cancel()
        scrollRestoreTask = nil
        textView?.dismissLanguagePopover()
        textView?.onSelectCodeBoxLanguage = nil
        textView?.onImportImageFiles = nil
        textView?.onImportImageData = nil
        storageEditToken = nil
        appliedHighlight = nil
        editedSinceHighlight = nil
        textView = nil
        scrollView = nil
        Task { @MainActor in
            self.flushSave()
        }
        return scrollY
    }

    // MARK: - Loading

    func loadIfNeeded() {
        guard !isLoaded, loadTask == nil else { return }
        guard !isNotebookChangeLocked else {
            needsLoadAfterNotebookChange = true
            return
        }
        loadError = nil
        isLoading = true
        textView?.isEditable = false

        let id = noteID
        let coreRef = core

        loadTask = Task { [weak self] in
            do {
                let doc = try await Task.detached(priority: .userInitiated) {
                    try coreRef.readNote(id: id)
                }.value

                guard let self, !Task.isCancelled else { return }
                self.loadTask = nil
                self.text = doc.text
                self.saveState.queue.sync { self.saveState.diskText = doc.text }
                self.loadError = nil
                self.isLoaded = true
                self.isLoading = false
                self.editVersion = 0
                self.lastSavedVersion = 0
                self.inFlightSaveVersion = nil
                self.isDirty = false
                if doc.summary.modifiedUnix > 0 {
                    self.lastSaved = Date(timeIntervalSince1970: TimeInterval(doc.summary.modifiedUnix))
                }

                self.clearBoardUndoActions()
                self.applyLoadedTextToTextView(resetUndo: true)
                self.selection = self.clampedSelection()
                self.restoreSelectionAndScroll()
                self.scheduleHighlight(delayNanoseconds: 0)
                self.scheduleFormatState(delayNanoseconds: 0)
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.loadTask = nil
                self.isLoading = false
                self.loadError = Self.formatLoadError(error)
            }
        }
    }

    func reloadFromDiskIfClean() {
        guard isLoaded, !isDirty, !isSaving, loadTask == nil, !isNotebookChangeLocked else { return }
        let id = noteID
        let coreRef = core

        diskReloadTask?.cancel()
        diskReloadTask = Task { [weak self] in
            guard let doc = try? await Task.detached(priority: .utility, operation: {
                try coreRef.readNote(id: id)
            }).value else {
                return
            }
            if let self, self.textView?.hasMarkedText() == true {
                while self.textView?.hasMarkedText() == true && !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                if !Task.isCancelled { self.reloadFromDiskIfClean() }
                return
            }
            guard let self,
                  !Task.isCancelled,
                  self.isLoaded,
                  !self.isDirty,
                  !self.isSaving,
                  doc.text != self.text
            else {
                return
            }

            self.saveState.queue.sync { self.saveState.diskText = doc.text }
            self.applyReloadedDocument(doc)
        }
    }

    func reconcileAfterSync() async {
        if isReconcilingSync {
            while isReconcilingSync {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            return
        }
        guard isLoaded, !isNotebookChangeLocked else { return }
        isReconcilingSync = true
        defer { isReconcilingSync = false }
        let state = saveState
        let coreRef = core
        let id = noteID
        while true {
            guard !Task.isCancelled else { return }
            while isSaving {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            while textView?.hasMarkedText() == true {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            let version = editVersion
            let result: Result<(String, NoteDocument), Error> = await withCheckedContinuation { continuation in
                state.queue.async {
                    continuation.resume(returning: Result {
                        (state.diskText, try coreRef.readNote(id: id))
                    })
                }
            }
            guard isLoaded, !Self.isSyncLocked else { return }
            guard editVersion == version, !isSaving, textView?.hasMarkedText() != true else { continue }
            switch result {
            case .failure(let error):
                if isDirty { handleSaveError(error) }
                return
            case .success(let (expected, document)):
                if !isDirty {
                    if document.text != text {
                        state.queue.sync { state.diskText = document.text }
                        applyReloadedDocument(document)
                    }
                } else if document.text == expected {
                    isReconcilingSync = false
                    flushSave()
                } else {
                    let merged = mergeNoteText(base: expected, local: text, remote: document.text)
                    if merged.conflicted {
                        diskConflict = .modified
                        return
                    }
                    // 看板的復原會還原整篇舊文字，合併後再復原會蓋掉同步進來的內容。
                    clearBoardUndoActions()
                    if merged.text != text {
                        guard applyMergedText(merged.text) else { return }
                    }
                    state.queue.sync { state.diskText = document.text }
                    isReconcilingSync = false
                    flushSave()
                }
                return
            }
        }
    }

    private func applyMergedText(_ merged: String) -> Bool {
        let previousBodyStart = bodyStart
        guard let textView else {
            let oldSelection = selection
            replaceFullText(merged)
            selection = restoredSelection(oldSelection, previousBodyStart: previousBodyStart)
            return true
        }
        let oldSelection = textView.selectedRange()
        let oldScroll = scrollView?.contentView.bounds.origin
        let length = (textView.string as NSString).length
        let range = NSRange(location: 0, length: length)
        textView.breakUndoCoalescing()
        guard textView.applyUndoSafeEdit(
            in: range, replacement: merged, newSelection: oldSelection,
            replacingDocument: true, scrollToSelection: false
        ) else { return false }
        textView.breakUndoCoalescing()
        selection = restoredSelection(oldSelection, previousBodyStart: previousBodyStart)
        if let scrollView, let oldScroll {
            scrollView.contentView.scroll(to: oldScroll)
            scrollView.reflectScrolledClipView(scrollView.contentView)
        }
        return true
    }

    func reloadAfterNotebookChange() async {
        guard isLoaded else { return }
        let state = saveState
        let coreRef = core
        let id = noteID
        do {
            let document: NoteDocument = try await withCheckedThrowingContinuation { continuation in
                state.queue.async {
                    continuation.resume(with: Result {
                        let document = try coreRef.readNote(id: id)
                        state.diskText = document.text
                        return document
                    })
                }
            }
            guard isLoaded, document.text != text else { return }
            applyReloadedDocument(document)
        } catch {
            guard isLoaded else { return }
            isLoaded = false
            loadError = Self.formatLoadError(error)
        }
    }

    private func applyReloadedDocument(_ document: NoteDocument) {
        let previousSelection = selection
        let previousBodyStart = bodyStart
        pendingTitleDraft = nil
        text = document.text
        if document.summary.modifiedUnix > 0 {
            lastSaved = Date(timeIntervalSince1970: TimeInterval(document.summary.modifiedUnix))
        }
        clearBoardUndoActions()
        applyLoadedTextToTextView(resetUndo: true)

        selection = restoredSelection(previousSelection, previousBodyStart: previousBodyStart)
        scheduleHighlight(delayNanoseconds: 0)
        scheduleFormatState(delayNanoseconds: 0)
    }

    /// 清除看板等非 `NSTextView` 路徑註冊於視窗 `UndoManager` 的復原動作
    func clearBoardUndoActions() {
        for manager in registeredUndoManagers.allObjects {
            manager.removeAllActions(withTarget: self)
        }
        registeredUndoManagers.removeAllObjects()
    }

    private static func formatLoadError(_ error: Error) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "Note not found: \(message)"
            case .InvalidInput(let message):
                return "Couldn’t read the note: \(message)"
            case .Io(let message):
                return "Couldn’t read the file: \(message)"
            case .Unsupported(let message):
                return "Unsupported on this platform: \(message)"
            case .Sync(let message), .Auth(let message):
                return message
            default:
                return error.localizedDescription
            }
        }
        return error.localizedDescription
    }

    // MARK: - Theme

    func updateTheme(themeID newThemeID: String) {
        guard themeID != newThemeID else { return }
        themeID = newThemeID
        palette = editorColors(themeId: newThemeID)
        applyPaletteToViews()
        restoreBodyTypingAttributes()
        if isLoaded {
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    func updateLineWidthLimit(_ enabled: Bool) {
        limitLineWidth = enabled
    }

    // MARK: - Public Editing Hook (S2b / S2c)

    /// 套用來自核心 `applyFormat` 或看板操作等工具的文字修改（保留復原堆疊、排程字數統計與自動儲存）
    private func apply(
        _ edit: TextEdit, undoManager: UndoManager? = nil, actionName: String? = nil,
        replacingDocument: Bool = false
    ) {
        guard isLoaded, !isNotebookChangeLocked else { return }

        if let textView {
            let currentLength = (textView.string as NSString).length
            let start = min(Int(edit.start), currentLength)
            let end = max(start, min(Int(edit.end), currentLength))
            let replaceRange = NSRange(location: start, length: end - start)

            let selStart = Int(edit.selStart)
            let selEnd = max(selStart, Int(edit.selEnd))
            let newSelection = NSRange(location: selStart, length: selEnd - selStart)
            if replaceRange.length > 0 || !edit.newText.isEmpty {
                guard textView.applyUndoSafeEdit(
                    in: replaceRange, replacement: edit.newText, newSelection: newSelection,
                    replacingDocument: replacingDocument
                ) else { return }
            } else {
                let clamped = clampedSelection(newSelection)
                textView.setSelectedRange(clamped)
                textView.scrollRangeToVisible(clamped)
            }
            if let window = textView.window, window.firstResponder !== textView {
                window.makeFirstResponder(textView)
            }
            syncSelectionFromTextView(textView.selectedRange())
            scheduleFormatState(delayNanoseconds: 0)
            return
        }

        let previousText = text
        let nsText = previousText as NSString
        let currentLength = nsText.length
        let start = min(Int(edit.start), currentLength)
        guard replacingDocument || start >= hiddenBodyStart else { return }
        let end = max(start, min(Int(edit.end), currentLength))
        let replaceRange = NSRange(location: start, length: end - start)
        let updatedText = nsText.replacingCharacters(in: replaceRange, with: edit.newText)
        guard updatedText != previousText else { return }

        if let undoManager {
            registeredUndoManagers.add(undoManager)
            let updatedUTF16Length = UInt32(clamping: (updatedText as NSString).length)
            let undoEdit = TextEdit(
                start: 0,
                end: updatedUTF16Length,
                newText: previousText,
                selStart: 0,
                selEnd: 0
            )
            undoManager.registerUndo(withTarget: self) { [weak undoManager] target in
                MainActor.assumeIsolated {
                    target.apply(undoEdit, undoManager: undoManager, actionName: actionName, replacingDocument: true)
                }
            }
            if let actionName, !undoManager.isUndoing && !undoManager.isRedoing {
                undoManager.setActionName(actionName)
            }
        }

        text = updatedText
        editVersion &+= 1
        isDirty = true

        let newLength = (updatedText as NSString).length
        let selStart = min(Int(edit.selStart), newLength)
        let selEnd = max(selStart, min(Int(edit.selEnd), newLength))
        syncSelectionFromTextView(NSRange(location: selStart, length: selEnd - selStart))

        scheduleHighlight(delayNanoseconds: Self.highlightDebounceNanoseconds)
        scheduleDebouncedSave()
    }

    /// 以完整新內容取代文件（例如看板操作回傳整篇文字時），經由 `apply(_:)` 保留復原、dirty 狀態與自動儲存
    func replaceFullText(_ newText: String, undoManager: UndoManager? = nil, actionName: String? = nil) {
        guard isLoaded, newText != text else { return }
        let currentLength = UInt32(clamping: (text as NSString).length)
        let edit = TextEdit(
            start: 0,
            end: currentLength,
            newText: newText,
            selStart: 0,
            selEnd: 0
        )
        apply(edit, undoManager: undoManager, actionName: actionName, replacingDocument: true)
    }

    /// 執行格式工具列或快捷鍵指令並套用最小範圍替換
    func applyFormatCommand(_ command: FormatCommand) {
        guard isLoaded else { return }
        let sel = clampedSelection()
        let edit = applyFormat(
            text: text,
            selStart: UInt32(clamping: sel.location),
            selEnd: UInt32(clamping: sel.location + sel.length),
            command: command
        )
        let viewToRestore = textView?.hasFloatingFormatBar == true ? textView : nil
        apply(edit)
        viewToRestore?.showFloatingFormatBar()
    }

    /// 透過核心匯入本機圖片至 Vault 的 assets 目錄，並在目前選取位置插入 Markdown 圖片語法
    func insertImage(fromPath path: String) {
        insertImages(fromPaths: [path], at: nil)
    }

    /// 透過核心匯入一或多個本機圖片網址（貼上或拖放），並在插入點或拖放位置插入 `![](path)`
    func insertImages(fromURLs urls: [URL], at utf16Offset: Int? = nil) {
        let paths = urls.map(\.path)
        insertImages(fromPaths: paths, at: utf16Offset)
    }

    /// 透過核心匯入一或多個本機圖片路徑（背景執行），完成後插入對應的 Markdown 圖片語法
    func insertImages(fromPaths paths: [String], at utf16Offset: Int? = nil) {
        guard isLoaded, !Self.isSyncLocked, !isNotebookChangeLocked, !paths.isEmpty else { return }
        let id = noteID
        let coreRef = core
        let originalText = text
        let originalSelection = selection

        Task { [weak self] in
            do {
                let relativePaths = try await Task.detached(priority: .userInitiated) {
                    var results: [String] = []
                    results.reserveCapacity(paths.count)
                    for path in paths {
                        let url = URL(fileURLWithPath: path)
                        let image = ImportedImage(data: try Data(contentsOf: url), ext: url.pathExtension)
                        let relativePath = try image.store(core: coreRef, noteID: id)
                        results.append(relativePath)
                    }
                    return results
                }.value

                guard let self, !relativePaths.isEmpty else { return }
                try await self.finishImageImport(relativePaths, originalText: originalText,
                                                 originalSelection: originalSelection, at: utf16Offset)
            } catch {
                self?.onError?(error)
            }
        }
    }

    /// 透過核心將剪貼簿或拖放的圖片位元組寫入 Vault 的 assets 目錄，並插入 `![](path)`
    func insertImage(pngData: Data, ext: String = "png", at utf16Offset: Int? = nil) {
        guard isLoaded, !Self.isSyncLocked, !isNotebookChangeLocked, !pngData.isEmpty else { return }
        let id = noteID
        let coreRef = core
        let originalText = text
        let originalSelection = selection

        Task { [weak self] in
            do {
                let relativePath = try await Task.detached(priority: .userInitiated) {
                    try ImportedImage(data: pngData, ext: ext).store(core: coreRef, noteID: id)
                }.value

                guard let self else { return }
                try await self.finishImageImport([relativePath], originalText: originalText,
                                                 originalSelection: originalSelection, at: utf16Offset)
            } catch {
                self?.onError?(error)
            }
        }
    }

    private func finishImageImport(_ paths: [String], originalText: String,
                                   originalSelection: NSRange, at utf16Offset: Int?) async throws {
        while Self.isSyncLocked || isNotebookChangeLocked || isReconcilingSync || textView?.hasMarkedText() == true {
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        guard isLoaded else { return }
        let markdown = paths.map { ImportedImage.markdown(path: $0) }.joined(separator: "\n")
        if text.utf8.elementsEqual(originalText.utf8), selection == originalSelection {
            insertMarkdown(markdown, at: utf16Offset)
        } else {
            insertMarkdown("\n\n" + markdown + "\n", at: text.utf16.count)
        }
    }

    private func insertMarkdown(_ markdown: String, at utf16Offset: Int?) {
        let replaceRange: NSRange
        if let utf16Offset {
            let maxLength = (text as NSString).length
            let clamped = max(hiddenBodyStart, min(utf16Offset, maxLength))
            replaceRange = NSRange(location: clamped, length: 0)
        } else {
            replaceRange = clampedSelection()
        }

        let start = UInt32(clamping: replaceRange.location)
        let end = UInt32(clamping: replaceRange.location + replaceRange.length)
        let insertedLength = UInt32(clamping: (markdown as NSString).length)
        let cursorAfter = start + insertedLength
        let edit = TextEdit(
            start: start,
            end: end,
            newText: markdown,
            selStart: cursorAfter,
            selEnd: cursorAfter
        )
        textView?.breakUndoCoalescing()
        apply(edit)
    }

    /// 改寫指定程式碼區塊開頭圍欄行的語言標記（只替換語言 token，經由復原安全路徑）
    func updateCodeBoxLanguage(for codeBox: CodeBoxRange, to newLanguage: String) {
        guard isLoaded, !isNotebookChangeLocked, let textView else { return }
        let nsText = textView.string as NSString
        guard let edit = CodeFenceHelper.languageTokenEdit(
            for: codeBox,
            newLanguage: newLanguage,
            in: nsText
        ) else {
            if let window = textView.window, window.firstResponder !== textView {
                window.makeFirstResponder(textView)
            }
            return
        }

        let oldSelection = textView.selectedRange()
        let replacementLength = (edit.replacement as NSString).length
        let delta = replacementLength - edit.range.length
        let editEnd = NSMaxRange(edit.range)
        let oldSelEnd = NSMaxRange(oldSelection)

        let adjustedSelection: NSRange
        if oldSelEnd <= edit.range.location {
            adjustedSelection = oldSelection
        } else if oldSelection.location >= editEnd {
            adjustedSelection = NSRange(
                location: max(0, oldSelection.location + delta),
                length: oldSelection.length
            )
        } else {
            adjustedSelection = NSRange(location: edit.range.location + replacementLength, length: 0)
        }

        textView.breakUndoCoalescing()
        if textView.applyUndoSafeEdit(
            in: edit.range,
            replacement: edit.replacement,
            newSelection: adjustedSelection
        ) {
            scheduleHighlight(delayNanoseconds: 0)
        }

        if let window = textView.window, window.firstResponder !== textView {
            window.makeFirstResponder(textView)
        }
    }

    // MARK: - NSTextViewDelegate Callbacks

    func handleTextDidChange() {
        guard !isApplyingLoadedText, isLoaded, let textView else { return }
        let previousHiddenStart = textView.hiddenBodyStart
        text = textView.string
        textView.hiddenBodyStart = hiddenBodyStart
        if previousHiddenStart != hiddenBodyStart
            || (editedSinceHighlight?.range.location ?? Int.max) < previousHiddenStart {
            resetTextAttributes()
        }
        editVersion &+= 1
        isDirty = true
        textView.isCodeBoxesUpToDate = false

        let selection = textView.selectedRange()
        let bodyRange = textView.bodySelection(selection)
        if selection != bodyRange, !textView.hasMarkedText() {
            textView.setSelectedRange(bodyRange)
        }
        syncSelectionFromTextView(textView.selectedRange())
        scheduleHighlight(delayNanoseconds: Self.highlightDebounceNanoseconds)
        scheduleFormatState()
        scheduleDebouncedSave()
    }

    func handleSelectionDidChange() {
        guard let textView else { return }
        syncSelectionFromTextView(textView.selectedRange())
        if hiddenBodyStart > 0, selection.location == hiddenBodyStart, !textView.hasMarkedText() {
            restoreBodyTypingAttributes()
        }

        if !textView.hasMarkedText(),
           let pending = pendingHighlightResult,
           pending.text == textView.string
        {
            pendingHighlightResult = nil
            applyHighlightResult(pending.result, expectedText: pending.text)
        }
    }

    // MARK: - Saving

    private static func configuredSaveDebounceNanoseconds() -> UInt64 {
        let raw = (UserDefaults.standard.object(forKey: "autosaveDelay") as? NSNumber)?.doubleValue
            ?? defaultSaveDelaySeconds
        let clamped = raw.isFinite
            ? min(max(raw, minSaveDelaySeconds), maxSaveDelaySeconds)
            : defaultSaveDelaySeconds
        return UInt64((clamped * 1_000_000_000).rounded())
    }

    private func scheduleDebouncedSave() {
        saveDebounceTask?.cancel()
        let delay = Self.configuredSaveDebounceNanoseconds()
        saveDebounceTask = Task { [weak self] in
            do {
                try await Task.sleep(nanoseconds: delay)
            } catch {
                return
            }
            guard !Task.isCancelled else { return }
            self?.flushSave()
        }
    }

    /// 將未儲存修改排入背景寫檔。
    func flushSave() {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded, !Self.isSyncLocked, !isReconcilingSync, !isNotebookChangeLocked,
              editVersion != lastSavedVersion,
              inFlightSaveVersion == nil else { return }

        let snapshot = text
        let version = editVersion
        let id = noteID
        let coreRef = core
        let state = saveState
        inFlightSaveVersion = version
        isSaving = true
        state.queue.async { [weak self] in
            let result = Result {
                try state.save(core: coreRef, id: id, text: snapshot)
            }
            Task { @MainActor [weak self] in
                guard let self, self.inFlightSaveVersion == version else { return }
                self.inFlightSaveVersion = nil
                self.isSaving = false
                switch result {
                case .success(let document):
                    self.lastSavedVersion = version
                    self.isDirty = self.editVersion != version
                    self.lastSaved = Date()
                    self.diskConflict = nil
                    self.onSaved?(document.summary)
                    if self.isDirty { self.flushSave() }
                case .failure(let error):
                    self.handleSaveError(error)
                }
            }
        }
    }

    func flushSaveForNotebookChange() async -> Bool {
        assert(isNotebookChangeLocked)
        await loadTask?.value
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded, editVersion != lastSavedVersion else { return true }

        let snapshot = text
        let version = editVersion
        let state = saveState
        let coreRef = core
        let id = noteID
        inFlightSaveVersion = nil
        isSaving = true
        defer { isSaving = false }
        do {
            let document: NoteDocument = try await withCheckedThrowingContinuation { continuation in
                state.queue.async {
                    continuation.resume(with: Result {
                        try state.save(core: coreRef, id: id, text: snapshot)
                    })
                }
            }
            guard isLoaded else { return false }
            lastSavedVersion = version
            isDirty = false
            lastSaved = Date()
            diskConflict = nil
            onSaved?(document.summary)
            return true
        } catch {
            if isLoaded { handleSaveError(error) }
            return false
        }
    }

    func commitCompositionIfNeeded() {
        if textView?.hasMarkedText() == true { textView?.unmarkText() }
    }

    func unsavedDraft(title: String) -> UnsavedDraft? {
        commitCompositionIfNeeded()
        let hasText = isLoaded && editVersion != lastSavedVersion
        guard hasText || pendingTitleDraft != nil else { return nil }
        let state = saveState
        return UnsavedDraft(
            id: noteID, title: title, text: hasText ? text : nil,
            expected: state.queue.sync { state.diskText }, newTitle: pendingTitleDraft
        )
    }

    /// 關閉分頁、結束 App 或切換 Vault 前同步寫檔。
    @discardableResult
    func flushSaveSync() -> Bool {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        commitCompositionIfNeeded()
        guard isLoaded, editVersion != lastSavedVersion else { return true }
        guard !isNotebookChangeLocked, !Self.isSyncLocked, !isReconcilingSync else { return false }

        let snapshotVersion = editVersion
        do {
            let snapshotText = text
            let state = saveState
            let coreRef = core
            let id = noteID
            let document = try state.queue.sync {
                try state.save(core: coreRef, id: id, text: snapshotText)
            }
            lastSavedVersion = snapshotVersion
            inFlightSaveVersion = nil
            isSaving = false
            isDirty = false
            lastSaved = Date()
            diskConflict = nil
            onSaved?(document.summary)
            return true
        } catch {
            handleSaveError(error)
            return false
        }
    }

    private func handleSaveError(_ error: Error) {
        switch error {
        // FFI 以這則 I/O 訊息回報條件儲存衝突
        case CoreError.Io(let message) where message.hasPrefix("This note was modified elsewhere."):
            diskConflict = .modified
        // 整個資料夾不見時不算筆記被刪除，交給 onError 說明原因
        case CoreError.NotFound where isFolderAvailable():
            diskConflict = .deleted
        default:
            onError?(error)
        }
    }

    private func finishSave(_ document: NoteDocument) {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        lastSavedVersion = editVersion
        inFlightSaveVersion = nil
        isSaving = false
        isDirty = false
        lastSaved = Date()
        diskConflict = nil
        onSaved?(document.summary)
    }

    /// 以編輯器內容覆蓋磁碟上的版本；失敗時保留原本的合併基準與提示
    func overwriteDiskVersion() {
        guard isLoaded, diskConflict == .modified else { return }
        commitCompositionIfNeeded()
        let state = saveState
        let coreRef = core
        let id = noteID
        let snapshot = text
        do {
            let document = try state.queue.sync { () throws -> NoteDocument in
                let expected = try coreRef.readNote(id: id).text
                let document = try coreRef.saveNoteIfUnchanged(id: id, text: snapshot, expected: expected)
                state.diskText = document.text
                return document
            }
            finishSave(document)
        } catch {
            handleSaveError(error)
        }
    }

    /// 放棄未儲存的修改，改用磁碟上的版本；編輯模式下仍可復原
    func loadDiskVersion() {
        guard isLoaded, diskConflict == .modified else { return }
        commitCompositionIfNeeded()
        let state = saveState
        let coreRef = core
        let id = noteID
        do {
            let document = try state.queue.sync { try coreRef.readNote(id: id) }
            textView?.breakUndoCoalescing()
            guard applyMergedText(document.text) else { return }
            // 看板的復原動作記的是舊全文範圍，套到新內容會弄壞筆記
            clearBoardUndoActions()
            state.queue.sync { state.diskText = document.text }
            finishSave(document)
        } catch {
            handleSaveError(error)
        }
    }

    /// 取消尚未執行的排程（例如筆記被刪除時呼叫，避免將已刪除內容寫回磁碟）
    func cancelPendingSave() {
        loadTask?.cancel()
        loadTask = nil
        diskReloadTask?.cancel()
        diskReloadTask = nil
        needsLoadAfterNotebookChange = false
        highlightTask?.cancel()
        highlightTask = nil
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        selectionStatsTask?.cancel()
        selectionStatsTask = nil
        formatStateTask?.cancel()
        formatStateTask = nil
        isLoaded = false
        loadError = nil
        isDirty = false
        diskConflict = nil
        inFlightSaveVersion = nil
        clearBoardUndoActions()
    }

    // MARK: - Highlighting & Word Stats

    private func scheduleHighlight(delayNanoseconds: UInt64) {
        highlightTask?.cancel()
        highlightGeneration &+= 1
        let generation = highlightGeneration
        let targetText = text
        let targetThemeID = themeID

        highlightTask = Task { [weak self] in
            if delayNanoseconds > 0 {
                do {
                    try await Task.sleep(nanoseconds: delayNanoseconds)
                } catch {
                    return
                }
            }
            guard !Task.isCancelled else { return }

            let (result, stats) = await Task.detached(priority: .userInitiated) {
                let hl = highlight(text: targetText, themeId: targetThemeID)
                let st = wordStats(text: targetText)
                return (hl, st)
            }.value

            guard let self, !Task.isCancelled, generation == self.highlightGeneration else { return }
            self.lastHighlight = (targetText, targetThemeID, result)
            self.documentStats = stats
            if !self.hasSelection {
                self.displayedWordStats = stats
            } else {
                self.scheduleSelectionStats()
            }
            self.applyHighlightResult(result, expectedText: targetText)
        }
    }

    private func scheduleSelectionStats() {
        selectionStatsTask?.cancel()
        let currentSelection = selection
        let currentText = text
        let utf16Length = (currentText as NSString).length

        guard currentSelection.length > 0, utf16Length > 0 else {
            hasSelection = false
            selectionStats = nil
            displayedWordStats = documentStats
            return
        }

        let start = max(0, min(currentSelection.location, utf16Length))
        let end = max(start, min(currentSelection.location + currentSelection.length, utf16Length))
        guard end > start else {
            hasSelection = false
            selectionStats = nil
            displayedWordStats = documentStats
            return
        }

        selectionStatsGeneration &+= 1
        let generation = selectionStatsGeneration
        let startU32 = UInt32(clamping: start)
        let endU32 = UInt32(clamping: end)

        selectionStatsTask = Task { [weak self] in
            let stats = await Task.detached(priority: .userInitiated) {
                wordStatsRange(text: currentText, start: startU32, end: endU32)
            }.value

            guard let self, !Task.isCancelled, generation == self.selectionStatsGeneration else { return }
            self.hasSelection = true
            self.selectionStats = stats
            self.displayedWordStats = stats
        }
    }

    private func scheduleFormatState(delayNanoseconds: UInt64 = 30_000_000) {
        formatStateTask?.cancel()
        guard isLoaded else { return }

        formatStateGeneration &+= 1
        let generation = formatStateGeneration
        let snapshotText = text
        let utf16Length = (snapshotText as NSString).length
        let cursorOffset = max(0, min(selection.location, utf16Length))
        let cursor = UInt32(clamping: cursorOffset)
        let computeOffMain = utf16Length >= Self.formatStateOffMainThresholdUTF16

        if delayNanoseconds == 0 && !computeOffMain {
            let nextState = queryFormatState(text: snapshotText, cursor: cursor)
            if formatState != nextState {
                formatState = nextState
            }
            return
        }

        formatStateTask = Task { [weak self] in
            if delayNanoseconds > 0 {
                do {
                    try await Task.sleep(nanoseconds: delayNanoseconds)
                } catch {
                    return
                }
            }
            guard !Task.isCancelled else { return }

            let nextState: FormatStateInfo
            if computeOffMain {
                nextState = await Task.detached(priority: .userInitiated) {
                    queryFormatState(text: snapshotText, cursor: cursor)
                }.value
            } else {
                nextState = queryFormatState(text: snapshotText, cursor: cursor)
            }

            guard let self, !Task.isCancelled, generation == self.formatStateGeneration else { return }
            if self.formatState != nextState {
                self.formatState = nextState
            }
        }
    }

    private func clampedSelection(_ range: NSRange? = nil) -> NSRange {
        let range = range ?? selection
        let length = (text as NSString).length
        let location = min(range.location, length)
        let end = location + min(range.length, length - location)
        let loc = max(hiddenBodyStart, location)
        let len = max(0, end - loc)
        return NSRange(location: loc, length: len)
    }

    private func restoredSelection(_ previous: NSRange, previousBodyStart: Int) -> NSRange {
        guard previousBodyStart > 0, bodyStart > 0, previous.location >= previousBodyStart else {
            return clampedSelection(previous)
        }
        return clampedSelection(NSRange(
            location: previous.location - previousBodyStart + bodyStart,
            length: previous.length
        ))
    }

    private func applyHighlightResult(_ result: HighlightResult, expectedText: String) {
        codeBoxes = result.codeBoxes

        guard let textView, let textStorage = textView.textStorage else { return }
        guard textView.string == expectedText else { return }

        // 輸入法組字中避免覆寫屬性導致組字底線或選字狀態異常
        if textView.hasMarkedText() {
            pendingHighlightResult = (expectedText, result)
            return
        }
        pendingHighlightResult = nil

        let totalLength = textStorage.length
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let baseForeground = NSColor(hex: palette.foreground) ?? .textColor
        let baseParagraphStyle = makeBaseParagraphStyle()
        let baseAttributes: [NSAttributedString.Key: Any] = [
            .font: baseFont,
            .foregroundColor: baseForeground,
            .paragraphStyle: baseParagraphStyle,
        ]

        let styleKey = "\(editorFontFamily)|\(baseFontSize)|\(lineSpacing)|\(palette.foreground)"
        let region = highlightDirtyRange(
            textView: textView,
            spans: result.spans,
            styleKey: styleKey,
            totalLength: totalLength
        )
        editedSinceHighlight = nil
        appliedHighlight = AppliedHighlight(
            textView: ObjectIdentifier(textView),
            length: totalLength,
            spans: result.spans,
            styleKey: styleKey
        )

        if region.length > 0 {
            let regionEnd = NSMaxRange(region)
            let codeBoxBounds = Set(result.codeBoxes.map { RangeKey(start: $0.start, end: $0.end) })

            textStorage.beginEditing()
            textStorage.setAttributes(baseAttributes, range: region)

            for span in result.spans {
                let start = max(Int(span.start), region.location)
                let end = min(Int(span.end), regionEnd)
                guard end > start else { continue }
                let range = NSRange(location: start, length: end - start)

                var attrs: [NSAttributedString.Key: Any] = [:]
                if let hex = span.color, let color = NSColor(hex: hex) {
                    attrs[.foregroundColor] = color
                }

                // 圍欄程式碼區塊已由 CodeBoxRenderer 繪製圓角底色，略過文字背景屬性以免遮蓋選取反白
                let isFencedCodeBoxSpan: Bool
                switch span.kind {
                case .codeBlock, .mermaidBlock:
                    isFencedCodeBoxSpan = codeBoxBounds.contains(RangeKey(start: span.start, end: span.end))
                default:
                    isFencedCodeBoxSpan = false
                }

                if !isFencedCodeBoxSpan,
                   let bgHex = span.background,
                   let bgColor = NSColor(hex: bgHex)
                {
                    attrs[.backgroundColor] = bgColor
                }

                if span.underline {
                    attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
                }
                if span.strikethrough {
                    attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
                }

                if !attrs.isEmpty {
                    textStorage.addAttributes(attrs, range: range)
                }

                let hasFontChange = span.bold
                    || span.italic
                    || span.monospace
                    || abs(span.fontScale - 1.0) >= 0.001

                if hasFontChange {
                    applyMergedFont(
                        to: textStorage,
                        in: range,
                        addMonospace: span.monospace,
                        addBold: span.bold,
                        addItalic: span.italic,
                        fontScale: span.fontScale
                    )
                }
            }

            collapseFrontMatter(in: textStorage, within: region)
            textStorage.endEditing()
        }

        textView.defaultParagraphStyle = baseParagraphStyle
        textView.typingAttributes = baseAttributes
        textView.updateCodeBoxes(result.codeBoxes, isUpToDate: true)
        if textView.hasFloatingFormatBar { textView.showFloatingFormatBar() }
    }

    /// 把一次文字改動併入「上次上色後被改動的範圍」
    private func recordStorageEdit(_ edited: NSRange, delta: Int) {
        guard let previous = editedSinceHighlight else {
            editedSinceHighlight = (edited, delta)
            return
        }
        let editedEnd = NSMaxRange(edited)
        let preEditEnd = editedEnd - delta
        func map(_ position: Int) -> Int {
            if position <= edited.location { return position }
            return position >= preEditEnd ? position + delta : editedEnd
        }
        let low = min(map(previous.range.location), edited.location)
        let high = max(map(NSMaxRange(previous.range)), editedEnd)
        editedSinceHighlight = (NSRange(location: low, length: high - low), previous.delta + delta)
    }

    /// 回傳需要重設屬性的範圍：被改動的文字，加上上色結果有變的區段；沒有可比對的狀態時回傳整篇
    private func highlightDirtyRange(
        textView: NSTextView,
        spans: [StyledSpan],
        styleKey: String,
        totalLength: Int
    ) -> NSRange {
        let full = NSRange(location: 0, length: totalLength)
        guard let old = appliedHighlight,
              old.textView == ObjectIdentifier(textView),
              old.styleKey == styleKey
        else {
            return full
        }

        var low = Int.max
        var high = Int.min
        func include(_ start: Int, _ end: Int) {
            low = min(low, start)
            high = max(high, end)
        }

        // 沒有改動時視為在開頭有一段空的改動，舊區段座標不變
        let edit = editedSinceHighlight ?? (NSRange(location: 0, length: 0), 0)
        guard totalLength - old.length == edit.delta else { return full }
        let prefix = edit.range.location
        let newEditEnd = NSMaxRange(edit.range)
        let oldEditEnd = newEditEnd - edit.delta
        if editedSinceHighlight != nil {
            include(prefix, newEditEnd)
        }

        // 舊區段換算成新座標；跨越改動範圍的區段一律重設
        var mappedOld = Set<StyledSpan>()
        for span in old.spans {
            let start = Int(span.start)
            let end = Int(span.end)
            if end <= prefix {
                mappedOld.insert(span)
            } else if start >= oldEditEnd {
                var shifted = span
                shifted.start = UInt32(start + edit.delta)
                shifted.end = UInt32(end + edit.delta)
                mappedOld.insert(shifted)
            } else {
                include(min(start, prefix), end >= oldEditEnd ? end + edit.delta : newEditEnd)
            }
        }
        let newSpans = Set(spans)
        for span in spans where !mappedOld.contains(span) {
            include(Int(span.start), Int(span.end))
        }
        for span in mappedOld where !newSpans.contains(span) {
            include(Int(span.start), Int(span.end))
        }

        guard high > low else { return NSRange(location: 0, length: 0) }
        low = max(0, low)
        high = min(totalLength, high)
        return NSRange(location: low, length: max(0, high - low))
    }

    private struct RangeKey: Hashable {
        let start: UInt32
        let end: UInt32
    }

    private func applyMergedFont(
        to textStorage: NSTextStorage,
        in range: NSRange,
        addMonospace: Bool,
        addBold: Bool,
        addItalic: Bool,
        fontScale: Float
    ) {
        let hasCustomScale = abs(fontScale - 1.0) >= 0.001
        let scaledSize = baseFontSize * CGFloat(fontScale)

        var updates: [(NSRange, NSFont)] = []
        textStorage.enumerateAttribute(.font, in: range, options: []) { value, subrange, _ in
            let existingFont = value as? NSFont
            let existingKey = existingFont.flatMap { fontKeyByFont[$0] }
            let currentSize = existingFont?.pointSize ?? baseFontSize
            let targetSize = hasCustomScale ? scaledSize : currentSize
            let targetMonospace = (existingKey?.monospace ?? false) || addMonospace
            let targetBold = (existingKey?.bold ?? false) || addBold
            let targetItalic = (existingKey?.italic ?? false) || addItalic

            let merged = resolvedFont(
                size: targetSize,
                monospace: targetMonospace,
                bold: targetBold,
                italic: targetItalic
            )
            updates.append((subrange, merged))
        }
        for (subrange, font) in updates {
            textStorage.addAttribute(.font, value: font, range: subrange)
        }
    }

    private func resolvedFont(
        size: CGFloat,
        monospace: Bool,
        bold: Bool,
        italic: Bool
    ) -> NSFont {
        let key = FontKey(
            sizeTenths: max(60, Int((size * 10).rounded())),
            monospace: monospace,
            bold: bold,
            italic: italic
        )
        if let cached = fontCache[key] {
            return cached
        }

        let finalFont: NSFont
        if !monospace && !editorFontFamily.isEmpty {
            var traits: NSFontTraitMask = []
            if bold { traits.insert(.boldFontMask) }
            if italic { traits.insert(.italicFontMask) }
            let weight = bold ? 9 : 5
            if let custom = NSFontManager.shared.font(
                withFamily: editorFontFamily,
                traits: traits,
                weight: weight,
                size: size
            ) {
                finalFont = custom
            } else {
                let fallback = NSFont.systemFont(ofSize: size, weight: bold ? .bold : .regular)
                finalFont = italic
                    ? NSFontManager.shared.convert(fallback, toHaveTrait: .italicFontMask)
                    : fallback
            }
        } else {
            let weight: NSFont.Weight = bold ? .bold : .regular
            let base: NSFont = monospace
                ? NSFont.monospacedSystemFont(ofSize: size, weight: weight)
                : NSFont.systemFont(ofSize: size, weight: weight)
            finalFont = italic
                ? NSFontManager.shared.convert(base, toHaveTrait: .italicFontMask)
                : base
        }

        fontCache[key] = finalFont
        fontKeyByFont[finalFont] = key
        return finalFont
    }

    private func makeBaseParagraphStyle() -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 3
        style.lineHeightMultiple = lineSpacing
        return style
    }

    // MARK: - View Synchronization Helpers

    func toggleNoteProperties() {
        guard bodyStart > 0 else { return }
        commitCompositionIfNeeded()
        showsNoteProperties.toggle()
        textView?.hiddenBodyStart = hiddenBodyStart
        resetTextAttributes()
        selection = clampedSelection()
        if let cached = lastHighlight, cached.text == text, cached.themeID == themeID {
            applyHighlightResult(cached.result, expectedText: text)
        } else {
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    func titleIsFirstHeading(_ title: String) -> Bool {
        if firstHeadingTitle == nil {
            firstHeadingTitle = noteOutline(markdown: text).first?.title ?? ""
        }
        return !title.isEmpty && firstHeadingTitle == title
    }

    func titleColumnInset(for width: CGFloat) -> CGFloat {
        let font = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let padding = textView?.textContainer?.lineFragmentPadding ?? 5
        return MarkdownNSTextView.horizontalTextContainerInset(
            availableWidth: width, limitLineWidth: limitLineWidth,
            maxLineWidthChars: maxLineWidth, font: font, lineFragmentPadding: padding
        ) + padding
    }

    private func collapseFrontMatter(in storage: NSTextStorage, within region: NSRange) {
        let hidden = NSRange(location: 0, length: min(hiddenBodyStart, storage.length))
        let range = NSIntersectionRange(hidden, region)
        guard range.length > 0 else { return }
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = 0.5
        style.maximumLineHeight = 0.5
        storage.setAttributes([
            .foregroundColor: NSColor.clear,
            .font: NSFont.systemFont(ofSize: 0.5),
            .paragraphStyle: style,
        ], range: range)
    }

    private func resetTextAttributes() {
        appliedHighlight = nil
        editedSinceHighlight = nil
        guard let textView, !textView.hasMarkedText(), let storage = textView.textStorage else { return }
        restoreBodyTypingAttributes()
        guard storage.length > 0 else { return }
        let full = NSRange(location: 0, length: storage.length)
        storage.beginEditing()
        storage.setAttributes(textView.typingAttributes, range: full)
        collapseFrontMatter(in: storage, within: full)
        storage.endEditing()
    }

    private func applyLoadedTextToTextView(resetUndo: Bool) {
        guard let textView else { return }
        textView.dismissFloatingFormatBar()
        isApplyingLoadedText = true
        textView.hiddenBodyStart = 0
        textView.string = text
        textView.hiddenBodyStart = hiddenBodyStart
        isApplyingLoadedText = false
        textView.isEditable = !isNotebookChangeLocked
        textView.updateCodeBoxes([], isUpToDate: false)
        if resetUndo {
            textView.undoManager?.removeAllActions()
        }
        appliedHighlight = nil
        editedSinceHighlight = nil
        restoreBodyTypingAttributes()
        if let cached = lastHighlight, cached.text == text, cached.themeID == themeID {
            applyHighlightResult(cached.result, expectedText: text)
        } else {
            resetTextAttributes()
        }
    }

    /// 目前文字解析成的看板；同一份文字只解析一次（SwiftUI 每次重繪都會讀取）
    var kanbanBoard: KanbanBoard? {
        if let cachedBoard, cachedBoard.text == text {
            return cachedBoard.board
        }
        let board = kanbanParse(text: text)
        cachedBoard = (text, board)
        return board
    }

    private func applyPaletteToViews() {
        let background = NSColor(hex: palette.background) ?? .textBackgroundColor
        let foreground = NSColor(hex: palette.foreground) ?? .textColor
        let cursor = NSColor(hex: palette.cursor) ?? foreground
        let selectionColor = NSColor(hex: palette.selection) ?? .selectedTextBackgroundColor

        scrollView?.backgroundColor = background

        if let textView {
            // 設定 textColor 會覆寫整篇的前景色，下次上色必須整篇重設
            appliedHighlight = nil
            textView.editorBackgroundColor = background
            textView.badgeForegroundColor = foreground
            textView.textColor = foreground
            textView.insertionPointColor = cursor
            var selectionAttributes: [NSAttributedString.Key: Any] = [.backgroundColor: selectionColor]
            if themeID == "default-light" || themeID == "default-dark" {
                selectionAttributes[.foregroundColor] = foreground
            }
            textView.selectedTextAttributes = selectionAttributes
            if let storage = textView.textStorage, !textView.hasMarkedText() {
                collapseFrontMatter(in: storage, within: NSRange(location: 0, length: storage.length))
            }
            textView.needsDisplay = true
        }
    }

    func restoreBodyTypingAttributes() {
        guard let textView else { return }
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let foreground = NSColor(hex: palette.foreground) ?? .textColor
        let paragraphStyle = makeBaseParagraphStyle()
        textView.defaultParagraphStyle = paragraphStyle
        textView.typingAttributes = [
            .font: baseFont,
            .foregroundColor: foreground,
            .paragraphStyle: paragraphStyle,
        ]
    }

    private func applyParagraphStyleToExistingText() {
        guard let textView, let textStorage = textView.textStorage else { return }
        let style = makeBaseParagraphStyle()
        textView.defaultParagraphStyle = style
        if !textView.hasMarkedText(), textStorage.length > 0 {
            let fullRange = NSRange(location: 0, length: textStorage.length)
            textStorage.beginEditing()
            textStorage.addAttribute(.paragraphStyle, value: style, range: fullRange)
            collapseFrontMatter(in: textStorage, within: fullRange)
            textStorage.endEditing()
        }
        if !codeBoxes.isEmpty {
            textView.updateCodeBoxes(codeBoxes, isUpToDate: textView.isCodeBoxesUpToDate)
        }
    }

    private func applyLineWidthConfigurationToTextView() {
        guard let textView else { return }
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        textView.updateLineWidthConfiguration(
            limitLineWidth: limitLineWidth,
            maxLineWidthChars: maxLineWidth,
            referenceFont: baseFont
        )
    }

    private func applyTextInputOptionsToTextView() {
        guard let textView else { return }
        textView.isAutomaticQuoteSubstitutionEnabled = smartQuotes
        textView.isAutomaticDashSubstitutionEnabled = smartDashes
        textView.isContinuousSpellCheckingEnabled = spellCheck
    }

    private func syncSelectionFromTextView(_ rawRange: NSRange) {
        let clamped = clampedSelection(rawRange)

        if selection != clamped {
            isSyncingSelectionFromTextView = true
            selection = clamped
            isSyncingSelectionFromTextView = false
            scheduleSelectionStats()
            scheduleFormatState()
        }
    }

    private func syncSelectionToTextView() {
        guard let textView else { return }
        let clamped = clampedSelection()
        if textView.selectedRange() != clamped {
            textView.setSelectedRange(clamped)
        }
    }

    /// 游標移到指定位置，並把該行捲到畫面上方；文字變短時取最後位置
    func reveal(utf16Offset: Int) {
        guard isLoaded, let textView else { return }
        commitCompositionIfNeeded()
        scrollRestoreTask?.cancel()
        scrollRestoreTask = nil
        let location = max(hiddenBodyStart, min(utf16Offset, (textView.string as NSString).length))
        selection = NSRange(location: location, length: 0)
        textView.window?.makeFirstResponder(textView)
        // 先排好整篇，估計的高度才不會讓位置偏掉
        if let layoutManager = textView.textLayoutManager,
           let contentManager = layoutManager.textContentManager {
            layoutManager.ensureLayout(for: contentManager.documentRange)
            textView.sizeToFit()
        }
        guard let rect = textView.caretRect(atUTF16Offset: location) else {
            textView.scrollRangeToVisible(selection)
            return
        }
        textView.scroll(NSPoint(x: 0, y: max(0, rect.minY - 12)))
    }

    private func restoreSelectionAndScroll() {
        syncSelectionToTextView()
        scrollRestoreTask?.cancel()
        scrollRestoreTask = nil
        guard let scrollView, savedScrollPosition > 0 else { return }
        let targetY = CGFloat(savedScrollPosition)
        scrollRestoreTask = Task { @MainActor [weak self, weak scrollView] in
            // 等 SwiftUI 給出可視寬度、文字依視窗換行後再捲動，否則位置會依未換行的版面計算（最多約 0.3 秒）
            for _ in 0..<20 {
                guard let scrollView, scrollView.contentSize.width <= 0 else { break }
                try? await Task.sleep(nanoseconds: 16_000_000)
            }
            // 期間若已切換筆記或卸載，不要把舊位置套到別的畫面
            guard !Task.isCancelled, let self, let scrollView, self.scrollView === scrollView else { return }
            self.scrollRestoreTask = nil
            // TextKit 2 只排版可視範圍；先排完整份，文件高度才夠捲到目標位置
            if let textView = self.textView,
               let layoutManager = textView.textLayoutManager,
               let contentManager = layoutManager.textContentManager {
                layoutManager.ensureLayout(for: contentManager.documentRange)
                textView.sizeToFit()
            }
            scrollView.contentView.scroll(to: NSPoint(x: 0, y: targetY))
            scrollView.reflectScrolledClipView(scrollView.contentView)
        }
    }
}
