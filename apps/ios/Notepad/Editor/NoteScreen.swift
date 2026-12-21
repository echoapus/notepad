import SwiftUI
import UIKit
import PhotosUI
import UniformTypeIdentifiers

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
    @State private var isSwitchingToBoard = false
    @State private var backlinks: [NoteSummary] = []
    @State private var exportFormat: NoteExportFormat?
    @State private var exportedNote: ExportedNote?
    @State private var isRenaming = false
    @State private var isChoosingImage = false
    @State private var isChoosingPhoto = false
    @State private var selectedPhoto: PhotosPickerItem?
    @State private var newName = ""
    @State private var renameOriginalTitle = ""
    @State private var outline: [OutlineItem] = []
    @State private var isShowingOutline = false
    @State private var headingJump: PreviewHeadingJump?
    @State private var wantsTitleFocus = false
    @State private var wantsBodyFocusAfterRename = false
    @State private var isEditingTitle = false
    @State private var isSubmittingTitle = false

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

    private var noteTitle: String { controller.summary?.title ?? noteSummary?.title ?? "Note" }

    private var titleIsLocked: Bool {
        controller.isEditingLocked || controller.hasSaveConflict || controller.isReconcilingSync
            || NoteEditorController.isSyncLocked || model.sync.status == .syncing
    }

    private var isKanbanNote: Bool {
        controller.summary?.isKanban ?? model.summary(id: noteID)?.isKanban ?? false
    }

    // 分段宣告，避免單一運算式超出編譯器的型別檢查時限。
    private var noteContent: some View {
        let palette = editorColors(themeId: resolvedThemeID)
        let background = Color(uiColor: UIColor(hex: palette.background) ?? .systemBackground)
        return ZStack {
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
                    displayTitle: controller.titleIsFirstHeading(noteTitle) ? "" : noteTitle,
                    markdown: controller.text,
                    themeID: resolvedThemeID,
                    vaultPath: model.vaultPath,
                    vaultRevision: model.vaultRevision,
                    previewPreferences: model.previewPreferences,
                    headingJump: headingJump,
                    onOpenNoteLink: { href in
                        model.openNoteLink(href, from: controller)
                    }
                )
            } else {
                textEditor(palette: palette)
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
    }

    private var noteWithToolbar: some View {
        noteContent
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
                            guard !isSwitchingToBoard else { return }
                            let previousMode = mode
                            isSwitchingToBoard = true
                            controller.dismissKeyboard()
                            Task {
                                defer { isSwitchingToBoard = false }
                                if await controller.flushSaveAsync(), mode == previousMode {
                                    mode = .board
                                }
                            }
                        } label: {
                            Label("Kanban Board", systemImage: "rectangle.split.3x1")
                                .labelStyle(.iconOnly)
                        }
                        .disabled(!controller.isLoaded || controller.isEditingLocked || isSwitchingToBoard)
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
                    moreMenu
                }
            }
        }
    }

    private var moreMenu: some View {
        // 先標明型別，編譯器無法從三元運算式推斷 @MainActor 方法與 nil 的共同型別。
        var showOutline: (() -> Void)?
        if mode != .board {
            showOutline = {
                outline = noteOutline(markdown: controller.text)
                isShowingOutline = true
            }
        }
        var toggleNoteProperties: (() -> Void)?
        if mode == .text, controller.showsNoteProperties || controller.bodyStart > 0 {
            toggleNoteProperties = { controller.toggleNoteProperties() }
        }
        return NoteMoreMenu(
            sync: model.sync,
            wordCount: controller.stats.total,
            shareText: controller.text,
            noteTitle: noteTitle,
            isLoaded: controller.isLoaded,
            isPinned: noteSummary?.isPinned,
            backlinks: mode == .board ? [] : backlinks,
            showOutline: showOutline,
            showsNoteProperties: controller.showsNoteProperties,
            toggleNoteProperties: toggleNoteProperties,
            canEdit: !controller.isEditingLocked,
            canRename: !titleIsLocked && !isSubmittingTitle,
            chooseImage: mode == .text && controller.canImportImages ? { isChoosingImage = true } : nil,
            choosePhoto: mode == .text && controller.canImportImages ? { isChoosingPhoto = true } : nil,
            rename: {
                if mode == .text {
                    wantsTitleFocus = true
                } else {
                    renameOriginalTitle = noteTitle
                    newName = controller.pendingTitleDraft?.title ?? noteTitle
                    isRenaming = true
                }
            },
            setPinned: { model.setNotePinned(noteID, pinned: $0) },
            export: { exportFormat = $0 },
            openNote: { model.openNoteLink("notepad-note:\($0)", from: controller) }
        )
    }

    private var noteWithDialogs: some View {
        noteWithToolbar
        .fileImporter(isPresented: $isChoosingImage, allowedContentTypes: [.image]) { result in
            controller.importImages {
                let url = try result.get()
                let accessed = url.startAccessingSecurityScopedResource()
                defer { if accessed { url.stopAccessingSecurityScopedResource() } }
                return [ImportedImage.detected(data: try Data(contentsOf: url), fallbackExtension: url.pathExtension)]
            }
        }
        .photosPicker(isPresented: $isChoosingPhoto, selection: $selectedPhoto,
                      matching: .images, preferredItemEncoding: .current)
        .onChange(of: selectedPhoto) { _, item in
            guard let item else { return }
            selectedPhoto = nil
            controller.importImages {
                guard let data = try await item.loadTransferable(type: Data.self),
                      let ext = item.supportedContentTypes.filter({ $0.conforms(to: .image) })
                        .compactMap(\.preferredFilenameExtension).first
                else { throw CocoaError(.fileReadCorruptFile) }
                return [ImportedImage.detected(data: data, fallbackExtension: ext)]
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
                commitTitle(newName, originalTitle: renameOriginalTitle, moveToBody: false)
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
    }

    var body: some View {
        noteWithDialogs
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
                wantsTitleFocus = true
            }
        }
        .onChange(of: resolvedThemeID) { _, newThemeID in
            controller.updateTheme(themeID: newThemeID)
        }
        .onChange(of: mode) { _, newMode in
            if newMode != .text {
                wantsTitleFocus = false
                wantsBodyFocusAfterRename = false
            }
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
            wantsTitleFocus = false
            wantsBodyFocusAfterRename = false
            if model.activeEditor === controller {
                model.activeEditor = nil
            }
            saveOrPreserveDraft()
        }
    }

    private func textEditor(palette: EditorPalette) -> some View {
        VStack(spacing: 0) {
            let draft = controller.pendingTitleDraft
            if wantsTitleFocus || isEditingTitle || draft != nil || !controller.titleIsFirstHeading(noteTitle) {
                NoteTitleField(
                    title: noteTitle,
                    draft: draft,
                    color: UIColor(hex: palette.foreground) ?? .label,
                    tint: UIColor(hex: palette.cursor) ?? .label,
                    isLocked: titleIsLocked || isSubmittingTitle,
                    wantsFocus: $wantsTitleFocus,
                    isEditing: $isEditingTitle,
                    onEndEditing: commitTitle
                )
                .frame(maxWidth: NoteReadingLayout.maxTextWidth)
                .padding(.horizontal, NoteReadingLayout.horizontalMargin)
                .frame(maxWidth: .infinity)
                .padding(.top, NoteReadingLayout.topMargin)
            }
            MarkdownTextView(controller: controller, linkableNotes: model.notes, palette: palette) {
                wantsTitleFocus = false
                wantsBodyFocusAfterRename = false
            }
            .onDrop(of: [.image], isTargeted: nil) { providers in
                guard controller.canImportImages else { return false }
                // Begin item-provider reads during the drop callback, while the providers are valid.
                let images = AsyncThrowingStream<ImportedImage, Error> { continuation in
                    let group = DispatchGroup()
                    for provider in providers {
                        let imageIdentifiers = provider.registeredTypeIdentifiers.filter {
                            UTType($0)?.conforms(to: .image) == true
                        }
                        guard let identifier = imageIdentifiers.first(where: {
                            UTType($0)?.preferredFilenameExtension != nil
                        }) ?? imageIdentifiers.first else { continue }
                        let ext = UTType(identifier)?.preferredFilenameExtension ?? "png"
                        group.enter()
                        provider.loadDataRepresentation(forTypeIdentifier: identifier) { data, error in
                            defer { group.leave() }
                            if let data {
                                continuation.yield(ImportedImage.detected(data: data, fallbackExtension: ext))
                            } else {
                                continuation.finish(throwing: error ?? CocoaError(.fileReadCorruptFile))
                            }
                        }
                    }
                    group.notify(queue: .main) { continuation.finish() }
                }
                controller.importImages {
                    var results: [ImportedImage] = []
                    for try await image in images { results.append(image) }
                    return results
                }
                return true
            }
        }
    }

    private func commitTitle(
        _ input: String?, originalTitle: String, moveToBody: Bool,
        retryingDraft: NoteEditorController.TitleDraft? = nil
    ) {
        guard !isSubmittingTitle else { return }
        guard let input, originalTitle == noteTitle,
              retryingDraft == nil || retryingDraft == controller.pendingTitleDraft else {
            if moveToBody { focusBodyAfterTitle() }
            return
        }
        let title = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != noteTitle else {
            controller.pendingTitleDraft = nil
            if moveToBody { focusBodyAfterTitle() }
            return
        }
        let draft = NoteEditorController.TitleDraft(title: title, originalTitle: originalTitle)
        controller.pendingTitleDraft = draft
        guard !controller.hasSaveConflict else { return }
        isSubmittingTitle = true
        wantsBodyFocusAfterRename = moveToBody
        Task {
            await submitTitle(draft)
            isSubmittingTitle = false
            if wantsBodyFocusAfterRename {
                wantsBodyFocusAfterRename = false
                focusBodyAfterTitle()
            }
        }
    }

    private func submitTitle(_ draft: NoteEditorController.TitleDraft) async {
        // 保留控制器直到同步結束，即使使用者已離開這個畫面。
        while controller.pendingTitleDraft == draft, !controller.hasSaveConflict {
            if NoteEditorController.isSyncLocked || model.sync.status == .syncing {
                await model.sync.waitForCurrentSync()
                if NoteEditorController.isSyncLocked || model.sync.status == .syncing {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                    continue
                }
                await controller.reconcileAfterSync()
                continue
            }
            if titleIsLocked {
                try? await Task.sleep(nanoseconds: 25_000_000)
                continue
            }
            let editor = model.activeEditor.flatMap { $0.noteID == noteID ? $0 : nil } ?? controller
            if editor !== controller {
                if editor.isReconcilingSync || editor.isEditingLocked {
                    try? await Task.sleep(nanoseconds: 25_000_000)
                    continue
                }
                guard await controller.flushSaveAsync(), controller.pendingTitleDraft == draft,
                      editor === model.activeEditor, editor.pendingTitleDraft == nil else { return }
            }
            let succeeded: Bool = await withCheckedContinuation { completion in
                model.renameNote(noteID, title: draft.title, editor: editor, expectedTitle: draft.originalTitle) {
                    completion.resume(returning: $0)
                }
            }
            if succeeded {
                controller.pendingTitleDraft = nil
                return
            }
            if !NoteEditorController.isSyncLocked, model.sync.status != .syncing, !editor.isReconcilingSync { return }
        }
    }

    private func focusBodyAfterTitle() {
        guard model.activeEditor === controller, mode == .text else { return }
        controller.focusAtBodyStartWhenReady()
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
                await finishDeferredSave(for: editor)
            }
            return
        }
        if controller.isSaving {
            let editor = controller
            Task {
                await finishDeferredSave(for: editor)
            }
            return
        }
        if !controller.flushSaveSync() {
            controller.preserveUnsavedDraft()
        }
    }

    private func finishDeferredSave(for editor: NoteEditorController) async {
        if !(await editor.flushSaveAsync()) {
            while NoteEditorController.isSyncLocked || editor.isReconcilingSync || editor.isSaving {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            if editor.isDirty {
                editor.preserveUnsavedDraft()
            }
        }
        if let reopened = model.activeEditor,
           reopened !== editor,
           reopened.noteID == editor.noteID {
            await reopened.reconcileAfterSync()
        }
        await model.refreshList(incrementRevision: true)?.value
    }

    private func configureControllerIfReady() {
        guard let core = model.core else { return }
        controller.configure(
            core: core,
            themeID: resolvedThemeID,
            fontSize: model.editorFontSize,
            // 只捕捉 model：捕捉整個畫面會連同 controller 一起留住，關閉筆記後無法釋放。
            onSaved: { [model = model] summary in
                model.noteSaved(summary)
            },
            onError: { [model = model] error in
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
        let style = model.previewPreferences.style

        do {
            let html = try await Task.detached(priority: .userInitiated) {
                try core.exportHtmlWithStyle(id: id, themeId: theme, style: style)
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

private struct NoteTitleField: UIViewRepresentable {
    let title: String
    let draft: NoteEditorController.TitleDraft?
    let color: UIColor
    let tint: UIColor
    let isLocked: Bool
    @Binding var wantsFocus: Bool
    @Binding var isEditing: Bool
    let onEndEditing: (String?, String, Bool, NoteEditorController.TitleDraft?) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextField {
        let field = TitleTextField()
        field.accessibilityLabel = "Note Title"
        field.adjustsFontForContentSizeCategory = true
        field.font = UIFontMetrics(forTextStyle: .title1).scaledFont(for: .systemFont(ofSize: 27, weight: .bold))
        field.returnKeyType = .next
        field.delegate = context.coordinator
        field.focusWhenAttached = { [weak coordinator = context.coordinator] field in
            coordinator?.requestFocus(for: field)
        }
        return field
    }

    func updateUIView(_ field: UITextField, context: Context) {
        context.coordinator.parent = self
        field.textColor = color
        field.tintColor = tint
        let displayTitle = draft?.title ?? title
        if !field.isFirstResponder, field.text != displayTitle { field.text = displayTitle }
        field.isEnabled = !isLocked
        context.coordinator.requestFocus(for: field)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextField, context: Context) -> CGSize? {
        guard let width = proposal.width else { return nil }
        return CGSize(width: width, height: max(44, uiView.intrinsicContentSize.height))
    }

    static func dismantleUIView(_ field: UITextField, coordinator: Coordinator) {
        coordinator.cancelFocusRequest()
        if field.isFirstResponder { field.resignFirstResponder() }
    }

    private final class TitleTextField: UITextField {
        var focusWhenAttached: ((UITextField) -> Void)?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { focusWhenAttached?(self) }
        }
    }

    @MainActor
    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: NoteTitleField
        private var initialText: String?
        private var originalTitle = ""
        private var initialDraft: NoteEditorController.TitleDraft?
        private var didPressReturn = false
        private var focusTask: Task<Void, Never>?

        init(_ parent: NoteTitleField) { self.parent = parent }

        func requestFocus(for field: UITextField) {
            guard focusTask == nil, parent.wantsFocus, !parent.isLocked else { return }
            focusTask = Task { [weak self, weak field] in
                defer { self?.focusTask = nil }
                for attempt in 0..<10 {
                    guard let self, let field, !Task.isCancelled,
                          self.parent.wantsFocus, !self.parent.isLocked else { return }
                    if field.window != nil, field.becomeFirstResponder() {
                        field.selectedTextRange = field.textRange(
                            from: field.beginningOfDocument, to: field.endOfDocument
                        )
                        self.parent.wantsFocus = false
                        return
                    }
                    if attempt < 9 { try? await Task.sleep(nanoseconds: 50_000_000) }
                }
                guard let self, !Task.isCancelled else { return }
                self.parent.wantsFocus = false
            }
        }

        func cancelFocusRequest() {
            focusTask?.cancel()
        }

        func textFieldDidBeginEditing(_ textField: UITextField) {
            initialText = textField.text ?? ""
            originalTitle = parent.title
            initialDraft = parent.draft
            parent.isEditing = true
        }

        func textFieldDidEndEditing(_ textField: UITextField) {
            let text = textField.text ?? ""
            let moveToBody = didPressReturn
            let edited = initialText != nil && text != initialText
            let retryingDraft = moveToBody && !edited ? initialDraft : nil
            let input = edited || retryingDraft != nil ? text : nil
            let originalTitle = self.originalTitle
            initialText = nil
            initialDraft = nil
            didPressReturn = false
            let parent = self.parent
            DispatchQueue.main.async {
                parent.onEndEditing(input, originalTitle, moveToBody, retryingDraft)
                parent.isEditing = false
            }
        }

        func textFieldShouldBeginEditing(_ textField: UITextField) -> Bool { !parent.isLocked }

        func textField(
            _ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String
        ) -> Bool {
            !parent.isLocked
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            guard textField.markedTextRange == nil else { return true }
            didPressReturn = true
            if !textField.resignFirstResponder() { didPressReturn = false }
            return false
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
    let showsNoteProperties: Bool
    let toggleNoteProperties: (() -> Void)?
    let canEdit: Bool
    let canRename: Bool
    let chooseImage: (() -> Void)?
    let choosePhoto: (() -> Void)?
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

            if let chooseImage, let choosePhoto {
                Button(action: chooseImage) {
                    Label("Insert Image…", systemImage: "photo")
                }
                .accessibilityLabel("Insert Image")
                .keyboardShortcut("i", modifiers: [.command, .shift])
                Button(action: choosePhoto) {
                    Label("Choose Photo…", systemImage: "photo.on.rectangle")
                }
                .accessibilityLabel("Choose Photo")
                .keyboardShortcut("i", modifiers: [.command, .option])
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
            .disabled(!isLoaded || !canRename)

            if let toggleNoteProperties {
                let label = showsNoteProperties ? "Hide Note Properties" : "Show Note Properties"
                Button(action: toggleNoteProperties) {
                    Label(label, systemImage: "doc.text")
                }
                .accessibilityLabel(label)
                .keyboardShortcut("p", modifiers: [.command, .shift])
                .disabled(!isLoaded || !canEdit)
            }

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
