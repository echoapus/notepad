import AppKit
import SwiftUI

struct TabbedEditorArea: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.colorScheme) private var colorScheme

    @State private var trackedControllers: [String: EditorController] = [:]
    @State private var calendarDate = Date()

    var body: some View {
        VStack(spacing: 0) {
            if appState.tabs.count > 1 {
                TabBarView()
            }

            if let controller = appState.activeEditorController {
                DiskConflictBanner(controller: controller)
            }

            if let selectedTab = appState.selectedTab {
                switch selectedTab.mode {
                case .edit:
                    if let controller = appState.editorController(for: selectedTab.noteID) {
                        EditorTabContentView(tab: selectedTab, controller: controller)
                            .id(selectedTab.id)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        ProgressView("Loading…")
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                case .preview:
                    if let controller = appState.editorController(for: selectedTab.noteID),
                       let vaultPath = appState.vaultPath
                    {
                        PreviewTabContentView(
                            tab: selectedTab,
                            controller: controller,
                            vaultPath: vaultPath
                        )
                        .id(selectedTab.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        ProgressView("Loading…")
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                case .board:
                    if let controller = appState.editorController(for: selectedTab.noteID) {
                        BoardTabContentView(
                            tab: selectedTab,
                            controller: controller,
                            onTrackController: { id, ctrl in
                                trackedControllers[id] = ctrl
                            }
                        )
                        .id(selectedTab.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        ProgressView("Loading…")
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                case .calendar:
                    CalendarView(selectedDate: $calendarDate)
                        .id(appState.vaultPath)
                }
            } else {
                emptyState
            }

            StatusBarView(openNote: { appState.openNote(id: $0) })
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(editorBackground)
        .onChange(of: colorScheme, initial: true) { _, newScheme in
            appState.updateAppearance(isDark: newScheme == .dark)
        }
        .onChange(of: appState.tabs.map(\.id)) { _, openTabIDs in
            let openSet = Set(openTabIDs)
            for (id, controller) in trackedControllers where !openSet.contains(id) {
                controller.clearBoardUndoActions()
                trackedControllers.removeValue(forKey: id)
            }
        }
        .onChange(of: appState.vaultPath) { _, _ in
            clearAllTrackedBoardUndoActions()
            calendarDate = Date()
        }
        .onDisappear {
            clearAllTrackedBoardUndoActions()
        }
    }

    private var editorBackground: Color {
        let palette = editorColors(themeId: appState.themeID)
        return Color(nsColor: NSColor(hex: palette.background) ?? .textBackgroundColor)
    }

    private var emptyState: some View {
        VStack(spacing: 16) {
            Image("Hamster")
                .resizable()
                .scaledToFit()
                .frame(height: 150)
                .accessibilityHidden(true)

            VStack(spacing: 6) {
                Text(appState.notes.isEmpty ? "Nothing stashed yet" : "No note open")
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(Color("SidebarInk"))
                    .accessibilityAddTraits(.isHeader)
                Text("Write something down. I’ll keep it safe.")
                    .foregroundStyle(Color("SidebarMuted"))
            }

            Button("New Note") { appState.createNote() }
                .buttonStyle(.bordered)
                .tint(.accentColor)
                .accessibilityLabel("New Note")
        }
        .multilineTextAlignment(.center)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func clearAllTrackedBoardUndoActions() {
        for controller in trackedControllers.values {
            controller.clearBoardUndoActions()
        }
        trackedControllers.removeAll()
    }
}

/// 未儲存的修改與磁碟內容衝突時，讓使用者選擇保留哪一份
private struct DiskConflictBanner: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @ObservedObject var controller: EditorController

    var body: some View {
        if let conflict = controller.diskConflict {
            let message = conflict == .deleted
                ? "This note was deleted elsewhere. Keep Mine saves your edits as a new note."
                : "This note was changed elsewhere. Your edits aren’t saved."
            HStack(spacing: 8) {
                Label {
                    Text(message)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(Color.accentColor)
                }
                Spacer()
                Button("Keep Mine") {
                    Task { await appState.keepMine(controller) }
                }
                Button(conflict == .deleted ? "Discard Draft" : "Use Disk Version") {
                    Task { await appState.discardMine(controller) }
                }
            }
            .disabled(syncController.status == .syncing)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .foregroundStyle(Color("SidebarInk"))
            .background(Color("SidebarSelection"))
            .onAppear { AccessibilityNotification.Announcement(message).post() }
            Divider()
        }
    }
}

private struct EditorTabContentView: View {
    @EnvironmentObject private var appState: AppState
    @State private var isEditingTitle = false

    let tab: NoteTab
    @ObservedObject var controller: EditorController

    var body: some View {
        VStack(spacing: 0) {
            EditorHeader(controller: controller, tab: tab) { _, item in
                controller.reveal(utf16Offset: Int(item.utf16Offset))
            }

            if controller.isLoaded, isEditingTitle || !controller.titleIsFirstHeading(tab.title) {
                TitleColumn(inset: { controller.titleColumnInset(for: $0) }) {
                    NoteTitleField(
                        title: tab.title,
                        isLocked: controller.isNotebookChangeLocked,
                        controller: controller,
                        isEditing: $isEditingTitle,
                        onCommit: { draft in
                            appState.renameNote(id: tab.noteID, newTitle: draft) { [weak controller = controller] in
                                if controller?.pendingTitleDraft == nil { controller?.pendingTitleDraft = draft }
                            }
                        }
                    )
                }
                .padding(.top, 12)
            }

            ZStack {
                if let loadError = controller.loadError, !controller.isLoaded {
                    NoteLoadErrorView(message: loadError) {
                        controller.loadIfNeeded()
                    }
                } else {
                    MarkdownEditorView(
                        controller: controller,
                        linkableNotes: appState.notes,
                        initialScrollPosition: tab.scrollPosition,
                        onScrollPositionChange: { scrollY in
                            Task { @MainActor in
                                appState.updateTabScrollPosition(id: tab.id, scrollPosition: scrollY)
                            }
                        },
                        onAppearanceChange: { isDark in
                            Task { @MainActor in
                                appState.updateAppearance(isDark: isDark)
                            }
                        }
                    )

                    if controller.isLoading && !controller.isLoaded {
                        ProgressView("Loading…")
                            .padding(16)
                            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            if controller.isLoaded {
                LinkedFromView(noteID: tab.noteID, isEditing: true)
                    .id(tab.noteID)
            }
        }
    }
}

/// 讓標題對齊內文欄，高度隨標題行數增加
private struct TitleColumn: Layout {
    let inset: (CGFloat) -> CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        // SwiftUI 會用無限寬或未指定的寬度試算，這時沒有欄寬可以換行。
        guard let width = proposal.width, width.isFinite, width > 0 else {
            return CGSize(width: proposal.width == .infinity ? CGFloat.infinity : 0, height: 40)
        }
        let column = ProposedViewSize(width: max(1, width - inset(width) * 2), height: nil)
        return CGSize(width: width, height: subviews.first?.sizeThatFits(column).height ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let margin = inset(bounds.width)
        subviews.first?.place(
            at: CGPoint(x: bounds.minX + margin, y: bounds.minY),
            proposal: ProposedViewSize(width: max(1, bounds.width - margin * 2), height: bounds.height)
        )
    }
}

private struct NoteTitleField: NSViewRepresentable {
    let title: String
    let isLocked: Bool
    let controller: EditorController
    @Binding var isEditing: Bool
    let onCommit: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.setAccessibilityLabel("Note Title")
        field.font = .systemFont(ofSize: 30, weight: .bold)
        field.isBordered = false
        field.isBezeled = false
        field.drawsBackground = false
        field.isEditable = true
        field.isSelectable = true
        field.cell?.wraps = true
        field.cell?.isScrollable = false
        field.lineBreakMode = .byWordWrapping
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        field.delegate = context.coordinator
        controller.titleField = field
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {
        let coordinator = context.coordinator
        coordinator.parent = self
        field.textColor = NSColor(hex: controller.palette.foreground) ?? .labelColor
        field.isEnabled = !isLocked
        field.currentEditor()?.isEditable = !isLocked
        if field.currentEditor() == nil {
            field.stringValue = controller.pendingTitleDraft ?? title
        }
        if !isLocked, controller.shouldFocusNewNoteTitle {
            DispatchQueue.main.async { [weak field, weak coordinator] in
                guard let field, let coordinator, field.window != nil, field.isEnabled else { return }
                let parent = coordinator.parent
                guard !parent.isLocked else { return }
                if parent.controller.shouldFocusNewNoteTitle {
                    parent.controller.shouldFocusNewNoteTitle = false
                    field.selectText(nil)
                }
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView field: NSTextField, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0, let font = field.font else { return nil }
        // 編輯中直接讀編輯器的文字，避免打斷輸入法組字。
        let text = field.currentEditor()?.string ?? field.stringValue
        let padding: CGFloat = 4 // NSTextFieldCell 左右各留 2 pt
        let height = ((text.isEmpty ? " " : text) as NSString).boundingRect(
            with: CGSize(width: max(1, width - padding), height: .greatestFiniteMagnitude),
            options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font]
        ).height
        return CGSize(width: width, height: max(40, ceil(height) + padding))
    }

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: NoteTitleField
        private var originalTitle: String?

        init(_ parent: NoteTitleField) { self.parent = parent }

        func controlTextDidBeginEditing(_ notification: Notification) {
            originalTitle = parent.title
            parent.isEditing = true
        }

        func controlTextDidChange(_ notification: Notification) {
            (notification.object as? NSTextField)?.invalidateIntrinsicContentSize()
        }

        func controlTextDidEndEditing(_ notification: Notification) {
            guard let field = notification.object as? NSTextField else { return }
            defer {
                originalTitle = nil
                parent.isEditing = false
                field.stringValue = parent.controller.pendingTitleDraft ?? parent.title
            }
            guard let originalTitle else { return }
            // 多行欄位可以貼上換行，標題只能有一行。
            let draft = field.stringValue.components(separatedBy: .newlines).joined(separator: " ")
                .trimmingCharacters(in: .whitespaces)
            parent.controller.pendingTitleDraft = nil
            guard draft != originalTitle.trimmingCharacters(in: .whitespacesAndNewlines) else { return }
            guard !draft.isEmpty, draft != parent.title else { return }
            // 改名可能要排隊等同步或其他變更；先保留新標題，避免畫面跳回舊的。
            parent.controller.pendingTitleDraft = draft
            parent.onCommit(draft)
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            guard !textView.hasMarkedText() else { return false }
            switch selector {
            case #selector(NSResponder.insertNewline(_:)):
                if originalTitle == nil, textView.string == parent.controller.pendingTitleDraft {
                    originalTitle = parent.title
                }
                parent.controller.reveal(utf16Offset: parent.controller.bodyStart)
            case #selector(NSResponder.cancelOperation(_:)):
                originalTitle = nil
                parent.controller.pendingTitleDraft = nil
                parent.controller.reveal(utf16Offset: parent.controller.bodyStart)
            default:
                return false
            }
            return true
        }
    }
}

/// 連到這篇筆記的其他筆記；編輯時預設收合成一列
private struct LinkedFromView: View {
    @EnvironmentObject private var appState: AppState
    @State private var backlinks: [NoteSummary] = []
    @State private var isExpanded: Bool

    let noteID: String
    let isEditing: Bool

    init(noteID: String, isEditing: Bool) {
        self.noteID = noteID
        self.isEditing = isEditing
        _isExpanded = State(initialValue: !isEditing)
    }

    var body: some View {
        // 沒有連結時也要留著容器，`.task` 才會執行
        VStack(spacing: 0) {
            if !backlinks.isEmpty {
                Divider()
                DisclosureGroup(isExpanded: $isExpanded) {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(backlinks, id: \.id) { note in
                                Button {
                                    appState.openNote(note)
                                } label: {
                                    Text(note.title.isEmpty ? "Untitled Note" : note.title)
                                        .lineLimit(1)
                                        .frame(height: 22)
                                }
                                .buttonStyle(.link)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(height: CGFloat(min(backlinks.count, 4)) * 22)
                } label: {
                    Text("Linked from (\(backlinks.count))")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .accessibilityAddTraits(.isHeader)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
            }
        }
        .task(id: appState.vaultRevision) {
            // 編輯中每次自動存檔都會更新，等停下來再掃描
            if isEditing { try? await Task.sleep(nanoseconds: 1_000_000_000) }
            guard !Task.isCancelled else { return }
            guard let core = appState.core else {
                backlinks = []
                return
            }
            let revision = appState.vaultRevision
            let id = noteID
            let notes = await Task.detached(priority: .userInitiated) {
                (try? core.backlinks(id: id)) ?? []
            }.value
            guard !Task.isCancelled, appState.core === core, appState.vaultRevision == revision else { return }
            backlinks = notes
        }
    }
}

private struct PreviewTabContentView: View {
    @EnvironmentObject private var appState: AppState

    let tab: NoteTab
    @ObservedObject var controller: EditorController
    let vaultPath: String

    @State private var headingJump: PreviewHeadingJump?

    var body: some View {
        VStack(spacing: 0) {
            EditorHeader(controller: controller, tab: tab) { index, _ in
                headingJump = PreviewHeadingJump(index: index)
            }

            ZStack {
                if controller.isLoaded {
                    PreviewView(
                        tabID: tab.id,
                        noteID: tab.noteID,
                        noteTitle: tab.title,
                        showsNoteTitle: !controller.titleIsFirstHeading(tab.title),
                        markdown: controller.text,
                        themeID: appState.themeID,
                        previewPreferences: appState.previewPreferences,
                        vaultPath: vaultPath,
                        vaultRevision: appState.vaultRevision,
                        initialScrollPosition: tab.scrollPosition,
                        headingJump: headingJump,
                        appState: appState,
                        onScrollPositionChange: { scrollY in
                            Task { @MainActor in
                                appState.updateTabScrollPosition(id: tab.id, scrollPosition: scrollY)
                            }
                        },
                        onAppearanceChange: { isDark in
                            Task { @MainActor in
                                appState.updateAppearance(isDark: isDark)
                            }
                        },
                        onOpenNoteLink: { href in
                            appState.openNoteLink(href: href, allowExternalHTTP: false)
                        }
                    )
                } else if let loadError = controller.loadError {
                    NoteLoadErrorView(message: loadError) {
                        controller.loadIfNeeded()
                    }
                } else {
                    ProgressView("Loading…")
                        .padding(16)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            if controller.isLoaded {
                LinkedFromView(noteID: tab.noteID, isEditing: false)
            }
        }
        .onAppear {
            if !controller.isLoaded && controller.loadError == nil {
                controller.loadIfNeeded()
            }
        }
    }
}

private struct BoardTabContentView: View {
    @EnvironmentObject private var appState: AppState

    let tab: NoteTab
    @ObservedObject var controller: EditorController
    let onTrackController: (String, EditorController) -> Void

    var body: some View {
        VStack(spacing: 0) {
            EditorHeader(controller: controller, tab: tab) { _, _ in }

            ZStack {
                if controller.isLoaded {
                    KanbanBoardView(
                        tabID: tab.id,
                        noteID: tab.noteID,
                        controller: controller
                    )
                } else if let loadError = controller.loadError {
                    NoteLoadErrorView(message: loadError) {
                        controller.loadIfNeeded()
                    }
                } else {
                    ProgressView("Loading…")
                        .padding(16)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .onAppear {
            onTrackController(tab.id, controller)
            if !controller.isLoaded && controller.loadError == nil {
                controller.loadIfNeeded()
            }
        }
    }
}

private struct NoteLoadErrorView: View {
    let message: String
    let onRetry: () -> Void

    var body: some View {
        ContentUnavailableView {
            Label("Couldn’t open the note", systemImage: "exclamationmark.triangle")
        } description: {
            Text(message)
        } actions: {
            Button("Try Again", action: onRetry)
                .buttonStyle(.borderedProminent)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
