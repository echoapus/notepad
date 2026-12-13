import XCTest
@testable import Notepad

final class TodoQueueTests: XCTestCase {
    func testSnapshotComparisonPreservesTextUsedByWidgetIntent() {
        let item = TodoWidgetItem(noteID: "note", index: 0, text: "\u{00E9}", due: "", noteTitle: "Todo")
        let changed = TodoWidgetItem(noteID: "note", index: 0, text: "e\u{0301}", due: "", noteTitle: "Todo")

        XCTAssertEqual(TodoWidgetStore(items: [item]), TodoWidgetStore(items: [item]))
        XCTAssertNotEqual(TodoWidgetStore(items: [item]), TodoWidgetStore(items: [changed]))
    }

    func testMatchingPrefersOriginalIndexAndOnlyFallsBackToUniqueText() {
        let change = PendingTodoChange(noteID: "note", index: 0, text: "Write notes", done: true)
        let match = TodoItem(text: "Write notes", done: false, due: "")
        let different = TodoItem(text: "Read notes", done: false, due: "")

        XCTAssertEqual(AppModel.pendingIndex(change, in: [match, match]), 0)
        XCTAssertEqual(AppModel.pendingIndex(change, in: [different, match]), 1)
        XCTAssertNil(AppModel.pendingIndex(change, in: [different, match, match]))
        XCTAssertNil(AppModel.pendingIndex(change, in: [different]))
    }
}
