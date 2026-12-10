import UIKit

/// 鍵盤上方的 Markdown 格式輔助工具列：可水平捲動的格式按鈕列與收起鍵盤按鈕
@MainActor
final class FormatAccessoryView: UIInputView, UIInputViewAudioFeedback {
    private enum ItemLabel {
        case symbol(String)
        case text(String)
    }

    private struct FormatItem {
        let label: ItemLabel
        let accessibilityLabel: String
        let command: FormatCommand
    }

    private static let barHeight: CGFloat = 44

    private static let items: [FormatItem] = [
        FormatItem(label: .symbol("bold"), accessibilityLabel: "粗體", command: .bold),
        FormatItem(label: .symbol("italic"), accessibilityLabel: "斜體", command: .italic),
        FormatItem(label: .symbol("strikethrough"), accessibilityLabel: "刪除線", command: .strikethrough),
        FormatItem(
            label: .symbol("chevron.left.forwardslash.chevron.right"),
            accessibilityLabel: "行內程式碼",
            command: .inlineCode
        ),
        FormatItem(label: .text("H1"), accessibilityLabel: "標題 1", command: .heading(level: 1)),
        FormatItem(label: .text("H2"), accessibilityLabel: "標題 2", command: .heading(level: 2)),
        FormatItem(label: .text("H3"), accessibilityLabel: "標題 3", command: .heading(level: 3)),
        FormatItem(label: .symbol("list.bullet"), accessibilityLabel: "項目清單", command: .bulletList),
        FormatItem(label: .symbol("list.number"), accessibilityLabel: "編號清單", command: .numberedList),
        FormatItem(label: .symbol("checklist"), accessibilityLabel: "待辦清單", command: .taskList),
        FormatItem(label: .symbol("text.quote"), accessibilityLabel: "引用", command: .quote),
        FormatItem(label: .symbol("link"), accessibilityLabel: "插入連結", command: .link),
        FormatItem(label: .symbol("curlybraces"), accessibilityLabel: "插入程式碼區塊", command: .codeBlock(language: "")),
        FormatItem(label: .symbol("tablecells"), accessibilityLabel: "插入表格", command: .table(rows: 3, cols: 3)),
    ]

    var onFormat: (FormatCommand) -> Void
    var onDismissKeyboard: () -> Void

    var enableInputClicksWhenVisible: Bool { true }

    init(
        onFormat: @escaping (FormatCommand) -> Void,
        onDismissKeyboard: @escaping () -> Void
    ) {
        self.onFormat = onFormat
        self.onDismissKeyboard = onDismissKeyboard
        super.init(
            frame: CGRect(x: 0, y: 0, width: 0, height: Self.barHeight),
            inputViewStyle: .keyboard
        )
        autoresizingMask = [.flexibleWidth]
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setupLayout() {
        let topBorder = UIView()
        topBorder.backgroundColor = .separator
        topBorder.translatesAutoresizingMaskIntoConstraints = false

        let scrollView = UIScrollView()
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.alwaysBounceHorizontal = true
        scrollView.contentInset = UIEdgeInsets(top: 0, left: 6, bottom: 0, right: 6)
        scrollView.translatesAutoresizingMaskIntoConstraints = false

        let stackView = UIStackView()
        stackView.axis = .horizontal
        stackView.alignment = .center
        stackView.spacing = 2
        stackView.translatesAutoresizingMaskIntoConstraints = false

        for item in Self.items {
            stackView.addArrangedSubview(makeFormatButton(for: item))
        }

        let divider = UIView()
        divider.backgroundColor = .separator
        divider.translatesAutoresizingMaskIntoConstraints = false

        let dismissButton = makeDismissButton()

        scrollView.addSubview(stackView)
        addSubview(topBorder)
        addSubview(scrollView)
        addSubview(divider)
        addSubview(dismissButton)

        let hairline: CGFloat = 0.5
        NSLayoutConstraint.activate([
            topBorder.topAnchor.constraint(equalTo: topAnchor),
            topBorder.leadingAnchor.constraint(equalTo: leadingAnchor),
            topBorder.trailingAnchor.constraint(equalTo: trailingAnchor),
            topBorder.heightAnchor.constraint(equalToConstant: hairline),

            scrollView.topAnchor.constraint(equalTo: topBorder.bottomAnchor),
            scrollView.bottomAnchor.constraint(equalTo: bottomAnchor),
            scrollView.leadingAnchor.constraint(equalTo: safeAreaLayoutGuide.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: divider.leadingAnchor),

            stackView.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            stackView.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            stackView.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            stackView.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            stackView.heightAnchor.constraint(equalTo: scrollView.frameLayoutGuide.heightAnchor),

            divider.widthAnchor.constraint(equalToConstant: hairline),
            divider.heightAnchor.constraint(equalToConstant: 22),
            divider.centerYAnchor.constraint(equalTo: centerYAnchor),
            divider.trailingAnchor.constraint(equalTo: dismissButton.leadingAnchor, constant: -4),

            dismissButton.centerYAnchor.constraint(equalTo: centerYAnchor),
            dismissButton.trailingAnchor.constraint(equalTo: safeAreaLayoutGuide.trailingAnchor, constant: -6),
            dismissButton.widthAnchor.constraint(greaterThanOrEqualToConstant: 38),
            dismissButton.heightAnchor.constraint(equalToConstant: 34),
        ])
    }

    private func makeFormatButton(for item: FormatItem) -> UIButton {
        var config = UIButton.Configuration.plain()
        config.baseForegroundColor = .label
        config.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 8, bottom: 6, trailing: 8)

        switch item.label {
        case .symbol(let name):
            let symbolConfig = UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)
            config.image = UIImage(systemName: name, withConfiguration: symbolConfig)
        case .text(let title):
            config.attributedTitle = AttributedString(
                title,
                attributes: AttributeContainer([.font: UIFont.systemFont(ofSize: 14, weight: .semibold)])
            )
        }

        let command = item.command
        let button = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in
            UIDevice.current.playInputClick()
            self?.onFormat(command)
        })
        button.accessibilityLabel = item.accessibilityLabel
        button.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            button.widthAnchor.constraint(greaterThanOrEqualToConstant: 36),
            button.heightAnchor.constraint(equalToConstant: 34),
        ])
        return button
    }

    private func makeDismissButton() -> UIButton {
        var config = UIButton.Configuration.plain()
        config.baseForegroundColor = .label
        config.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 8, bottom: 6, trailing: 8)
        let symbolConfig = UIImage.SymbolConfiguration(pointSize: 16, weight: .medium)
        config.image = UIImage(systemName: "keyboard.chevron.compact.down", withConfiguration: symbolConfig)

        let button = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in
            UIDevice.current.playInputClick()
            self?.onDismissKeyboard()
        })
        button.accessibilityLabel = "收起鍵盤"
        button.translatesAutoresizingMaskIntoConstraints = false
        return button
    }
}
