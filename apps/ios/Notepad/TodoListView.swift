import SwiftUI

@MainActor
struct TodoListView: View {
    @EnvironmentObject private var model: AppModel
    @AppStorage("notepad.todo.hideCompleted") private var hideCompleted = false
    @State private var form: TodoForm?
    @State private var deletions: [AppModel.TodoChange] = []

    private var canWrite: Bool {
        !model.isWritingTodo && !model.isActivating && model.sync.status != .syncing
    }

    var body: some View {
        let todoNotes = model.notes.filter(\.isTodo)
        let visible = hideCompleted ? model.todos.filter { !$0.item.done } : model.todos

        List {
            ForEach(visible) { entry in
                row(entry, showSource: todoNotes.count > 1)
                    .swipeActions {
                        Button(role: .destructive) {
                            delete(entry)
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                        .disabled(!canWrite)
                    }
            }
        }
        .overlay {
            if visible.isEmpty {
                if model.isActivating {
                    ProgressView()
                } else {
                    ContentUnavailableView("No todos", systemImage: "checklist")
                }
            }
        }
        .navigationTitle("Todo")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Menu {
                    Toggle("Hide Completed", isOn: $hideCompleted)
                } label: {
                    Label("Todo Options", systemImage: "ellipsis.circle")
                }
                Button {
                    form = TodoForm()
                } label: {
                    Label("Add Todo", systemImage: "plus")
                }
                .disabled(!canWrite || (todoNotes.isEmpty && !model.canPrepareTodoList))
            }
        }
        .safeAreaInset(edge: .bottom) {
            if let deletion = deletions.last {
                HStack {
                    Text("Todo deleted")
                    Spacer()
                    Button("Undo") {
                        model.undoTodoDeletion(deletion) {
                            deletions.removeAll { $0.noteID == deletion.noteID }
                        }
                    }
                    .disabled(!canWrite)
                    Button("Dismiss") { deletions.removeAll() }
                        .disabled(model.isWritingTodo)
                }
                .padding()
                .background(.bar)
            }
        }
        .navigationDestination(item: $form) { form in
            TodoFormView(form: form) { text, due in
                if let entry = form.entry {
                    model.changeTodo(entry, onSaved: { change in
                        clearDeletions(after: change)
                        self.form = nil
                    }) { current, index in
                        let edited = text.utf8.elementsEqual(entry.item.text.utf8)
                            ? current : try todoEdit(text: current, index: index, itemText: text)
                        return due == entry.item.due ? edited : try todoSetDue(text: edited, index: index, due: due)
                    }
                } else {
                    model.addTodo(text, due: due) { change in
                        clearDeletions(after: change)
                        self.form = nil
                    }
                }
            }
        }
        .refreshable { await model.refreshNotes() }
        .onChange(of: todoNotes.isEmpty && model.canPrepareTodoList, initial: true) { _, shouldPrepare in
            if shouldPrepare { model.prepareTodoList() }
        }
    }

    private func row(_ entry: TodoEntry, showSource: Bool) -> some View {
        let calendar = VaultDates.calendar
        let today = VaultDates.key(for: .now, in: calendar)
        let due = VaultDates.date(for: entry.item.due, in: calendar)?.formatted(
            Date.FormatStyle(locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone)
                .month(.abbreviated).day().year()
        )
        let overdue = !entry.item.done && !entry.item.due.isEmpty && entry.item.due < today

        return HStack(spacing: 12) {
            Button {
                model.changeTodo(entry, onSaved: { clearDeletions(after: $0) }) {
                    try todoSetDone(text: $0, index: $1, done: !entry.item.done)
                }
            } label: {
                Image(systemName: entry.item.done ? "checkmark.circle.fill" : "circle")
                    .font(.title2)
                    .frame(minWidth: 44, minHeight: 44)
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(entry.item.done ? "Mark incomplete" : "Mark complete")
            .accessibilityHint(Text(entry.item.text))

            Button {
                form = TodoForm(entry: entry)
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    Text(entry.item.text)
                        .strikethrough(entry.item.done)
                        .foregroundStyle(.primary)
                    if let due {
                        Text(due)
                            .font(.caption)
                            .foregroundStyle(overdue ? Color.orange : Color.secondary)
                            .accessibilityLabel(overdue ? "Overdue, \(due)" : "Due \(due)")
                    }
                    if showSource {
                        Text(entry.note.title.isEmpty ? "Untitled Note" : entry.note.title)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Edit text or due date")
        }
        .disabled(!canWrite)
    }

    private func delete(_ entry: TodoEntry) {
        model.changeTodo(entry, onSaved: { change in
            clearDeletions(after: change)
            deletions.append(change)
        }) {
            try todoDelete(text: $0, index: $1)
        }
    }

    private func clearDeletions(after change: AppModel.TodoChange) {
        guard !change.before.utf8.elementsEqual(change.after.utf8) else { return }
        deletions.removeAll { $0.noteID == change.noteID }
    }
}

private struct TodoForm: Hashable {
    let id = UUID()
    var entry: TodoEntry? = nil

    static func == (lhs: Self, rhs: Self) -> Bool { lhs.id == rhs.id }

    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

@MainActor
private struct TodoFormView: View {
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var model: AppModel
    @State private var text: String
    @State private var hasDue: Bool
    @State private var due: Date
    @FocusState private var isFocused: Bool

    let form: TodoForm
    let onSave: (String, String) -> Void

    init(form: TodoForm, onSave: @escaping (String, String) -> Void) {
        self.form = form
        self.onSave = onSave
        let date = VaultDates.date(for: form.entry?.item.due ?? "", in: VaultDates.calendar)
        _text = State(initialValue: form.entry?.item.text ?? "")
        _hasDue = State(initialValue: date != nil)
        _due = State(initialValue: date ?? .now)
    }

    var body: some View {
        let calendar = VaultDates.calendar
        let canWrite = !model.isWritingTodo && !model.isActivating && model.sync.status != .syncing
        let singleLine = text.components(separatedBy: .newlines)
            .joined(separator: " ").trimmingCharacters(in: .whitespaces)
        return Form {
            TextField("Todo text", text: $text)
                .focused($isFocused)
            Toggle("Set Due Date", isOn: $hasDue)
            if hasDue {
                DatePicker("Due Date", selection: $due, displayedComponents: .date)
            }
        }
        .disabled(!canWrite)
        .navigationTitle(form.entry == nil ? "New Todo" : "Edit Todo")
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden()
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button("Cancel") { dismiss() }
                    .disabled(model.isWritingTodo)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button("Save") {
                    onSave(singleLine, hasDue ? VaultDates.key(for: due, in: calendar) : "")
                }
                .disabled(!canWrite || singleLine.isEmpty)
            }
        }
        .onAppear { isFocused = form.entry == nil }
        .environment(\.calendar, calendar)
        .environment(\.locale, Locale(identifier: "en_US"))
        .environment(\.timeZone, calendar.timeZone)
    }
}
