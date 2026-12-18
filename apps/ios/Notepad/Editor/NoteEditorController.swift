import Combine
import Foundation
import UIKit

private final class SaveState: @unchecked Sendable {
    let queue = DispatchQueue(label: "notepad.ios.editor.save", qos: .utility)
    var diskText = ""
    var lastWrittenVersion: UInt64 = 0
    var lastWrittenSummary: NoteSummary?
    /// 發生衝突時磁碟上的版本；「保留我的版本」只在磁碟仍是這個版本時覆寫
    var conflictDiskText: String?
}

private struct RecoveryDraft: Codable {
    let noteID: String
    let title: String
    let notebook: String
    let base: String
    let text: String
}

/// 單一筆記的 iOS 編輯器控制器：負責背景載入、防抖自動儲存、衝突解決、非同步語法上色與格式套用
@MainActor
final class NoteEditorController: ObservableObject {
    /// 同步期間只延後存檔；文字仍可編輯。
    static var isSyncLocked = false

    nonisolated private static var recoveryDirectory: URL {
        URL.applicationSupportDirectory.appendingPathComponent("DeferredNoteDrafts", isDirectory: true)
    }

    nonisolated private static func recoveryURL(for noteID: String) -> URL {
        let name = noteID.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? noteID
        return recoveryDirectory.appendingPathComponent(name).appendingPathExtension("json")
    }

    func writeRecoveryDraft() throws {
        commitMarkedTextIfNeeded()
        guard isLoaded, isDirty else { return }
        let base = saveState.queue.sync { saveState.diskText }
        let draft = RecoveryDraft(
            noteID: noteID,
            title: summary?.title ?? "Note",
            notebook: summary?.notebook ?? "",
            base: base,
            text: text
        )
        try FileManager.default.createDirectory(at: Self.recoveryDirectory, withIntermediateDirectories: true)
        try JSONEncoder().encode(draft).write(to: Self.recoveryURL(for: noteID), options: .atomic)
    }

    private func clearRecoveryDraft() {
        guard !isDirty else { return }
        try? FileManager.default.removeItem(at: Self.recoveryURL(for: noteID))
    }

    nonisolated static func recoverDrafts(core: NotepadCore) throws {
        let directory = recoveryDirectory
        guard FileManager.default.fileExists(atPath: directory.path) else { return }
        var firstError: Error?
        for url in try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) {
            guard url.pathExtension == "json" else { continue }
            do {
                let draft = try JSONDecoder().decode(RecoveryDraft.self, from: Data(contentsOf: url))
                let remote: String?
                do {
                    remote = try core.readNote(id: draft.noteID).text
                } catch CoreError.NotFound(_) {
                    remote = nil
                }
                if let remote {
                    if remote != draft.text {
                        let merged = mergeNoteText(base: draft.base, local: draft.text, remote: remote)
                        if merged.conflicted {
                            try preserveRecoveredDraft(draft, core: core)
                        } else {
                            _ = try core.saveNoteIfUnchanged(id: draft.noteID, text: merged.text, expected: remote)
                        }
                    }
                } else {
                    try preserveRecoveredDraft(draft, core: core)
                }
                try FileManager.default.removeItem(at: url)
            } catch {
                if firstError == nil { firstError = error }
            }
        }
        if let firstError { throw firstError }
    }

    nonisolated private static func preserveRecoveredDraft(_ draft: RecoveryDraft, core: NotepadCore) throws {
        let title = "\(draft.title) (Unsaved Edits)"
        let copy: NoteSummary
        do {
            copy = try core.createNote(title: title, notebook: draft.notebook)
        } catch {
            guard !draft.notebook.isEmpty else { throw error }
            copy = try core.createNote(title: title, notebook: "")
        }
        _ = try core.saveNote(id: copy.id, text: draft.text)
        _ = try core.renameNote(id: copy.id, title: title)
    }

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
    private var hiddenBodyStart: Int { showsNoteProperties ? 0 : bodyStart }
    @Published private(set) var summary: NoteSummary? {
        didSet {
            if let draft = pendingTitleDraft, draft.originalTitle != summary?.title {
                pendingTitleDraft = nil
            }
        }
    }
    @Published private(set) var isLoading: Bool = false
    @Published private(set) var isLoaded: Bool = false
    @Published private(set) var loadError: String?
    @Published private(set) var isDirty: Bool = false
    @Published private(set) var isSaving: Bool = false
    @Published private(set) var stats: WordStats = WordStats(total: 0, cjk: 0, words: 0, chars: 0)
    @Published var hasSaveConflict: Bool = false

    struct TitleDraft: Equatable, Sendable {
        let title: String
        let originalTitle: String
    }

    @Published var pendingTitleDraft: TitleDraft?

    // MARK: - Configuration

    static let defaultFontSize: CGFloat = 17
    private static let minFontSize: CGFloat = 10
    private static let maxFontSize: CGFloat = 32
    private static let highlightDebounceNanoseconds: UInt64 = 150_000_000
    private static let saveDebounceNanoseconds: UInt64 = 1_000_000_000

    let noteID: String

    private var core: NotepadCore?
    private var themeID: String = "default"
    private var palette: EditorPalette
    private var baseFontSize: CGFloat = defaultFontSize
    private var onSaved: ((NoteSummary) -> Void)?
    private var onError: ((Error) -> Void)?

    // MARK: - Attached View

    private weak var textView: UITextView?
    private var selection: NSRange = NSRange(location: 0, length: 0)
    private var pendingBodyFocus = false

    // MARK: - Async Tasks & Versioning

    private var loadTask: Task<Void, Never>?
    private var highlightTask: Task<Void, Never>?
    private var saveDebounceTask: Task<Void, Never>?
    private var activeMutation: Task<Void, Never>?

    private var highlightGeneration: UInt64 = 0
    private var reloadGeneration: UInt64 = 0
    private var editVersion: UInt64 = 0
    private var lastSavedVersion: UInt64 = 0
    private var inFlightSaveVersion: UInt64?
    private var asyncSaveCount: Int = 0
    @Published private var editLockCount: Int = 0
    private let saveState = SaveState()

    private(set) var isApplyingProgrammaticText: Bool = false
    private var isApplyingHighlight: Bool = false
    @Published private var isResolvingConflict: Bool = false
    @Published private(set) var isReconcilingSync: Bool = false
    private var pendingHighlightResult: (text: String, result: HighlightResult)?
    private var lastHighlight: (text: String, themeID: String, result: HighlightResult)?

    /// 衝突載入或與磁碟協調的外部變更期間鎖定編輯，避免新輸入以過期基準覆寫磁碟
    var isEditingLocked: Bool {
        editLockCount > 0 || isResolvingConflict
    }

    // MARK: - Font Cache

    private struct FontKey: Hashable {
        let sizeTenths: Int
        let monospace: Bool
        let bold: Bool
        let italic: Bool
    }

    private var fontCache: [FontKey: UIFont] = [:]
    private var fontKeyByFont: [UIFont: FontKey] = [:]

    // MARK: - Initialization

    init(noteID: String) {
        self.noteID = noteID
        self.palette = editorColors(themeId: "default")
    }

    func configure(
        core: NotepadCore,
        themeID: String,
        fontSize: Double,
        onSaved: @escaping (NoteSummary) -> Void,
        onError: @escaping (Error) -> Void
    ) {
        self.onSaved = onSaved
        self.onError = onError

        if self.core !== core {
            self.core = core
        }
        updateTheme(themeID: themeID)
        updateFontSize(CGFloat(fontSize))
        loadIfNeeded()
    }

    // MARK: - View Attachment

    func attach(textView: UITextView) {
        self.textView = textView
        (textView as? ReadingTextView)?.editor = self
        applyPaletteToTextView()
        applyTypingAttributes()

        if isLoaded {
            applyLoadedTextToTextView(resetUndo: false)
            restoreSelectionToTextView()
            applyPendingBodyFocus()
            if lastHighlight?.text != text || lastHighlight?.themeID != themeID {
                scheduleHighlight(delayNanoseconds: 0)
            }
        } else {
            textView.isEditable = false
        }
    }

    func detach(textView: UITextView) {
        guard self.textView === textView else { return }
        pendingBodyFocus = false
        selection = clampedRange(textView.selectedRange, in: textView.text ?? "")
        (textView as? ReadingTextView)?.editor = nil
        self.textView = nil
        flushSave()
    }

    func dismissKeyboard() {
        pendingBodyFocus = false
        textView?.resignFirstResponder()
    }

    func focusAtBodyStartWhenReady() {
        pendingBodyFocus = true
        applyPendingBodyFocus()
    }

    /// 游標移到指定位置，並把該行捲到畫面上方；文字變短時取最後位置
    func reveal(utf16Offset: Int) {
        guard isLoaded, let textView else { return }
        pendingBodyFocus = false
        let location = clampedRange(NSRange(location: utf16Offset, length: 0), in: text).location
        selection = NSRange(location: location, length: 0)
        restoreSelectionToTextView()
        // 先排好整篇，估計的高度才不會讓位置偏掉
        if let layoutManager = textView.textLayoutManager,
           let contentManager = layoutManager.textContentManager {
            layoutManager.ensureLayout(for: contentManager.documentRange)
        }
        textView.layoutIfNeeded()
        guard let position = textView.position(from: textView.beginningOfDocument, offset: location) else { return }
        let inset = textView.adjustedContentInset
        let top = textView.caretRect(for: position).minY - 12 - inset.top
        let bottom = textView.contentSize.height + inset.bottom - textView.bounds.height
        textView.setContentOffset(CGPoint(x: 0, y: max(-inset.top, min(top, bottom))), animated: false)
    }

    private func applyPendingBodyFocus(attempt: Int = 0) {
        guard pendingBodyFocus, isLoaded, !isEditingLocked else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.pendingBodyFocus, self.isLoaded, !self.isEditingLocked,
                  let textView = self.textView else { return }
            if textView.isFirstResponder {
                self.pendingBodyFocus = false
                return
            }
            self.selection = NSRange(location: self.bodyStart, length: 0)
            self.restoreSelectionToTextView()
            if textView.window == nil || !textView.becomeFirstResponder() {
                if attempt < 10 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                        self?.applyPendingBodyFocus(attempt: attempt + 1)
                    }
                } else {
                    self.pendingBodyFocus = false
                }
                return
            }
            self.pendingBodyFocus = false
            textView.scrollRangeToVisible(self.selection)
        }
    }

    // MARK: - Theme & Font

    func updateTheme(themeID newThemeID: String) {
        guard themeID != newThemeID else { return }
        themeID = newThemeID
        palette = editorColors(themeId: newThemeID)
        applyPaletteToTextView()
        applyTypingAttributes()
        if isLoaded {
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    func updateFontSize(_ size: CGFloat) {
        let clamped = min(max(size, Self.minFontSize), Self.maxFontSize)
        guard abs(baseFontSize - clamped) >= 0.01 else { return }
        baseFontSize = clamped
        fontCache.removeAll()
        fontKeyByFont.removeAll()
        applyTypingAttributes()
        if isLoaded {
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    // MARK: - Loading & Reloading

    func loadIfNeeded() {
        guard !isLoaded, loadTask == nil, let core else { return }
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
                self.applyFreshDocument(doc, resetSelection: true)
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.loadTask = nil
                self.isLoading = false
                self.loadError = Self.formatLoadError(error)
            }
        }
    }

    @discardableResult
    func reloadFromDiskIfClean() -> Task<Void, Never>? {
        guard isLoaded, !isDirty, !isSaving, !hasSaveConflict, !isEditingLocked, loadTask == nil, let core else {
            return nil
        }
        let id = noteID
        let coreRef = core
        reloadGeneration &+= 1
        let generation = reloadGeneration
        let startVersion = editVersion

        return Task { [weak self] in
            guard let doc = try? await Task.detached(priority: .utility, operation: {
                try coreRef.readNote(id: id)
            }).value else {
                return
            }
            if let self, self.textView?.markedTextRange != nil {
                while self.textView?.markedTextRange != nil && !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                if !Task.isCancelled { await self.reloadFromDiskIfClean()?.value }
                return
            }
            // 較舊的讀取或讀取期間有新編輯時不套用，避免舊內容蓋掉新內容
            guard let self,
                  generation == self.reloadGeneration,
                  startVersion == self.editVersion,
                  self.isLoaded,
                  !self.isDirty,
                  !self.isSaving,
                  !self.hasSaveConflict,
                  !self.isEditingLocked
            else {
                return
            }

            guard !doc.text.utf8.elementsEqual(self.text.utf8)
                    || doc.summary.title != self.summary?.title else {
                self.summary = doc.summary
                return
            }

            self.applyFreshDocument(doc, resetSelection: false)
        }
    }

    func reconcileAfterSync() async {
        if isReconcilingSync {
            while isReconcilingSync {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            return
        }
        guard isLoaded, let core else { return }
        isReconcilingSync = true
        defer { isReconcilingSync = false }
        let state = saveState
        let id = noteID
        while true {
            guard !Task.isCancelled else { return }
            while isSaving {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            while textView?.markedTextRange != nil {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            let version = editVersion
            let result: Result<(String, NoteDocument), Error> = await withCheckedContinuation { continuation in
                state.queue.async {
                    continuation.resume(returning: Result {
                        (state.diskText, try core.readNote(id: id))
                    })
                }
            }
            guard isLoaded, !Self.isSyncLocked else { return }
            guard version == editVersion, !isSaving, textView?.markedTextRange == nil else { continue }
            switch result {
            case .failure(let error):
                if isDirty { onError?(error) }
                return
            case .success(let (expected, document)):
                guard isDirty else {
                    await reloadFromDiskIfClean()?.value
                    return
                }
                if document.text != expected {
                    if let draft = pendingTitleDraft, draft.originalTitle != document.summary.title {
                        pendingTitleDraft = nil
                    }
                    let merged = mergeNoteText(base: expected, local: text, remote: document.text)
                    if merged.conflicted {
                        state.queue.sync { state.conflictDiskText = document.text }
                        hasSaveConflict = true
                        return
                    }
                    if !merged.text.utf8.elementsEqual(text.utf8) {
                        let oldOffset = textView?.contentOffset ?? .zero
                        replaceMergedDocument(with: merged.text)
                        if let textView {
                            textView.layoutIfNeeded()
                            let maxX = max(0, textView.contentSize.width - textView.bounds.width)
                            let maxY = max(0, textView.contentSize.height - textView.bounds.height)
                            textView.contentOffset = CGPoint(
                                x: min(max(0, oldOffset.x), maxX),
                                y: min(max(0, oldOffset.y), maxY)
                            )
                        }
                    }
                    state.queue.sync { state.diskText = document.text }
                }
                hasSaveConflict = false
                state.queue.sync { state.conflictDiskText = nil }
                isReconcilingSync = false
                _ = await flushSaveAsync()
                return
            }
        }
    }

    private func replaceMergedDocument(with replacement: String) {
        let previousText = text
        let previousSelection = selection
        let previousBodyStart = hiddenBodyStart
        if let textView {
            // 用同一筆復原記錄取代完整文件，讓前置資料與正文一起復原。
            isApplyingProgrammaticText = true
            (textView as? ReadingTextView)?.hiddenBodyStart = 0
            let storage = textView.textStorage
            storage.replaceCharacters(in: NSRange(location: 0, length: storage.length), with: replacement)
            isApplyingProgrammaticText = false
            textView.undoManager?.registerUndo(withTarget: self) { editor in
                MainActor.assumeIsolated {
                    guard !editor.isEditingLocked, editor.text.utf8.elementsEqual(replacement.utf8) else { return }
                    editor.replaceMergedDocument(with: previousText)
                }
            }
        }
        recordEditedText(replacement)
        resetTextAttributes()
        selection = restoredSelection(previousSelection, previousBodyStart: previousBodyStart)
        restoreSelectionToTextView()
    }

    private func applyFreshDocument(_ doc: NoteDocument, resetSelection: Bool) {
        let previousBodyStart = hiddenBodyStart
        pendingTitleDraft = nil
        text = doc.text
        summary = doc.summary
        saveState.queue.sync {
            saveState.diskText = doc.text
            saveState.lastWrittenVersion = 0
            saveState.lastWrittenSummary = nil
            saveState.conflictDiskText = nil
        }
        loadError = nil
        isLoaded = true
        isLoading = false
        editVersion = 0
        lastSavedVersion = 0
        inFlightSaveVersion = nil
        updateSavingState()
        isDirty = false
        hasSaveConflict = false
        isResolvingConflict = false
        pendingHighlightResult = nil
        lastHighlight = nil
        reloadGeneration &+= 1

        selection = resetSelection ? NSRange(location: hiddenBodyStart, length: 0)
            : restoredSelection(selection, previousBodyStart: previousBodyStart)
        applyLoadedTextToTextView(resetUndo: true)
        restoreSelectionToTextView()
        scheduleHighlight(delayNanoseconds: 0)
    }

    // MARK: - Conflict Resolution

    /// 放棄本機修改並重新載入磁碟上的最新版本
    func resolveConflictLoadDisk() {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard let core else {
            hasSaveConflict = false
            return
        }

        isResolvingConflict = true
        // 讀取期間不可編輯，避免新輸入被載入的版本蓋掉
        updateEditableState()
        let id = noteID
        let coreRef = core
        Task { [weak self] in
            do {
                let doc = try await Task.detached(priority: .userInitiated) {
                    try coreRef.readNote(id: id)
                }.value
                guard let self else { return }
                self.applyFreshDocument(doc, resetSelection: false)
                self.clearRecoveryDraft()
            } catch {
                guard let self else { return }
                self.isResolvingConflict = false
                self.hasSaveConflict = false
                self.updateEditableState()
                self.onError?(error)
            }
        }
    }

    /// 強制以本機內容覆蓋磁碟版本，再重新讀取 `diskText`
    func resolveConflictKeepLocal() {
        if Self.isSyncLocked {
            Task { [weak self] in
                while Self.isSyncLocked {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                self?.resolveConflictKeepLocal()
            }
            return
        }
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded, !isEditingLocked, let core else {
            hasSaveConflict = false
            return
        }

        let snapshot = text
        let version = editVersion
        let id = noteID
        let coreRef = core
        let state = saveState
        pendingTitleDraft = nil
        inFlightSaveVersion = version
        updateSavingState()
        hasSaveConflict = false

        state.queue.async { [weak self] in
            let result = Result { () -> NoteDocument in
                let expected = try state.conflictDiskText ?? coreRef.readNote(id: id).text
                let document = try coreRef.saveNoteIfUnchanged(id: id, text: snapshot, expected: expected)
                state.diskText = document.text
                state.lastWrittenVersion = version
                state.lastWrittenSummary = document.summary
                state.conflictDiskText = nil
                return document
            }

            Task { @MainActor [weak self] in
                guard let self, self.inFlightSaveVersion == version else { return }
                self.inFlightSaveVersion = nil
                self.updateSavingState()
                switch result {
                case .success(let document):
                    self.summary = document.summary
                    self.lastSavedVersion = version
                    self.isDirty = self.editVersion != version
                    self.onSaved?(document.summary)
                    if self.isDirty {
                        self.flushSave()
                    } else {
                        self.clearRecoveryDraft()
                    }
                case .failure(let error):
                    // 提示期間檔案又被改過時重新詢問
                    self.handleSaveError(error)
                }
            }
        }
    }

    // MARK: - Formatting & UITextViewDelegate Hooks

    var canImportImages: Bool {
        isLoaded && !isEditingLocked && !Self.isSyncLocked && !isReconcilingSync && !hasSaveConflict
    }

    func importImages(_ load: @escaping () async throws -> [ImportedImage]) {
        guard canImportImages, let core else { return }
        let originalText = textView?.text ?? text
        let originalSelection = clampedRange(textView?.selectedRange ?? selection, in: originalText)
        let id = noteID
        Task {
            do {
                let images = try await load()
                guard canImportImages, self.core === core, !images.isEmpty else { return }
                let paths = try await Task.detached(priority: .userInitiated) {
                    try images.map { try $0.store(core: core, noteID: id) }
                }.value
                // A sync or disk reconciliation may start while the image is being written.
                while Self.isSyncLocked || isEditingLocked || isReconcilingSync || textView?.markedTextRange != nil {
                    try await Task.sleep(nanoseconds: 50_000_000)
                }
                guard isLoaded, self.core === core else { return }
                let currentText = textView?.text ?? text
                let currentSelection = clampedRange(textView?.selectedRange ?? selection, in: currentText)
                let unchanged = currentText.utf8.elementsEqual(originalText.utf8)
                    && currentSelection == originalSelection
                let range = unchanged ? currentSelection : NSRange(location: currentText.utf16.count, length: 0)
                let links = paths.map { ImportedImage.markdown(path: $0) }.joined(separator: "\n")
                let markdown = unchanged ? links : "\n\n" + links + "\n"
                let caret = UInt32(clamping: range.location + markdown.utf16.count)
                apply(TextEdit(start: UInt32(clamping: range.location), end: UInt32(clamping: NSMaxRange(range)),
                               newText: markdown, selStart: caret, selEnd: caret))
            } catch {
                onError?(error)
            }
        }
    }

    func applyFormatCommand(_ command: FormatCommand) {
        guard isLoaded, !isEditingLocked else { return }
        if let textView, textView.markedTextRange != nil {
            textView.unmarkText()
        }

        let currentText = textView?.text ?? text
        let currentSelection = textView.map { clampedRange($0.selectedRange, in: currentText) }
            ?? clampedRange(selection, in: currentText)

        let start = hiddenBodyStart
        let edit = applyFormat(
            text: (currentText as NSString).substring(from: start),
            selStart: UInt32(clamping: currentSelection.location - start),
            selEnd: UInt32(clamping: NSMaxRange(currentSelection) - start),
            command: command
        )
        let offset = UInt32(clamping: start)
        apply(TextEdit(
            start: edit.start + offset,
            end: edit.end + offset,
            newText: edit.newText,
            selStart: edit.selStart + offset,
            selEnd: edit.selEnd + offset
        ))
    }

    func apply(_ edit: TextEdit) {
        guard isLoaded, !isEditingLocked else { return }

        let currentText = (textView?.text ?? text) as NSString
        let start = min(Int(edit.start), currentText.length)
        guard start >= hiddenBodyStart else { return }
        let end = max(start, min(Int(edit.end), currentText.length))
        let range = NSRange(location: start, length: end - start)
        let separator = Self.bodySeparator(before: edit.newText, at: start, bodyStart: hiddenBodyStart, in: currentText)
        let replacement = separator + edit.newText

        if range.length > 0 || !replacement.isEmpty {
            if let textView,
               let startPos = textView.position(from: textView.beginningOfDocument, offset: start),
               let endPos = textView.position(from: textView.beginningOfDocument, offset: end),
               let inputRange = textView.textRange(from: startPos, to: endPos) {
                // UITextInput.replace 沿用系統的文字編輯與復原流程。
                textView.replace(inputRange, withText: replacement)
                handleTextDidChange()
            } else {
                let updated = currentText.replacingCharacters(in: range, with: replacement)
                if !updated.utf8.elementsEqual(text.utf8) {
                    recordEditedText(updated)
                    applyLoadedTextToTextView(resetUndo: false)
                }
            }
        }

        let selStart = Int(edit.selStart) + separator.utf16.count
        let selLength = max(0, Int(edit.selEnd) - Int(edit.selStart))
        selection = clampedRange(NSRange(location: selStart, length: selLength), in: text)
        restoreSelectionToTextView()
        textView?.scrollRangeToVisible(selection)
    }

    func handleTextDidChange() {
        guard !isApplyingProgrammaticText, isLoaded, !isEditingLocked, let textView else { return }
        // 組字完成後再記錄與儲存。
        guard textView.markedTextRange == nil else { return }
        let updated = textView.text ?? ""
        guard !updated.utf8.elementsEqual(text.utf8) else { return }
        pendingBodyFocus = false
        let oldSelection = textView.selectedRange
        let previousBodyStart = hiddenBodyStart
        recordEditedText(updated)
        if previousBodyStart != hiddenBodyStart {
            resetTextAttributes()
        }
        selection = clampedRange(oldSelection, in: updated)
        restoreSelectionToTextView()
    }

    func handleSelectionDidChange() {
        guard !isApplyingProgrammaticText, !isApplyingHighlight, let textView else { return }
        let currentText = textView.text ?? ""
        selection = clampedRange(textView.selectedRange, in: currentText)
        guard textView.markedTextRange == nil else { return }
        if textView.undoManager?.isUndoing == true || textView.undoManager?.isRedoing == true {
            DispatchQueue.main.async { [weak self] in self?.handleSelectionDidChange() }
            return
        }
        restoreSelectionToTextView()
        if hiddenBodyStart > 0, selection.location == hiddenBodyStart {
            applyTypingAttributes()
        }
        if let pending = pendingHighlightResult, pending.text.utf8.elementsEqual(currentText.utf8) {
            pendingHighlightResult = nil
            applyHighlightResult(pending.result, expectedText: pending.text)
        }
    }

    private func recordEditedText(_ updatedText: String) {
        text = updatedText
        editVersion &+= 1
        isDirty = true
        scheduleHighlight(delayNanoseconds: Self.highlightDebounceNanoseconds)
        scheduleDebouncedSave()
    }

    // MARK: - Saving

    private func scheduleDebouncedSave() {
        saveDebounceTask?.cancel()
        guard !hasSaveConflict, !isResolvingConflict, !isEditingLocked else { return }
        saveDebounceTask = Task { [weak self] in
            do {
                try await Task.sleep(nanoseconds: Self.saveDebounceNanoseconds)
            } catch {
                return
            }
            guard !Task.isCancelled else { return }
            self?.flushSave()
        }
    }

    /// 將未儲存修改排入背景寫檔
    func flushSave() {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded,
              !Self.isSyncLocked,
              !isReconcilingSync,
              !hasSaveConflict,
              !isResolvingConflict,
              !isEditingLocked,
              editVersion != lastSavedVersion,
              inFlightSaveVersion == nil,
              !isSaving,
              let core
        else {
            return
        }

        let snapshot = text
        let version = editVersion
        let id = noteID
        let coreRef = core
        let state = saveState
        inFlightSaveVersion = version
        updateSavingState()

        state.queue.async { [weak self] in
            let result = Result { () -> NoteDocument? in
                if state.lastWrittenVersion == version {
                    return nil
                }
                let document = try coreRef.saveNoteIfUnchanged(
                    id: id,
                    text: snapshot,
                    expected: state.diskText
                )
                state.diskText = document.text
                state.lastWrittenVersion = version
                state.lastWrittenSummary = document.summary
                return document
            }

            Task { @MainActor [weak self] in
                guard let self, self.inFlightSaveVersion == version else { return }
                self.inFlightSaveVersion = nil
                self.updateSavingState()
                switch result {
                case .success(let document):
                    self.lastSavedVersion = version
                    self.isDirty = self.editVersion != version
                    if let document {
                        self.summary = document.summary
                        self.onSaved?(document.summary)
                    }
                    if self.isDirty {
                        self.flushSave()
                    } else {
                        self.clearRecoveryDraft()
                    }
                case .failure(let error):
                    self.handleSaveError(error)
                }
            }
        }
    }

    /// 非同步將未儲存修改寫入磁碟，不阻塞主執行緒；有未解決衝突或寫入失敗時回傳 false
    func flushSaveAsync() async -> Bool {
        while isReconcilingSync || Self.isSyncLocked {
            guard !Task.isCancelled else { return false }
            try? await Task.sleep(nanoseconds: 25_000_000)
        }
        while let activeMutation {
            await activeMutation.value
        }
        if let loadTask {
            await loadTask.value
        }
        while isReconcilingSync || Self.isSyncLocked {
            guard !Task.isCancelled else { return false }
            try? await Task.sleep(nanoseconds: 25_000_000)
        }
        guard isLoaded, let core else { return true }
        guard !hasSaveConflict, !isResolvingConflict else { return false }
        commitMarkedTextIfNeeded()
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard editVersion != lastSavedVersion else { return true }

        let snapshotVersion = editVersion
        let snapshotText = text
        let state = saveState
        let id = noteID
        let coreRef = core
        inFlightSaveVersion = nil
        asyncSaveCount += 1
        updateSavingState()

        let result: Result<NoteSummary?, Error> = await withCheckedContinuation { continuation in
            state.queue.async {
                let outcome = Result { () -> NoteSummary? in
                    if state.lastWrittenVersion == snapshotVersion {
                        return state.lastWrittenSummary
                    }
                    let saved = try coreRef.saveNoteIfUnchanged(
                        id: id,
                        text: snapshotText,
                        expected: state.diskText
                    )
                    state.diskText = saved.text
                    state.lastWrittenVersion = snapshotVersion
                    state.lastWrittenSummary = saved.summary
                    return saved.summary
                }
                continuation.resume(returning: outcome)
            }
        }

        asyncSaveCount -= 1
        updateSavingState()

        switch result {
        case .success(let savedSummary):
            lastSavedVersion = max(lastSavedVersion, snapshotVersion)
            isDirty = editVersion != lastSavedVersion
            if let savedSummary {
                summary = savedSummary
                onSaved?(savedSummary)
            }
            if isDirty {
                flushSave()
            } else {
                clearRecoveryDraft()
            }
            return true
        case .failure(let error):
            handleSaveError(error)
            return false
        }
    }

    /// 與存檔佇列協調對目前開啟筆記的磁碟變更（移動、改名）：
    /// 鎖定編輯 → 非同步存檔 → 寫入變更並讀回最新文件 → 更新編輯器基準後才恢復編輯。
    /// 若因衝突、存檔失敗或標題已變更而中止，回傳 false；若變更本身失敗則拋出錯誤。
    func performCoordinatedMutation(
        core fallbackCore: NotepadCore? = nil,
        requiresIdleSync: Bool = false,
        expectedTitle: String? = nil,
        clearsTitleDraft: Bool = false,
        _ mutate: @escaping @Sendable (NotepadCore) throws -> Void
    ) async throws -> Bool {
        if requiresIdleSync, Self.isSyncLocked || isReconcilingSync { return false }
        commitMarkedTextIfNeeded()
        editLockCount += 1
        updateEditableState()
        defer {
            editLockCount -= 1
            updateEditableState()
        }

        let previous = activeMutation
        let task = Task<Result<Bool, Error>, Never> { @MainActor in
            await previous?.value
            return await self.runCoordinatedMutation(
                core: fallbackCore, requiresIdleSync: requiresIdleSync,
                expectedTitle: expectedTitle, clearsTitleDraft: clearsTitleDraft, mutate
            )
        }
        let marker = Task { _ = await task.value }
        activeMutation = marker
        let result = await task.value
        if activeMutation == marker {
            activeMutation = nil
        }
        return try result.get()
    }

    private enum CoordinatedMutationOutcome: Sendable {
        case mutated(NoteDocument)
        case titleChanged(NoteDocument)
        case flushFailed(Error)
        case mutationFailed(flushedSummary: NoteSummary?, error: Error)
    }

    private func runCoordinatedMutation(
        core fallbackCore: NotepadCore?,
        requiresIdleSync: Bool,
        expectedTitle: String?,
        clearsTitleDraft: Bool,
        _ mutate: @escaping @Sendable (NotepadCore) throws -> Void
    ) async -> Result<Bool, Error> {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        if let loadTask {
            await loadTask.value
        }
        guard let coreRef = core ?? fallbackCore else { return .success(false) }
        if requiresIdleSync, Self.isSyncLocked || isReconcilingSync { return .success(false) }

        if !isLoaded {
            guard expectedTitle == nil else { return .success(false) }
            let state = saveState
            return await withCheckedContinuation { continuation in
                state.queue.async {
                    let outcome = Result { () -> Bool in
                        try mutate(coreRef)
                        return true
                    }
                    continuation.resume(returning: outcome)
                }
            }
        }

        guard !hasSaveConflict, !isResolvingConflict else { return .success(false) }

        let needsFlush = editVersion != lastSavedVersion
        let snapshotVersion = editVersion
        let snapshotText = text
        let state = saveState
        let id = noteID

        inFlightSaveVersion = nil
        asyncSaveCount += 1
        updateSavingState()
        reloadGeneration &+= 1
        defer {
            asyncSaveCount -= 1
            updateSavingState()
        }

        let outcome: CoordinatedMutationOutcome = await withCheckedContinuation { continuation in
            state.queue.async {
                var flushedSummary: NoteSummary?
                if needsFlush {
                    if state.lastWrittenVersion == snapshotVersion {
                        flushedSummary = state.lastWrittenSummary
                    } else {
                        do {
                            let saved = try coreRef.saveNoteIfUnchanged(
                                id: id,
                                text: snapshotText,
                                expected: state.diskText
                            )
                            state.diskText = saved.text
                            state.lastWrittenVersion = snapshotVersion
                            state.lastWrittenSummary = saved.summary
                            flushedSummary = saved.summary
                        } catch {
                            continuation.resume(returning: .flushFailed(error))
                            return
                        }
                    }
                }

                do {
                    if let expectedTitle {
                        let document = try coreRef.readNote(id: id)
                        if document.summary.title != expectedTitle {
                            state.diskText = document.text
                            state.lastWrittenVersion = snapshotVersion
                            state.lastWrittenSummary = document.summary
                            state.conflictDiskText = nil
                            continuation.resume(returning: .titleChanged(document))
                            return
                        }
                    }
                    try mutate(coreRef)
                    let document = try coreRef.readNote(id: id)
                    state.diskText = document.text
                    state.lastWrittenVersion = snapshotVersion
                    state.lastWrittenSummary = document.summary
                    state.conflictDiskText = nil
                    continuation.resume(returning: .mutated(document))
                } catch {
                    continuation.resume(
                        returning: .mutationFailed(flushedSummary: flushedSummary, error: error)
                    )
                }
            }
        }

        switch outcome {
        case .mutated(let document):
            if clearsTitleDraft { pendingTitleDraft = nil }
            applyCoordinatedDocument(document, savedVersion: snapshotVersion)
            return .success(true)
        case .titleChanged(let document):
            pendingTitleDraft = nil
            applyCoordinatedDocument(document, savedVersion: snapshotVersion)
            if needsFlush { onSaved?(document.summary) }
            return .success(false)
        case .flushFailed(let error):
            if !hasSaveConflict, editVersion != lastSavedVersion {
                handleSaveError(error)
            }
            return .success(false)
        case .mutationFailed(let flushedSummary, let error):
            if needsFlush {
                lastSavedVersion = max(lastSavedVersion, snapshotVersion)
                isDirty = editVersion != lastSavedVersion
                if let flushedSummary {
                    summary = flushedSummary
                    onSaved?(flushedSummary)
                }
            }
            return .failure(error)
        }
    }

    private func applyCoordinatedDocument(_ doc: NoteDocument, savedVersion: UInt64) {
        let textChanged = !doc.text.utf8.elementsEqual(text.utf8)
        let previousBodyStart = hiddenBodyStart
        text = doc.text
        summary = doc.summary
        lastSavedVersion = max(lastSavedVersion, savedVersion)
        inFlightSaveVersion = nil
        isDirty = editVersion != lastSavedVersion
        hasSaveConflict = false
        pendingHighlightResult = nil
        lastHighlight = nil
        reloadGeneration &+= 1

        if textChanged {
            selection = restoredSelection(selection, previousBodyStart: previousBodyStart)
            applyLoadedTextToTextView(resetUndo: true)
            restoreSelectionToTextView()
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    private func commitMarkedTextIfNeeded() {
        guard isLoaded, !isEditingLocked, let textView, textView.markedTextRange != nil else { return }
        textView.unmarkText()
        handleTextDidChange()
    }

    private func updateEditableState() {
        textView?.isEditable = isLoaded && !isEditingLocked
        applyPendingBodyFocus()
    }

    private func updateSavingState() {
        isSaving = inFlightSaveVersion != nil || asyncSaveCount > 0
    }

    /// 同步寫檔（於 App 進入背景或離開筆記畫面時確保資料不遺失）
    @discardableResult
    func flushSaveSync() -> Bool {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        commitMarkedTextIfNeeded()
        guard isLoaded, editVersion != lastSavedVersion, let core else { return true }
        guard !Self.isSyncLocked, !isReconcilingSync else { return false }
        // 有未解決的衝突時沒有存檔，回報失敗讓呼叫端保留草稿
        guard !hasSaveConflict, !isResolvingConflict else { return false }

        let snapshotVersion = editVersion
        let snapshotText = text
        let state = saveState
        let id = noteID

        do {
            let savedSummary: NoteSummary? = try state.queue.sync {
                if state.lastWrittenVersion == snapshotVersion {
                    // 背景存檔已寫入，但它的完成回呼會因下面清掉 inFlightSaveVersion 而略過
                    return state.lastWrittenSummary
                }
                let saved = try core.saveNoteIfUnchanged(
                    id: id,
                    text: snapshotText,
                    expected: state.diskText
                )
                state.diskText = saved.text
                state.lastWrittenVersion = snapshotVersion
                state.lastWrittenSummary = saved.summary
                return saved.summary
            }
            lastSavedVersion = snapshotVersion
            inFlightSaveVersion = nil
            updateSavingState()
            isDirty = false
            clearRecoveryDraft()
            if let savedSummary {
                summary = savedSummary
                onSaved?(savedSummary)
            }
            return true
        } catch {
            inFlightSaveVersion = nil
            updateSavingState()
            handleSaveError(error)
            return false
        }
    }

    private func handleSaveError(_ error: Error) {
        if Self.isExternalModificationError(error) {
            hasSaveConflict = true
            // 記下提示當下磁碟上的版本（同一個佇列，所以「保留我的版本」一定讀得到）
            if let core {
                let id = noteID
                let state = saveState
                state.queue.async {
                    state.conflictDiskText = try? core.readNote(id: id).text
                }
            }
        } else {
            onError?(error)
        }
    }

    /// 離開筆記或進入背景時無法存檔（衝突、筆記已不存在）：把草稿另存成新筆記，避免遺失
    func preserveUnsavedDraft() {
        if Self.isSyncLocked {
            Task {
                while Self.isSyncLocked {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                self.preserveUnsavedDraft()
            }
            return
        }
        guard isLoaded, editVersion != lastSavedVersion, let core else { return }
        let draft = text
        let title = summary?.title ?? "Note"
        let notebook = summary?.notebook ?? ""
        do {
            let copyTitle = "\(title) (Unsaved Edits)"
            let copy: NoteSummary
            do {
                copy = try core.createNote(title: copyTitle, notebook: notebook)
            } catch {
                guard !notebook.isEmpty else { throw error }
                copy = try core.createNote(title: copyTitle, notebook: "")
            }
            _ = try core.saveNote(id: copy.id, text: draft)
            // 草稿的 front matter 帶著原標題，改回副本標題
            let renamed = try core.renameNote(id: copy.id, title: copyTitle)
            lastSavedVersion = editVersion
            isDirty = false
            hasSaveConflict = false
            clearRecoveryDraft()
            onSaved?(renamed)
        } catch {
            onError?(error)
        }
    }

    static func isExternalModificationError(_ error: Error) -> Bool {
        guard case .Io(let message) = error as? CoreError else {
            return false
        }
        return message.hasPrefix("This note was modified elsewhere.") || message.contains("已在其他位置修改")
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

            let (result, computedStats) = await Task.detached(priority: .userInitiated) {
                let hl = highlight(text: targetText, themeId: targetThemeID)
                let st = wordStats(text: targetText)
                return (hl, st)
            }.value

            guard let self, !Task.isCancelled, generation == self.highlightGeneration else { return }
            self.lastHighlight = (targetText, targetThemeID, result)
            self.stats = computedStats
            self.applyHighlightResult(result, expectedText: targetText)
        }
    }

    private func applyHighlightResult(_ result: HighlightResult, expectedText: String) {
        // shortcut: full re-highlight on each edit, switch to incremental (macOS EditorController) if long notes lag
        guard let textView else { return }
        guard (textView.text ?? "") == expectedText else { return }

        // 輸入法組字中暫緩套用屬性，待組字結束後補套用
        if textView.markedTextRange != nil {
            pendingHighlightResult = (expectedText, result)
            return
        }
        pendingHighlightResult = nil

        let textStorage = textView.textStorage
        let totalLength = textStorage.length
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let baseForeground = UIColor(hex: palette.foreground) ?? .label
        let baseParagraphStyle = makeBaseParagraphStyle(font: baseFont)
        let baseAttributes: [NSAttributedString.Key: Any] = [
            .font: baseFont,
            .foregroundColor: baseForeground,
            .paragraphStyle: baseParagraphStyle,
        ]

        let savedSelection = textView.selectedRange
        isApplyingHighlight = true
        defer { isApplyingHighlight = false }

        if totalLength > 0 {
            let fullRange = NSRange(location: 0, length: totalLength)

            textStorage.beginEditing()
            textStorage.setAttributes(baseAttributes, range: fullRange)

            for span in result.spans {
                let start = max(0, min(Int(span.start), totalLength))
                let end = max(start, min(Int(span.end), totalLength))
                guard end > start else { continue }
                let range = NSRange(location: start, length: end - start)

                var attrs: [NSAttributedString.Key: Any] = [:]
                if let hex = span.color, let color = UIColor(hex: hex) {
                    attrs[.foregroundColor] = color
                }
                if let bgHex = span.background, let bgColor = UIColor(hex: bgHex) {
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

            collapseFrontMatter(in: textStorage)
            textStorage.endEditing()
        }

        let clampedSelection = clampedRange(savedSelection, utf16Length: totalLength)
        if textView.selectedRange != clampedSelection {
            textView.selectedRange = clampedSelection
        }
        textView.typingAttributes = baseAttributes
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

        var updates: [(NSRange, UIFont)] = []
        textStorage.enumerateAttribute(.font, in: range, options: []) { value, subrange, _ in
            let existingFont = value as? UIFont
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
    ) -> UIFont {
        let key = FontKey(
            sizeTenths: max(60, Int((size * 10).rounded())),
            monospace: monospace,
            bold: bold,
            italic: italic
        )
        if let cached = fontCache[key] {
            return cached
        }

        let weight: UIFont.Weight = bold ? .bold : .regular
        let base: UIFont = monospace
            ? UIFont.monospacedSystemFont(ofSize: size, weight: weight)
            : UIFont.systemFont(ofSize: size, weight: weight)

        let finalFont: UIFont
        if italic {
            var traits = base.fontDescriptor.symbolicTraits
            traits.insert(.traitItalic)
            if bold {
                traits.insert(.traitBold)
            }
            if monospace {
                traits.insert(.traitMonoSpace)
            }
            if let descriptor = base.fontDescriptor.withSymbolicTraits(traits) {
                finalFont = UIFont(descriptor: descriptor, size: size)
            } else if !monospace && !bold {
                finalFont = UIFont.italicSystemFont(ofSize: size)
            } else {
                let oblique = CGAffineTransform(a: 1, b: 0, c: 0.2, d: 1, tx: 0, ty: 0)
                finalFont = UIFont(descriptor: base.fontDescriptor.withMatrix(oblique), size: size)
            }
        } else {
            finalFont = base
        }

        fontCache[key] = finalFont
        fontKeyByFont[finalFont] = key
        return finalFont
    }

    private func makeBaseParagraphStyle(font: UIFont) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = font.pointSize * 1.8 - font.lineHeight
        return style
    }

    // MARK: - View Sync Helpers

    func titleIsFirstHeading(_ title: String) -> Bool {
        if firstHeadingTitle == nil {
            firstHeadingTitle = noteOutline(markdown: text).first?.title ?? ""
        }
        return !title.isEmpty && firstHeadingTitle == title
    }

    func toggleNoteProperties() {
        guard isLoaded, !isEditingLocked else { return }
        commitMarkedTextIfNeeded()
        showsNoteProperties.toggle()
        selection = clampedRange(selection, in: text)
        resetTextAttributes()
        restoreSelectionToTextView()
        if let cached = lastHighlight, cached.text == text, cached.themeID == themeID {
            applyHighlightResult(cached.result, expectedText: text)
        } else {
            scheduleHighlight(delayNanoseconds: 0)
        }
    }

    private func collapseFrontMatter(in storage: NSTextStorage) {
        let length = min(hiddenBodyStart, storage.length)
        guard length > 0 else { return }
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = 0.5
        style.maximumLineHeight = 0.5
        storage.setAttributes([
            .foregroundColor: UIColor.clear,
            .font: UIFont.systemFont(ofSize: 0.5),
            .paragraphStyle: style,
        ], range: NSRange(location: 0, length: length))
    }

    private func resetTextAttributes() {
        guard let textView else { return }
        (textView as? ReadingTextView)?.hiddenBodyStart = hiddenBodyStart
        guard textView.markedTextRange == nil else { return }
        applyTypingAttributes()
        let storage = textView.textStorage
        guard storage.length > 0 else { return }
        isApplyingHighlight = true
        storage.beginEditing()
        storage.setAttributes(textView.typingAttributes, range: NSRange(location: 0, length: storage.length))
        collapseFrontMatter(in: storage)
        storage.endEditing()
        isApplyingHighlight = false
        applyTypingAttributes()
    }

    private func applyLoadedTextToTextView(resetUndo: Bool) {
        guard let textView else { return }
        isApplyingProgrammaticText = true
        (textView as? ReadingTextView)?.hiddenBodyStart = 0
        textView.text = text
        resetTextAttributes()
        isApplyingProgrammaticText = false
        textView.isEditable = !isEditingLocked
        if resetUndo {
            textView.undoManager?.removeAllActions()
        }
        if let cached = lastHighlight, cached.text == text, cached.themeID == themeID {
            applyHighlightResult(cached.result, expectedText: text)
        }
    }

    private func applyPaletteToTextView() {
        guard let textView else { return }
        let background = UIColor(hex: palette.background) ?? .systemBackground
        let foreground = UIColor(hex: palette.foreground) ?? .label
        let cursor = UIColor(hex: palette.cursor) ?? foreground

        textView.backgroundColor = background
        textView.tintColor = cursor
        if textView.textStorage.length == 0 {
            textView.textColor = foreground
        }
    }

    func applyTypingAttributes() {
        guard let textView else { return }
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let foreground = UIColor(hex: palette.foreground) ?? .label
        let paragraphStyle = makeBaseParagraphStyle(font: baseFont)
        textView.typingAttributes = [
            .font: baseFont,
            .foregroundColor: foreground,
            .paragraphStyle: paragraphStyle,
        ]
    }

    private func restoreSelectionToTextView() {
        guard let textView else { return }
        let clamped = clampedRange(selection, in: textView.text ?? "")
        if textView.selectedRange != clamped {
            textView.selectedRange = clamped
        }
    }

    private func clampedRange(_ range: NSRange, in string: String) -> NSRange {
        clampedRange(range, utf16Length: (string as NSString).length)
    }

    private func clampedRange(_ range: NSRange, utf16Length: Int) -> NSRange {
        Self.clampSelection(range, bodyStart: hiddenBodyStart, utf16Length: utf16Length)
    }

    static func clampSelection(_ range: NSRange, bodyStart: Int, utf16Length: Int) -> NSRange {
        let start = max(0, min(range.location, utf16Length))
        let end = start + max(0, min(range.length, utf16Length - start))
        let location = max(min(bodyStart, utf16Length), start)
        return NSRange(location: location, length: max(0, end - location))
    }

    static func bodySeparator(before replacement: String, at location: Int, bodyStart: Int, in text: NSString) -> String {
        if needsBodySeparator(at: location, bodyStart: bodyStart, in: text),
           !replacement.isEmpty, !replacement.hasPrefix("\n"), !replacement.hasPrefix("\r\n") {
            return "\n"
        }
        return ""
    }

    static func needsBodySeparator(at location: Int, bodyStart: Int, in text: NSString) -> Bool {
        // 結束分隔線在 EOF 時，先補換行再插入正文。
        bodyStart > 0 && location == bodyStart && location == text.length && text.character(at: location - 1) != 10
    }

    private func restoredSelection(_ range: NSRange, previousBodyStart: Int) -> NSRange {
        let offset = max(0, range.location - previousBodyStart)
        let shifted = NSRange(location: hiddenBodyStart + offset, length: range.length)
        return clampedRange(shifted, in: text)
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
            case .MassDeletion(let message, _, _, _, _, _):
                return message
            }
        }
        return error.localizedDescription
    }
}
