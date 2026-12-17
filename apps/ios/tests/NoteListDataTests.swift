import XCTest
@testable import Notepad

final class NoteListDataTests: XCTestCase {
    func testAllNotesOrdersNewestFirst() {
        let notes = [
            summary("older", title: "Older", modified: 1),
            summary("pinned", title: "Pinned", modified: 0, pinned: true),
            summary("newer", title: "Newer", modified: 2)
        ]

        XCTAssertEqual(NoteListData.newestFirst(notes).map(\.id), ["pinned", "newer", "older"])
    }

    func testScopesFilterAndKeepPinnedNotesFirst() {
        let notes = [
            summary("draft", title: "Draft", notebook: "work", modified: 3),
            summary("board", title: "Board", notebook: "work", modified: 1, pinned: true, kanban: true),
            summary("unfiled", title: "Unfiled", modified: 4),
            summary("orphaned", title: "Orphaned", notebook: "missing", modified: 2, kanban: true)
        ]
        let notebookIDs: Set<String> = ["work"]

        XCTAssertEqual(
            NoteListData.filteredNotes(notes, scope: .notebook("work"), notebookIDs: notebookIDs).map(\.id),
            ["board", "draft"]
        )
        XCTAssertEqual(
            NoteListData.filteredNotes(notes, scope: .unfiled, notebookIDs: notebookIDs).map(\.id),
            ["unfiled", "orphaned"]
        )
        XCTAssertEqual(
            NoteListData.filteredNotes(notes, scope: .kanban, notebookIDs: notebookIDs).map(\.id),
            ["board", "orphaned"]
        )
        XCTAssertEqual(
            NoteListData.filteredNotes(notes, scope: .notebook("missing"), notebookIDs: notebookIDs).map(\.id),
            ["board", "unfiled", "draft", "orphaned"]
        )
    }

    func testSearchRowsKeepHitOrderAndUseCurrentNotes() {
        let titleHit = summary("title", title: "Old title", modified: 1)
        let bodyHit = summary("body", title: "Body match", modified: 2, pinned: true)
        let deletedHit = summary("deleted", title: "Deleted")
        let renamed = summary("title", title: "Current title", modified: 1)
        let hits = [
            SearchHit(note: deletedHit, snippet: "Deleted snippet"),
            SearchHit(note: titleHit, snippet: "Title snippet"),
            SearchHit(note: bodyHit, snippet: "Body snippet")
        ]

        let rows = NoteListData.searchRows(hits, in: [bodyHit, renamed])

        XCTAssertEqual(rows.map(\.id), ["title", "body"])
        XCTAssertEqual(rows.map { $0.note.title }, ["Current title", "Body match"])
        XCTAssertEqual(rows.map(\.snippet), ["Title snippet", "Body snippet"])
    }

    func testModifiedDescriptionUsesCalendarDaysAndShortDate() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
        let locale = Locale(identifier: "en_US")
        let day: Int64 = 86_400
        let today = Int64(try XCTUnwrap(calendar.date(
            from: DateComponents(year: 2026, month: 12, day: 17)
        )).timeIntervalSince1970)
        let now = Date(timeIntervalSince1970: TimeInterval(today + 60))

        XCTAssertNil(NoteListData.modifiedDescription(0, relativeTo: now))
        XCTAssertNil(NoteListData.modifiedDescription(-1, relativeTo: now))
        XCTAssertEqual(
            NoteListData.modifiedDescription(today, relativeTo: now, calendar: calendar, locale: locale),
            "Today"
        )
        XCTAssertEqual(
            NoteListData.modifiedDescription(today - 60, relativeTo: now, calendar: calendar, locale: locale),
            "Yesterday"
        )
        XCTAssertEqual(
            NoteListData.modifiedDescription(today - 2 * day, relativeTo: now, calendar: calendar, locale: locale),
            "12/15/2026"
        )
    }

    private func summary(
        _ id: String, title: String, notebook: String = "", modified: Int64 = 0,
        pinned: Bool = false, kanban: Bool = false
    ) -> NoteSummary {
        NoteSummary(
            id: id, title: title, notebook: notebook, path: "\(id).md", created: "",
            modifiedUnix: modified, isKanban: kanban, isTodo: false, daily: "", isPinned: pinned, excerpt: ""
        )
    }
}
