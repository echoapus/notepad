//! B｜編輯與渲染：配色主題（淺／深色、syntect 主題、預覽 CSS 變數）（ARCHITECTURE 3.5）

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

/// 主題外觀模式（淺色／深色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    /// 對應的 CSS `data-theme` 字串值。
    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

/// 編輯模式各語法元素的配色定義（對應 ARCHITECTURE 3.1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorColors {
    pub background: String,
    pub foreground: String,
    pub caret: String,
    pub selection: String,
    pub heading: String,
    pub syntax_marker: String,
    pub strong: String,
    pub emphasis: String,
    pub strikethrough: String,
    pub inline_code_fg: String,
    pub inline_code_bg: String,
    pub code_block_bg: String,
    pub code_block_border: String,
    pub code_block_fg: String,
    pub code_block_label: String,
    pub mermaid_bg: String,
    pub mermaid_border: String,
    pub link_text: String,
    pub link_url: String,
    pub list_marker: String,
    pub blockquote: String,
    pub front_matter: String,
    pub table_pipe: String,
    pub horizontal_rule: String,
}

/// 預覽模式使用的 CSS 變數配色（對應 `resources/style.css`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewColors {
    pub bg: String,
    pub fg: String,
    pub muted_fg: String,
    pub heading_fg: String,
    pub link_fg: String,
    pub link_hover_fg: String,
    pub accent: String,
    pub border: String,
    pub inline_code_fg: String,
    pub inline_code_bg: String,
    pub code_bg: String,
    pub code_fg: String,
    pub code_border: String,
    pub code_header_bg: String,
    pub code_label_fg: String,
    pub blockquote_fg: String,
    pub blockquote_border: String,
    pub blockquote_bg: String,
    pub table_header_bg: String,
    pub table_stripe_bg: String,
    pub table_border: String,
    pub mermaid_bg: String,
}

/// 單一配色主題，同時定義編輯器語法上色、`syntect` 主題與預覽 CSS 變數。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    /// 唯一識別名稱，例如 `"solarized-dark"`。
    pub id: String,
    /// 主題系列名稱，例如 `"default"`、`"solarized"`、`"nord"`。
    pub name: String,
    /// 顯示用名稱，例如 `"Solarized Dark"`。
    pub display_name: String,
    /// 淺色或深色外觀。
    pub appearance: Appearance,
    /// 對應的 `syntect` 內建主題名稱。
    pub syntect_theme: String,
    /// 編輯器語法上色配色。
    pub editor: EditorColors,
    /// 預覽 HTML CSS 變數配色。
    pub preview: PreviewColors,
}

impl Theme {
    /// 從 TOML 字串載入單一主題。
    pub fn from_toml_str(input: &str) -> Result<Self, ThemeError> {
        toml::from_str(input).map_err(|err| ThemeError::Parse(err.to_string()))
    }

    /// 取得此主題所有預覽 CSS 變數的鍵值對（鍵已含 `--` 前綴，依名稱排序）。
    pub fn css_variables_map(&self) -> BTreeMap<&'static str, &str> {
        let p = &self.preview;
        BTreeMap::from([
            ("--accent", p.accent.as_str()),
            ("--bg", p.bg.as_str()),
            ("--blockquote-bg", p.blockquote_bg.as_str()),
            ("--blockquote-border", p.blockquote_border.as_str()),
            ("--blockquote-fg", p.blockquote_fg.as_str()),
            ("--border", p.border.as_str()),
            ("--code-bg", p.code_bg.as_str()),
            ("--code-border", p.code_border.as_str()),
            ("--code-fg", p.code_fg.as_str()),
            ("--code-header-bg", p.code_header_bg.as_str()),
            ("--code-label", p.code_label_fg.as_str()),
            ("--fg", p.fg.as_str()),
            ("--heading", p.heading_fg.as_str()),
            ("--inline-code-bg", p.inline_code_bg.as_str()),
            ("--inline-code-fg", p.inline_code_fg.as_str()),
            ("--link", p.link_fg.as_str()),
            ("--link-hover", p.link_hover_fg.as_str()),
            ("--mermaid-bg", p.mermaid_bg.as_str()),
            ("--muted", p.muted_fg.as_str()),
            ("--table-border", p.table_border.as_str()),
            ("--table-header-bg", p.table_header_bg.as_str()),
            ("--table-stripe-bg", p.table_stripe_bg.as_str()),
        ])
    }

    /// 產生 `:root { ... }` CSS 變數區塊，可直接嵌入預覽 HTML 的 `<style>` 中。
    pub fn to_css_variables(&self) -> String {
        self.to_css_rule(":root")
    }

    /// 以指定 CSS 選擇器產生變數定義區塊。
    pub fn to_css_rule(&self, selector: &str) -> String {
        let mut out = String::new();
        out.push_str(selector);
        out.push_str(" {\n");
        for (key, value) in self.css_variables_map() {
            out.push_str("  ");
            out.push_str(key);
            out.push_str(": ");
            out.push_str(value);
            out.push_str(";\n");
        }
        out.push_str("}\n");
        out
    }
}

/// 載入主題時可能發生的錯誤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeError {
    Io(String),
    Parse(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::Io(msg) => write!(f, "Failed to read theme file: {msg}"),
            ThemeError::Parse(msg) => write!(f, "Failed to parse theme TOML: {msg}"),
        }
    }
}

impl std::error::Error for ThemeError {}

const BUILTIN_TOMLS: &[&str] = &[
    include_str!("../../../../resources/themes/default-light.toml"),
    include_str!("../../../../resources/themes/default-dark.toml"),
    include_str!("../../../../resources/themes/solarized-light.toml"),
    include_str!("../../../../resources/themes/solarized-dark.toml"),
    include_str!("../../../../resources/themes/nord-light.toml"),
    include_str!("../../../../resources/themes/nord-dark.toml"),
];

/// 主題登錄庫，保存多組淺色／深色主題。
#[derive(Debug, Clone)]
pub struct ThemeRegistry {
    themes: Vec<Theme>,
}

impl ThemeRegistry {
    /// 載入打包在核心中的內建主題。
    pub fn load_builtin() -> Self {
        Self::from_toml_slices(BUILTIN_TOMLS).expect("built-in theme TOML must be valid")
    }

    /// 從多個 TOML 字串載入主題集合。
    pub fn from_toml_slices(sources: &[&str]) -> Result<Self, ThemeError> {
        let mut themes = Vec::with_capacity(sources.len());
        for src in sources {
            themes.push(Theme::from_toml_str(src)?);
        }
        sort_themes(&mut themes);
        Ok(Self { themes })
    }

    /// 從指定資料夾讀取所有 `.toml` 主題檔。
    pub fn from_dir(dir: &Path) -> Result<Self, ThemeError> {
        let entries = fs::read_dir(dir).map_err(|e| ThemeError::Io(e.to_string()))?;
        let mut themes = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| ThemeError::Io(e.to_string()))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let content = fs::read_to_string(&path)
                .map_err(|e| ThemeError::Io(format!("{}: {e}", path.display())))?;
            let theme = Theme::from_toml_str(&content)
                .map_err(|e| ThemeError::Parse(format!("{}: {e}", path.display())))?;
            themes.push(theme);
        }
        sort_themes(&mut themes);
        Ok(Self { themes })
    }

    /// 列出所有已載入的主題（依名稱與淺／深色排序）。
    pub fn list(&self) -> Vec<&Theme> {
        self.themes.iter().collect()
    }

    /// 列出所有不重複的主題系列名稱（例如 `"default"`、`"nord"`、`"solarized"`）。
    pub fn list_families(&self) -> Vec<String> {
        let mut names: Vec<String> = self.themes.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// 依主題系列名稱與外觀取得主題。
    ///
    /// 也支援傳入完整 `id`（例如 `"solarized-dark"`），此時會優先比對完全符合的 `id`。
    pub fn get(&self, name: &str, appearance: Appearance) -> Option<&Theme> {
        let needle = name.trim();
        if needle.is_empty() {
            return self.get("default", appearance);
        }
        // 1. 依系列名稱＋外觀查找
        if let Some(theme) = self
            .themes
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(needle) && t.appearance == appearance)
        {
            return Some(theme);
        }
        // 2. 依完整 id 查找（若呼叫端直接傳入如 "solarized-dark"）
        self.themes
            .iter()
            .find(|t| t.id.eq_ignore_ascii_case(needle))
    }

    /// 依唯一 `id` 精確查找主題。
    pub fn get_by_id(&self, id: &str) -> Option<&Theme> {
        self.themes
            .iter()
            .find(|t| t.id.eq_ignore_ascii_case(id.trim()))
    }
}

fn sort_themes(themes: &mut [Theme]) {
    themes.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.appearance.cmp(&b.appearance))
            .then_with(|| a.id.cmp(&b.id))
    });
}

static BUILTIN_REGISTRY: OnceLock<ThemeRegistry> = OnceLock::new();

/// 取得內建主題登錄庫（單例，只解析一次）。
pub fn builtin_registry() -> &'static ThemeRegistry {
    BUILTIN_REGISTRY.get_or_init(ThemeRegistry::load_builtin)
}

/// 從 TOML 字串載入單一主題。
pub fn load_from_str(input: &str) -> Result<Theme, ThemeError> {
    Theme::from_toml_str(input)
}

/// 從資料夾載入所有 `.toml` 主題檔。
pub fn load_from_dir(dir: &Path) -> Result<ThemeRegistry, ThemeError> {
    ThemeRegistry::from_dir(dir)
}

/// 列出所有內建主題。
pub fn list() -> Vec<&'static Theme> {
    builtin_registry().list()
}

/// 從內建主題中依名稱與外觀取得主題。
pub fn get(name: &str, appearance: Appearance) -> Option<&'static Theme> {
    builtin_registry().get(name, appearance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn builtin_themes_load_and_have_all_six_variants() {
        let themes = list();
        assert_eq!(themes.len(), 6);
        assert!(get("default", Appearance::Light).is_some());
        assert!(get("default", Appearance::Dark).is_some());
        assert!(get("solarized", Appearance::Light).is_some());
        assert!(get("solarized", Appearance::Dark).is_some());
        assert!(get("nord", Appearance::Light).is_some());
        assert!(get("nord", Appearance::Dark).is_some());
    }

    #[test]
    fn default_theme_text_has_accessible_contrast() {
        fn luminance(hex: &str) -> f64 {
            let rgb = u32::from_str_radix(hex.strip_prefix('#').unwrap(), 16).unwrap();
            let linear = |shift: u32| {
                let channel = f64::from((rgb >> shift) & 0xff) / 255.0;
                if channel <= 0.04045 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
        }

        for appearance in [Appearance::Light, Appearance::Dark] {
            let theme = get("default", appearance).unwrap();
            let e = &theme.editor;
            let p = &theme.preview;
            let assert_contrast = |role: &str, foreground: &str, background: &str| {
                let fg = luminance(foreground);
                let bg = luminance(background);
                let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{} {role}: {foreground} on {background} has contrast {ratio:.2}:1",
                    theme.id
                );
            };

            for (role, foreground) in [
                ("body", &e.foreground),
                ("heading", &e.heading),
                ("marker", &e.syntax_marker),
                ("strong", &e.strong),
                ("emphasis", &e.emphasis),
                ("strikethrough", &e.strikethrough),
                ("link", &e.link_text),
                ("URL", &e.link_url),
                ("list marker", &e.list_marker),
                ("quote", &e.blockquote),
                ("front matter", &e.front_matter),
                ("table pipe", &e.table_pipe),
                ("horizontal rule", &e.horizontal_rule),
            ] {
                assert_contrast(role, foreground, &e.background);
            }
            for (role, foreground, background) in [
                ("selected text", &e.foreground, &e.selection),
                ("inline code", &e.inline_code_fg, &e.inline_code_bg),
                ("inline code delimiter", &e.syntax_marker, &e.inline_code_bg),
                ("code block", &e.code_block_fg, &e.code_block_bg),
                ("code block label", &e.code_block_label, &e.code_block_bg),
                ("code fence", &e.syntax_marker, &e.code_block_bg),
                ("Mermaid source", &e.code_block_fg, &e.mermaid_bg),
                ("Mermaid fence", &e.syntax_marker, &e.mermaid_bg),
                ("preview inline code", &p.inline_code_fg, &p.inline_code_bg),
                ("preview code", &p.code_fg, &p.code_bg),
                ("preview code label", &p.code_label_fg, &p.code_header_bg),
                ("preview copy status", &p.accent, &p.code_header_bg),
                ("preview code hover", &p.fg, &p.code_bg),
            ] {
                assert_contrast(role, foreground, background);
            }
            for background in [
                &p.bg,
                &p.blockquote_bg,
                &p.table_header_bg,
                &p.table_stripe_bg,
                &p.mermaid_bg,
            ] {
                for (role, foreground) in [
                    ("preview body", &p.fg),
                    ("preview heading", &p.heading_fg),
                    ("preview muted text", &p.muted_fg),
                    ("preview quote", &p.blockquote_fg),
                    ("preview link", &p.link_fg),
                    ("preview link hover", &p.link_hover_fg),
                ] {
                    assert_contrast(role, foreground, background);
                }
            }
        }
    }

    #[test]
    fn all_builtin_themes_reference_valid_syntect_themes() {
        for theme in list() {
            assert!(
                notepad_codehl::has_theme(&theme.syntect_theme),
                "主題 {} 指定的 syntect 主題 '{}' 不存在",
                theme.id,
                theme.syntect_theme
            );
        }
    }

    #[test]
    fn load_from_resources_dir_matches_builtin() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../resources/themes");
        let reg = load_from_dir(&dir).expect("應該能從 resources/themes 載入所有主題");
        assert_eq!(reg.list().len(), 6);
        assert_eq!(
            reg.get("solarized", Appearance::Dark).unwrap().id,
            "solarized-dark"
        );
    }

    #[test]
    fn to_css_variables_outputs_valid_root_block() {
        let theme = get("nord", Appearance::Dark).unwrap();
        let css = theme.to_css_variables();
        assert!(css.starts_with(":root {\n"));
        assert!(css.ends_with("}\n"));
        assert!(css.contains("--bg: #2e3440;"));
        assert!(css.contains("--code-bg: #3b4252;"));
        assert!(css.contains("--mermaid-bg: #3b4252;"));
    }

    #[test]
    fn invalid_toml_returns_parse_error() {
        let err = load_from_str("not valid toml = [").unwrap_err();
        assert!(matches!(err, ThemeError::Parse(_)));
    }
}
