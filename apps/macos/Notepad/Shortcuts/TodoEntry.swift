import Foundation

struct TodoEntry: Identifiable, Sendable, Equatable {
    struct ID: Hashable, Sendable {
        let noteID: String
        let index: UInt32
    }

    let note: NoteSummary
    let item: TodoItem
    private let document: String
    let id: ID

    private init(note: NoteSummary, item: TodoItem, document: String, index: UInt32) {
        self.note = note
        self.item = item
        self.document = document
        self.id = ID(noteID: note.id, index: index)
    }

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.id == rhs.id && lhs.note == rhs.note &&
            lhs.item.text == rhs.item.text && lhs.item.done == rhs.item.done &&
            lhs.item.due == rhs.item.due && lhs.document == rhs.document
    }

    func index(in current: String) throws -> UInt32 {
        if current.utf8.elementsEqual(document.utf8) { return id.index }

        // 外部編輯可能移動索引；有同樣的項目時無法可靠識別原列。
        let originalMatches = todoParse(text: document)?.filter(matches) ?? []
        let currentMatches = todoParse(text: current)?.enumerated().filter { matches($0.element) } ?? []
        guard originalMatches.count == 1, currentMatches.count == 1,
              let index = UInt32(exactly: currentMatches[0].offset) else {
            throw CoreError.InvalidInput(message: "This todo changed. Select it again.")
        }
        return index
    }

    func matches(_ candidate: TodoItem) -> Bool {
        candidate.text.utf8.elementsEqual(item.text.utf8) && candidate.done == item.done && candidate.due == item.due
    }

    static func load(core: NotepadCore, notes: [NoteSummary]) throws -> [TodoEntry] {
        var entries: [TodoEntry] = []
        for note in VaultDates.inCreationOrder(notes) {
            let document: NoteDocument
            do {
                document = try core.readNote(id: note.id)
            } catch CoreError.NotFound(_) {
                continue
            }
            guard let items = todoParse(text: document.text) else { continue }
            for (index, item) in items.enumerated() {
                guard let index = UInt32(exactly: index) else { break }
                entries.append(TodoEntry(note: document.summary, item: item, document: document.text, index: index))
            }
        }

        assert(Set(entries.map(\.id)).count == entries.count)
        // Swift 的穩定排序保留同日、無到期日與已完成項目的原順序。
        return entries.sorted { first, second in
            if first.item.done != second.item.done { return !first.item.done }
            if first.item.done || first.item.due == second.item.due { return false }
            if first.item.due.isEmpty { return false }
            if second.item.due.isEmpty { return true }
            return first.item.due < second.item.due
        }
    }
}

func saveTodoChange(
    core: NotepadCore,
    noteID: String,
    transform: (String) throws -> String
) throws -> (before: String, after: String) {
    var current = try core.readNote(id: noteID).text
    var retries = 2
    while true {
        let updated = try transform(current)
        if updated.utf8.elementsEqual(current.utf8) { return (current, current) }

        do {
            let saved = try core.saveNoteIfUnchanged(id: noteID, text: updated, expected: current)
            return (current, saved.text)
        } catch CoreError.Io(let message) where retries > 0
            && (message.hasPrefix("This note was modified elsewhere.")
                || message == "筆記已在其他位置修改，請先保留並合併編輯內容") {
            // FFI 透過這則 I/O 訊息回報條件儲存衝突。
            retries -= 1
            current = try core.readNote(id: noteID).text
        }
    }
}

extension VaultDates {
    static func creationDates(_ notes: [NoteSummary]) -> [String: Date] {
        let iso = ISO8601DateFormatter()
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var dates: [String: Date] = [:]
        for note in notes {
            dates[note.id] = iso.date(from: note.created) ?? fractional.date(from: note.created)
        }
        return dates
    }

    static func inCreationOrder(_ notes: [NoteSummary]) -> [NoteSummary] {
        let dates = creationDates(notes)
        return notes.sorted {
            let first = dates[$0.id] ?? .distantFuture
            let second = dates[$1.id] ?? .distantFuture
            return first == second ? $0.id < $1.id : first < second
        }
    }
}
