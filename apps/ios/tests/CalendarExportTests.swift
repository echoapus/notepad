import XCTest
@testable import Notepad

final class CalendarExportTests: XCTestCase {
    func testCalendarUsesLocalDatesAndListsSameDayActivityOnce() throws {
        var calendar = VaultDates.calendar
        calendar.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 8 * 3600))
        let day = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 12, day: 14, hour: 13)))
        let next = try XCTUnwrap(calendar.date(byAdding: .day, value: 1, to: day))
        let notes = [
            summary("same-day", created: "2026-12-13T23:30:00.000Z", modified: day),
            summary("two-days", created: "2026-12-13T23:30:00Z", modified: next),
            summary("no-creation-date", created: "", modified: next),
        ]

        let days = CalendarDays.grouped(notes: notes, todos: [], in: calendar)
        XCTAssertNil(days.activity["2026-12-13"])
        XCTAssertEqual(days.activity["2026-12-14"]?.map(\.id), ["same-day", "two-days"])
        XCTAssertEqual(days.activity["2026-12-14"]?.map(\.created), [true, true])
        XCTAssertEqual(days.activity["2026-12-15"]?.map(\.id), ["two-days", "no-creation-date"])
        XCTAssertEqual(days.activity["2026-12-15"]?.map(\.created), [false, false])
    }

    func testCalendarGroupsDailyNotesAndOpenAndCompletedTodos() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let todoNote = try core.createTodoList(title: "Todo", notebook: "")
        var text = try core.readNote(id: todoNote.id).text
        text = try todoAdd(text: text, itemText: "Open", due: "2026-12-14")
        text = try todoAdd(text: text, itemText: "Completed", due: "2026-12-14")
        text = try todoAdd(text: text, itemText: "No due date", due: "")
        text = try todoSetDone(text: text, index: 1, done: true)
        _ = try core.saveNote(id: todoNote.id, text: text)
        let todos = try TodoEntry.load(core: core, notes: [todoNote])
        let modified = try XCTUnwrap(VaultDates.date(for: "2026-12-14", in: VaultDates.calendar))
        let notes = [
            summary("later", created: "2026-12-14T12:00:00Z", modified: modified, daily: "2026-12-14"),
            summary("earlier", created: "2026-12-14T08:00:00Z", modified: modified, daily: "2026-12-14"),
        ]

        let days = CalendarDays.grouped(notes: notes, todos: todos, in: VaultDates.calendar)
        XCTAssertEqual(days.daily["2026-12-14"]?.id, "earlier")
        XCTAssertEqual(days.due["2026-12-14"]?.map(\.item.text), ["Open", "Completed"])
        XCTAssertEqual(days.due["2026-12-14"]?.map(\.item.done), [false, true])
        XCTAssertNil(days.due[""])

        let updated = try todoSetDone(text: text, index: 0, done: true)
        _ = try core.saveNote(id: todoNote.id, text: updated)
        let updatedTodos = try TodoEntry.load(core: core, notes: [todoNote])
        XCTAssertNotEqual(todos, updatedTodos)
    }

    func testExportFilenameStaysWithinItsTemporaryDirectory() {
        XCTAssertEqual(NoteExportFiles.filename(title: "Plan/Review", format: .pdf), "Plan_Review.pdf")
        XCTAssertEqual(NoteExportFiles.filename(title: "..", format: .html), "Note.html")
        let longTitle = String(repeating: "📝", count: 100)
        let expected = String(repeating: "📝", count: 60) + ".html"
        XCTAssertEqual(NoteExportFiles.filename(title: longTitle, format: .html), expected)
    }

    private func summary(_ id: String, created: String, modified: Date, daily: String = "") -> NoteSummary {
        NoteSummary(
            id: id, title: id, notebook: "", path: "\(id).md", created: created,
            modifiedUnix: Int64(modified.timeIntervalSince1970), isKanban: false, isTodo: false, daily: daily, isPinned: false, excerpt: ""
        )
    }
}
