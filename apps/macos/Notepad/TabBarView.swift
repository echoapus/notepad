import SwiftUI

struct TabBarView: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        HStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 0) {
                        ForEach(appState.tabs) { tab in
                            TabItemView(
                                tab: tab,
                                isSelected: appState.selectedTabID == tab.id,
                                onSelect: {
                                    appState.selectTab(id: tab.id)
                                },
                                onClose: {
                                    appState.closeTab(id: tab.id)
                                },
                                onDropPayload: { payloads in
                                    handleDrop(payloads: payloads, ontoTabID: tab.id)
                                }
                            )
                            .id(tab.id)

                            Divider()
                                .frame(height: 18)
                        }
                    }
                }
                .onChange(of: appState.selectedTabID, initial: true) { _, selectedID in
                    if let selectedID {
                        proxy.scrollTo(selectedID)
                    }
                }
            }

            Divider()
                .frame(height: 20)

            Button {
                appState.createNote()
            } label: {
                Image(systemName: "plus")
                    .font(.callout)
                    .frame(width: 30, height: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(Color.secondary)
            .help("新增筆記 (⌘N)")
            .accessibilityLabel("新增筆記")

            Button {
                appState.createBoard()
            } label: {
                Image(systemName: "rectangle.split.3x1")
                    .font(.callout)
                    .frame(width: 30, height: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(Color.secondary)
            .help("新增看板 (⌘⇧N)")
            .accessibilityLabel("新增看板")
        }
        .frame(height: 34)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private func handleDrop(payloads: [String], ontoTabID targetTabID: String) -> Bool {
        var handled = false
        for payload in payloads {
            if let sourceTabID = DragPayload.parseTabID(from: payload) {
                appState.moveTab(fromID: sourceTabID, toID: targetTabID)
                handled = true
            } else if let noteID = DragPayload.parseNoteID(from: payload) {
                appState.openNote(id: noteID)
                handled = true
            }
        }
        return handled
    }
}

private struct TabItemView: View {
    let tab: NoteTab
    let isSelected: Bool
    let onSelect: () -> Void
    let onClose: () -> Void
    let onDropPayload: ([String]) -> Bool

    @State private var isHovered: Bool = false
    @State private var isDropTargeted: Bool = false

    private var displayTitle: String {
        tab.title.isEmpty ? "未命名筆記" : tab.title
    }

    var body: some View {
        HStack(spacing: 6) {
            // 不用 Button：macOS 的 Button 會吃掉滑鼠拖曳，分頁拖不起來
            HStack(spacing: 6) {
                if tab.mode == .preview {
                    Image(systemName: "eye")
                        .font(.caption2)
                        .accessibilityHidden(true)
                        .foregroundStyle(Color.secondary)
                } else if tab.mode == .board {
                    Image(systemName: "rectangle.split.3x1")
                        .font(.caption2)
                        .accessibilityHidden(true)
                        .foregroundStyle(Color.secondary)
                }

                Text(displayTitle)
                    .font(.callout)
                    .foregroundStyle(isSelected ? Color.primary : Color.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .padding(.leading, 12)
            .frame(minWidth: 62, maxHeight: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture(perform: onSelect)
            // 開啟「鍵盤導覽」時可用 Tab 移到此分頁、空白鍵選取（與原本 Button 相同）
            .focusable(interactions: .activate)
            .onKeyPress(.space) {
                onSelect()
                return .handled
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel(displayTitle)
            .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { onSelect() }

            Button {
                onClose()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(Color.secondary)
                    .frame(width: 20, height: 20)
                    .contentShape(Rectangle())
                    .background(
                        Circle()
                            .fill(isHovered ? Color.primary.opacity(0.08) : Color.clear)
                    )
            }
            .buttonStyle(.plain)
            .opacity(isSelected || isHovered ? 1 : 0.45)
            .help("關閉分頁 (⌘W)")
            .accessibilityLabel("關閉「\(displayTitle)」分頁")
        }
        .padding(.trailing, 8)
        .frame(minWidth: 96, maxWidth: 200, minHeight: 34, maxHeight: 34)
        .contentShape(Rectangle())
        .background(backgroundColor)
        .overlay(alignment: .bottom) {
            Rectangle()
                .fill(isSelected ? Color.accentColor : Color.clear)
                .frame(height: 2)
        }
        .overlay(alignment: .leading) {
            Rectangle()
                .fill(isDropTargeted ? Color.accentColor : Color.clear)
                .frame(width: 2)
        }
        .help(displayTitle)
        .onHover { hovering in
            isHovered = hovering
        }
        .draggable(DragPayload.tab(tab.id)) {
            Text(displayTitle)
                .font(.callout)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .dropDestination(for: String.self) { items, _ in
            onDropPayload(items)
        } isTargeted: { targeted in
            isDropTargeted = targeted
        }
    }

    private var backgroundColor: Color {
        if isDropTargeted {
            return Color.accentColor.opacity(0.14)
        }
        if isSelected {
            return Color(nsColor: .textBackgroundColor)
        }
        if isHovered {
            return Color.primary.opacity(0.05)
        }
        return Color.clear
    }
}
