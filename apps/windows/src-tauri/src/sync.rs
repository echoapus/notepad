use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Weak};

use notepad_ffi as ffi;
use notepad_windows_api as api;
use tauri::{AppHandle, Emitter, State, Url};

use crate::convert::Convert;
use crate::{AppState, Vault};

type Result<T> = std::result::Result<T, api::SyncFailure>;

async fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| message("Could not complete the sync operation."))?
}

fn message(text: &str) -> api::SyncFailure {
    api::SyncFailure::Message(text.into())
}

fn failure(error: ffi::CoreError) -> api::SyncFailure {
    match error {
        ffi::CoreError::MassDeletion {
            deleted,
            total,
            local_missing,
            remote_missing,
            fingerprint,
            ..
        } => api::SyncFailure::MassDeletion(api::PendingDeletion {
            deleted,
            total,
            local_missing,
            remote_missing,
            fingerprint: fingerprint.to_string(),
        }),
        ffi::CoreError::Auth { .. } => {
            message("WebDAV authentication failed. Check your username, password, and permissions.")
        }
        ffi::CoreError::EncryptionLocked { message: detail } => {
            api::SyncFailure::EncryptionLocked(detail)
        }
        ffi::CoreError::WrongPassword { message: detail } => {
            api::SyncFailure::WrongPassword(detail)
        }
        ffi::CoreError::Sync { message: detail } => {
            // shortcut: classify message text until the FFI reports a network error kind.
            let lower = detail.to_ascii_lowercase();
            if lower.starts_with("invalid sync data: expected an http(s) webdav collection url")
                || lower.starts_with("webdav: relative url without a base")
            {
                message("The WebDAV server URL is invalid.")
            } else if lower == "invalid sync data: vault and remote folders overlap" {
                message(
                    "The sync folder and notes folder must be separate, with neither inside the other.",
                )
            } else if !lower.starts_with("invalid sync data: ")
                && !lower.starts_with("file changed during sync: ")
                && (lower.starts_with("webdav: error sending request")
                    || lower.contains("connection reset by peer")
                    || lower.contains("network is unreachable")
                    || lower.contains("operation timed out"))
            {
                api::SyncFailure::Offline
            } else {
                message(&format!("Sync failed. {detail}"))
            }
        }
        ffi::CoreError::Io { message: detail } => message(&format!(
            "Sync couldn’t access the files it needs. {detail}"
        )),
        ffi::CoreError::InvalidInput { message: detail } => message(&detail),
        ffi::CoreError::NotFound { .. } => message("An item needed for sync couldn’t be found."),
        ffi::CoreError::Unsupported { .. } => {
            message("This sync operation is unsupported on this platform.")
        }
    }
}

fn validate_webdav(url: &str, username: &str) -> Result<()> {
    let url = Url::parse(url)
        .ok()
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
        .ok_or_else(|| {
            message("Enter a valid HTTPS server URL and fill in the username and password separately. HTTP is allowed for localhost.")
        })?;
    if url.scheme() == "http"
        && !url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
    {
        return Err(message(
            "Use HTTPS for the server URL. HTTP is allowed for localhost.",
        ));
    }
    if username.trim().is_empty() {
        return Err(message("Enter your WebDAV username."));
    }
    Ok(())
}

fn target(target: api::SyncTarget) -> Result<ffi::SyncTarget> {
    match target {
        api::SyncTarget::None => Ok(ffi::SyncTarget::None),
        api::SyncTarget::LocalDir {
            path,
            requires_encryption,
        } => {
            if !Path::new(&path).is_absolute() {
                return Err(message("Enter the full path to the sync folder."));
            }
            Ok(ffi::SyncTarget::LocalDir {
                path,
                requires_encryption,
            })
        }
        api::SyncTarget::WebDav {
            url,
            username,
            requires_encryption,
        } => {
            validate_webdav(&url, &username)?;
            Ok(ffi::SyncTarget::WebDav {
                url,
                username,
                requires_encryption,
            })
        }
    }
}

fn deletions(policy: api::DeletionPolicy) -> Result<ffi::DeletionPolicy> {
    let parse = |fingerprint: String| {
        fingerprint
            .parse::<u64>()
            .map_err(|_| message("The deletion confirmation is invalid. Run Sync Now again."))
    };
    Ok(match policy {
        api::DeletionPolicy::Ask => ffi::DeletionPolicy::Ask,
        api::DeletionPolicy::Allow { fingerprint } => ffi::DeletionPolicy::Allow {
            fingerprint: parse(fingerprint)?,
        },
        api::DeletionPolicy::Restore { fingerprint } => ffi::DeletionPolicy::Restore {
            fingerprint: parse(fingerprint)?,
        },
    })
}

fn limit(value: api::DeletionLimit) -> ffi::DeletionLimit {
    ffi::DeletionLimit {
        percent: value.percent,
        min_files: value.min_files,
    }
}

fn vault(state: &AppState) -> Result<Arc<Vault>> {
    state
        .vault()
        .map_err(|error| api::SyncFailure::Message(error.message))
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_test(url: String, username: String, password: String) -> Result<()> {
    validate_webdav(&url, &username)?;
    if password.is_empty() {
        return Err(message(
            "Enter your WebDAV password to test the connection.",
        ));
    }
    background(move || ffi::test_webdav(url, username, password).map_err(failure)).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_save_credentials(
    settings: api::SyncTarget,
    password: String,
) -> Result<()> {
    if let ffi::SyncTarget::WebDav { url, username, .. } = target(settings)? {
        background(move || {
            if password.is_empty() {
                if !ffi::has_webdav_password(url, username) {
                    return Err(message("Enter your WebDAV password."));
                }
                Ok(())
            } else {
                ffi::store_webdav_password(url, username, password).map_err(failure)
            }
        })
        .await?;
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_remove_credentials(url: String, username: String) -> Result<()> {
    background(move || match ffi::remove_webdav_password(url, username) {
        Ok(()) | Err(ffi::CoreError::Auth { .. }) => Ok(()),
        Err(error) => Err(failure(error)),
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_now(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    policy: api::DeletionPolicy,
    safety: api::DeletionLimit,
) -> Result<api::SyncReport> {
    let vault = vault(&state)?;
    background(move || {
        let target = target(settings)?;
        let policy = deletions(policy)?;
        let _guard = vault.feature_sync_guard();
        vault
            .core
            .sync_now(target, policy, limit(safety))
            .map(Convert::convert)
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) fn sync_progress(state: State<'_, AppState>) -> Result<api::SyncProgress> {
    Ok(match vault(&state)?.core.sync_progress() {
        ffi::SyncProgress::Connecting => api::SyncProgress::Connecting,
        ffi::SyncProgress::Listing { found } => api::SyncProgress::Listing { found },
        ffi::SyncProgress::Syncing { done, total } => api::SyncProgress::Syncing { done, total },
    })
}

struct Listener {
    app: AppHandle,
    vault: Weak<Vault>,
    generation: u32,
}

impl Listener {
    fn emit(&self, event: api::SyncEvent) {
        let _ = self.app.emit_to(
            "main",
            "sync-event",
            api::ScheduledSync {
                generation: self.generation,
                event,
            },
        );
    }
}

impl ffi::SyncListener for Listener {
    fn on_sync_started(&self) {
        if let Some(vault) = self.vault.upgrade() {
            vault.feature_sync_started();
        }
        self.emit(api::SyncEvent::Started);
    }

    fn on_sync_finished(&self, report: ffi::SyncReport) {
        if let Some(vault) = self.vault.upgrade() {
            vault.feature_sync_finished();
        }
        self.emit(api::SyncEvent::Finished(report.convert()));
    }

    fn on_sync_failed(&self, error: ffi::CoreError) {
        if let Some(vault) = self.vault.upgrade() {
            vault.feature_sync_finished();
            if matches!(&error, ffi::CoreError::MassDeletion { .. }) {
                // Dropping the scheduler from its own worker skips the join.
                vault.core.stop_auto_sync();
            }
        }
        self.emit(api::SyncEvent::Failed(failure(error)));
    }
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_start(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    interval: u32,
    safety: api::DeletionLimit,
    generation: u32,
) -> Result<()> {
    let vault = vault(&state)?;
    background(move || {
        vault
            .core
            .start_auto_sync(
                target(settings)?,
                interval,
                limit(safety),
                Box::new(Listener {
                    app,
                    vault: Arc::downgrade(&vault),
                    generation,
                }),
            )
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_stop(state: State<'_, AppState>) -> Result<()> {
    let vault = vault(&state)?;
    background(move || {
        vault.core.stop_auto_sync();
        Ok(())
    })
    .await
}

fn encryption_status(status: ffi::SyncEncryptionStatus) -> api::SyncEncryptionStatus {
    match status {
        ffi::SyncEncryptionStatus::Off => api::SyncEncryptionStatus::Off,
        ffi::SyncEncryptionStatus::MissingKey => api::SyncEncryptionStatus::MissingKey,
        ffi::SyncEncryptionStatus::Locked => api::SyncEncryptionStatus::Locked,
        ffi::SyncEncryptionStatus::Unlocked => api::SyncEncryptionStatus::Unlocked,
        ffi::SyncEncryptionStatus::Encrypting => api::SyncEncryptionStatus::Encrypting,
        ffi::SyncEncryptionStatus::Decrypting => api::SyncEncryptionStatus::Decrypting,
    }
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn sync_encryption_status(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
) -> Result<api::SyncEncryptionStatus> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        vault
            .core
            .sync_encryption_status(target)
            .map(encryption_status)
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn enable_sync_encryption(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    password: String,
    policy: api::DeletionPolicy,
    safety: api::DeletionLimit,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        let _guard = vault.feature_sync_guard();
        vault
            .core
            .enable_sync_encryption(target, password, deletions(policy)?, limit(safety))
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn unlock_sync_encryption(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    password: String,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        vault
            .core
            .unlock_sync_encryption(target, password)
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn change_sync_encryption_password(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    old_password: String,
    new_password: String,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        vault
            .core
            .change_sync_encryption_password(target, old_password, new_password)
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn disable_sync_encryption(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
    password: String,
    policy: api::DeletionPolicy,
    safety: api::DeletionLimit,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        let _guard = vault.feature_sync_guard();
        vault
            .core
            .disable_sync_encryption(target, password, deletions(policy)?, limit(safety))
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn forget_sync_encryption_key(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        vault
            .core
            .forget_sync_encryption_key(target)
            .map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn confirm_sync_unencrypted(
    state: State<'_, AppState>,
    settings: api::SyncTarget,
) -> Result<()> {
    let vault = vault(&state)?;
    let target = target(settings)?;
    background(move || {
        let _guard = vault.feature_sync_guard();
        vault.core.confirm_sync_unencrypted(target).map_err(failure)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn generate_sync_passphrase() -> Result<String> {
    background(|| Ok(ffi::generate_sync_passphrase())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_path_errors_preserve_original_path_spelling() {
        for detail in [
            "invalid sync data: paths differ only by case: Note.md, note.md",
            "invalid sync data: Windows cannot store the path \"Work/Operation Timed Out?.md\". Rename it on the other device.",
        ] {
            assert!(matches!(
                failure(ffi::CoreError::Sync {
                    message: detail.into(),
                }),
                api::SyncFailure::Message(text) if text.contains(detail)
            ));
        }
    }

    #[test]
    fn sync_network_and_url_errors_keep_their_classification() {
        assert!(matches!(
            failure(ffi::CoreError::Sync {
                message: "WebDAV: error sending request for path (/vault/note.md)".into(),
            }),
            api::SyncFailure::Offline
        ));
        assert!(matches!(
            failure(ffi::CoreError::Sync {
                message: "WebDAV: relative URL without a base".into(),
            }),
            api::SyncFailure::Message(text) if text == "The WebDAV server URL is invalid."
        ));
        assert!(matches!(
            failure(ffi::CoreError::Sync {
                message: "invalid sync data: expected an HTTP(S) WebDAV collection URL (HTTP only on loopback) without credentials, query, or fragment".into(),
            }),
            api::SyncFailure::Message(text) if text == "The WebDAV server URL is invalid."
        ));
        assert!(matches!(
            failure(ffi::CoreError::Sync {
                message: "WebDAV: builder error for path (/vault/note.md)".into(),
            }),
            api::SyncFailure::Message(text) if text == "Sync failed. WebDAV: builder error for path (/vault/note.md)"
        ));
    }

    #[test]
    fn webdav_validation_accepts_loopback_addresses() {
        for url in ["http://127.0.0.2/notes", "http://[::1]/notes"] {
            assert!(validate_webdav(url, "user").is_ok());
        }
        assert!(validate_webdav("http://192.168.1.2/notes", "user").is_err());
    }

    #[test]
    fn encryption_errors_preserve_their_classification() {
        assert!(matches!(
            failure(ffi::CoreError::EncryptionLocked {
                message: "This sync folder is encrypted.".into(),
            }),
            api::SyncFailure::EncryptionLocked(text) if text == "This sync folder is encrypted."
        ));
        assert!(matches!(
            failure(ffi::CoreError::WrongPassword {
                message: "Incorrect encryption password.".into(),
            }),
            api::SyncFailure::WrongPassword(text) if text == "Incorrect encryption password."
        ));
    }

    #[test]
    fn deletion_confirmation_retains_the_full_fingerprint() {
        let api::SyncFailure::MassDeletion(pending) = failure(ffi::CoreError::MassDeletion {
            message: String::new(),
            deleted: 2,
            total: 4,
            local_missing: 1,
            remote_missing: 1,
            fingerprint: u64::MAX,
        }) else {
            panic!("Expected pending deletions");
        };
        assert!(matches!(
            deletions(api::DeletionPolicy::Restore {
                fingerprint: pending.fingerprint
            }),
            Ok(ffi::DeletionPolicy::Restore {
                fingerprint: u64::MAX
            })
        ));
    }
}
