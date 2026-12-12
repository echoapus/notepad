import SwiftUI
import UIKit

/// 將 `UITextView` 與鍵盤上方的格式輔助列包裝為 SwiftUI 檢視
struct MarkdownTextView: UIViewRepresentable {
    @ObservedObject var controller: NoteEditorController

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UITextView {
        let textView = UITextView()
        configurePlainTextEditor(textView)
        textView.delegate = context.coordinator

        let coordinator = context.coordinator
        textView.inputAccessoryView = FormatAccessoryView(
            onFormat: { [weak coordinator] command in
                coordinator?.controller?.applyFormatCommand(command)
            },
            onDismissKeyboard: { [weak textView] in
                textView?.resignFirstResponder()
            }
        )

        coordinator.attach(textView: textView, to: controller)
        return textView
    }

    func updateUIView(_ textView: UITextView, context: Context) {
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
        textView.textContainerInset = UIEdgeInsets(top: 16, left: 16, bottom: 24, right: 16)
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        weak var controller: NoteEditorController?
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

        /// 打字、貼上、聽寫都會先問這裡；同步中或協調磁碟變更期間一律拒絕
        func textView(
            _ textView: UITextView,
            shouldChangeTextIn range: NSRange,
            replacementText text: String
        ) -> Bool {
            !NoteEditorController.isSyncLocked && !(controller?.isEditingLocked ?? false)
        }

        func textViewDidChange(_ textView: UITextView) {
            controller?.handleTextDidChange()
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            controller?.handleSelectionDidChange()
        }
    }
}
