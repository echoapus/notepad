//! B｜編輯與渲染：編輯模式上色區段，UTF-16 位置（ARCHITECTURE 3.1、6.1）

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

pub use notepad_codehl::{Color as CodeColor, Style as CodeStyle};
pub use notepad_theme::Theme;

/// 編輯模式上色區段的語法樣式類型（對應 ARCHITECTURE 3.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StyleKind {
    /// 標題內容（層級 `1..=6`），粗體並依層級放大字級。
    Heading(u8),
    /// 粗體文字（`**text**`、`__text__`）。
    Strong,
    /// 斜體文字（`*text*`、`_text_`）。
    Emphasis,
    /// 刪除線文字（`~~text~~`）。
    Strikethrough,
    /// 行內程式碼（`` `code` ``），等寬字型與淡底色。
    InlineCode,
    /// 程式碼區塊背景與等寬字型區域（一般程式碼區塊）。
    CodeBlock,
    /// 程式碼區塊內由 `notepad-codehl` 產生的程式語法上色區段。
    CodeToken(CodeStyle),
    /// Mermaid 流程圖區塊（等寬字型與專屬底色，不交由 `codehl` 上色）。
    MermaidBlock,
    /// 連結或圖片的顯示文字（`[文字](url)`、`![替代文字](path)`）。
    LinkText,
    /// 連結或圖片的目標網址或路徑（淡色）。
    LinkUrl,
    /// 清單項目符號（`-`、`*`、`+`、`1.`、`1)`），強調色。
    ListMarker,
    /// 待辦清單核取方塊（`[ ]`、`[x]`），強調色。
    TaskMarker { checked: bool },
    /// 引用區塊（`> 引用`），斜體、灰色。
    Blockquote,
    /// 表格區域（等寬字型）。
    Table,
    /// 表格欄位分隔符號 `|`（淡色）。
    TablePipe,
    /// 檔案開頭的 YAML front matter 區塊（整塊淡色、較小字級）。
    FrontMatter,
    /// 水平分隔線（`---`、`***`、`___`）。
    HorizontalRule,
    /// Markdown 語法符號（`#`、`**`、`*`、`~~`、`` ` ``、`[`、`]`、`![`、`(`、`)`、`>`、圍欄等），淡色。
    SyntaxMarker,
}

/// 單一編輯器上色區段（位置單位為 UTF-16 code unit，半開區間 `[start, end)`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub style: StyleKind,
}

/// 程式碼區塊（或 Mermaid 區塊）的範圍與資訊（位置單位為 UTF-16 code unit）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBox {
    /// 整個區塊起始位置（含開頭圍欄）。
    pub start: u32,
    /// 整個區塊結束位置（含結尾圍欄）。
    pub end: u32,
    /// 程式碼內容起始位置（開頭圍欄換行後）。
    pub content_start: u32,
    /// 程式碼內容結束位置（閉合圍欄所在行的行首，或未閉合區塊的原始結束位置）。
    /// 未閉合區塊的最後一個換行屬於內容，因此可能超過視覺區間的 end。
    pub content_end: u32,
    /// 閉合圍欄第一個符號的位置，未閉合時為 None。
    pub closing_fence_start: Option<u32>,
    /// 語言標記（例如 `"rust"`、`"mermaid"`），未指定時為 `None`。
    pub language: Option<String>,
    /// 是否為 Mermaid 流程圖區塊。
    pub is_mermaid: bool,
}

/// 整份文件的編輯器語法上色結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Highlight {
    pub spans: Vec<Span>,
    pub code_boxes: Vec<CodeBox>,
}

/// 將 UTF-8 位元組偏移量換算為 UTF-16 code unit 偏移量。
///
/// 若 `byte_offset` 超出字串長度，回傳整段字串的 UTF-16 長度；
/// 若落在多字節字元中間，會向下對齊至該字元的起始 UTF-16 位置。
pub fn utf8_to_utf16(text: &str, byte_offset: usize) -> u32 {
    let mut u16_pos: u32 = 0;
    for (idx, ch) in text.char_indices() {
        if idx + ch.len_utf8() > byte_offset {
            return u16_pos;
        }
        u16_pos += ch.len_utf16() as u32;
    }
    u16_pos
}

/// 計算 Markdown 文件的編輯模式語法上色區段與 code box 範圍（皆為 UTF-16 位置）。
///
/// 非 Mermaid 的 fenced code box 內部上色會委派給 `notepad-codehl`，
/// 使用 `theme.syntect_theme` 保持編輯模式與預覽模式配色一致。
pub fn highlight(text: &str, theme: &Theme) -> Highlight {
    highlight_with_syntect_theme(text, &theme.syntect_theme)
}

/// 以指定的 `syntect` 主題名稱計算編輯模式語法上色結果（位置皆為 UTF-16）。
pub fn highlight_with_syntect_theme(text: &str, syntect_theme: &str) -> Highlight {
    if text.is_empty() {
        return Highlight::default();
    }

    let mut state = Highlighter::new(text, syntect_theme);

    let body_start = if let Some((fm_vis_end, fm_next)) = detect_front_matter(text) {
        state.push_byte_span(0, fm_vis_end, StyleKind::FrontMatter);
        fm_next
    } else {
        0
    };

    let body = &text[body_start..];
    if !body.is_empty() {
        let options = Options::ENABLE_TABLES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_WIKILINKS;
        for (event, rel_range) in Parser::new_ext(body, options).into_offset_iter() {
            let abs_range = (rel_range.start + body_start)..(rel_range.end + body_start);
            state.process_event(event, abs_range);
        }
    }

    Highlight {
        spans: state.spans,
        code_boxes: state.code_boxes,
    }
}

/// 單次掃描建立的 UTF-8 位元組位置 → UTF-16 code unit 偏移量對照表。
struct OffsetMap {
    table: Vec<u32>,
}

impl OffsetMap {
    fn new(text: &str) -> Self {
        let mut table = vec![0u32; text.len() + 1];
        let mut u16_pos: u32 = 0;
        for (byte_idx, ch) in text.char_indices() {
            let ch_len = ch.len_utf8();
            for slot in &mut table[byte_idx..byte_idx + ch_len] {
                *slot = u16_pos;
            }
            u16_pos += ch.len_utf16() as u32;
        }
        table[text.len()] = u16_pos;
        Self { table }
    }

    fn map(&self, byte_offset: usize) -> u32 {
        let clamped = byte_offset.min(self.table.len() - 1);
        self.table[clamped]
    }
}

struct LinkFrame {
    is_image: bool,
    link_type: LinkType,
    full_range: Range<usize>,
    last_child_end: usize,
    insert_idx: usize,
}

struct CodeBlockState {
    content_start: Option<usize>,
    is_mermaid: bool,
    language: Option<String>,
    chunks: Vec<Range<usize>>,
}

struct TableState {
    start: usize,
    vis_end: usize,
    code_ranges: Vec<Range<usize>>,
}

struct Highlighter<'a> {
    text: &'a str,
    offset_map: OffsetMap,
    syntect_theme: &'a str,
    spans: Vec<Span>,
    code_boxes: Vec<CodeBox>,
    link_stack: Vec<LinkFrame>,
    active_code_block: Option<CodeBlockState>,
    active_table: Option<TableState>,
    blockquote_depth: usize,
}

impl<'a> Highlighter<'a> {
    fn new(text: &'a str, syntect_theme: &'a str) -> Self {
        Self {
            text,
            offset_map: OffsetMap::new(text),
            syntect_theme,
            spans: Vec::new(),
            code_boxes: Vec::new(),
            link_stack: Vec::new(),
            active_code_block: None,
            active_table: None,
            blockquote_depth: 0,
        }
    }

    fn push_byte_span(&mut self, start_byte: usize, end_byte: usize, style: StyleKind) {
        if start_byte >= end_byte {
            return;
        }
        let start = self.offset_map.map(start_byte);
        let end = self.offset_map.map(end_byte);
        if start < end {
            self.spans.push(Span { start, end, style });
        }
    }

    fn insert_byte_span(
        &mut self,
        insert_idx: usize,
        start_byte: usize,
        end_byte: usize,
        style: StyleKind,
    ) {
        if start_byte >= end_byte {
            return;
        }
        let start = self.offset_map.map(start_byte);
        let end = self.offset_map.map(end_byte);
        if start < end {
            let idx = insert_idx.min(self.spans.len());
            self.spans.insert(idx, Span { start, end, style });
        }
    }

    fn process_event(&mut self, event: Event<'_>, range: Range<usize>) {
        if !matches!(event, Event::End(TagEnd::Link | TagEnd::Image)) {
            if let Some(frame) = self.link_stack.last_mut() {
                frame.last_child_end = frame.last_child_end.max(range.end);
            }
        }

        match event {
            Event::Start(tag) => self.handle_start(tag, range),
            Event::End(tag_end) => self.handle_end(tag_end, range),
            Event::Text(_) => {
                if let Some(cb) = self.active_code_block.as_mut() {
                    if range.start < range.end {
                        cb.chunks.push(range);
                    }
                }
            }
            Event::Code(_) => self.handle_inline_code(range),
            Event::Rule => {
                let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
                self.push_byte_span(range.start, vis_end, StyleKind::HorizontalRule);
            }
            Event::TaskListMarker(checked) => self.handle_task_marker(checked, range),
            Event::InlineHtml(_)
            | Event::Html(_)
            | Event::FootnoteReference(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {}
        }
    }

    fn handle_start(&mut self, tag: Tag<'_>, range: Range<usize>) {
        match tag {
            Tag::Heading { level, .. } => self.handle_heading(level, range),
            Tag::Strong => self.handle_delimited_inline(range, StyleKind::Strong),
            Tag::Emphasis => self.handle_delimited_inline(range, StyleKind::Emphasis),
            Tag::Strikethrough => self.handle_delimited_inline(range, StyleKind::Strikethrough),
            Tag::Link { link_type, .. } => {
                self.link_stack.push(LinkFrame {
                    is_image: false,
                    link_type,
                    full_range: range,
                    last_child_end: 0,
                    insert_idx: self.spans.len(),
                });
            }
            Tag::Image { link_type, .. } => {
                self.link_stack.push(LinkFrame {
                    is_image: true,
                    link_type,
                    full_range: range,
                    last_child_end: 0,
                    insert_idx: self.spans.len(),
                });
            }
            Tag::Item => self.handle_list_item(range),
            Tag::BlockQuote(_) => {
                if self.blockquote_depth == 0 {
                    self.handle_outer_blockquote(range);
                }
                self.blockquote_depth += 1;
            }
            Tag::Table(_) => {
                let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
                self.push_byte_span(range.start, vis_end, StyleKind::Table);
                self.active_table = Some(TableState {
                    start: range.start,
                    vis_end,
                    code_ranges: Vec::new(),
                });
            }
            Tag::CodeBlock(kind) => self.handle_code_block_start(kind, range),
            Tag::Paragraph
            | Tag::HtmlBlock
            | Tag::List(_)
            | Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::TableHead
            | Tag::TableRow
            | Tag::TableCell
            | Tag::Superscript
            | Tag::Subscript
            | Tag::MetadataBlock(_) => {}
        }
    }

    fn handle_end(&mut self, tag_end: TagEnd, range: Range<usize>) {
        match tag_end {
            TagEnd::Link | TagEnd::Image => {
                if let Some(frame) = self.link_stack.pop() {
                    let child_end = frame.full_range.end;
                    self.handle_link_end(frame);
                    if let Some(parent) = self.link_stack.last_mut() {
                        parent.last_child_end = parent.last_child_end.max(child_end);
                    }
                }
            }
            TagEnd::BlockQuote(_) => {
                self.blockquote_depth = self.blockquote_depth.saturating_sub(1);
            }
            TagEnd::Table => {
                if let Some(table) = self.active_table.take() {
                    self.handle_table_end(table);
                }
            }
            TagEnd::CodeBlock => {
                if let Some(cb) = self.active_code_block.take() {
                    self.handle_code_block_end(cb, range);
                }
            }
            _ => {}
        }
    }

    fn handle_heading(&mut self, level: HeadingLevel, range: Range<usize>) {
        let level_num = heading_level_to_u8(level);
        let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
        if range.start >= vis_end {
            return;
        }
        let slice = &self.text[range.start..vis_end];
        let lead_ws = slice
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        let hash_start = range.start + lead_ws;
        let hash_count = slice[lead_ws..].bytes().take_while(|&b| b == b'#').count();

        if hash_count > 0 && hash_count == usize::from(level_num) {
            // ATX 標題（例如 `# 標題` 或 `## 標題 ##`）
            self.push_byte_span(range.start, vis_end, StyleKind::Heading(level_num));
            self.push_byte_span(hash_start, hash_start + hash_count, StyleKind::SyntaxMarker);

            // 若行尾有選擇性的閉合 `#` 符號（前方須為空白），一併標記為淡色
            let after_open = hash_start + hash_count;
            let trail_ws = self.text[after_open..vis_end]
                .bytes()
                .rev()
                .take_while(|&b| b == b' ' || b == b'\t')
                .count();
            let trimmed_end = vis_end - trail_ws;
            let close_hashes = self.text[after_open..trimmed_end]
                .bytes()
                .rev()
                .take_while(|&b| b == b'#')
                .count();
            if close_hashes > 0 {
                let close_start = trimmed_end - close_hashes;
                let preceded_by_space = close_start == after_open
                    || matches!(self.text.as_bytes()[close_start - 1], b' ' | b'\t');
                if preceded_by_space {
                    self.push_byte_span(close_start, trimmed_end, StyleKind::SyntaxMarker);
                }
            }
        } else if let Some(nl_rel) = slice.rfind('\n') {
            // Setext 標題（底線為 `===` 或 `---`）
            let text_end = trim_trailing_line_break(self.text, range.start, range.start + nl_rel);
            let underline_start = range.start + nl_rel + 1;
            self.push_byte_span(range.start, text_end, StyleKind::Heading(level_num));
            let ul_lead = self.text[underline_start..vis_end]
                .bytes()
                .take_while(|&b| b == b' ' || b == b'\t')
                .count();
            let ul_trail = self.text[underline_start + ul_lead..vis_end]
                .bytes()
                .rev()
                .take_while(|&b| b == b' ' || b == b'\t')
                .count();
            self.push_byte_span(
                underline_start + ul_lead,
                vis_end - ul_trail,
                StyleKind::SyntaxMarker,
            );
        } else {
            self.push_byte_span(range.start, vis_end, StyleKind::Heading(level_num));
        }
    }

    fn handle_delimited_inline(&mut self, range: Range<usize>, style: StyleKind) {
        if range.start >= range.end {
            return;
        }
        let slice = &self.text[range.start..range.end];
        let marker_len = match style {
            StyleKind::Strong => {
                if slice.len() >= 4
                    && ((slice.starts_with("**") && slice.ends_with("**"))
                        || (slice.starts_with("__") && slice.ends_with("__")))
                {
                    2
                } else {
                    0
                }
            }
            StyleKind::Emphasis => {
                if slice.len() >= 2
                    && ((slice.starts_with('*') && slice.ends_with('*'))
                        || (slice.starts_with('_') && slice.ends_with('_')))
                {
                    1
                } else {
                    0
                }
            }
            StyleKind::Strikethrough => {
                if slice.len() >= 4 && slice.starts_with("~~") && slice.ends_with("~~") {
                    2
                } else if slice.len() >= 2 && slice.starts_with('~') && slice.ends_with('~') {
                    1
                } else {
                    0
                }
            }
            _ => 0,
        };

        if marker_len > 0 {
            let content_start = range.start + marker_len;
            let content_end = range.end - marker_len;
            self.push_byte_span(range.start, content_start, StyleKind::SyntaxMarker);
            self.push_byte_span(content_start, content_end, style);
            self.push_byte_span(content_end, range.end, StyleKind::SyntaxMarker);
        } else {
            self.push_byte_span(range.start, range.end, style);
        }
    }

    fn handle_inline_code(&mut self, range: Range<usize>) {
        if range.start >= range.end {
            return;
        }
        if let Some(table) = self.active_table.as_mut() {
            table.code_ranges.push(range.clone());
        }
        let slice = &self.text[range.start..range.end];
        let open_ticks = slice.bytes().take_while(|&b| b == b'`').count();
        let close_ticks = slice.bytes().rev().take_while(|&b| b == b'`').count();

        self.push_byte_span(range.start, range.end, StyleKind::InlineCode);
        if open_ticks > 0
            && close_ticks >= open_ticks
            && range.start + open_ticks <= range.end - open_ticks
        {
            self.push_byte_span(
                range.start,
                range.start + open_ticks,
                StyleKind::SyntaxMarker,
            );
            self.push_byte_span(range.end - open_ticks, range.end, StyleKind::SyntaxMarker);
        }
    }

    fn handle_link_end(&mut self, frame: LinkFrame) {
        let start = frame.full_range.start;
        let end = frame.full_range.end;
        if start >= end {
            return;
        }
        let bytes = self.text.as_bytes();

        match frame.link_type {
            LinkType::Autolink | LinkType::Email => {
                if end - start >= 2 && bytes[start] == b'<' && bytes[end - 1] == b'>' {
                    self.insert_byte_span(
                        frame.insert_idx,
                        start + 1,
                        end - 1,
                        StyleKind::LinkText,
                    );
                    self.push_byte_span(start, start + 1, StyleKind::SyntaxMarker);
                    self.push_byte_span(end - 1, end, StyleKind::SyntaxMarker);
                } else {
                    self.insert_byte_span(frame.insert_idx, start, end, StyleKind::LinkText);
                }
            }
            LinkType::Inline => {
                let prefix_len = if frame.is_image { 2 } else { 1 };
                let open_end = start + prefix_len;
                if open_end <= end && bytes[end - 1] == b')' {
                    let search_from = frame.last_child_end.max(open_end).min(end);
                    if let Some(rel) = bytes[search_from..end].windows(2).position(|w| w == b"](") {
                        let close_bracket = search_from + rel;
                        let url_start = close_bracket + 2;
                        let url_end = end - 1;
                        self.insert_byte_span(
                            frame.insert_idx,
                            open_end,
                            close_bracket,
                            StyleKind::LinkText,
                        );
                        self.push_byte_span(start, open_end, StyleKind::SyntaxMarker);
                        self.push_byte_span(close_bracket, url_start, StyleKind::SyntaxMarker);
                        self.push_byte_span(url_start, url_end, StyleKind::LinkUrl);
                        self.push_byte_span(url_end, end, StyleKind::SyntaxMarker);
                        return;
                    }
                }
                self.insert_byte_span(frame.insert_idx, start, end, StyleKind::LinkText);
            }
            LinkType::Reference
            | LinkType::ReferenceUnknown
            | LinkType::Collapsed
            | LinkType::CollapsedUnknown => {
                let prefix_len = if frame.is_image { 2 } else { 1 };
                let open_end = start + prefix_len;
                if open_end <= end && bytes[end - 1] == b']' {
                    let search_from = frame.last_child_end.max(open_end).min(end);
                    if let Some(rel) = bytes[search_from..end].windows(2).position(|w| w == b"][") {
                        let close_bracket = search_from + rel;
                        let ref_start = close_bracket + 2;
                        let ref_end = end - 1;
                        self.insert_byte_span(
                            frame.insert_idx,
                            open_end,
                            close_bracket,
                            StyleKind::LinkText,
                        );
                        self.push_byte_span(start, open_end, StyleKind::SyntaxMarker);
                        self.push_byte_span(close_bracket, ref_start, StyleKind::SyntaxMarker);
                        self.push_byte_span(ref_start, ref_end, StyleKind::LinkUrl);
                        self.push_byte_span(ref_end, end, StyleKind::SyntaxMarker);
                        return;
                    }
                }
                self.insert_byte_span(frame.insert_idx, start, end, StyleKind::LinkText);
            }
            LinkType::Shortcut | LinkType::ShortcutUnknown => {
                let prefix_len = if frame.is_image { 2 } else { 1 };
                let open_end = start + prefix_len;
                if open_end <= end && bytes[end - 1] == b']' {
                    self.insert_byte_span(frame.insert_idx, open_end, end - 1, StyleKind::LinkText);
                    self.push_byte_span(start, open_end, StyleKind::SyntaxMarker);
                    self.push_byte_span(end - 1, end, StyleKind::SyntaxMarker);
                } else {
                    self.insert_byte_span(frame.insert_idx, start, end, StyleKind::LinkText);
                }
            }
            LinkType::WikiLink { .. } => {
                // `[[標題]]` 或 `![[標題]]`
                let open_end = start + if frame.is_image { 3 } else { 2 };
                let close = end.saturating_sub(2);
                if open_end <= close && self.text[start..end].ends_with("]]") {
                    self.insert_byte_span(frame.insert_idx, open_end, close, StyleKind::LinkText);
                    self.push_byte_span(start, open_end, StyleKind::SyntaxMarker);
                    self.push_byte_span(close, end, StyleKind::SyntaxMarker);
                } else {
                    self.insert_byte_span(frame.insert_idx, start, end, StyleKind::LinkText);
                }
            }
        }
    }

    fn handle_list_item(&mut self, range: Range<usize>) {
        if range.start >= range.end {
            return;
        }
        let first_line_end = self.text[range.start..range.end]
            .find('\n')
            .map_or(range.end, |rel| range.start + rel);
        let line = &self.text[range.start..first_line_end];
        let lead_ws = line
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        let marker_start = range.start + lead_ws;
        let bytes = &self.text.as_bytes()[marker_start..first_line_end];
        if bytes.is_empty() {
            return;
        }
        if matches!(bytes[0], b'-' | b'*' | b'+') {
            self.push_byte_span(marker_start, marker_start + 1, StyleKind::ListMarker);
            return;
        }
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && digits < bytes.len() && matches!(bytes[digits], b'.' | b')') {
            self.push_byte_span(
                marker_start,
                marker_start + digits + 1,
                StyleKind::ListMarker,
            );
        }
    }

    fn handle_task_marker(&mut self, checked: bool, range: Range<usize>) {
        if range.start >= range.end {
            return;
        }
        let slice = &self.text[range.start..range.end];
        let lead_ws = slice
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        let trail_ws = slice[lead_ws..]
            .bytes()
            .rev()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        let start = range.start + lead_ws;
        let end = range.end - trail_ws;
        self.push_byte_span(start, end, StyleKind::TaskMarker { checked });
    }

    fn handle_outer_blockquote(&mut self, range: Range<usize>) {
        let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
        if range.start >= vis_end {
            return;
        }
        self.push_byte_span(range.start, vis_end, StyleKind::Blockquote);

        let bytes = self.text.as_bytes();
        let mut line_start = range.start;
        while line_start < vis_end {
            let line_end = self.text[line_start..vis_end]
                .find('\n')
                .map_or(vis_end, |rel| line_start + rel);
            let mut cursor = line_start;
            while cursor < line_end {
                let ws = self.text[cursor..line_end]
                    .bytes()
                    .take_while(|&b| b == b' ' || b == b'\t')
                    .count();
                cursor += ws;
                if cursor < line_end && bytes[cursor] == b'>' {
                    self.push_byte_span(cursor, cursor + 1, StyleKind::SyntaxMarker);
                    cursor += 1;
                } else {
                    break;
                }
            }
            if line_end >= vis_end {
                break;
            }
            line_start = line_end + 1;
        }
    }

    fn handle_table_end(&mut self, table: TableState) {
        let bytes = self.text.as_bytes();
        let mut i = table.start;
        while i < table.vis_end {
            if bytes[i] == b'|' {
                let mut backslashes = 0usize;
                let mut k = i;
                while k > table.start && bytes[k - 1] == b'\\' {
                    backslashes += 1;
                    k -= 1;
                }
                let escaped = backslashes % 2 == 1;
                let in_code = table.code_ranges.iter().any(|r| r.contains(&i));
                if !escaped && !in_code {
                    self.push_byte_span(i, i + 1, StyleKind::TablePipe);
                }
            }
            i += 1;
        }
    }

    fn handle_code_block_start(&mut self, kind: CodeBlockKind<'_>, range: Range<usize>) {
        let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
        match kind {
            CodeBlockKind::Indented => {
                self.push_byte_span(range.start, vis_end, StyleKind::CodeBlock);
                self.active_code_block = Some(CodeBlockState {
                    content_start: None,
                    is_mermaid: false,
                    language: None,
                    chunks: Vec::new(),
                });
            }
            CodeBlockKind::Fenced(info) => {
                let language = extract_language(&info);
                let is_mermaid = language
                    .as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case("mermaid"));
                let content_start = self.text[range.clone()]
                    .find('\n')
                    .map_or(range.end, |nl| range.start + nl + 1);
                let open_end = trim_trailing_line_break(self.text, range.start, content_start);

                let block_style = if is_mermaid {
                    StyleKind::MermaidBlock
                } else {
                    StyleKind::CodeBlock
                };
                self.push_byte_span(range.start, vis_end, block_style);
                self.push_byte_span(range.start, open_end, StyleKind::SyntaxMarker);

                self.active_code_block = Some(CodeBlockState {
                    content_start: Some(content_start),
                    is_mermaid,
                    language,
                    chunks: Vec::new(),
                });
            }
        }
    }

    fn handle_code_block_end(&mut self, cb: CodeBlockState, range: Range<usize>) {
        let Some(content_start) = cb.content_start else {
            return;
        };
        if !cb.is_mermaid {
            if let Some(lang) = cb.language.as_deref() {
                emit_codehl_spans(
                    &mut self.spans,
                    self.text,
                    &self.offset_map,
                    &cb.chunks,
                    lang,
                    self.syntect_theme,
                );
            }
        }
        // Parser 的區塊範圍在閉合圍欄後結束，本文事件則會涵蓋未閉合區塊中的圍欄字元。
        let vis_end = trim_trailing_line_break(self.text, range.start, range.end);
        let tail = self.text[content_start.min(vis_end)..vis_end].trim_end_matches([' ', '\t']);
        let marker = char::from(self.text.as_bytes()[range.start]);
        let close_end = content_start + tail.len();
        let close_start = content_start + tail.trim_end_matches(marker).len();
        let closing_fence_start = (close_start < close_end
            && cb
                .chunks
                .last()
                .is_none_or(|chunk| chunk.end <= close_start))
        .then_some(close_start);
        let content_end = if let Some(close_start) = closing_fence_start {
            self.push_byte_span(close_start, close_end, StyleKind::SyntaxMarker);
            self.text[content_start..close_start]
                .rfind('\n')
                .map_or(content_start, |nl| content_start + nl + 1)
        } else {
            range.end
        };
        self.code_boxes.push(CodeBox {
            start: self.offset_map.map(range.start),
            end: self.offset_map.map(vis_end),
            content_start: self.offset_map.map(content_start),
            content_end: self.offset_map.map(content_end),
            closing_fence_start: closing_fence_start.map(|start| self.offset_map.map(start)),
            language: cb.language,
            is_mermaid: cb.is_mermaid,
        });
    }
}

/// 偵測檔案開頭 YAML front matter 的視覺結束位置與本體起始位置。
///
/// 僅比對檔案第 1 行開頭為 `---` 且後續有單獨一行 `---` 或 `...` 關閉的區塊。
fn detect_front_matter(text: &str) -> Option<(usize, usize)> {
    let (first, rest) = text.split_once('\n')?;
    if first.trim_end_matches([' ', '\t', '\r']) != "---" {
        return None;
    }

    let mut pos = first.len() + 1;
    for line in rest.split_inclusive('\n') {
        let visible = line.trim_end_matches(['\n', '\r']);
        if matches!(visible.trim_end_matches([' ', '\t']), "---" | "...") {
            return Some((pos + visible.len(), pos + line.len()));
        }
        pos += line.len();
    }
    None
}

fn heading_level_to_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn extract_language(info: &str) -> Option<String> {
    let token = info.split_whitespace().next().unwrap_or("");
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

fn trim_trailing_line_break(text: &str, start: usize, mut end: usize) -> usize {
    let bytes = text.as_bytes();
    if end > start && bytes[end - 1] == b'\n' {
        end -= 1;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    end
}

fn emit_codehl_spans(
    spans: &mut Vec<Span>,
    text: &str,
    offset_map: &OffsetMap,
    chunks: &[Range<usize>],
    lang: &str,
    syntect_theme: &str,
) {
    if chunks.is_empty() {
        return;
    }

    let is_contiguous = chunks.windows(2).all(|w| w[0].end == w[1].start);
    if is_contiguous {
        let start_byte = chunks[0].start;
        let end_byte = chunks[chunks.len() - 1].end;
        let base_u16 = offset_map.map(start_byte);
        let code = &text[start_byte..end_byte];
        for cs in notepad_codehl::highlight_spans(code, Some(lang), syntect_theme) {
            let start = base_u16 + cs.start_utf16 as u32;
            let end = base_u16 + cs.end_utf16 as u32;
            if start < end {
                spans.push(Span {
                    start,
                    end,
                    style: StyleKind::CodeToken(cs.style),
                });
            }
        }
        return;
    }

    // 非連續區段（例如位於 `> ` 引用區塊內或含 CRLF）：拼接上色後依區段映射回原文 UTF-16 位置
    let mut concat = String::new();
    let mut map_entries: Vec<(usize, usize, u32)> = Vec::with_capacity(chunks.len());
    let mut concat_u16: usize = 0;
    for chunk in chunks {
        let piece = &text[chunk.start..chunk.end];
        let piece_u16 = piece.encode_utf16().count();
        let doc_u16 = offset_map.map(chunk.start);
        map_entries.push((concat_u16, concat_u16 + piece_u16, doc_u16));
        concat.push_str(piece);
        concat_u16 += piece_u16;
    }

    let mut entry_idx = 0usize;
    for cs in notepad_codehl::highlight_spans(&concat, Some(lang), syntect_theme) {
        let mut seg_start = cs.start_utf16;
        let seg_end = cs.end_utf16;
        while entry_idx < map_entries.len() && map_entries[entry_idx].1 <= seg_start {
            entry_idx += 1;
        }
        let mut i = entry_idx;
        while i < map_entries.len() && seg_start < seg_end {
            let (c_start, c_end, doc_base) = map_entries[i];
            if c_start >= seg_end {
                break;
            }
            let piece_start = seg_start.max(c_start);
            let piece_end = seg_end.min(c_end);
            if piece_start < piece_end {
                spans.push(Span {
                    start: doc_base + (piece_start - c_start) as u32,
                    end: doc_base + (piece_end - c_start) as u32,
                    style: StyleKind::CodeToken(cs.style),
                });
            }
            seg_start = piece_end;
            if piece_end == c_end {
                i += 1;
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notepad_theme::Appearance;

    fn default_theme() -> &'static Theme {
        notepad_theme::get("default", Appearance::Light).expect("default light theme")
    }

    fn slice_utf16(text: &str, start: u32, end: u32) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        String::from_utf16(&units[start as usize..end as usize])
            .expect("UTF-16 範圍不可切斷 surrogate pair")
    }

    fn texts_for_style(doc: &str, hl: &Highlight, style: StyleKind) -> Vec<String> {
        hl.spans
            .iter()
            .filter(|s| s.style == style)
            .map(|s| slice_utf16(doc, s.start, s.end))
            .collect()
    }

    #[test]
    fn empty_and_whitespace_text() {
        let theme = default_theme();
        let empty = highlight("", theme);
        assert!(empty.spans.is_empty());
        assert!(empty.code_boxes.is_empty());

        let ws = highlight("   \n\n  ", theme);
        assert!(ws.spans.is_empty());
        assert!(ws.code_boxes.is_empty());

        assert_eq!(utf8_to_utf16("", 0), 0);
        assert_eq!(utf8_to_utf16("", 42), 0);
    }

    #[test]
    fn utf8_to_utf16_handles_cjk_and_emoji_surrogate_pairs() {
        // 'A' (1B, 1u16), '中' (3B, 1u16), '🦀' (4B, 2u16), 'B' (1B, 1u16)
        let s = "A中🦀B";
        assert_eq!(s.len(), 9);
        assert_eq!(utf8_to_utf16(s, 0), 0);
        assert_eq!(utf8_to_utf16(s, 1), 1);
        // 落在多字節字元中間時向下對齊至字元起點
        assert_eq!(utf8_to_utf16(s, 2), 1);
        assert_eq!(utf8_to_utf16(s, 4), 2);
        assert_eq!(utf8_to_utf16(s, 6), 2);
        assert_eq!(utf8_to_utf16(s, 8), 4);
        assert_eq!(utf8_to_utf16(s, 9), 5);
        assert_eq!(utf8_to_utf16(s, 100), 5);

        // 驗證 emoji + 中文字在 Markdown span 中的精確 UTF-16 偏移量
        let doc = "😀 **你好🦀** 結尾";
        let hl = highlight(doc, default_theme());
        let strong = hl
            .spans
            .iter()
            .find(|s| s.style == StyleKind::Strong)
            .expect("應找到粗體區段");
        // "😀 " = 3 u16, "**" = 2 u16 => "你好🦀" 起始於 5，長度 4 u16 => 結束於 9
        assert_eq!(strong.start, 5);
        assert_eq!(strong.end, 9);
        assert_eq!(slice_utf16(doc, strong.start, strong.end), "你好🦀");
    }

    #[test]
    fn headings_levels_and_faded_hashes() {
        let doc =
            "# 一級標題\n## 二級標題\n### 三級標題\n#### H4\n##### H5\n###### H6\n\n# C# 筆記 ##\n";
        let hl = highlight(doc, default_theme());

        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(1)),
            vec!["# 一級標題", "# C# 筆記 ##"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(2)),
            vec!["## 二級標題"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(3)),
            vec!["### 三級標題"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(4)),
            vec!["#### H4"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(5)),
            vec!["##### H5"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(6)),
            vec!["###### H6"]
        );

        let markers = texts_for_style(doc, &hl, StyleKind::SyntaxMarker);
        assert_eq!(
            markers,
            vec!["#", "##", "###", "####", "#####", "######", "#", "##"]
        );
    }

    #[test]
    fn inline_emphasis_strong_strikethrough_and_code() {
        let doc = "**粗體** *斜體* ~~刪除線~~ `inline_code`";
        let hl = highlight(doc, default_theme());

        assert_eq!(texts_for_style(doc, &hl, StyleKind::Strong), vec!["粗體"]);
        assert_eq!(texts_for_style(doc, &hl, StyleKind::Emphasis), vec!["斜體"]);
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Strikethrough),
            vec!["刪除線"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::InlineCode),
            vec!["`inline_code`"]
        );

        let markers = texts_for_style(doc, &hl, StyleKind::SyntaxMarker);
        assert_eq!(markers, vec!["**", "**", "*", "*", "~~", "~~", "`", "`"]);
    }

    #[test]
    fn wiki_links_are_styled_as_links_outside_code() {
        let doc = "看 [[專案 🦀]] 與 `[[code]]`";
        let hl = highlight(doc, default_theme());
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::LinkText),
            vec!["專案 🦀"]
        );
        let markers = texts_for_style(doc, &hl, StyleKind::SyntaxMarker);
        assert!(markers.contains(&"[[".to_string()));
        assert!(markers.contains(&"]]".to_string()));
    }

    #[test]
    fn links_and_images_separate_text_and_url() {
        let doc = "[Rust 文件](https://rust-lang.org) 與 ![示意圖🦀](assets/01JE/圖.png)";
        let hl = highlight(doc, default_theme());

        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::LinkText),
            vec!["Rust 文件", "示意圖🦀"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::LinkUrl),
            vec!["https://rust-lang.org", "assets/01JE/圖.png"]
        );

        let markers = texts_for_style(doc, &hl, StyleKind::SyntaxMarker);
        assert!(markers.contains(&"[".to_string()));
        assert!(markers.contains(&"![".to_string()));
        assert!(markers.contains(&"](".to_string()));
        assert!(markers.contains(&")".to_string()));
    }

    #[test]
    fn list_and_task_markers() {
        let doc = "- 項目一\n1. 編號一\n- [ ] 待辦\n- [x] 已完成\n";
        let hl = highlight(doc, default_theme());

        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::ListMarker),
            vec!["-", "1.", "-", "-"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::TaskMarker { checked: false }),
            vec!["[ ]"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::TaskMarker { checked: true }),
            vec!["[x]"]
        );
    }

    #[test]
    fn blockquote_and_horizontal_rule() {
        let doc = "> 引用第一行\n> 引用第二行\n\n---\n";
        let hl = highlight(doc, default_theme());

        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Blockquote),
            vec!["> 引用第一行\n> 引用第二行"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::SyntaxMarker),
            vec![">", ">"]
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::HorizontalRule),
            vec!["---"]
        );
    }

    #[test]
    fn table_with_faded_pipes() {
        let doc = "| 欄位A | 欄位B |\n|---|---|\n| 1 | a \\| b |\n";
        let hl = highlight(doc, default_theme());

        let tables = texts_for_style(doc, &hl, StyleKind::Table);
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0], "| 欄位A | 欄位B |\n|---|---|\n| 1 | a \\| b |");

        // 三行各有 3 個結構用 `|`，共 9 個；跳脫的 `\|` 不應計入
        let pipes = texts_for_style(doc, &hl, StyleKind::TablePipe);
        assert_eq!(pipes.len(), 9);
        assert!(pipes.iter().all(|p| p == "|"));
    }

    #[test]
    fn front_matter_detected_only_at_file_start() {
        let doc = "---\ntitle: 會議記錄🦀\ncreated: 2026-12-01T21:30:00+08:00\n---\n\n# 會議記錄\n";
        let hl = highlight(doc, default_theme());

        let fm_spans: Vec<&Span> = hl
            .spans
            .iter()
            .filter(|s| s.style == StyleKind::FrontMatter)
            .collect();
        assert_eq!(fm_spans.len(), 1);
        assert_eq!(fm_spans[0].start, 0);
        assert_eq!(
            slice_utf16(doc, fm_spans[0].start, fm_spans[0].end),
            "---\ntitle: 會議記錄🦀\ncreated: 2026-12-01T21:30:00+08:00\n---"
        );
        assert_eq!(
            texts_for_style(doc, &hl, StyleKind::Heading(1)),
            vec!["# 會議記錄"]
        );

        // 內文中的 `---` 不應被視為 front matter
        let body_rules = "# 標題\n\n---\n\n內文\n\n---\n";
        let hl2 = highlight(body_rules, default_theme());
        assert!(texts_for_style(body_rules, &hl2, StyleKind::FrontMatter).is_empty());
        assert_eq!(
            texts_for_style(body_rules, &hl2, StyleKind::HorizontalRule),
            vec!["---", "---"]
        );
    }

    #[test]
    fn code_box_delegates_to_codehl_and_detects_mermaid() {
        let doc = concat!(
            "前言🦀\n\n",
            "```rust\n",
            "fn main() {\n",
            "    let s = \"你好🦀\";\n",
            "}\n",
            "```\n\n",
            "```mermaid\n",
            "graph TD\n",
            "    A[開始] --> B[結束]\n",
            "```\n\n",
            "```\n",
            "plain text\n",
            "```\n",
        );
        let hl = highlight(doc, default_theme());

        assert_eq!(hl.code_boxes.len(), 3);

        // 1. Rust code box：委派給 notepad-codehl 產生 CodeToken
        let rust_box = &hl.code_boxes[0];
        assert_eq!(rust_box.language.as_deref(), Some("rust"));
        assert!(!rust_box.is_mermaid);
        assert_eq!(
            slice_utf16(doc, rust_box.content_start, rust_box.content_end),
            "fn main() {\n    let s = \"你好🦀\";\n}\n"
        );
        let rust_tokens: Vec<&Span> = hl
            .spans
            .iter()
            .filter(|s| {
                matches!(s.style, StyleKind::CodeToken(_))
                    && s.start >= rust_box.content_start
                    && s.end <= rust_box.content_end
            })
            .collect();
        assert!(!rust_tokens.is_empty());
        assert_eq!(rust_tokens.first().unwrap().start, rust_box.content_start);
        assert_eq!(rust_tokens.last().unwrap().end, rust_box.content_end);

        // 2. Mermaid code box：專屬樣式且不交由 codehl 上色
        let mermaid_box = &hl.code_boxes[1];
        assert_eq!(mermaid_box.language.as_deref(), Some("mermaid"));
        assert!(mermaid_box.is_mermaid);
        assert!(hl.spans.iter().any(|s| {
            s.style == StyleKind::MermaidBlock
                && s.start == mermaid_box.start
                && s.end == mermaid_box.end
        }));
        assert!(!hl.spans.iter().any(|s| {
            matches!(s.style, StyleKind::CodeToken(_))
                && s.start >= mermaid_box.start
                && s.end <= mermaid_box.end
        }));

        // 3. 未指定語言的 code box：不產生 CodeToken
        let plain_box = &hl.code_boxes[2];
        assert_eq!(plain_box.language, None);
        assert!(!plain_box.is_mermaid);
        assert!(!hl.spans.iter().any(|s| {
            matches!(s.style, StyleKind::CodeToken(_))
                && s.start >= plain_box.start
                && s.end <= plain_box.end
        }));
    }

    #[test]
    fn fenced_code_box_offsets_use_source_lines_and_utf16() {
        for (doc, expected) in [
            ("```\ncode\n```\n", (4, 9, Some(9))),
            ("```\n```\n", (4, 4, Some(4))),
            ("```\ncode", (4, 8, None)),
            ("~~~\ncode\n~~~  \n", (4, 9, Some(9))),
            ("```\ncode\n```\t\n", (4, 14, None)),
            ("````\n```\n`````\n", (5, 9, Some(9))),
            ("> ```\n> code\n> ```\n", (6, 13, Some(15))),
            ("- ```\n  code\n   ```\n", (6, 13, Some(16))),
            ("前😀\r\n\r\n```\r\n中😀\r\n```\r\n", (12, 17, Some(17))),
            ("> ```\r\n> ```\r\n", (7, 7, Some(9))),
            ("> ```\n> code\noutside\n", (6, 13, None)),
            ("```\n    ```", (4, 11, None)),
            ("```\n> ```", (4, 9, None)),
            ("```\r\ncode\r\n", (5, 11, None)),
            ("```\r\n", (5, 5, None)),
            ("```", (3, 3, None)),
        ] {
            let hl = highlight(doc, default_theme());
            assert_eq!(hl.code_boxes.len(), 1, "{doc:?}");
            let cb = &hl.code_boxes[0];
            assert_eq!(
                (cb.content_start, cb.content_end, cb.closing_fence_start),
                expected,
                "{doc:?}"
            );
        }
    }

    #[test]
    fn mermaid_detection_is_case_insensitive() {
        let doc = "```Mermaid\nsequenceDiagram\nA->>B: 你好\n```\n";
        let hl = highlight(doc, default_theme());
        assert_eq!(hl.code_boxes.len(), 1);
        assert!(hl.code_boxes[0].is_mermaid);
        assert_eq!(hl.code_boxes[0].language.as_deref(), Some("Mermaid"));
        assert!(hl.spans.iter().any(|s| s.style == StyleKind::MermaidBlock));
    }

    #[test]
    fn all_spans_stay_within_valid_utf16_boundaries() {
        let doc = concat!(
            "---\n",
            "title: 綜合測試🚀\n",
            "---\n\n",
            "# 標題🎉\n\n",
            "> 引用 **粗體** *斜體* ~~刪除~~ `code` [連結](https://example.com) ![圖](a.png)\n\n",
            "- [ ] 待辦\n",
            "1. 項目\n\n",
            "| 欄1 | 欄2 |\n",
            "|---|---|\n",
            "| 中文 | 🦀 |\n\n",
            "```rust\n",
            "let x = \"🚀\";\n",
            "```\n\n",
            "```mermaid\n",
            "flowchart LR\n",
            "  A --> B\n",
            "```\n",
        );
        let total_u16 = doc.encode_utf16().count() as u32;
        let hl = highlight(doc, default_theme());

        for span in &hl.spans {
            assert!(span.start < span.end, "空區段：{span:?}");
            assert!(span.end <= total_u16, "超出 UTF-16 長度：{span:?}");
            // 確認沒有切斷任何 UTF-16 surrogate pair
            let _ = slice_utf16(doc, span.start, span.end);
        }

        for cb in &hl.code_boxes {
            assert!(cb.start < cb.end);
            assert!(cb.start <= cb.content_start);
            assert!(cb.content_start <= cb.content_end);
            assert!(cb.content_end <= cb.end);
            assert!(cb.end <= total_u16);
            let _ = slice_utf16(doc, cb.start, cb.end);
            let _ = slice_utf16(doc, cb.content_start, cb.content_end);
        }
    }
}
