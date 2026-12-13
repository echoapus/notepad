//! B｜編輯與渲染：格式工具列指令與游標格式狀態（ARCHITECTURE 3.2、6.2）

use std::ops::Range;

pub use notepad_highlight::utf8_to_utf16;

/// 格式工具列指令（對應 ARCHITECTURE 3.2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 粗體（`**text**`），切換式。
    Bold,
    /// 斜體（`*text*`），切換式。
    Italic,
    /// 刪除線（`~~text~~`），切換式。
    Strikethrough,
    /// 行內程式碼（`` `code` ``），切換式。
    InlineCode,
    /// 標題（`0` 為移除標題；`1..=3` 為 H1–H3，會取代行首既有的 `#`，若目標行皆已是相同層級則切換取消）。
    Heading(u8),
    /// 項目清單（`- `），套用於選取的每一行；若所有行皆已是項目清單則切換取消。
    BulletList,
    /// 編號清單（`1. `、`2. `…），套用於選取的每一行；若所有行皆已是編號清單則切換取消。
    NumberedList,
    /// 待辦清單（`- [ ] `），套用於選取的每一行；若所有行皆已是待辦清單則切換取消。
    TaskList,
    /// 引用區塊（`> `），套用於選取的每一行；若所有行皆已是引用則切換取消。
    Quote,
    /// 連結（`[選取文字]()`，游標停在括號內）。
    Link,
    /// 表格範本（`rows` 列資料列 × `cols` 欄，另含表頭與分隔列）。
    Table { rows: usize, cols: usize },
    /// 程式碼區塊（以 ```` ```lang ```` 獨立行包住選取範圍）。
    CodeBlock { lang: String },
    /// Mermaid 流程圖範本（```` ```mermaid ```` 區塊）。
    Mermaid,
}

/// 單次格式編輯結果（位置皆為 UTF-16 code unit，維持最小替換範圍以支援平台復原）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// 要替換的原文範圍（UTF-16 code unit，半開區間，最小範圍）。
    pub range: Range<u32>,
    /// 替換後的新文字（UTF-8＋LF）。
    pub new_text: String,
    /// 套用替換後的新選取範圍或游標位置（UTF-16 code unit，半開區間）。
    pub new_selection: Range<u32>,
}

/// 游標所在行的清單類型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListKind {
    Bullet,
    Numbered,
    Task,
}

/// 游標所在位置的 Markdown 格式狀態，供工具列顯示按鈕按下狀態（對應 ARCHITECTURE 3.2、6.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FormatState {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub inline_code: bool,
    /// 標題層級（`0` 表示非標題，`1..=6` 表示 H1–H6）。
    pub heading: u8,
    pub list: Option<ListKind>,
    pub quote: bool,
}

/// 將 UTF-16 code unit 偏移量換算為合法的 UTF-8 位元組偏移量。
///
/// 若 `utf16_offset` 超出字串長度，回傳 `text.len()`；
/// 若落在 UTF-16 surrogate pair 中間，會向下對齊至該字元的起始位元組位置。
pub fn utf16_to_utf8(text: &str, utf16_offset: u32) -> usize {
    let mut u16_pos: u32 = 0;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos >= utf16_offset {
            return byte_idx;
        }
        let ch_u16 = ch.len_utf16() as u32;
        if u16_pos + ch_u16 > utf16_offset {
            return byte_idx;
        }
        u16_pos += ch_u16;
    }
    text.len()
}

/// 對文件套用格式工具列指令，回傳最小替換範圍與新選取範圍（皆為 UTF-16 code unit）。
pub fn apply(text: &str, selection: Range<u32>, cmd: Command) -> Edit {
    let (raw_start, raw_end) = if selection.start <= selection.end {
        (selection.start, selection.end)
    } else {
        (selection.end, selection.start)
    };
    let sel_start = utf16_to_utf8(text, raw_start);
    let sel_end = utf16_to_utf8(text, raw_end);

    match cmd {
        Command::Bold => apply_inline_toggle(text, sel_start, sel_end, InlineKind::Bold),
        Command::Italic => apply_inline_toggle(text, sel_start, sel_end, InlineKind::Italic),
        Command::Strikethrough => {
            apply_inline_toggle(text, sel_start, sel_end, InlineKind::Strikethrough)
        }
        Command::InlineCode => apply_inline_code(text, sel_start, sel_end),
        Command::Heading(level) => apply_heading(text, sel_start, sel_end, level),
        Command::BulletList => apply_list(text, sel_start, sel_end, ListKind::Bullet),
        Command::NumberedList => apply_list(text, sel_start, sel_end, ListKind::Numbered),
        Command::TaskList => apply_list(text, sel_start, sel_end, ListKind::Task),
        Command::Quote => apply_quote(text, sel_start, sel_end),
        Command::Link => apply_link(text, sel_start, sel_end),
        Command::Table { rows, cols } => apply_table(text, sel_start, sel_end, rows, cols),
        Command::CodeBlock { lang } => apply_code_block(text, sel_start, sel_end, &lang),
        Command::Mermaid => apply_mermaid(text, sel_start, sel_end),
    }
}

/// 查詢游標位置（UTF-16 code unit）目前的 Markdown 格式狀態。
pub fn format_state(text: &str, cursor_utf16: u32) -> FormatState {
    let cursor = utf16_to_utf8(text, cursor_utf16);
    if in_front_matter_or_fenced_code(text, cursor) {
        return FormatState::default();
    }

    let line_start = text[..cursor].rfind('\n').map_or(0, |pos| pos + 1);
    let raw_line_end = text[cursor..]
        .find('\n')
        .map_or(text.len(), |rel| cursor + rel);
    let line_end = if raw_line_end > line_start && text.as_bytes()[raw_line_end - 1] == b'\r' {
        raw_line_end - 1
    } else {
        raw_line_end
    };
    let line = &text[line_start..line_end];

    let mut state = FormatState::default();
    let mut content_rel = 0usize;

    // 1. 引用區塊前綴（可多層，例如 `> > `）
    while let Some((indent, prefix_len)) = parse_quote_prefix(&line[content_rel..]) {
        state.quote = true;
        content_rel += indent + prefix_len;
    }

    // 2. 標題或清單前綴
    let after_quote = &line[content_rel..];
    if let Some((_, level, total_len)) = parse_heading_prefix(after_quote) {
        state.heading = level;
        content_rel += total_len;
    } else if let Some((kind, indent, prefix_len)) = parse_list_prefix(after_quote) {
        state.list = Some(kind);
        content_rel += indent + prefix_len;
    }

    // 3. 行內格式（粗體、斜體、刪除線、行內程式碼）
    let content_start = line_start + content_rel;
    let clamped_cursor = cursor.min(line_end);
    if clamped_cursor >= content_start {
        let content = &text[content_start..line_end];
        let col = clamped_cursor - content_start;
        detect_inline_state(content, col, &mut state);
    }

    state
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InlineKind {
    Bold,
    Italic,
    Strikethrough,
}

impl InlineKind {
    fn marker(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Strikethrough => "~~",
        }
    }
}

struct LineEdit {
    indent: usize,
    old_prefix_len: usize,
    new_prefix: String,
}

fn make_minimal_edit(
    text: &str,
    replace_start: usize,
    replace_end: usize,
    new_text: String,
    new_sel_start_u16: u32,
    new_sel_end_u16: u32,
) -> Edit {
    let old_slice = &text[replace_start..replace_end];
    if old_slice == new_text {
        return Edit {
            range: new_sel_start_u16..new_sel_start_u16,
            new_text: String::new(),
            new_selection: new_sel_start_u16..new_sel_end_u16,
        };
    }

    let mut prefix_bytes = 0usize;
    for (oc, nc) in old_slice.chars().zip(new_text.chars()) {
        if oc == nc {
            prefix_bytes += oc.len_utf8();
        } else {
            break;
        }
    }

    let old_rem = &old_slice[prefix_bytes..];
    let new_rem = &new_text[prefix_bytes..];

    let mut suffix_bytes = 0usize;
    for (oc, nc) in old_rem.chars().rev().zip(new_rem.chars().rev()) {
        if oc == nc {
            suffix_bytes += oc.len_utf8();
        } else {
            break;
        }
    }

    let min_start = replace_start + prefix_bytes;
    let min_end = replace_end - suffix_bytes;
    let trimmed_new = new_text[prefix_bytes..new_text.len() - suffix_bytes].to_string();

    Edit {
        range: utf8_to_utf16(text, min_start)..utf8_to_utf16(text, min_end),
        new_text: trimmed_new,
        new_selection: new_sel_start_u16..new_sel_end_u16,
    }
}

fn apply_inline_toggle(text: &str, sel_start: usize, sel_end: usize, kind: InlineKind) -> Edit {
    let marker = kind.marker();
    let mlen = marker.len();
    let before = &text[..sel_start];
    let selected = &text[sel_start..sel_end];
    let after = &text[sel_end..];

    // 情況 1：選取範圍緊鄰外側已有對應標記（含空選取位於成對標記中間，例如 `**|**`）
    if has_outer_markers(before, after, kind) {
        let replace_start = sel_start - mlen;
        let replace_end = sel_end + mlen;
        let start_u16 = utf8_to_utf16(text, replace_start);
        let sel_u16_len = utf8_to_utf16(selected, selected.len());
        return make_minimal_edit(
            text,
            replace_start,
            replace_end,
            selected.to_string(),
            start_u16,
            start_u16 + sel_u16_len,
        );
    }

    // 情況 2：選取文字本身已包含對應標記（例如選取了整個 `**hello**`）
    if is_inner_wrapped(selected, kind) {
        let inner = &selected[mlen..selected.len() - mlen];
        let start_u16 = utf8_to_utf16(text, sel_start);
        let inner_u16_len = utf8_to_utf16(inner, inner.len());
        return make_minimal_edit(
            text,
            sel_start,
            sel_end,
            inner.to_string(),
            start_u16,
            start_u16 + inner_u16_len,
        );
    }

    // 情況 3：加上標記（空選取時插入成對標記並將游標置於中間）
    let start_u16 = utf8_to_utf16(text, sel_start);
    let mlen_u16 = mlen as u32;
    let sel_u16_len = utf8_to_utf16(selected, selected.len());
    let wrapped = format!("{marker}{selected}{marker}");
    let new_sel_start = start_u16 + mlen_u16;
    let new_sel_end = new_sel_start + sel_u16_len;

    make_minimal_edit(
        text,
        sel_start,
        sel_end,
        wrapped,
        new_sel_start,
        new_sel_end,
    )
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0)
}

fn code_padding(text: &str) -> bool {
    text.starts_with('`')
        || text.ends_with('`')
        || (text.starts_with(' ') && text.ends_with(' ') && !text.chars().all(|ch| ch == ' '))
}

fn apply_inline_code(text: &str, start: usize, end: usize) -> Edit {
    let selected = &text[start..end];
    let before = &text[..start];
    let after = &text[end..];
    let padding =
        usize::from(code_padding(selected) && before.ends_with(' ') && after.starts_with(' '));
    let left = count_trailing(&before[..before.len() - padding], b'`');
    let right = count_leading(&after[padding..], b'`');
    if left > 0 && left == right && longest_backtick_run(selected) < left {
        let replace_start = start - padding - left;
        let base = utf8_to_utf16(text, replace_start);
        return make_minimal_edit(
            text,
            replace_start,
            end + padding + right,
            selected.to_owned(),
            base,
            base + utf8_to_utf16(selected, selected.len()),
        );
    }

    let fence = count_leading(selected, b'`');
    if selected == "``"
        || (fence > 0
            && selected.len() >= fence * 2
            && count_trailing(selected, b'`') == fence
            && longest_backtick_run(&selected[fence..selected.len() - fence]) < fence)
    {
        let fence = if selected == "``" { 1 } else { fence };
        let mut inner = &selected[fence..selected.len() - fence];
        if inner.starts_with(' ') && inner.ends_with(' ') && !inner.chars().all(|ch| ch == ' ') {
            inner = &inner[1..inner.len() - 1];
        }
        let base = utf8_to_utf16(text, start);
        return make_minimal_edit(
            text,
            start,
            end,
            inner.to_owned(),
            base,
            base + utf8_to_utf16(inner, inner.len()),
        );
    }

    let fence = "`".repeat(longest_backtick_run(selected) + 1);
    let pad = if code_padding(selected) { " " } else { "" };
    let wrapped = format!("{fence}{pad}{selected}{pad}{fence}");
    let base = utf8_to_utf16(text, start) + (fence.len() + pad.len()) as u32;
    make_minimal_edit(
        text,
        start,
        end,
        wrapped,
        base,
        base + utf8_to_utf16(selected, selected.len()),
    )
}

fn has_outer_markers(before: &str, after: &str, kind: InlineKind) -> bool {
    match kind {
        InlineKind::Bold => count_trailing(before, b'*') >= 2 && count_leading(after, b'*') >= 2,
        InlineKind::Italic => {
            count_trailing(before, b'*') % 2 == 1 && count_leading(after, b'*') % 2 == 1
        }
        InlineKind::Strikethrough => before.ends_with("~~") && after.starts_with("~~"),
    }
}

fn is_inner_wrapped(selected: &str, kind: InlineKind) -> bool {
    match kind {
        InlineKind::Bold => {
            if selected.len() < 4 || !selected.starts_with("**") || !selected.ends_with("**") {
                return false;
            }
            let interior = &selected[2..selected.len() - 2];
            !has_star_run_matching(interior, |len| len >= 2)
        }
        InlineKind::Italic => {
            if selected.len() < 2 {
                return false;
            }
            if count_leading(selected, b'*') % 2 != 1 || count_trailing(selected, b'*') % 2 != 1 {
                return false;
            }
            let interior = &selected[1..selected.len() - 1];
            !has_star_run_matching(interior, |len| len % 2 == 1)
        }
        InlineKind::Strikethrough => {
            selected.len() >= 4
                && selected.starts_with("~~")
                && selected.ends_with("~~")
                && !selected[2..selected.len() - 2].contains("~~")
        }
    }
}

fn has_star_run_matching(s: &str, pred: impl Fn(usize) -> bool) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'*' {
                i += 1;
            }
            if pred(i - start) {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

fn count_leading(s: &str, byte: u8) -> usize {
    s.bytes().take_while(|&b| b == byte).count()
}

fn count_trailing(s: &str, byte: u8) -> usize {
    s.bytes().rev().take_while(|&b| b == byte).count()
}

fn leading_ws_len(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ' || b == b'\t').count()
}

/// 解析行首 ATX 標題前綴，回傳 `(縮排空格數, 標題層級 1..=6, 含前導空格與單一空白之總長度)`。
fn parse_heading_prefix(line: &str) -> Option<(usize, u8, usize)> {
    let bytes = line.as_bytes();
    let lead = bytes.iter().take_while(|&&b| b == b' ').count();
    if lead > 3 {
        return None;
    }
    let hashes = bytes[lead..].iter().take_while(|&&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after_hashes = lead + hashes;
    if after_hashes == bytes.len() {
        return Some((lead, hashes as u8, after_hashes));
    }
    if matches!(bytes[after_hashes], b' ' | b'\t') {
        return Some((lead, hashes as u8, after_hashes + 1));
    }
    None
}

/// 解析行首清單前綴，回傳 `(清單類型, 縮排長度, 縮排後前綴長度)`。
fn parse_list_prefix(line: &str) -> Option<(ListKind, usize, usize)> {
    let indent = leading_ws_len(line);
    let rest = &line[indent..];

    // 待辦清單須優先於一般項目清單比對
    for bullet in ["- ", "* ", "+ "] {
        if let Some(after_bullet) = rest.strip_prefix(bullet) {
            for box_with_sp in ["[ ] ", "[x] ", "[X] "] {
                if after_bullet.starts_with(box_with_sp) {
                    return Some((ListKind::Task, indent, bullet.len() + box_with_sp.len()));
                }
            }
            if matches!(after_bullet, "[ ]" | "[x]" | "[X]") {
                return Some((ListKind::Task, indent, bullet.len() + after_bullet.len()));
            }
            return Some((ListKind::Bullet, indent, bullet.len()));
        }
    }

    // 編號清單：`1. ` 或 `1) `
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let after_digits = &rest[digits..];
        if after_digits.starts_with(". ") || after_digits.starts_with(") ") {
            return Some((ListKind::Numbered, indent, digits + 2));
        }
    }

    None
}

/// 解析行首引用前綴，回傳 `(縮排空格數, 縮排後前綴長度)`。
fn parse_quote_prefix(line: &str) -> Option<(usize, usize)> {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    if rest.starts_with("> ") {
        Some((indent, 2))
    } else if rest.starts_with('>') {
        Some((indent, 1))
    } else {
        None
    }
}

fn selected_line_block(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    let block_start = text[..sel_start].rfind('\n').map_or(0, |pos| pos + 1);
    let effective_end = if sel_end > sel_start && text.as_bytes()[sel_end - 1] == b'\n' {
        sel_end - 1
    } else {
        sel_end
    };
    let block_end = text[effective_end..]
        .find('\n')
        .map_or(text.len(), |rel| effective_end + rel);
    (block_start, block_end)
}

fn apply_line_edits(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    build_edits: impl FnOnce(&[&str]) -> Vec<LineEdit>,
) -> Edit {
    let (block_start, block_end) = selected_line_block(text, sel_start, sel_end);
    let old_block = &text[block_start..block_end];
    let lines: Vec<&str> = old_block.split('\n').collect();
    let edits = build_edits(&lines);

    let mut new_block = String::with_capacity(old_block.len() + lines.len() * 6);
    let mut old_line_start = 0usize;
    let mut mapped_start_in_block: Option<usize> = None;
    let mut mapped_end_in_block: Option<usize> = None;

    let rel_sel_start = sel_start - block_start;
    let rel_sel_end = sel_end - block_start;

    for (idx, (line, edit)) in lines.iter().zip(edits.iter()).enumerate() {
        if idx > 0 {
            new_block.push('\n');
        }
        let new_line_start = new_block.len();
        let old_line_end = old_line_start + line.len();

        new_block.push_str(&line[..edit.indent]);
        new_block.push_str(&edit.new_prefix);
        new_block.push_str(&line[edit.indent + edit.old_prefix_len..]);

        if mapped_start_in_block.is_none() && rel_sel_start <= old_line_end {
            mapped_start_in_block = Some(map_pos_in_line(
                rel_sel_start,
                old_line_start,
                new_line_start,
                edit,
            ));
        }
        if mapped_end_in_block.is_none() && rel_sel_end <= old_line_end {
            mapped_end_in_block = Some(map_pos_in_line(
                rel_sel_end,
                old_line_start,
                new_line_start,
                edit,
            ));
        }

        old_line_start = old_line_end + 1;
    }

    let base_u16 = utf8_to_utf16(text, block_start);
    let new_block_u16 = utf8_to_utf16(&new_block, new_block.len());

    let new_sel_start_u16 = match mapped_start_in_block {
        Some(rel) => base_u16 + utf8_to_utf16(&new_block, rel),
        None => {
            let extra = &text[block_end..sel_start];
            base_u16 + new_block_u16 + utf8_to_utf16(extra, extra.len())
        }
    };
    let new_sel_end_u16 = match mapped_end_in_block {
        Some(rel) => base_u16 + utf8_to_utf16(&new_block, rel),
        None => {
            let extra = &text[block_end..sel_end];
            base_u16 + new_block_u16 + utf8_to_utf16(extra, extra.len())
        }
    };

    make_minimal_edit(
        text,
        block_start,
        block_end,
        new_block,
        new_sel_start_u16,
        new_sel_end_u16,
    )
}

fn map_pos_in_line(
    rel_pos: usize,
    old_line_start: usize,
    new_line_start: usize,
    edit: &LineEdit,
) -> usize {
    let col = rel_pos - old_line_start;
    if col < edit.indent {
        new_line_start + col
    } else if col >= edit.indent + edit.old_prefix_len {
        new_line_start
            + edit.indent
            + edit.new_prefix.len()
            + (col - edit.indent - edit.old_prefix_len)
    } else {
        new_line_start + edit.indent + edit.new_prefix.len()
    }
}

fn apply_heading(text: &str, sel_start: usize, sel_end: usize, level: u8) -> Edit {
    let target = level.min(6);
    apply_line_edits(text, sel_start, sel_end, |lines| {
        let remove_all = target == 0
            || lines
                .iter()
                .all(|l| parse_heading_prefix(l).is_some_and(|(_, lvl, _)| lvl == target));

        lines
            .iter()
            .map(|line| {
                if remove_all {
                    if let Some((lead, _, total_len)) = parse_heading_prefix(line) {
                        LineEdit {
                            indent: lead,
                            old_prefix_len: total_len - lead,
                            new_prefix: String::new(),
                        }
                    } else {
                        LineEdit {
                            indent: 0,
                            old_prefix_len: 0,
                            new_prefix: String::new(),
                        }
                    }
                } else {
                    let prefix = format!("{} ", "#".repeat(usize::from(target)));
                    if let Some((lead, _, total_len)) = parse_heading_prefix(line) {
                        LineEdit {
                            indent: lead,
                            old_prefix_len: total_len - lead,
                            new_prefix: prefix,
                        }
                    } else {
                        LineEdit {
                            indent: 0,
                            old_prefix_len: 0,
                            new_prefix: prefix,
                        }
                    }
                }
            })
            .collect()
    })
}

fn apply_list(text: &str, sel_start: usize, sel_end: usize, target_kind: ListKind) -> Edit {
    apply_line_edits(text, sel_start, sel_end, |lines| {
        let all_match = lines
            .iter()
            .all(|l| parse_list_prefix(l).is_some_and(|(k, _, _)| k == target_kind));

        lines
            .iter()
            .enumerate()
            .map(|(idx, line)| {
                if all_match {
                    if let Some((_, indent, old_prefix_len)) = parse_list_prefix(line) {
                        LineEdit {
                            indent,
                            old_prefix_len,
                            new_prefix: String::new(),
                        }
                    } else {
                        LineEdit {
                            indent: 0,
                            old_prefix_len: 0,
                            new_prefix: String::new(),
                        }
                    }
                } else {
                    let new_prefix = match target_kind {
                        ListKind::Bullet => "- ".to_string(),
                        ListKind::Numbered => format!("{}. ", idx + 1),
                        ListKind::Task => "- [ ] ".to_string(),
                    };
                    if let Some((cur_kind, indent, old_len)) = parse_list_prefix(line) {
                        if cur_kind == target_kind && target_kind != ListKind::Numbered {
                            LineEdit {
                                indent,
                                old_prefix_len: 0,
                                new_prefix: String::new(),
                            }
                        } else {
                            LineEdit {
                                indent,
                                old_prefix_len: old_len,
                                new_prefix,
                            }
                        }
                    } else {
                        LineEdit {
                            indent: leading_ws_len(line),
                            old_prefix_len: 0,
                            new_prefix,
                        }
                    }
                }
            })
            .collect()
    })
}

fn apply_quote(text: &str, sel_start: usize, sel_end: usize) -> Edit {
    apply_line_edits(text, sel_start, sel_end, |lines| {
        let all_quoted = lines.iter().all(|l| parse_quote_prefix(l).is_some());

        lines
            .iter()
            .map(|line| {
                if all_quoted {
                    if let Some((indent, old_prefix_len)) = parse_quote_prefix(line) {
                        LineEdit {
                            indent,
                            old_prefix_len,
                            new_prefix: String::new(),
                        }
                    } else {
                        LineEdit {
                            indent: 0,
                            old_prefix_len: 0,
                            new_prefix: String::new(),
                        }
                    }
                } else if parse_quote_prefix(line).is_some() {
                    LineEdit {
                        indent: 0,
                        old_prefix_len: 0,
                        new_prefix: String::new(),
                    }
                } else {
                    LineEdit {
                        indent: 0,
                        old_prefix_len: 0,
                        new_prefix: "> ".to_string(),
                    }
                }
            })
            .collect()
    })
}

fn apply_link(text: &str, sel_start: usize, sel_end: usize) -> Edit {
    let selected = &text[sel_start..sel_end];
    let out = format!("[{selected}]()");
    let cursor_byte = out.len() - 1;
    let base_u16 = utf8_to_utf16(text, sel_start);
    let cursor_u16 = base_u16 + utf8_to_utf16(&out, cursor_byte);

    make_minimal_edit(text, sel_start, sel_end, out, cursor_u16, cursor_u16)
}

fn apply_table(text: &str, sel_start: usize, sel_end: usize, rows: usize, cols: usize) -> Edit {
    let cols = cols.max(1);
    let rows = rows.max(1);

    let need_lead_nl = sel_start > 0 && text.as_bytes()[sel_start - 1] != b'\n';
    let need_trail_nl = sel_end < text.len() && text.as_bytes()[sel_end] != b'\n';

    let mut out = String::new();
    if need_lead_nl {
        out.push('\n');
    }

    let mut first_cell_start = 0usize;
    let mut first_cell_end = 0usize;

    out.push('|');
    for c in 1..=cols {
        out.push(' ');
        if c == 1 {
            first_cell_start = out.len();
        }
        let label = format!("Column {c}");
        out.push_str(&label);
        if c == 1 {
            first_cell_end = out.len();
        }
        out.push_str(" |");
    }
    out.push('\n');

    out.push('|');
    for _ in 0..cols {
        out.push_str(" --- |");
    }

    for _ in 0..rows {
        out.push('\n');
        out.push('|');
        for _ in 0..cols {
            out.push_str("  |");
        }
    }

    if need_trail_nl {
        out.push('\n');
    }

    let base_u16 = utf8_to_utf16(text, sel_start);
    let sel_start_u16 = base_u16 + utf8_to_utf16(&out, first_cell_start);
    let sel_end_u16 = base_u16 + utf8_to_utf16(&out, first_cell_end);

    make_minimal_edit(text, sel_start, sel_end, out, sel_start_u16, sel_end_u16)
}

fn apply_code_block(text: &str, sel_start: usize, sel_end: usize, lang: &str) -> Edit {
    let lang = lang.trim();
    let selected = &text[sel_start..sel_end];
    let had_trailing_nl = selected.ends_with('\n');
    let content = selected.strip_suffix('\n').unwrap_or(selected);

    let need_lead_nl = sel_start > 0 && text.as_bytes()[sel_start - 1] != b'\n';
    let need_trail_nl =
        !had_trailing_nl && sel_end < text.len() && text.as_bytes()[sel_end] != b'\n';

    let mut out = String::new();
    if need_lead_nl {
        out.push('\n');
    }
    let fence = "`".repeat((longest_backtick_run(content) + 1).max(3));
    out.push_str(&fence);
    out.push_str(lang);
    out.push('\n');
    let content_start = out.len();
    out.push_str(content);
    let content_end = out.len();
    out.push('\n');
    out.push_str(&fence);
    if had_trailing_nl || need_trail_nl {
        out.push('\n');
    }

    let base_u16 = utf8_to_utf16(text, sel_start);
    let sel_start_u16 = base_u16 + utf8_to_utf16(&out, content_start);
    let sel_end_u16 = base_u16 + utf8_to_utf16(&out, content_end);

    make_minimal_edit(text, sel_start, sel_end, out, sel_start_u16, sel_end_u16)
}

fn apply_mermaid(text: &str, sel_start: usize, sel_end: usize) -> Edit {
    let need_lead_nl = sel_start > 0 && text.as_bytes()[sel_start - 1] != b'\n';
    let need_trail_nl = sel_end < text.len() && text.as_bytes()[sel_end] != b'\n';

    let mut out = String::new();
    if need_lead_nl {
        out.push('\n');
    }
    out.push_str("```mermaid\n");
    let body_start = out.len();
    out.push_str("flowchart TD\n    A[Start] --> B[End]");
    let body_end = out.len();
    out.push_str("\n```");
    if need_trail_nl {
        out.push('\n');
    }

    let base_u16 = utf8_to_utf16(text, sel_start);
    let sel_start_u16 = base_u16 + utf8_to_utf16(&out, body_start);
    let sel_end_u16 = base_u16 + utf8_to_utf16(&out, body_end);

    make_minimal_edit(text, sel_start, sel_end, out, sel_start_u16, sel_end_u16)
}

/// 偵測檔案開頭 YAML front matter 的結束位元組位置（不含 front matter 時回傳 `0`）。
fn front_matter_end_byte(text: &str) -> usize {
    let bytes = text.as_bytes();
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
        let trimmed = line.strip_suffix('\r').unwrap_or(line);
        if trimmed == "---" || trimmed == "..." {
            return next_pos;
        }
        pos = next_pos;
    }
    0
}

/// 判斷游標是否落在 YAML front matter 或 fenced code block（含圍欄行）內部。
fn in_front_matter_or_fenced_code(text: &str, cursor: usize) -> bool {
    let fm_end = front_matter_end_byte(text);
    if fm_end > 0 && cursor < fm_end {
        return true;
    }

    let mut active_fence: Option<(u8, usize)> = None;
    let mut pos = fm_end;

    while pos < text.len() {
        let rest = &text[pos..];
        let (raw_line, line_end_with_nl) = match rest.find('\n') {
            Some(idx) => (&rest[..idx], pos + idx + 1),
            None => (rest, text.len()),
        };
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let line_end_no_nl = pos + line.len();
        let cursor_on_line = cursor >= pos && cursor <= line_end_no_nl;

        if let Some((fence_ch, fence_len)) = active_fence {
            if cursor_on_line {
                return true;
            }
            if is_closing_fence(line, fence_ch, fence_len) {
                active_fence = None;
            }
        } else if let Some(fence) = parse_opening_fence(line) {
            if cursor_on_line {
                return true;
            }
            active_fence = Some(fence);
        } else if cursor_on_line {
            return false;
        }

        if pos > cursor {
            break;
        }
        pos = line_end_with_nl;
    }

    active_fence.is_some()
}

fn parse_opening_fence(line: &str) -> Option<(u8, usize)> {
    let bytes = line.as_bytes();
    let lead = bytes.iter().take_while(|&&b| b == b' ').count();
    if lead > 3 || lead >= bytes.len() {
        return None;
    }
    let ch = bytes[lead];
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = bytes[lead..].iter().take_while(|&&b| b == ch).count();
    if count < 3 {
        return None;
    }
    if ch == b'`' && line[lead + count..].contains('`') {
        return None;
    }
    Some((ch, count))
}

fn is_closing_fence(line: &str, fence_ch: u8, min_len: usize) -> bool {
    let bytes = line.as_bytes();
    let lead = bytes.iter().take_while(|&&b| b == b' ').count();
    if lead > 3 || lead >= bytes.len() {
        return false;
    }
    let count = bytes[lead..].iter().take_while(|&&b| b == fence_ch).count();
    if count < min_len {
        return false;
    }
    bytes[lead + count..]
        .iter()
        .all(|&b| b == b' ' || b == b'\t')
}

struct CodeSpan {
    open_start: usize,
    open_end: usize,
    close_start: usize,
    close_end: usize,
}

struct DelimRun {
    ch: u8,
    start: usize,
    len: usize,
    can_open: bool,
    can_close: bool,
}

fn is_ws_or_none(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(ch) => ch.is_whitespace(),
    }
}

fn is_ascii_punct_some(c: Option<char>) -> bool {
    match c {
        None => false,
        Some(ch) => ch.is_ascii_punctuation(),
    }
}

/// 掃描單行文字中的行內程式碼、粗體、斜體與刪除線，並判斷 `col` 是否落於其中。
fn detect_inline_state(content: &str, col: usize, state: &mut FormatState) {
    let bytes = content.as_bytes();

    // 第一階段：掃描所有行內程式碼區段（優先權最高，內部不解析其他標記）
    let mut code_spans: Vec<CodeSpan> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            let run_start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let run_len = i - run_start;

            // 尋找同長度的閉合反引號
            let mut j = i;
            let mut found_close = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let close_start = j;
                    while j < bytes.len() && bytes[j] == b'`' {
                        j += 1;
                    }
                    if j - close_start == run_len {
                        found_close = Some((close_start, j));
                        break;
                    }
                } else {
                    j += 1;
                }
            }

            if let Some((close_start, close_end)) = found_close {
                code_spans.push(CodeSpan {
                    open_start: run_start,
                    open_end: i,
                    close_start,
                    close_end,
                });
                i = close_end;
            } else if run_len == 2 && col == run_start + 1 {
                // 空的成對反引號 `` `|` ``
                code_spans.push(CodeSpan {
                    open_start: run_start,
                    open_end: run_start + 1,
                    close_start: run_start + 1,
                    close_end: run_start + 2,
                });
            }
        } else {
            i += 1;
        }
    }

    for cs in &code_spans {
        if cs.open_end <= col && col <= cs.close_start {
            state.inline_code = true;
            break;
        }
    }

    // 第二階段：收集程式碼區段以外的 `*`、`_`、`~~` 標記列
    let mut runs: Vec<DelimRun> = Vec::new();
    let mut code_idx = 0usize;
    let mut pos = 0usize;
    while pos < bytes.len() {
        while code_idx < code_spans.len() && code_spans[code_idx].close_end <= pos {
            code_idx += 1;
        }
        if code_idx < code_spans.len() && pos >= code_spans[code_idx].open_start {
            pos = code_spans[code_idx].close_end;
            continue;
        }
        if bytes[pos] == b'\\' && pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_punctuation() {
            pos += 2;
            continue;
        }

        let b = bytes[pos];
        if b == b'*' || b == b'_' || b == b'~' {
            let run_start = pos;
            while pos < bytes.len() && bytes[pos] == b {
                pos += 1;
            }
            let run_len = pos - run_start;
            if b == b'~' && run_len < 2 {
                continue;
            }

            let prev_char = content[..run_start].chars().next_back();
            let next_char = content[pos..].chars().next();
            let prev_ws = is_ws_or_none(prev_char);
            let next_ws = is_ws_or_none(next_char);
            let prev_punct = is_ascii_punct_some(prev_char);
            let next_punct = is_ascii_punct_some(next_char);

            let left_flanking = !next_ws && (!next_punct || prev_ws || prev_punct);
            let right_flanking = !prev_ws && (!prev_punct || next_ws || next_punct);

            let (can_open, can_close) = if b == b'_' {
                (
                    left_flanking && (!right_flanking || prev_punct),
                    right_flanking && (!left_flanking || next_punct),
                )
            } else {
                (left_flanking, right_flanking)
            };

            runs.push(DelimRun {
                ch: b,
                start: run_start,
                len: run_len,
                can_open,
                can_close,
            });
        } else {
            pos += 1;
        }
    }

    // 第三階段：依 CommonMark 規則由左至右配對閉合與開啟標記
    for closer_idx in 0..runs.len() {
        loop {
            let ch = runs[closer_idx].ch;
            let min_needed = if ch == b'~' { 2 } else { 1 };
            if !runs[closer_idx].can_close || runs[closer_idx].len < min_needed {
                break;
            }

            let mut opener_opt = None;
            let mut j = closer_idx;
            while j > 0 {
                j -= 1;
                let op = &runs[j];
                if op.ch == ch && op.can_open && op.len >= min_needed {
                    opener_opt = Some(j);
                    break;
                }
            }

            let Some(opener_idx) = opener_opt else {
                break;
            };

            let both_double = runs[opener_idx].len >= 2 && runs[closer_idx].len >= 2;
            let use_len = if ch == b'~' || both_double { 2 } else { 1 };

            let open_end = runs[opener_idx].start + runs[opener_idx].len;
            let close_start = runs[closer_idx].start;

            runs[opener_idx].len -= use_len;
            runs[closer_idx].start += use_len;
            runs[closer_idx].len -= use_len;

            for mid in &mut runs[opener_idx + 1..closer_idx] {
                mid.len = 0;
            }

            if open_end <= col && col <= close_start {
                if ch == b'~' {
                    state.strikethrough = true;
                } else if use_len == 2 {
                    state.bold = true;
                } else {
                    state.italic = true;
                }
            }
        }
    }

    // 第四階段：偵測游標位於剛插入的成對空標記正中央（例如 `**|**`、`*|*`、`***|***`、`~~|~~`）
    for run in &runs {
        if run.len >= 2 && run.start < col && col < run.start + run.len {
            let left = col - run.start;
            let right = (run.start + run.len) - col;
            if run.ch == b'~' {
                if left >= 2 && right >= 2 {
                    state.strikethrough = true;
                }
            } else {
                if left >= 2 && right >= 2 {
                    state.bold = true;
                }
                if left % 2 == 1 && right % 2 == 1 {
                    state.italic = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply_edit(text: &str, edit: &Edit) -> String {
        let start = utf16_to_utf8(text, edit.range.start);
        let end = utf16_to_utf8(text, edit.range.end);
        let mut out = String::with_capacity(text.len() - (end - start) + edit.new_text.len());
        out.push_str(&text[..start]);
        out.push_str(&edit.new_text);
        out.push_str(&text[end..]);
        out
    }

    fn slice_utf16(text: &str, range: Range<u32>) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[range.start as usize..range.end as usize])
            .expect("UTF-16 範圍不可切斷 surrogate pair")
    }

    fn run(text: &str, sel: Range<u32>, cmd: Command) -> (String, Edit) {
        let edit = apply(text, sel, cmd);
        let next = apply_edit(text, &edit);
        (next, edit)
    }

    #[test]
    fn code_delimiters_preserve_backticks_and_padding() {
        for content in ["a`b", "`", "``x", "x``", " a`b ", "中文🦀`x", "  "] {
            let doc = format!("prefix {content} suffix");
            let end = 7 + utf8_to_utf16(content, content.len());
            let (wrapped, edit) = run(&doc, 7..end, Command::InlineCode);
            assert_eq!(slice_utf16(&wrapped, edit.new_selection.clone()), content);
            let (restored, _) = run(&wrapped, edit.new_selection, Command::InlineCode);
            assert_eq!(restored, doc);
        }
        let (plain, _) = run("`` a`b ``", 0..9, Command::InlineCode);
        assert_eq!(plain, "a`b");
        let content = "before\n```\nafter";
        let (wrapped, edit) = run(
            content,
            0..utf8_to_utf16(content, content.len()),
            Command::CodeBlock { lang: "md".into() },
        );
        assert_eq!(wrapped, "````md\nbefore\n```\nafter\n````");
        assert_eq!(slice_utf16(&wrapped, edit.new_selection), content);
    }

    #[test]
    fn utf16_utf8_roundtrip_with_cjk_and_emoji() {
        let s = "A中🦀B";
        // 'A'(1u16), '中'(1u16), '🦀'(2u16), 'B'(1u16)
        assert_eq!(utf16_to_utf8(s, 0), 0);
        assert_eq!(utf16_to_utf8(s, 1), 1);
        assert_eq!(utf16_to_utf8(s, 2), 4);
        // 落在 surrogate pair 中間時向下對齊至字元起始
        assert_eq!(utf16_to_utf8(s, 3), 4);
        assert_eq!(utf16_to_utf8(s, 4), 8);
        assert_eq!(utf16_to_utf8(s, 5), 9);
        assert_eq!(utf16_to_utf8(s, 99), 9);

        for (byte_idx, _) in s.char_indices() {
            let u16_pos = utf8_to_utf16(s, byte_idx);
            assert_eq!(utf16_to_utf8(s, u16_pos), byte_idx);
        }
    }

    #[test]
    fn architecture_6_2_minimal_bold_example() {
        // ARCHITECTURE 6.2：替換範圍 (10, 15)、新文字 "**hello**"、新選取範圍 (12, 17)
        let doc = "0123456789hello world";
        let (after, edit) = run(doc, 10..15, Command::Bold);
        assert_eq!(edit.range, 10..15);
        assert_eq!(edit.new_text, "**hello**");
        assert_eq!(edit.new_selection, 12..17);
        assert_eq!(after, "0123456789**hello** world");

        // 再套用一次即取消粗體並回到原始文字與選取範圍
        let (restored, edit2) = run(&after, edit.new_selection, Command::Bold);
        assert_eq!(edit2.range, 10..19);
        assert_eq!(edit2.new_text, "hello");
        assert_eq!(edit2.new_selection, 10..15);
        assert_eq!(restored, doc);
    }

    #[test]
    fn inline_commands_toggle_roundtrips_selection_and_empty() {
        let cmds = [
            (Command::Bold, "**", "****"),
            (Command::Italic, "*", "**"),
            (Command::Strikethrough, "~~", "~~~~"),
            (Command::InlineCode, "`", "``"),
        ];

        for (cmd, marker, empty_pair) in cmds {
            // 1. 有選取文字：加上再取消
            let doc = "prefix hello suffix";
            let (wrapped, e1) = run(doc, 7..12, cmd.clone());
            assert_eq!(wrapped, format!("prefix {marker}hello{marker} suffix"));
            assert_eq!(slice_utf16(&wrapped, e1.new_selection.clone()), "hello");
            // 確認為最小替換範圍（未動到前後文）
            assert!(e1.range.start >= 7 && e1.range.end <= 12);

            let (unwrapped, e2) = run(&wrapped, e1.new_selection, cmd.clone());
            assert_eq!(unwrapped, doc);
            assert_eq!(e2.new_selection, 7..12);

            // 2. 選取範圍本身包含標記：直接移除標記
            let full_len = (5 + 2 * marker.len()) as u32;
            let (stripped, e3) = run(&wrapped, 7..(7 + full_len), cmd.clone());
            assert_eq!(stripped, doc);
            assert_eq!(e3.new_selection, 7..12);

            // 3. 空選取：插入成對標記且游標在中間，再按一次移除
            let (inserted, e4) = run("ab", 1..1, cmd.clone());
            assert_eq!(inserted, format!("a{empty_pair}b"));
            let mid = 1 + marker.len() as u32;
            assert_eq!(e4.new_selection, mid..mid);

            let (reverted, e5) = run(&inserted, e4.new_selection, cmd);
            assert_eq!(reverted, "ab");
            assert_eq!(e5.new_selection, 1..1);
        }
    }

    #[test]
    fn bold_and_italic_combine_without_interference() {
        let doc = "hello";
        // 先粗體再斜體 -> ***hello***
        let (bolded, e1) = run(doc, 0..5, Command::Bold);
        assert_eq!(bolded, "**hello**");
        let (both, e2) = run(&bolded, e1.new_selection, Command::Italic);
        assert_eq!(both, "***hello***");
        assert_eq!(slice_utf16(&both, e2.new_selection.clone()), "hello");

        // 取消斜體 -> 回到 **hello**
        let (only_bold, e3) = run(&both, e2.new_selection.clone(), Command::Italic);
        assert_eq!(only_bold, "**hello**");
        assert_eq!(slice_utf16(&only_bold, e3.new_selection), "hello");

        // 從 ***hello*** 取消粗體 -> 回到 *hello*
        let (only_italic, e4) = run(&both, e2.new_selection, Command::Bold);
        assert_eq!(only_italic, "*hello*");
        assert_eq!(slice_utf16(&only_italic, e4.new_selection), "hello");

        // 選取整個 **hello** 後按斜體，應變 ***hello*** 而非錯誤拆掉一顆星
        let (wrapped, _) = run("**hello**", 0..9, Command::Italic);
        assert_eq!(wrapped, "***hello***");
    }

    #[test]
    fn inline_toggle_does_not_corrupt_multiple_wrapped_spans() {
        let doc = "**a** **b**";
        let (res, _) = run(doc, 0..11, Command::Bold);
        assert_eq!(res, "****a** **b****");
    }

    #[test]
    fn heading_set_replace_remove_and_roundtrip() {
        let doc = "第一行\n標題內容\n第三行";
        let line2_start = utf8_to_utf16(doc, "第一行\n".len());
        let line2_end = utf8_to_utf16(doc, "第一行\n標題內容".len());

        // 設定為 H1（應僅插入 "# "，不動其他行）
        let (h1, e1) = run(doc, line2_start..line2_end, Command::Heading(1));
        assert_eq!(h1, "第一行\n# 標題內容\n第三行");
        assert_eq!(e1.range, line2_start..line2_start);
        assert_eq!(e1.new_text, "# ");
        assert_eq!(slice_utf16(&h1, e1.new_selection.clone()), "標題內容");

        // 切換為 H2（取代原本的 `#`）
        let (h2, e2) = run(&h1, e1.new_selection, Command::Heading(2));
        assert_eq!(h2, "第一行\n## 標題內容\n第三行");
        assert_eq!(slice_utf16(&h2, e2.new_selection.clone()), "標題內容");

        // 切換為 H3
        let (h3, e3) = run(&h2, e2.new_selection, Command::Heading(3));
        assert_eq!(h3, "第一行\n### 標題內容\n第三行");

        // Heading(0) 移除標題
        let (plain, e4) = run(&h3, e3.new_selection, Command::Heading(0));
        assert_eq!(plain, doc);
        assert_eq!(e4.new_selection, line2_start..line2_end);

        // 再呼叫 Heading(0) 為無變動
        let (noop, e5) = run(&plain, e4.new_selection.clone(), Command::Heading(0));
        assert_eq!(noop, doc);
        assert!(e5.new_text.is_empty());
        assert_eq!(e5.range.start, e5.range.end);

        // 同層級連續套用兩次應往返還原
        let (once, eo) = run(doc, line2_start..line2_start, Command::Heading(2));
        assert_eq!(once, "第一行\n## 標題內容\n第三行");
        let (twice, et) = run(&once, eo.new_selection, Command::Heading(2));
        assert_eq!(twice, doc);
        assert_eq!(et.new_selection, line2_start..line2_start);
    }

    #[test]
    fn multiline_lists_and_quote_toggle_roundtrips() {
        let doc = "前言\n蘋果\n香蕉\n櫻桃\n結尾";
        let start = utf8_to_utf16(doc, "前言\n".len());
        let end = utf8_to_utf16(doc, "前言\n蘋果\n香蕉\n櫻桃".len());

        // BulletList
        let (bulleted, e1) = run(doc, start..end, Command::BulletList);
        assert_eq!(bulleted, "前言\n- 蘋果\n- 香蕉\n- 櫻桃\n結尾");
        assert!(e1.range.start >= start);
        let (back, e2) = run(&bulleted, e1.new_selection.clone(), Command::BulletList);
        assert_eq!(back, doc);
        assert_eq!(e2.new_selection, start..end);

        // 由 BulletList 直接轉成 NumberedList（應取代 `- ` 而非疊加）
        let (numbered, e3) = run(&bulleted, e1.new_selection, Command::NumberedList);
        assert_eq!(numbered, "前言\n1. 蘋果\n2. 香蕉\n3. 櫻桃\n結尾");
        let (back_num, e4) = run(&numbered, e3.new_selection.clone(), Command::NumberedList);
        assert_eq!(back_num, doc);
        assert_eq!(e4.new_selection, start..end);

        // 由 NumberedList 轉成 TaskList，再取消還原
        let (tasks, e5) = run(&numbered, e3.new_selection, Command::TaskList);
        assert_eq!(tasks, "前言\n- [ ] 蘋果\n- [ ] 香蕉\n- [ ] 櫻桃\n結尾");
        let (back_task, e6) = run(&tasks, e5.new_selection, Command::TaskList);
        assert_eq!(back_task, doc);
        assert_eq!(e6.new_selection, start..end);

        // Quote 多行加上與取消
        let (quoted, e7) = run(doc, start..end, Command::Quote);
        assert_eq!(quoted, "前言\n> 蘋果\n> 香蕉\n> 櫻桃\n結尾");
        let (back_quote, e8) = run(&quoted, e7.new_selection, Command::Quote);
        assert_eq!(back_quote, doc);
        assert_eq!(e8.new_selection, start..end);
    }

    #[test]
    fn partial_list_and_quote_applies_missing_lines_then_toggles_off() {
        let doc = "- [x] 已完成\n未完成";
        let end = utf8_to_utf16(doc, doc.len());
        let (all_tasks, e1) = run(doc, 0..end, Command::TaskList);
        // 既有已勾選項目應保留 `[x]`
        assert_eq!(all_tasks, "- [x] 已完成\n- [ ] 未完成");

        let (plain, _) = run(&all_tasks, e1.new_selection, Command::TaskList);
        assert_eq!(plain, "已完成\n未完成");

        let qdoc = "> 已引用\n未引用";
        let qend = utf8_to_utf16(qdoc, qdoc.len());
        let (all_q, eq1) = run(qdoc, 0..qend, Command::Quote);
        assert_eq!(all_q, "> 已引用\n> 未引用");
        let (no_q, _) = run(&all_q, eq1.new_selection, Command::Quote);
        assert_eq!(no_q, "已引用\n未引用");
    }

    #[test]
    fn selection_ending_with_newline_only_affects_selected_lines() {
        let doc = "line1\nline2\n";
        // 選取 "line1\n"（不含 line2）
        let (after, edit) = run(doc, 0..6, Command::BulletList);
        assert_eq!(after, "- line1\nline2\n");
        let (restored, _) = run(&after, edit.new_selection, Command::BulletList);
        assert_eq!(restored, doc);
    }

    #[test]
    fn link_table_codeblock_and_mermaid_commands() {
        // 1. Link（有選取文字與空選取）
        let doc = "看 文件 這裡";
        let s = utf8_to_utf16(doc, "看 ".len());
        let e = utf8_to_utf16(doc, "看 文件".len());
        let (linked, el) = run(doc, s..e, Command::Link);
        assert_eq!(linked, "看 [文件]() 這裡");
        // 游標應停在 `()` 中間
        let expected_cursor = utf8_to_utf16(&linked, "看 [文件](".len());
        assert_eq!(el.new_selection, expected_cursor..expected_cursor);

        let (empty_link, el2) = run("", 0..0, Command::Link);
        assert_eq!(empty_link, "[]()");
        assert_eq!(el2.new_selection, 3..3);

        // 2. Table 範本
        let (table, et) = run("", 0..0, Command::Table { rows: 2, cols: 3 });
        let expected_table =
            "| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |";
        assert_eq!(table, expected_table);
        assert_eq!(slice_utf16(&table, et.new_selection), "Column 1");

        // 3. CodeBlock（獨立行圍欄）
        let (cb_full, ec1) = run(
            "fn main() {}",
            0..12,
            Command::CodeBlock {
                lang: "rust".to_string(),
            },
        );
        assert_eq!(cb_full, "```rust\nfn main() {}\n```");
        assert_eq!(slice_utf16(&cb_full, ec1.new_selection), "fn main() {}");

        let (cb_inline, ec2) = run(
            "前 code 後",
            2..6,
            Command::CodeBlock {
                lang: "py".to_string(),
            },
        );
        assert_eq!(cb_inline, "前 \n```py\ncode\n```\n 後");
        assert_eq!(slice_utf16(&cb_inline, ec2.new_selection), "code");

        let (cb_empty, ec3) = run(
            "",
            0..0,
            Command::CodeBlock {
                lang: String::new(),
            },
        );
        assert_eq!(cb_empty, "```\n\n```");
        assert_eq!(ec3.new_selection, 4..4);

        // 4. Mermaid 範本
        let (mm, em) = run("", 0..0, Command::Mermaid);
        let mm_body = "flowchart TD\n    A[Start] --> B[End]";
        assert_eq!(mm, format!("```mermaid\n{mm_body}\n```"));
        assert_eq!(slice_utf16(&mm, em.new_selection), mm_body);

        let (mm_mid, _) = run("前言", 2..2, Command::Mermaid);
        assert_eq!(mm_mid, format!("前言\n```mermaid\n{mm_body}\n```"));
    }

    #[test]
    fn chinese_and_emoji_utf16_selections() {
        let doc = "😀 前言 🦀你好世界🚀 結尾";
        let start = utf8_to_utf16(doc, "😀 前言 ".len());
        let end = utf8_to_utf16(doc, "😀 前言 🦀你好世界🚀".len());
        assert_eq!(slice_utf16(doc, start..end), "🦀你好世界🚀");

        // Bold 加上與取消（UTF-16 偏移含多個 surrogate pairs）
        let (bolded, e1) = run(doc, start..end, Command::Bold);
        assert_eq!(bolded, "😀 前言 **🦀你好世界🚀** 結尾");
        assert_eq!(
            slice_utf16(&bolded, e1.new_selection.clone()),
            "🦀你好世界🚀"
        );
        assert_eq!(e1.range, start..end);

        let (restored, e2) = run(&bolded, e1.new_selection, Command::Bold);
        assert_eq!(restored, doc);
        assert_eq!(e2.new_selection, start..end);

        // Link 含中文與 emoji，游標位置須精確落在 `()` 內
        let (linked, el) = run(doc, start..end, Command::Link);
        assert_eq!(linked, "😀 前言 [🦀你好世界🚀]() 結尾");
        let after_paren = utf8_to_utf16(&linked, "😀 前言 [🦀你好世界🚀](".len());
        assert_eq!(el.new_selection, after_paren..after_paren);

        // 選取落在 surrogate pair 中間時不會 panic
        let (safe, _) = run("🦀", 1..1, Command::Italic);
        assert_eq!(safe, "**🦀");
    }

    #[test]
    fn format_state_detects_block_and_inline_formats() {
        // 1. 標題＋粗體＋斜體＋emoji
        let line1 = "## 標題 **粗體🦀 *粗斜* 尾** ~~刪除~~ `code`";
        let c_title = utf8_to_utf16(line1, "## 標".len());
        assert_eq!(
            format_state(line1, c_title),
            FormatState {
                heading: 2,
                ..Default::default()
            }
        );

        let c_bold = utf8_to_utf16(line1, "## 標題 **粗體🦀".len());
        assert_eq!(
            format_state(line1, c_bold),
            FormatState {
                heading: 2,
                bold: true,
                ..Default::default()
            }
        );

        let c_both = utf8_to_utf16(line1, "## 標題 **粗體🦀 *粗".len());
        assert_eq!(
            format_state(line1, c_both),
            FormatState {
                heading: 2,
                bold: true,
                italic: true,
                ..Default::default()
            }
        );

        let c_strike = utf8_to_utf16(line1, "## 標題 **粗體🦀 *粗斜* 尾** ~~刪".len());
        assert_eq!(
            format_state(line1, c_strike),
            FormatState {
                heading: 2,
                strikethrough: true,
                ..Default::default()
            }
        );

        let c_code = utf8_to_utf16(line1, "## 標題 **粗體🦀 *粗斜* 尾** ~~刪除~~ `co".len());
        assert_eq!(
            format_state(line1, c_code),
            FormatState {
                heading: 2,
                inline_code: true,
                ..Default::default()
            }
        );

        // 2. 清單與引用組合
        assert_eq!(
            format_state("- 項目", 3),
            FormatState {
                list: Some(ListKind::Bullet),
                ..Default::default()
            }
        );
        assert_eq!(
            format_state("1. 編號", 4),
            FormatState {
                list: Some(ListKind::Numbered),
                ..Default::default()
            }
        );
        assert_eq!(
            format_state("- [x] 待辦", 7),
            FormatState {
                list: Some(ListKind::Task),
                ..Default::default()
            }
        );
        let q_list = "> - **引用清單**";
        assert_eq!(
            format_state(q_list, utf8_to_utf16(q_list, "> - **引".len())),
            FormatState {
                bold: true,
                list: Some(ListKind::Bullet),
                quote: true,
                ..Default::default()
            }
        );

        // 3. 空成對標記中間（剛按下工具列按鈕後）
        assert!(format_state("****", 2).bold);
        assert!(!format_state("****", 2).italic);
        assert!(format_state("**", 1).italic);
        assert!(!format_state("**", 1).bold);
        assert!(format_state("******", 3).bold);
        assert!(format_state("******", 3).italic);
        assert!(format_state("a ~~~~", 4).strikethrough);
        assert!(format_state("``", 1).inline_code);

        // 4. 行內程式碼內的 `**` 不應誤判為粗體，且 `foo_bar_baz` 不應誤判為斜體
        let code_stars = "`not **bold**` foo_bar_baz";
        let st_code = format_state(code_stars, 9);
        assert!(st_code.inline_code);
        assert!(!st_code.bold);
        assert!(!format_state(code_stars, 20).italic);

        // 5. front matter 與 fenced code block 內不應誤判標題或引用
        let doc =
            "---\ntitle: # not heading\n---\n\n```python\n# comment\n> not quote\n```\n# 真標題";
        let in_fm = utf8_to_utf16(doc, "---\ntitle: # not".len());
        assert_eq!(format_state(doc, in_fm), FormatState::default());

        let in_cb = utf8_to_utf16(
            doc,
            "---\ntitle: # not heading\n---\n\n```python\n# com".len(),
        );
        assert_eq!(format_state(doc, in_cb), FormatState::default());

        let real_h = utf8_to_utf16(doc, doc.len());
        assert_eq!(
            format_state(doc, real_h),
            FormatState {
                heading: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn minimal_edit_never_rewrites_whole_document() {
        let doc = "# 第一段\n\n這是一段很長的正文，包含中文與 🦀 emoji。\n\n第三段內容。\n";
        let total_u16 = utf8_to_utf16(doc, doc.len());
        let target_start = utf8_to_utf16(doc, "# 第一段\n\n這是一段很長的正文，包含".len());
        let target_end = utf8_to_utf16(doc, "# 第一段\n\n這是一段很長的正文，包含中文".len());

        let cmds = [
            Command::Bold,
            Command::Italic,
            Command::Strikethrough,
            Command::InlineCode,
            Command::Heading(2),
            Command::BulletList,
            Command::NumberedList,
            Command::TaskList,
            Command::Quote,
            Command::Link,
            Command::Table { rows: 1, cols: 2 },
            Command::CodeBlock {
                lang: "rust".to_string(),
            },
            Command::Mermaid,
        ];

        for cmd in cmds {
            let edit = apply(doc, target_start..target_end, cmd);
            assert!(
                edit.range.end - edit.range.start < total_u16,
                "範圍過大：{edit:?}"
            );
            // 確認替換結果為合法 UTF-8 且新選取不切斷 surrogate pair
            let next = apply_edit(doc, &edit);
            let _ = slice_utf16(&next, edit.new_selection);
        }
    }
}
