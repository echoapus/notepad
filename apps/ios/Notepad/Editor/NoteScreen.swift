import SwiftUI

/// 單一筆記畫面：負責載入／自動儲存、編輯與預覽切換、筆記操作、衝突處理與背景存檔
@MainActor
struct NoteScreen: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.scenePhase) private var scenePhase

    private let noteID: String

    @StateObject private var controller: NoteEditorController
    @State private var mode: Mode = .text
    @State private var hasAppliedInitialMode: Bool = false
    @State private var backlinks: [NoteSummary] = []
    @State private var exportFormat: NoteExportFormat?
    @State private var exportedNote: ExportedNote?
    @State private var isRenaming = false
    @State private var newName = ""
    @State private var outline: [OutlineItem] = []
    @State private var isShowingOutline = false
    @State private var headingJump: PreviewHeadingJump?

    private enum Mode: Equatable {
        case text, preview, board
    }

    private struct BacklinksKey: Equatable {
        let core: ObjectIdentifier?
        let revision: Int
        let mode: Mode
    }

    init(noteID: String) {
        self.noteID = noteID
        _controller = StateObject(wrappedValue: NoteEditorController(noteID: noteID))
    }

    private var resolvedThemeID: String {
        model.themeID(dark: colorScheme == .dark)
    }

    private var coreIdentity: ObjectIdentifier? {
        model.core.map(ObjectIdentifier.init)
    }

    private var noteSummary: NoteSummary? {
        model.summary(id: noteID) ?? controller.summary
    }

    private var noteTitle: String { noteSummary?.title ?? "Note" }

    private var isKanbanNote: Bool {
        controller.summary?.isKanban ?? model.summary(id: noteID)?.isKanban ?? false
    }

    var body: some View {
        let palette = editorColors(themeId: resolvedThemeID)
        let background = Color(uiColor: UIColor(hex: palette.background) ?? .systemBackground)
        ZStack {
            if let loadError = controller.loadError, !controller.isLoaded {
                ContentUnavailableView {
                    Label("Couldn’t open the note", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(loadError)
                } actions: {
                    Button("Try Again") {
                        controller.loadIfNeeded()
                    }
                    .buttonStyle(.borderedProminent)
                }
            } else if !controller.isLoaded {
                ProgressView("Loading…")
            } else if mode == .board {
                KanbanBoardScreen(controller: controller, cardBackground: background)
            } else if mode == .preview, let core = model.core {
                PreviewView(
                    core: core,
                    noteID: noteID,
                    markdown: controller.text,
                    themeID: resolvedThemeID,
                    vaultPath: model.vaultPath,
                    vaultRevision: model.vaultRevision,
                    editorFontSize: model.editorFontSize,
                    headingJump: headingJump,
                    onOpenNoteLink: { href in
                        model.openNoteLink(href, from: controller)
                    }
                )
            } else {
                MarkdownTextView(controller: controller, linkableNotes: model.notes, palette: palette)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(background.ignoresSafeArea())
        .task(id: BacklinksKey(core: coreIdentity, revision: model.vaultRevision, mode: mode)) {
            guard mode != .board, let core = model.core else { return }
            // 編輯中每次自動存檔都可能更新，等停下來再掃描
            if mode == .text { try? await Task.sleep(nanoseconds: 1_000_000_000) }
            guard !Task.isCancelled else { return }
            let id = noteID
            let links = await Task.detached(priority: .utility) {
                (try? core.backlinks(id: id)) ?? []
            }.value
            if !Task.isCancelled { backlinks = links }
        }
        .navigationTitle(noteTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.hidden, for: .navigationBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                // 保留導覽標題供輔助使用及返回記錄使用。
                Text(noteTitle)
                    .lineLimit(1)
                    .foregroundStyle(Color.clear)
                    .accessibilityAddTraits(.isHeader)
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                if mode == .board {
                    Button {
                        mode = .text
                    } label: {
                        Label("Edit as Text", systemImage: "doc.plaintext")
                            .labelStyle(.iconOnly)
                    }
                    .disabled(controller.isEditingLocked)
                } else {
                    if isKanbanNote {
                        Button {
                            controller.dismissKeyboard()
                            if controller.flushSaveSync() { mode = .board }
                        } label: {
                            Label("Kanban Board", systemImage: "rectangle.split.3x1")
                                .labelStyle(.iconOnly)
                        }
                        .disabled(!controller.isLoaded || controller.isEditingLocked)
                    }

                    Button {
                        togglePreview()
                    } label: {
                        Image(systemName: mode == .preview ? "pencil" : "eye")
                    }
                    .accessibilityLabel(mode == .preview ? "Edit" : "Preview")
                    .disabled(!controller.isLoaded)
                }

                if exportFormat != nil {
                    ProgressView()
                        .accessibilityLabel("Preparing export")
                } else {
                    NoteMoreMenu(
                        sync: model.sync,
                        wordCount: controller.stats.total,
                        shareText: controller.text,
                        noteTitle: noteTitle,
                        isLoaded: controller.isLoaded,
                        isPinned: noteSummary?.isPinned,
                        backlinks: mode == .board ? [] : backlinks,
                        showOutline: mode == .board ? nil : {
                            outline = noteOutline(markdown: controller.text)
                            isShowingOutline = true
                        },
                        rename: {
                            newName = noteTitle
                            isRenaming = true
                        },
                        setPinned: { model.setNotePinned(noteID, pinned: $0) },
                        export: { exportFormat = $0 },
                        openNote: { model.openNoteLink("notepad-note:\($0)", from: controller) }
                    )
                }
            }
        }
        .sheet(item: $exportedNote) { note in
            NoteShareSheet(url: note.url) { exportedNote = nil }
        }
        .sheet(isPresented: $isShowingOutline) {
            OutlineSheet(items: outline) { index, item in
                if mode == .preview {
                    headingJump = PreviewHeadingJump(index: index)
                } else {
                    controller.reveal(utf16Offset: Int(item.utf16Offset))
                }
            }
            .presentationDetents([.medium, .large])
        }
        .task(id: exportFormat) {
            if let exportFormat { await export(exportFormat) }
        }
        .alert("Rename Note", isPresented: $isRenaming) {
            TextField("Name", text: $newName)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                model.renameNote(noteID, title: newName.trimmingCharacters(in: .whitespacesAndNewlines))
            }
            .disabled(newName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .alert("This note changed on disk", isPresented: $controller.hasSaveConflict) {
            Button("Load New Version", role: .destructive) {
                controller.resolveConflictLoadDisk()
            }
            Button("Keep My Version") {
                controller.resolveConflictKeepLocal()
            }
        } message: {
            Text("Load the updated note or keep your current edits.")
        }
        .onChange(of: coreIdentity, initial: true) { _, _ in
            configureControllerIfReady()
        }
        // 只在剛載入時決定預設模式，編輯 front matter 時保留目前畫面
        .onChange(of: controller.isLoaded, initial: true) { _, isLoaded in
            guard isLoaded, !hasAppliedInitialMode else { return }
            hasAppliedInitialMode = true
            if isKanbanNote { mode = .board }
            if model.takeNewNoteFocus(for: noteID) {
                mode = .text
                controller.focusAtEndOfBodyWhenReady()
            }
        }
        .onChange(of: resolvedThemeID) { _, newThemeID in
            controller.updateTheme(themeID: newThemeID)
        }
        .onChange(of: model.editorFontSize) { _, newSize in
            controller.updateFontSize(CGFloat(newSize))
        }
        .onChange(of: model.vaultRevision) { _, _ in
            controller.reloadFromDiskIfClean()
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .inactive {
                controller.flushSaveSync()
            } else if newPhase == .background {
                saveOrPreserveDraft()
            }
        }
        .onAppear {
            model.activeEditor = controller
            controller.reloadFromDiskIfClean()
        }
        .onDisappear {
            if model.activeEditor === controller {
                model.activeEditor = nil
            }
            saveOrPreserveDraft()
        }
    }

    /// 畫面即將消失時存不了檔（衝突、筆記已刪除），草稿另存成新筆記
    private func saveOrPreserveDraft() {
        do {
            try controller.writeRecoveryDraft()
        } catch {
            model.report(error)
        }
        if NoteEditorController.isSyncLocked || controller.isReconcilingSync {
            let editor = controller
            Task {
                while NoteEditorController.isSyncLocked {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                await model.sync.waitForCurrentSync()
                await editor.reconcileAfterSync()
                if !editor.flushSaveSync() { editor.preserveUnsavedDraft() }
                if let reopened = model.activeEditor,
                   reopened !== editor,
                   reopened.noteID == editor.noteID {
                    await reopened.reconcileAfterSync()
                }
                await model.refreshList(incrementRevision: true)?.value
            }
            return
        }
        if !controller.flushSaveSync() {
            controller.preserveUnsavedDraft()
        }
    }

    private func configureControllerIfReady() {
        guard let core = model.core else { return }
        controller.configure(
            core: core,
            themeID: resolvedThemeID,
            fontSize: model.editorFontSize,
            onSaved: { summary in
                model.noteSaved(summary)
            },
            onError: { error in
                model.report(error)
            }
        )
    }

    private func togglePreview() {
        if mode == .text {
            controller.dismissKeyboard()
            controller.flushSave()
        }
        mode = mode == .preview ? .text : .preview
    }

    private func export(_ format: NoteExportFormat) async {
        defer { exportFormat = nil }
        controller.dismissKeyboard()
        guard let core = model.core, await controller.flushSaveAsync(), !Task.isCancelled else { return }
        let id = noteID
        let theme = resolvedThemeID
        let title = controller.summary?.title ?? noteTitle

        do {
            let html = try await Task.detached(priority: .userInitiated) {
                try core.exportHtml(id: id, themeId: theme)
            }.value
            try Task.checkCancellation()

            let data: Data
            switch format {
            case .html: data = Data(html.utf8)
            case .pdf: data = try await NotePDFRenderer().render(html)
            }
            let note = try await NoteExportFiles.shared.write(data, title: title, format: format)
            if !Task.isCancelled { exportedNote = note }
        } catch {
            if !Task.isCancelled { model.report(error) }
        }
    }
}

/// 筆記的標題清單；點選後關閉並跳到該處
private struct OutlineSheet: View {
    @Environment(\.dismiss) private var dismiss

    let items: [OutlineItem]
    let onSelect: (Int, OutlineItem) -> Void

    var body: some View {
        NavigationStack {
            List(Array(items.enumerated()), id: \.offset) { index, item in
                let title = item.title.trimmingCharacters(in: .whitespaces)
                Button {
                    dismiss()
                    onSelect(index, item)
                } label: {
                    Text(title.isEmpty ? "Untitled Heading" : title)
                        .padding(.leading, CGFloat(item.level - 1) * 14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .foregroundStyle(.primary)
                .accessibilityHint("Heading level \(item.level)")
            }
            .overlay {
                if items.isEmpty {
                    ContentUnavailableView("No headings in this note", systemImage: "list.bullet.indent")
                }
            }
            .navigationTitle("Outline")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
    }
}

/// 導覽列「⋯」更多選單：顯示即時同步狀態、字數統計與系統分享
private struct NoteMoreMenu: View {
    @ObservedObject var sync: SyncController
    let wordCount: UInt32
    let shareText: String
    let noteTitle: String
    let isLoaded: Bool
    let isPinned: Bool?
    let backlinks: [NoteSummary]
    let showOutline: (() -> Void)?
    let rename: () -> Void
    let setPinned: (Bool) -> Void
    let export: (NoteExportFormat) -> Void
    let openNote: (String) -> Void

    private static let numberFormatter: NumberFormatter = {
        let formatter = NumberFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.numberStyle = .decimal
        return formatter
    }()

    private var formattedWordCount: String {
        Self.numberFormatter.string(from: NSNumber(value: wordCount)) ?? "\(wordCount)"
    }

    var body: some View {
        Menu {
            Section {
                Text("Word count: \(formattedWordCount)")
                Text("Sync status: \(sync.statusText)")
            }

            if !backlinks.isEmpty {
                Menu("Linked from") {
                    ForEach(backlinks, id: \.id) { note in
                        Button(note.title.isEmpty ? "Untitled Note" : note.title) {
                            openNote(note.id)
                        }
                    }
                }
            }

            if let showOutline {
                Button(action: showOutline) {
                    Label("Outline", systemImage: "list.bullet.indent")
                }
                .disabled(!isLoaded)
            }

            ShareLink(item: shareText, subject: Text(noteTitle)) {
                Label("Share", systemImage: "square.and.arrow.up")
            }
            .disabled(!isLoaded)

            Button(action: rename) {
                Label("Rename…", systemImage: "pencil")
            }
            .accessibilityLabel("Rename Note")
            .keyboardShortcut("r", modifiers: [.command])
            .disabled(!isLoaded)

            if let isPinned {
                Button {
                    setPinned(!isPinned)
                } label: {
                    Label(isPinned ? "Unpin" : "Pin", systemImage: isPinned ? "pin.slash" : "pin")
                }
                .disabled(!isLoaded)
            }

            Section {
                Button("Export HTML") { export(.html) }
                    .disabled(!isLoaded)
                Button("Export PDF") { export(.pdf) }
                    .disabled(!isLoaded)
            }
        } label: {
            Image(systemName: "ellipsis")
        }
        .accessibilityLabel("More Actions")
    }
}
