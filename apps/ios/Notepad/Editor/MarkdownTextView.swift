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

private final class ReadingTextView: UITextView {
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
        coordinator.attach(textView: textView, to: controller)
        return textView
    }

    func updateUIView(_ textView: UITextView, context: Context) {
        (textView.inputAccessoryView as? FormatAccessoryView)?.applyPalette(palette)
        context.coordinator.linkableNotes = linkableNotes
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
            !(controller?.isEditingLocked ?? false)
        }

        func textViewDidChange(_ textView: UITextView) {
            controller?.handleTextDidChange()
            updateLinkCompletion(opening: true)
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
