use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use notepad_ffi as ffi;
use notepad_windows_api as api;
use tauri::{AppHandle, Manager, State, Url};
use tauri_plugin_dialog::DialogExt;

use crate::convert::{core_error, Convert};
use crate::{default_vault_path, io_error, open_vault, user_home, vault_setting_path, AppState};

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
    Ok(state.vault()?.watch_warning.clone())
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn show_notes_folder(state: State<'_, AppState>) -> Result<()> {
    let path = state.vault()?.location.clone();
    background(move || {
        let mut child = std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map_err(|error| io_error(format!("Could not open the notes folder. {error}")))?;
        // Reap the opener without waiting for the file manager to close.
        drop(std::thread::spawn(move || {
            let _ = child.wait();
        }));
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) fn vault_location(state: State<'_, AppState>) -> Option<String> {
    state.vault().ok().map(|vault| vault.location.clone())
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn change_notes_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>> {
    let previous = state.vault().ok();
    let selected = background({
        let app = app.clone();
        let directory = previous
            .as_ref()
            .map(|vault| PathBuf::from(&vault.location))
            .or_else(|| {
                default_vault_path()
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf))
            });
        move || {
            let mut dialog = app.dialog().file().set_title("Choose Notes Folder");
            if let Some(window) = app.get_webview_window("main") {
                dialog = dialog.set_parent(&window);
            }
            if let Some(directory) = directory {
                dialog = dialog.set_directory(directory);
            }
            dialog
                .blocking_pick_folder()
                .map(|file| {
                    file.into_path().map_err(|error| {
                        io_error(format!("Could not select the notes folder. {error}"))
                    })
                })
                .transpose()
        }
    })
    .await?;
    let Some(path) = selected else {
        return Ok(None);
    };
    let (vault, location) = background(move || {
        let canonical = path
            .canonicalize()
            .map_err(|error| io_error(format!("Could not open the notes folder. {error}")))?;
        if !canonical.is_dir() {
            return Err(io_error("Choose a folder for your notes."));
        }
        let vault = match previous.as_ref().filter(|vault| vault.root == canonical) {
            Some(vault) => vault.clone(),
            None => open_vault(app.clone(), path)?,
        };
        let location = vault.location.clone();
        let setting = vault_setting_path(&app)?;
        fs::create_dir_all(setting.parent().expect("settings directory")).map_err(|error| {
            io_error(format!("Could not save the notes folder setting. {error}"))
        })?;
        let temporary = setting.with_extension("tmp");
        fs::write(&temporary, &location)
            .and_then(|()| fs::rename(&temporary, &setting))
            .map_err(|error| {
                let _ = fs::remove_file(&temporary);
                io_error(format!("Could not save the notes folder setting. {error}"))
            })?;
        if let Some(previous) = previous.filter(|old| !std::sync::Arc::ptr_eq(old, &vault)) {
            previous.core.stop_auto_sync();
            previous.core.stop_watching();
        }
        Ok((vault, location))
    })
    .await?;
    let mut current = state
        .vault
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if current
        .as_ref()
        .is_ok_and(|old| std::sync::Arc::ptr_eq(old, &vault))
    {
        return Ok(Some(location));
    }
    state.previews.clear();
    *current = Ok(vault);
    Ok(Some(location))
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn backup_notes(
    app: AppHandle,
    state: State<'_, AppState>,
    file_name: String,
    utc_offset_seconds: i32,
) -> Result<Option<String>> {
    let vault = state.vault()?;
    background(move || {
        let mut dialog = app
            .dialog()
            .file()
            .set_title("Back Up Notes")
            .add_filter("ZIP Archive", &["zip"])
            .set_file_name(file_name);
        if let Some(window) = app.get_webview_window("main") {
            dialog = dialog.set_parent(&window);
        }
        let Some(file) = dialog.blocking_save_file() else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(|error| io_error(format!("Could not select the backup file. {error}")))?;
        let destination = path
            .to_str()
            .ok_or_else(|| io_error("The backup path is not valid Unicode."))?;
        let count = vault
            .core
            .backup(destination.to_owned(), utc_offset_seconds)
            .map_err(core_error)?;
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        Ok(Some(format!(
            "Backed up {count} {} to {name}.",
            if count == 1 { "file" } else { "files" }
        )))
    })
    .await
}

fn external_url(value: &str) -> Option<Url> {
    if value.chars().any(char::is_control) || value.trim() != value {
        return None;
    }
    let url = Url::parse(value).ok()?;
    match url.scheme() {
        "http" | "https" if url.has_host() => Some(url),
        "mailto" => Some(url),
        _ => None,
    }
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn open_external_link(url: String) -> Result<()> {
    let url = external_url(&url).ok_or_else(|| io_error("Unsupported link URL."))?;
    let open = move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            };
            use windows_sys::Win32::UI::{
                Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL,
            };
            let target: Vec<u16> = url
                .as_str()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            // Shell handlers may need an STA to resolve the default application.
            let initialized = unsafe {
                CoInitializeEx(
                    std::ptr::null(),
                    (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
                )
            };
            if initialized < 0 {
                return Err(io_error("Could not initialize the default link opener."));
            }
            let result = unsafe {
                let result = ShellExecuteW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    target.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                );
                CoUninitialize();
                result
            };
            if result as isize <= 32 {
                return Err(io_error("Could not open the link in the default app."));
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = url;
            Err(io_error("Opening external links is supported on Windows."))
        }
    };
    background(move || {
        std::thread::Builder::new()
            .spawn(open)
            .map_err(|error| io_error(format!("Could not start the default link opener. {error}")))?
            .join()
            .map_err(|_| io_error("Could not complete the default link opener."))?
    })
    .await
}

#[cfg(test)]
#[test]
fn external_links_only_allow_web_and_mail_urls() {
    for url in [
        "https://example.com/a?x=1&y=2",
        "HTTP://example.com",
        "mailto:user@example.com",
    ] {
        assert!(external_url(url).is_some(), "{url}");
    }
    for url in [
        "file:///C:/notes.md",
        "javascript:alert(1)",
        "ms-settings:",
        "notepad-note:abc",
        "https://",
        "https://example.com\n",
        " https://example.com",
        "//example.com",
    ] {
        assert!(external_url(url).is_none(), "{url}");
    }
}

macro_rules! vault_command {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $out:ty, edit |$core:ident| $body:expr) => {
        vault_command!($name($($arg: $ty),*) -> $out, |$core|
            ($body).inspect(|_| $core.notify_edited())
        );
    };
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $out:ty, |$core:ident| $body:expr) => {
        #[tauri::command(rename_all = "snake_case")]
        pub(crate) async fn $name(state: State<'_, AppState>, $($arg: $ty),*) -> Result<$out> {
            let vault = state.vault()?;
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
    set_note_pinned(id: String, pinned: bool) -> api::NoteSummary,
    edit | core | core.set_note_pinned(id, pinned).map(Convert::convert)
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
#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn html_to_markdown(html: String) -> Result<String> {
    background(move || Ok(ffi::html_to_markdown(html))).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn merge_note_text(
    base: String,
    local: String,
    remote: String,
) -> Result<api::NoteTextMerge> {
    background(move || {
        let merged = ffi::merge_note_text(base, local, remote);
        Ok(api::NoteTextMerge {
            text: merged.text,
            conflicted: merged.conflicted,
        })
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn save_note_if_unchanged(
    state: State<'_, AppState>,
    id: String,
    text: String,
    expected: String,
) -> Result<api::NoteDocument> {
    let vault = state.vault()?;
    background(move || {
        let _save = vault
            .note_save
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *vault
            .feature_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            != 0
        {
            return Err(io_error("Sync is in progress. Try again when it finishes."));
        }
        vault
            .core
            .save_note_if_unchanged(id, text, expected)
            .map(Convert::convert)
            .map_err(core_error)
    })
    .await
}

// Drafts are scoped to the canonical vault path and live outside the vault.
fn draft_directory(app: &AppHandle, vault: &crate::Vault) -> Result<PathBuf> {
    let path = vault
        .root
        .to_str()
        .ok_or_else(|| io_error("The vault path is not valid Unicode."))?;
    // FNV-1a 64-bit keeps the directory name stable across Rust releases.
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in path.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|error| io_error(error.to_string()))?
        .join("drafts")
        .join(format!("{hash:016x}")))
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn write_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    location: String,
    id: String,
    draft: Option<String>,
) -> Result<()> {
    let vault = state.vault()?;
    if vault.location != location {
        return Err(io_error("The notes folder changed."));
    }
    if id.len() != 26 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(io_error("Invalid recovery draft note ID."));
    }
    background(move || {
        let directory = draft_directory(&app, &vault)?;
        let name: String = id.bytes().map(|byte| format!("{byte:02x}")).collect();
        let path = directory.join(format!("{name}.json"));
        let result = if let Some(draft) = draft {
            fs::create_dir_all(&directory).and_then(|()| {
                let temporary = path.with_extension("tmp");
                let result = (|| {
                    let mut file = fs::File::create(&temporary)?;
                    file.write_all(draft.as_bytes())?;
                    file.sync_all()?;
                    drop(file);
                    fs::rename(&temporary, &path)
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&temporary);
                }
                result
            })
        } else {
            fs::remove_file(path).or_else(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(error)
                }
            })
        };
        result.map_err(|error| io_error(format!("Could not update recovery draft. {error}")))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn read_drafts(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<String>> {
    let vault = state.vault()?;
    background(move || {
        let directory = draft_directory(&app, &vault)?;
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(error.to_string())),
        };
        Ok(entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .filter_map(|path| fs::read_to_string(path).ok())
            .collect())
    })
    .await
}

vault_command!(unused_images() -> Vec<String>, |core| core.unused_images());

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn trash_unused_images(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<()> {
    let vault = state.vault()?;
    background(move || {
        let _save = vault
            .note_save
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *vault
            .feature_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            != 0
        {
            return Err(io_error("Sync is in progress. Try again when it finishes."));
        }
        vault.core.trash_unused_images(paths).map_err(core_error)?;
        vault.core.notify_edited();
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) fn list_languages() -> Vec<(String, String)> {
    ffi::list_languages()
        .into_iter()
        .map(|language| (language.name, language.token))
        .collect()
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) fn reset_settings_and_quit(app: AppHandle) -> Result<()> {
    let path = vault_setting_path(&app)?;
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(format!("Could not reset settings. {error}"))),
    }
    app.exit(0);
    Ok(())
}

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
    purge_trashed_note(id: String) -> (),
    edit | core | core.purge_trashed_note(id)
);
vault_command!(backlinks(id: String) -> Vec<api::NoteSummary>, |core| core
    .backlinks(id)
    .map(|notes| notes.into_iter().map(Convert::convert).collect()));
vault_command!(
    search_notes(query: String, limit: u32) -> Vec<api::SearchHit>,
    |core| core
        .search_notes(query, limit)
        .map(|hits| hits.into_iter().map(Convert::convert).collect())
);
vault_command!(
    add_asset(note_id: String, bytes: Vec<u8>, ext: String) -> String,
    edit | core | core.add_asset(note_id, bytes, ext)
);

vault_command!(
    add_asset_named(
        note_id: String,
        bytes: Vec<u8>,
        ext: String,
        preferred_base: Option<String>,
    ) -> String,
    edit | core | core.add_asset_named(note_id, bytes, ext, preferred_base)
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
    id: Option<String>,
    markdown: String,
    theme_id: String,
    title: String,
    style: api::PreviewStyle,
) -> Result<String> {
    let previews = state.previews.clone();
    let vault = state.vault();
    background(move || {
        let duplicates_heading = !title.is_empty()
            && ffi::note_outline(markdown.clone())
                .first()
                .is_some_and(|heading| heading.title == title);
        let content = match id {
            Some(id) => {
                render_note_or_draft(&vault?.core, id, markdown, theme_id).map_err(core_error)?
            }
            None => ffi::render_preview(markdown, theme_id),
        };
        previews.render(
            content,
            if duplicates_heading { "" } else { &title },
            style.convert(),
        )
    })
    .await
}

fn render_note_or_draft(
    core: &ffi::NotepadCore,
    id: String,
    markdown: String,
    theme_id: String,
) -> std::result::Result<ffi::PreviewContent, ffi::CoreError> {
    match core.render_note_preview(id, markdown.clone(), theme_id.clone()) {
        Err(ffi::CoreError::NotFound { .. }) => Ok(ffi::render_preview(markdown, theme_id)),
        result => result,
    }
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn export_html_to_downloads(
    state: State<'_, AppState>,
    id: String,
    theme_id: String,
    style: api::PreviewStyle,
) -> Result<String> {
    let vault = state.vault()?;
    background(move || {
        let note = vault.core.read_note(id.clone()).map_err(core_error)?;
        let html = vault
            .core
            .export_html_with_style(id, theme_id, style.convert())
            .map_err(core_error)?;
        let downloads = user_home()?.join("Downloads");
        fs::create_dir_all(&downloads)
            .map_err(|error| io_error(format!("Could not open the Downloads folder. {error}")))?;
        let path = write_new_html(&downloads, &note.summary.title, &html).map_err(|error| {
            io_error(format!("Could not export the note to Downloads. {error}"))
        })?;
        #[cfg(windows)]
        if let Some(selection) = explorer_selection(&path) {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe")
                .raw_arg(selection)
                .spawn();
        }
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

#[cfg(windows)]
fn explorer_selection(path: &Path) -> Option<std::ffi::OsString> {
    if path.as_os_str().as_encoded_bytes().contains(&b'"') {
        return None;
    }
    let mut selection = std::ffi::OsString::from("/select,\"");
    selection.push(path);
    selection.push("\"");
    Some(selection)
}

fn html_file_stem(title: &str, max_units: usize) -> String {
    let mut stem = String::new();
    let mut units = 0;
    for ch in title.trim().chars() {
        let ch = if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
            '_'
        } else {
            ch
        };
        units += ch.len_utf16();
        if units > max_units {
            break;
        }
        stem.push(ch);
    }
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());

    let first = stem.split('.').next().unwrap_or_default().trim_end();
    let device = first.to_ascii_uppercase();
    if stem.is_empty()
        || matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
    {
        "Note".into()
    } else {
        stem
    }
}

fn write_new_html(directory: &Path, title: &str, html: &str) -> io::Result<PathBuf> {
    // Explorer gets the ordinary path, even when Rust can open a longer one.
    let base_units = directory
        .join(".html")
        .to_string_lossy()
        .encode_utf16()
        .count();
    for number in 1_u64.. {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" ({number})")
        };
        let max_units = 259_usize.saturating_sub(base_units + suffix.len()).min(225);
        let stem = html_file_stem(title, max_units);
        if stem.encode_utf16().count() > max_units {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The export path is too long.",
            ));
        }
        let path = directory.join(format!("{stem}{suffix}.html"));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = file.write_all(html.as_bytes()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    unreachable!("a filename is found before exhausting u64")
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
pub(crate) async fn word_stats(
    text: String,
    selection: Option<(u32, u32)>,
) -> Result<api::WordStats> {
    background(move || {
        let stats = match selection {
            Some((start, end)) => ffi::word_stats_range(text, start, end),
            None => ffi::word_stats(text),
        };
        Ok(stats.convert())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn note_outline(text: String) -> Result<Vec<api::OutlineItem>> {
    background(move || {
        Ok(ffi::note_outline(text)
            .into_iter()
            .map(Convert::convert)
            .collect())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "notepad-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[cfg(windows)]
    #[test]
    fn explorer_quotes_only_the_path() {
        let path = Path::new(r"C:\Users\Alice Smith\Downloads\a,b (2).html");
        assert_eq!(
            explorer_selection(path).unwrap(),
            std::ffi::OsString::from(r#"/select,"C:\Users\Alice Smith\Downloads\a,b (2).html""#)
        );
        assert!(explorer_selection(Path::new("a\"b.html")).is_none());
    }

    #[test]
    fn preview_renders_draft_after_external_deletion() {
        let directory = test_directory("preview");
        let core = ffi::NotepadCore::open(directory.to_str().unwrap().into()).unwrap();
        let note = core.create_note("Note".into(), String::new()).unwrap();
        fs::remove_file(directory.join(format!("{}.md", note.id))).unwrap();

        let draft = "**Unsaved draft**";
        let preview = render_note_or_draft(&core, note.id, draft.into(), String::new()).unwrap();
        assert!(preview.body_html.contains("<strong>Unsaved draft</strong>"));
        assert!(matches!(
            render_note_or_draft(&core, "invalid".into(), draft.into(), String::new()),
            Err(ffi::CoreError::InvalidInput { .. })
        ));
        drop(core);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn html_export_sanitizes_names_and_preserves_collisions() {
        assert_eq!(html_file_stem(" .. ", 225), "Note");
        for name in ["CON", "nul.txt", "CoM¹.md", "LPT9 .txt", "CONOUT$"] {
            assert_eq!(html_file_stem(name, 225), "Note");
        }
        assert_eq!(
            html_file_stem("中文 🐈 <>:\"/\\|?*\u{7f}. ", 225),
            "中文 🐈 __________"
        );
        assert_eq!(
            html_file_stem(&"🐈".repeat(120), 225)
                .encode_utf16()
                .count(),
            224
        );

        let root = test_directory("export");
        let directory = root.join("🐈".repeat(20));
        fs::create_dir_all(&directory).unwrap();
        let first = write_new_html(&directory, "NUL", "first").unwrap();
        let second = write_new_html(&directory, "NUL", "第二").unwrap();
        let third = write_new_html(&directory, "NUL", "third").unwrap();
        assert_eq!(first, directory.join("Note.html"));
        assert_eq!(second, directory.join("Note (2).html"));
        assert_eq!(third, directory.join("Note (3).html"));
        assert_eq!(fs::read_to_string(first).unwrap(), "first");
        assert_eq!(fs::read_to_string(second).unwrap(), "第二");

        let title = format!("🐈{}", "a".repeat(260));
        let first = write_new_html(&directory, &title, "long").unwrap();
        let second = write_new_html(&directory, &title, "collision").unwrap();
        for path in [&first, &second] {
            assert!((258..=259).contains(&path.to_str().unwrap().encode_utf16().count()));
        }
        let stem = second.file_stem().unwrap().to_str().unwrap();
        assert!(stem.starts_with('🐈') && stem.ends_with(" (2)"));
        assert_eq!(fs::read_to_string(first).unwrap(), "long");
        fs::remove_dir_all(root).unwrap();
    }
}
