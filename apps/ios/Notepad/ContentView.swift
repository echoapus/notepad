import SwiftUI

@MainActor
struct ContentView: View {
    @EnvironmentObject private var model: AppModel
    @State private var compactColumn: NavigationSplitViewColumn = .sidebar
    @State private var isShowingSettings = false

    var body: some View {
        Group {
            if model.core != nil {
                NavigationSplitView(preferredCompactColumn: $compactColumn) {
                    NoteListView(isShowingSettings: $isShowingSettings)
                } detail: {
                    if let noteID = model.selectedNoteID {
                        NoteScreen(noteID: noteID)
                            .id(noteID)
                    } else {
                        Text("選擇或新增一篇筆記")
                            .foregroundStyle(.secondary)
                    }
                }
                .onChange(of: model.selectedNoteID, initial: true) { _, id in
                    compactColumn = id == nil ? .sidebar : .detail
                }
            } else if model.isOpeningVault {
                ProgressView("正在開啟筆記資料夾…")
            } else {
                Button("開啟筆記資料夾") {
                    Task { await model.openVault() }
                }
            }
        }
        .alert("發生錯誤", isPresented: Binding(
            get: { model.errorMessage != nil },
            set: { if !$0 { model.errorMessage = nil } }
        ), presenting: model.errorMessage) { _ in
            Button("確定", role: .cancel) {}
        } message: { message in
            Text(message)
        }
        .alert("同步會刪除大量檔案", isPresented: Binding(
            get: { model.sync.deletionAlert != nil },
            // 每個按鈕自行處理；在這裡 dismiss 可能早於按鈕動作，讓「繼續刪除」失效
            set: { _ in }
        ), presenting: model.sync.deletionAlert) { pending in
            Button("繼續刪除", role: .destructive) {
                model.sync.resolveDeletion(.allow(fingerprint: pending.fingerprint))
            }
            Button("還原檔案") {
                model.sync.resolveDeletion(.restore(fingerprint: pending.fingerprint))
            }
            Button("稍後", role: .cancel) {
                model.sync.dismissDeletion()
            }
        } message: { pending in
            Text("本機少了 \(pending.localMissing) 個、遠端少了 \(pending.remoteMissing) 個（共 \(pending.total) 個已同步檔案）。")
        }
        .sheet(isPresented: $isShowingSettings) {
            SettingsView(sync: model.sync)
        }
    }
}
