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
    @State private var hasUserToggledMode: Bool = false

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
        model.summary(id: noteID)?.title ?? controller.summary?.title ?? "筆記"
    }

    private var isKanbanNote: Bool {
        controller.summary?.isKanban ?? model.summary(id: noteID)?.isKanban ?? false
    }

    var body: some View {
        ZStack {
            if let loadError = controller.loadError, !controller.isLoaded {
                ContentUnavailableView {
                    Label("無法開啟筆記", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(loadError)
                } actions: {
                    Button("重試") {
                        controller.loadIfNeeded()
                    }
                    .buttonStyle(.borderedProminent)
                }
            } else if !controller.isLoaded {
                ProgressView("載入中…")
            } else if isPreview {
                PreviewView(
                    markdown: controller.text,
                    themeID: resolvedThemeID,
                    vaultPath: model.core?.vaultPath() ?? "",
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
        .navigationTitle(noteTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    toggleMode()
                } label: {
                    Image(systemName: isPreview ? "pencil" : "eye")
                }
                .accessibilityLabel(isPreview ? "編輯" : "預覽")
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
        .alert("筆記已在其他位置修改", isPresented: $controller.hasSaveConflict) {
            Button("載入新版本", role: .destructive) {
                controller.resolveConflictLoadDisk()
            }
            Button("保留我的版本") {
                controller.resolveConflictKeepLocal()
            }
        } message: {
            Text("這篇筆記的檔案已在其他位置更新，請選擇要載入新版本或保留目前編輯的內容。")
        }
        .onChange(of: coreIdentity, initial: true) { _, _ in
            configureControllerIfReady()
        }
        .onChange(of: isKanbanNote, initial: true) { _, isKanban in
            if isKanban && !hasUserToggledMode {
                isPreview = true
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
            if newPhase == .inactive || newPhase == .background {
                controller.flushSaveSync()
            }
        }
        .onDisappear {
            controller.flushSaveSync()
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
        hasUserToggledMode = true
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
        formatter.locale = Locale(identifier: "zh_Hant_TW")
        formatter.numberStyle = .decimal
        return formatter
    }()

    private var formattedWordCount: String {
        Self.numberFormatter.string(from: NSNumber(value: wordCount)) ?? "\(wordCount)"
    }

    var body: some View {
        Menu {
            Section {
                Text("字數：\(formattedWordCount) 字")
                Text("同步狀態：\(sync.statusText)")
            }

            ShareLink(item: shareText, subject: Text(noteTitle)) {
                Label("分享", systemImage: "square.and.arrow.up")
            }
            .disabled(!isLoaded)
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel("更多")
    }
}
