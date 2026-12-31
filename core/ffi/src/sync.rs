use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use notepad_sync::{
    encryption::{self, State as EncryptionState, SystemKeyStore},
    CredentialError, Credentials, Deletions, LocalDirRemote, Progress, RemoteStorage, Schedule,
    Scheduler, WebDavRemote,
};
use notepad_vault::Vault;

use crate::notes::unix_seconds;
use crate::{count_u32, CoreError, NotepadCore};

#[derive(uniffi::Enum)]
pub enum SyncTarget {
    None,
    LocalDir {
        path: String,
        requires_encryption: bool,
    },
    WebDav {
        url: String,
        username: String,
        requires_encryption: bool,
    },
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum SyncEncryptionStatus {
    Off,
    MissingKey,
    Locked,
    Unlocked,
    Encrypting,
    Decrypting,
}

impl From<EncryptionState> for SyncEncryptionStatus {
    fn from(state: EncryptionState) -> Self {
        match state {
            EncryptionState::Off => Self::Off,
            EncryptionState::MissingKey => Self::MissingKey,
            EncryptionState::Locked => Self::Locked,
            EncryptionState::Unlocked => Self::Unlocked,
            EncryptionState::Encrypting => Self::Encrypting,
            EncryptionState::Decrypting => Self::Decrypting,
        }
    }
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
        let required = target.requires_encryption();
        let remote = target.open_remote()?;
        let _note_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let vault = self.vault()?;
        let resolved = match &remote {
            Some((remote, account)) => Some(encryption::resolve(
                &vault,
                remote.as_ref(),
                &SystemKeyStore,
                account,
                required,
            )?),
            None => None,
        };
        run_sync(
            &vault,
            resolved.as_deref(),
            deletion_policy(deletions),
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
        let required = target.requires_encryption();
        let Some((remote, account)) = target.open_remote()? else {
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
                let resolved = encryption::resolve(
                    &vault,
                    remote.as_ref(),
                    &SystemKeyStore,
                    &account,
                    required,
                )?;
                run_sync(
                    &vault,
                    Some(resolved.as_ref()),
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

    pub fn sync_encryption_status(
        &self,
        target: SyncTarget,
    ) -> Result<SyncEncryptionStatus, CoreError> {
        let (remote, account) = target.open_required_remote()?;
        Ok(encryption::status(&self.vault()?, remote.as_ref(), &SystemKeyStore, &account)?.into())
    }

    pub fn enable_sync_encryption(
        &self,
        target: SyncTarget,
        password: String,
        deletions: DeletionPolicy,
        limit: DeletionLimit,
    ) -> Result<(), CoreError> {
        if !target.requires_encryption() {
            return Err(CoreError::InvalidInput {
                message: "Choose encrypted sync mode first.".into(),
            });
        }
        let (remote, account) = target.open_required_remote()?;
        let _note_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        encryption::enable(
            &self.vault()?,
            remote.as_ref(),
            &SystemKeyStore,
            &account,
            &password,
            deletion_policy(deletions),
            deletion_limit(limit),
        )?;
        Ok(())
    }

    pub fn unlock_sync_encryption(
        &self,
        target: SyncTarget,
        password: String,
    ) -> Result<(), CoreError> {
        let (remote, account) = target.open_required_remote()?;
        encryption::unlock(remote.as_ref(), &SystemKeyStore, &account, &password)?;
        Ok(())
    }

    pub fn change_sync_encryption_password(
        &self,
        target: SyncTarget,
        old_password: String,
        new_password: String,
    ) -> Result<(), CoreError> {
        let (remote, account) = target.open_required_remote()?;
        encryption::change_password(
            remote.as_ref(),
            &SystemKeyStore,
            &account,
            &old_password,
            &new_password,
        )?;
        Ok(())
    }

    pub fn disable_sync_encryption(
        &self,
        target: SyncTarget,
        password: String,
        deletions: DeletionPolicy,
        limit: DeletionLimit,
    ) -> Result<(), CoreError> {
        let (remote, account) = target.open_required_remote()?;
        let _note_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        encryption::disable(
            &self.vault()?,
            remote.as_ref(),
            &SystemKeyStore,
            &account,
            &password,
            deletion_policy(deletions),
            deletion_limit(limit),
        )?;
        Ok(())
    }

    pub fn forget_sync_encryption_key(&self, target: SyncTarget) -> Result<(), CoreError> {
        let account = target.account()?;
        encryption::forget(&SystemKeyStore, &account)?;
        Ok(())
    }

    pub fn confirm_sync_unencrypted(&self, target: SyncTarget) -> Result<(), CoreError> {
        let (remote, account) = target.open_required_remote()?;
        let _note_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        encryption::confirm_unencrypted(
            &self.vault()?,
            remote.as_ref(),
            &SystemKeyStore,
            &account,
        )?;
        Ok(())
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

#[uniffi::export]
pub fn generate_sync_passphrase() -> String {
    encryption::generate_passphrase()
}

type OpenRemote = Option<(Box<dyn RemoteStorage>, String)>;

impl SyncTarget {
    fn requires_encryption(&self) -> bool {
        match self {
            Self::None => false,
            Self::LocalDir {
                requires_encryption,
                ..
            }
            | Self::WebDav {
                requires_encryption,
                ..
            } => *requires_encryption,
        }
    }

    fn account(&self) -> Result<String, CoreError> {
        match self {
            Self::None => Err(CoreError::InvalidInput {
                message: "Sync target is not configured.".into(),
            }),
            Self::LocalDir { path, .. } => Ok(format!("local:{path}")),
            Self::WebDav { url, username, .. } => Ok(webdav_account(url, username)),
        }
    }

    fn open_remote(self) -> Result<OpenRemote, CoreError> {
        match self {
            Self::None => Ok(None),
            Self::LocalDir { path, .. } => {
                let account = format!("local:{path}");
                Ok(Some((Box::new(LocalDirRemote::open(path)?), account)))
            }
            Self::WebDav { url, username, .. } => {
                let account = webdav_account(&url, &username);
                let password = Credentials::load(&account)?;
                Ok(Some((
                    Box::new(WebDavRemote::new(&url, username, password)?),
                    account,
                )))
            }
        }
    }

    fn open_required_remote(self) -> Result<(Box<dyn RemoteStorage>, String), CoreError> {
        self.open_remote()?.ok_or_else(|| CoreError::InvalidInput {
            message: "Sync target is not configured.".into(),
        })
    }
}

fn webdav_account(url: &str, username: &str) -> String {
    format!("webdav:{username}@{url}")
}

fn deletion_policy(policy: DeletionPolicy) -> Deletions {
    match policy {
        DeletionPolicy::Ask => Deletions::Ask,
        DeletionPolicy::Allow { fingerprint } => Deletions::Confirmed {
            fingerprint,
            restore: false,
        },
        DeletionPolicy::Restore { fingerprint } => Deletions::Confirmed {
            fingerprint,
            restore: true,
        },
    }
}

fn deletion_limit(limit: DeletionLimit) -> notepad_sync::DeletionLimit {
    notepad_sync::DeletionLimit {
        percent: limit.percent,
        min_files: limit.min_files as usize,
    }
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
    let limit = deletion_limit(limit);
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
        match error {
            notepad_sync::Error::MassDeletion {
                deleted,
                total,
                local_missing,
                remote_missing,
                fingerprint,
            } => Self::MassDeletion {
                message,
                deleted: count_u32(deleted),
                total: count_u32(total),
                local_missing: count_u32(local_missing),
                remote_missing: count_u32(remote_missing),
                fingerprint,
            },
            notepad_sync::Error::Credential(e) => CoreError::from(e),
            notepad_sync::Error::EncryptionLocked => Self::EncryptionLocked { message },
            notepad_sync::Error::WrongPassword => Self::WrongPassword { message },
            notepad_sync::Error::WeakPassword => Self::InvalidInput { message },
            notepad_sync::Error::Decrypt => Self::Sync { message },
            error if error.is_auth_failure() => Self::Auth { message },
            _ => Self::Sync { message },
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
