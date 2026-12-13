import Darwin
import Foundation

struct TodoWidgetItem: Codable, Equatable, Identifiable, Sendable {
    struct ID: Hashable {
        let noteID: String
        let index: UInt32
    }

    let noteID: String
    let index: UInt32
    let text: String
    let due: String
    let noteTitle: String

    var id: ID { ID(noteID: noteID, index: index) }

    static func == (lhs: Self, rhs: Self) -> Bool {
        // The widget sends the original text back for byte-for-byte matching.
        lhs.id == rhs.id && lhs.text.utf8.elementsEqual(rhs.text.utf8)
            && lhs.due == rhs.due && lhs.noteTitle == rhs.noteTitle
    }
}

struct PendingTodoChange: Codable, Equatable, Sendable {
    var id = UUID()
    let noteID: String
    let index: UInt32
    let text: String
    let done: Bool

    func matches(_ item: TodoWidgetItem) -> Bool {
        noteID == item.noteID && index == item.index && text.utf8.elementsEqual(item.text.utf8)
    }
}

struct TodoWidgetStore: Codable, Equatable, Sendable {
    static let groupID = "group.com.local.notepad.ios"
    static let todoURL = URL(string: "notepad://todo")!

    var items: [TodoWidgetItem] = []
    var pending: [PendingTodoChange] = []

    private static func directory() throws -> URL {
        guard let url = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: groupID) else {
            throw CocoaError(.fileNoSuchFile)
        }
        return url
    }

    static func read() throws -> Self {
        try read(from: directory().appendingPathComponent("todo.json")) ?? Self()
    }

    private static func read(from file: URL) throws -> Self? {
        do {
            return try JSONDecoder().decode(Self.self, from: Data(contentsOf: file))
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return nil
        }
    }

    @discardableResult
    static func update(_ change: (inout Self) -> Void) throws -> Bool {
        let directory = try directory()
        // Lock a separate file so replacing the JSON never replaces the lock.
        let lockPath = directory.appendingPathComponent("todo.lock").path
        let lock = open(lockPath, O_CREAT | O_RDWR, mode_t(0o600))
        guard lock >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        defer { _ = close(lock) }
        while flock(lock, LOCK_EX) == -1 {
            let code = errno
            guard code == EINTR else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(code)) }
        }

        let file = directory.appendingPathComponent("todo.json")
        let previous = try read(from: file)
        var store = previous ?? Self()
        change(&store)
        if let previous, previous == store { return false }
        try JSONEncoder().encode(store).write(to: file, options: .atomic)
        return true
    }
}
