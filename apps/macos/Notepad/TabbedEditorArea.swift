import SwiftUI

struct TabbedEditorArea: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.colorScheme) private var colorScheme

    @State private var trackedControllers: [String: EditorController] = [:]
    @State private var calendarDate = Date()

    var body: some View {
        VStack(spacing: 0) {
            if !appState.tabs.isEmpty {
                TabBarView()
                Divider()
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
                case .todo:
                    TodoListView()
                        .id(appState.vaultPath)
                case .calendar:
                    CalendarView(selectedDate: $calendarDate)
                        .id(appState.vaultPath)
                }
            } else {
                ContentUnavailableView {
                    Label("No notes open", systemImage: "doc.text")
                } description: {
                    Text("Select a note in the sidebar or press ⌘N to create one.")
                } actions: {
                    HStack(spacing: 10) {
                        Button("New Note") {
                            appState.createNote()
                        }
                        .buttonStyle(.borderedProminent)

                        Button("New Kanban Board") {
                            appState.createBoard()
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            Divider()

            if let selectedTab = appState.selectedTab,
               let controller = appState.activeEditorController
            {
                TabStatusBarView(
                    controller: controller,
                    showSelection: selectedTab.mode == .edit,
                    openNote: { appState.openNote(id: $0) }
                )
            } else {
                StatusBarView(
                    words: nil,
                    selectionWords: nil,
                    lastSaved: nil,
                    openNote: { appState.openNote(id: $0) }
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                Label(message, systemImage: "exclamationmark.triangle.fill")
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
            .background(.yellow.opacity(0.2))
            .onAppear { AccessibilityNotification.Announcement(message).post() }
            Divider()
        }
    }
}

private struct EditorTabContentView: View {
    @EnvironmentObject private var appState: AppState

    let tab: NoteTab
    @ObservedObject var controller: EditorController

    var body: some View {
        VStack(spacing: 0) {
            FormatToolbar(
                controller: controller,
                isKanban: appState.isKanbanNote(id: tab.noteID)
            ) { mode in
                appState.updateTabMode(id: tab.id, mode: mode)
            }
            Divider()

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
            PreviewToolbar(
                controller: controller,
                isKanban: appState.isKanbanNote(id: tab.noteID),
                onSelectHeading: { headingJump = PreviewHeadingJump(index: $0) },
                onSelectMode: { appState.updateTabMode(id: tab.id, mode: $0) }
            )
            Divider()

            ZStack {
                if controller.isLoaded {
                    PreviewView(
                        tabID: tab.id,
                        noteID: tab.noteID,
                        noteTitle: tab.title,
                        markdown: controller.text,
                        themeID: appState.themeID,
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
            BoardToolbar { mode in
                appState.updateTabMode(id: tab.id, mode: mode)
            }
            Divider()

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

private struct TabStatusBarView: View {
    @ObservedObject var controller: EditorController
    let showSelection: Bool
    let openNote: (String) -> Void

    var body: some View {
        StatusBarView(
            words: controller.isLoaded ? controller.documentStats.total : nil,
            selectionWords: showSelection ? controller.selectionStats?.total : nil,
            lastSaved: controller.lastSaved,
            openNote: openNote
        )
    }
}
