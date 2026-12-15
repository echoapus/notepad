import XCTest
@testable import Notepad

final class NoteListDataTests: XCTestCase {
    func testTitleSearchMatchesUntitledAndIgnoresCase() {
        let notes = [
            summary("a", title: "Planning"),
            summary("b", title: ""),
            summary("c", title: "École")
        ]

        XCTAssertEqual(NoteListData.matching(notes, query: "  PLAN  ").map(\.id), ["a"])
        XCTAssertEqual(NoteListData.matching(notes, query: "untitled").map(\.id), ["b"])
        XCTAssertEqual(NoteListData.matching(notes, query: "éCOLE").map(\.id), ["c"])
        XCTAssertEqual(NoteListData.matching(notes, query: "body").map(\.id), [])
    }

    func testAllNotesOrdersNewestFirst() {
        let notes = [
            summary("older", title: "Older", modified: 1),
            summary("newer", title: "Newer", modified: 2)
        ]

        XCTAssertEqual(NoteListData.newestFirst(notes).map(\.id), ["newer", "older"])
    }

    func testModifiedDescriptionOmitsUnknownDates() {
        let now = Date(timeIntervalSince1970: 1_700_000_000)

        XCTAssertNil(NoteListData.modifiedDescription(0, relativeTo: now))
        XCTAssertNil(NoteListData.modifiedDescription(-1, relativeTo: now))
        XCTAssertEqual(
            NoteListData.modifiedDescription(Int64(now.timeIntervalSince1970) - 7_200, relativeTo: now),
            "2 hours ago"
        )
    }

    private func summary(_ id: String, title: String, modified: Int64 = 0) -> NoteSummary {
        NoteSummary(
            id: id, title: title, notebook: "", path: "\(id).md", created: "",
            modifiedUnix: modified, isKanban: false, isTodo: false, daily: ""
        )
    }
}
