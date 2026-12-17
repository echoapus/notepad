import SwiftUI

struct TabBarView: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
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
                    }
                }
                .padding(.horizontal, 8)
            }
            .onChange(of: appState.selectedTabID, initial: true) { _, selectedID in
                if let selectedID {
                    proxy.scrollTo(selectedID)
                }
            }
        }
        .frame(height: 34)
        .padding(.vertical, 4)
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
        tab.title.isEmpty ? "Untitled Note" : tab.title
    }

    var body: some View {
        HStack(spacing: 6) {
            // 不用 Button：macOS 的 Button 會吃掉滑鼠拖曳，分頁拖不起來
            HStack(spacing: 6) {
                if let icon = tab.mode.shortcutIcon ?? (tab.mode == .preview ? "eye" : nil)
                    ?? (tab.mode == .board ? "rectangle.split.3x1" : nil) {
                    Image(systemName: icon)
                        .font(.caption2)
                        .accessibilityHidden(true)
                        .foregroundStyle(Color("SidebarMuted"))
                }

                Text(displayTitle)
                    .font(.callout)
                    .foregroundStyle(isSelected ? Color("SidebarInk") : Color("SidebarMuted"))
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
                    .foregroundStyle(Color("SidebarMuted"))
                    .frame(width: 20, height: 20)
                    .contentShape(Rectangle())
                    .background(
                        Circle()
                            .fill(isHovered ? Color.primary.opacity(0.08) : Color.clear)
                    )
            }
            .buttonStyle(.plain)
            .opacity(isSelected || isHovered ? 1 : 0.45)
            .help("Close Tab (⌘W)")
            .accessibilityLabel("Close “\(displayTitle)” Tab")
        }
        .padding(.trailing, 8)
        .frame(minWidth: 96, maxWidth: 200, minHeight: 34, maxHeight: 34)
        .contentShape(Rectangle())
        .background(backgroundColor, in: RoundedRectangle(cornerRadius: 6))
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
            return Color("SidebarSelection")
        }
        if isHovered {
            return Color.primary.opacity(0.05)
        }
        return Color.clear
    }
}
