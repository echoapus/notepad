use notepad_ffi as ffi;
use notepad_windows_api as api;
use tauri::State;

use crate::convert::{core_error, Convert};
use crate::{io_error, AppState};

pub(crate) type Result<T> = std::result::Result<T, api::Error>;

pub(crate) async fn background<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| io_error(format!("Could not complete the operation. {error}")))?
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) fn vault_warning(state: State<'_, AppState>) -> Result<Option<String>> {
    Ok(state
        .vault
        .as_ref()
        .map_err(Clone::clone)?
        .watch_warning
        .clone())
}

macro_rules! vault_command {
    ($name:ident($($arg:ident: $ty:ty),*) -> $out:ty, edit |$core:ident| $body:expr) => {
        vault_command!($name($($arg: $ty),*) -> $out, |$core|
            ($body).inspect(|_| $core.notify_edited())
        );
    };
    ($name:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$core:ident| $body:expr) => {
        #[tauri::command(rename_all = "snake_case")]
        pub(crate) async fn $name(state: State<'_, AppState>, $($arg: $ty),*) -> Result<$out> {
            let vault = state.vault.clone()?;
            background(move || {
                let $core = &vault.core;
                $body.map_err(core_error)
            }).await
        }
    };
}

vault_command!(
    list_vault(order: api::TreeOrder) -> api::VaultListing,
    |core| core.list_vault(order.convert()).map(Convert::convert)
);
vault_command!(list_conflicts() -> Vec<api::ConflictInfo>, |core|
    core.conflicts().map(|items| items.into_iter().map(Convert::convert).collect())
);
vault_command!(
    create_notebook(title: String) -> api::NotebookInfo,
    edit | core | core.create_notebook(title).map(Convert::convert)
);
vault_command!(
    rename_notebook(id: String, title: String) -> api::NotebookInfo,
    edit | core | core.rename_notebook(id, title).map(Convert::convert)
);
vault_command!(
    delete_notebook(id: String, notes: Vec<String>) -> (),
    edit | core | core.delete_notebook(id, notes)
);
vault_command!(
    merge_notebook(from: String, into: String) -> api::NotebookInfo,
    edit | core | core.merge_notebook(from, into).map(Convert::convert)
);
vault_command!(
    create_note(title: String, notebook: String) -> api::NoteSummary,
    edit | core | core.create_note(title, notebook).map(Convert::convert)
);
vault_command!(
    rename_note(id: String, title: String) -> api::NoteSummary,
    edit | core | core.rename_note(id, title).map(Convert::convert)
);
vault_command!(
    move_note(id: String, notebook: String) -> api::NoteSummary,
    edit | core | core.move_note(id, notebook).map(Convert::convert)
);
vault_command!(
    delete_note(id: String) -> (),
    edit | core | core.delete_note(id)
);
vault_command!(read_note(id: String) -> api::NoteDocument, |core| core
    .read_note(id)
    .map(Convert::convert));
vault_command!(
    save_note_if_unchanged(id: String, text: String, expected: String) -> api::NoteDocument,
    |core| core
        .save_note_if_unchanged(id, text, expected)
        .map(Convert::convert)
);
vault_command!(list_trash() -> Vec<api::TrashEntry>, |core|
    core.list_trash().map(|items| items.into_iter().map(Convert::convert).collect())
);
vault_command!(
    restore_note(id: String) -> api::NoteSummary,
    edit | core | core.restore_note(id).map(Convert::convert)
);
vault_command!(empty_trash() -> u32, edit |core| core.empty_trash());
vault_command!(purge_trash() -> u32, edit |core| core.purge_trash());
vault_command!(
    add_asset(note_id: String, bytes: Vec<u8>, ext: String) -> String,
    edit | core | core.add_asset(note_id, bytes, ext)
);

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn highlight(text: String, theme_id: String) -> Result<api::HighlightResult> {
    background(move || Ok(ffi::highlight(text, theme_id).convert())).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn apply_format(
    text: String,
    sel_start: u32,
    sel_end: u32,
    command: api::FormatCommand,
) -> Result<api::TextEdit> {
    background(move || Ok(ffi::apply_format(text, sel_start, sel_end, command.convert()).convert()))
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn format_state(text: String, cursor: u32) -> Result<api::FormatStateInfo> {
    background(move || Ok(ffi::format_state(text, cursor).convert())).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn render_preview(
    state: State<'_, AppState>,
    markdown: String,
    theme_id: String,
) -> Result<String> {
    let previews = state.previews.clone();
    background(move || previews.render(markdown, theme_id)).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn list_themes() -> Result<Vec<api::ThemeInfo>> {
    background(|| {
        Ok(ffi::list_themes()
            .into_iter()
            .map(Convert::convert)
            .collect())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn resolve_theme(family: String, dark: bool) -> Result<String> {
    background(move || Ok(ffi::resolve_theme(family, dark))).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn editor_colors(theme_id: String) -> Result<api::EditorPalette> {
    background(move || Ok(ffi::editor_colors(theme_id).convert())).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn word_stats(text: String) -> Result<api::WordStats> {
    background(move || Ok(ffi::word_stats(text).convert())).await
}
