import XCTest
@testable import Notepad

final class NoteReadingLayoutTests: XCTestCase {
    func testMarginsGrowOnlyWhenTheTextColumnReachesItsMaximumWidth() {
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 390), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 728), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 1024), 172)
    }
}
