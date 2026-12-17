import SwiftUI
import UIKit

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

    override func paste(_ sender: Any?) {
        guard isEditable else { return }
        clampCurrentSelection()
        if needsSeparator(at: selectedRange.location),
           let plainText = UIPasteboard.general.string, !plainText.isEmpty {
            insertText(plainText)
        } else {
            super.paste(sender)
            editor?.handleTextDidChange()
        }
    }

    override func deleteBackward() {
        clampCurrentSelection()
        if hiddenBodyStart > 0, markedTextRange == nil,
           selectedRange == NSRange(location: hiddenBodyStart, length: 0) {
            return
        }
        super.deleteBackward()
        editor?.handleTextDidChange()
    }

    override func insertText(_ text: String) {
        let range = markedTextRange.map { offsets(of: $0) } ?? selectedRange
        guard allowsEdit(in: range) else { return }
        prepareBodyTyping(at: range.location)
        super.insertText(separator(before: text, at: range.location) + text)
        editor?.handleTextDidChange()
    }

    override func replace(_ range: UITextRange, withText text: String) {
        if editor?.isApplyingProgrammaticText == true {
            super.replace(range, withText: text)
            return
        }
        let rangeOffsets = offsets(of: range)
        guard allowsEdit(in: rangeOffsets) else { return }
        prepareBodyTyping(at: rangeOffsets.location)
        super.replace(range, withText: separator(before: text, at: rangeOffsets.location) + text)
        editor?.handleTextDidChange()
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        let range = markedTextRange.map { offsets(of: $0) } ?? self.selectedRange
        guard allowsEdit(in: range) else { return }
        prepareBodyTyping(at: range.location)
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

    override func layoutSubviews() {
        // 調整文字容器的邊距，讓捲動區維持完整寬度。
        let margin = NoteReadingLayout.horizontalInset(for: bounds.width)
        let insets = UIEdgeInsets(top: NoteReadingLayout.topMargin, left: margin, bottom: 24, right: margin)
        if textContainerInset != insets {
            textContainerInset = insets
        }
        super.layoutSubviews()
    }
}

/// 將 `UITextView` 與鍵盤上方的格式輔助列包裝為 SwiftUI 檢視
struct MarkdownTextView: UIViewRepresentable {
    @ObservedObject var controller: NoteEditorController
    let linkableNotes: [NoteSummary]
    let palette: EditorPalette
    var onBeginEditing: (() -> Void)? = nil

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UITextView {
        let textView = ReadingTextView()
        configurePlainTextEditor(textView)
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
        (textView.inputAccessoryView as? FormatAccessoryView)?.applyPalette(palette)
        context.coordinator.linkableNotes = linkableNotes
        context.coordinator.onBeginEditing = onBeginEditing
        if context.coordinator.controller !== controller {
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
            updateLinkCompletion(opening: true)
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            onBeginEditing?()
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            controller?.handleSelectionDidChange()
            updateLinkCompletion(opening: false)
        }

        /// 輸入 `[[` 後以候選標題取代鍵盤上方的格式列；只移動游標時不會新開
        private func updateLinkCompletion(opening: Bool) {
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
