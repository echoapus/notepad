import AppKit
import SwiftUI

@MainActor
struct TodoListView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @Environment(\.undoManager) private var undoManager

    @AppStorage("notepad.todo.hideCompleted") private var hideCompleted = false
    @AppStorage("notepad.todo.selectedList") private var selectedListID = ""
    @State private var entries: [TodoEntry] = []
    @State private var listPrompt: ListPrompt?
    @State private var newText = ""
    @State private var hasNewDueDate = false
    @State private var newDueDate = Date()
    @State private var editingEntry: TodoEntry?
    @State private var draft = ""
    @FocusState private var isEditingText: Bool

    private var isReadOnly: Bool {
        appState.isWritingTodo || appState.isSyncing
    }

    private var lists: [NoteSummary] {
        VaultDates.inCreationOrder(appState.notes.filter(\.isTodo))
    }

    private var selectedList: NoteSummary? {
        let ordered = lists
        return ordered.first(where: { $0.id == selectedListID }) ?? ordered.first
    }

    var body: some View {
        let calendar = VaultDates.calendar
        let today = VaultDates.key(for: Date(), in: calendar)
        let selectedList = self.selectedList
        let listEntries = entries.filter { $0.note.id == selectedList?.id }
        let visibleEntries = hideCompleted ? listEntries.filter { !$0.item.done } : listEntries

        HStack(spacing: 0) {
            listPane
                .frame(width: 200)
            Divider()
            VStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text(selectedList.map(listTitle) ?? "Todo")
                            .font(.title2.weight(.semibold))
                            .lineLimit(1)
                        Spacer()
                        Toggle("Hide Completed", isOn: $hideCompleted)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            TextField("New todo", text: $newText)
                                .onSubmit { addTodo(in: calendar) }
                            Button("Add") { addTodo(in: calendar) }
                                .disabled(sanitizeSingleLine(newText).isEmpty)
                            Toggle("Set Due Date", isOn: $hasNewDueDate)
                        }
                        if hasNewDueDate {
                            DatePicker("Due Date", selection: $newDueDate, displayedComponents: .date)
                                .labelsHidden()
                        }
                    }
                    .frame(maxWidth: 520, alignment: .leading)
                }
                .padding(12)
                .disabled(isReadOnly)
                Divider()

                if visibleEntries.isEmpty {
                    ContentUnavailableView("No todos", systemImage: "checklist")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    List(visibleEntries) { entry in
                        todoRow(entry, today: today, calendar: calendar)
                            .disabled(isReadOnly)
                    }
                    .listStyle(.plain)
                }
            }
        }
        .environment(\.calendar, calendar)
        .environment(\.locale, Locale(identifier: "en_US"))
        .environment(\.timeZone, calendar.timeZone)
        .onChange(of: selectedList?.id, initial: true) { _, id in
            if let id { selectedListID = id }
            editingEntry = nil
        }
        // 與左欄相同，用 sheet(item:) 開啟對話框。
        .sheet(item: $listPrompt) { prompt in
            SidebarTextPromptSheet(fields: prompt.fields) { title in
                guard !isReadOnly else { return }
                switch prompt {
                case .rename(let note):
                    appState.renameNote(id: note.id, newTitle: title)
                case .create:
                    appState.createTodoList(title: title) { selectedListID = $0 }
                }
            }
        }
        .onChange(of: syncController.canPrepareTodoList(for: appState.core), initial: true) { _, canPrepare in
            if canPrepare { appState.prepareTodoList() }
        }
        .onDisappear { appState.clearTodoUndoActions() }
        .task(id: appState.vaultRevision) {
            guard let loaded = await appState.loadTodos() else { return }
            if let editingEntry, !loaded.contains(where: {
                $0.id == editingEntry.id && editingEntry.matches($0.item)
            }) {
                self.editingEntry = nil
            }
            entries = loaded
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var listPane: some View {
        let unfinished = Dictionary(grouping: entries.filter { !$0.item.done }, by: { $0.note.id })
        return VStack(spacing: 0) {
            List(selection: Binding<String?>(
                get: { selectedList?.id },
                set: { if let id = $0 { selectedListID = id } }
            )) {
                ForEach(lists, id: \.id) { note in
                    let count = unfinished[note.id]?.count ?? 0
                    HStack {
                        Text(listTitle(note))
                            .lineLimit(1)
                        Spacer()
                        Text(count.formatted())
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("\(listTitle(note)), \(count) unfinished")
                    .tag(note.id)
                    .contextMenu {
                        Button("Open as Note") { appState.openNote(note) }
                        Button("Rename…") {
                            listPrompt = .rename(note)
                        }
                        .disabled(isReadOnly)
                    }
                }
            }
            .listStyle(.sidebar)
            .accessibilityLabel("Todo Lists")
            Divider()
            // 標準按鈕，和 Add 一樣能清楚看出是否可按。
            Button {
                listPrompt = .create
            } label: {
                Label("New List", systemImage: "plus")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .disabled(isReadOnly)
        }
    }

    private func listTitle(_ note: NoteSummary) -> String {
        note.title.isEmpty ? "Untitled Note" : note.title
    }

    private func todoRow(_ entry: TodoEntry, today: String, calendar: Calendar) -> some View {
        HStack {
            TodoCheckbox(entry: entry)
            if editingEntry?.id == entry.id {
                TextField("Todo text", text: $draft)
                    .focused($isEditingText)
                    .onAppear { isEditingText = true }
                    .onSubmit(commitEdit)
                    .onExitCommand { editingEntry = nil }
                Button("Save", action: commitEdit)
                    .buttonStyle(.borderless)
                    .disabled(sanitizeSingleLine(draft).isEmpty)
                Button("Cancel") { editingEntry = nil }
                    .buttonStyle(.borderless)
            } else {
                Button {
                    editingEntry = entry
                    draft = entry.item.text
                } label: {
                    Text(entry.item.text)
                        .multilineTextAlignment(.leading)
                        .strikethrough(entry.item.done)
                }
                .buttonStyle(.plain)
                .accessibilityHint("Edit todo text")
            }
            Spacer()
            TodoDueButton(entry: entry, today: today, calendar: calendar)
            Button {
                // 使用視窗的復原堆疊，離開文字欄位的輸入焦點。
                if let window = NSApp.keyWindow, window.firstResponder is NSTextView {
                    window.makeFirstResponder(nil)
                }
                editingEntry = nil
                appState.changeTodo(entry, deleteUndoManager: undoManager ?? NSApp.keyWindow?.undoManager) {
                    try todoDelete(text: $0, index: $1)
                }
            } label: {
                Image(systemName: "trash")
            }
            .buttonStyle(.borderless)
            .help("Delete Todo")
            .accessibilityLabel("Delete todo: \(entry.item.text)")
        }
        .font(.body)
        .padding(.vertical, 6)
    }

    private func addTodo(in calendar: Calendar) {
        let text = sanitizeSingleLine(newText)
        guard !isReadOnly, !text.isEmpty else { return }
        editingEntry = nil
        let due = hasNewDueDate ? VaultDates.key(for: newDueDate, in: calendar) : ""
        appState.addTodo(text, due: due, listID: selectedList?.id) {
            newText = ""
            hasNewDueDate = false
        }
    }

    private func commitEdit() {
        let text = sanitizeSingleLine(draft)
        guard !isReadOnly, let entry = editingEntry, !text.isEmpty else { return }
        appState.changeTodo(entry, onSaved: { editingEntry = nil }) {
            try todoEdit(text: $0, index: $1, itemText: text)
        }
    }

    private func sanitizeSingleLine(_ text: String) -> String {
        text
            .replacingOccurrences(of: "\r\n", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\r", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

private enum ListPrompt: Identifiable {
    case create
    case rename(NoteSummary)

    var id: String {
        switch self {
        case .create: "create"
        case .rename(let note): "rename:\(note.id)"
        }
    }

    var fields: SidebarTextPromptSheet.Fields {
        switch self {
        case .create: ("New List", "List Name", "Untitled List", "Create", true)
        case .rename(let note): SidebarTextPromptSheet.renameNoteFields(title: note.title)
        }
    }
}

@MainActor
struct TodoCheckbox: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    let entry: TodoEntry

    var body: some View {
        Toggle(entry.item.text, isOn: Binding(
            get: { entry.item.done },
            set: { done in
                appState.changeTodo(entry) { try todoSetDone(text: $0, index: $1, done: done) }
            }
        ))
        .labelsHidden()
        .accessibilityLabel(Text(entry.item.text))
        .toggleStyle(.checkbox)
        .disabled(appState.isWritingTodo || syncController.status == .syncing)
    }
}

@MainActor
private struct TodoDueButton: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    let entry: TodoEntry
    let today: String
    let calendar: Calendar

    @State private var isShowingDate = false
    @State private var date = Date()
    @State private var editingEntry: TodoEntry?

    private var isOverdue: Bool {
        !entry.item.done && !entry.item.due.isEmpty && entry.item.due < today
    }

    var body: some View {
        let due = VaultDates.date(for: entry.item.due, in: calendar)?.formatted(
            Date.FormatStyle(locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone)
                .month(.abbreviated).day().year()
        ) ?? entry.item.due

        return Button {
            date = VaultDates.date(for: entry.item.due, in: calendar) ?? Date()
            editingEntry = entry
            isShowingDate = true
        } label: {
            if entry.item.due.isEmpty {
                Image(systemName: "calendar.badge.plus")
            } else {
                Text(due)
                    .monospacedDigit()
            }
        }
        .font(.caption)
        .foregroundStyle(isOverdue ? Color.orange : Color.secondary)
        .buttonStyle(.borderless)
        .help(isOverdue ? "Overdue. Change the due date." : "Set Due Date")
        .accessibilityLabel(Text(entry.item.due.isEmpty ? "Set Due Date" : "Due \(due)"))
        .accessibilityHint(Text(isOverdue ? "Overdue" : ""))
        .popover(isPresented: $isShowingDate) {
            VStack(alignment: .leading, spacing: 10) {
                DatePicker("Due Date", selection: $date, displayedComponents: .date)
                HStack {
                    if editingEntry?.item.due.isEmpty == false {
                        Button("Clear") { setDue("") }
                    }
                    Spacer()
                    Button("Set") { setDue(VaultDates.key(for: date, in: calendar)) }
                        .keyboardShortcut(.defaultAction)
                }
                .disabled(appState.isWritingTodo || syncController.status == .syncing)
            }
            .padding()
            .frame(minWidth: 220)
        }
    }

    private func setDue(_ due: String) {
        guard let editingEntry else { return }
        isShowingDate = false
        self.editingEntry = nil
        appState.changeTodo(editingEntry) { try todoSetDue(text: $0, index: $1, due: due) }
    }
}
