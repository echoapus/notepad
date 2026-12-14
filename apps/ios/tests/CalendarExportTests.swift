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

        let activity = CalendarNoteActivity.grouped(notes, in: calendar)
        XCTAssertNil(activity["2026-12-13"])
        XCTAssertEqual(activity["2026-12-14"]?.map(\.id), ["same-day", "two-days"])
        XCTAssertEqual(activity["2026-12-14"]?.map(\.created), [true, true])
        XCTAssertEqual(activity["2026-12-15"]?.map(\.id), ["two-days", "no-creation-date"])
        XCTAssertEqual(activity["2026-12-15"]?.map(\.created), [false, false])
    }

    func testExportFilenameStaysWithinItsTemporaryDirectory() {
        XCTAssertEqual(NoteExportFiles.filename(title: "Plan/Review", format: .pdf), "Plan_Review.pdf")
        XCTAssertEqual(NoteExportFiles.filename(title: "..", format: .html), "Note.html")
        let longTitle = String(repeating: "📝", count: 100)
        let expected = String(repeating: "📝", count: 60) + ".html"
        XCTAssertEqual(NoteExportFiles.filename(title: longTitle, format: .html), expected)
    }

    private func summary(_ id: String, created: String, modified: Date) -> NoteSummary {
        NoteSummary(
            id: id, title: id, notebook: "", path: "\(id).md", created: created,
            modifiedUnix: Int64(modified.timeIntervalSince1970), isKanban: false, isTodo: false, daily: ""
        )
    }
}
