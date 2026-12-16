import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// 格式工具列共用偏好設定
enum FormatPreferences {
    static let lastCodeLanguageKey = "lastCodeLanguage"

    static var lastCodeLanguage: String {
        get {
            UserDefaults.standard.string(forKey: lastCodeLanguageKey) ?? ""
        }
        set {
            UserDefaults.standard.set(newValue, forKey: lastCodeLanguageKey)
        }
    }
}

private struct CodeLanguageItem: Identifiable, Hashable {
    let id: String
    let name: String
    let token: String
}

/// 快取來自核心 `listLanguages()` 的程式語言清單，避免每次開啟選單重複跨 FFI 查詢
@MainActor
private enum CodeLanguageCatalog {
    private static var cached: [CodeLanguageItem]?

    static func load() async -> [CodeLanguageItem] {
        if let cached {
            return cached
        }
        let options = await Task.detached(priority: .userInitiated) {
            listLanguages()
        }.value
        let items = options.enumerated().map { index, option in
            CodeLanguageItem(
                id: "\(index):\(option.token):\(option.name)",
                name: option.name,
                token: option.token
            )
        }
        cached = items
        return items
    }
}

/// 編輯模式上方的 Markdown 格式工具列（ARCHITECTURE 3.2、3.4）
struct FormatToolbar: View {
    @EnvironmentObject private var syncController: SyncController
    @ObservedObject var controller: EditorController
    let isKanban: Bool
    let onSelectMode: (TabMode) -> Void

    init(
        controller: EditorController,
        isKanban: Bool = false,
        onSelectMode: @escaping (TabMode) -> Void
    ) {
        self.controller = controller
        self.isKanban = isKanban
        self.onSelectMode = onSelectMode
    }

    @State private var isShowingTablePopover: Bool = false
    @State private var tableRows: Int = 3
    @State private var tableCols: Int = 3
    @State private var isShowingCodeLanguagePopover: Bool = false

    private var isDisabled: Bool {
        !controller.isLoaded
    }

    var body: some View {
        HStack(spacing: 8) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    // 文字樣式群組：[B][I][S][</>]
                    HStack(spacing: 2) {
                        FormatIconButton(
                            systemImage: "bold",
                            accessibilityLabel: "Bold",
                            helpText: "Bold (⌘B)",
                            isActive: controller.formatState.bold,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.bold)
                        }

                        FormatIconButton(
                            systemImage: "italic",
                            accessibilityLabel: "Italic",
                            helpText: "Italic (⌘I)",
                            isActive: controller.formatState.italic,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.italic)
                        }

                        FormatIconButton(
                            systemImage: "strikethrough",
                            accessibilityLabel: "Strikethrough",
                            helpText: "Strikethrough (⌘⇧X)",
                            isActive: controller.formatState.strikethrough,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.strikethrough)
                        }

                        FormatIconButton(
                            systemImage: "chevron.left.forwardslash.chevron.right",
                            accessibilityLabel: "Inline Code",
                            helpText: "Inline Code (⌘⇧I)",
                            isActive: controller.formatState.inlineCode,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.inlineCode)
                        }
                    }

                    ToolbarSectionDivider()

                    // 標題下拉選單：[H▾]
                    HeadingMenuButton(
                        headingLevel: controller.formatState.heading,
                        isDisabled: isDisabled
                    ) { level in
                        controller.applyFormatCommand(.heading(level: level))
                    }

                    ToolbarSectionDivider()

                    // 段落清單與引用群組：[•][1.][☑][❝]
                    HStack(spacing: 2) {
                        FormatIconButton(
                            systemImage: "list.bullet",
                            accessibilityLabel: "Bulleted List",
                            helpText: "Bulleted List",
                            isActive: controller.formatState.list == .bullet,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.bulletList)
                        }

                        FormatIconButton(
                            systemImage: "list.number",
                            accessibilityLabel: "Numbered List",
                            helpText: "Numbered List",
                            isActive: controller.formatState.list == .numbered,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.numberedList)
                        }

                        FormatIconButton(
                            systemImage: "checklist",
                            accessibilityLabel: "Todo List",
                            helpText: "Todo List",
                            isActive: controller.formatState.list == .task,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.taskList)
                        }

                        FormatIconButton(
                            systemImage: "text.quote",
                            accessibilityLabel: "Block Quote",
                            helpText: "Block Quote",
                            isActive: controller.formatState.quote,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.quote)
                        }
                    }

                    ToolbarSectionDivider()

                    // 插入元素群組：[🔗][🖼][▦][{ }][◇]
                    HStack(spacing: 2) {
                        FormatIconButton(
                            systemImage: "link",
                            accessibilityLabel: "Insert Link",
                            helpText: "Insert Link (⌘K)",
                            isActive: false,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.link)
                        }

                        FormatIconButton(
                            systemImage: "photo",
                            accessibilityLabel: "Insert Image",
                            helpText: "Insert Image",
                            isActive: false,
                            isDisabled: isDisabled || syncController.status == .syncing
                        ) {
                            openImagePanel()
                        }

                        FormatIconButton(
                            systemImage: "tablecells",
                            accessibilityLabel: "Insert Table",
                            helpText: "Insert Table",
                            isActive: isShowingTablePopover,
                            isDisabled: isDisabled
                        ) {
                            isShowingTablePopover.toggle()
                        }
                        .popover(isPresented: $isShowingTablePopover, arrowEdge: .bottom) {
                            TableInsertPopover(
                                rows: $tableRows,
                                cols: $tableCols,
                                onCancel: {
                                    isShowingTablePopover = false
                                },
                                onInsert: { rows, cols in
                                    isShowingTablePopover = false
                                    controller.applyFormatCommand(
                                        .table(rows: UInt8(clamping: rows), cols: UInt8(clamping: cols))
                                    )
                                }
                            )
                        }

                        FormatIconButton(
                            systemImage: "curlybraces",
                            accessibilityLabel: "Insert Code Block",
                            helpText: "Insert Code Block (⌘⇧C)",
                            isActive: isShowingCodeLanguagePopover,
                            isDisabled: isDisabled
                        ) {
                            isShowingCodeLanguagePopover.toggle()
                        }
                        .popover(isPresented: $isShowingCodeLanguagePopover, arrowEdge: .bottom) {
                            CodeLanguagePopover(
                                onSelect: { token in
                                    FormatPreferences.lastCodeLanguage = token
                                    isShowingCodeLanguagePopover = false
                                    controller.applyFormatCommand(.codeBlock(language: token))
                                }
                            )
                        }

                        FormatIconButton(
                            systemImage: "flowchart",
                            accessibilityLabel: "Insert Mermaid Flowchart",
                            helpText: "Insert Mermaid Flowchart",
                            isActive: false,
                            isDisabled: isDisabled
                        ) {
                            controller.applyFormatCommand(.mermaid)
                        }
                    }
                }
                .frame(height: 34)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            OutlineButton(controller: controller) { _, item in
                controller.reveal(utf16Offset: Int(item.utf16Offset))
            }

            if isKanban {
                KanbanModeSwitcher(activeMode: .edit, onSelectMode: onSelectMode)
                    .fixedSize()
            } else {
                ModeToggleButton(
                    title: "Preview",
                    systemImage: "eye",
                    helpText: "Switch to Preview (⌘⇧P)",
                    action: { onSelectMode(.preview) }
                )
                .fixedSize()
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private func openImagePanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.image]
        panel.title = "Choose Image"
        panel.prompt = "Insert"

        guard panel.runModal() == .OK, let url = panel.url else { return }
        controller.insertImage(fromPath: url.path)
    }
}

/// 預覽模式上方的精簡工具列，保留模式切換控制項
struct PreviewToolbar: View {
    let controller: EditorController
    let isKanban: Bool
    let onSelectHeading: (Int) -> Void
    let onSelectMode: (TabMode) -> Void

    var body: some View {
        HStack(spacing: 4) {
            Spacer(minLength: 8)

            OutlineButton(controller: controller) { index, _ in
                onSelectHeading(index)
            }

            if isKanban {
                KanbanModeSwitcher(activeMode: .preview, onSelectMode: onSelectMode)
            } else {
                ModeToggleButton(
                    title: "Edit",
                    systemImage: "pencil",
                    helpText: "Switch to Editor (⌘⇧P)",
                    action: { onSelectMode(.edit) }
                )
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(Color(nsColor: .windowBackgroundColor))
    }
}

/// 看板模式上方的精簡工具列（隱藏 Markdown 格式按鈕，僅保留模式切換）
struct BoardToolbar: View {
    let onSelectMode: (TabMode) -> Void

    var body: some View {
        HStack(spacing: 4) {
            Spacer(minLength: 8)

            KanbanModeSwitcher(activeMode: .board, onSelectMode: onSelectMode)
        }
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(Color(nsColor: .windowBackgroundColor))
    }
}

// MARK: - Toolbar Controls

private struct ToolbarSectionDivider: View {
    var body: some View {
        Divider()
            .frame(height: 16)
            .padding(.horizontal, 3)
    }
}

private struct FormatIconButton: View {
    let systemImage: String
    let accessibilityLabel: String
    let helpText: String
    let isActive: Bool
    let isDisabled: Bool
    let action: () -> Void

    @State private var isHovered: Bool = false

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: 12, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? Color.accentColor : Color.primary)
                .frame(width: 26, height: 24)
                .background(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(backgroundColor)
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(isDisabled)
        .opacity(isDisabled ? 0.45 : 1)
        .onHover { hovering in
            isHovered = hovering
        }
        .help(helpText)
        .accessibilityLabel(accessibilityLabel)
        .accessibilityAddTraits(isActive ? .isSelected : [])
    }

    private var backgroundColor: Color {
        if isActive {
            return Color.accentColor.opacity(0.18)
        }
        if isHovered && !isDisabled {
            return Color.primary.opacity(0.08)
        }
        return Color.clear
    }
}

/// 列出筆記的標題；每次開啟時才從目前文字產生
private struct OutlineButton: View {
    @ObservedObject var controller: EditorController
    let onSelect: (Int, OutlineItem) -> Void

    @State private var items: [OutlineItem]?

    var body: some View {
        FormatIconButton(
            systemImage: "list.bullet.indent",
            accessibilityLabel: "Outline",
            helpText: "Outline",
            isActive: items != nil,
            isDisabled: !controller.isLoaded
        ) {
            items = noteOutline(markdown: controller.text)
        }
        .popover(
            isPresented: Binding(get: { items != nil }, set: { if !$0 { items = nil } }),
            arrowEdge: .bottom
        ) {
            list(items ?? [])
        }
    }

    @ViewBuilder
    private func list(_ items: [OutlineItem]) -> some View {
        if items.isEmpty {
            Text("No headings in this note.")
                .foregroundStyle(.secondary)
                .padding(16)
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                        let title = item.title.trimmingCharacters(in: .whitespaces)
                        Button {
                            self.items = nil
                            onSelect(index, item)
                        } label: {
                            Text(title.isEmpty ? "Untitled Heading" : title)
                                .lineLimit(1)
                                .truncationMode(.tail)
                                .padding(.leading, CGFloat(item.level - 1) * 14)
                                .frame(maxWidth: .infinity, minHeight: 26, alignment: .leading)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityHint("Heading level \(item.level)")
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            }
            .frame(width: 300, height: min(CGFloat(items.count) * 26 + 16, 380))
        }
    }
}

private struct HeadingMenuButton: View {
    let headingLevel: UInt8
    let isDisabled: Bool
    let onSelect: (UInt8) -> Void

    @State private var isHovered: Bool = false

    private var isActive: Bool {
        headingLevel > 0
    }

    private var labelText: String {
        headingLevel > 0 ? "H\(headingLevel)" : "H"
    }

    var body: some View {
        Menu {
            Toggle("Heading 1", isOn: headingBinding(1))
            Toggle("Heading 2", isOn: headingBinding(2))
            Toggle("Heading 3", isOn: headingBinding(3))
            Divider()
            Toggle("Body", isOn: headingBinding(0))
        } label: {
            HStack(spacing: 2) {
                Text(labelText)
                    .font(.system(size: 12, weight: .semibold))
                Image(systemName: "chevron.down")
                    .font(.system(size: 8, weight: .semibold))
            }
            .foregroundStyle(isActive ? Color.accentColor : Color.primary)
            .padding(.horizontal, 6)
            .frame(height: 24)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(backgroundColor)
            )
            .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .disabled(isDisabled)
        .opacity(isDisabled ? 0.45 : 1)
        .onHover { hovering in
            isHovered = hovering
        }
        .help("Headings (⌘1–⌘3), Body (⌘⌥0)")
        .accessibilityLabel("Headings")
        .accessibilityAddTraits(isActive ? .isSelected : [])
    }

    private var backgroundColor: Color {
        if isActive {
            return Color.accentColor.opacity(0.18)
        }
        if isHovered && !isDisabled {
            return Color.primary.opacity(0.08)
        }
        return Color.clear
    }

    private func headingBinding(_ level: UInt8) -> Binding<Bool> {
        Binding(
            get: { headingLevel == level },
            set: { _ in onSelect(level) }
        )
    }
}

private struct KanbanModeSwitcher: View {
    let activeMode: TabMode
    let onSelectMode: (TabMode) -> Void

    private var selection: Binding<TabMode> {
        Binding(
            get: { activeMode },
            set: { newMode in
                if newMode != activeMode {
                    onSelectMode(newMode)
                }
            }
        )
    }

    var body: some View {
        Picker("View Mode", selection: selection) {
            Text("Kanban").tag(TabMode.board)
            Text("Edit").tag(TabMode.edit)
            Text("Preview").tag(TabMode.preview)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .controlSize(.small)
        .fixedSize()
        .help("Switch View Mode (⌘⇧P)")
        .accessibilityLabel("View Mode")
    }
}

private struct ModeToggleButton: View {
    let title: String
    let systemImage: String
    let helpText: String
    let action: () -> Void

    @State private var isHovered: Bool = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: systemImage)
                    .font(.system(size: 11, weight: .medium))
                Text(title)
                    .font(.callout)
            }
            .foregroundStyle(Color.primary)
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isHovered ? Color.primary.opacity(0.08) : Color.primary.opacity(0.04))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.5)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering in
            isHovered = hovering
        }
        .help(helpText)
    }
}

// MARK: - Table Insert Popover

private struct TableInsertPopover: View {
    @Binding var rows: Int
    @Binding var cols: Int
    let onCancel: () -> Void
    let onInsert: (Int, Int) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Insert Table")
                .font(.headline)

            VStack(spacing: 8) {
                Stepper(value: $rows, in: 1...20) {
                    HStack {
                        Text("Rows")
                        Spacer()
                        Text("\(rows)")
                            .monospacedDigit()
                            .foregroundStyle(Color.secondary)
                    }
                }

                Stepper(value: $cols, in: 1...20) {
                    HStack {
                        Text("Columns")
                        Spacer()
                        Text("\(cols)")
                            .monospacedDigit()
                            .foregroundStyle(Color.secondary)
                    }
                }
            }

            Text("\(rows) × \(cols), plus a header row")
                .font(.caption)
                .foregroundStyle(Color.secondary)

            HStack {
                Spacer()
                Button("Cancel", action: onCancel)
                    .keyboardShortcut(.cancelAction)
                Button("Insert") {
                    onInsert(rows, cols)
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(14)
        .frame(width: 210)
    }
}

// MARK: - Code Box Language Popover

struct CodeLanguagePopover: View {
    let currentLanguage: String?
    let onSelect: (String) -> Void

    @State private var searchText: String = ""
    @State private var languages: [CodeLanguageItem] = []
    @State private var isLoading: Bool = true
    @FocusState private var isSearchFocused: Bool

    init(currentLanguage: String? = nil, onSelect: @escaping (String) -> Void) {
        self.currentLanguage = currentLanguage
        self.onSelect = onSelect
    }

    private var lastLanguage: String {
        FormatPreferences.lastCodeLanguage
    }

    private var selectedLanguage: String {
        (currentLanguage ?? lastLanguage).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var trimmedSearch: String {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var filteredLanguages: [CodeLanguageItem] {
        let query = trimmedSearch
        guard !query.isEmpty else { return languages }
        return languages.filter { item in
            item.name.localizedCaseInsensitiveContains(query)
                || item.token.localizedCaseInsensitiveContains(query)
        }
    }

    private var showPlainTextOption: Bool {
        let query = trimmedSearch
        if query.isEmpty {
            return true
        }
        return "Plain Text".localizedCaseInsensitiveContains(query)
            || "plain".localizedCaseInsensitiveContains(query)
            || "text".localizedCaseInsensitiveContains(query)
    }

    private var customTokenCandidate: String? {
        let query = trimmedSearch
        guard !query.isEmpty,
              !query.contains(where: { $0.isWhitespace || $0 == "`" })
        else {
            return nil
        }
        let exists = languages.contains { $0.token.caseInsensitiveCompare(query) == .orderedSame }
        return exists ? nil : query
    }

    private var lastUsedOption: CodeLanguageItem? {
        let saved = lastLanguage
        guard !saved.isEmpty else { return nil }
        if let matched = languages.first(where: { $0.token.caseInsensitiveCompare(saved) == .orderedSame }) {
            return matched
        }
        return CodeLanguageItem(id: "last:\(saved)", name: saved, token: saved)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Choose a Language")
                .font(.headline)

            TextField("Search languages or codes…", text: $searchText)
                .textFieldStyle(.roundedBorder)
                .focused($isSearchFocused)
                .onSubmit {
                    submitFirstMatch()
                }

            if isLoading {
                ProgressView()
                    .frame(maxWidth: .infinity, minHeight: 120)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        if trimmedSearch.isEmpty, let recent = lastUsedOption {
                            Text("Last Used")
                                .font(.caption2)
                                .foregroundStyle(Color.secondary)
                                .padding(.horizontal, 6)
                                .padding(.top, 2)

                            LanguageRowButton(
                                name: recent.name,
                                token: recent.token,
                                isSelected: recent.token.caseInsensitiveCompare(selectedLanguage) == .orderedSame
                            ) {
                                onSelect(recent.token)
                            }

                            Divider()
                                .padding(.vertical, 4)
                        }

                        if showPlainTextOption {
                            LanguageRowButton(
                                name: "Plain Text (No Language)",
                                token: "",
                                isSelected: selectedLanguage.isEmpty
                            ) {
                                onSelect("")
                            }
                        }

                        ForEach(filteredLanguages) { item in
                            LanguageRowButton(
                                name: item.name,
                                token: item.token,
                                isSelected: !selectedLanguage.isEmpty
                                    && item.token.caseInsensitiveCompare(selectedLanguage) == .orderedSame
                            ) {
                                onSelect(item.token)
                            }
                        }

                        if let custom = customTokenCandidate {
                            if !filteredLanguages.isEmpty || showPlainTextOption {
                                Divider()
                                    .padding(.vertical, 4)
                            }
                            LanguageRowButton(
                                name: "Use “\(custom)”",
                                token: custom,
                                isSelected: false
                            ) {
                                onSelect(custom)
                            }
                        }

                        if filteredLanguages.isEmpty && !showPlainTextOption && customTokenCandidate == nil {
                            Text("No matching languages")
                                .font(.callout)
                                .foregroundStyle(Color.secondary)
                                .frame(maxWidth: .infinity, alignment: .center)
                                .padding(.vertical, 20)
                        }
                    }
                }
                .frame(height: 220)
            }
        }
        .padding(12)
        .frame(width: 240)
        .task {
            languages = await CodeLanguageCatalog.load()
            isLoading = false
        }
        .onAppear {
            DispatchQueue.main.async {
                isSearchFocused = true
            }
        }
    }

    private func submitFirstMatch() {
        if let first = filteredLanguages.first {
            onSelect(first.token)
        } else if let custom = customTokenCandidate {
            onSelect(custom)
        } else if showPlainTextOption {
            onSelect("")
        }
    }
}

private struct LanguageRowButton: View {
    let name: String
    let token: String
    let isSelected: Bool
    let action: () -> Void

    @State private var isHovered: Bool = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: "checkmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
                    .opacity(isSelected ? 1 : 0)
                    .frame(width: 12)

                Text(name)
                    .font(.callout)
                    .foregroundStyle(Color.primary)
                    .lineLimit(1)
                    .truncationMode(.tail)

                Spacer(minLength: 4)

                if !token.isEmpty {
                    Text(token)
                        .font(.caption.monospaced())
                        .foregroundStyle(Color.secondary)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(isHovered ? Color.accentColor.opacity(0.14) : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering in
            isHovered = hovering
        }
    }
}
