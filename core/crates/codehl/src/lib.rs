//! B｜編輯與渲染：syntect 程式語言上色（區段／HTML）、語言清單（ARCHITECTURE 3.3）

use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Style as SyntectStyle, Theme, ThemeSet};
use syntect::parsing::{SyntaxDefinition, SyntaxReference, SyntaxSet, SyntaxSetBuilder};
use syntect::util::LinesWithEndings;

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static SWIFT_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// 內建語法不含 Swift。另建一組，不必為了加入一種語言而載入並重建全部內建語法。
fn swift_set() -> &'static SyntaxSet {
    SWIFT_SET.get_or_init(|| {
        let source = include_str!("../syntaxes/Swift.sublime-syntax");
        let mut builder = SyntaxSetBuilder::new();
        builder.add(
            SyntaxDefinition::load_from_str(source, true, None)
                .expect("bundled Swift syntax is valid"),
        );
        builder.build()
    })
}

fn theme_set() -> &'static ThemeSet {
    THEME_SET.get_or_init(ThemeSet::load_defaults)
}

/// RGBA 色彩值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// 轉換為 CSS 十六進位色碼（不透明時輸出 `#rrggbb`，含透明度時輸出 `#rrggbbaa`）。
    pub fn to_hex(self) -> String {
        if self.a == 0xff {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

/// 單一上色區段的文字樣式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    pub foreground: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl From<SyntectStyle> for Style {
    fn from(s: SyntectStyle) -> Self {
        Self {
            foreground: Color {
                r: s.foreground.r,
                g: s.foreground.g,
                b: s.foreground.b,
                a: s.foreground.a,
            },
            bold: s.font_style.contains(FontStyle::BOLD),
            italic: s.font_style.contains(FontStyle::ITALIC),
            underline: s.font_style.contains(FontStyle::UNDERLINE),
        }
    }
}

/// 編輯器用的程式碼上色區段（位置單位為 UTF-16 code unit）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start_utf16: usize,
    pub end_utf16: usize,
    pub style: Style,
}

/// 供語言選單使用的程式語言資訊。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageInfo {
    /// 語言顯示名稱（例如 `"Rust"`、`"Python"`）。
    pub name: String,
    /// 可用於 code fence 標記的代碼／副檔名清單（例如 `["rs"]`）。
    pub tokens: Vec<String>,
}

/// 列出所有內建支援的程式語言（依名稱排序），供編輯器語言選單使用。
pub fn list_languages() -> Vec<LanguageInfo> {
    let mut langs: Vec<LanguageInfo> = syntax_set()
        .syntaxes()
        .iter()
        .chain(swift_set().syntaxes())
        .filter(|s| !s.hidden)
        .map(|s| {
            let mut tokens: Vec<String> = s
                .file_extensions
                .iter()
                .map(|ext| ext.to_ascii_lowercase())
                .collect();
            tokens.sort();
            tokens.dedup();
            LanguageInfo {
                name: s.name.clone(),
                tokens,
            }
        })
        .collect();
    langs.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    langs
}

/// 列出 `syntect` 內建的所有主題名稱（已排序）。
pub fn list_themes() -> Vec<String> {
    let mut names: Vec<String> = theme_set().themes.keys().cloned().collect();
    names.sort();
    names
}

/// 檢查指定的 `syntect` 主題是否存在。
pub fn has_theme(theme_name: &str) -> bool {
    theme_set().themes.contains_key(theme_name)
}

/// 依據主題名稱取得對應的 `syntect` 主題；若找不到則安全退回預設主題。
fn resolve_theme(theme_name: &str) -> &'static Theme {
    let ts = theme_set();
    if let Some(theme) = ts.themes.get(theme_name) {
        return theme;
    }
    // 若傳入名稱帶 dark/light 提示，挑選相近的預設主題
    let lower = theme_name.to_ascii_lowercase();
    let fallback = if lower.contains("dark") {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    ts.themes
        .get(fallback)
        .or_else(|| ts.themes.values().next())
        .expect("syntect default ThemeSet is never empty")
}

/// 依據語言代碼或名稱解析對應的 `SyntaxReference` 與它所屬的 `SyntaxSet`。
/// 若 `lang` 為空、空白或無法辨識，回傳 `None`（呼叫端退回純等寬文字）。
fn resolve_syntax(lang: &str) -> Option<(&'static SyntaxReference, &'static SyntaxSet)> {
    let trimmed = lang.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("swift") {
        let ss = swift_set();
        return ss.syntaxes().first().map(|syntax| (syntax, ss));
    }
    let ss = syntax_set();

    // 1. 直接用 syntect 的 token / 副檔名 / 名稱查找
    if let Some(s) = ss.find_syntax_by_token(trimmed) {
        return Some((s, ss));
    }

    // 2. 常見 Markdown fence 別名映射
    let lower = trimmed.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "rust" => Some("rs"),
        "python" | "py3" => Some("py"),
        "javascript" | "jsx" | "mjs" | "cjs" => Some("js"),
        "typescript" | "ts" | "tsx" => Some("js"), // syntect 內建無 TS 時退回 JS 語法
        "shell" | "bash" | "zsh" | "shellscript" | "console" => Some("sh"),
        "csharp" | "c#" => Some("cs"),
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => Some("cpp"),
        "objc" | "objective-c" => Some("m"),
        "yml" | "yaml" => Some("yaml"),
        "markdown" | "md" => Some("md"),
        "jsonc" => Some("json"),
        "dockerfile" => Some("Dockerfile"),
        "golang" => Some("go"),
        "rb" | "ruby" => Some("rb"),
        "kt" | "kotlin" => Some("java"),
        "text" | "plain" | "plaintext" | "txt" => return None,
        _ => None,
    };

    if let Some(alias) = mapped {
        if let Some(s) = ss.find_syntax_by_token(alias) {
            return Some((s, ss));
        }
    }

    // 3. 不分大小寫比對語法名稱與副檔名
    ss.syntaxes()
        .iter()
        .find(|s| {
            s.name.eq_ignore_ascii_case(trimmed)
                || s.file_extensions
                    .iter()
                    .any(|ext| ext.eq_ignore_ascii_case(trimmed))
        })
        .map(|s| (s, ss))
}

/// 檢查語言名稱是否能解析到內建語法。
pub fn is_language_supported(lang: &str) -> bool {
    resolve_syntax(lang).is_some()
}

/// 為編輯器計算程式碼上色區段，所有位置皆以 UTF-16 code unit 計。
///
/// 未知或未指定的語言不會 panic，會回傳空清單（由編輯器以純等寬樣式顯示）。
pub fn highlight_spans(code: &str, lang: Option<&str>, theme_name: &str) -> Vec<Span> {
    let Some((syntax, ss)) = lang.and_then(resolve_syntax) else {
        return Vec::new();
    };
    let theme = resolve_theme(theme_name);
    let mut highlighter = HighlightLines::new(syntax, theme);

    let mut spans: Vec<Span> = Vec::new();
    let mut utf16_offset: usize = 0;

    for line in LinesWithEndings::from(code) {
        let Ok(ranges) = highlighter.highlight_line(line, ss) else {
            utf16_offset += line.encode_utf16().count();
            continue;
        };

        for (syntect_style, piece) in ranges {
            let piece_len = piece.encode_utf16().count();
            if piece_len == 0 {
                continue;
            }
            let start = utf16_offset;
            let end = start + piece_len;
            utf16_offset = end;

            let style = Style::from(syntect_style);
            if let Some(last) = spans.last_mut() {
                if last.end_utf16 == start && last.style == style {
                    last.end_utf16 = end;
                    continue;
                }
            }
            spans.push(Span {
                start_utf16: start,
                end_utf16: end,
                style,
            });
        }
    }

    spans
}

/// 逸出 HTML 特殊字元，避免程式碼內容造成 XSS 或破壞版面。
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 為預覽模式產生上色後的 `<pre class="codehl"><code>...</code></pre>` HTML。
///
/// - 使用行內色彩樣式（與編輯模式共用同一個 `syntect` 主題），背景色交給 CSS 變數控制。
/// - 未知或未指定的語言會退回純等寬文字（已逸出 HTML），絕不 panic。
pub fn highlight_html(code: &str, lang: Option<&str>, theme_name: &str) -> String {
    let inner = highlight_html_inner(code, lang, theme_name);
    format!("<pre class=\"codehl\"><code>{inner}</code></pre>")
}

/// 產生 `<code>` 內部已逸出且帶行內樣式的 HTML 片段。
pub fn highlight_html_inner(code: &str, lang: Option<&str>, theme_name: &str) -> String {
    let Some((syntax, ss)) = lang.and_then(resolve_syntax) else {
        return escape_html(code);
    };

    let theme = resolve_theme(theme_name);
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut out = String::with_capacity(code.len() * 2);

    let mut current_style: Option<Style> = None;
    let mut buf = String::new();

    let flush = |out: &mut String, style: Option<Style>, buf: &mut String| {
        if buf.is_empty() {
            return;
        }
        if let Some(style) = style {
            let mut css = format!("color:{}", style.foreground.to_hex());
            if style.bold {
                css.push_str(";font-weight:bold");
            }
            if style.italic {
                css.push_str(";font-style:italic");
            }
            if style.underline {
                css.push_str(";text-decoration:underline");
            }
            out.push_str("<span style=\"");
            out.push_str(&css);
            out.push_str("\">");
            out.push_str(&escape_html(buf));
            out.push_str("</span>");
        } else {
            out.push_str(&escape_html(buf));
        }
        buf.clear();
    };

    for line in LinesWithEndings::from(code) {
        let Ok(ranges) = highlighter.highlight_line(line, ss) else {
            flush(&mut out, current_style.take(), &mut buf);
            out.push_str(&escape_html(line));
            continue;
        };

        for (syntect_style, piece) in ranges {
            if piece.is_empty() {
                continue;
            }
            let style = Style::from(syntect_style);
            if current_style == Some(style) {
                buf.push_str(piece);
            } else {
                flush(&mut out, current_style, &mut buf);
                current_style = Some(style);
                buf.push_str(piece);
            }
        }
    }
    flush(&mut out, current_style, &mut buf);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_languages_contains_common_languages() {
        let langs = list_languages();
        assert!(!langs.is_empty());
        assert!(langs.iter().any(|l| l.name == "Rust"));
        assert!(langs.iter().any(|l| l.name == "Python"));
        assert!(langs.iter().any(|l| l.name == "JavaScript"));
    }

    #[test]
    fn swift_is_listed_and_highlighted() {
        assert!(list_languages()
            .iter()
            .any(|l| l.name == "Swift" && l.tokens == ["swift"]));
        let code = "func greet(_ name: String) -> String {\n    \"Hello, \\(name.uppercased())\" // 你好\n}\n";
        let theme = "base16-ocean.dark";
        let spans = highlight_spans(code, Some("Swift"), theme);
        assert_eq!(spans.last().unwrap().end_utf16, code.encode_utf16().count());
        let colors: std::collections::HashSet<_> =
            spans.iter().map(|s| s.style.foreground).collect();
        assert!(colors.len() >= 4, "{colors:?}");
        // 字串與插值結束後要回到一般程式碼，最後的 } 才會和開頭的 { 同色
        let color_at = |needle: usize| {
            spans
                .iter()
                .find(|s| (s.start_utf16..s.end_utf16).contains(&needle))
                .unwrap()
                .style
                .foreground
        };
        let open = code.find('{').unwrap();
        let close = code.encode_utf16().count() - 2;
        assert_eq!(color_at(open), color_at(close));
    }

    #[test]
    fn list_themes_contains_expected_defaults() {
        let themes = list_themes();
        assert!(themes.contains(&"InspiredGitHub".to_string()));
        assert!(themes.contains(&"base16-ocean.dark".to_string()));
        assert!(themes.contains(&"Solarized (light)".to_string()));
        assert!(themes.contains(&"Solarized (dark)".to_string()));
    }

    #[test]
    fn highlight_spans_rust_utf16_with_cjk_and_emoji() {
        let code = "fn main() {\n    let s = \"你好🦀\";\n}\n";
        let spans = highlight_spans(code, Some("rust"), "base16-ocean.dark");
        assert!(!spans.is_empty());

        let total_utf16 = code.encode_utf16().count();
        assert_eq!(spans.first().unwrap().start_utf16, 0);
        assert_eq!(spans.last().unwrap().end_utf16, total_utf16);

        // 確認每個區段連續且合法
        for window in spans.windows(2) {
            assert_eq!(window[0].end_utf16, window[1].start_utf16);
        }
        // 🦀 佔 2 個 UTF-16 code unit，「你好」各佔 1 個，總長度應與 UTF-8 位元組數不同
        assert_ne!(total_utf16, code.len());
    }

    #[test]
    fn unknown_and_missing_language_do_not_panic() {
        let code = "<script>alert('xss')</script>\n";
        assert!(highlight_spans(code, None, "InspiredGitHub").is_empty());
        assert!(highlight_spans(code, Some(""), "InspiredGitHub").is_empty());
        assert!(highlight_spans(code, Some("nonexistent-lang-xyz"), "InspiredGitHub").is_empty());

        let html = highlight_html(code, Some("nonexistent-lang-xyz"), "InspiredGitHub");
        assert!(html.starts_with("<pre class=\"codehl\"><code>"));
        assert!(html.ends_with("</code></pre>"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn highlight_html_escapes_code_and_applies_inline_styles() {
        let code = "let x = a < b && c > d;\n";
        let html = highlight_html(code, Some("rs"), "Solarized (light)");
        assert!(html.contains("<span style=\"color:#"));
        assert!(html.contains("&lt;"));
        assert!(html.contains("&amp;&amp;"));
        assert!(html.contains("&gt;"));
    }

    #[test]
    fn unknown_theme_falls_back_safely() {
        let code = "fn foo() {}\n";
        let spans = highlight_spans(code, Some("rust"), "no-such-theme-dark");
        assert!(!spans.is_empty());
    }
}
