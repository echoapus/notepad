import SwiftUI

@MainActor
struct ContentView: View {
    @EnvironmentObject private var model: AppModel
    @State private var compactColumn: NavigationSplitViewColumn = .sidebar
    @State private var isShowingSettings = false
    @State private var todoRoute: UUID?

    var body: some View {
        Group {
            if model.core != nil {
                NavigationSplitView(preferredCompactColumn: $compactColumn) {
                    NoteListView(
                        isShowingSettings: $isShowingSettings,
                        selection: noteSelection,
                        openTodo: openTodo
                    )
                } detail: {
                    if let todoRoute {
                        TodoListView()
                            .id(todoRoute)
                    } else if let noteID = model.selectedNoteID {
                        NoteScreen(noteID: noteID)
                            .id(noteID)
                    } else {
                        Text("Select or create a note")
                            .foregroundStyle(.secondary)
                    }
                }
                .onAppear {
                    if todoRoute != nil || model.selectedNoteID != nil { compactColumn = .detail }
                }
                .onChange(of: model.selectedNoteID) { _, id in
                    if id != nil { todoRoute = nil }
                    compactColumn = id == nil && todoRoute == nil ? .sidebar : .detail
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
            openTodo()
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

    private func openTodo() {
        todoRoute = UUID()
        compactColumn = .detail
    }

    private var noteSelection: Binding<String?> {
        Binding(
            get: { todoRoute == nil ? model.selectedNoteID : nil },
            set: { id in
                if id != nil {
                    todoRoute = nil
                    compactColumn = .detail
                }
                if todoRoute == nil { model.selectedNoteID = id }
            }
        )
    }
}
