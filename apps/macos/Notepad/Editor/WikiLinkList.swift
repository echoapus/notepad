import AppKit
import SwiftUI

/// 編輯器游標下方的筆記連結候選清單
struct WikiLinkList: View {
    static let width: CGFloat = 280
    static let rowHeight: CGFloat = 26
    static let padding: CGFloat = 4

    let titles: [String]
    let selected: Int
    let onSelect: (String) -> Void

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(titles.enumerated()), id: \.element) { index, title in
                Button {
                    onSelect(title)
                } label: {
                    Text(title)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 8)
                        .frame(height: Self.rowHeight)
                        .background(
                            index == selected ? Color.accentColor.opacity(0.22) : .clear,
                            in: RoundedRectangle(cornerRadius: 5)
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Link to \(title)")
                .accessibilityAddTraits(index == selected ? .isSelected : [])
            }
        }
        .padding(Self.padding)
        .frame(width: Self.width)
        .background(Color(nsColor: .windowBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color(nsColor: .separatorColor)))
    }
}

/// 點選候選時鍵盤焦點要留在編輯器
final class WikiLinkListView: NSHostingView<WikiLinkList> {
    override var acceptsFirstResponder: Bool { false }
}
