import Foundation
import OSLog
import WidgetKit

extension AppModel {
    nonisolated private static let todoWidgetLog = Logger(subsystem: "com.local.notepad.ios", category: "TodoWidget")

    var canPrepareTodoList: Bool {
        !isActivating && sync.canPrepareTodoList(for: core)
    }

    func prepareTodoList() {
        guard canPrepareTodoList, !notes.contains(where: \.isTodo) else { return }
        performTodoWrite { core in
            let listing = try core.listVault(order: .created)
            if !listing.notes.contains(where: \.isTodo) {
                _ = try core.createTodoList(title: "Todo", notebook: "")
            }
        }
    }

    func addTodo(_ text: String, due: String, onSaved: @escaping (TodoChange) -> Void) {
        let target = VaultDates.inCreationOrder(notes.filter(\.isTodo)).first?.id
        let canCreate = canPrepareTodoList
        guard target != nil || canCreate else { return }
        performTodoWrite(noteID: target, onSuccess: onSaved) { core in
            let id: String
            if let target {
                id = target
            } else if let existing = try VaultDates.inCreationOrder(core.listVault(order: .created).notes.filter(\.isTodo)).first {
                id = existing.id
            } else {
                id = try core.createTodoList(title: "Todo", notebook: "").id
            }
            let change = try saveTodoChange(core: core, noteID: id) { current in
                try todoAdd(text: current, itemText: text, due: due)
            }
            return TodoChange(noteID: id, before: change.before, after: change.after)
        }
    }

    struct TodoChange: Sendable {
        let noteID: String
        let before: String
        let after: String
    }

    func changeTodo(
        _ entry: TodoEntry,
        onSaved: @escaping (TodoChange) -> Void = { _ in },
        _ transform: @escaping @Sendable (String, UInt32) throws -> String
    ) {
        performTodoWrite(noteID: entry.note.id, onSuccess: onSaved) { core in
            let change = try saveTodoChange(core: core, noteID: entry.note.id) { current in
                try transform(current, entry.index(in: current))
            }
            return TodoChange(noteID: entry.note.id, before: change.before, after: change.after)
        }
    }

    func undoTodoDeletion(_ deletion: TodoChange, onResolved: @escaping () -> Void) {
        performTodoWrite(noteID: deletion.noteID, onSuccess: { _ in onResolved() }, onFailure: { error in
            guard let error = error as? CoreError else { return }
            switch error {
            case .InvalidInput, .NotFound: onResolved()
            default: break
            }
        }) { core in
            _ = try saveTodoChange(core: core, noteID: deletion.noteID) { current in
                guard current.utf8.elementsEqual(deletion.after.utf8) else {
                    throw CoreError.InvalidInput(message: "Couldn’t undo the deletion because the todo note changed.")
                }
                return deletion.before
            }
        }
    }

    func applyPendingTodoChanges(core: NotepadCore) async {
        do {
            let pending = try await Task.detached { try TodoWidgetStore.read().pending }.value
            var processed = Set<UUID>()
            for change in pending {
                let apply: @Sendable (NotepadCore) throws -> Void = { core in
                    let document = try core.readNote(id: change.noteID)
                    guard let items = todoParse(text: document.text),
                          let index = Self.pendingIndex(change, in: items),
                          items[Int(index)].done != change.done else { return }
                    let updated = try todoSetDone(text: document.text, index: index, done: change.done)
                    _ = try core.saveNoteIfUnchanged(id: change.noteID, text: updated, expected: document.text)
                }
                do {
                    if let editor = activeEditor, editor.noteID == change.noteID {
                        guard try await editor.performCoordinatedMutation(core: core, apply) else { continue }
                    } else {
                        try await Task.detached { try apply(core) }.value
                    }
                    processed.insert(change.id)
                } catch CoreError.NotFound(_) {
                    processed.insert(change.id)
                } catch {
                    Self.todoWidgetLog.error("Could not apply a queued todo change.")
                }
            }
            if !processed.isEmpty {
                let ids = processed
                try await Task.detached {
                    _ = try TodoWidgetStore.update { $0.pending.removeAll { ids.contains($0.id) } }
                }.value
            }
        } catch {
            Self.todoWidgetLog.error("Could not update the pending todo queue.")
        }
    }

    nonisolated static func pendingIndex(_ change: PendingTodoChange, in items: [TodoItem]) -> UInt32? {
        let index = Int(change.index)
        if items.indices.contains(index), items[index].text.utf8.elementsEqual(change.text.utf8) {
            return change.index
        }
        let matches = items.indices.filter { items[$0].text.utf8.elementsEqual(change.text.utf8) }
        guard matches.count == 1 else { return nil }
        return UInt32(exactly: matches[0])
    }

    nonisolated static func publishTodoWidgetSnapshot(_ entries: [TodoEntry]) {
        let openItems = entries.filter { !$0.item.done }.map { entry in
            TodoWidgetItem(
                noteID: entry.note.id, index: entry.id.index, text: entry.item.text,
                due: entry.item.due, noteTitle: entry.note.title
            )
        }
        do {
            let changed = try TodoWidgetStore.update { store in
                store.items = openItems.filter { item in
                    !store.pending.contains { $0.done && $0.matches(item) }
                }
            }
            if changed { WidgetCenter.shared.reloadAllTimelines() }
        } catch {
            todoWidgetLog.error("Could not publish the todo widget snapshot.")
        }
    }
}
