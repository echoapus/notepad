use std::fs::File;
use std::io::Read;
use std::path::Path;

use base64::prelude::{Engine, BASE64_STANDARD};
use notepad_markdown::RenderOptions;
use notepad_theme::{builtin_registry, Appearance, Theme};
use notepad_vault::{fs::checked_path, Note};
use percent_encoding::percent_decode_str;

#[derive(uniffi::Record)]
pub struct PreviewContent {
    pub body_html: String,
    pub theme_css: String,
    pub data_theme: String,
}

#[derive(uniffi::Record)]
pub struct PreviewStyle {
    pub font: String,
    pub font_size: f64,
    pub width: String,
}

#[uniffi::export]
pub fn preview_style_css(style: PreviewStyle) -> String {
    let family = match style.font.as_str() {
        "serif" => "Georgia, 'Times New Roman', serif",
        "monospace" => "var(--font-mono, monospace)",
        _ => "var(--font-sans, -apple-system, BlinkMacSystemFont, 'PingFang TC', sans-serif)",
    };
    let size = if style.font_size.is_finite() {
        style.font_size.clamp(10.0, 34.0)
    } else {
        17.0
    };
    let width = match style.width.as_str() {
        "narrow" => "36em",
        "wide" => "60em",
        "full" => "none",
        "medium-ios" => "728px", // 680px reading column + 2 × 24px margins
        "medium-macos" => "calc(37.35em + 3rem)", // 635px at 17px, the default editor column, plus margins
        _ => "80ch",
    };
    // Inject after the shared stylesheet so print uses the same typography and width.
    format!(
        "\nbody {{ font-family: {family}; font-size: {size:.1}px; }}\nmain#content {{ max-width: {width}; }}\n"
    )
}

#[derive(uniffi::Record)]
pub struct ThemeInfo {
    pub id: String,
    pub family: String,
    pub display_name: String,
    pub dark: bool,
}

#[derive(uniffi::Record)]
pub struct EditorPalette {
    pub background: String,
    pub foreground: String,
    pub selection: String,
    pub cursor: String,
}

#[uniffi::export]
pub fn render_preview(markdown: String, theme_id: String) -> PreviewContent {
    render_with_theme(&markdown, &theme_id, RenderOptions::default())
}

pub(crate) fn render_with_theme(
    markdown: &str,
    theme_id: &str,
    options: RenderOptions<'_>,
) -> PreviewContent {
    let theme = theme_by_id(theme_id);
    let options = RenderOptions {
        theme: theme.id.clone(),
        appearance: theme.appearance,
        ..options
    };
    PreviewContent {
        body_html: notepad_markdown::render(markdown, &options),
        theme_css: theme.to_css_variables(),
        data_theme: theme.appearance.as_str().to_owned(),
    }
}

pub(crate) fn render_export(
    note: &Note,
    theme_id: &str,
    root: &Path,
    resolve: &dyn Fn(&str) -> Option<String>,
    style_css: &str,
) -> String {
    let inline = |url: &str| inline_image(root, url);
    let preview = render_with_theme(
        &note.text,
        theme_id,
        RenderOptions {
            asset_base_url: String::new(),
            wiki_link: Some(resolve),
            inline_image: Some(&inline),
            standalone: true,
            ..Default::default()
        },
    );
    let title = notepad_codehl::escape_html(&note.title);
    let css = include_str!("../../../resources/style.css");
    let PreviewContent {
        body_html,
        theme_css,
        data_theme,
    } = preview;
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\" data-theme=\"{data_theme}\">\n<head>\n\
         <meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>\n{css}\n{theme_css}{style_css}</style>\n</head>\n\
         <body><main id=\"content\">{body_html}</main></body>\n</html>\n"
    )
}

fn inline_image(root: &Path, url: &str) -> Option<String> {
    const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
    let path = url.split(['?', '#']).next()?;
    let decoded = percent_decode_str(path).decode_utf8().ok()?;
    let relative = Path::new(decoded.trim_start_matches("./"));
    if relative
        .components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
    {
        return None;
    }
    let mime = match relative
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    };
    let path = checked_path(root, relative).ok()?;
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_IMAGE_BYTES)
        .then(|| format!("data:{mime};base64,{}", BASE64_STANDARD.encode(bytes)))
}

#[uniffi::export]
pub fn list_themes() -> Vec<ThemeInfo> {
    builtin_registry()
        .list()
        .into_iter()
        .map(|theme| ThemeInfo {
            id: theme.id.clone(),
            family: theme.name.clone(),
            display_name: theme.display_name.clone(),
            dark: theme.appearance == Appearance::Dark,
        })
        .collect()
}

#[uniffi::export]
pub fn resolve_theme(family: String, dark: bool) -> String {
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    builtin_registry()
        .get(&family, appearance)
        .filter(|theme| theme.appearance == appearance)
        .unwrap_or_else(|| default_theme(appearance))
        .id
        .clone()
}

#[uniffi::export]
pub fn editor_colors(theme_id: String) -> EditorPalette {
    let editor = &theme_by_id(&theme_id).editor;
    EditorPalette {
        background: editor.background.clone(),
        foreground: editor.foreground.clone(),
        selection: editor.selection.clone(),
        cursor: editor.caret.clone(),
    }
}

pub(crate) fn theme_by_id(id: &str) -> &'static Theme {
    builtin_registry()
        .get_by_id(id)
        .unwrap_or_else(|| default_theme(Appearance::Light))
}

fn default_theme(appearance: Appearance) -> &'static Theme {
    builtin_registry()
        .get("default", appearance)
        .expect("default theme is built in")
}
