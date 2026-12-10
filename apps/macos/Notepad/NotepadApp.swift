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

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        appState?.saveBeforeTermination() == false ? .terminateCancel : .terminateNow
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
                Button("新增筆記") {
                    appState.createNote()
                }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(appState.core == nil)

                Button("新增看板") {
                    appState.createBoard()
                }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(appState.core == nil)
            }

            NotepadWindowCommands(appState: appState)

            CommandGroup(replacing: .printItem) {
                Button("列印…") {
                    appState.printSelectedTab()
                }
                .keyboardShortcut("p", modifiers: .command)
                .disabled(appState.selectedTab == nil)
            }

            CommandGroup(replacing: .sidebar) {
                Button("側邊欄") {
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
                .disabled(appState.selectedTab == nil)

                Divider()

                Button("放大字體") {
                    appState.increaseEditorFontSize()
                }
                .keyboardShortcut("=", modifiers: .command)
                .disabled(appState.editorFontSize >= AppState.maxEditorFontSize)

                Button("縮小字體") {
                    appState.decreaseEditorFontSize()
                }
                .keyboardShortcut("-", modifiers: .command)
                .disabled(appState.editorFontSize <= AppState.minEditorFontSize)

                Button("實際大小") {
                    appState.resetEditorFontSize()
                }
                .keyboardShortcut("0", modifiers: .command)
                .disabled(abs(appState.editorFontSize - AppState.defaultEditorFontSize) < 0.01)
            }

            CommandMenu("格式") {
                Group {
                    Button("粗體") {
                        appState.applyFormatToActiveEditor(.bold)
                    }
                    .keyboardShortcut("b", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("斜體") {
                        appState.applyFormatToActiveEditor(.italic)
                    }
                    .keyboardShortcut("i", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("刪除線") {
                        appState.applyFormatToActiveEditor(.strikethrough)
                    }
                    .keyboardShortcut("x", modifiers: [.command, .shift])
                    .disabled(!appState.canFormatActiveEditor)

                    Button("行內程式碼") {
                        appState.applyFormatToActiveEditor(.inlineCode)
                    }
                    .keyboardShortcut("e", modifiers: [.command, .shift])
                    .disabled(!appState.canFormatActiveEditor)
                }

                Divider()

                Group {
                    Button("標題 1") {
                        appState.applyFormatToActiveEditor(.heading(level: 1))
                    }
                    .keyboardShortcut("1", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("標題 2") {
                        appState.applyFormatToActiveEditor(.heading(level: 2))
                    }
                    .keyboardShortcut("2", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("標題 3") {
                        appState.applyFormatToActiveEditor(.heading(level: 3))
                    }
                    .keyboardShortcut("3", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("內文") {
                        appState.applyFormatToActiveEditor(.heading(level: 0))
                    }
                    .keyboardShortcut("0", modifiers: [.command, .option])
                    .disabled(!appState.canFormatActiveEditor)
                }

                Divider()

                Group {
                    Button("插入連結") {
                        appState.applyFormatToActiveEditor(.link)
                    }
                    .keyboardShortcut("k", modifiers: .command)
                    .disabled(!appState.canFormatActiveEditor)

                    Button("插入程式碼區塊") {
                        appState.applyCodeBlockWithLastLanguage()
                    }
                    .keyboardShortcut("c", modifiers: [.command, .shift])
                    .disabled(!appState.canFormatActiveEditor)
                }
            }
        }

        Settings {
            SettingsView(changeVault: { appState.chooseVault() })
                .environmentObject(appState)
                .environmentObject(syncController)
                .preferredColorScheme(appState.preferredColorScheme)
        }
    }

    private var modeToggleMenuTitle: String {
        guard let tab = appState.selectedTab else { return "切換至預覽" }
        let isKanban = appState.isKanbanNote(id: tab.noteID)
        switch tab.mode {
        case .board:
            return "切換至編輯"
        case .edit:
            return "切換至預覽"
        case .preview:
            return isKanban ? "切換至看板" : "切換至編輯"
        }
    }
}

@MainActor
private struct NotepadWindowCommands: Commands {
    @ObservedObject var appState: AppState
    @FocusedValue(\.isNotepadWindow) private var isNotepadWindow

    var body: some Commands {
        CommandGroup(replacing: .saveItem) {
            Button(closesTab ? "關閉分頁" : "關閉視窗") {
                if closesTab {
                    appState.closeSelectedTab()
                } else {
                    NSApp.keyWindow?.performClose(nil)
                }
            }
            .keyboardShortcut("w", modifiers: .command)

            Divider()
            Button("重開分頁") {
                appState.reopenClosedTab()
            }
            .keyboardShortcut("t", modifiers: [.command, .shift])
            .disabled(appState.recentlyClosedTabs.isEmpty)
        }

        CommandGroup(before: .windowArrangement) {
            Button("選擇下一個分頁") {
                appState.selectAdjacentTab(forward: true)
            }
            .keyboardShortcut(.tab, modifiers: .control)
            .disabled(!closesTab || appState.tabs.count < 2)

            Button("選擇上一個分頁") {
                appState.selectAdjacentTab(forward: false)
            }
            .keyboardShortcut(.tab, modifiers: [.control, .shift])
            .disabled(!closesTab || appState.tabs.count < 2)
        }
    }

    private var closesTab: Bool {
        guard let window = NSApp.keyWindow else { return false }
        return isNotepadWindow == true && window.isMainWindow
            && window.attachedSheet == nil && appState.selectedTab != nil
    }
}
