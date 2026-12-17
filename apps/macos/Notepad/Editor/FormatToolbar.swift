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

private struct TableInsertActionKey: FocusedValueKey {
    typealias Value = () -> Void
}

extension FocusedValues {
    var insertTable: (() -> Void)? {
        get { self[TableInsertActionKey.self] }
        set { self[TableInsertActionKey.self] = newValue }
    }
}

@MainActor
struct EditorHeader: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @ObservedObject var controller: EditorController
    let tab: NoteTab
    let onSelectHeading: (Int, OutlineItem) -> Void

    private enum ActiveSheet: String, Identifiable {
        case table, codeLanguage, rename

        var id: String { rawValue }
    }

    @State private var activeSheet: ActiveSheet?
    @State private var tableRows = 3
    @State private var tableCols = 3

    private var isEditing: Bool { tab.mode == .edit }

    var body: some View {
        HStack(spacing: 4) {
            Spacer(minLength: 8)

            OutlineButton(controller: controller, onSelect: onSelectHeading)

            if appState.isKanbanNote(id: tab.noteID) {
                KanbanModeSwitcher(activeMode: tab.mode, onSelectMode: selectMode)
            } else {
                FormatIconButton(
                    systemImage: isEditing ? "eye" : "pencil",
                    accessibilityLabel: isEditing ? "Switch to Preview" : "Switch to Editor",
                    helpText: isEditing ? "Switch to Preview (⌘⇧P)" : "Switch to Editor (⌘⇧P)",
                    isActive: false,
                    isDisabled: false
                ) {
                    selectMode(isEditing ? .preview : .edit)
                }
            }

            moreActions
        }
        .padding(.horizontal, 12)
        .frame(height: 34)
        .focusedSceneValue(\.insertTable, requestTable)
        .sheet(item: $activeSheet) { sheet in
            switch sheet {
            case .table:
                TableInsertPopover(
                    rows: $tableRows,
                    cols: $tableCols,
                    onCancel: { activeSheet = nil },
                    onInsert: { rows, cols in
                        activeSheet = nil
                        controller.applyFormatCommand(
                            .table(rows: UInt8(clamping: rows), cols: UInt8(clamping: cols))
                        )
                    }
                )
            case .codeLanguage:
                VStack(alignment: .trailing, spacing: 0) {
                    CodeLanguagePopover { token in
                        FormatPreferences.lastCodeLanguage = token
                        activeSheet = nil
                        controller.applyFormatCommand(.codeBlock(language: token))
                    }
                    Button("Cancel", role: .cancel) { activeSheet = nil }
                        .keyboardShortcut(.cancelAction)
                        .padding([.trailing, .bottom], 12)
                }
            case .rename:
                SidebarTextPromptSheet(fields: SidebarTextPromptSheet.renameNoteFields(title: tab.title)) {
                    appState.renameNote(id: tab.noteID, newTitle: $0)
                }
            }
        }
    }

    private var moreActions: some View {
        Menu {
            if isEditing {
                Menu("Insert") {
                    Button("Image…") { controller.chooseImageToInsert() }
                        .disabled(syncController.status == .syncing)
                    Button("Table…", action: requestTable)
                    Button("Code Block…") { activeSheet = .codeLanguage }
                    Button("Mermaid Flowchart") { controller.applyFormatCommand(.mermaid) }
                }
                .disabled(!controller.isLoaded)
                if controller.bodyStart > 0 {
                    let action = controller.showsNoteProperties ? "Hide Note Properties" : "Show Note Properties"
                    Button(action) {
                        controller.toggleNoteProperties()
                    }
                    .accessibilityLabel(action)
                }
                Divider()
            }

            Button("Rename…") { activeSheet = .rename }
                .disabled(appState.findNote(id: tab.noteID) == nil || appState.isSyncing || controller.isNotebookChangeLocked)

            let note = appState.findNote(id: tab.noteID)
            Button(note?.isPinned == true ? "Unpin" : "Pin") {
                if let note {
                    appState.setNotePinned(id: note.id, pinned: !note.isPinned)
                }
            }
            .disabled(note == nil)

            Divider()

            Button("Export as HTML…") { appState.exportSelectedTabAsHTML() }
            Button("Export as PDF…") { appState.printSelectedTab() }
            Button("Print…") { appState.printSelectedTab() }

            if syncController.isEnabled {
                Button("Sync Now") { syncController.syncNow() }
                    .disabled(syncController.status == .syncing)
            }

            Divider()

            Button(wordCountText) {}
                .disabled(true)
            Button(lastSavedText) {}
                .disabled(true)
        } label: {
            Image(systemName: "ellipsis")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Color("SidebarMuted"))
                .frame(width: 26, height: 24)
                .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("More Actions")
        .accessibilityLabel("More Actions")
    }

    private var wordCountText: String {
        guard controller.isLoaded else { return "Word count unavailable" }
        let count = controller.documentStats.total
        let format = IntegerFormatStyle<UInt32>(locale: Locale(identifier: "en_US"))
        let total = "\(count.formatted(format)) \(count == 1 ? "word" : "words")"
        if isEditing, let selected = controller.selectionStats?.total {
            return "\(total) · \(selected.formatted(format)) selected"
        }
        return total
    }

    private var lastSavedText: String {
        guard let date = controller.lastSaved else { return "Last saved: —" }
        let format = Date.FormatStyle(date: .abbreviated, time: .shortened)
            .locale(Locale(identifier: "en_US"))
        return "Last saved: \(date.formatted(format))"
    }

    private func requestTable() {
        guard isEditing, controller.isLoaded else { return }
        activeSheet = .table
    }

    private func selectMode(_ mode: TabMode) {
        appState.updateTabMode(id: tab.id, mode: mode)
    }
}

extension EditorController {
    func chooseImageToInsert() {
        guard isLoaded, !Self.isSyncLocked, !isNotebookChangeLocked else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.image]
        panel.title = "Choose Image"
        panel.prompt = "Insert"

        guard panel.runModal() == .OK, let url = panel.url else { return }
        insertImage(fromPath: url.path)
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
    }
}

// MARK: - Toolbar Controls

private struct FormatIconButton: View {
    let systemImage: String
    let accessibilityLabel: String
    let helpText: String
    let isActive: Bool
    let isDisabled: Bool
    var size = CGSize(width: 26, height: 24)
    let action: () -> Void

    @State private var isHovered: Bool = false

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: 12, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? Color.accentColor : Color("SidebarMuted"))
                .frame(width: size.width, height: size.height)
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

@MainActor
struct FloatingFormatBar: View {
    static let buttonSize: CGFloat = 32
    static let padding: CGFloat = 4
    static let width = 8 * buttonSize + 2 * padding
    static let height = buttonSize + 2 * padding

    @ObservedObject var controller: EditorController
    let onFormat: (FormatCommand) -> Void
    let onHeadings: () -> Void

    var body: some View {
        let state = controller.formatState
        HStack(spacing: 0) {
            button("bold", "Bold", "⌘B", state.bold, .bold)
            button("italic", "Italic", "⌘I", state.italic, .italic)
            button("strikethrough", "Strikethrough", "⌘⇧X", state.strikethrough, .strikethrough)
            FormatIconButton(
                systemImage: "textformat.size",
                accessibilityLabel: "Headings",
                helpText: "Headings (⌘1–⌘3), Body (⌘⌥0)",
                isActive: state.heading > 0,
                isDisabled: false,
                size: CGSize(width: Self.buttonSize, height: Self.buttonSize),
                action: onHeadings
            )
            button("chevron.left.forwardslash.chevron.right", "Inline Code", "⌘⇧I", state.inlineCode, .inlineCode)
            button("list.bullet", "Bulleted List", "Format menu", state.list == .bullet, .bulletList)
            button("checklist", "Todo List", "Format menu", state.list == .task, .taskList)
            button("link", "Insert Link", "⌘K", false, .link)
        }
        .padding(Self.padding)
        .background(Color("SidebarBackground"), in: RoundedRectangle(cornerRadius: 11))
        .shadow(color: .black.opacity(0.18), radius: 7, y: 2)
    }

    private func button(
        _ image: String,
        _ label: String,
        _ shortcut: String,
        _ active: Bool,
        _ command: FormatCommand
    ) -> some View {
        FormatIconButton(
            systemImage: image,
            accessibilityLabel: label,
            helpText: "\(label) (\(shortcut))",
            isActive: active,
            isDisabled: false,
            size: CGSize(width: Self.buttonSize, height: Self.buttonSize)
        ) {
            onFormat(command)
        }
    }

    static func frame(from start: NSRect, to end: NSRect, in viewport: NSRect) -> NSRect? {
        let margin: CGFloat = 8
        guard viewport.width >= width + 2 * margin,
              viewport.height >= height + 2 * margin,
              start.minY < viewport.maxY, end.maxY > viewport.minY
        else { return nil }

        let above = start.minY - height - margin
        let x = min(max(start.minX, viewport.minX + margin), viewport.maxX - width - margin)
        if above >= viewport.minY + margin {
            return NSRect(x: x, y: above, width: width, height: height)
        }
        // 選取範圍占滿可視區時，靠底緣保留格式列。
        let below = min(end.maxY + margin, viewport.maxY - height - margin)
        return NSRect(x: x, y: max(below, viewport.minY + margin), width: width, height: height)
    }
}

final class FloatingFormatBarView: NSHostingView<FloatingFormatBar> {
    override var acceptsFirstResponder: Bool { false }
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
                .accessibilityLabel("Rows")

                Stepper(value: $cols, in: 1...20) {
                    HStack {
                        Text("Columns")
                        Spacer()
                        Text("\(cols)")
                            .monospacedDigit()
                            .foregroundStyle(Color.secondary)
                    }
                }
                .accessibilityLabel("Columns")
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
