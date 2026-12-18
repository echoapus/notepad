import XCTest
@testable import Notepad

final class WikiLinkCompletionTests: XCTestCase {
    func testQueryRangeFollowsTheTextBeforeTheCaret() {
        XCTAssertEqual(query("See [[中文"), "中文")
        XCTAssertEqual(query("🐈 [["), "")
        XCTAssertEqual(query("[[One]] and [[Tw"), "Tw")
        XCTAssertEqual(query("[[One^]]"), "One")
        XCTAssertEqual(query("[[One^ then [[Two]]"), "One")
        XCTAssertEqual(query("```\ncode\n```\n[[One"), "One")
        XCTAssertEqual(query("```code```\n[[One"), "One")
    }

    func testQueryRangeSkipsCodeAliasesAndFinishedLinks() {
        for text in ["plain", "[[One]]", "[[One|al", "[[One\nnext", "`[[One", "```\n[[One", "[[On^e]]"] {
            XCTAssertNil(query(text), text)
        }
    }

    func testInsertionKeepsOneClosingMarker() {
        XCTAssertEqual(inserting("Target", into: "a [[Ta^ b"), "a [[Target]]^ b")
        XCTAssertEqual(inserting("Target", into: "a [[Ta^]] b"), "a [[Target]]^ b")
        XCTAssertEqual(inserting("目標", into: "🐈 [[^"), "🐈 [[目標]]^")
    }

    func testCompletionAfterAutoPairingTwoOpeningBrackets() throws {
        var text = "🐈 " as NSString
        var selection = NSRange(location: text.length, length: 0)
        for _ in 0..<2 {
            let edit = try XCTUnwrap(TypingHelpers.pairEdit(
                in: text, selection: selection, bodyStart: 0, input: "["
            ))
            text = text.replacingCharacters(in: edit.replaceRange, with: edit.replacement) as NSString
            selection = edit.newSelection
        }
        XCTAssertEqual(text as String, "🐈 [[]]")
        for query in ["", "Ta"] {
            let marked = text.replacingCharacters(in: selection, with: query + "^")
            XCTAssertEqual(inserting("Target", into: marked), "🐈 [[Target]]^")
        }
    }

    func testTitlesLeaveOutUnlinkableAndRepeatedNames() {
        let notes = ["Plan", "Plan", "Plan | B", "Plan ]] C", "", "Other"].enumerated().map { index, title in
            NoteSummary(
                id: "\(index)", title: title, notebook: "", path: "\(index).md", created: "",
                modifiedUnix: 0, isKanban: false, isTodo: false, daily: "", isPinned: false, excerpt: ""
            )
        }
        XCTAssertEqual(WikiLinkCompletion.titles(for: "pl", in: notes), ["Plan"])
    }

    /// `^` 標示游標；沒有時游標在最後
    private func split(_ marked: String) -> (text: NSString, caret: Int) {
        let text = marked as NSString
        let caret = text.range(of: "^").location
        guard caret != NSNotFound else { return (text, text.length) }
        return (text.replacingCharacters(in: NSRange(location: caret, length: 1), with: "") as NSString, caret)
    }

    private func query(_ marked: String) -> String? {
        let (text, caret) = split(marked)
        return WikiLinkCompletion.queryRange(in: text, caret: caret).map { text.substring(with: $0) }
    }

    private func inserting(_ title: String, into marked: String) -> String? {
        let (text, caret) = split(marked)
        guard let range = WikiLinkCompletion.queryRange(in: text, caret: caret) else { return nil }
        let edit = WikiLinkCompletion.edit(title: title, query: range, in: text)
        let updated = text.replacingCharacters(
            in: NSRange(location: Int(edit.start), length: Int(edit.end - edit.start)), with: edit.newText
        ) as NSString
        return updated.replacingCharacters(in: NSRange(location: Int(edit.selStart), length: 0), with: "^")
    }
}
