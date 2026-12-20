import SwiftUI

/// 編輯區底部只顯示需要注意的同步狀態。
@MainActor
struct StatusBarView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    let openNote: (String) -> Void

    @Environment(\.openSettings) private var openSettings
    @State private var isShowingConflicts = false

    var body: some View {
        VStack(spacing: 0) {
            if !syncController.conflicts.isEmpty || attention != nil || syncController.isVaultInTrash {
                HStack(spacing: 12) {
                    if !syncController.conflicts.isEmpty {
                        Button {
                            isShowingConflicts.toggle()
                        } label: {
                            let count = syncController.conflicts.count
                            Label(
                                "\(count) \(count == 1 ? "conflict" : "conflicts")",
                                systemImage: "exclamationmark.triangle.fill"
                            )
                        }
                        .foregroundStyle(Color.accentColor)
                        .help("Review sync conflicts")
                        .accessibilityLabel("Review sync conflicts, \(syncController.conflicts.count) found")
                    }

                    if syncController.isVaultInTrash {
                        Button {
                            appState.settingsTab = .notesFolder
                            openSettings()
                        } label: {
                            Label("Notes folder is in the Trash", systemImage: "exclamationmark.triangle.fill")
                                .fontWeight(.semibold)
                        }
                        .foregroundStyle(Color.red)
                        .help("Sync is paused. Click to open Notes Folder settings.")
                        .accessibilityHint("Opens Notes Folder settings")
                    } else if let attention {
                        Button {
                            syncController.syncNow()
                        } label: {
                            Label(attention.title, systemImage: attention.icon)
                        }
                        .disabled(!syncController.isEnabled)
                        .help(attention.help)
                        .accessibilityHint(attention.help)
                    }

                    Spacer(minLength: 0)
                }
                .buttonStyle(.plain)
                .font(.caption)
                .foregroundStyle(Color("SidebarMuted"))
                .lineLimit(1)
                .padding(.horizontal, 12)
                .frame(height: 26)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .topLeading) {
            // 同步更新隱藏狀態列後，衝突清單仍可使用同一個定位點
            Color.clear
                .frame(width: 1, height: 1)
                .padding(.leading, 12)
                .popover(isPresented: $isShowingConflicts, arrowEdge: .top) {
                    ConflictPopover(conflicts: syncController.conflicts, openNote: openNote)
                }
        }
        .onChange(of: appState.vaultPath) {
            isShowingConflicts = false
        }
    }

    private var attention: (title: String, icon: String, help: String)? {
        switch syncController.status {
        case .idle, .syncing:
            return nil
        case .offline:
            return ("Offline", "wifi.slash", "Retry sync")
        case .pausedForDeletion:
            return (syncController.statusText, "pause.circle", "Review pending deletions")
        case .error(let message):
            return ("Sync failed", "exclamationmark.circle.fill", "\(message) Click to retry.")
        }
    }
}

/// 左欄底部的同步狀態圖示，同步中另外顯示進度；點擊開啟 Sync 設定
@MainActor
struct SyncStatusButton: View {
    @EnvironmentObject private var syncController: SyncController

    var body: some View {
        SyncStatusButtonContent(progress: syncController.progress)
    }
}

@MainActor
private struct SyncStatusButtonContent: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @ObservedObject var progress: SyncProgressMonitor
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        Button {
            appState.settingsTab = .sync
            openSettings()
        } label: {
            Group {
                if syncController.status == .syncing {
                    HStack(spacing: 5) {
                        if let current = progress.current {
                            Text(current.short)
                                .font(.caption)
                                .monospacedDigit()
                                .lineLimit(1)
                                .foregroundStyle(current.isStalled ? Color.orange : Color("SidebarMuted"))
                        }
                        ProgressView().controlSize(.mini)
                    }
                    .fixedSize()
                    .padding(.horizontal, 6)
                } else {
                    Image(systemName: icon)
                        .foregroundStyle(needsAttention ? Color.orange : Color("SidebarMuted"))
                }
            }
            .font(.callout)
            .frame(minWidth: 28, minHeight: 24)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(helpText)
        .accessibilityLabel("Sync Status")
        .accessibilityValue(helpText)
        .accessibilityHint("Opens Sync settings")
    }

    private var needsAttention: Bool {
        syncController.isVaultInTrash || (syncController.status != .idle && syncController.status != .syncing)
    }

    private var icon: String {
        if needsAttention { return "exclamationmark.triangle" }
        if !syncController.isEnabled { return "circle.slash" }
        return syncController.lastSyncDate == nil ? "arrow.triangle.2.circlepath" : "checkmark.circle"
    }

    private var helpText: String {
        let status = progress.current?.detail ?? syncController.statusText
        guard let lastSync = syncController.lastSyncText else { return status }
        return "\(status)\nLast sync: \(lastSync)"
    }
}
