import Foundation

/// `[[` 筆記連結補全的純文字邏輯（macOS 與 iOS 共用）；位置一律是 UTF-16 code unit
enum WikiLinkCompletion {
    /// 游標前同一行正在輸入的連結標題範圍；不該提供補全時為 nil
    static func queryRange(in text: NSString, caret: Int) -> NSRange? {
        guard caret >= 2, caret <= text.length else { return nil }
        var lineStart = 0
        var lineEnd = 0
        text.getLineStart(&lineStart, end: nil, contentsEnd: &lineEnd, for: NSRange(location: caret, length: 0))
        guard caret <= lineEnd else { return nil }

        let before = text.substring(with: NSRange(location: lineStart, length: caret - lineStart)) as NSString
        let opening = before.range(of: "[[", options: [.backwards, .literal])
        guard opening.location != NSNotFound else { return nil }
        let query = before.substring(from: NSMaxRange(opening))
        guard !query.contains("]]"), !query.contains("|"), !isInInlineCode(before as String) else { return nil }

        // 游標在已完成的連結中間時不補全，避免留下半截標題
        let after = text.substring(with: NSRange(location: caret, length: lineEnd - caret)) as NSString
        let closing = after.range(of: "]]", options: .literal).location
        let next = after.range(of: "[[", options: .literal).location
        if closing != NSNotFound, closing > 0, next == NSNotFound || closing < next { return nil }

        guard !isInFence(text.substring(to: lineStart)) else { return nil }
        let start = lineStart + NSMaxRange(opening)
        return NSRange(location: start, length: caret - start)
    }

    /// 可以寫成 `[[標題]]` 的候選標題，順序與 Quick Open 相同
    static func titles(for query: String, in notes: [NoteSummary]) -> [String] {
        var seen = Set<String>()
        return QuickOpenRanking.notes(notes.filter { isLinkable($0.title) }, matching: query)
            .map(\.title)
            .filter { seen.insert($0).inserted }
            .prefix(8)
            .map { $0 }
    }

    /// 以完整連結取代已輸入的部分；後面已有 `]]` 時沿用，不重複加
    static func edit(title: String, query: NSRange, in text: NSString) -> TextEdit {
        let end = NSMaxRange(query)
        let hasClosing = end + 2 <= text.length
            && text.substring(with: NSRange(location: end, length: 2)) == "]]"
        let replacement = title + "]]"
        let caret = UInt32(query.location + (replacement as NSString).length)
        return TextEdit(
            start: UInt32(query.location),
            end: UInt32(hasClosing ? end + 2 : end),
            newText: replacement,
            selStart: caret,
            selEnd: caret
        )
    }

    private static func isLinkable(_ title: String) -> Bool {
        !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !title.contains("[[") && !title.contains("]]") && !title.contains("|")
            && !title.hasPrefix("[") && !title.hasSuffix("]")
            && title.rangeOfCharacter(from: .newlines) == nil
    }

    private static func isInInlineCode(_ line: String) -> Bool {
        var open: Int?
        var run = 0
        for character in line + " " {
            if character == "`" {
                run += 1
            } else if run > 0 {
                if open == nil { open = run } else if open == run { open = nil }
                run = 0
            }
        }
        return open != nil
    }

    private static func isInFence(_ text: String) -> Bool {
        var fence: (mark: Character, width: Int)?
        for line in text.split(omittingEmptySubsequences: true, whereSeparator: \.isNewline) {
            let line = line.drop { $0 == " " }
            guard let mark = line.first, mark == "`" || mark == "~" else { continue }
            let width = line.prefix { $0 == mark }.count
            guard width >= 3 else { continue }
            if let open = fence {
                if mark == open.mark, width >= open.width,
                   line.dropFirst(width).allSatisfy(\.isWhitespace) { fence = nil }
            } else if mark == "~" || !line.dropFirst(width).contains("`") {
                // 反引號圍欄的資訊字串不能再有反引號，否則是行內程式碼
                fence = (mark, width)
            }
        }
        return fence != nil
    }
}
