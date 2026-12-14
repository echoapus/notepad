#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod convert;
mod preview;
mod sync;

use std::path::PathBuf;
use std::sync::Arc;

use notepad_ffi::{NotepadCore, VaultListener};
use notepad_windows_api::{Error, ErrorKind};
use tauri::{AppHandle, Emitter, Manager, RunEvent};

use crate::convert::core_error;
use crate::preview::Previews;

struct Vault {
    core: Arc<NotepadCore>,
    root: PathBuf,
    watch_warning: Option<String>,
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

fn open_vault(app: AppHandle) -> Result<Arc<Vault>, Error> {
    let profile = std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io_error("Could not find the Windows user profile folder."))?;
    let path = PathBuf::from(profile).join("Documents").join("Notepad");
    let path = path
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
    }))
}

fn main() {
    let app = tauri::Builder::default()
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
            commands::list_vault,
            commands::create_notebook,
            commands::rename_notebook,
            commands::delete_notebook,
            commands::merge_notebook,
            commands::create_note,
            commands::rename_note,
            commands::move_note,
            commands::delete_note,
            commands::read_note,
            commands::save_note_if_unchanged,
            commands::list_trash,
            commands::restore_note,
            commands::empty_trash,
            commands::purge_trash,
            commands::add_asset,
            commands::highlight,
            commands::apply_format,
            commands::format_state,
            commands::render_preview,
            commands::list_themes,
            commands::resolve_theme,
            commands::editor_colors,
            commands::word_stats,
            commands::list_conflicts,
            sync::sync_test,
            sync::sync_save_credentials,
            sync::sync_remove_credentials,
            sync::sync_now,
            sync::sync_start,
            sync::sync_stop,
        ])
        .build(tauri::generate_context!())
        .expect("Could not start Notepad");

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
