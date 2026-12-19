import Foundation

/// 鍵盤編輯動作計算出的單次最小替換（UTF-16 範圍）與後續選取位置
struct EditorKeyEdit {
    let replaceRange: NSRange
    let replacement: String
    let newSelection: NSRange
}

enum TypingHelpers {
    static var autoPair: Bool {
        UserDefaults.standard.object(forKey: "autoPair") as? Bool ?? true
    }

    static var continueLists: Bool {
        UserDefaults.standard.object(forKey: "continueLists") as? Bool ?? true
    }

    static var pasteURLsAsLinks: Bool {
        UserDefaults.standard.object(forKey: "pasteURLsAsLinks") as? Bool ?? true
    }

    static var pasteWebContentAsMarkdown: Bool {
        UserDefaults.standard.object(forKey: "pasteWebContentAsMarkdown") as? Bool ?? true
    }

    static func bodySeparator(before replacement: String, at location: Int, bodyStart: Int, in text: NSString) -> String {
        if needsBodySeparator(at: location, bodyStart: bodyStart, in: text),
           !replacement.isEmpty, !replacement.hasPrefix("\n"), !replacement.hasPrefix("\r\n") {
            return "\n"
        }
        return ""
    }

    static func needsBodySeparator(at location: Int, bodyStart: Int, in text: NSString) -> Bool {
        // 結束分隔線在 EOF 時，先補換行再插入正文。
        bodyStart > 0 && location == bodyStart && location == text.length && text.character(at: location - 1) != 10
    }

    static func linkPaste(plainText: String, selection: String) -> String? {
        guard !selection.isEmpty, selection.rangeOfCharacter(from: .newlines) == nil,
              httpURL(selection) == nil, let url = httpURL(plainText) else { return nil }
        let label = selection.replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "[", with: "\\[")
            .replacingOccurrences(of: "]", with: "\\]")
        let destination = url.replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "(", with: "\\(")
            .replacingOccurrences(of: ")", with: "\\)")
        return "[\(label)](\(destination))"
    }

    private static func httpURL(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.rangeOfCharacter(from: .whitespacesAndNewlines) == nil,
              let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(), scheme == "http" || scheme == "https",
              let host = components.host, !host.isEmpty else { return nil }
        return trimmed
    }

    static func webPaste(html: String, plainText: String) -> String {
        if pasteWebContentAsMarkdown {
            let markdown = htmlToMarkdown(html: html)
            if !markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return markdown
            }
        }
        return plainText
    }

    private static let pairs = ["(": ")", "[": "]", "{": "}", "`": "`", "\"": "\""]

    static func pairEdit(
        in text: NSString, selection: NSRange, bodyStart: Int,
        input: String, insertedPairCaret: Int? = nil
    ) -> EditorKeyEdit? {
        let start = selection.location
        guard start >= bodyStart, start <= text.length, selection.length <= text.length - start else {
            return nil
        }
        if input.isEmpty {
            guard selection.length == 0, insertedPairCaret == start,
                  start > bodyStart, start < text.length else { return nil }
            let left = text.substring(with: NSRange(location: start - 1, length: 1))
            let right = text.substring(with: NSRange(location: start, length: 1))
            guard pairs[left] == right else { return nil }
            return EditorKeyEdit(
                replaceRange: NSRange(location: start - 1, length: 2),
                replacement: "", newSelection: NSRange(location: start - 1, length: 0)
            )
        }
        if selection.length == 0, pairs.values.contains(input), start < text.length,
           text.substring(with: NSRange(location: start, length: 1)) == input {
            return EditorKeyEdit(
                replaceRange: selection, replacement: "",
                newSelection: NSRange(location: start + 1, length: 0)
            )
        }
        guard let closing = pairs[input] else { return nil }
        if (input == "`" || input == "\""), start > bodyStart {
            let previous = text.substring(with: text.rangeOfComposedCharacterSequence(at: start - 1))
            if let character = previous.first, character.isLetter || character.isNumber { return nil }
        }
        return EditorKeyEdit(
            replaceRange: selection, replacement: input + text.substring(with: selection) + closing,
            newSelection: NSRange(location: start + 1, length: selection.length)
        )
    }

    static func isListLine(_ line: String) -> Bool {
        !isHorizontalRule(line) && parseListOrTaskMarker(line) != nil
    }

    static func listContinuation(in text: NSString, selection clamped: NSRange) -> EditorKeyEdit? {
        let lineRange = text.lineRange(for: NSRange(location: clamped.location, length: 0))
        let contentLen = lineContentLengthWithoutNewline(in: text, lineRange: lineRange)
        let lineContentEnd = lineRange.location + contentLen

        // 跨行選取時交由系統預設行為處理
        if clamped.length > 0 && NSMaxRange(clamped) > lineContentEnd {
            return nil
        }

        let lineContent = text.substring(with: NSRange(location: lineRange.location, length: contentLen))
        guard let match = parseLineMarker(lineContent) else {
            return nil
        }

        let markerEnd = lineRange.location + match.markerLengthUTF16
        guard clamped.location >= markerEnd else {
            return nil
        }

        if match.isEmptyContent {
            guard clamped.length == 0 else {
                return nil
            }
            return EditorKeyEdit(
                replaceRange: NSRange(location: lineRange.location, length: contentLen),
                replacement: "",
                newSelection: NSRange(location: lineRange.location, length: 0)
            )
        }

        let insertion = "\n" + match.nextMarker
        let cursorOffset = clamped.location + (insertion as NSString).length
        return EditorKeyEdit(
            replaceRange: clamped,
            replacement: insertion,
            newSelection: NSRange(location: cursorOffset, length: 0)
        )
    }

    // MARK: - Markdown Line Marker Parsing

    private struct LineMarkerMatch {
        let markerLengthUTF16: Int
        let nextMarker: String
        let isEmptyContent: Bool
    }

    private static func parseLineMarker(_ line: String) -> LineMarkerMatch? {
        guard !line.isEmpty, !isHorizontalRule(line) else { return nil }

        if let quote = parseQuotePrefix(line) {
            let remainderString = String(quote.remainder)
            if !remainderString.isEmpty,
               !isHorizontalRule(remainderString),
               let nestedList = parseListOrTaskMarker(remainderString)
            {
                return LineMarkerMatch(
                    markerLengthUTF16: (quote.rawPrefix as NSString).length + nestedList.markerLengthUTF16,
                    nextMarker: quote.nextPrefix + nestedList.nextMarker,
                    isEmptyContent: nestedList.isEmptyContent
                )
            }
            return LineMarkerMatch(
                markerLengthUTF16: (quote.rawPrefix as NSString).length,
                nextMarker: quote.nextPrefix,
                isEmptyContent: remainderString.trimmingCharacters(in: .whitespaces).isEmpty
            )
        }

        return parseListOrTaskMarker(line)
    }

    private static func parseQuotePrefix(
        _ line: String
    ) -> (rawPrefix: String, nextPrefix: String, remainder: Substring)? {
        var idx = line.startIndex
        var nextPrefix = ""
        var quoteCount = 0

        while idx < line.endIndex {
            let wsStart = idx
            while idx < line.endIndex && (line[idx] == " " || line[idx] == "\t") {
                idx = line.index(after: idx)
            }
            guard idx < line.endIndex && line[idx] == ">" else {
                idx = wsStart
                break
            }
            nextPrefix += String(line[wsStart..<idx])
            nextPrefix.append(">")
            idx = line.index(after: idx)
            quoteCount += 1

            if idx < line.endIndex && line[idx] == " " {
                nextPrefix.append(" ")
                idx = line.index(after: idx)
            } else {
                nextPrefix.append(" ")
            }
        }

        guard quoteCount > 0 else { return nil }
        let rawPrefix = String(line[..<idx])
        return (rawPrefix, nextPrefix, line[idx...])
    }

    private static func parseListOrTaskMarker(_ line: String) -> LineMarkerMatch? {
        var idx = line.startIndex
        while idx < line.endIndex && (line[idx] == " " || line[idx] == "\t") {
            idx = line.index(after: idx)
        }
        guard idx < line.endIndex else { return nil }
        let indent = String(line[..<idx])
        let firstChar = line[idx]

        // 待辦清單（- [ ] / - [x]）與項目清單（- / * / +）
        if firstChar == "-" || firstChar == "*" || firstChar == "+" {
            let afterBullet = line.index(after: idx)
            guard afterBullet < line.endIndex && line[afterBullet] == " " else {
                return nil
            }
            let afterSpace = line.index(after: afterBullet)
            let remainder = line[afterSpace...]

            if remainder.hasPrefix("[ ]") || remainder.hasPrefix("[x]") || remainder.hasPrefix("[X]") {
                let afterBracket = line.index(afterSpace, offsetBy: 3)
                if afterBracket == line.endIndex {
                    return LineMarkerMatch(
                        markerLengthUTF16: (line as NSString).length,
                        nextMarker: "\(indent)\(firstChar) [ ] ",
                        isEmptyContent: true
                    )
                }
                if line[afterBracket] == " " {
                    let contentStart = line.index(after: afterBracket)
                    let markerPrefix = String(line[..<contentStart])
                    let content = line[contentStart...]
                    return LineMarkerMatch(
                        markerLengthUTF16: (markerPrefix as NSString).length,
                        nextMarker: "\(indent)\(firstChar) [ ] ",
                        isEmptyContent: content.trimmingCharacters(in: .whitespaces).isEmpty
                    )
                }
            }

            let markerPrefix = String(line[..<afterSpace])
            return LineMarkerMatch(
                markerLengthUTF16: (markerPrefix as NSString).length,
                nextMarker: "\(indent)\(firstChar) ",
                isEmptyContent: remainder.trimmingCharacters(in: .whitespaces).isEmpty
            )
        }

        // 編號清單（1. / 1)）
        if firstChar.isASCII && firstChar.isNumber {
            var digitEnd = idx
            var digitCount = 0
            while digitEnd < line.endIndex && line[digitEnd].isASCII && line[digitEnd].isNumber {
                digitEnd = line.index(after: digitEnd)
                digitCount += 1
                if digitCount > 9 {
                    return nil
                }
            }
            guard digitCount > 0, digitEnd < line.endIndex else { return nil }
            let delimiter = line[digitEnd]
            guard delimiter == "." || delimiter == ")" else { return nil }

            let afterDelimiter = line.index(after: digitEnd)
            guard afterDelimiter < line.endIndex && line[afterDelimiter] == " " else {
                return nil
            }
            let contentStart = line.index(after: afterDelimiter)
            let digitsStr = String(line[idx..<digitEnd])
            guard let number = Int(digitsStr) else { return nil }

            let markerPrefix = String(line[..<contentStart])
            let content = line[contentStart...]
            return LineMarkerMatch(
                markerLengthUTF16: (markerPrefix as NSString).length,
                nextMarker: "\(indent)\(number + 1)\(delimiter) ",
                isEmptyContent: content.trimmingCharacters(in: .whitespaces).isEmpty
            )
        }

        return nil
    }

    private static func isHorizontalRule(_ line: String) -> Bool {
        var markerChar: Character?
        var count = 0
        for ch in line {
            if ch == " " || ch == "\t" {
                continue
            }
            if ch == "-" || ch == "*" || ch == "_" {
                if let existing = markerChar {
                    if existing != ch { return false }
                } else {
                    markerChar = ch
                }
                count += 1
            } else {
                return false
            }
        }
        return count >= 3
    }

    private static func lineContentLengthWithoutNewline(in text: NSString, lineRange: NSRange) -> Int {
        var len = lineRange.length
        while len > 0 {
            let ch = text.character(at: lineRange.location + len - 1)
            if ch == 0x0A || ch == 0x0D {
                len -= 1
            } else {
                break
            }
        }
        return len
    }
}
