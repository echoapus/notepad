import AppKit
import SwiftUI

/// TextKit 2 專用的純文字 Markdown `NSTextView` 子類別，負責透過 `CodeBoxRenderer` 繪製程式碼方框與右上角語言標籤、
/// 處理 code box 與清單／引用鍵盤行為、圖片貼上與拖放、行寬置中縮排以及語言標籤點擊彈出選單
final class MarkdownNSTextView: NSTextView {
    static let defaultHorizontalInset: CGFloat = 24
    static let defaultVerticalInset: CGFloat = 34
    static let minimumReadableLineWidth: CGFloat = 480
    static let defaultMaxLineWidthChars: Int = 80

    var codeBoxes: [CodeBoxRange] = []
    var isCodeBoxesUpToDate: Bool = false
    var editorBackgroundColor: NSColor = .textBackgroundColor
    var badgeForegroundColor: NSColor = .textColor
    var hoveredCodeBoxIndex: Int?
    var onEffectiveAppearanceChanged: ((Bool) -> Void)?
    var onSelectCodeBoxLanguage: ((CodeBoxRange, String) -> Void)?
    var onImportImageFiles: (([URL], Int?) -> Void)?
    var onImportImageData: ((ImportedImage, Int?) -> Void)?
    var hiddenBodyStart = 0
    private var isReplacingDocument = false
    private var insertedPair: (caret: Int, text: String)?
    private var typingKey: String?
    var typewriterMode = false {
        didSet {
            guard oldValue != typewriterMode else { return }
            updateLineWidthInsetIfNeeded(availableWidth: currentAvailableWidthForInset)
            centerCaretIfNeeded()
        }
    }

    private(set) var limitLineWidth: Bool = true
    private(set) var maxLineWidthChars: Int = defaultMaxLineWidthChars
    private(set) var lineWidthReferenceFont: NSFont = NSFont.systemFont(ofSize: 14)

    private var cachedCodeBoxLayouts: [CodeBoxVisualLayout] = []
    private var cachedLayoutsVisibleRect: NSRect = .zero
    private var badgeTrackingArea: NSTrackingArea?
    private var languagePopover: NSPopover?
    private var isUpdatingLineWidthInset: Bool = false
    private var imageDropInsertionIndex: Int?
    private var isHandlingImageDrop: Bool = false

    var linkableNotes: [NoteSummary] = []
    private var linkCompletion: (query: NSRange, titles: [String], selected: Int)?
    private var linkListView: WikiLinkListView?
    /// 按 Esc 關閉的那個 `[[`，離開它之前不再自動開啟
    private var dismissedLinkStart: Int?

    weak var formatBarController: EditorController?
    private var formatBarView: FloatingFormatBarView?
    private var formatBarSelection: NSRange?
    private var formatBarTask: Task<Void, Never>?
    private var textChangedDuringKeyDown = false

    var hasFloatingFormatBar: Bool { formatBarView != nil }

    override var isEditable: Bool {
        didSet {
            if !isEditable { dismissFloatingFormatBar() }
        }
    }

    func bodySelection(_ range: NSRange) -> NSRange {
        guard range.location != NSNotFound, range.location < hiddenBodyStart else { return range }
        let start = min(hiddenBodyStart, (string as NSString).length)
        return NSRange(location: start, length: max(0, NSMaxRange(range) - start))
    }

    override func setSelectedRange(_ charRange: NSRange) {
        super.setSelectedRange(bodySelection(charRange))
    }

    override func showFindIndicator(for charRange: NSRange) {
        super.showFindIndicator(for: bodySelection(charRange))
    }

    override func setSelectedRanges(
        _ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting: Bool
    ) {
        super.setSelectedRanges(bodySelections(ranges), affinity: affinity, stillSelecting: stillSelecting)
    }

    func bodySelections(_ ranges: [NSValue]) -> [NSValue] {
        guard hiddenBodyStart > 0, let first = ranges.first else { return ranges }
        let clamped = ranges.map { NSValue(range: bodySelection($0.rangeValue)) }
            .filter { $0.rangeValue.length > 0 }
        return clamped.isEmpty ? [NSValue(range: bodySelection(first.rangeValue))] : clamped
    }

    private func needsBodySeparator(at location: Int) -> Bool {
        hiddenBodyStart > 0 && location == hiddenBodyStart
            && location == (string as NSString).length
            && (string as NSString).character(at: location - 1) != 10
    }

    private func bodySeparator(for replacement: String, at location: Int) -> String {
        if needsBodySeparator(at: location), !replacement.isEmpty,
           !replacement.hasPrefix("\n"), !replacement.hasPrefix("\r\n") {
            return "\n"
        }
        return ""
    }

    func allowsBodyEdit(in range: NSRange, replacement: String?) -> Bool {
        if isReplacingDocument || undoManager?.isUndoing == true || undoManager?.isRedoing == true {
            return true
        }
        return range.location >= hiddenBodyStart
            && bodySeparator(for: replacement ?? "", at: range.location).isEmpty
    }

    func updateCodeBoxes(_ boxes: [CodeBoxRange], isUpToDate: Bool = true) {
        codeBoxes = boxes
        isCodeBoxesUpToDate = isUpToDate
        cachedCodeBoxLayouts = []
        cachedLayoutsVisibleRect = .zero
        if let hovered = hoveredCodeBoxIndex, hovered >= boxes.count {
            hoveredCodeBoxIndex = nil
        }
        needsDisplay = true
    }

    func dismissLanguagePopover() {
        if let popover = languagePopover {
            if popover.isShown {
                popover.performClose(nil)
            }
            languagePopover = nil
        }
    }

    /// 透過 AppKit 復原安全路徑（shouldChangeText / replaceCharacters / didChangeText）套用單次文字修改
    @discardableResult
    func applyUndoSafeEdit(
        in replaceRange: NSRange,
        replacement: String,
        newSelection: NSRange,
        replacingDocument: Bool = false,
        scrollToSelection: Bool = true
    ) -> Bool {
        guard isEditable else { return false }
        let currentLength = (string as NSString).length
        let safeLoc = max(0, min(replaceRange.location, currentLength))
        let safeLen = max(0, min(replaceRange.length, currentLength - safeLoc))
        let safeRange = NSRange(location: safeLoc, length: safeLen)

        let separator = replacingDocument ? "" : bodySeparator(for: replacement, at: safeLoc)
        let inserted = separator + replacement
        isReplacingDocument = replacingDocument
        let canChange = shouldChangeText(in: safeRange, replacementString: inserted)
        isReplacingDocument = false
        guard canChange else { return false }
        let insertsAtBoundary = !replacingDocument && safeLoc == hiddenBodyStart && hiddenBodyStart > 0
        if insertsAtBoundary {
            formatBarController?.restoreBodyTypingAttributes()
        }
        replaceCharacters(in: safeRange, with: inserted)
        if insertsAtBoundary, !inserted.isEmpty {
            textStorage?.setAttributes(
                typingAttributes, range: NSRange(location: safeLoc, length: inserted.utf16.count)
            )
        }
        didChangeText()

        let updatedLength = (string as NSString).length
        let selLoc = max(0, min(newSelection.location + separator.utf16.count, updatedLength))
        let selLen = max(0, min(newSelection.length, updatedLength - selLoc))
        let clampedSelection = bodySelection(NSRange(location: selLoc, length: selLen))
        setSelectedRange(clampedSelection)
        if scrollToSelection { scrollRangeToVisible(clampedSelection) }
        return true
    }

    /// 依目前可用寬度、行寬限制開關、最大行寬字元數與基準字型計算水平 `textContainerInset`
    static func horizontalTextContainerInset(
        availableWidth: CGFloat,
        limitLineWidth: Bool,
        maxLineWidthChars: Int = defaultMaxLineWidthChars,
        font: NSFont,
        lineFragmentPadding: CGFloat
    ) -> CGFloat {
        guard limitLineWidth, availableWidth > defaultHorizontalInset * 2 else {
            return defaultHorizontalInset
        }
        let clampedChars = max(1, maxLineWidthChars)
        let cjkCharWidth = ("中" as NSString).size(withAttributes: [.font: font]).width
        let targetCJKChars = CGFloat(clampedChars) / 2.0
        let minWidth = minimumReadableLineWidth * min(1, CGFloat(clampedChars) / CGFloat(defaultMaxLineWidthChars))
        let readableWidth = max(minWidth, ceil(cjkCharWidth * targetCJKChars))
        let targetContainerWidth = readableWidth + lineFragmentPadding * 2
        let centeredInset = floor((availableWidth - targetContainerWidth) / 2)
        return max(defaultHorizontalInset, centeredInset)
    }

    func updateLineWidthConfiguration(
        limitLineWidth: Bool,
        maxLineWidthChars: Int = defaultMaxLineWidthChars,
        referenceFont: NSFont
    ) {
        self.limitLineWidth = limitLineWidth
        self.maxLineWidthChars = maxLineWidthChars
        self.lineWidthReferenceFont = referenceFont
        updateLineWidthInsetIfNeeded(availableWidth: currentAvailableWidthForInset)
    }

    func updateLineWidthInsetIfNeeded(availableWidth: CGFloat) {
        guard !isUpdatingLineWidthInset else { return }
        isUpdatingLineWidthInset = true
        defer { isUpdatingLineWidthInset = false }

        let linePadding = textContainer?.lineFragmentPadding ?? 5
        let targetHorizontalInset = Self.horizontalTextContainerInset(
            availableWidth: availableWidth,
            limitLineWidth: limitLineWidth,
            maxLineWidthChars: maxLineWidthChars,
            font: lineWidthReferenceFont,
            lineFragmentPadding: linePadding
        )
        let verticalInset = typewriterMode
            ? max(Self.defaultVerticalInset, (enclosingScrollView?.contentSize.height ?? 0) / 2)
            : Self.defaultVerticalInset
        let targetInset = NSSize(width: targetHorizontalInset, height: verticalInset)
        let insetChanged = abs(textContainerInset.width - targetInset.width) >= 0.5
            || abs(textContainerInset.height - targetInset.height) >= 0.5

        if insetChanged {
            textContainerInset = targetInset
        }

        var containerWidthChanged = false
        let effectiveWidth = bounds.width > 0 ? bounds.width : availableWidth
        if effectiveWidth > targetInset.width * 2, let textContainer {
            let targetContainerWidth = max(1, effectiveWidth - targetInset.width * 2)
            if abs(textContainer.containerSize.width - targetContainerWidth) >= 0.5 {
                textContainer.containerSize = NSSize(
                    width: targetContainerWidth,
                    height: CGFloat.greatestFiniteMagnitude
                )
                containerWidthChanged = true
            }
        }

        if insetChanged || containerWidthChanged {
            if !codeBoxes.isEmpty {
                cachedCodeBoxLayouts = []
                cachedLayoutsVisibleRect = .zero
            }
            if containerWidthChanged {
                textLayoutManager?.textViewportLayoutController.layoutViewport()
            }
            needsLayout = true
            needsDisplay = true
        }
    }

    private var currentAvailableWidthForInset: CGFloat {
        if bounds.width > 0 {
            return bounds.width
        }
        return enclosingScrollView?.contentSize.width ?? 0
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        dismissFloatingFormatBar()
        let center = NotificationCenter.default
        center.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
        center.removeObserver(self, name: NSView.boundsDidChangeNotification, object: nil)
        center.removeObserver(self, name: NSScrollView.willStartLiveScrollNotification, object: nil)
        if newWindow == nil {
            dismissLanguagePopover()
            closeLinkCompletion()
            clearImageDropIndicator()
        }
        super.viewWillMove(toWindow: newWindow)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            updateLineWidthInsetIfNeeded(availableWidth: currentAvailableWidthForInset)
            let center = NotificationCenter.default
            let dismiss = #selector(dismissFloatingFormatBarForNotification(_:))
            center.addObserver(self, selector: dismiss, name: NSWindow.didResignKeyNotification, object: window)
            if let scrollView = enclosingScrollView {
                let clipView = scrollView.contentView
                clipView.postsBoundsChangedNotifications = true
                center.addObserver(self, selector: dismiss, name: NSView.boundsDidChangeNotification, object: clipView)
                center.addObserver(
                    self, selector: dismiss, name: NSScrollView.willStartLiveScrollNotification, object: scrollView
                )
            }
        }
    }

    override func layout() {
        super.layout()
        let available = currentAvailableWidthForInset
        if available > 0 {
            updateLineWidthInsetIfNeeded(availableWidth: available)
        }
    }

    /// 可視區改變大小時呼叫（不論 autoresizingMask）：讓文字區至少與可視區一樣高，
    /// 短筆記下方的空白仍可點擊、放游標與拖放圖片。不加 `.height` 遮罩，免得長筆記多出空白可捲動。
    override func resize(withOldSuperviewSize oldSize: NSSize) {
        super.resize(withOldSuperviewSize: oldSize)
        guard let clipHeight = superview?.bounds.height else { return }
        minSize.height = clipHeight
        if frame.height < clipHeight {
            setFrameSize(NSSize(width: frame.width, height: clipHeight))
        }
        if typewriterMode {
            updateLineWidthInsetIfNeeded(availableWidth: currentAvailableWidthForInset)
            centerCaretIfNeeded()
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        let widthChanged = abs(newSize.width - frame.size.width) >= 0.5
        super.setFrameSize(newSize)
        if widthChanged {
            updateLineWidthInsetIfNeeded(availableWidth: newSize.width)
        }
        if !codeBoxes.isEmpty {
            cachedCodeBoxLayouts = []
            cachedLayoutsVisibleRect = .zero
            needsDisplay = true
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        onEffectiveAppearanceChanged?(isDark)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = badgeTrackingArea {
            removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        badgeTrackingArea = area
    }

    // MARK: - Image Paste & Drag-and-Drop

    override func paste(_ sender: Any?) {
        guard isEditable else { return }
        guard !hasMarkedText() else {
            super.paste(sender)
            return
        }

        let pasteboard = NSPasteboard.general
        let plainText = pasteboard.string(forType: .string) ?? ""
        let range = selectedRange()
        let current = string as NSString
        guard range.location >= hiddenBodyStart, range.location <= current.length,
              range.length <= current.length - range.location else { return }
        let replacement: String?
        if TypingHelpers.pasteURLsAsLinks, selectedRanges.count == 1,
           let link = TypingHelpers.linkPaste(
               plainText: plainText.isEmpty ? (pasteboard.string(forType: .URL) ?? "") : plainText,
               selection: current.substring(with: range)
           ) {
            replacement = link
        } else if pasteboard.availableType(from: [.html]) != nil {
            let html = pasteboard.string(forType: .html)
                ?? pasteboard.data(forType: .html).flatMap { String(data: $0, encoding: .utf8) }
                ?? ""
            replacement = TypingHelpers.webPaste(html: html, plainText: plainText)
        } else {
            replacement = nil
        }
        if let replacement, !replacement.isEmpty {
            clearInsertedPair()
            breakUndoCoalescing()
            applyUndoSafeEdit(
                in: range, replacement: replacement,
                newSelection: NSRange(location: range.location + replacement.utf16.count, length: 0)
            )
            breakUndoCoalescing()
            return
        }

        if let payload = EditorImagePasteboard.extractPayload(from: pasteboard) {
            switch payload {
            case .fileURLs(let urls):
                onImportImageFiles?(urls, nil)
            case .image(let data):
                onImportImageData?(data, nil)
            }
            return
        }

        guard replacement == nil else { return }
        super.paste(sender)
    }

    override func readSelection(from pasteboard: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
        let range = selectedRange()
        if isEditable, needsBodySeparator(at: range.location), type == .string,
           let plainText = pasteboard.string(forType: type), !plainText.isEmpty {
            insertText(plainText, replacementRange: range)
            return string.utf16.count > range.location
        }
        return super.readSelection(from: pasteboard, type: type)
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        if isEditable, EditorImagePasteboard.hasImportableImage(in: sender.draggingPasteboard) {
            let dropIndex = insertionIndex(for: sender)
            if imageDropInsertionIndex != dropIndex {
                imageDropInsertionIndex = dropIndex
                needsDisplay = true
            }
            return .copy
        }
        clearImageDropIndicator()
        return super.draggingEntered(sender)
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        if isEditable, EditorImagePasteboard.hasImportableImage(in: sender.draggingPasteboard) {
            let dropIndex = insertionIndex(for: sender)
            if imageDropInsertionIndex != dropIndex {
                imageDropInsertionIndex = dropIndex
                needsDisplay = true
            }
            return .copy
        }
        clearImageDropIndicator()
        return super.draggingUpdated(sender)
    }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        clearImageDropIndicator()
        super.draggingExited(sender)
    }

    override func draggingEnded(_ sender: NSDraggingInfo) {
        clearImageDropIndicator()
        super.draggingEnded(sender)
    }

    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if isEditable, EditorImagePasteboard.hasImportableImage(in: sender.draggingPasteboard) {
            return true
        }
        return super.prepareForDragOperation(sender)
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if isEditable, let payload = EditorImagePasteboard.extractPayload(from: sender.draggingPasteboard) {
            let dropIndex = insertionIndex(for: sender)
            clearImageDropIndicator()
            isHandlingImageDrop = true
            switch payload {
            case .fileURLs(let urls):
                onImportImageFiles?(urls, dropIndex)
            case .image(let data):
                onImportImageData?(data, dropIndex)
            }
            return true
        }
        clearImageDropIndicator()
        isHandlingImageDrop = false
        if isEditable {
            let dropIndex = insertionIndex(for: sender)
            if needsBodySeparator(at: dropIndex),
               let plainText = sender.draggingPasteboard.string(forType: .string), !plainText.isEmpty {
                insertText(plainText, replacementRange: NSRange(location: dropIndex, length: 0))
                return string.utf16.count > dropIndex
            }
        }
        return super.performDragOperation(sender)
    }

    override func concludeDragOperation(_ sender: NSDraggingInfo?) {
        clearImageDropIndicator()
        if isHandlingImageDrop {
            isHandlingImageDrop = false
            return
        }
        super.concludeDragOperation(sender)
    }

    private func insertionIndex(for sender: NSDraggingInfo) -> Int {
        let viewPoint = convert(sender.draggingLocation, from: nil)
        let rawIndex = characterIndexForInsertion(at: viewPoint)
        let maxLength = (string as NSString).length
        return max(hiddenBodyStart, min(rawIndex, maxLength))
    }

    private func clearImageDropIndicator() {
        if imageDropInsertionIndex != nil {
            imageDropInsertionIndex = nil
            needsDisplay = true
        }
    }

    func caretRect(atUTF16Offset offset: Int) -> NSRect? {
        let origin = textContainerOrigin
        let fallbackHeight = max(lineWidthReferenceFont.pointSize + 6, 18)

        guard let textLayoutManager,
              let textContentStorage,
              let textStorage
        else {
            return nil
        }

        let totalLength = textStorage.length
        if totalLength == 0 {
            let padding = textContainer?.lineFragmentPadding ?? 5
            return NSRect(x: origin.x + padding, y: origin.y, width: 2, height: fallbackHeight).integral
        }

        let clamped = max(0, min(offset, totalLength))
        let docStart = textContentStorage.documentRange.location
        guard let loc = textContentStorage.location(docStart, offsetBy: clamped) else {
            return nil
        }

        let range = NSTextRange(location: loc)
        textLayoutManager.ensureLayout(for: range)
        var found: NSRect?
        textLayoutManager.enumerateTextSegments(
            in: range,
            type: .standard,
            options: []
        ) { _, segmentFrame, _, _ in
            let height = segmentFrame.height > 1 ? segmentFrame.height : fallbackHeight
            found = NSRect(
                x: origin.x + segmentFrame.minX,
                y: origin.y + segmentFrame.minY,
                width: 2,
                height: height
            ).integral
            return false
        }
        return found
    }

    // MARK: - Wiki Link Completion

    /// `opening` 為 true 表示剛改了文字；只移動游標時更新或關閉已開啟的清單，不會新開
    func updateLinkCompletion(opening: Bool) {
        guard opening || linkCompletion != nil else { return }
        let caret = selectedRange()
        guard isEditable, !hasMarkedText(), window?.firstResponder === self, caret.length == 0,
              let query = WikiLinkCompletion.queryRange(in: string as NSString, caret: caret.location)
        else {
            dismissedLinkStart = nil
            closeLinkCompletion()
            return
        }
        guard query.location != dismissedLinkStart else { return }
        dismissedLinkStart = nil
        let titles = WikiLinkCompletion.titles(
            for: (string as NSString).substring(with: query),
            in: linkableNotes
        )
        guard !titles.isEmpty else {
            closeLinkCompletion()
            return
        }
        let selected = linkCompletion?.titles == titles ? linkCompletion?.selected ?? 0 : 0
        linkCompletion = (query, titles, selected)
        showLinkCompletion()
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned {
            closeLinkCompletion()
            dismissFloatingFormatBar()
        }
        return resigned
    }

    func closeLinkCompletion() {
        linkCompletion = nil
        linkListView?.removeFromSuperview()
        linkListView = nil
    }

    private func showLinkCompletion() {
        guard let completion = linkCompletion,
              let caret = caretRect(atUTF16Offset: completion.query.location)
        else {
            closeLinkCompletion()
            return
        }
        let list = WikiLinkList(titles: completion.titles, selected: completion.selected) { [weak self] title in
            self?.insertLink(title)
        }
        if let linkListView {
            linkListView.rootView = list
        } else {
            let view = WikiLinkListView(rootView: list)
            addSubview(view)
            linkListView = view
        }
        let height = CGFloat(completion.titles.count) * WikiLinkList.rowHeight + WikiLinkList.padding * 2
        let above = caret.minY - height - 4
        let y = caret.maxY + 4 + height > visibleRect.maxY && above >= visibleRect.minY ? above : caret.maxY + 4
        let x = max(0, min(caret.minX, bounds.width - WikiLinkList.width - 8))
        linkListView?.frame = NSRect(x: x, y: y, width: WikiLinkList.width, height: height)
        if let window {
            NSAccessibility.post(element: window, notification: .announcementRequested, userInfo: [
                .announcement: "Link to \(completion.titles[completion.selected])",
                .priority: NSAccessibilityPriorityLevel.medium.rawValue,
            ])
        }
    }

    private func insertLink(_ title: String) {
        guard let completion = linkCompletion else { return }
        closeLinkCompletion()
        let edit = WikiLinkCompletion.edit(title: title, query: completion.query, in: string as NSString)
        breakUndoCoalescing()
        applyUndoSafeEdit(
            in: NSRange(location: Int(edit.start), length: Int(edit.end - edit.start)),
            replacement: edit.newText,
            newSelection: NSRange(location: Int(edit.selStart), length: 0)
        )
        breakUndoCoalescing()
        window?.makeFirstResponder(self)
    }

    override func doCommand(by selector: Selector) {
        if selector == #selector(NSResponder.cancelOperation(_:)),
           !hasMarkedText(), formatBarSelection != nil {
            dismissFloatingFormatBar()
            return
        }
        guard let completion = linkCompletion, !hasMarkedText() else {
            super.doCommand(by: selector)
            return
        }
        switch selector {
        case #selector(NSResponder.moveDown(_:)):
            linkCompletion?.selected = min(completion.selected + 1, completion.titles.count - 1)
            showLinkCompletion()
        case #selector(NSResponder.moveUp(_:)):
            linkCompletion?.selected = max(completion.selected - 1, 0)
            showLinkCompletion()
        case #selector(NSResponder.insertNewline(_:)), #selector(NSResponder.insertTab(_:)):
            insertLink(completion.titles[completion.selected])
        case #selector(NSResponder.cancelOperation(_:)):
            dismissedLinkStart = completion.query.location
            closeLinkCompletion()
        default:
            super.doCommand(by: selector)
        }
    }

    // MARK: - Floating Format Bar

    private var canShowFloatingFormatBar: Bool {
        isEditable && window?.isKeyWindow == true && window?.firstResponder === self
            && !hasMarkedText() && selectedRange().length > 0
    }

    @objc private func dismissFloatingFormatBarForNotification(_ notification: Notification) {
        dismissFloatingFormatBar()
    }

    func dismissFloatingFormatBar() {
        formatBarTask?.cancel()
        formatBarTask = nil
        formatBarSelection = nil
        formatBarView?.removeFromSuperview()
        formatBarView = nil
    }

    func updateFloatingFormatBarForSelectionChange() {
        if formatBarSelection != selectedRange() || !canShowFloatingFormatBar {
            dismissFloatingFormatBar()
        }
    }

    func showFloatingFormatBar() {
        let selection = selectedRange()
        guard canShowFloatingFormatBar, let controller = formatBarController,
              let textStorage, NSMaxRange(selection) <= textStorage.length
        else {
            dismissFloatingFormatBar()
            return
        }

        var visibleSelection = selection
        // 限定在已排版的視埠範圍，選取整篇筆記時也只查可見端點。
        if let content = textContentStorage,
           let viewport = textLayoutManager?.textViewportLayoutController.viewportRange {
            let docStart = content.documentRange.location
            let start = content.offset(from: docStart, to: viewport.location)
            let end = content.offset(from: docStart, to: viewport.endLocation)
            if start >= 0, end > start {
                visibleSelection = NSIntersectionRange(selection, NSRange(location: start, length: end - start))
            }
        }
        guard visibleSelection.length > 0 else {
            dismissFloatingFormatBar()
            return
        }

        let lastCharacter = (textStorage.string as NSString)
            .rangeOfComposedCharacterSequence(at: NSMaxRange(visibleSelection) - 1)
        guard let start = caretRect(atUTF16Offset: visibleSelection.location),
              let end = caretRect(atUTF16Offset: lastCharacter.location),
              let frame = FloatingFormatBar.frame(from: start, to: end, in: visibleRect)
        else {
            dismissFloatingFormatBar()
            return
        }

        formatBarSelection = selection
        if let formatBarView {
            formatBarView.frame = frame
        } else {
            let view = FloatingFormatBarView(rootView: FloatingFormatBar(
                controller: controller,
                onFormat: { [weak self] command in self?.performFloatingFormatCommand(command) },
                onHeadings: { [weak self] in self?.showFloatingHeadingMenu() }
            ))
            view.setAccessibilityElement(true)
            view.setAccessibilityRole(.toolbar)
            view.setAccessibilityLabel("Formatting")
            view.frame = frame
            addSubview(view)
            formatBarView = view
        }
    }

    private func scheduleFloatingFormatBar() {
        dismissFloatingFormatBar()
        guard canShowFloatingFormatBar else { return }
        formatBarSelection = selectedRange()
        formatBarTask = Task { @MainActor [weak self] in
            do {
                try await Task.sleep(nanoseconds: 150_000_000)
            } catch {
                return
            }
            guard let self, !Task.isCancelled else { return }
            self.formatBarTask = nil
            self.showFloatingFormatBar()
        }
    }

    private func performFloatingFormatCommand(_ command: FormatCommand) {
        guard canShowFloatingFormatBar, formatBarSelection == selectedRange() else { return }
        formatBarController?.applyFormatCommand(command)
    }

    private func showFloatingHeadingMenu() {
        guard canShowFloatingFormatBar, formatBarSelection == selectedRange(),
              let bar = formatBarView, let level = formatBarController?.formatState.heading
        else { return }

        let menu = NSMenu(title: "Headings")
        menu.autoenablesItems = false
        for heading in [1, 2, 3, 0] {
            if heading == 0 { menu.addItem(.separator()) }
            let item = NSMenuItem(
                title: heading == 0 ? "Body" : "Heading \(heading)",
                action: #selector(selectFloatingHeading(_:)),
                keyEquivalent: ""
            )
            item.target = self
            item.tag = heading
            item.state = Int(level) == heading ? .on : .off
            menu.addItem(item)
        }
        let x = bar.frame.minX + FloatingFormatBar.padding + 3 * FloatingFormatBar.buttonSize
        _ = menu.popUp(positioning: nil, at: NSPoint(x: x, y: bar.frame.maxY), in: self)
    }

    @objc private func selectFloatingHeading(_ item: NSMenuItem) {
        performFloatingFormatCommand(.heading(level: UInt8(item.tag)))
    }

    func clearInsertedPair() { insertedPair = nil }

    private func applyPairEdit(_ edit: EditorKeyEdit) {
        if edit.replaceRange.length == 0, edit.replacement.isEmpty {
            setSelectedRange(edit.newSelection)
            scrollRangeToVisible(edit.newSelection)
            return
        }
        breakUndoCoalescing()
        if applyUndoSafeEdit(in: edit.replaceRange, replacement: edit.replacement, newSelection: edit.newSelection) {
            if edit.replaceRange.length == 0, edit.replacement.utf16.count == 2 {
                insertedPair = (selectedRange().location, string)
            }
            updateLinkCompletion(opening: true)
        }
    }

    func centerCaretIfNeeded() {
        guard typewriterMode, isEditable, !hasMarkedText(),
              window?.firstResponder === self else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.typewriterMode, self.isEditable, !self.hasMarkedText(),
                  self.window?.firstResponder === self,
                  let scrollView = self.enclosingScrollView, let window = self.window else { return }
            let offset = NSMaxRange(self.selectedRange())
            let rect: NSRect
            if let caret = self.caretRect(atUTF16Offset: offset) {
                rect = caret
            } else {
                let screenRect = self.firstRect(forCharacterRange: NSRange(location: offset, length: 0), actualRange: nil)
                guard screenRect.height > 0 else { return }
                rect = self.convert(window.convertFromScreen(screenRect), from: nil)
            }
            let clip = scrollView.contentView
            let point = NSPoint(x: clip.bounds.minX, y: rect.midY - clip.bounds.height / 2)
            clip.scroll(to: clip.constrainBoundsRect(NSRect(origin: point, size: clip.bounds.size)).origin)
            scrollView.reflectScrolledClipView(clip)
        }
    }

    override func insertText(_ insertString: Any, replacementRange: NSRange) {
        let range = inputRange(replacementRange)
        guard isEditable, range.location >= hiddenBodyStart else { return }
        if !hasMarkedText(), selectedRanges.count == 1, TypingHelpers.autoPair,
           let input = (insertString as? NSAttributedString)?.string ?? (insertString as? String),
           input == typingKey,
           let edit = TypingHelpers.pairEdit(in: string as NSString, selection: range,
                                             bodyStart: hiddenBodyStart, input: input) {
            applyPairEdit(edit)
            return
        }
        if hiddenBodyStart > 0, range.location == hiddenBodyStart, !hasMarkedText() {
            formatBarController?.restoreBodyTypingAttributes()
        }
        if let plainText = (insertString as? NSAttributedString)?.string ?? (insertString as? String),
           !bodySeparator(for: plainText, at: range.location).isEmpty {
            super.insertText("\n" + plainText, replacementRange: range)
        } else {
            super.insertText(insertString, replacementRange: replacementRange)
        }
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        dismissFloatingFormatBar()
        insertedPair = nil
        var range = inputRange(replacementRange)
        guard range.location >= hiddenBodyStart else { return }
        if hiddenBodyStart > 0, range.location == hiddenBodyStart, !hasMarkedText() {
            formatBarController?.restoreBodyTypingAttributes()
            let input = (string as? NSAttributedString)?.string ?? (string as? String ?? "")
            if needsBodySeparator(at: range.location), !input.isEmpty {
                // 換行須先成為一般文字，組字更新才能只取代正文。
                super.insertText("\n", replacementRange: range)
                guard !needsBodySeparator(at: range.location) else { return }
                range.location += 1
                super.setMarkedText(string, selectedRange: selectedRange, replacementRange: range)
                return
            }
        }
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
    }

    private func inputRange(_ replacementRange: NSRange) -> NSRange {
        if replacementRange.location != NSNotFound { return replacementRange }
        return hasMarkedText() ? markedRange() : selectedRange()
    }

    override func deleteBackward(_ sender: Any?) {
        if hiddenBodyStart > 0, !hasMarkedText(),
           selectedRange() == NSRange(location: hiddenBodyStart, length: 0) {
            return
        }
        if isEditable, !hasMarkedText(), selectedRanges.count == 1, TypingHelpers.autoPair,
           let edit = TypingHelpers.pairEdit(in: string as NSString, selection: selectedRange(),
                                             bodyStart: hiddenBodyStart, input: "",
                                             insertedPairCaret: insertedPair.flatMap { $0.text.utf8.elementsEqual(string.utf8) ? $0.caret : nil }) {
            applyPairEdit(edit)
            return
        }
        super.deleteBackward(sender)
    }

    override func didChangeText() {
        insertedPair = nil
        textChangedDuringKeyDown = true
        dismissFloatingFormatBar()
        super.didChangeText()
    }

    override func keyDown(with event: NSEvent) {
        let selection = selectedRange()
        textChangedDuringKeyDown = false
        if !hasMarkedText(), event.modifierFlags.intersection([.command, .control]).isEmpty {
            typingKey = event.characters
        }
        super.keyDown(with: event)
        typingKey = nil
        centerCaretIfNeeded()
        if !textChangedDuringKeyDown, selection != selectedRange() {
            scheduleFloatingFormatBar()
        }
    }

    override func selectAll(_ sender: Any?) {
        let selection = selectedRange()
        if hiddenBodyStart > 0 {
            setSelectedRange(bodySelection(NSRange(location: 0, length: (string as NSString).length)))
        } else {
            super.selectAll(sender)
        }
        if selection != selectedRange() { scheduleFloatingFormatBar() }
    }

    // MARK: - Key Handling (Code Box & Markdown Markers)

    override func insertTab(_ sender: Any?) {
        guard isEditable, !hasMarkedText() else {
            super.insertTab(sender)
            return
        }
        let nsText = string as NSString
        switch EditorKeyHandler.handleTab(
            in: nsText,
            selection: selectedRange(),
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isCodeBoxesUpToDate
        ) {
        case .edit(let edit):
            breakUndoCoalescing()
            applyUndoSafeEdit(
                in: edit.replaceRange,
                replacement: edit.replacement,
                newSelection: edit.newSelection
            )
        case .consumeOnly:
            return
        case .passThrough:
            super.insertTab(sender)
        }
    }

    override func insertBacktab(_ sender: Any?) {
        guard isEditable, !hasMarkedText() else {
            super.insertBacktab(sender)
            return
        }
        let nsText = string as NSString
        switch EditorKeyHandler.handleBacktab(
            in: nsText,
            selection: selectedRange(),
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isCodeBoxesUpToDate
        ) {
        case .edit(let edit):
            breakUndoCoalescing()
            applyUndoSafeEdit(
                in: edit.replaceRange,
                replacement: edit.replacement,
                newSelection: edit.newSelection
            )
        case .consumeOnly:
            return
        case .passThrough:
            super.insertBacktab(sender)
        }
    }

    override func insertNewline(_ sender: Any?) {
        guard isEditable, !hasMarkedText() else {
            super.insertNewline(sender)
            return
        }
        if needsBodySeparator(at: selectedRange().location) {
            insertText("\n", replacementRange: selectedRange())
            return
        }
        guard TypingHelpers.continueLists else {
            super.insertNewline(sender)
            return
        }
        let nsText = string as NSString
        switch EditorKeyHandler.handleEnter(
            in: nsText,
            selection: selectedRange(),
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isCodeBoxesUpToDate
        ) {
        case .edit(let edit):
            breakUndoCoalescing()
            applyUndoSafeEdit(
                in: edit.replaceRange,
                replacement: edit.replacement,
                newSelection: edit.newSelection
            )
        case .consumeOnly:
            return
        case .passThrough:
            super.insertNewline(sender)
        }
    }

    // MARK: - Code Box Badge Hover & Click

    override func mouseMoved(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if let hit = hitTestCodeBoxBadge(at: point, refreshLayouts: false) {
            if hoveredCodeBoxIndex != hit.index {
                hoveredCodeBoxIndex = hit.index
                needsDisplay = true
            }
            NSCursor.pointingHand.set()
        } else {
            if hoveredCodeBoxIndex != nil {
                hoveredCodeBoxIndex = nil
                needsDisplay = true
            }
            super.mouseMoved(with: event)
        }
    }

    override func mouseExited(with event: NSEvent) {
        if hoveredCodeBoxIndex != nil {
            hoveredCodeBoxIndex = nil
            needsDisplay = true
        }
        super.mouseExited(with: event)
    }

    override func cursorUpdate(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if hitTestCodeBoxBadge(at: point, refreshLayouts: false) != nil {
            NSCursor.pointingHand.set()
        } else {
            super.cursorUpdate(with: event)
        }
    }

    override func mouseDown(with event: NSEvent) {
        dismissFloatingFormatBar()
        if isEditable, !codeBoxes.isEmpty {
            let point = convert(event.locationInWindow, from: nil)
            if let hit = hitTestCodeBoxBadge(at: point, refreshLayouts: true) {
                presentLanguagePopover(for: hit)
                return
            }
        }
        dismissLanguagePopover()
        // AppKit 在 mouseDown 內追蹤拖曳選取，放開滑鼠後才返回。
        super.mouseDown(with: event)
        showFloatingFormatBar()
    }

    private func currentCodeBoxLayouts(forceRefresh: Bool) -> [CodeBoxVisualLayout] {
        guard !codeBoxes.isEmpty else { return [] }
        let currentVisible = visibleRect
        if !forceRefresh,
           !cachedCodeBoxLayouts.isEmpty,
           cachedLayoutsVisibleRect == currentVisible
        {
            return cachedCodeBoxLayouts
        }
        let layouts = CodeBoxRenderer.computeLayouts(
            for: codeBoxes,
            in: self,
            restrictToViewport: true
        )
        cachedCodeBoxLayouts = layouts
        cachedLayoutsVisibleRect = currentVisible
        return layouts
    }

    private func hitTestCodeBoxBadge(at viewPoint: NSPoint, refreshLayouts: Bool) -> CodeBoxVisualLayout? {
        for layout in currentCodeBoxLayouts(forceRefresh: refreshLayouts) {
            if layout.badgeRect.contains(viewPoint) {
                return layout
            }
        }
        return nil
    }

    private func presentLanguagePopover(for layout: CodeBoxVisualLayout) {
        dismissLanguagePopover()

        let targetCodeBox = layout.codeBox
        let currentLanguage: String
        if targetCodeBox.isMermaid {
            currentLanguage = "mermaid"
        } else {
            currentLanguage = targetCodeBox.language ?? ""
        }

        let popover = NSPopover()
        popover.behavior = .transient
        popover.animates = true

        let contentView = CodeLanguagePopover(
            currentLanguage: currentLanguage,
            onSelect: { [weak self, weak popover] token in
                MainActor.assumeIsolated {
                    FormatPreferences.lastCodeLanguage = token
                    popover?.performClose(nil)
                    self?.languagePopover = nil
                    self?.onSelectCodeBoxLanguage?(targetCodeBox, token)
                }
            }
        )

        let hostingController = NSHostingController(rootView: contentView)
        hostingController.sizingOptions = [.preferredContentSize]
        popover.contentViewController = hostingController

        languagePopover = popover
        popover.show(relativeTo: layout.badgeRect, of: self, preferredEdge: .maxY)
    }

    // MARK: - Drawing

    override func drawBackground(in rect: NSRect) {
        editorBackgroundColor.setFill()
        rect.fill()

        if !codeBoxes.isEmpty {
            let layouts = CodeBoxRenderer.computeLayouts(
                for: codeBoxes,
                in: self,
                restrictToViewport: true
            )
            cachedCodeBoxLayouts = layouts
            cachedLayoutsVisibleRect = visibleRect
            CodeBoxRenderer.drawBackgrounds(layouts: layouts, dirtyRect: rect)
        } else {
            cachedCodeBoxLayouts = []
            cachedLayoutsVisibleRect = .zero
        }

        // `drawsBackground` 固定為 false，確保 super 只繪製選取反白、尋找標記與行內底色，不覆蓋自訂背景與程式碼方框
        super.drawBackground(in: rect)
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)

        if !codeBoxes.isEmpty {
            let layouts = currentCodeBoxLayouts(forceRefresh: false)
            CodeBoxRenderer.drawBadges(
                layouts: layouts,
                dirtyRect: dirtyRect,
                hoveredIndex: hoveredCodeBoxIndex,
                foregroundColor: badgeForegroundColor
            )
        }

        if let dropIndex = imageDropInsertionIndex,
           let indicatorRect = caretRect(atUTF16Offset: dropIndex),
           indicatorRect.intersects(dirtyRect)
        {
            insertionPointColor.setFill()
            indicatorRect.fill()
        }
    }
}

/// 將 TextKit 2 的 `NSScrollView` + `MarkdownNSTextView` 包裝為 SwiftUI 檢視
struct MarkdownEditorView: NSViewRepresentable {
    @ObservedObject var controller: EditorController
    @AppStorage("typewriterMode") private var typewriterMode = false
    var linkableNotes: [NoteSummary] = []
    var initialScrollPosition: Double = 0
    var onScrollPositionChange: ((Double) -> Void)?
    var onAppearanceChange: ((Bool) -> Void)?

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.horizontalScrollElasticity = .none
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.drawsBackground = true

        let textView = MarkdownNSTextView(usingTextLayoutManager: true)
        configurePlainTextEditor(textView)
        textView.onEffectiveAppearanceChanged = onAppearanceChange
        textView.delegate = context.coordinator
        textView.typewriterMode = typewriterMode
        textView.linkableNotes = linkableNotes

        // 起始寬度須等於可視寬度：autoresizing 只加減寬度差，起點不同會讓文字區比視窗寬而可左右捲動
        textView.frame = NSRect(origin: .zero, size: scrollView.contentSize)
        scrollView.documentView = textView

        context.coordinator.attach(
            textView: textView,
            scrollView: scrollView,
            to: controller,
            initialScrollPosition: initialScrollPosition,
            onScrollPositionChange: onScrollPositionChange
        )

        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.onScrollPositionChange = onScrollPositionChange

        guard let textView = scrollView.documentView as? MarkdownNSTextView else { return }
        textView.onEffectiveAppearanceChanged = onAppearanceChange
        textView.typewriterMode = typewriterMode
        textView.linkableNotes = linkableNotes

        if context.coordinator.controller !== controller {
            textView.clearInsertedPair()
            context.coordinator.detach()
            context.coordinator.attach(
                textView: textView,
                scrollView: scrollView,
                to: controller,
                initialScrollPosition: initialScrollPosition,
                onScrollPositionChange: onScrollPositionChange
            )
        }
    }

    static func dismantleNSView(_ scrollView: NSScrollView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor
    private func configurePlainTextEditor(_ textView: MarkdownNSTextView) {
        textView.drawsBackground = false

        // 純文字編輯器設定：停用富文本，自動替換與拼字檢查依使用者偏好套用
        textView.isRichText = false
        textView.importsGraphics = false
        textView.allowsImageEditing = false
        textView.usesFontPanel = false
        textView.usesRuler = false
        textView.isAutomaticQuoteSubstitutionEnabled = controller.smartQuotes
        textView.isAutomaticDashSubstitutionEnabled = controller.smartDashes
        textView.isAutomaticTextReplacementEnabled = false
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.isContinuousSpellCheckingEnabled = controller.spellCheck
        textView.isGrammarCheckingEnabled = false
        textView.isAutomaticDataDetectionEnabled = false
        textView.isAutomaticLinkDetectionEnabled = false
        textView.smartInsertDeleteEnabled = false

        // 啟用復原與內建尋找列
        textView.allowsUndo = true
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true

        // 垂直自動延展、水平隨視窗換行（起始 frame 在 makeNSView 依可視寬度設定）
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude
        )
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainerInset = NSSize(
            width: MarkdownNSTextView.defaultHorizontalInset,
            height: MarkdownNSTextView.defaultVerticalInset
        )
        textView.textContainer?.widthTracksTextView = true
        textView.textContainer?.containerSize = NSSize(
            width: 0,
            height: CGFloat.greatestFiniteMagnitude
        )

        // 註冊檔案網址與點陣圖拖放型別，支援拖入圖片檔至游標位置
        var draggedTypes = textView.registeredDraggedTypes
        for type: NSPasteboard.PasteboardType in [.fileURL, .png, .tiff] where !draggedTypes.contains(type) {
            draggedTypes.append(type)
        }
        textView.registerForDraggedTypes(draggedTypes)
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        @MainActor weak var controller: EditorController?
        @MainActor weak var textView: MarkdownNSTextView?
        @MainActor weak var scrollView: NSScrollView?
        @MainActor var onScrollPositionChange: ((Double) -> Void)?

        override init() {
            super.init()
        }

        @MainActor
        func attach(
            textView: MarkdownNSTextView,
            scrollView: NSScrollView,
            to controller: EditorController,
            initialScrollPosition: Double,
            onScrollPositionChange: ((Double) -> Void)?
        ) {
            self.controller = controller
            self.textView = textView
            self.scrollView = scrollView
            self.onScrollPositionChange = onScrollPositionChange
            textView.formatBarController = controller

            controller.attach(
                textView: textView,
                scrollView: scrollView,
                initialScrollPosition: initialScrollPosition
            )
        }

        @MainActor
        func detach() {
            textView?.closeLinkCompletion()
            textView?.dismissFloatingFormatBar()
            textView?.formatBarController = nil
            guard let controller else { return }
            let scrollY = controller.detach()
            onScrollPositionChange?(scrollY)
            self.controller = nil
            self.textView = nil
            self.scrollView = nil
        }

        @MainActor
        func textView(
            _ textView: NSTextView,
            shouldChangeTextIn affectedCharRange: NSRange,
            replacementString: String?
        ) -> Bool {
            controller?.isNotebookChangeLocked != true
                && self.textView?.allowsBodyEdit(in: affectedCharRange, replacement: replacementString) != false
        }

        @MainActor
        func textView(
            _ textView: NSTextView,
            shouldChangeTextInRanges affectedRanges: [NSValue],
            replacementStrings: [String]?
        ) -> Bool {
            affectedRanges.enumerated().allSatisfy { index, range in
                self.textView(
                    textView, shouldChangeTextIn: range.rangeValue,
                    replacementString: replacementStrings?[index]
                )
            }
        }

        @MainActor
        func textView(
            _ textView: NSTextView,
            willChangeSelectionFromCharacterRanges oldSelectedCharRanges: [NSValue],
            toCharacterRanges newSelectedCharRanges: [NSValue]
        ) -> [NSValue] {
            self.textView?.bodySelections(newSelectedCharRanges) ?? newSelectedCharRanges
        }

        @MainActor
        func textDidChange(_ notification: Notification) {
            controller?.handleTextDidChange()
            textView?.updateLinkCompletion(opening: true)
            textView?.centerCaretIfNeeded()
        }

        @MainActor
        func textViewDidChangeSelection(_ notification: Notification) {
            controller?.handleSelectionDidChange()
            textView?.updateLinkCompletion(opening: false)
            textView?.updateFloatingFormatBarForSelectionChange()
            textView?.centerCaretIfNeeded()
        }
    }
}
