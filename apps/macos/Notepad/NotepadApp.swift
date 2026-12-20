import AppKit
import Combine
import SwiftUI

private struct NotepadWindowKey: FocusedValueKey {
    typealias Value = Bool
}

private extension FocusedValues {
    var isNotepadWindow: Bool? {
        get { self[NotepadWindowKey.self] }
        set { self[NotepadWindowKey.self] = newValue }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    weak var appState: AppState?

    func applicationWillFinishLaunching(_ notification: Notification) {
        // App 有自己的分頁；關掉系統視窗分頁，避免 Window 選單重複出現切換分頁的項目。
        NSWindow.allowsAutomaticWindowTabbing = false
        let center = NotificationCenter.default
        center.addObserver(
            self,
            selector: #selector(windowWillBeginSheet(_:)),
            name: NSWindow.willBeginSheetNotification,
            object: nil
        )
        center.addObserver(
            self,
            selector: #selector(windowDidBecomeKey(_:)),
            name: NSWindow.didBecomeKeyNotification,
            object: nil
        )
    }

    @objc private func windowWillBeginSheet(_ notification: Notification) {
        guard let parent = notification.object as? NSWindow else { return }
        Self.allowTerminationForSheets(of: parent)
        // willBeginSheetNotification 觸發時 sheet 視窗可能尚未掛上，等下一個主執行緒回合再設一次。
        Task { [weak parent] in
            guard let parent else { return }
            Self.allowTerminationForSheets(of: parent)
        }
    }

    @objc private func windowDidBecomeKey(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, window.sheetParent != nil else { return }
        window.preventsApplicationTerminationWhenModal = false
    }

    private static func allowTerminationForSheets(of parent: NSWindow) {
        parent.attachedSheet?.preventsApplicationTerminationWhenModal = false
        for sheet in parent.sheets {
            sheet.preventsApplicationTerminationWhenModal = false
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        appState?.commitTitleEditing()
        if appState?.isSyncing == true || appState?.hasPendingVaultChanges == true {
            Task { [weak appState] in
                let saved = await appState?.waitForSyncAndSaveBeforeTermination() ?? false
                sender.reply(toApplicationShouldTerminate: saved)
            }
            return .terminateLater
        }
        return appState?.saveBeforeTermination() == false ? .terminateCancel : .terminateNow
    }
}

@main
struct NotepadApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var appState = AppState()
    @StateObject private var syncController = SyncController()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(appState)
                .environmentObject(syncController)
                .preferredColorScheme(appState.preferredColorScheme)
                .frame(minWidth: 720, minHeight: 480)
                .focusedSceneValue(\.isNotepadWindow, true)
                .onAppear { appDelegate.appState = appState }
                .onReceive(NotificationCenter.default.publisher(for: NSWindow.didUpdateNotification)) { _ in
                    appState.updateEditorFocus()
                }
        }
        .defaultSize(width: 1100, height: 760)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Note") {
                    appState.createNote()
                }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(appState.core == nil)

                Button("New Kanban Board") {
                    appState.createBoard()
                }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(appState.core == nil)

                Divider()

                Button("Quick Open…") {
                    appState.showQuickOpen()
                }
                .keyboardShortcut("o", modifiers: .command)
                .disabled(appState.core == nil || appState.isShowingTrash || appState.isShowingQuickOpen)

                Button("Search Notes") {
                    appState.focusSearch()
                }
                .keyboardShortcut("f", modifiers: [.command, .shift])
                .disabled(appState.core == nil || appState.isShowingTrash || appState.isShowingQuickOpen)
            }

            NotepadWindowCommands(appState: appState)

            // 沒有說明書，移除只會顯示「Help isn’t available」的選項。
            CommandGroup(replacing: .help) {}

            CommandGroup(replacing: .printItem) {
                Button("Export as HTML…") {
                    appState.exportSelectedTabAsHTML()
                }
                .keyboardShortcut("e", modifiers: [.command, .shift])
                .disabled(appState.core == nil || appState.selectedTab?.mode.isShortcut != false)

                Button("Export as PDF…") {
                    appState.printSelectedTab()
                }
                .disabled(appState.selectedTab?.mode.isShortcut != false)

                Button("Print…") {
                    appState.printSelectedTab()
                }
                .keyboardShortcut("p", modifiers: .command)
                .disabled(appState.selectedTab?.mode.isShortcut != false)
            }

            CommandGroup(replacing: .sidebar) {
                Button("Sidebar") {
                    appState.toggleSidebar()
                }
                .keyboardShortcut("\\", modifiers: .command)
                .disabled(appState.core == nil)
            }

            CommandGroup(after: .sidebar) {
                Button(modeToggleMenuTitle) {
                    appState.toggleSelectedTabMode()
                }
                .keyboardShortcut("p", modifiers: [.command, .shift])
                .disabled(appState.selectedTab?.mode.isShortcut != false)

                Divider()

                Button("Increase Text Size") {
                    appState.increaseEditorFontSize()
                }
                .keyboardShortcut("=", modifiers: .command)
                .disabled(appState.editorFontSize >= AppState.maxEditorFontSize)

                Button("Decrease Text Size") {
                    appState.decreaseEditorFontSize()
                }
                .keyboardShortcut("-", modifiers: .command)
                .disabled(appState.editorFontSize <= AppState.minEditorFontSize)

                Button("Actual Size") {
                    appState.resetEditorFontSize()
                }
                .keyboardShortcut("0", modifiers: .command)
                .disabled(abs(appState.editorFontSize - AppState.defaultEditorFontSize) < 0.01)
            }

            FormatCommands(appState: appState, syncController: syncController)
        }

        Settings {
            SettingsView()
                .environmentObject(appState)
                .environmentObject(syncController)
                .preferredColorScheme(appState.preferredColorScheme)
        }
    }

    private var modeToggleMenuTitle: String {
        guard let tab = appState.selectedTab else { return "Switch to Preview" }
        let isKanban = appState.isKanbanNote(id: tab.noteID)
        switch tab.mode {
        case .board:
            return "Switch to Editor"
        case .edit, .calendar:
            return "Switch to Preview"
        case .preview:
            return isKanban ? "Switch to Kanban" : "Switch to Editor"
        }
    }
}

@MainActor
private struct NotepadWindowCommands: Commands {
    @ObservedObject var appState: AppState
    @FocusedValue(\.isNotepadWindow) private var isNotepadWindow

    var body: some Commands {
        CommandGroup(replacing: .saveItem) {
            Button(closesTab ? "Close Tab" : "Close Window") {
                if closesTab {
                    appState.closeSelectedTab()
                } else {
                    NSApp.keyWindow?.performClose(nil)
                }
            }
            .keyboardShortcut("w", modifiers: .command)

            Divider()
            Button("Reopen Closed Tab") {
                appState.reopenClosedTab()
            }
            .keyboardShortcut("t", modifiers: [.command, .shift])
            .disabled(appState.recentlyClosedTabs.isEmpty)
        }

        CommandGroup(before: .windowArrangement) {
            Button("Show Next Tab") {
                appState.selectAdjacentTab(forward: true)
            }
            .keyboardShortcut(.tab, modifiers: .control)
            .disabled(!closesTab || appState.tabs.count < 2)

            Button("Show Previous Tab") {
                appState.selectAdjacentTab(forward: false)
            }
            .keyboardShortcut(.tab, modifiers: [.control, .shift])
            .disabled(!closesTab || appState.tabs.count < 2)
        }
    }

    private var closesTab: Bool {
        guard let window = NSApp.keyWindow else { return false }
        return isNotepadWindow == true && window.isMainWindow
            && window.attachedSheet == nil && appState.selectedTab != nil && !appState.isVaultMissing
    }
}

@MainActor
private struct FormatCommands: Commands {
    @ObservedObject var appState: AppState
    @ObservedObject var syncController: SyncController
    @FocusedValue(\.insertTable) private var insertTable

    var body: some Commands {
        CommandMenu("Format") {
            Group {
                Button("Bold") {
                    appState.applyFormatToActiveEditor(.bold)
                }
                .keyboardShortcut("b", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Italic") {
                    appState.applyFormatToActiveEditor(.italic)
                }
                .keyboardShortcut("i", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Strikethrough") {
                    appState.applyFormatToActiveEditor(.strikethrough)
                }
                .keyboardShortcut("x", modifiers: [.command, .shift])
                .disabled(!appState.canFormatActiveEditor)

                Button("Inline Code") {
                    appState.applyFormatToActiveEditor(.inlineCode)
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])
                .disabled(!appState.canFormatActiveEditor)
            }

            Divider()

            Group {
                Button("Heading 1") {
                    appState.applyFormatToActiveEditor(.heading(level: 1))
                }
                .keyboardShortcut("1", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Heading 2") {
                    appState.applyFormatToActiveEditor(.heading(level: 2))
                }
                .keyboardShortcut("2", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Heading 3") {
                    appState.applyFormatToActiveEditor(.heading(level: 3))
                }
                .keyboardShortcut("3", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Body") {
                    appState.applyFormatToActiveEditor(.heading(level: 0))
                }
                .keyboardShortcut("0", modifiers: [.command, .option])
                .disabled(!appState.canFormatActiveEditor)
            }

            Divider()

            Group {
                Button("Bulleted List") {
                    appState.applyFormatToActiveEditor(.bulletList)
                }
                .disabled(!appState.canFormatActiveEditor)

                Button("Numbered List") {
                    appState.applyFormatToActiveEditor(.numberedList)
                }
                .disabled(!appState.canFormatActiveEditor)

                Button("Todo List") {
                    appState.applyFormatToActiveEditor(.taskList)
                }
                .disabled(!appState.canFormatActiveEditor)

                Button("Block Quote") {
                    appState.applyFormatToActiveEditor(.quote)
                }
                .disabled(!appState.canFormatActiveEditor)
            }

            Divider()

            Group {
                Button("Insert Link") {
                    appState.applyFormatToActiveEditor(.link)
                }
                .keyboardShortcut("k", modifiers: .command)
                .disabled(!appState.canFormatActiveEditor)

                Button("Insert Image…") {
                    appState.activeEditorController?.chooseImageToInsert()
                }
                .disabled(!canInsert || syncController.status == .syncing)

                Button("Insert Table…") {
                    insertTable?()
                }
                .disabled(!canInsert || insertTable == nil)

                Button("Insert Code Block") {
                    appState.applyCodeBlockWithLastLanguage()
                }
                .keyboardShortcut("c", modifiers: [.command, .shift])
                .disabled(!appState.canFormatActiveEditor)

                Button("Insert Mermaid Flowchart") {
                    appState.applyFormatToActiveEditor(.mermaid)
                }
                .disabled(!canInsert)
            }
        }
    }

    private var canInsert: Bool {
        appState.canFormatActiveEditor && appState.activeEditorController?.isLoaded == true
    }
}
