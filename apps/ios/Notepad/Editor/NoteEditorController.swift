import Combine
import Foundation
import UIKit

private final class SaveState: @unchecked Sendable {
    let queue = DispatchQueue(label: "notepad.ios.editor.save", qos: .utility)
    var diskText = ""
    var lastWrittenVersion: UInt64 = 0
}

/// 單一筆記的 iOS 編輯器控制器：負責背景載入、防抖自動儲存、衝突解決、非同步語法上色與格式套用
@MainActor
final class NoteEditorController: ObservableObject {
    // MARK: - Published State

    @Published private(set) var text: String = ""
    @Published private(set) var summary: NoteSummary?
    @Published private(set) var isLoading: Bool = false
    @Published private(set) var isLoaded: Bool = false
    @Published private(set) var loadError: String?
    @Published private(set) var isDirty: Bool = false
    @Published private(set) var isSaving: Bool = false
    @Published private(set) var stats: WordStats = WordStats(total: 0, cjk: 0, words: 0, chars: 0)
    @Published var hasSaveConflict: Bool = false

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

    // MARK: - Async Tasks & Versioning

    private var loadTask: Task<Void, Never>?
    private var highlightTask: Task<Void, Never>?
    private var saveDebounceTask: Task<Void, Never>?

    private var highlightGeneration: UInt64 = 0
    private var editVersion: UInt64 = 0
    private var lastSavedVersion: UInt64 = 0
    private var inFlightSaveVersion: UInt64?
    private let saveState = SaveState()

    private var isApplyingProgrammaticText: Bool = false
    private var isApplyingHighlight: Bool = false
    private var isResolvingConflict: Bool = false
    private var pendingHighlightResult: (text: String, result: HighlightResult)?
    private var lastHighlight: (text: String, themeID: String, result: HighlightResult)?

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
        applyPaletteToTextView()
        applyTypingAttributes()

        if isLoaded {
            applyLoadedTextToTextView(resetUndo: false)
            restoreSelectionToTextView()
            if lastHighlight?.text != text || lastHighlight?.themeID != themeID {
                scheduleHighlight(delayNanoseconds: 0)
            }
        } else {
            textView.isEditable = false
        }
    }

    func detach(textView: UITextView) {
        guard self.textView === textView else { return }
        selection = clampedRange(textView.selectedRange, in: textView.text ?? "")
        self.textView = nil
        flushSave()
    }

    func dismissKeyboard() {
        textView?.resignFirstResponder()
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

    func reloadFromDiskIfClean() {
        guard isLoaded, !isDirty, !isSaving, !hasSaveConflict, loadTask == nil, let core else { return }
        let id = noteID
        let coreRef = core

        Task { [weak self] in
            guard let doc = try? await Task.detached(priority: .utility, operation: {
                try coreRef.readNote(id: id)
            }).value else {
                return
            }
            guard let self,
                  self.isLoaded,
                  !self.isDirty,
                  !self.isSaving,
                  !self.hasSaveConflict
            else {
                return
            }

            self.summary = doc.summary
            guard doc.text != self.text else { return }

            let previousSelection = self.selection
            self.applyFreshDocument(doc, resetSelection: false)
            self.selection = self.clampedRange(previousSelection, in: doc.text)
            self.restoreSelectionToTextView()
        }
    }

    private func applyFreshDocument(_ doc: NoteDocument, resetSelection: Bool) {
        text = doc.text
        summary = doc.summary
        saveState.queue.sync {
            saveState.diskText = doc.text
            saveState.lastWrittenVersion = 0
        }
        loadError = nil
        isLoaded = true
        isLoading = false
        editVersion = 0
        lastSavedVersion = 0
        inFlightSaveVersion = nil
        isDirty = false
        hasSaveConflict = false
        isResolvingConflict = false
        pendingHighlightResult = nil
        lastHighlight = nil

        if resetSelection {
            selection = NSRange(location: 0, length: 0)
        }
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
        let id = noteID
        let coreRef = core
        Task { [weak self] in
            do {
                let doc = try await Task.detached(priority: .userInitiated) {
                    try coreRef.readNote(id: id)
                }.value
                guard let self else { return }
                let previousSelection = self.selection
                self.applyFreshDocument(doc, resetSelection: false)
                self.selection = self.clampedRange(previousSelection, in: doc.text)
                self.restoreSelectionToTextView()
            } catch {
                guard let self else { return }
                self.isResolvingConflict = false
                self.hasSaveConflict = false
                self.onError?(error)
            }
        }
    }

    /// 強制以本機內容覆蓋磁碟版本，再重新讀取 `diskText`
    func resolveConflictKeepLocal() {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded, let core else {
            hasSaveConflict = false
            return
        }

        let snapshot = text
        let version = editVersion
        let id = noteID
        let coreRef = core
        let state = saveState
        inFlightSaveVersion = version
        isSaving = true
        hasSaveConflict = false

        state.queue.async { [weak self] in
            let result = Result { () -> (NoteSummary, String) in
                let savedSummary = try coreRef.saveNote(id: id, text: snapshot)
                let reloaded = try coreRef.readNote(id: id)
                state.diskText = reloaded.text
                state.lastWrittenVersion = version
                return (savedSummary, reloaded.text)
            }

            Task { @MainActor [weak self] in
                guard let self, self.inFlightSaveVersion == version else { return }
                self.inFlightSaveVersion = nil
                self.isSaving = false
                switch result {
                case .success(let (savedSummary, _)):
                    self.summary = savedSummary
                    self.lastSavedVersion = version
                    self.isDirty = self.editVersion != version
                    self.onSaved?(savedSummary)
                    if self.isDirty {
                        self.flushSave()
                    }
                case .failure(let error):
                    self.onError?(error)
                }
            }
        }
    }

    // MARK: - Formatting & UITextViewDelegate Hooks

    func applyFormatCommand(_ command: FormatCommand) {
        guard isLoaded else { return }
        if let textView, textView.markedTextRange != nil {
            textView.unmarkText()
        }

        let currentText = textView?.text ?? text
        let currentSelection = textView.map { clampedRange($0.selectedRange, in: currentText) }
            ?? clampedRange(selection, in: currentText)

        let edit = applyFormat(
            text: currentText,
            selStart: UInt32(clamping: currentSelection.location),
            selEnd: UInt32(clamping: currentSelection.location + currentSelection.length),
            command: command
        )
        apply(edit)
    }

    func apply(_ edit: TextEdit) {
        guard isLoaded else { return }

        if let textView {
            let currentText = textView.text ?? ""
            let currentLength = (currentText as NSString).length
            let start = max(0, min(Int(edit.start), currentLength))
            let end = max(start, min(Int(edit.end), currentLength))

            if end > start || !edit.newText.isEmpty {
                if let startPos = textView.position(from: textView.beginningOfDocument, offset: start),
                   let endPos = textView.position(from: textView.beginningOfDocument, offset: end),
                   let textRange = textView.textRange(from: startPos, to: endPos)
                {
                    // 透過 UITextInput.replace 套用修改以保留原生復原堆疊
                    textView.replace(textRange, withText: edit.newText)
                    if (textView.text ?? "") != text {
                        handleTextDidChange()
                    }
                } else {
                    let updated = (currentText as NSString).replacingCharacters(
                        in: NSRange(location: start, length: end - start),
                        with: edit.newText
                    )
                    isApplyingProgrammaticText = true
                    textView.text = updated
                    isApplyingProgrammaticText = false
                    recordEditedText(updated)
                }
            }

            let updatedText = textView.text ?? ""
            let newLength = (updatedText as NSString).length
            let selStart = max(0, min(Int(edit.selStart), newLength))
            let selEnd = max(selStart, min(Int(edit.selEnd), newLength))
            let newSelection = NSRange(location: selStart, length: selEnd - selStart)

            textView.selectedRange = newSelection
            textView.scrollRangeToVisible(newSelection)
            selection = newSelection
            return
        }

        let nsText = text as NSString
        let currentLength = nsText.length
        let start = max(0, min(Int(edit.start), currentLength))
        let end = max(start, min(Int(edit.end), currentLength))
        let updatedText = nsText.replacingCharacters(
            in: NSRange(location: start, length: end - start),
            with: edit.newText
        )
        guard updatedText != text else { return }
        recordEditedText(updatedText)

        let newLength = (updatedText as NSString).length
        let selStart = max(0, min(Int(edit.selStart), newLength))
        let selEnd = max(selStart, min(Int(edit.selEnd), newLength))
        selection = NSRange(location: selStart, length: selEnd - selStart)
    }

    func handleTextDidChange() {
        guard !isApplyingProgrammaticText, isLoaded, let textView else { return }
        let updatedText = textView.text ?? ""
        selection = clampedRange(textView.selectedRange, in: updatedText)
        recordEditedText(updatedText)
    }

    func handleSelectionDidChange() {
        guard !isApplyingHighlight, let textView else { return }
        let currentText = textView.text ?? ""
        selection = clampedRange(textView.selectedRange, in: currentText)

        if textView.markedTextRange == nil,
           let pending = pendingHighlightResult,
           pending.text == currentText
        {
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
        guard !hasSaveConflict, !isResolvingConflict else { return }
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
              !hasSaveConflict,
              !isResolvingConflict,
              editVersion != lastSavedVersion,
              inFlightSaveVersion == nil,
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
        isSaving = true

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
                return document
            }

            Task { @MainActor [weak self] in
                guard let self, self.inFlightSaveVersion == version else { return }
                self.inFlightSaveVersion = nil
                self.isSaving = false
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
                    }
                case .failure(let error):
                    self.handleSaveError(error)
                }
            }
        }
    }

    /// 同步寫檔（於 App 進入背景或離開筆記畫面時確保資料不遺失）
    @discardableResult
    func flushSaveSync() -> Bool {
        saveDebounceTask?.cancel()
        saveDebounceTask = nil
        guard isLoaded,
              !hasSaveConflict,
              !isResolvingConflict,
              editVersion != lastSavedVersion,
              let core
        else {
            return true
        }

        let snapshotVersion = editVersion
        let snapshotText = text
        let state = saveState
        let id = noteID

        do {
            let document: NoteDocument? = try state.queue.sync {
                if state.lastWrittenVersion == snapshotVersion {
                    return nil
                }
                let saved = try core.saveNoteIfUnchanged(
                    id: id,
                    text: snapshotText,
                    expected: state.diskText
                )
                state.diskText = saved.text
                state.lastWrittenVersion = snapshotVersion
                return saved
            }
            lastSavedVersion = snapshotVersion
            inFlightSaveVersion = nil
            isSaving = false
            isDirty = false
            if let document {
                summary = document.summary
                onSaved?(document.summary)
            }
            return true
        } catch {
            inFlightSaveVersion = nil
            isSaving = false
            handleSaveError(error)
            return false
        }
    }

    private func handleSaveError(_ error: Error) {
        if Self.isExternalModificationError(error) {
            hasSaveConflict = true
        } else {
            onError?(error)
        }
    }

    private static func isExternalModificationError(_ error: Error) -> Bool {
        guard case .Io(let message) = error as? CoreError else {
            return false
        }
        return message.contains("已在其他位置修改")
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
        let baseParagraphStyle = makeBaseParagraphStyle()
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

    private func makeBaseParagraphStyle() -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = 4
        return style
    }

    // MARK: - View Sync Helpers

    private func applyLoadedTextToTextView(resetUndo: Bool) {
        guard let textView else { return }
        isApplyingProgrammaticText = true
        textView.text = text
        isApplyingProgrammaticText = false
        textView.isEditable = true
        if resetUndo {
            textView.undoManager?.removeAllActions()
        }
        applyTypingAttributes()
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

    private func applyTypingAttributes() {
        guard let textView else { return }
        let baseFont = resolvedFont(size: baseFontSize, monospace: false, bold: false, italic: false)
        let foreground = UIColor(hex: palette.foreground) ?? .label
        let paragraphStyle = makeBaseParagraphStyle()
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
        let loc = max(0, min(range.location, utf16Length))
        let len = max(0, min(range.length, utf16Length - loc))
        return NSRange(location: loc, length: len)
    }

    private static func formatLoadError(_ error: Error) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "找不到筆記：\(message)"
            case .InvalidInput(let message):
                return "無法讀取筆記：\(message)"
            case .Io(let message):
                return "檔案讀取錯誤：\(message)"
            case .Unsupported(let message):
                return "目前平台不支援：\(message)"
            case .Sync(let message), .Auth(let message):
                return message
            case .MassDeletion(let message, _, _, _, _, _):
                return message
            }
        }
        return error.localizedDescription
    }
}
