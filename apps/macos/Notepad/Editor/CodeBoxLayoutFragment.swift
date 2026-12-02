import AppKit
import Foundation

// MARK: - Hex Color Parsing

extension NSColor {
    /// 解析 `#RGB`、`#RRGGBB` 或 `#RRGGBBAA` 十六進位色碼（不區分大小寫）
    convenience init?(hex: String) {
        var cleaned = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        if cleaned.hasPrefix("#") {
            cleaned.removeFirst()
        }

        let r: CGFloat
        let g: CGFloat
        let b: CGFloat
        let a: CGFloat

        switch cleaned.count {
        case 3:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 8) & 0xF) / 15.0
            g = CGFloat((value >> 4) & 0xF) / 15.0
            b = CGFloat(value & 0xF) / 15.0
            a = 1.0
        case 6:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 16) & 0xFF) / 255.0
            g = CGFloat((value >> 8) & 0xFF) / 255.0
            b = CGFloat(value & 0xFF) / 255.0
            a = 1.0
        case 8:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 24) & 0xFF) / 255.0
            g = CGFloat((value >> 16) & 0xFF) / 255.0
            b = CGFloat((value >> 8) & 0xFF) / 255.0
            a = CGFloat(value & 0xFF) / 255.0
        default:
            return nil
        }

        self.init(srgbRed: r, green: g, blue: b, alpha: a)
    }
}

// MARK: - Code Box Visual Layout & TextKit 2 Renderer

/// 單一程式碼區塊在 `NSTextView` 座標系中的可視幾何資訊
struct CodeBoxVisualLayout {
    let index: Int
    let codeBox: CodeBoxRange
    let boxRect: NSRect
    let badgeRect: NSRect
    let badgeTitle: String
}

/// 透過 TextKit 2 的 `NSTextLayoutManager` 與 `NSTextLayoutFragment` 計算並繪製程式碼方框與右上角語言標籤
enum CodeBoxRenderer {
    static let cornerRadius: CGFloat = 8
    static let horizontalOutset: CGFloat = 8
    static let verticalPadding: CGFloat = 4
    static let badgeHeight: CGFloat = 20
    static let badgeHorizontalPadding: CGFloat = 8
    static let badgeInsetRight: CGFloat = 8
    static let badgeInsetTop: CGFloat = 4

    /// 計算目前視埠內（或整份文件中）所有 `CodeBoxRange` 的繪製與點擊區域
    @MainActor
    static func computeLayouts(
        for codeBoxes: [CodeBoxRange],
        in textView: NSTextView,
        restrictToViewport: Bool
    ) -> [CodeBoxVisualLayout] {
        guard !codeBoxes.isEmpty,
              let textLayoutManager = textView.textLayoutManager,
              let textContentStorage = textView.textContentStorage,
              let textContainer = textView.textContainer,
              let textStorage = textView.textStorage
        else {
            return []
        }

        let totalLength = textStorage.length
        guard totalLength > 0 else { return [] }

        let docStart = textContentStorage.documentRange.location
        let viewportUTF16: NSRange?
        if restrictToViewport,
           let vpRange = textLayoutManager.textViewportLayoutController.viewportRange
        {
            let vpStart = textContentStorage.offset(from: docStart, to: vpRange.location)
            let vpEnd = textContentStorage.offset(from: docStart, to: vpRange.endLocation)
            if vpEnd >= vpStart {
                viewportUTF16 = NSRange(location: max(0, vpStart), length: max(0, vpEnd - vpStart))
            } else {
                viewportUTF16 = nil
            }
        } else {
            viewportUTF16 = nil
        }

        let origin = textView.textContainerOrigin
        let containerWidth = textContainer.containerSize.width
        let viewBounds = textView.bounds
        let boxX = max(4, origin.x - horizontalOutset)
        let maxAvailableWidth = max(40, viewBounds.width - boxX - 4)
        let boxWidth = min(maxAvailableWidth, containerWidth + horizontalOutset * 2)

        let badgeFont = NSFont.systemFont(ofSize: 11, weight: .medium)
        let badgeMeasureAttrs: [NSAttributedString.Key: Any] = [.font: badgeFont]

        var layouts: [CodeBoxVisualLayout] = []
        layouts.reserveCapacity(codeBoxes.count)

        for (index, box) in codeBoxes.enumerated() {
            let start = max(0, min(Int(box.start), totalLength))
            let end = max(start, min(Int(box.end), totalLength))
            guard end > start else { continue }

            if let vp = viewportUTF16 {
                let vpEnd = vp.location + vp.length
                if end < vp.location || start > vpEnd {
                    continue
                }
            }

            guard let startLoc = textContentStorage.location(docStart, offsetBy: start),
                  let endLoc = textContentStorage.location(docStart, offsetBy: end)
            else {
                continue
            }

            var minY = CGFloat.greatestFiniteMagnitude
            var maxY: CGFloat = -CGFloat.greatestFiniteMagnitude
            var foundFragment = false

            _ = textLayoutManager.enumerateTextLayoutFragments(
                from: startLoc,
                options: [.ensuresLayout]
            ) { fragment in
                if fragment.rangeInElement.location.compare(endLoc) != .orderedAscending {
                    return false
                }
                let frame = fragment.layoutFragmentFrame
                if frame.height > 0 {
                    minY = min(minY, frame.minY)
                    maxY = max(maxY, frame.maxY)
                    foundFragment = true
                }
                return true
            }

            guard foundFragment, maxY > minY else { continue }

            let boxRect = NSRect(
                x: boxX,
                y: origin.y + minY - verticalPadding,
                width: boxWidth,
                height: (maxY - minY) + verticalPadding * 2
            ).integral

            let title = badgeDisplayTitle(for: box)
            let measuredWidth = ceil((title as NSString).size(withAttributes: badgeMeasureAttrs).width)
            let chevronAllowance: CGFloat = 12
            let badgeWidth = min(
                max(44, measuredWidth + badgeHorizontalPadding * 2 + chevronAllowance),
                max(44, boxRect.width - 16)
            )
            let badgeRect = NSRect(
                x: boxRect.maxX - badgeWidth - badgeInsetRight,
                y: boxRect.minY + badgeInsetTop,
                width: badgeWidth,
                height: badgeHeight
            ).integral

            layouts.append(
                CodeBoxVisualLayout(
                    index: index,
                    codeBox: box,
                    boxRect: boxRect,
                    badgeRect: badgeRect,
                    badgeTitle: title
                )
            )
        }

        return layouts
    }

    static func badgeDisplayTitle(for codeBox: CodeBoxRange) -> String {
        if codeBox.isMermaid {
            return "Mermaid"
        }
        if let lang = codeBox.language?.trimmingCharacters(in: .whitespacesAndNewlines), !lang.isEmpty {
            return lang
        }
        return "純文字"
    }

    /// 繪製程式碼區塊圓角底色與邊框（應於 `NSTextView.drawBackground(in:)` 呼叫）
    @MainActor
    static func drawBackgrounds(
        layouts: [CodeBoxVisualLayout],
        dirtyRect: NSRect
    ) {
        for layout in layouts where layout.boxRect.intersects(dirtyRect) {
            let fillColor = NSColor(hex: layout.codeBox.background)
                ?? NSColor.quaternaryLabelColor.withAlphaComponent(0.15)
            let borderColor = NSColor(hex: layout.codeBox.border)
                ?? NSColor.separatorColor

            let insetRect = layout.boxRect.insetBy(dx: 0.5, dy: 0.5)
            let path = NSBezierPath(
                roundedRect: insetRect,
                xRadius: cornerRadius,
                yRadius: cornerRadius
            )

            fillColor.setFill()
            path.fill()

            borderColor.setStroke()
            path.lineWidth = 1.0
            path.stroke()
        }
    }

    /// 繪製每個程式碼區塊右上角的語言標籤按鈕（應於 `NSTextView.draw(_:)` 的 `super.draw` 之後呼叫）
    @MainActor
    static func drawBadges(
        layouts: [CodeBoxVisualLayout],
        dirtyRect: NSRect,
        hoveredIndex: Int?,
        foregroundColor: NSColor
    ) {
        let badgeFont = NSFont.systemFont(ofSize: 11, weight: .medium)

        for layout in layouts where layout.badgeRect.intersects(dirtyRect) {
            let isHovered = hoveredIndex == layout.index
            let borderColor = NSColor(hex: layout.codeBox.border) ?? NSColor.separatorColor
            let textColor = foregroundColor.withAlphaComponent(isHovered ? 0.92 : 0.65)
            let pillFill = isHovered
                ? foregroundColor.withAlphaComponent(0.10)
                : foregroundColor.withAlphaComponent(0.04)

            let pillPath = NSBezierPath(
                roundedRect: layout.badgeRect.insetBy(dx: 0.5, dy: 0.5),
                xRadius: 5,
                yRadius: 5
            )
            pillFill.setFill()
            pillPath.fill()

            borderColor.withAlphaComponent(isHovered ? 0.9 : 0.6).setStroke()
            pillPath.lineWidth = 0.75
            pillPath.stroke()

            let label = "\(layout.badgeTitle) ▾" as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: badgeFont,
                .foregroundColor: textColor,
            ]
            let textSize = label.size(withAttributes: attrs)
            let textPoint = NSPoint(
                x: layout.badgeRect.midX - textSize.width / 2,
                y: layout.badgeRect.midY - textSize.height / 2
            )
            label.draw(at: textPoint, withAttributes: attrs)
        }
    }
}

// MARK: - Synchronous Code Fence Inspector

/// 同步掃描 Markdown 圍欄狀態，供按鍵（Tab / ⇧Tab / Enter / 自動補齊圍欄）即時判斷，不依賴非同步上色延遲
enum CodeFenceHelper {
    struct OpeningFenceInfo {
        let indent: String
        let fence: String
        let fenceChar: Character
        let fenceLength: Int
        let isUnclosedInDocument: Bool
    }

    struct CursorFenceState {
        let isInsideCodeBox: Bool
        let isOnOpeningFenceLine: Bool
        let isOnClosingFenceLine: Bool
    }

    /// 判斷指定 UTF-16 游標位置是否位於 fenced code box 內
    static func cursorState(in text: NSString, at utf16Location: Int) -> CursorFenceState {
        let length = text.length
        let clampedLoc = max(0, min(utf16Location, length))
        let lines = splitLines(in: text)

        var openFence: (char: Character, len: Int)? = nil
        var lineIndex = skipFrontMatterLineIndex(in: lines)

        while lineIndex < lines.count {
            let line = lines[lineIndex]
            let cursorOnThisLine = clampedLoc >= line.range.location
                && clampedLoc <= line.range.location + line.contentLength

            if let active = openFence {
                let isClosing = matchesClosingFence(line.content, char: active.char, minLength: active.len)
                if cursorOnThisLine {
                    return CursorFenceState(
                        isInsideCodeBox: true,
                        isOnOpeningFenceLine: false,
                        isOnClosingFenceLine: isClosing
                    )
                }
                if isClosing {
                    openFence = nil
                }
            } else if let opened = parseOpeningFence(line.content) {
                if cursorOnThisLine {
                    return CursorFenceState(
                        isInsideCodeBox: true,
                        isOnOpeningFenceLine: true,
                        isOnClosingFenceLine: false
                    )
                }
                openFence = (opened.char, opened.len)
            } else if cursorOnThisLine {
                return CursorFenceState(
                    isInsideCodeBox: false,
                    isOnOpeningFenceLine: false,
                    isOnClosingFenceLine: false
                )
            }

            lineIndex += 1
        }

        return CursorFenceState(
            isInsideCodeBox: openFence != nil,
            isOnOpeningFenceLine: false,
            isOnClosingFenceLine: false
        )
    }

    /// 檢查目前游標行是否為尚未閉合的開頭圍欄（例如剛輸入 ```` ``` ```` 或 ```` ```rust ```` 後按 Enter）
    static func unclosedOpeningFenceAtCursor(in text: NSString, at utf16Location: Int) -> OpeningFenceInfo? {
        let length = text.length
        let clampedLoc = max(0, min(utf16Location, length))
        let lines = splitLines(in: text)

        var openFence: (char: Character, len: Int)? = nil
        var lineIndex = skipFrontMatterLineIndex(in: lines)

        while lineIndex < lines.count {
            let line = lines[lineIndex]
            let lineEnd = line.range.location + line.contentLength
            let cursorAtEndOfLine = clampedLoc == lineEnd

            if let active = openFence {
                if matchesClosingFence(line.content, char: active.char, minLength: active.len) {
                    openFence = nil
                }
            } else if let opened = parseOpeningFence(line.content) {
                if cursorAtEndOfLine {
                    // 檢查此行之後整份文件是否缺少配對的閉合圍欄
                    let hasClosingAhead = hasClosingFence(
                        afterLineIndex: lineIndex,
                        in: lines,
                        char: opened.char,
                        minLength: opened.len
                    )
                    return OpeningFenceInfo(
                        indent: opened.indent,
                        fence: String(repeating: opened.char, count: opened.len),
                        fenceChar: opened.char,
                        fenceLength: opened.len,
                        isUnclosedInDocument: !hasClosingAhead
                    )
                }
                openFence = (opened.char, opened.len)
            }

            if clampedLoc <= lineEnd {
                return nil
            }
            lineIndex += 1
        }

        return nil
    }

    /// 判斷指定 UTF-16 位置是否落在檔案開頭的 YAML front matter 區塊內
    static func isInFrontMatter(in text: NSString, at utf16Location: Int) -> Bool {
        let lines = splitLines(in: text)
        let bodyStartLine = skipFrontMatterLineIndex(in: lines)
        guard bodyStartLine > 0, bodyStartLine <= lines.count else { return false }
        let clampedLoc = max(0, min(utf16Location, text.length))
        let lastFrontMatterLine = lines[bodyStartLine - 1]
        let frontMatterEnd = lastFrontMatterLine.range.location + lastFrontMatterLine.contentLength
        return clampedLoc <= frontMatterEnd
    }

    /// 計算 `CodeBoxRange` 內部程式碼內容（不含開頭與結尾圍欄行）的 UTF-16 有效游標範圍
    static func codeBoxBodyRange(for box: CodeBoxRange, in text: NSString) -> NSRange? {
        let total = text.length
        guard total > 0 else { return nil }
        let start = max(0, min(Int(box.start), total))
        let end = max(start, min(Int(box.end), total))
        guard end > start else { return nil }

        let openLineRange = text.lineRange(for: NSRange(location: start, length: 0))
        let openLineEnd = NSMaxRange(openLineRange)
        guard openLineEnd > openLineRange.location else { return nil }
        let openLastChar = text.character(at: openLineEnd - 1)
        guard openLastChar == 0x0A || openLastChar == 0x0D else {
            return nil
        }

        let openContent = lineContentWithoutNewline(in: text, lineRange: openLineRange)
        guard let opened = parseOpeningFence(openContent) else { return nil }

        let bodyStart = openLineEnd
        guard bodyStart <= total else { return nil }

        let lastLineProbe = max(start, end - 1)
        let lastLineRange = text.lineRange(for: NSRange(location: lastLineProbe, length: 0))
        let lastLineContent = lineContentWithoutNewline(in: text, lineRange: lastLineRange)

        if lastLineRange.location >= bodyStart,
           matchesClosingFence(lastLineContent, char: opened.char, minLength: opened.len)
        {
            guard lastLineRange.location > bodyStart else {
                return nil
            }
            var bodyEnd = lastLineRange.location
            if bodyEnd > bodyStart && text.character(at: bodyEnd - 1) == 0x0A {
                bodyEnd -= 1
            }
            if bodyEnd > bodyStart && text.character(at: bodyEnd - 1) == 0x0D {
                bodyEnd -= 1
            }
            return NSRange(location: bodyStart, length: max(0, bodyEnd - bodyStart))
        } else {
            return NSRange(location: bodyStart, length: max(0, total - bodyStart))
        }
    }

    /// 計算僅改寫開頭圍欄行語言標記的最小 UTF-16 替換範圍與新文字（保留縮排、圍欄符號與其他 info 屬性）
    static func languageTokenEdit(
        for codeBox: CodeBoxRange,
        newLanguage: String,
        in text: NSString
    ) -> (range: NSRange, replacement: String)? {
        let total = text.length
        guard total > 0 else { return nil }
        let boxStart = max(0, min(Int(codeBox.start), total))
        let lineRange = text.lineRange(for: NSRange(location: boxStart, length: 0))
        let contentLength = lineContentLengthWithoutNewline(in: text, lineRange: lineRange)

        let lineContentRange = NSRange(location: lineRange.location, length: contentLength)
        let line = text.substring(with: lineContentRange)
        guard let parsed = parseOpeningFence(line) else { return nil }

        let fencePrefixLength = (parsed.indent as NSString).length + parsed.len
        guard fencePrefixLength <= contentLength else { return nil }

        let afterFenceStart = lineRange.location + fencePrefixLength
        let afterFenceEnd = lineRange.location + contentLength

        var tokenStart = afterFenceStart
        while tokenStart < afterFenceEnd {
            let ch = text.character(at: tokenStart)
            if ch == 0x20 || ch == 0x09 {
                tokenStart += 1
            } else {
                break
            }
        }

        var tokenEnd = tokenStart
        while tokenEnd < afterFenceEnd {
            let ch = text.character(at: tokenEnd)
            if ch == 0x20 || ch == 0x09 {
                break
            }
            tokenEnd += 1
        }

        let trimmedLang = newLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
        let hasExistingToken = tokenEnd > tokenStart

        let replaceRange: NSRange
        let replacement: String

        if trimmedLang.isEmpty {
            guard hasExistingToken else { return nil }
            var restHasContent = false
            var probe = tokenEnd
            while probe < afterFenceEnd {
                let ch = text.character(at: probe)
                if ch != 0x20 && ch != 0x09 {
                    restHasContent = true
                    break
                }
                probe += 1
            }
            if restHasContent {
                replaceRange = NSRange(location: afterFenceStart, length: tokenEnd - afterFenceStart)
            } else {
                replaceRange = NSRange(location: afterFenceStart, length: afterFenceEnd - afterFenceStart)
            }
            replacement = ""
        } else {
            if hasExistingToken {
                replaceRange = NSRange(location: tokenStart, length: tokenEnd - tokenStart)
            } else {
                replaceRange = NSRange(location: afterFenceStart, length: afterFenceEnd - afterFenceStart)
            }
            replacement = trimmedLang
        }

        let existingText = text.substring(with: replaceRange)
        if existingText == replacement {
            return nil
        }
        return (replaceRange, replacement)
    }

    /// 改寫開頭圍欄行的語言標記（保留前導縮排與圍欄符號）
    static func rewrittenOpeningFenceLine(_ line: String, newLanguage: String) -> String {
        let trimmedLang = newLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
        if let parsed = parseOpeningFence(line) {
            let fence = String(repeating: parsed.char, count: parsed.len)
            return "\(parsed.indent)\(fence)\(trimmedLang)"
        }
        return "```\(trimmedLang)"
    }

    // MARK: - Line Scanning Helpers

    private struct LineSlice {
        let range: NSRange
        let contentLength: Int
        let content: String
    }

    private struct ParsedFence {
        let indent: String
        let char: Character
        let len: Int
    }

    private static func splitLines(in text: NSString) -> [LineSlice] {
        let total = text.length
        if total == 0 {
            return [LineSlice(range: NSRange(location: 0, length: 0), contentLength: 0, content: "")]
        }

        var result: [LineSlice] = []
        var offset = 0
        while offset < total {
            let lineRange = text.lineRange(for: NSRange(location: offset, length: 0))
            var contentLen = lineRange.length
            while contentLen > 0 {
                let ch = text.character(at: lineRange.location + contentLen - 1)
                if ch == 0x0A || ch == 0x0D {
                    contentLen -= 1
                } else {
                    break
                }
            }
            let content = text.substring(with: NSRange(location: lineRange.location, length: contentLen))
            result.append(LineSlice(range: lineRange, contentLength: contentLen, content: content))
            offset = lineRange.location + lineRange.length
        }

        // 若文字以換行符結尾，補上最後一個空行以支援游標停在 EOF 新行
        let lastChar = text.character(at: total - 1)
        if lastChar == 0x0A || lastChar == 0x0D {
            result.append(LineSlice(range: NSRange(location: total, length: 0), contentLength: 0, content: ""))
        }

        return result
    }

    private static func skipFrontMatterLineIndex(in lines: [LineSlice]) -> Int {
        guard lines.count >= 2, lines[0].content == "---" else { return 0 }
        for idx in 1..<lines.count {
            if lines[idx].content == "---" || lines[idx].content == "..." {
                return idx + 1
            }
        }
        return 0
    }

    private static func parseOpeningFence(_ line: String) -> ParsedFence? {
        var idx = line.startIndex
        var leadingSpaces = 0
        while idx < line.endIndex && line[idx] == " " && leadingSpaces < 3 {
            leadingSpaces += 1
            idx = line.index(after: idx)
        }
        guard idx < line.endIndex else { return nil }
        let fenceChar = line[idx]
        guard fenceChar == "`" || fenceChar == "~" else { return nil }

        let indent = String(line[..<idx])
        var fenceEnd = idx
        var count = 0
        while fenceEnd < line.endIndex && line[fenceEnd] == fenceChar {
            count += 1
            fenceEnd = line.index(after: fenceEnd)
        }
        guard count >= 3 else { return nil }

        // CommonMark：反引號圍欄的資訊字串不可包含反引號
        if fenceChar == "`" {
            let info = line[fenceEnd...]
            if info.contains("`") {
                return nil
            }
        }

        return ParsedFence(indent: indent, char: fenceChar, len: count)
    }

    private static func matchesClosingFence(_ line: String, char: Character, minLength: Int) -> Bool {
        var idx = line.startIndex
        var leadingSpaces = 0
        while idx < line.endIndex && line[idx] == " " && leadingSpaces < 3 {
            leadingSpaces += 1
            idx = line.index(after: idx)
        }
        var count = 0
        while idx < line.endIndex && line[idx] == char {
            count += 1
            idx = line.index(after: idx)
        }
        guard count >= minLength else { return false }
        while idx < line.endIndex {
            let ch = line[idx]
            if ch != " " && ch != "\t" {
                return false
            }
            idx = line.index(after: idx)
        }
        return true
    }

    private static func lineContentLengthWithoutNewline(in text: NSString, lineRange: NSRange) -> Int {
        var contentLen = lineRange.length
        while contentLen > 0 {
            let ch = text.character(at: lineRange.location + contentLen - 1)
            if ch == 0x0A || ch == 0x0D {
                contentLen -= 1
            } else {
                break
            }
        }
        return contentLen
    }

    private static func lineContentWithoutNewline(in text: NSString, lineRange: NSRange) -> String {
        let len = lineContentLengthWithoutNewline(in: text, lineRange: lineRange)
        return text.substring(with: NSRange(location: lineRange.location, length: len))
    }

    private static func hasClosingFence(
        afterLineIndex startIdx: Int,
        in lines: [LineSlice],
        char: Character,
        minLength: Int
    ) -> Bool {
        // 統計後續同字元且長度足夠的圍欄行數量：
        // 偶數代表後續區塊皆已成對閉合，目前開頭圍欄尚未閉合；
        // 奇數代表後續存在配對的結尾圍欄。
        var matchingFenceCount = 0
        var activeOtherFence: (char: Character, len: Int)? = nil
        var idx = startIdx + 1
        while idx < lines.count {
            let content = lines[idx].content
            if let other = activeOtherFence {
                if matchesClosingFence(content, char: other.char, minLength: other.len) {
                    activeOtherFence = nil
                }
            } else if let parsed = parseOpeningFence(content) {
                if parsed.char == char && parsed.len >= minLength {
                    matchingFenceCount += 1
                } else if parsed.char != char {
                    activeOtherFence = (parsed.char, parsed.len)
                }
            }
            idx += 1
        }
        return matchingFenceCount % 2 == 1
    }
}
