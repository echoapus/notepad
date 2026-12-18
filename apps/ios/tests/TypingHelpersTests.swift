import XCTest
@testable import Notepad

final class TypingHelpersTests: XCTestCase {
    func testLinkPasteWrapsOnlySingleLineNonURLSelections() {
        XCTAssertEqual(
            TypingHelpers.linkPaste(plainText: "  https://example.com/path\n", selection: "🐈 [貓]"),
            "[🐈 \\[貓\\]](https://example.com/path)"
        )
        for selection in ["", "two\nlines", "https://example.org"] {
            XCTAssertNil(TypingHelpers.linkPaste(plainText: "https://example.com", selection: selection))
        }
        for text in ["https://", "https://example.com other", "ftp://example.com"] {
            XCTAssertNil(TypingHelpers.linkPaste(plainText: text, selection: "label"))
        }
    }

    func testPairingUsesUTF16AndProtectsBodyBoundary() {
        for (key, expected) in [("(", "()"), ("[", "[]"), ("{", "{}"), ("`", "``"), ("\"", "\"\"")] {
            let inserted = pair("", at: 0, input: key)
            XCTAssertEqual(inserted?.replacement, expected)
            XCTAssertEqual(inserted?.newSelection, NSRange(location: 1, length: 0))
        }
        let wrapped = TypingHelpers.pairEdit(
            in: "🐈" as NSString, selection: NSRange(location: 0, length: 2),
            bodyStart: 0, input: "["
        )
        XCTAssertEqual(wrapped?.replacement, "[🐈]")
        XCTAssertEqual(wrapped?.newSelection, NSRange(location: 1, length: 2))

        let skipped = pair("()", at: 1, input: ")")
        XCTAssertEqual(skipped?.replacement, "")
        XCTAssertEqual(skipped?.newSelection.location, 2)
        XCTAssertEqual(pair("🐈{}", at: 3, input: "", inserted: 3)?.replaceRange,
                       NSRange(location: 2, length: 2))
        XCTAssertNil(pair("{}", at: 1, input: ""))
        XCTAssertNil(pair("{}", at: 1, input: "", inserted: 1, bodyStart: 1))
        XCTAssertNil(pair("code", at: 4, input: "`"))
        XCTAssertNil(pair("中", at: 1, input: "\""))
        XCTAssertEqual(pair("```\n", at: 4, input: "(")?.replacement, "()")
    }

    func testListContinuationResetsCheckedTasksAndRemovesEmptyMarker() {
        let task = "- [x] 🐈" as NSString
        let continued = TypingHelpers.listContinuation(
            in: task, selection: NSRange(location: task.length, length: 0)
        )
        XCTAssertEqual(continued?.replacement, "\n- [ ] ")
        let empty = TypingHelpers.listContinuation(
            in: "> " as NSString, selection: NSRange(location: 2, length: 0)
        )
        XCTAssertEqual(empty?.replacement, "")
        XCTAssertEqual(empty?.replaceRange, NSRange(location: 0, length: 2))
    }

    private func pair(_ text: String, at caret: Int, input: String,
                      inserted: Int? = nil, bodyStart: Int = 0) -> EditorKeyEdit? {
        TypingHelpers.pairEdit(
            in: text as NSString, selection: NSRange(location: caret, length: 0),
            bodyStart: bodyStart, input: input, insertedPairCaret: inserted
        )
    }
}
