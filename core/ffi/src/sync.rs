use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use notepad_sync::{
    CredentialError, Credentials, Deletions, LocalDirRemote, Progress, RemoteStorage, Schedule,
    Scheduler, WebDavRemote,
};
use notepad_vault::Vault;

use crate::notes::unix_seconds;
use crate::{count_u32, CoreError, NotepadCore};

#[derive(uniffi::Enum)]
pub enum SyncTarget {
    None,
    LocalDir { path: String },
    WebDav { url: String, username: String },
}

/// 達到大量刪除門檻時的處理方式。
#[derive(uniffi::Enum)]
pub enum DeletionPolicy {
    /// 先停下並回傳 `CoreError::MassDeletion`。
    Ask,
    /// 刪除範圍與指紋相符才繼續刪除。
    Allow { fingerprint: u64 },
    /// 刪除範圍與指紋相符才從另一端還原檔案。
    Restore { fingerprint: u64 },
}

#[derive(Clone, Copy, uniffi::Record)]
pub struct DeletionLimit {
    pub percent: u32,
    pub min_files: u32,
}

#[derive(uniffi::Record)]
pub struct SyncReport {
    pub uploaded: u32,
    pub downloaded: u32,
    pub merged: u32,
    pub conflicts: u32,
    pub deleted: u32,
    pub finished_unix: i64,
}

/// 進行中的同步進度；沒有同步時為 `Connecting`。
#[derive(Clone, Copy, uniffi::Enum)]
pub enum SyncProgress {
    Connecting,
    Listing { found: u32 },
    Syncing { done: u32, total: u32 },
}

#[uniffi::export(callback_interface)]
pub trait SyncListener: Send + Sync {
    fn on_sync_started(&self);
    fn on_sync_finished(&self, report: SyncReport);
    fn on_sync_failed(&self, error: CoreError);
}

#[uniffi::export]
impl NotepadCore {
    pub fn sync_now(
        &self,
        target: SyncTarget,
        deletions: DeletionPolicy,
        limit: DeletionLimit,
    ) -> Result<SyncReport, CoreError> {
        let remote = target.open_remote()?;
        let deletions = match deletions {
            DeletionPolicy::Ask => Deletions::Ask,
            DeletionPolicy::Allow { fingerprint } => Deletions::Confirmed {
                fingerprint,
                restore: false,
            },
            DeletionPolicy::Restore { fingerprint } => Deletions::Confirmed {
                fingerprint,
                restore: true,
            },
        };
        let _note_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        run_sync(
            &self.vault()?,
            remote.as_deref(),
            deletions,
            limit,
            &self.sync_progress,
        )
    }

    /// 介面在同步期間定時讀取；不等待 Vault 鎖
    pub fn sync_progress(&self) -> SyncProgress {
        *self
            .sync_progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start_auto_sync(
        &self,
        target: SyncTarget,
        interval_minutes: u32,
        limit: DeletionLimit,
        listener: Box<dyn SyncListener>,
    ) -> Result<(), CoreError> {
        let Some(remote) = target.open_remote()? else {
            self.stop_auto_sync();
            return Ok(());
        };
        let vault = self.vault()?;
        let note_gate = self.sync_note_gate.clone();
        let progress = self.sync_progress.clone();
        let schedule = Schedule {
            periodic: Duration::from_secs(u64::from(interval_minutes.clamp(1, 24 * 60)) * 60),
            ..Schedule::default()
        };
        let scheduler = Scheduler::start(schedule, move || {
            listener.on_sync_started();
            // A panic must still report an end, or the app would show "Syncing" until it restarts.
            let result = catch_unwind(AssertUnwindSafe(|| {
                let _note_gate = note_gate.lock().unwrap_or_else(PoisonError::into_inner);
                run_sync(
                    &vault,
                    Some(remote.as_ref()),
                    Deletions::Ask,
                    limit,
                    &progress,
                )
            }))
            .unwrap_or_else(|_| {
                Err(CoreError::Sync {
                    message: "Sync stopped unexpectedly.".into(),
                })
            });
            match result {
                Ok(report) => listener.on_sync_finished(report),
                Err(error) => listener.on_sync_failed(error),
            }
        });
        let previous = self
            .scheduler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(scheduler);
        // Joining the worker can wait for a listener that calls back into this object.
        drop(previous);
        Ok(())
    }

    pub fn notify_edited(&self) {
        if let Some(scheduler) = self
            .scheduler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            scheduler.edited();
        }
    }

    pub fn trigger_sync(&self) {
        if let Some(scheduler) = self
            .scheduler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            scheduler.trigger();
        }
    }

    pub fn stop_auto_sync(&self) {
        let scheduler = self
            .scheduler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(scheduler);
    }
}

#[uniffi::export]
pub fn store_webdav_password(
    url: String,
    username: String,
    password: String,
) -> Result<(), CoreError> {
    Ok(Credentials::store(
        &webdav_account(&url, &username),
        &password,
    )?)
}

#[uniffi::export]
pub fn has_webdav_password(url: String, username: String) -> bool {
    Credentials::load(&webdav_account(&url, &username)).is_ok()
}

#[uniffi::export]
pub fn remove_webdav_password(url: String, username: String) -> Result<(), CoreError> {
    Ok(Credentials::remove(&webdav_account(&url, &username))?)
}

#[uniffi::export]
pub fn test_webdav(url: String, username: String, password: String) -> Result<(), CoreError> {
    Ok(WebDavRemote::new(&url, username, password)?.test_connection()?)
}

impl SyncTarget {
    fn open_remote(self) -> Result<Option<Box<dyn RemoteStorage>>, CoreError> {
        match self {
            Self::None => Ok(None),
            Self::LocalDir { path } => Ok(Some(Box::new(LocalDirRemote::open(path)?))),
            Self::WebDav { url, username } => {
                let password = Credentials::load(&webdav_account(&url, &username))?;
                Ok(Some(Box::new(WebDavRemote::new(&url, username, password)?)))
            }
        }
    }
}

fn webdav_account(url: &str, username: &str) -> String {
    format!("webdav:{username}@{url}")
}

fn run_sync(
    vault: &Vault,
    remote: Option<&dyn RemoteStorage>,
    deletions: Deletions,
    limit: DeletionLimit,
    progress: &Mutex<SyncProgress>,
) -> Result<SyncReport, CoreError> {
    let set_progress = |value| *progress.lock().unwrap_or_else(PoisonError::into_inner) = value;
    set_progress(SyncProgress::Connecting);
    let limit = notepad_sync::DeletionLimit {
        percent: limit.percent,
        min_files: limit.min_files as usize,
    };
    let result = match remote {
        Some(remote) => {
            notepad_sync::sync_with_progress(vault, remote, deletions, limit, &|step| {
                set_progress(match step {
                    Progress::Listing { found } => SyncProgress::Listing {
                        found: count_u32(found),
                    },
                    Progress::Syncing { done, total } => SyncProgress::Syncing {
                        done: count_u32(done),
                        total: count_u32(total),
                    },
                });
            })
        }
        None => Ok(notepad_sync::SyncReport::default()),
    };
    set_progress(SyncProgress::Connecting);
    let report = result?;
    Ok(SyncReport {
        uploaded: count_u32(report.uploaded),
        downloaded: count_u32(report.downloaded),
        merged: count_u32(report.merged),
        conflicts: count_u32(report.conflicts.len()),
        deleted: count_u32(report.deleted_local.saturating_add(report.deleted_remote)),
        finished_unix: unix_seconds(SystemTime::now()),
    })
}

impl From<notepad_sync::Error> for CoreError {
    fn from(error: notepad_sync::Error) -> Self {
        let message = error.to_string();
        if let notepad_sync::Error::MassDeletion {
            deleted,
            total,
            local_missing,
            remote_missing,
            fingerprint,
        } = error
        {
            return Self::MassDeletion {
                message,
                deleted: count_u32(deleted),
                total: count_u32(total),
                local_missing: count_u32(local_missing),
                remote_missing: count_u32(remote_missing),
                fingerprint,
            };
        }
        if error.is_auth_failure() {
            Self::Auth { message }
        } else {
            Self::Sync { message }
        }
    }
}

impl From<CredentialError> for CoreError {
    fn from(error: CredentialError) -> Self {
        let message = error.to_string();
        match error {
            CredentialError::Unsupported => Self::Unsupported { message },
            CredentialError::AccountTooLong => Self::InvalidInput { message },
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
            error if error.is_missing() => Self::Auth { message },
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
            CredentialError::Keyring(_) => Self::Io { message },
        }
    }
}
