import Foundation

struct StandaloneTodo: Identifiable, Sendable {
    struct ID: Hashable, Sendable {
        let index: UInt32
        let text: String
        let done: Bool
        let due: String
    }

    let index: UInt32
    let item: TodoItem

    var id: ID {
        ID(index: index, text: item.text, done: item.done, due: item.due)
    }

    func matches(_ candidate: TodoItem) -> Bool {
        candidate.text.utf8.elementsEqual(item.text.utf8) && candidate.done == item.done && candidate.due == item.due
    }

    func checkedIndex(in current: String) throws -> UInt32 {
        guard let items = todoParse(text: current),
              Int(index) < items.count, matches(items[Int(index)]) else {
            throw CoreError.InvalidInput(message: "This todo changed. Select it again.")
        }
        return index
    }

    static func load(core: NotepadCore) throws -> [StandaloneTodo] {
        guard let items = todoParse(text: try core.readTodos()) else {
            throw CoreError.InvalidInput(message: "Invalid todo list.")
        }
        let entries = try items.enumerated().map { index, item in
            guard let index = UInt32(exactly: index) else {
                throw CoreError.InvalidInput(message: "Too many todos.")
            }
            return StandaloneTodo(index: index, item: item)
        }
        assert(Set(entries.map(\.id)).count == entries.count)
        return entries
    }

    static func saveChange(
        core: NotepadCore,
        transform: (String) throws -> String
    ) throws -> (before: String, after: String) {
        var current = try core.readTodos()
        var retries = 2
        while true {
            let updated = try transform(current)
            if updated.utf8.elementsEqual(current.utf8) { return (current, current) }

            do {
                let saved = try core.saveTodosIfUnchanged(text: updated, expected: current)
                return (current, saved)
            } catch CoreError.Io(let message) where retries > 0
                && message.hasPrefix("This todo list was modified elsewhere.") {
                retries -= 1
                current = try core.readTodos()
            }
        }
    }
}
