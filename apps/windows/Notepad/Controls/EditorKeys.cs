using System.Diagnostics;
using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using Notepad.Core;

namespace Notepad.Controls;

internal static class EditorKeys
{
    internal const string PlainTextLanguage = "text";
    private static readonly Regex Fences = new(@"(?m)^ {0,3}(?<run>`{3,}|~{3,})(?<info>[^\n]*)");
    private static readonly Regex Marker = new(
        @"^(?<quote>(?:[ \t]*>[ \t]?)*)(?<indent>[ \t]*)(?:(?<bullet>[-+*])[ \t]+(?:(?<task>\[[ xX]\])(?:[ \t]+|$))?|(?<number>[0-9]{1,9})(?<delimiter>[.)])[ \t]+)?");
    private static readonly Regex Rule = new(@"^(?:(?:-[ \t]*){3,}|(?:\*[ \t]*){3,}|(?:_[ \t]*){3,})$");
    private static readonly Regex FrontMatterEnd = new(@"(?m)^(?:---|\.\.\.)(?:\n|$)");

    internal static bool TryEdit(string text, int start, int end, bool tab, bool shift,
        CodeBoxRange[]? codeBoxes, out TextEdit? edit, int tabWidth = 4)
    {
        edit = null;
        var lineStart = LineStart(text, start);
        var lineEnd = LineEnd(text, start);
        var bodyStart = FrontMatterStart(text);
        if (lineStart < bodyStart)
        {
            return false;
        }

        var inside = false;
        var quoteDepth = 0;
        var opening = Match.Empty;
        var knownBox = false;
        foreach (var box in codeBoxes ?? [])
        {
            if (box.Start >= box.End || box.End > (uint)text.Length ||
                box.Start > (uint)lineEnd || box.End < (uint)lineStart)
            {
                continue;
            }

            knownBox = true;
            var openingEnd = LineEnd(text, (int)box.Start);
            if (openingEnd == lineEnd)
            {
                opening = Fences.Match(text, lineStart);
                if (!opening.Success || opening.Index != lineStart)
                {
                    return false;
                }
                break;
            }

            var lastLine = LineStart(text, (int)box.End - 1);
            var closing = lastLine > openingEnd && IsClosingLine(text, (int)box.Start, lastLine, (int)box.End);
            if (closing ? start >= lastLine || end > lastLine : end > LineEnd(text, (int)box.End))
            {
                return false;
            }
            for (var index = LineStart(text, (int)box.Start); index < (int)box.Start; index++)
            {
                if (text[index] == '>')
                {
                    quoteDepth++;
                }
            }
            inside = true;
            break;
        }

        // 核心區間會略過文件末尾的換行，未閉合圍欄仍包含最後一個空白行。
        var trailingBlankLines = codeBoxes is { Length: > 0 } && codeBoxes[^1].End < (uint)lineStart &&
            text.AsSpan((int)codeBoxes[^1].End).Trim('\n').IsEmpty;
        if (!knownBox && (codeBoxes is null || trailingBlankLines))
        {
            var active = Match.Empty;
            // shortcut: 巢狀清單與引用中的圍欄依賴最新上色範圍，若需涵蓋防抖期間可由核心提供同步圍欄查詢。
            for (var match = Fences.Match(text, bodyStart); match.Success && match.Index <= lineStart; match = match.NextMatch())
            {
                if (active.Success)
                {
                    if (Closes(match, active))
                    {
                        if (match.Index == lineStart)
                        {
                            return false;
                        }
                        active = Match.Empty;
                    }
                }
                else if (IsOpening(match))
                {
                    active = match;
                }
            }

            if (active.Success && active.Index == lineStart)
            {
                opening = active;
            }
            else if (active.Success)
            {
                for (var match = active.NextMatch(); match.Success && match.Index < end; match = match.NextMatch())
                {
                    if (Closes(match, active))
                    {
                        return false;
                    }
                }
                inside = true;
            }
        }

        if (opening.Success && opening.Index == lineStart && IsOpening(opening))
        {
            if (tab || start != end || start != lineEnd || HasClosingFence(opening))
            {
                return false;
            }

            var run = opening.Groups["run"];
            var indent = text[lineStart..run.Index];
            edit = Replacement(start, end, "\n" + indent + "\n" + indent + run.Value,
                start + 1 + indent.Length);
            return true;
        }

        if (inside)
        {
            if (!tab)
            {
                var beforeCaret = text.AsSpan(lineStart, start - lineStart);
                var quotePrefix = QuotePrefixLength(beforeCaret, quoteDepth);
                var length = quotePrefix + WhitespaceLength(beforeCaret[quotePrefix..]);
                edit = Insert(start, end, "\n" + text.Substring(lineStart, length));
            }
            else if (!shift && start == end)
            {
                edit = Insert(start, end, new string(' ', tabWidth));
            }
            else
            {
                edit = IndentLines(text, lineStart, start, end, shift, quoteDepth, tabWidth);
            }
            return true;
        }

        if (tab || end > lineEnd)
        {
            return false;
        }

        var line = text[lineStart..lineEnd];
        var marker = Marker.Match(line);
        var quote = marker.Groups["quote"].Value;
        var indentPrefix = marker.Groups["indent"].Value;
        var bullet = marker.Groups["bullet"].Value;
        var number = marker.Groups["number"].Value;
        if (start < lineStart + marker.Length ||
            (quote.Length == 0 && bullet.Length == 0 && number.Length == 0) ||
            Rule.IsMatch(line[(quote.Length + indentPrefix.Length)..]))
        {
            return false;
        }

        if (string.IsNullOrWhiteSpace(line[marker.Length..]))
        {
            if (start != end)
            {
                return false;
            }
            edit = Replacement(lineStart, lineEnd, "", lineStart);
            return true;
        }

        var prefix = quote.Length > 0 && quote[^1] == '>' ? quote + " " : quote;
        if (bullet.Length > 0)
        {
            prefix += indentPrefix + bullet + (marker.Groups["task"].Success ? " [ ] " : " ");
        }
        else if (number.Length > 0)
        {
            var next = int.Parse(number, CultureInfo.InvariantCulture) + 1;
            prefix += indentPrefix + next.ToString(CultureInfo.InvariantCulture) +
                marker.Groups["delimiter"].Value + " ";
        }
        edit = Insert(start, end, "\n" + prefix);
        return true;
    }

    internal static int LineStart(string text, int position) =>
        position == 0 ? 0 : text.LastIndexOf('\n', position - 1) + 1;

    internal static int LineEnd(string text, int position)
    {
        var end = text.IndexOf('\n', position);
        return end < 0 ? text.Length : end;
    }

    internal static TextEdit Insert(int start, int end, string text) =>
        Replacement(start, end, text, start + text.Length);

    private static TextEdit Replacement(int start, int end, string text, int caret) =>
        new((uint)start, (uint)end, text, (uint)caret, (uint)caret);

    private static TextEdit? IndentLines(string text, int first, int start, int end, bool outdent,
        int quoteDepth, int tabWidth)
    {
        var blockEnd = LineEnd(text, end > start ? end - 1 : end);
        var result = new StringBuilder();
        var newStart = start;
        var newEnd = end;
        for (var cursor = first; ; )
        {
            var lineEnd = LineEnd(text, cursor);
            var line = text.AsSpan(cursor, lineEnd - cursor);
            var prefix = QuotePrefixLength(line, quoteDepth);
            result.Append(line[..prefix]);
            line = line[prefix..];
            var indentStart = cursor + prefix;
            if (outdent)
            {
                var remove = line.StartsWith("\t") ? 1 :
                    Math.Min(tabWidth, line.Length - line.TrimStart(' ').Length);
                newStart -= Math.Clamp(start - indentStart, 0, remove);
                newEnd -= Math.Clamp(end - indentStart, 0, remove);
                line = line[remove..];
            }
            else
            {
                result.Append(' ', tabWidth);
                if (indentStart < start)
                {
                    newStart += tabWidth;
                }
                if (indentStart < end)
                {
                    newEnd += tabWidth;
                }
            }
            result.Append(line);
            if (lineEnd == blockEnd)
            {
                break;
            }
            result.Append('\n');
            cursor = lineEnd + 1;
        }

        return outdent && newEnd == end && result.Length == blockEnd - first
            ? null
            : new((uint)first, (uint)blockEnd, result.ToString(), (uint)newStart, (uint)newEnd);
    }

    private static int FrontMatterStart(string text)
    {
        if (!text.StartsWith("---\n", StringComparison.Ordinal))
        {
            return 0;
        }
        var end = FrontMatterEnd.Match(text, 4);
        return end.Success ? end.Index + end.Length : 0;
    }

    private static bool IsOpening(Match match) =>
        match.Groups["run"].Value[0] != '`' || !match.Groups["info"].Value.Contains('`');

    private static bool Closes(Match match, Match opening) =>
        match.Groups["run"].Value[0] == opening.Groups["run"].Value[0] &&
        match.Groups["run"].Length >= opening.Groups["run"].Length &&
        WhitespaceLength(match.Groups["info"].ValueSpan) == match.Groups["info"].Length;

    private static Match FindClosingFence(Match opening)
    {
        var match = opening.NextMatch();
        while (match.Success && !Closes(match, opening))
        {
            match = match.NextMatch();
        }
        return match;
    }

    private static bool HasClosingFence(Match opening)
    {
        // 同種圍欄成對時視為後續區塊，剩下的單一道圍欄才結束目前這一行。
        var matching = 0;
        var foundCloser = false;
        for (var match = opening.NextMatch(); match.Success; match = match.NextMatch())
        {
            if (!IsOpening(match))
            {
                continue;
            }

            var run = match.Groups["run"];
            var original = opening.Groups["run"];
            if (run.Value[0] == original.Value[0] && run.Length >= original.Length)
            {
                matching++;
                foundCloser |= Closes(match, opening);
            }
            else if (FindClosingFence(match) is { Success: true } close)
            {
                match = close;
            }
        }
        return foundCloser && matching % 2 == 1;
    }

    private static bool IsClosingLine(string text, int opening, int lineStart, int end)
    {
        var afterFence = FenceEnd(text, opening, out var fenceStart);
        if (afterFence < 0)
        {
            return false;
        }

        var lastLine = text.AsSpan(lineStart, end - lineStart);
        var prefixLength = WhitespaceLength(lastLine);
        while (prefixLength < lastLine.Length && lastLine[prefixLength] == '>')
        {
            prefixLength++;
            prefixLength += WhitespaceLength(lastLine[prefixLength..]);
        }
        var marker = text[fenceStart];
        var run = lastLine[prefixLength..];
        var length = run.Length - run.TrimStart(marker).Length;
        return length >= afterFence - fenceStart &&
            WhitespaceLength(run[length..]) == run.Length - length;
    }

    internal static TextEdit? ChangeLanguage(string text, int opening, string language, int start, int end)
    {
        var fenceEnd = FenceEnd(text, opening, out _);
        if (fenceEnd < 0)
        {
            return null;
        }

        var lineEnd = LineEnd(text, opening);
        var tokenStart = fenceEnd;
        while (tokenStart < lineEnd && char.IsWhiteSpace(text[tokenStart]))
        {
            tokenStart++;
        }
        var tokenEnd = tokenStart;
        while (tokenEnd < lineEnd && !char.IsWhiteSpace(text[tokenEnd]))
        {
            tokenEnd++;
        }

        if (language.Length == 0 && !text.AsSpan(tokenEnd, lineEnd - tokenEnd).Trim().IsEmpty)
        {
            // 保留其餘 info string，避免下一個屬性變成語言。
            language = PlainTextLanguage;
        }
        if (text.AsSpan(tokenStart, tokenEnd - tokenStart).SequenceEqual(language.AsSpan()))
        {
            return null;
        }

        int Move(int position) => position < tokenStart ? position
            : position < tokenEnd ? tokenStart + language.Length
            : position + language.Length - (tokenEnd - tokenStart);

        return new((uint)tokenStart, (uint)tokenEnd, language, (uint)Move(start), (uint)Move(end));
    }

    private static int FenceEnd(string text, int opening, out int start)
    {
        var line = text.AsSpan(opening, LineEnd(text, opening) - opening);
        var indent = WhitespaceLength(line);
        start = opening + indent;
        if (indent == line.Length || line[indent] is not ('`' or '~'))
        {
            return -1;
        }
        var run = line[indent..];
        var length = run.Length - run.TrimStart(run[0]).Length;
        return length >= 3 ? start + length : -1;
    }

    private static int WhitespaceLength(ReadOnlySpan<char> text)
    {
        var length = 0;
        while (length < text.Length && text[length] is ' ' or '\t')
        {
            length++;
        }
        return length;
    }

    private static int QuotePrefixLength(ReadOnlySpan<char> line, int depth)
    {
        var prefix = 0;
        for (var level = 0; level < depth; level++)
        {
            var marker = prefix + WhitespaceLength(line[prefix..]);
            if (marker == line.Length || line[marker] != '>')
            {
                break;
            }
            prefix = marker + 1;
            if (prefix < line.Length && line[prefix] is ' ' or '\t')
            {
                prefix++;
            }
        }
        return prefix;
    }

    [Conditional("DEBUG")]
    internal static void Check()
    {
        const string code = "```cs\n    甲😀\n  乙\n```";
        Debug.Assert(TryEdit(code, 9, 15, true, true, null, out var outdent) &&
            outdent is { NewText: "甲😀\n乙", SelStart: 6, SelEnd: 10 });
        Debug.Assert(TryEdit(code, 6, 6, true, false, null, out var indent, tabWidth: 2) &&
            indent is { NewText: "  ", SelStart: 8 });
        Debug.Assert(TryEdit("```rust", 7, 7, false, false, null, out var fence) &&
            fence is { NewText: "\n\n```", SelStart: 8 });
        Debug.Assert(TryEdit("1. 甲", 4, 4, false, false, null, out var numbered) &&
            numbered is { NewText: "\n2. " });
        Debug.Assert(TryEdit("- [x] ", 6, 6, false, false, null, out var task) &&
            task is { Start: 0, End: 6, NewText: "" });
        Debug.Assert(!TryEdit("```\n```", 3, 3, false, false, null, out _));
        const string named = "😀\n``` rust 額外屬性\n甲\n```";
        Debug.Assert(ChangeLanguage(named, 3, "cs", named.Length, named.Length) is
            { Start: 7, End: 11, NewText: "cs" } language && language.SelStart == named.Length - 2);
        Debug.Assert(ChangeLanguage(named, 3, "", 0, 0) is { Start: 7, End: 11, NewText: PlainTextLanguage });
        const string followedByOtherBox = "```\n\n```rs\n甲\n```";
        Debug.Assert(TryEdit(followedByOtherBox, 3, 3, false, false, null, out var completion) &&
            completion is { NewText: "\n\n```", SelStart: 4 });
        const string quote = "> ```\n>     甲\n> ```";
        CodeBoxRange[] boxes = [new(2, (uint)quote.Length, null, false, "#000000", "#000000")];
        Debug.Assert(TryEdit(quote, 13, 13, false, false, boxes, out var quoteEnter) &&
            quoteEnter is { NewText: "\n>     " });
    }
}
