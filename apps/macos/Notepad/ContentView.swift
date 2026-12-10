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
        .onChange(of: syncController.status == .syncing, initial: true) { _, isSyncing in
            EditorController.isSyncLocked = isSyncing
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
                get: { syncController.deletionAlert != nil },
                set: { if !$0 { syncController.dismissDeletion() } }
            ),
            presenting: syncController.deletionAlert
        ) { pending in
            Button("這次先不同步", role: .cancel) { syncController.dismissDeletion() }
                .keyboardShortcut(.defaultAction)
            Button("從另一端還原") {
                syncController.resolveDeletion(.restore(fingerprint: pending.fingerprint))
            }
            Button("把刪除同步到另一端", role: .destructive) {
                syncController.resolveDeletion(.allow(fingerprint: pending.fingerprint))
            }
        } message: { pending in
            Text("本機少了 \(pending.localMissing) 個、遠端少了 \(pending.remoteMissing) 個（共 \(pending.total) 個已同步檔案）。")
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
