import SwiftUI

struct ContentView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    private var windowTitle: String {
        guard let tab = appState.selectedTab else { return "HamsterNut" }
        return tab.title.isEmpty ? "Untitled Note" : tab.title
    }

    var body: some View {
        Group {
            if appState.core == nil || appState.isVaultMissing {
                WelcomeView()
                    .navigationTitle("HamsterNut")
            } else {
                NavigationSplitView(columnVisibility: $appState.columnVisibility) {
                    SidebarView()
                        .navigationSplitViewColumnWidth(min: 200, ideal: 250, max: 380)
                } detail: {
                    TabbedEditorArea()
                        .navigationTitle(windowTitle)
                }
            }
        }
        .task {
            appState.bindSyncController(syncController)
            appState.restoreSavedVaultIfNeeded()
        }
        .alert("Error", isPresented: $appState.isShowingError) {
            Button("OK", role: .cancel) {
                appState.errorMessage = nil
            }
        } message: {
            Text(appState.errorMessage ?? "")
        }
        .alert(
            "Sync will delete many files",
            isPresented: Binding(
                get: { syncController.deletionAlert != nil },
                set: { if !$0 { syncController.dismissDeletion() } }
            ),
            presenting: syncController.deletionAlert
        ) { pending in
            Button("Later", role: .cancel) { syncController.dismissDeletion() }
                .keyboardShortcut(.defaultAction)
            Button("Restore Files") {
                syncController.resolveDeletion(.restore(fingerprint: pending.fingerprint))
            }
            Button("Sync Deletions", role: .destructive) {
                syncController.resolveDeletion(.allow(fingerprint: pending.fingerprint))
            }
        } message: { pending in
            Text("""
                Of the \(pending.total) synced \(pending.total == 1 ? "file" : "files"), \
                this device is missing \(pending.localMissing) \(pending.localMissing == 1 ? "file" : "files") \
                and the sync destination is missing \(pending.remoteMissing) \(pending.remoteMissing == 1 ? "file" : "files").
                """)
        }
        .sheet(isPresented: $appState.isShowingTrash) {
            TrashView {
                appState.handleTrashChanged()
            }
            .environmentObject(appState)
        }
        .sheet(isPresented: $appState.isShowingQuickOpen, onDismiss: {
            appState.restoreFocusAfterQuickOpen()
        }) {
            QuickOpenView()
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
                Text("HamsterNut")
                    .font(.largeTitle.weight(.semibold))

                Text("Choose a folder for your Markdown notes.\nYour notes are stored locally as plain text .md files.")
                    .font(.body)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 360)
            }

            if appState.isLoadingTree {
                ProgressView("Opening notes folder…")
                    .padding(.top, 4)
            } else {
                Button {
                    appState.chooseVault()
                } label: {
                    Label("Choose Notes Folder", systemImage: "folder.badge.plus")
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
