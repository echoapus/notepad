import SwiftUI

/// 單一筆記畫面：負責載入／自動儲存、編輯與預覽切換、字數與同步狀態選單、衝突處理與背景存檔
@MainActor
struct NoteScreen: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.scenePhase) private var scenePhase

    private let noteID: String

    @StateObject private var controller: NoteEditorController
    @State private var isPreview: Bool = false
    @State private var hasAppliedInitialMode: Bool = false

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

    private var noteTitle: String {
        model.summary(id: noteID)?.title ?? controller.summary?.title ?? "Note"
    }

    private var isKanbanNote: Bool {
        controller.summary?.isKanban ?? model.summary(id: noteID)?.isKanban ?? false
    }

    var body: some View {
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
            } else if isPreview {
                PreviewView(
                    markdown: controller.text,
                    themeID: resolvedThemeID,
                    vaultPath: model.vaultPath,
                    editorFontSize: model.editorFontSize,
                    onOpenNoteLink: { href in
                        model.openNoteLink(href)
                    }
                )
            } else {
                MarkdownTextView(controller: controller)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // iOS 沒有狀態列，同步鎖定編輯時在上方提示
        .overlay(alignment: .top) {
            if model.sync.status == .syncing, !isPreview, controller.isLoaded {
                Label("Editing is paused during sync", systemImage: "arrow.triangle.2.circlepath")
                    .font(.footnote)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(.regularMaterial, in: Capsule())
                    .padding(.top, 8)
                    .allowsHitTesting(false)
            }
        }
        .navigationTitle(noteTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    toggleMode()
                } label: {
                    Image(systemName: isPreview ? "pencil" : "eye")
                }
                .accessibilityLabel(isPreview ? "Edit" : "Preview")
                .disabled(!controller.isLoaded)

                NoteMoreMenu(
                    sync: model.sync,
                    wordCount: controller.stats.total,
                    shareText: controller.text,
                    noteTitle: noteTitle,
                    isLoaded: controller.isLoaded
                )
            }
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
        // 只在剛載入時決定預設模式；編輯中加上 kanban: true 不會把人踢到預覽
        .onChange(of: controller.isLoaded, initial: true) { _, isLoaded in
            guard isLoaded, !hasAppliedInitialMode else { return }
            hasAppliedInitialMode = true
            if isKanbanNote { isPreview = true }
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

    private func toggleMode() {
        if !isPreview {
            controller.dismissKeyboard()
            controller.flushSave()
        }
        isPreview.toggle()
    }
}

/// 導覽列「⋯」更多選單：顯示即時同步狀態、字數統計與系統分享
private struct NoteMoreMenu: View {
    @ObservedObject var sync: SyncController
    let wordCount: UInt32
    let shareText: String
    let noteTitle: String
    let isLoaded: Bool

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

            ShareLink(item: shareText, subject: Text(noteTitle)) {
                Label("Share", systemImage: "square.and.arrow.up")
            }
            .disabled(!isLoaded)
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel("More Actions")
    }
}
