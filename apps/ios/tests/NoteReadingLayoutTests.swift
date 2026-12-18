import XCTest
@testable import Notepad

final class NoteReadingLayoutTests: XCTestCase {
    func testMarginsGrowOnlyWhenTheTextColumnReachesItsMaximumWidth() {
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 390), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 728), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 1024), 172)
    }

    func testPreviewSizeMigratesOnceAndPersistsIndependently() throws {
        let suite = "PreviewPreferencesTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        var preferences = PreviewPreferences.load(defaults: defaults, legacySize: 23)
        XCTAssertEqual(preferences.size, 23)
        XCTAssertEqual(preferences.style.width, "medium-ios")
        XCTAssertEqual(PreviewPreferences.load(defaults: defaults, legacySize: 17).size, 23)

        preferences.font = "serif"
        preferences.size = 19
        preferences.width = "wide"
        preferences.save(defaults: defaults)
        XCTAssertEqual(PreviewPreferences.load(defaults: defaults, legacySize: 30), preferences)
    }
}
