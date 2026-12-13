//! B｜編輯與渲染：Markdown 轉 HTML（略過 front matter、Mermaid、code box、圖片路徑）（ARCHITECTURE 3.3, 6.3）

pub use notepad_theme::Appearance;

use pulldown_cmark::html;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

/// Markdown 預覽渲染選項。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOptions {
    /// 相對圖片與連結路徑的基底位址（預設為 `"vault://"`）。
    pub asset_base_url: String,
    /// 配色主題名稱或 ID（例如 `"default"`、`"solarized"`、`"nord"`，預設為 `"default"`）。
    pub theme: String,
    /// 外觀模式（淺色／深色，預設為 `Appearance::Light`）。
    pub appearance: Appearance,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            asset_base_url: "vault://".to_string(),
            theme: "default".to_string(),
            appearance: Appearance::Light,
        }
    }
}

impl RenderOptions {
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
pub fn render(md: &str, opts: &RenderOptions) -> String {
    let body = strip_front_matter(md);
    let syntect_theme = opts.syntect_theme_name();

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_FOOTNOTES);

    let parser = Parser::new_ext(body, options);
    let mut transformed: Vec<Event<'_>> = Vec::new();
    let mut in_code_block: Option<CodeBlockBuffer> = None;
    let mut in_html_block: Option<String> = None;

    for event in parser {
        if in_code_block.is_some() {
            match event {
                Event::Text(text) => {
                    if let Some(buf) = in_code_block.as_mut() {
                        buf.code.push_str(&text);
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if let Some(done) = in_code_block.take() {
                        let html_chunk = render_code_block(&done.lang, &done.code, &syntect_theme);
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
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let rewritten = if matches!(link_type, LinkType::Email) {
                    dest_url
                } else {
                    CowStr::from(rewrite_url(&dest_url, &opts.asset_base_url, false))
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
                let rewritten = CowStr::from(rewrite_url(&dest_url, &opts.asset_base_url, true));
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

fn render_code_block(lang: &str, code: &str, syntect_theme: &str) -> String {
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
    out.push_str("</span><button class=\"codebox-copy\" type=\"button\">Copy</button>");
    out.push_str("</div><pre><code>");
    out.push_str(&highlighted);
    out.push_str("</code></pre></div>\n");
    out
}

fn rewrite_url(url: &str, asset_base_url: &str, is_image: bool) -> String {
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
