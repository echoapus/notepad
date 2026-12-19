//! B｜編輯與渲染：Markdown 轉 HTML（略過 front matter、Mermaid、code box、圖片路徑）（ARCHITECTURE 3.3, 6.3）

pub use notepad_theme::Appearance;

use std::ops::Range;

use pulldown_cmark::html;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

type Resolver<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// Markdown 預覽渲染選項。
#[derive(Clone)]
pub struct RenderOptions<'a> {
    /// 相對圖片與連結路徑的基底位址（預設為 `"vault://"`）。
    pub asset_base_url: String,
    /// 配色主題名稱或 ID（例如 `"default"`、`"solarized"`、`"nord"`，預設為 `"default"`）。
    pub theme: String,
    /// 外觀模式（淺色／深色，預設為 `Appearance::Light`）。
    pub appearance: Appearance,
    /// 依筆記標題查找 wiki 連結的目標 ID。
    pub wiki_link: Option<&'a Resolver<'a>>,
    /// 將相對圖片路徑替換成內嵌圖片 URL。
    pub inline_image: Option<&'a Resolver<'a>>,
    /// 輸出可獨立開啟的 HTML，不依賴 App 的連結或腳本。
    pub standalone: bool,
}

impl Default for RenderOptions<'_> {
    fn default() -> Self {
        Self {
            asset_base_url: "vault://".to_string(),
            theme: "default".to_string(),
            appearance: Appearance::Light,
            wiki_link: None,
            inline_image: None,
            standalone: false,
        }
    }
}

impl RenderOptions<'_> {
    /// 依主題與外觀解析對應的 `syntect` 程式碼上色主題名稱。
    pub fn syntect_theme_name(&self) -> String {
        if let Some(theme) = notepad_theme::get(&self.theme, self.appearance) {
            return theme.syntect_theme.clone();
        }
        if notepad_codehl::has_theme(&self.theme) {
            return self.theme.clone();
        }
        if let Some(default_theme) = notepad_theme::get("default", self.appearance) {
            return default_theme.syntect_theme.clone();
        }
        match self.appearance {
            Appearance::Light => "InspiredGitHub".to_string(),
            Appearance::Dark => "base16-ocean.dark".to_string(),
        }
    }
}

/// 略過檔案開頭的 YAML front matter（`---` 開頭、`---` 或 `...` 結尾）。
///
/// 若開頭沒有完整閉合的 front matter，回傳移除可選 UTF-8 BOM 後的原文。
pub fn strip_front_matter(md: &str) -> &str {
    let s = md.strip_prefix('\u{feff}').unwrap_or(md);
    let Some((first_line, rest)) = split_first_line(s) else {
        return s;
    };
    if first_line.trim_end_matches([' ', '\t']) != "---" {
        return s;
    }

    let mut remaining = rest;
    while !remaining.is_empty() {
        let (line, next) = match split_first_line(remaining) {
            Some((l, n)) => (l, n),
            None => (remaining, ""),
        };
        let trimmed = line.trim_end_matches([' ', '\t']);
        if trimmed == "---" || trimmed == "..." {
            return next;
        }
        remaining = next;
    }

    s
}

/// 依 `\r\n` 或 `\n` 切出第一行（不含換行符）與剩餘切片。
fn split_first_line(s: &str) -> Option<(&str, &str)> {
    let idx = s.find('\n')?;
    let line = s[..idx].strip_suffix('\r').unwrap_or(&s[..idx]);
    Some((line, &s[idx + 1..]))
}

/// 去掉單行 Markdown 的格式符號，供摘要顯示；整行都是符號時傳回原文。
pub fn plain_line(line: &str) -> String {
    let line = line.trim();
    let options = markdown_options() | Options::ENABLE_WIKILINKS;
    let text: String = Parser::new_ext(line, options)
        .filter_map(|event| match event {
            Event::Text(part) | Event::Code(part) => Some(part.into_string()),
            _ => None,
        })
        .collect();
    if text.trim().is_empty() {
        line.to_owned()
    } else {
        text
    }
}

/// 依出現順序擷取一般文字中的 wiki 連結標題。
pub fn wiki_links(md: &str) -> Vec<String> {
    let mut titles = Vec::new();
    for (event, wiki_text) in markdown_events(strip_front_matter(md)) {
        if let (Event::Text(text), true) = (event, wiki_text) {
            titles.extend(wiki_matches(&text).map(|(_, title, _)| title.to_owned()));
        }
    }
    titles
}

/// 筆記中的一個標題。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Heading {
    pub level: u8,
    /// 去除行內格式的純文字，可能是空字串。
    pub title: String,
    /// 標題開頭在原文（含 front matter）中的 UTF-16 位置。
    pub utf16_offset: u32,
}

/// 依出現順序列出標題，與預覽中的標題元素一一對應。
pub fn headings(md: &str) -> Vec<Heading> {
    let body = strip_front_matter(md);
    let base = md.len() - body.len();
    let mut headings = Vec::new();
    let mut current: Option<Heading> = None;
    let mut counted = (0, 0);
    for (event, range) in Parser::new_ext(body, markdown_options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let start = base + range.start;
                counted.1 += md[counted.0..start].encode_utf16().count();
                counted.0 = start;
                current = Some(Heading {
                    level: level as u8,
                    title: String::new(),
                    utf16_offset: u32::try_from(counted.1).unwrap_or(u32::MAX),
                });
            }
            Event::End(TagEnd::Heading(_)) => headings.extend(current.take()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = &mut current {
                    heading.title.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(heading) = &mut current {
                    heading.title.push(' ');
                }
            }
            _ => {}
        }
    }
    headings
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
}

fn markdown_events(body: &str) -> impl Iterator<Item = (Event<'_>, bool)> {
    let mut events: Vec<(Event<'_>, bool, usize)> = Vec::new();
    let mut excluded_depth = 0;
    let mut inline_tags = Vec::new();
    // Only paired inline HTML tags suppress wiki links in their contents.
    for (event, range) in Parser::new_ext(body, markdown_options()).into_offset_iter() {
        match &event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                inline_tags.clear();
                excluded_depth += 1;
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => excluded_depth += 1,
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Link | TagEnd::Image) => {
                excluded_depth -= 1;
            }
            Event::InlineHtml(raw) if excluded_depth == 0 => match inline_html_tag(raw) {
                Some((name, false)) => inline_tags.push((name, events.len())),
                Some((name, true)) => {
                    if let Some(index) = inline_tags.iter().rposition(|(open, _)| *open == name) {
                        let opening = inline_tags[index].1;
                        events[opening].2 = events.len();
                        inline_tags.truncate(index);
                    }
                }
                None => {}
            },
            Event::Start(
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::TableCell
                | Tag::Item
                | Tag::List(_)
                | Tag::BlockQuote(_)
                | Tag::FootnoteDefinition(_),
            )
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::TableCell
                | TagEnd::Item
                | TagEnd::List(_)
                | TagEnd::BlockQuote(_)
                | TagEnd::FootnoteDefinition,
            ) => {
                inline_tags.clear();
            }
            _ => {}
        }
        let wiki_text = excluded_depth == 0
            && matches!(&event, Event::Text(_))
            && !escaped_bracket(body, range.start);
        events.push((event, wiki_text, 0));
    }
    let mut events = events
        .into_iter()
        .enumerate()
        .scan(0, |html_end, (index, (event, wiki_text, closing))| {
            *html_end = (*html_end).max(closing);
            Some((event, wiki_text && index >= *html_end))
        })
        .peekable();
    std::iter::from_fn(move || {
        match events.next()? {
            (Event::Text(text), true) => {
                // 方括號可能分成數個 Text 事件，合併時保留逸出方括號的邊界。
                let mut merged = None;
                while let Some((Event::Text(next), true)) = events.peek() {
                    merged
                        .get_or_insert_with(|| text.to_string())
                        .push_str(next);
                    events.next();
                }
                Some((Event::Text(merged.map_or(text, CowStr::from)), true))
            }
            (event, _) => Some((event, false)),
        }
    })
}

fn escaped_bracket(body: &str, start: usize) -> bool {
    let bytes = body.as_bytes();
    if !matches!(bytes.get(start), Some(b'[' | b']')) {
        return false;
    }
    let backslashes = bytes[..start]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    backslashes % 2 == 1
}

fn inline_html_tag(raw: &str) -> Option<(String, bool)> {
    let raw = raw.strip_prefix('<')?;
    let closing = raw.starts_with('/');
    let tag = raw.strip_prefix('/').unwrap_or(raw);
    if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) || tag.ends_with("/>") {
        return None;
    }
    let name = tag
        .split(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
        .next()?
        .to_ascii_lowercase();
    (!matches!(
        name.as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    ))
    .then_some((name, closing))
}

fn wiki_matches(text: &str) -> impl Iterator<Item = (Range<usize>, &str, &str)> {
    let mut offset = 0;
    std::iter::from_fn(move || loop {
        let mut start = offset + text[offset..].find("[[")?;
        let end = start + 2 + text[start + 2..].find("]]")?;
        if let Some(inner) = text[start + 1..end].rfind("[[") {
            start += 1 + inner;
        }
        offset = end + 2;
        let inner = &text[start + 2..end];
        let (title, label) = match inner.split_once('|') {
            Some((title, label)) => (title.trim(), label),
            None => (inner.trim(), inner.trim()),
        };
        if !title.is_empty() {
            let label = if label.trim().is_empty() {
                title
            } else {
                label
            };
            return Some((start..offset, title, label));
        }
    })
}

fn render_wiki_link(title: &str, label: &str, opts: &RenderOptions<'_>) -> String {
    let label = notepad_codehl::escape_html(label);
    match opts.wiki_link.and_then(|resolve| resolve(title)) {
        Some(_) if opts.standalone => format!("<span class=\"wikilink\">{label}</span>"),
        Some(id) => {
            let id = notepad_codehl::escape_html(&id);
            format!("<a class=\"wikilink\" href=\"notepad-note:{id}\">{label}</a>")
        }
        None => format!("<span class=\"wikilink missing\">{label}</span>"),
    }
}

struct CodeBlockBuffer {
    lang: String,
    code: String,
}

/// 將 Markdown 轉換為供預覽 webview 使用的 HTML 內容片段。
///
/// - 自動略過檔案開頭的 YAML front matter
/// - 支援 GFM 表格、待辦清單、刪除線與註腳
/// - `mermaid` 程式碼區塊輸出為 `<pre class="mermaid">`（內容已逸出 HTML）
/// - 其他程式碼區塊輸出為含語言標籤與複製按鈕的 `.codebox`，並由 `notepad-codehl` 上色
/// - 相對圖片與連結路徑補上 `opts.asset_base_url` 並做必要的百分比編碼
/// - 筆記內的原始 HTML 一律逸出為純文字，並中和危險協定（如 `javascript:`）
pub fn render(md: &str, opts: &RenderOptions<'_>) -> String {
    let body = strip_front_matter(md);
    let syntect_theme = opts.syntect_theme_name();

    let mut transformed: Vec<Event<'_>> = Vec::new();
    let mut in_code_block: Option<CodeBlockBuffer> = None;
    let mut in_html_block: Option<String> = None;

    for (event, wiki_text) in markdown_events(body) {
        if in_code_block.is_some() {
            match event {
                Event::Text(text) => {
                    if let Some(buf) = in_code_block.as_mut() {
                        buf.code.push_str(&text);
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if let Some(done) = in_code_block.take() {
                        let html_chunk = render_code_block(
                            &done.lang,
                            &done.code,
                            &syntect_theme,
                            opts.standalone,
                        );
                        transformed.push(Event::Html(CowStr::from(html_chunk)));
                    }
                }
                _ => {}
            }
            continue;
        }

        if in_html_block.is_some() {
            match event {
                Event::Html(raw) | Event::Text(raw) => {
                    if let Some(buf) = in_html_block.as_mut() {
                        buf.push_str(&raw);
                    }
                }
                Event::End(TagEnd::HtmlBlock) => {
                    if let Some(raw) = in_html_block.take() {
                        let trimmed = raw
                            .strip_suffix("\r\n")
                            .or_else(|| raw.strip_suffix('\n'))
                            .unwrap_or(&raw);
                        transformed.push(Event::Start(Tag::Paragraph));
                        transformed.push(Event::Text(CowStr::from(trimmed.to_string())));
                        transformed.push(Event::End(TagEnd::Paragraph));
                    }
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => extract_fence_lang(&info).to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                in_code_block = Some(CodeBlockBuffer {
                    lang,
                    code: String::new(),
                });
            }
            Event::Start(Tag::HtmlBlock) => {
                in_html_block = Some(String::new());
            }
            Event::Html(raw) | Event::InlineHtml(raw) => {
                transformed.push(Event::Text(raw));
            }
            Event::Text(text) if wiki_text => {
                let mut offset = 0;
                for (range, title, label) in wiki_matches(&text) {
                    if offset < range.start {
                        transformed.push(Event::Text(text[offset..range.start].to_owned().into()));
                    }
                    transformed.push(Event::Html(render_wiki_link(title, label, opts).into()));
                    offset = range.end;
                }
                if offset == 0 {
                    transformed.push(Event::Text(text));
                } else if offset < text.len() {
                    transformed.push(Event::Text(text[offset..].to_owned().into()));
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let rewritten = if matches!(link_type, LinkType::Email) {
                    dest_url
                } else {
                    CowStr::from(rewrite_url(&dest_url, opts, false))
                };
                transformed.push(Event::Start(Tag::Link {
                    link_type,
                    dest_url: rewritten,
                    title,
                    id,
                }));
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let rewritten = CowStr::from(rewrite_url(&dest_url, opts, true));
                transformed.push(Event::Start(Tag::Image {
                    link_type,
                    dest_url: rewritten,
                    title,
                    id,
                }));
            }
            other => transformed.push(other),
        }
    }

    let mut out = String::with_capacity(body.len() * 2);
    html::push_html(&mut out, transformed.into_iter());
    out
}

fn extract_fence_lang(info: &str) -> &str {
    info.split_whitespace().next().unwrap_or("")
}

fn render_code_block(lang: &str, code: &str, syntect_theme: &str, standalone: bool) -> String {
    if lang.eq_ignore_ascii_case("mermaid") {
        let escaped = notepad_codehl::escape_html(code);
        return format!("<pre class=\"mermaid\">{escaped}</pre>\n");
    }

    let escaped_lang = notepad_codehl::escape_html(lang);
    let lang_opt = if lang.is_empty() { None } else { Some(lang) };
    let highlighted = notepad_codehl::highlight_html_inner(code, lang_opt, syntect_theme);

    let mut out = String::with_capacity(highlighted.len() + escaped_lang.len() * 2 + 160);
    out.push_str("<div class=\"codebox\" data-lang=\"");
    out.push_str(&escaped_lang);
    out.push_str("\"><div class=\"codebox-header\"><span class=\"codebox-lang\">");
    out.push_str(&escaped_lang);
    out.push_str("</span>");
    if !standalone {
        out.push_str("<button class=\"codebox-copy\" type=\"button\">Copy</button>");
    }
    out.push_str("</div><pre><code>");
    out.push_str(&highlighted);
    out.push_str("</code></pre></div>\n");
    out
}

fn rewrite_url(url: &str, opts: &RenderOptions<'_>, is_image: bool) -> String {
    let asset_base_url = &opts.asset_base_url;
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('#') || trimmed.starts_with("//") {
        return trimmed.to_string();
    }
    if !asset_base_url.is_empty() && trimmed.starts_with(asset_base_url) {
        return trimmed.to_string();
    }

    if let Some(scheme) = extract_scheme(trimmed) {
        return match scheme.as_str() {
            "javascript" | "vbscript" => neutralized_url(is_image),
            "notepad-note" if opts.standalone => neutralized_url(is_image),
            "data" => {
                if !is_image && is_dangerous_data_url(trimmed) {
                    neutralized_url(is_image)
                } else {
                    trimmed.to_string()
                }
            }
            _ => trimmed.to_string(),
        };
    }

    if is_image {
        if let Some(inlined) = opts.inline_image.and_then(|inline| inline(trimmed)) {
            return inlined;
        }
    }
    if opts.standalone {
        return trimmed.to_string();
    }
    join_asset_url(asset_base_url, trimmed)
}

fn neutralized_url(is_image: bool) -> String {
    if is_image {
        String::new()
    } else {
        "#".to_string()
    }
}

/// 擷取 URL 的 scheme（小寫、不含冒號），忽略 ASCII 控制字元與空白以防混淆攻擊。
fn extract_scheme(url: &str) -> Option<String> {
    let cleaned: String = url
        .chars()
        .filter(|c| !c.is_ascii_control() && *c != ' ')
        .collect();
    let colon = cleaned.find(':')?;
    let candidate = &cleaned[..colon];
    let mut chars = candidate.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        Some(candidate.to_ascii_lowercase())
    } else {
        None
    }
}

fn is_dangerous_data_url(url: &str) -> bool {
    let cleaned: String = url
        .chars()
        .filter(|c| !c.is_ascii_control() && *c != ' ')
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("data:") else {
        return false;
    };
    rest.starts_with("text/html")
        || rest.starts_with("application/xhtml")
        || rest.starts_with("image/svg+xml")
}

fn join_asset_url(base: &str, relative: &str) -> String {
    let mut rel = relative;
    while let Some(stripped) = rel.strip_prefix("./") {
        rel = stripped;
    }
    let encoded = percent_encode_relative_path(rel);
    if base.is_empty() {
        return encoded;
    }
    let trimmed = encoded.trim_start_matches('/');
    if base.ends_with('/') {
        format!("{base}{trimmed}")
    } else {
        format!("{base}/{trimmed}")
    }
}

fn is_safe_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-_.~/?#&=+@:!$,;*()".contains(&b)
}

fn percent_encode_relative_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(bytes[i + 1] as char);
            out.push(bytes[i + 2] as char);
            i += 3;
            continue;
        }
        if is_safe_path_byte(b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiki_links_render_with_escaped_labels_and_missing_targets() {
        let md = "Before [[ One ]][[筆記|< & >]] [[Missing|Unknown]] [[ |blank]] after.";
        let resolve = |title: &str| match title {
            "One" => Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned()),
            "筆記" => Some("escaped\"&".to_owned()),
            _ => None,
        };
        let html = render(
            md,
            &RenderOptions {
                wiki_link: Some(&resolve),
                ..Default::default()
            },
        );
        assert!(html.contains(concat!(
            "<a class=\"wikilink\" href=\"notepad-note:01ARZ3NDEKTSV4RRFFQ69G5FAV\">One</a>",
            "<a class=\"wikilink\" href=\"notepad-note:escaped&quot;&amp;\">&lt; &amp; &gt;</a>"
        )));
        assert!(html.contains("<span class=\"wikilink missing\">Unknown</span> [[ |blank]]"));
        assert_eq!(wiki_links(md), ["One", "筆記", "Missing"]);
        assert!(render("[[One]]", &RenderOptions::default())
            .contains("<span class=\"wikilink missing\">One</span>"));
        assert!(render("[One](notepad-note:123)", &RenderOptions::default())
            .contains("<a href=\"notepad-note:123\">One</a>"));
    }

    #[test]
    fn plain_line_removes_markdown_markers() {
        for (line, expected) in [
            ("    - [ ] Write **release** notes", "Write release notes"),
            ("> Keep `it` small", "Keep it small"),
            ("## To Do", "To Do"),
            (
                "See [[Plan]] and [docs](https://example.com)",
                "See Plan and docs",
            ),
            ("中文筆記", "中文筆記"),
            ("---", "---"),
        ] {
            assert_eq!(plain_line(line), expected);
        }
    }

    #[test]
    fn wiki_links_skip_code_links_images_front_matter_and_html() {
        let md = r#"---
title: [[Metadata]]
---
`[[Inline code]]` [label [[Link text]]](https://example.com) ![alt [[Image text]]](a.png)

```
[[Fenced code]]
```

    [[Indented code]]

<div>[[HTML block]]</div>

Text <span title="[[Attribute]]">[[Inline HTML]]</span> \[[Escaped]] [[Visible]]
"#;
        assert_eq!(wiki_links(md), ["Visible"]);
        let html = render(md, &RenderOptions::default());
        assert_eq!(html.matches("class=\"wikilink missing\"").count(), 1);
        assert!(html.contains("[[Escaped]]"));
        assert!(html.contains("[[Inline HTML]]"));
    }

    #[test]
    fn wiki_links_find_inner_openings_and_use_titles_for_blank_labels() {
        let md = "See [[draft and [[Target]], [[[Target]]], [[ |blank [[Target]], \
                  [[Target|]], and [[Missing|   ]].";
        assert_eq!(
            wiki_links(md),
            ["Target", "Target", "Target", "Target", "Missing"]
        );
        let resolve = |title: &str| (title == "Target").then(|| "id".to_owned());
        let html = render(
            md,
            &RenderOptions {
                wiki_link: Some(&resolve),
                ..Default::default()
            },
        );
        let link = "<a class=\"wikilink\" href=\"notepad-note:id\">Target</a>";
        assert_eq!(html.matches(link).count(), 4);
        assert!(html.contains(&format!("[[draft and {link}, [{link}], [[ |blank {link}")));
        assert!(html.contains("<span class=\"wikilink missing\">Missing</span>"));
    }

    #[test]
    fn wiki_links_only_skip_contents_of_paired_inline_html() {
        let md = "# Vec<T> [[Heading]]\n\n\
                  Use Option<String> [[Prose]] or notepad-note:<ULID> [[Placeholder]].\n\n\
                  - Use Vec<T> [[Parent]]\n  - See [[Child]] </T>\n\n\
                  | Header |\n| --- |\n| Vec<T> [[Cell]] |\n\n\
                  Text <SPAN><b>[[HTML]]</b> [[Still HTML]]</span> [[After]].";
        assert_eq!(
            wiki_links(md),
            [
                "Heading",
                "Prose",
                "Placeholder",
                "Parent",
                "Child",
                "Cell",
                "After"
            ]
        );
        let html = render(md, &RenderOptions::default());
        assert_eq!(html.matches("class=\"wikilink missing\"").count(), 7);
        assert!(html.contains("[[HTML]]"));
        assert!(html.contains("[[Still HTML]]"));
    }

    #[test]
    fn wiki_links_respect_escapes_on_each_bracket() {
        for escaped in [
            r"\[[Escaped]]",
            r"\[\[Escaped]]",
            r"\[\[Escaped\]\]",
            r"[\[Escaped]]",
            r"[[Escaped\]]",
            r"[[Escaped]\]",
        ] {
            let md = format!(r"{escaped} [[Visible]] \\[[Even]]");
            assert_eq!(wiki_links(&md), ["Visible", "Even"], "{md}");
            let html = render(&md, &RenderOptions::default());
            assert!(html.contains("[[Escaped]]"), "{html}");
            assert_eq!(
                html.matches("class=\"wikilink missing\"").count(),
                2,
                "{html}"
            );
        }
    }

    #[test]
    fn front_matter_is_skipped_at_file_start() {
        let md = "\
---
title: 會議記錄
created: 2026-12-01T21:30:00+08:00
---

# 會議記錄

內文段落。
";
        let html = render(md, &RenderOptions::default());
        assert!(!html.contains("title:"));
        assert!(!html.contains("created:"));
        assert!(html.contains("<h1>會議記錄</h1>"));
        assert!(html.contains("<p>內文段落。</p>"));
    }

    #[test]
    fn front_matter_handles_bom_crlf_and_preserves_body_rules() {
        let md = "\u{feff}---\r\ntitle: 測試\r\n---\r\n前段\r\n\r\n---\r\n\r\n後段\r\n";
        let html = render(md, &RenderOptions::default());
        assert!(!html.contains("title:"));
        assert!(html.contains("<p>前段</p>"));
        assert!(html.contains("<hr />"));
        assert!(html.contains("<p>後段</p>"));
    }

    #[test]
    fn unclosed_rule_at_start_is_not_swallowed_as_front_matter() {
        let md = "---\n\n第一段\n";
        let html = render(md, &RenderOptions::default());
        assert!(html.contains("<hr />"));
        assert!(html.contains("<p>第一段</p>"));
    }

    #[test]
    fn mermaid_block_renders_escaped_pre_case_insensitively() {
        let md = "\
```Mermaid
graph TD
    A[\"x < y & z\"] --> B
    C --> D</pre><script>alert(1)</script>
```
";
        let html = render(md, &RenderOptions::default());
        assert!(html.contains("<pre class=\"mermaid\">"));
        assert!(html.contains("</pre>"));
        assert!(!html.contains("class=\"codebox\""));
        assert!(html.contains("&lt;"));
        assert!(html.contains("&amp;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;/pre&gt;&lt;script&gt;alert(1)&lt;/script&gt;"));
    }

    #[test]
    fn codebox_renders_structure_language_label_copy_button_and_highlighting() {
        let md = "\
```rust
fn main() {
    println!(\"hello\");
}
```
";
        let opts = RenderOptions {
            theme: "solarized".to_string(),
            appearance: Appearance::Dark,
            ..RenderOptions::default()
        };
        let html = render(md, &opts);
        assert!(html.contains("<div class=\"codebox\" data-lang=\"rust\">"));
        assert!(html.contains("<div class=\"codebox-header\">"));
        assert!(html.contains("<span class=\"codebox-lang\">rust</span>"));
        assert!(html.contains("<button class=\"codebox-copy\" type=\"button\">Copy</button>"));
        assert!(html.contains("<pre><code>"));
        assert!(html.contains("<span style=\"color:#"));
        assert!(html.contains("</code></pre></div>"));
    }

    #[test]
    fn indented_and_unknown_language_code_blocks_fall_back_to_plain() {
        let md = "\
```unknown-lang-xyz
let a = b < c && d > e;
```

    indented <tag> & text
";
        let html = render(md, &RenderOptions::default());
        assert!(html.contains("<div class=\"codebox\" data-lang=\"unknown-lang-xyz\">"));
        assert!(html.contains("<span class=\"codebox-lang\">unknown-lang-xyz</span>"));
        assert!(html.contains("let a = b &lt; c &amp;&amp; d &gt; e;"));
        assert!(!html.contains("<span style="));

        assert!(html.contains("<div class=\"codebox\" data-lang=\"\">"));
        assert!(html.contains("<span class=\"codebox-lang\"></span>"));
        assert!(html.contains("indented &lt;tag&gt; &amp; text"));
    }

    #[test]
    fn image_and_link_paths_rewrite_relative_and_percent_encode_cjk() {
        let md = "\
![英文圖](assets/01JE8Z/pic.png)
![中文圖](assets/01JE8Z/中文.png)
![含空白](<assets/01JE8Z/中文 圖片.png>)
![前導點](./assets/a.png)
![已編碼](assets/%E4%B8%AD%E6%96%87.png)
![外部](https://example.com/a.png)
![資料](data:image/png;base64,AAAA)
![已有協定](vault://assets/keep.png)
[相對連結](notes/附錄.md)
[錨點](#section-1)
[郵件](mailto:test@example.com)
<auto@example.com>
";
        let html = render(md, &RenderOptions::default());
        assert!(html.contains("src=\"vault://assets/01JE8Z/pic.png\""));
        assert!(html.contains("src=\"vault://assets/01JE8Z/%E4%B8%AD%E6%96%87.png\""));
        let expected_spaced =
            "src=\"vault://assets/01JE8Z/%E4%B8%AD%E6%96%87%20%E5%9C%96%E7%89%87.png\"";
        assert!(html.contains(expected_spaced));
        assert!(html.contains("src=\"vault://assets/a.png\""));
        assert!(html.contains("src=\"vault://assets/%E4%B8%AD%E6%96%87.png\""));
        assert!(!html.contains("%25E4"));
        assert!(html.contains("src=\"https://example.com/a.png\""));
        assert!(html.contains("src=\"data:image/png;base64,AAAA\""));
        assert!(html.contains("src=\"vault://assets/keep.png\""));
        assert!(html.contains("href=\"vault://notes/%E9%99%84%E9%8C%84.md\""));
        assert!(html.contains("href=\"#section-1\""));
        assert!(html.contains("href=\"mailto:test@example.com\""));
        assert!(html.contains("href=\"mailto:auto@example.com\""));
    }

    #[test]
    fn custom_asset_base_url_without_trailing_slash() {
        let opts = RenderOptions {
            asset_base_url: "https://preview.local/vault".to_string(),
            ..RenderOptions::default()
        };
        let html = render("![img](assets/pic.png)", &opts);
        assert!(html.contains("src=\"https://preview.local/vault/assets/pic.png\""));
    }

    #[test]
    fn xss_raw_html_and_dangerous_urls_are_escaped_or_neutralized() {
        let md = "\
<script>alert('xss')</script>

行內 <img src=\"x\" onerror=\"alert(1)\"> 測試。

<img src=x onerror=alert(2)>

[點我](javascript:alert(1))
[大小寫](JaVaScRiPt:alert(2))
[實體混淆](java&#x09;script:alert(3))
[VBS](vbscript:msgbox(1))
[資料HTML](data:text/html,<script>alert(4)</script>)
![壞圖](javascript:alert(5))
![屬性逃逸](<x\" onerror=\"alert(6)>)
";
        let html = render(md, &RenderOptions::default());
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;alert('xss')&lt;/script&gt;"));
        assert!(!html.contains("<img src=\"x\""));
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;img src=\"x\" onerror=\"alert(1)\"&gt;"));
        assert!(html.contains("&lt;img src=x onerror=alert(2)&gt;"));

        let lower = html.to_ascii_lowercase();
        assert!(!lower.contains("javascript:"));
        assert!(!lower.contains("vbscript:"));
        assert!(!lower.contains("data:text/html"));
        assert!(html.contains("<a href=\"#\">點我</a>"));
        assert!(html.contains("<a href=\"#\">大小寫</a>"));
        assert!(html.contains("<a href=\"#\">實體混淆</a>"));
        assert!(html.contains("<img src=\"\" alt=\"壞圖\" />"));
        assert!(html.contains("src=\"vault://x%22%20onerror=%22alert(6)\""));
    }

    #[test]
    fn headings_use_utf16_offsets_in_the_original_text() {
        let md = "---\ntitle: 標題 🐹\n---\n前言 🐹\n\n# 第 **一** `章` [連結](x)\n\n```\n# 程式碼\n```\n\n底線\n標題\n---\n\n> ### 引用\n\n#\n";
        let found = headings(md);
        let summary: Vec<_> = found
            .iter()
            .map(|heading| (heading.level, heading.title.as_str()))
            .collect();
        assert_eq!(
            summary,
            [(1, "第 一 章 連結"), (2, "底線 標題"), (3, "引用"), (1, "")]
        );
        let units: Vec<u16> = md.encode_utf16().collect();
        for (heading, start) in found.iter().zip(["# 第", "底線", "### 引用", "#\n"]) {
            let rest = String::from_utf16(&units[heading.utf16_offset as usize..]).unwrap();
            assert!(rest.starts_with(start), "{rest}");
        }
        assert!(headings("沒有標題\n").is_empty());
    }

    #[test]
    fn gfm_tables_task_lists_strikethrough_and_footnotes_render() {
        let md = "\
| 欄位 | 數值 |
|---|:---:|
| 項目 | ~~舊值~~ |

- [ ] 未完成
- [x] 已完成

參考註腳[^note]。

[^note]: 這是註腳內容。
";
        let html = render(md, &RenderOptions::default());
        assert!(html.contains("<table>"));
        assert!(html.contains("<thead>"));
        assert!(html.contains("<th>欄位</th>"));
        assert!(html.contains("<td style=\"text-align: center\"><del>舊值</del></td>"));
        assert!(html.contains("type=\"checkbox\""));
        assert!(html.contains("checked=\"\""));
        assert!(html.contains("class=\"footnote-reference\""));
        assert!(html.contains("class=\"footnote-definition\""));
        assert!(html.contains("這是註腳內容。"));
    }
}
