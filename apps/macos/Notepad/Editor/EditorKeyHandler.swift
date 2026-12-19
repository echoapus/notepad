import Foundation

/// 鍵盤攔截處理結果
enum EditorKeyAction {
    /// 套用文字修改（須經 `shouldChangeText` / `replaceCharacters` / `didChangeText` 以保留復原堆疊）
    case edit(EditorKeyEdit)
    /// 僅消耗此次按鍵（不執行修改，也不交回系統預設行為，例如避免 ⇧Tab 跳離編輯器）
    case consumeOnly
    /// 交由 `NSTextView` 預設實作處理
    case passThrough
}

/// 處理編輯器鍵盤行為：code box 內 Tab／⇧Tab／Enter、圍欄自動補齊，以及 code box 外的清單／待辦／引用 Enter 延續與清除
enum EditorKeyHandler {
    private static let tabWidthDefaultsKey = "tabWidth"
    private static let defaultTabWidth = 4

    /// 目前生效的 Tab 寬度（預設 4 個空白，若使用者於設定頁調整則採用 1...8）
    static var configuredTabWidth: Int {
        if let stored = UserDefaults.standard.object(forKey: tabWidthDefaultsKey) as? Int,
           (1...8).contains(stored)
        {
            return stored
        }
        return defaultTabWidth
    }

    // MARK: - Code Box Containment

    /// 判斷目前游標或選取範圍是否落在最新上色結果的 `CodeBoxRange` 內容區內（一般程式碼區塊與 Mermaid 皆適用）
    static func isSelectionInsideCodeBox(
        _ selection: NSRange,
        in text: NSString,
        codeBoxes: [CodeBoxRange],
        isHighlightUpToDate: Bool
    ) -> Bool {
        let clamped = clampedRange(selection, maxLength: text.length)
        let selStart = clamped.location
        let selEnd = NSMaxRange(clamped)

        if isHighlightUpToDate {
            for box in codeBoxes {
                guard let bodyRange = CodeFenceHelper.codeBoxBodyRange(for: box, in: text) else {
                    continue
                }
                if selStart >= bodyRange.location && selEnd <= NSMaxRange(bodyRange)
                    && (box.closingFenceStart == nil || selStart < NSMaxRange(bodyRange))
                {
                    return true
                }
            }
            return false
        }

        // 上色防抖期間（50ms 內）退回同步圍欄掃描，避免快速連續輸入（例如 ``` + Enter + Tab）失靈
        return isSelectionInsideFencedCodeBodySync(selStart: selStart, selEnd: selEnd, in: text)
    }

    // MARK: - Key Handlers

    /// 清單每層縮排 4 個空白：`- ` 與編號清單的下一層都適用，不受程式碼的 Tab 寬度影響
    private static let listIndentWidth = 4

    private static func line(in text: NSString, at location: Int) -> (range: NSRange, content: String, indent: Int) {
        let range = text.lineRange(for: NSRange(location: location, length: 0))
        let content = text.substring(with: range).trimmingCharacters(in: .newlines)
        return (range, content, content.prefix { $0 == " " || $0 == "\t" }.count)
    }

    private static func isListSelection(_ selection: NSRange, in text: NSString) -> Bool {
        !CodeFenceHelper.isInFrontMatter(in: text, at: selection.location)
            && TypingHelpers.isListLine(line(in: text, at: selection.location).content)
    }

    /// 上方要有同層或更深的清單項目才能再縮排，否則 Markdown 會把這一行當成程式碼區塊
    private static func canIndentList(at location: Int, in text: NSString) -> Bool {
        let current = line(in: text, at: location)
        var start = current.range.location
        while start > 0 {
            let previous = line(in: text, at: start - 1)
            start = previous.range.location
            if TypingHelpers.isListLine(previous.content) { return previous.indent >= current.indent }
            // 空行與縮排的說明文字可能屬於更上方的清單項目，繼續往上找。
            let isBlank = previous.content.trimmingCharacters(in: .whitespaces).isEmpty
            if !isBlank, previous.indent == 0 { return false }
        }
        return false
    }

    #if DEBUG
    static func checkListIndent() {
        func tab(_ text: String, _ location: Int) -> EditorKeyAction {
            handleTab(
                in: text as NSString, selection: NSRange(location: location, length: 0),
                codeBoxes: [], isHighlightUpToDate: true
            )
        }
        if case .edit(let edit) = tab("- a\n- ", 6) {
            assert(edit.replacement == "    - " && edit.newSelection == NSRange(location: 10, length: 0))
        } else {
            assertionFailure("Tab must nest an empty list item")
        }
        if case .consumeOnly = tab("- a", 2) {} else { assertionFailure("The first item cannot be nested") }
        if case .passThrough = tab("text", 2) {} else { assertionFailure("Tab outside lists is unchanged") }
    }
    #endif

    /// 處理 Tab：於 code box 內插入縮排空白（無選取時插入 4 空白；有選取時將每個選取行前加上縮排）；
    /// 游標或選取從清單項目開始時，將整行縮排成下一層
    static func handleTab(
        in text: NSString,
        selection: NSRange,
        codeBoxes: [CodeBoxRange],
        isHighlightUpToDate: Bool,
        tabWidth: Int = configuredTabWidth
    ) -> EditorKeyAction {
        let clamped = clampedRange(selection, maxLength: text.length)
        let isInCode = isSelectionInsideCodeBox(
            clamped,
            in: text,
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isHighlightUpToDate
        )
        if !isInCode {
            guard isListSelection(clamped, in: text) else { return .passThrough }
            guard canIndentList(at: clamped.location, in: text) else { return .consumeOnly }
        }

        let width = isInCode ? max(1, tabWidth) : listIndentWidth
        let indent = String(repeating: " ", count: width)

        if clamped.length == 0, isInCode {
            return .edit(
                EditorKeyEdit(
                    replaceRange: clamped,
                    replacement: indent,
                    newSelection: NSRange(location: clamped.location + width, length: 0)
                )
            )
        }

        let blockRange = text.lineRange(for: clamped)
        let blockEnd = NSMaxRange(blockRange)
        var result = ""
        var lineCount = 0
        var cursor = blockRange.location

        while cursor < blockEnd {
            let lineRange = text.lineRange(for: NSRange(location: cursor, length: 0))
            let lineText = text.substring(with: lineRange)
            result.append(indent)
            result.append(lineText)
            lineCount += 1

            let nextCursor = NSMaxRange(lineRange)
            if nextCursor <= cursor {
                break
            }
            cursor = nextCursor
        }

        let newSelStart = clamped.length > 0 && clamped.location == blockRange.location
            ? blockRange.location
            : clamped.location + width
        let newSelEnd = NSMaxRange(clamped) + lineCount * width

        return .edit(
            EditorKeyEdit(
                replaceRange: blockRange,
                replacement: result,
                newSelection: NSRange(location: newSelStart, length: max(0, newSelEnd - newSelStart))
            )
        )
    }

    /// 處理 ⇧Tab：於 code box 或清單內減少游標行或所有選取行的前導縮排（每行最多移除 tabWidth 個空白，或 1 個前導 Tab）
    static func handleBacktab(
        in text: NSString,
        selection: NSRange,
        codeBoxes: [CodeBoxRange],
        isHighlightUpToDate: Bool,
        tabWidth: Int = configuredTabWidth
    ) -> EditorKeyAction {
        let clamped = clampedRange(selection, maxLength: text.length)
        let isInCode = isSelectionInsideCodeBox(
            clamped,
            in: text,
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isHighlightUpToDate
        )
        guard isInCode || isListSelection(clamped, in: text) else {
            return .passThrough
        }

        let blockRange = text.lineRange(for: clamped)
        guard blockRange.length > 0 else {
            return .consumeOnly
        }

        let width = isInCode ? max(1, tabWidth) : listIndentWidth
        let blockEnd = NSMaxRange(blockRange)
        let selStart = clamped.location
        let selEnd = NSMaxRange(clamped)

        var result = ""
        var totalRemoved = 0
        var startShift = 0
        var endShift = 0
        var cursor = blockRange.location

        while cursor < blockEnd {
            let lineRange = text.lineRange(for: NSRange(location: cursor, length: 0))
            let lineEnd = NSMaxRange(lineRange)

            var removed = 0
            if lineRange.location < lineEnd {
                let firstChar = text.character(at: lineRange.location)
                if firstChar == 0x20 {
                    while removed < width && lineRange.location + removed < lineEnd {
                        if text.character(at: lineRange.location + removed) == 0x20 {
                            removed += 1
                        } else {
                            break
                        }
                    }
                } else if firstChar == 0x09 {
                    removed = 1
                }
            }

            if removed > 0 {
                totalRemoved += removed
                if selStart > lineRange.location {
                    startShift += min(removed, selStart - lineRange.location)
                }
                if selEnd > lineRange.location {
                    endShift += min(removed, selEnd - lineRange.location)
                }
            }

            let keptRange = NSRange(
                location: lineRange.location + removed,
                length: max(0, lineRange.length - removed)
            )
            result.append(text.substring(with: keptRange))

            if lineEnd <= cursor {
                break
            }
            cursor = lineEnd
        }

        guard totalRemoved > 0 else {
            return .consumeOnly
        }

        let newSelStart = max(blockRange.location, selStart - startShift)
        let newSelEnd = max(newSelStart, selEnd - endShift)

        return .edit(
            EditorKeyEdit(
                replaceRange: blockRange,
                replacement: result,
                newSelection: NSRange(location: newSelStart, length: newSelEnd - newSelStart)
            )
        )
    }

    /// 處理 Enter：
    /// 1. 未閉合開頭圍欄（```` ``` ```` 或 ```` ```語言 ````）自動在兩行後補上結尾圍欄並將游標置中
    /// 2. Code box 內保留目前行的前導空白
    /// 3. Code box 外延續清單／待辦／引用標記，或於空白標記行移除標記
    static func handleEnter(
        in text: NSString,
        selection: NSRange,
        codeBoxes: [CodeBoxRange],
        isHighlightUpToDate: Bool
    ) -> EditorKeyAction {
        let clamped = clampedRange(selection, maxLength: text.length)

        // 1. 輸入開頭圍欄後按 Enter → 自動補上結尾圍欄並把游標放在中間
        if clamped.length == 0,
           !CodeFenceHelper.isInFrontMatter(in: text, at: clamped.location),
           let openInfo = CodeFenceHelper.unclosedOpeningFenceAtCursor(in: text, at: clamped.location),
           openInfo.isUnclosedInDocument
        {
            let insertion = "\n\(openInfo.indent)\n\(openInfo.indent)\(openInfo.fence)"
            let cursorOffset = clamped.location + 1 + (openInfo.indent as NSString).length
            return .edit(
                EditorKeyEdit(
                    replaceRange: clamped,
                    replacement: insertion,
                    newSelection: NSRange(location: cursorOffset, length: 0)
                )
            )
        }

        // 2. Code box 內按 Enter → 保留目前行（游標之前）的前導空白
        if isSelectionInsideCodeBox(
            clamped,
            in: text,
            codeBoxes: codeBoxes,
            isHighlightUpToDate: isHighlightUpToDate
        ) {
            let lineRange = text.lineRange(for: NSRange(location: clamped.location, length: 0))
            let maxLeading = max(0, clamped.location - lineRange.location)
            var wsLen = 0
            while wsLen < maxLeading {
                let ch = text.character(at: lineRange.location + wsLen)
                if ch == 0x20 || ch == 0x09 {
                    wsLen += 1
                } else {
                    break
                }
            }
            let leadingWS = text.substring(with: NSRange(location: lineRange.location, length: wsLen))
            let replacement = "\n" + leadingWS
            let cursorOffset = clamped.location + (replacement as NSString).length
            return .edit(
                EditorKeyEdit(
                    replaceRange: clamped,
                    replacement: replacement,
                    newSelection: NSRange(location: cursorOffset, length: 0)
                )
            )
        }

        // 3. Code box 外按 Enter → 清單／待辦／引用延續或空白標記移除
        guard !CodeFenceHelper.isInFrontMatter(in: text, at: clamped.location) else {
            return .passThrough
        }

        if let edit = TypingHelpers.listContinuation(in: text, selection: clamped) {
            return .edit(edit)
        }
        return .passThrough
    }

    // MARK: - Sync Fallback & Utilities

    private static func isSelectionInsideFencedCodeBodySync(
        selStart: Int,
        selEnd: Int,
        in text: NSString
    ) -> Bool {
        let startState = CodeFenceHelper.cursorState(in: text, at: selStart)
        guard startState.isInsideCodeBox,
              !startState.isOnOpeningFenceLine,
              !startState.isOnClosingFenceLine
        else {
            return false
        }
        if selEnd == selStart {
            return true
        }

        let endState = CodeFenceHelper.cursorState(in: text, at: selEnd)
        guard endState.isInsideCodeBox,
              !endState.isOnOpeningFenceLine,
              !endState.isOnClosingFenceLine
        else {
            return false
        }

        // 確認選取範圍未橫跨任何開頭或結尾圍欄行
        let blockRange = text.lineRange(for: NSRange(location: selStart, length: selEnd - selStart))
        let blockEnd = NSMaxRange(blockRange)
        var probe = blockRange.location
        while probe < blockEnd {
            let lineState = CodeFenceHelper.cursorState(in: text, at: probe)
            if !lineState.isInsideCodeBox || lineState.isOnOpeningFenceLine || lineState.isOnClosingFenceLine {
                return false
            }
            let lineRange = text.lineRange(for: NSRange(location: probe, length: 0))
            let nextProbe = NSMaxRange(lineRange)
            if nextProbe <= probe {
                break
            }
            probe = nextProbe
        }
        return true
    }

    private static func clampedRange(_ range: NSRange, maxLength: Int) -> NSRange {
        let loc = max(0, min(range.location, maxLength))
        let len = max(0, min(range.length, maxLength - loc))
        return NSRange(location: loc, length: len)
    }
}
