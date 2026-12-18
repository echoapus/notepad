#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod commands;
mod convert;
mod features;
mod preview;
mod sync;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use notepad_ffi::{NotepadCore, VaultListener};
use notepad_windows_api::{Error, ErrorKind};
use tauri::menu::{MenuBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent};

use crate::convert::core_error;
use crate::preview::Previews;

struct Vault {
    core: Arc<NotepadCore>,
    root: PathBuf,
    watch_warning: Option<String>,
    feature_sync: Mutex<u32>,
    note_save: Mutex<()>,
}

impl Vault {
    fn feature_sync_guard(&self) -> FeatureSyncGuard<'_> {
        self.feature_sync_started();
        FeatureSyncGuard(self)
    }

    fn feature_sync_started(&self) {
        let _save = self
            .note_save
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *self
            .feature_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
    }

    fn feature_sync_finished(&self) {
        *self
            .feature_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner) -= 1;
    }
}

struct FeatureSyncGuard<'a>(&'a Vault);

impl Drop for FeatureSyncGuard<'_> {
    fn drop(&mut self) {
        self.0.feature_sync_finished();
    }
}

struct AppState {
    vault: Result<Arc<Vault>, Error>,
    previews: Arc<Previews>,
}

fn io_error(message: impl Into<String>) -> Error {
    Error {
        kind: ErrorKind::Io,
        message: message.into(),
    }
}

struct Watcher(AppHandle);

impl VaultListener for Watcher {
    fn on_vault_changed(&self, paths: Vec<String>) {
        let _ = self.0.emit_to("main", "vault-changed", paths);
    }
}

fn user_home() -> Result<PathBuf, Error> {
    #[cfg(target_os = "linux")]
    let (variable, message) = ("HOME", "Could not find the home folder (HOME is not set).");
    #[cfg(not(target_os = "linux"))]
    let (variable, message) = (
        "USERPROFILE",
        "Could not find the Windows user profile folder.",
    );
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io_error(message))
}

fn default_vault_path() -> Result<PathBuf, Error> {
    Ok(user_home()?.join("Documents").join("Notepad"))
}

fn open_vault(app: AppHandle) -> Result<Arc<Vault>, Error> {
    let path = default_vault_path()?
        .into_os_string()
        .into_string()
        .map_err(|_| io_error("The vault path is not valid Unicode."))?;
    let core = NotepadCore::open(path).map_err(core_error)?;
    let root = PathBuf::from(core.vault_path())
        .canonicalize()
        .map_err(|error| io_error(format!("Could not open the vault folder. {error}")))?;
    let _ = core.purge_trash();
    let watch_warning = core
        .start_watching(Box::new(Watcher(app)))
        .err()
        .map(|error| format!("Could not watch the vault for changes. {error}"));
    Ok(Arc::new(Vault {
        core,
        root,
        watch_warning,
        feature_sync: Mutex::default(),
        note_save: Mutex::default(),
    }))
}

fn main() {
    let app = tauri::Builder::default()
        .menu(|app| {
            let file = SubmenuBuilder::new(app, "File")
                .text("new-kanban-board", "New Kanban Board")
                .build()?;
            MenuBuilder::new(app).item(&file).build()
        })
        .on_menu_event(|app, event| {
            if event.id() == "new-kanban-board" {
                let _ = app.emit_to("main", "new-kanban-board", ());
            }
        })
        .setup(|app| {
            app.manage(AppState {
                vault: open_vault(app.handle().clone()),
                previews: Arc::default(),
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("notepad", |context, request, responder| {
            let state = context.app_handle().state::<AppState>();
            let vault = state.vault.clone();
            let previews = Arc::clone(&state.previews);
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(preview::serve(&request, &previews, vault.as_deref().ok()));
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::vault_warning,
            commands::show_notes_folder,
            commands::list_vault,
            commands::create_notebook,
            commands::rename_notebook,
            commands::delete_notebook,
            commands::merge_notebook,
            commands::create_note,
            commands::rename_note,
            commands::set_note_pinned,
            commands::move_note,
            commands::delete_note,
            commands::read_note,
            commands::merge_note_text,
            commands::html_to_markdown,
            commands::save_note_if_unchanged,
            commands::list_trash,
            commands::restore_note,
            commands::purge_trashed_note,
            commands::empty_trash,
            commands::purge_trash,
            commands::add_asset,
            commands::add_asset_named,
            commands::highlight,
            commands::apply_format,
            commands::format_state,
            commands::render_preview,
            commands::backlinks,
            commands::search_notes,
            commands::export_html_to_downloads,
            commands::list_themes,
            commands::resolve_theme,
            commands::editor_colors,
            commands::word_stats,
            commands::note_outline,
            commands::list_conflicts,
            features::create_board,
            features::board_columns,
            features::change_board,
            features::resolve_board_link,
            features::load_todos,
            features::prepare_todo,
            features::add_todo,
            features::change_todo,
            features::undo_todo,
            features::daily_note,
            sync::sync_test,
            sync::sync_save_credentials,
            sync::sync_remove_credentials,
            sync::sync_now,
            sync::sync_start,
            sync::sync_stop,
        ])
        .build(tauri::generate_context!())
        .expect("Could not start HamsterNut");

    app.run(|handle, event| {
        let RunEvent::Exit = event else {
            return;
        };
        if let Ok(vault) = &handle.state::<AppState>().vault {
            let core = Arc::clone(&vault.core);
            drop(std::thread::spawn(move || {
                core.stop_watching();
                core.stop_auto_sync();
            }));
        }
    });
}
