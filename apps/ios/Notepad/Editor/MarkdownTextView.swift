import SwiftUI
import UIKit
import UniformTypeIdentifiers

enum NoteReadingLayout {
    static let horizontalMargin: CGFloat = 24
    static let topMargin: CGFloat = 16
    static let maxTextWidth: CGFloat = 680

    static func horizontalInset(for width: CGFloat) -> CGFloat {
        max(horizontalMargin, (width - maxTextWidth) / 2)
    }
}

final class ReadingTextView: UITextView {
    var hiddenBodyStart = 0
    weak var editor: NoteEditorController?
    private var insertedPair: (caret: Int, text: String)?
    private var bypassTypingHelpers = false
    private var centeringScheduled = false
    var typewriterMode = false {
        didSet {
            guard oldValue != typewriterMode else { return }
            setNeedsLayout()
            centerCaretIfNeeded()
        }
    }

    private var isUndoingOrRedoing: Bool {
        undoManager?.isUndoing == true || undoManager?.isRedoing == true
    }

    override var selectedRange: NSRange {
        get { super.selectedRange }
        set { super.selectedRange = bodySelection(newValue) }
    }

    override var selectedTextRange: UITextRange? {
        get { super.selectedTextRange }
        set {
            if let newValue, hiddenBodyStart > 0, !isUndoingOrRedoing {
                let range = offsets(of: newValue)
                let clamped = bodySelection(range)
                if range != clamped {
                    super.selectedTextRange = inputRange(for: clamped)
                    return
                }
            }
            super.selectedTextRange = newValue
        }
    }

    private func bodySelection(_ range: NSRange) -> NSRange {
        guard hiddenBodyStart > 0, !isUndoingOrRedoing else { return range }
        return NoteEditorController.clampSelection(
            range, bodyStart: hiddenBodyStart, utf16Length: textStorage.length
        )
    }

    override func selectAll(_ sender: Any?) {
        if hiddenBodyStart > 0 {
            selectedRange = NSRange(location: hiddenBodyStart, length: textStorage.length - hiddenBodyStart)
        } else {
            super.selectAll(sender)
        }
    }

    override func copy(_ sender: Any?) {
        clampCurrentSelection()
        super.copy(sender)
    }

    override func cut(_ sender: Any?) {
        guard isEditable else { return }
        clampCurrentSelection()
        super.cut(sender)
        editor?.handleTextDidChange()
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), isEditable, editor?.canImportImages == true,
           UIPasteboard.general.hasImages {
            return true
        }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        guard isEditable else { return }
        clampCurrentSelection()
        bypassTypingHelpers = true
        defer { bypassTypingHelpers = false }
        let pasteboard = UIPasteboard.general
        let plainText = pasteboard.string ?? ""
        if markedTextRange == nil {
            let range = selectedRange
            guard allowsEdit(in: range), range.location <= textStorage.length,
                  range.length <= textStorage.length - range.location else { return }
            let replacement: String?
            if TypingHelpers.pasteURLsAsLinks,
               let link = TypingHelpers.linkPaste(
                   plainText: plainText.isEmpty ? (pasteboard.url?.absoluteString ?? "") : plainText,
                   selection: (textStorage.string as NSString).substring(with: range)
               ) {
                replacement = link
            } else if pasteboard.contains(pasteboardTypes: ["public.html"]) {
                let html = pasteboard.value(forPasteboardType: "public.html") as? String
                    ?? pasteboard.data(forPasteboardType: "public.html").flatMap { String(data: $0, encoding: .utf8) }
                    ?? ""
                replacement = TypingHelpers.webPaste(html: html, plainText: plainText)
            } else {
                replacement = nil
            }
            if let replacement, !replacement.isEmpty {
                insertedPair = nil
                insertText(replacement)
                return
            }
            if plainText.isEmpty, let editor,
               let image = Self.pasteImage(from: pasteboard) {
                guard editor.canImportImages else { return }
                editor.importImages { [image] in [image] }
                return
            }
            if replacement != nil { return }
        }
        if needsSeparator(at: selectedRange.location), !plainText.isEmpty {
            insertText(plainText)
        } else {
            super.paste(sender)
            editor?.handleTextDidChange()
        }
    }

    private static func pasteImage(from pasteboard: UIPasteboard) -> ImportedImage? {
        let identifiers = ["com.compuserve.gif", "org.webmproject.webp", "public.svg-image",
                           "public.heic", "public.heif", "public.png", "public.jpeg", "public.tiff",
                           "com.microsoft.bmp"]
        for identifier in identifiers {
            if let ext = UTType(identifier)?.preferredFilenameExtension,
               let data = pasteboard.data(forPasteboardType: identifier), !data.isEmpty {
                return ImportedImage(data: data, ext: ext)
            }
        }
        if let data = pasteboard.image?.pngData() {
            return ImportedImage(data: data, ext: "png")
        }
        return nil
    }

    override func deleteBackward() {
        clampCurrentSelection()
        if hiddenBodyStart > 0, markedTextRange == nil,
           selectedRange == NSRange(location: hiddenBodyStart, length: 0) {
            return
        }
        if applyTypingHelper(input: "", range: selectedRange) { return }
        super.deleteBackward()
        editor?.handleTextDidChange()
    }

    override func insertText(_ text: String) {
        let range = markedTextRange.map { offsets(of: $0) } ?? selectedRange
        guard allowsEdit(in: range) else { return }
        if applyTypingHelper(input: text, range: range) { return }
        prepareBodyTyping(at: range.location)
        let previousBypass = bypassTypingHelpers
        bypassTypingHelpers = true
        defer { bypassTypingHelpers = previousBypass }
        super.insertText(separator(before: text, at: range.location) + text)
        editor?.handleTextDidChange()
    }

    private func applyTypingHelper(input: String, range: NSRange) -> Bool {
        guard !bypassTypingHelpers, !isUndoingOrRedoing, markedTextRange == nil,
              isEditable, let editor, editor.isLoaded, !editor.isEditingLocked,
              !editor.isApplyingProgrammaticText, range.location >= hiddenBodyStart else { return false }
        let current = textStorage.string as NSString
        let edit: EditorKeyEdit?
        if input == "\n", TypingHelpers.continueLists, !needsSeparator(at: range.location) {
            let line = current.lineRange(for: NSRange(location: range.location, length: 0))
            let preceding = NSRange(location: hiddenBodyStart, length: max(0, line.location - hiddenBodyStart))
            guard !WikiLinkCompletion.isInFence(current.substring(with: preceding)) else { return false }
            edit = TypingHelpers.listContinuation(in: current, selection: range)
        } else if TypingHelpers.autoPair {
            let caret = insertedPair.flatMap { $0.text.utf8.elementsEqual((current as String).utf8) ? $0.caret : nil }
            edit = TypingHelpers.pairEdit(in: current, selection: range, bodyStart: hiddenBodyStart,
                                          input: input, insertedPairCaret: caret)
        } else {
            edit = nil
        }
        guard let edit, edit.replaceRange.location >= hiddenBodyStart else { return false }
        bypassTypingHelpers = true
        defer { bypassTypingHelpers = false }
        insertedPair = nil
        editor.apply(TextEdit(
            start: UInt32(edit.replaceRange.location), end: UInt32(NSMaxRange(edit.replaceRange)),
            newText: edit.replacement, selStart: UInt32(edit.newSelection.location),
            selEnd: UInt32(NSMaxRange(edit.newSelection))
        ))
        if edit.replaceRange.length == 0, edit.replacement.utf16.count == 2, input.utf16.count == 1,
           input != "\n" {
            insertedPair = (selectedRange.location, textStorage.string)
        }
        (delegate as? MarkdownTextView.Coordinator)?.updateLinkCompletion(opening: true)
        centerCaretIfNeeded()
        return true
    }

    override func replace(_ range: UITextRange, withText text: String) {
        if editor?.isApplyingProgrammaticText == true {
            super.replace(range, withText: text)
            return
        }
        let rangeOffsets = offsets(of: range)
        guard allowsEdit(in: rangeOffsets) else { return }
        prepareBodyTyping(at: rangeOffsets.location)
        let previousBypass = bypassTypingHelpers
        bypassTypingHelpers = true
        defer { bypassTypingHelpers = previousBypass }
        super.replace(range, withText: separator(before: text, at: rangeOffsets.location) + text)
        editor?.handleTextDidChange()
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        insertedPair = nil
        let range = markedTextRange.map { offsets(of: $0) } ?? self.selectedRange
        guard allowsEdit(in: range) else { return }
        prepareBodyTyping(at: range.location)
        let previousBypass = bypassTypingHelpers
        bypassTypingHelpers = true
        defer { bypassTypingHelpers = previousBypass }
        if let markedText, !markedText.isEmpty, needsSeparator(at: range.location) {
            // 提交分隔換行後，輸入法的組字範圍才不會包含它。
            super.insertText("\n")
            editor?.handleTextDidChange()
            guard !needsSeparator(at: range.location) else { return }
        }
        super.setMarkedText(markedText, selectedRange: selectedRange)
    }

    override func unmarkText() {
        super.unmarkText()
        editor?.handleTextDidChange()
    }

    func shouldChangeText(in range: NSRange, replacement: String) -> Bool {
        guard allowsEdit(in: range) else { return false }
        guard !isUndoingOrRedoing, editor?.isApplyingProgrammaticText != true else { return true }
        if range == selectedRange, !replacement.isEmpty,
           applyTypingHelper(input: replacement, range: range) { return false }
        if replacement.isEmpty, range.length == 1, selectedRange.length == 0,
           NSMaxRange(range) == selectedRange.location,
           applyTypingHelper(input: "", range: selectedRange) { return false }
        prepareBodyTyping(at: range.location)
        if !separator(before: replacement, at: range.location).isEmpty, let input = inputRange(for: range) {
            // 聽寫或系統替換可直接透過 delegate 送出文字。
            replace(input, withText: replacement)
            editor?.handleTextDidChange()
            return false
        }
        return true
    }

    private func allowsEdit(in range: NSRange) -> Bool {
        if editor?.isApplyingProgrammaticText == true { return true }
        guard isEditable, editor?.isEditingLocked != true else { return false }
        return isUndoingOrRedoing || (range.location >= hiddenBodyStart && range.location != NSNotFound)
    }

    private func prepareBodyTyping(at location: Int) {
        if hiddenBodyStart > 0, location == hiddenBodyStart, markedTextRange == nil {
            editor?.applyTypingAttributes()
        }
    }

    private func separator(before text: String, at location: Int) -> String {
        NoteEditorController.bodySeparator(
            before: text, at: location, bodyStart: hiddenBodyStart, in: textStorage.string as NSString
        )
    }

    private func needsSeparator(at location: Int) -> Bool {
        NoteEditorController.needsBodySeparator(
            at: location, bodyStart: hiddenBodyStart, in: textStorage.string as NSString
        )
    }

    private func offsets(of range: UITextRange) -> NSRange {
        let start = offset(from: beginningOfDocument, to: range.start)
        let end = offset(from: beginningOfDocument, to: range.end)
        return NSRange(location: start, length: end - start)
    }

    private func inputRange(for range: NSRange) -> UITextRange? {
        guard let start = position(from: beginningOfDocument, offset: range.location),
              let end = position(from: beginningOfDocument, offset: NSMaxRange(range)) else { return nil }
        return textRange(from: start, to: end)
    }

    private func clampCurrentSelection() {
        let clamped = bodySelection(selectedRange)
        if selectedRange != clamped { selectedRange = clamped }
    }

    func textDidChange() {
        insertedPair = nil
        centerCaretIfNeeded()
    }

    func centerCaretIfNeeded() {
        guard typewriterMode, isEditable, isFirstResponder, markedTextRange == nil,
              !centeringScheduled else { return }
        centeringScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.centeringScheduled = false
            guard self.typewriterMode, self.isEditable, self.isFirstResponder,
                  self.markedTextRange == nil, let position = self.selectedTextRange?.end else { return }
            self.layoutIfNeeded()
            let caret = self.caretRect(for: position)
            let inset = self.adjustedContentInset
            let visibleHeight = self.bounds.height - inset.top - inset.bottom
            let target = caret.midY - visibleHeight / 2 - inset.top
            let maximum = max(-inset.top, self.contentSize.height - self.bounds.height + inset.bottom)
            self.setContentOffset(CGPoint(x: self.contentOffset.x, y: min(maximum, max(-inset.top, target))), animated: false)
        }
    }

    override func layoutSubviews() {
        // 調整文字容器的邊距，讓捲動區維持完整寬度。
        let margin = NoteReadingLayout.horizontalInset(for: bounds.width)
        let halfHeight = typewriterMode ? max(0, bounds.height - adjustedContentInset.top - adjustedContentInset.bottom) / 2 : 0
        let insets = UIEdgeInsets(top: max(NoteReadingLayout.topMargin, halfHeight),
                                  left: margin, bottom: max(24, halfHeight), right: margin)
        if textContainerInset != insets {
            textContainerInset = insets
            centerCaretIfNeeded()
        }
        super.layoutSubviews()
    }
}

/// 將 `UITextView` 與鍵盤上方的格式輔助列包裝為 SwiftUI 檢視
struct MarkdownTextView: UIViewRepresentable {
    @ObservedObject var controller: NoteEditorController
    @AppStorage("typewriterMode") private var typewriterMode = false
    let linkableNotes: [NoteSummary]
    let palette: EditorPalette
    var onBeginEditing: (() -> Void)? = nil

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UITextView {
        let textView = ReadingTextView()
        configurePlainTextEditor(textView)
        textView.typewriterMode = typewriterMode
        textView.delegate = context.coordinator

        let coordinator = context.coordinator
        let accessory = FormatAccessoryView(
            onFormat: { [weak coordinator] command in
                coordinator?.controller?.applyFormatCommand(command)
            },
            onDismissKeyboard: { [weak textView] in
                textView?.resignFirstResponder()
            },
            onSelectLink: { [weak coordinator] title in
                coordinator?.insertLink(title)
            }
        )
        accessory.applyPalette(palette)
        textView.inputAccessoryView = accessory

        coordinator.linkableNotes = linkableNotes
        coordinator.onBeginEditing = onBeginEditing
        coordinator.attach(textView: textView, to: controller)
        return textView
    }

    func updateUIView(_ textView: UITextView, context: Context) {
        (textView as? ReadingTextView)?.typewriterMode = typewriterMode
        (textView.inputAccessoryView as? FormatAccessoryView)?.applyPalette(palette)
        context.coordinator.linkableNotes = linkableNotes
        context.coordinator.onBeginEditing = onBeginEditing
        if context.coordinator.controller !== controller {
            (textView as? ReadingTextView)?.textDidChange()
            context.coordinator.detach()
            context.coordinator.attach(textView: textView, to: controller)
        }
    }

    static func dismantleUIView(_ textView: UITextView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor
    private func configurePlainTextEditor(_ textView: UITextView) {
        textView.isEditable = controller.isLoaded && !controller.isEditingLocked
        textView.isSelectable = true
        textView.isScrollEnabled = true
        textView.alwaysBounceVertical = true
        textView.keyboardDismissMode = .interactive
        textView.allowsEditingTextAttributes = false
        textView.smartQuotesType = .no
        textView.smartDashesType = .no
        textView.smartInsertDeleteType = .no
        textView.autocapitalizationType = .sentences
        textView.autocorrectionType = .default
        textView.spellCheckingType = .default
        textView.adjustsFontForContentSizeCategory = false
        textView.textContainer.lineFragmentPadding = 0
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        weak var controller: NoteEditorController?
        var linkableNotes: [NoteSummary] = []
        var onBeginEditing: (() -> Void)?
        private var linkQuery: NSRange?
        private weak var textView: UITextView?

        func attach(textView: UITextView, to controller: NoteEditorController) {
            self.textView = textView
            self.controller = controller
            controller.attach(textView: textView)
        }

        func detach() {
            if let textView, let controller {
                controller.detach(textView: textView)
            }
            self.textView = nil
            self.controller = nil
        }

        /// 打字、貼上、聽寫都會先問這裡；協調磁碟變更期間暫停編輯
        func textView(
            _ textView: UITextView,
            shouldChangeTextIn range: NSRange,
            replacementText text: String
        ) -> Bool {
            if let textView = textView as? ReadingTextView {
                return textView.shouldChangeText(in: range, replacement: text)
            }
            return !(controller?.isEditingLocked ?? false)
        }

        func textViewDidChange(_ textView: UITextView) {
            controller?.handleTextDidChange()
            (textView as? ReadingTextView)?.textDidChange()
            updateLinkCompletion(opening: true)
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            (textView as? ReadingTextView)?.centerCaretIfNeeded()
            onBeginEditing?()
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            controller?.handleSelectionDidChange()
            (textView as? ReadingTextView)?.centerCaretIfNeeded()
            updateLinkCompletion(opening: false)
        }

        /// 輸入 `[[` 後以候選標題取代鍵盤上方的格式列；只移動游標時不會新開
        fileprivate func updateLinkCompletion(opening: Bool) {
            guard opening || linkQuery != nil, let textView else { return }
            var titles: [String] = []
            linkQuery = nil
            let text = (textView.text ?? "") as NSString
            let caret = textView.selectedRange
            if textView.markedTextRange == nil, caret.length == 0,
               let query = WikiLinkCompletion.queryRange(in: text, caret: caret.location)
            {
                titles = WikiLinkCompletion.titles(for: text.substring(with: query), in: linkableNotes)
                if !titles.isEmpty { linkQuery = query }
            }
            (textView.inputAccessoryView as? FormatAccessoryView)?.showLinkTitles(titles)
        }

        func insertLink(_ title: String) {
            guard let linkQuery, let textView, textView.markedTextRange == nil else { return }
            controller?.apply(WikiLinkCompletion.edit(
                title: title, query: linkQuery, in: (textView.text ?? "") as NSString
            ))
            updateLinkCompletion(opening: false)
        }
    }
}
