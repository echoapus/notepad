import SwiftUI

struct ContentView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    var body: some View {
        Group {
            if appState.core == nil {
                WelcomeView()
            } else {
                NavigationSplitView(columnVisibility: $appState.columnVisibility) {
                    SidebarView()
                        .navigationSplitViewColumnWidth(min: 200, ideal: 250, max: 380)
                } detail: {
                    TabbedEditorArea()
                }
            }
        }
        .task {
            appState.bindSyncController(syncController)
            appState.restoreSavedVaultIfNeeded()
        }
        .alert("發生錯誤", isPresented: $appState.isShowingError) {
            Button("確定", role: .cancel) {
                appState.errorMessage = nil
            }
        } message: {
            Text(appState.errorMessage ?? "")
        }
        .alert(
            "同步會刪除大量檔案",
            isPresented: Binding(
                get: { syncController.pendingDeletion != nil },
                set: { if !$0 { syncController.dismissDeletion() } }
            ),
            presenting: syncController.pendingDeletion
        ) { _ in
            Button("還原被刪除的檔案") { syncController.resolveDeletion(.restore) }
            Button("繼續刪除", role: .destructive) { syncController.resolveDeletion(.allow) }
            Button("這次先不同步", role: .cancel) { syncController.dismissDeletion() }
        } message: { pending in
            Text("已同步的 \(pending.total) 個檔案中，有 \(pending.deleted) 個在本機或遠端消失（\(Int(pending.deleted) * 100 / max(Int(pending.total), 1))%）。要怎麼處理？")
        }
        .sheet(isPresented: $appState.isShowingTrash) {
            TrashView {
                appState.handleTrashChanged()
            }
            .environmentObject(appState)
        }
    }
}

private struct WelcomeView: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        VStack(spacing: 20) {
            Image(systemName: "note.text")
                .font(.system(size: 56, weight: .light))
                .foregroundStyle(.tint)

            VStack(spacing: 8) {
                Text("筆記")
                    .font(.largeTitle.weight(.semibold))

                Text("選擇一個資料夾存放您的 Markdown 筆記。\n所有資料皆以純文字 .md 檔案保存在本機。")
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 360)
            }

            if appState.isLoadingTree {
                ProgressView("正在開啟筆記資料夾…")
                    .padding(.top, 4)
            } else {
                Button {
                    appState.chooseVault()
                } label: {
                    Label("選擇筆記資料夾", systemImage: "folder.badge.plus")
                        .frame(minWidth: 160)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .padding(.top, 4)
            }
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
