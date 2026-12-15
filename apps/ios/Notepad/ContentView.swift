import SwiftUI

@MainActor
struct ContentView: View {
    @EnvironmentObject private var model: AppModel
    @State private var compactColumn: NavigationSplitViewColumn = .sidebar
    @State private var isShowingSettings = false
    @State private var shortcut: Shortcut?

    private enum Shortcut {
        case allNotes
        case todo(UUID)
        case calendar
    }

    var body: some View {
        Group {
            if model.core != nil {
                NavigationSplitView(preferredCompactColumn: $compactColumn) {
                    NoteListView(
                        isShowingSettings: $isShowingSettings,
                        selection: noteSelection,
                        openAllNotes: { openShortcut(.allNotes) },
                        openTodo: { openShortcut(.todo(UUID())) },
                        openCalendar: { openShortcut(.calendar) }
                    )
                } detail: {
                    NavigationStack(path: $model.notePath) {
                        detailRoot
                            .navigationDestination(for: NoteRoute.self) { route in
                                NoteScreen(noteID: route.id)
                                    .id(route.id)
                            }
                    }
                }
                .onAppear {
                    if shortcut != nil || model.selectedNoteID != nil { compactColumn = .detail }
                }
                .onChange(of: model.selectedNoteID) { _, id in
                    if id != nil { shortcut = nil }
                    if shortcut == nil { model.notePath.removeAll() }
                    compactColumn = id == nil && shortcut == nil ? .sidebar : .detail
                }
            } else if model.isOpeningVault {
                ProgressView("Opening notes folder…")
            } else {
                Button("Open Notes Folder") {
                    Task { await model.openVault() }
                }
            }
        }
        .onOpenURL { url in
            guard url == TodoWidgetStore.todoURL else { return }
            isShowingSettings = false
            openShortcut(.todo(UUID()))
        }
        .alert("Error", isPresented: Binding(
            get: { model.errorMessage != nil },
            set: { if !$0 { model.errorMessage = nil } }
        ), presenting: model.errorMessage) { _ in
            Button("OK", role: .cancel) {}
        } message: { message in
            Text(message)
        }
        .alert("Sync will delete many files", isPresented: Binding(
            get: { model.sync.deletionAlert != nil },
            // 每個按鈕自行處理；在這裡 dismiss 可能早於按鈕動作，讓「繼續刪除」失效
            set: { _ in }
        ), presenting: model.sync.deletionAlert) { pending in
            Button("Sync Deletions", role: .destructive) {
                model.resolveSyncDeletion(.allow(fingerprint: pending.fingerprint))
            }
            Button("Restore Files") {
                model.resolveSyncDeletion(.restore(fingerprint: pending.fingerprint))
            }
            Button("Later", role: .cancel) {
                model.sync.dismissDeletion()
            }
        } message: { pending in
            Text("""
                Of the \(pending.total) synced \(pending.total == 1 ? "file" : "files"), \
                this device is missing \(pending.localMissing) \(pending.localMissing == 1 ? "file" : "files") \
                and the sync destination is missing \(pending.remoteMissing) \(pending.remoteMissing == 1 ? "file" : "files").
                """)
        }
        .sheet(isPresented: $isShowingSettings) {
            SettingsView(sync: model.sync)
        }
    }

    @ViewBuilder
    private var detailRoot: some View {
        switch shortcut {
        case .allNotes:
            AllNotesScreen()
        case .todo(let id):
            TodoListView().id(id)
        case .calendar:
            CalendarScreen()
        case nil:
            if let noteID = model.selectedNoteID {
                NoteScreen(noteID: noteID).id(noteID)
            } else {
                Text("Select or create a note")
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func openShortcut(_ shortcut: Shortcut) {
        model.notePath.removeAll()
        self.shortcut = shortcut
        compactColumn = .detail
    }

    private var noteSelection: Binding<String?> {
        Binding(
            get: { shortcut == nil ? model.selectedNoteID : nil },
            set: { id in
                if id != nil {
                    model.notePath.removeAll()
                    shortcut = nil
                    compactColumn = .detail
                }
                if shortcut == nil { model.selectedNoteID = id }
            }
        )
    }
}
