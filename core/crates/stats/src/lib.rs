//! B｜編輯與渲染：字數統計（中文以字、英文以詞）（ARCHITECTURE 3.4）

use unicode_segmentation::UnicodeSegmentation;

/// 字數統計結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    /// 總字數（`cjk_chars + words`）。
    pub total: usize,
    /// CJK 字元數（每個字計 1）。
    pub cjk_chars: usize,
    /// 非 CJK 語系詞數（英文、數字等，依 Unicode 詞邊界計算）。
    pub words: usize,
    /// 扣除 front matter 後的字元數（Unicode scalar value 數量）。
    pub chars: usize,
}

/// 偵測文件開頭 YAML front matter 的結束位元組位置（不含 front matter 時回傳 `0`）。
///
/// front matter 必須從檔案第 1 行以 `---` 開頭，並以單獨一行的 `---` 或 `...` 結束。
pub fn front_matter_end_byte(text: &str) -> usize {
    let bytes = text.as_bytes();
    // 檢查第一行是否為 "---\n" 或 "---\r\n"
    let first_line_end = if bytes.starts_with(b"---\n") {
        4
    } else if bytes.starts_with(b"---\r\n") {
        5
    } else {
        return 0;
    };

    let mut pos = first_line_end;
    while pos < text.len() {
        let rest = &text[pos..];
        let (line, next_pos) = match rest.find('\n') {
            Some(idx) => (&rest[..idx], pos + idx + 1),
            None => (rest, text.len()),
        };
        let trimmed = line.trim_end_matches('\r');
        if trimmed == "---" || trimmed == "..." {
            return next_pos;
        }
        pos = next_pos;
    }
    0
}

/// 統計整份 Markdown 文件的字數（會自動略過開頭 front matter 與常見 Markdown 標記）。
pub fn count(text: &str) -> Stats {
    let fm_end = front_matter_end_byte(text);
    count_body(&text[fm_end..])
}

/// 僅回傳整份文件的總字數（中文以字計、英文以詞計）。
pub fn word_count(text: &str) -> usize {
    count(text).total
}

/// 統計指定 UTF-16 選取範圍的字數。
///
/// 若選取範圍涵蓋開頭 front matter，front matter 區段不計入字數；
/// 因此全選（`0..len_utf16`）的結果與 `count(text)` 一致。
pub fn count_range_utf16(text: &str, start_utf16: usize, end_utf16: usize) -> Stats {
    if start_utf16 >= end_utf16 {
        return Stats::default();
    }
    let start_byte = utf16_to_utf8_byte(text, start_utf16);
    let end_byte = utf16_to_utf8_byte(text, end_utf16);
    if start_byte >= end_byte {
        return Stats::default();
    }
    let fm_end = front_matter_end_byte(text);
    let effective_start = start_byte.max(fm_end);
    if effective_start >= end_byte {
        return Stats::default();
    }
    count_body(&text[effective_start..end_byte])
}

/// 僅回傳指定 UTF-16 選取範圍的總字數。
pub fn word_count_range_utf16(text: &str, start_utf16: usize, end_utf16: usize) -> usize {
    count_range_utf16(text, start_utf16, end_utf16).total
}

/// 將 UTF-16 code unit 偏移量轉為合法的 UTF-8 位元組偏移量（若落在 surrogate pair 中間則向下對齊）。
fn utf16_to_utf8_byte(text: &str, target_utf16: usize) -> usize {
    let mut utf16_pos = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if utf16_pos >= target_utf16 {
            return byte_idx;
        }
        let ch_utf16 = ch.len_utf16();
        if utf16_pos + ch_utf16 > target_utf16 {
            return byte_idx;
        }
        utf16_pos += ch_utf16;
    }
    text.len()
}

fn count_body(body: &str) -> Stats {
    let cleaned = strip_markdown_noise(body);
    let mut cjk_chars = 0usize;
    let mut words = 0usize;

    for seg in cleaned.unicode_words() {
        let has_cjk = seg.chars().any(is_cjk_char);
        if !has_cjk {
            words += 1;
            continue;
        }
        // 若區段內含 CJK，逐字計算 CJK，其餘非 CJK 片段再計算詞數
        let mut non_cjk_buf = String::new();
        for ch in seg.chars() {
            if is_cjk_char(ch) {
                cjk_chars += 1;
                if !non_cjk_buf.is_empty() {
                    words += non_cjk_buf.unicode_words().count();
                    non_cjk_buf.clear();
                }
            } else {
                non_cjk_buf.push(ch);
            }
        }
        if !non_cjk_buf.is_empty() {
            words += non_cjk_buf.unicode_words().count();
        }
    }

    Stats {
        total: cjk_chars + words,
        cjk_chars,
        words,
        chars: body.chars().count(),
    }
}

/// 判斷是否為以單字計算的 CJK 字元（排除標點符號）。
fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF      // CJK Extension A
        | 0x4E00..=0x9FFF    // CJK Unified Ideographs
        | 0xF900..=0xFAFF    // CJK Compatibility Ideographs
        | 0x20000..=0x323AF  // CJK Extensions B–G
        | 0x3040..=0x309F    // Hiragana
        | 0x30A0..=0x30FF    // Katakana
        | 0x31F0..=0x31FF    // Katakana Phonetic Extensions
        | 0x3100..=0x312F    // Bopomofo
        | 0x31A0..=0x31BF    // Bopomofo Extended
        | 0xAC00..=0xD7AF    // Hangul Syllables
    )
}

/// 移除會干擾字數統計的 Markdown 語法標記（例如 code fence 語言標籤、連結網址、待辦核取方塊、編號清單前綴）。
fn strip_markdown_noise(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_fence: Option<(char, usize)> = None;

    for raw_line in input.lines() {
        let trimmed = raw_line.trim_start();

        // 偵測 fenced code block 開頭與結尾，略過 fence 本身與語言標籤
        if let Some((fence_ch, fence_len)) = in_fence {
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                in_fence = None;
                continue;
            }
            // 程式碼區塊內容照常保留（計算其中的字詞）
            out.push_str(raw_line);
            out.push('\n');
            continue;
        } else if let Some((fence_ch, fence_len)) = parse_opening_fence(trimmed) {
            in_fence = Some((fence_ch, fence_len));
            continue;
        }

        // 略過引用前綴與清單前綴（含待辦核取方塊與編號）
        let line = strip_line_prefixes(trimmed);
        // 移除行內連結與圖片的網址部分 `[文字](url)` -> `文字`
        let line = strip_inline_link_destinations(line);

        out.push_str(&line);
        out.push('\n');
    }

    out
}

fn parse_opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        // 反引號 fence 的 info string 不可再包含反引號（依 CommonMark 規範）
        if first == '`' && trimmed[count..].contains('`') {
            return None;
        }
        Some((first, count))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, fence_ch: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn strip_line_prefixes(mut s: &str) -> &str {
    // 連續的引用符號 `> `
    while let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start();
    }

    // 標題 `#`
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &s[hashes..];
        if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
            return rest.trim_start();
        }
    }

    // 待辦清單 `- [ ] ` / `- [x] ` / `* [X] ` / `+ [ ] `
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = s.strip_prefix(bullet) {
            if let Some(after_task) = rest
                .strip_prefix("[ ] ")
                .or_else(|| rest.strip_prefix("[x] "))
                .or_else(|| rest.strip_prefix("[X] "))
            {
                return after_task;
            }
            if rest == "[ ]" || rest == "[x]" || rest == "[X]" {
                return "";
            }
            return rest;
        }
    }

    // 編號清單 `1. ` / `12) `
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let rest = &s[digits..];
        if let Some(after) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return after;
        }
    }

    s
}

/// 將 `[label](url)` 與 `![alt](path)` 中的 `(url)` 去除，只保留顯示文字。
fn strip_inline_link_destinations(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;

    while i < chars.len() {
        let (byte_idx, ch) = chars[i];
        // 偵測 `[...](...)` 或 `![...](...)`
        let bracket_start = if ch == '!' && i + 1 < chars.len() && chars[i + 1].1 == '[' {
            Some(i + 1)
        } else if ch == '[' {
            Some(i)
        } else {
            None
        };

        if let Some(b_start) = bracket_start {
            // 尋找配對的 `]`
            if let Some(b_end) = find_matching_char(&chars, b_start + 1, '[', ']') {
                if b_end + 1 < chars.len() && chars[b_end + 1].1 == '(' {
                    if let Some(p_end) = find_matching_char(&chars, b_end + 2, '(', ')') {
                        let label_start = chars[b_start].0 + 1;
                        let label_end = chars[b_end].0;
                        if label_start < label_end {
                            out.push_str(&line[label_start..label_end]);
                            out.push(' ');
                        }
                        i = p_end + 1;
                        continue;
                    }
                }
            }
        }

        let next_byte = if i + 1 < chars.len() {
            chars[i + 1].0
        } else {
            line.len()
        };
        out.push_str(&line[byte_idx..next_byte]);
        i += 1;
    }

    out
}

fn find_matching_char(
    chars: &[(usize, char)],
    start: usize,
    open: char,
    close: char,
) -> Option<usize> {
    let mut depth = 1usize;
    let mut idx = start;
    while idx < chars.len() {
        let c = chars[idx].1;
        if c == '\\' {
            idx += 2;
            continue;
        }
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
        idx += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_cjk_individually_and_english_by_word() {
        let s = count("今天討論了 Rust 核心架構，hello world!");
        // 「今天討論了」(5) + 「核心架構」(4) = 9 個 CJK 字；"Rust", "hello", "world" = 3 個英文詞
        assert_eq!(s.cjk_chars, 9);
        assert_eq!(s.words, 3);
        assert_eq!(s.total, 12);
    }

    #[test]
    fn skips_front_matter() {
        let doc = "---\ntitle: 會議記錄\ncreated: 2026-12-01T21:30:00+08:00\n---\n\n# 標題\n\n你好 world\n";
        let s = count(doc);
        // 「標題」(2) + 「你好」(2) = 4 CJK；"world" = 1 word
        assert_eq!(s.cjk_chars, 4);
        assert_eq!(s.words, 1);
        assert_eq!(s.total, 5);
    }

    #[test]
    fn ignores_markdown_symbols_urls_and_task_boxes() {
        let doc = concat!(
            "- [x] 完成 [設計文件](https://example.com/docs/arch)\n",
            "1. **粗體** 與 *斜體* 與 ~~刪除~~\n",
            "![示意圖](assets/01JE8Z/01JE8Z.png)\n",
            "```rust\n",
            "fn main() {}\n",
            "```\n",
        );
        let s = count(doc);
        // CJK: 完成(2) 設計文件(4) 粗體(2) 與(1) 斜體(2) 與(1) 刪除(2) 示意圖(3) = 17
        // Non-CJK: fn(1) main(1) = 2 (不應把 x、1、rust、https/example/assets 計入)
        assert_eq!(s.cjk_chars, 17);
        assert_eq!(s.words, 2);
        assert_eq!(s.total, 19);
    }

    #[test]
    fn range_utf16_handles_emoji_and_cjk() {
        let text = "Hello 🦀 世界！";
        // "Hello " = 6 utf16, "🦀" = 2 utf16, " " = 1 utf16 -> "世界！" starts at 9
        let start = "Hello 🦀 ".encode_utf16().count();
        let end = text.encode_utf16().count();
        let s = count_range_utf16(text, start, end);
        assert_eq!(s.cjk_chars, 2);
        assert_eq!(s.words, 0);
        assert_eq!(s.total, 2);

        // 全選結果與全文一致
        let full = count_range_utf16(text, 0, end);
        assert_eq!(full.total, count(text).total);
    }

    #[test]
    fn range_covering_front_matter_matches_whole_doc() {
        let doc = "---\ntitle: Test\n---\n\nAlpha Beta";
        let len_u16 = doc.encode_utf16().count();
        assert_eq!(word_count(doc), 2);
        assert_eq!(word_count_range_utf16(doc, 0, len_u16), 2);
        // 僅選取 front matter 區間應回傳 0
        let fm_u16 = "---\ntitle: Test\n---\n".encode_utf16().count();
        assert_eq!(word_count_range_utf16(doc, 0, fm_u16), 0);
    }
}
