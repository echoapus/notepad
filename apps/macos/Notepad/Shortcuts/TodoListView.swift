import AppKit
import SwiftUI

@MainActor
struct TodoListView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @Environment(\.undoManager) private var undoManager

    @AppStorage("notepad.todo.hideCompleted") private var hideCompleted = false
    @State private var entries: [StandaloneTodo] = []
    @State private var newText = ""
    @State private var hasNewDueDate = false
    @State private var newDueDate = Date()
    @State private var editingEntry: StandaloneTodo?
    @State private var draft = ""
    @FocusState private var isEditingText: Bool

    private var isReadOnly: Bool {
        appState.isWritingTodo || appState.isSyncing || syncController.status == .syncing
    }

    var body: some View {
        let calendar = VaultDates.calendar
        let today = VaultDates.key(for: Date(), in: calendar)
        let visibleEntries = hideCompleted ? entries.filter { !$0.item.done } : entries

        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Todo")
                        .font(.title2.weight(.semibold))
                        .accessibilityAddTraits(.isHeader)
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
                .disabled(isReadOnly)
            }
            .padding(12)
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
        .environment(\.calendar, calendar)
        .environment(\.locale, Locale(identifier: "en_US"))
        .environment(\.timeZone, calendar.timeZone)
        .onDisappear { appState.clearTodoUndoActions() }
        .task(id: appState.vaultRevision) {
            guard let loaded = await appState.loadStandaloneTodos() else { return }
            if let editingEntry, !loaded.contains(where: {
                $0.index == editingEntry.index && editingEntry.matches($0.item)
            }) {
                self.editingEntry = nil
            }
            entries = loaded
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func todoRow(_ entry: StandaloneTodo, today: String, calendar: Calendar) -> some View {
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
        appState.addTodo(text: text, due: due) {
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

@MainActor
struct TodoCheckbox: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController
    @Environment(\.undoManager) private var undoManager

    let entry: StandaloneTodo
    var registerCompletionUndo = false

    var body: some View {
        Toggle(entry.item.text, isOn: Binding(
            get: { entry.item.done },
            set: { done in
                if registerCompletionUndo, let window = NSApp.keyWindow, window.firstResponder is NSTextView {
                    window.makeFirstResponder(nil)
                }
                let manager = registerCompletionUndo ? undoManager ?? NSApp.keyWindow?.undoManager : nil
                appState.changeTodo(entry, completionUndoManager: manager) {
                    try todoSetDone(text: $0, index: $1, done: done)
                }
            }
        ))
        .labelsHidden()
        .accessibilityLabel(Text(entry.item.text))
        .toggleStyle(.checkbox)
        .disabled(appState.isWritingTodo || appState.isSyncing || syncController.status == .syncing)
    }
}

@MainActor
private struct TodoDueButton: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    let entry: StandaloneTodo
    let today: String
    let calendar: Calendar

    @State private var isShowingDate = false
    @State private var date = Date()
    @State private var editingEntry: StandaloneTodo?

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
                .disabled(appState.isWritingTodo || appState.isSyncing || syncController.status == .syncing)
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
