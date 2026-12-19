import XCTest
@testable import Notepad

final class NoteReadingLayoutTests: XCTestCase {
    func testMarginsGrowOnlyWhenTheTextColumnReachesItsMaximumWidth() {
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 390), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 728), 24)
        XCTAssertEqual(NoteReadingLayout.horizontalInset(for: 1024), 172)
    }

    func testPreviewPreferencesUseDefaultsAndPersist() throws {
        let suite = "PreviewPreferencesTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        var preferences = PreviewPreferences.load(defaults: defaults)
        XCTAssertEqual(preferences.size, 17)
        XCTAssertEqual(preferences.style.width, "medium-ios")

        preferences.font = "serif"
        preferences.size = 19
        preferences.width = "wide"
        preferences.save(defaults: defaults)
        XCTAssertEqual(PreviewPreferences.load(defaults: defaults), preferences)
    }
}
