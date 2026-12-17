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

    func testModifiedDescriptionOmitsUnknownDates() {
        let now = Date(timeIntervalSince1970: 1_700_000_000)

        XCTAssertNil(NoteListData.modifiedDescription(0, relativeTo: now))
        XCTAssertNil(NoteListData.modifiedDescription(-1, relativeTo: now))
        XCTAssertEqual(
            NoteListData.modifiedDescription(Int64(now.timeIntervalSince1970) - 7_200, relativeTo: now),
            "2 hours ago"
        )
    }

    private func summary(_ id: String, title: String, modified: Int64 = 0, pinned: Bool = false) -> NoteSummary {
        NoteSummary(
            id: id, title: title, notebook: "", path: "\(id).md", created: "",
            modifiedUnix: modified, isKanban: false, isTodo: false, daily: "", isPinned: pinned, excerpt: ""
        )
    }
}
