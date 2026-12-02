use notepad_markdown::RenderOptions;
use notepad_theme::{builtin_registry, Appearance, Theme};

#[derive(uniffi::Record)]
pub struct PreviewContent {
    pub body_html: String,
    pub theme_css: String,
    pub data_theme: String,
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
    let theme = theme_by_id(&theme_id);
    let options = RenderOptions {
        theme: theme.id.clone(),
        appearance: theme.appearance,
        ..RenderOptions::default()
    };
    PreviewContent {
        body_html: notepad_markdown::render(&markdown, &options),
        theme_css: theme.to_css_variables(),
        data_theme: theme.appearance.as_str().to_owned(),
    }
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
