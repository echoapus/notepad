//! Resumable synchronization, remote storage backends, and scheduling.

mod engine;
mod journal;
mod remote;
mod scheduler;
#[cfg(test)]
mod tests;
mod webdav;

pub use engine::{sync, sync_with, DeletionLimit, Deletions, SyncReport};
pub use remote::{LocalDirRemote, RemoteEntry, RemoteFile, RemoteStorage};
pub use scheduler::{Schedule, Scheduler};
pub use webdav::WebDavRemote;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Vault(#[from] notepad_vault::Error),
    #[error(transparent)]
    Index(#[from] notepad_index::Error),
    #[error("invalid sync journal: {0}")]
    Journal(#[from] serde_json::Error),
    #[error("invalid sync data: {0}")]
    Invalid(String),
    #[error("sync already running")]
    Busy,
    #[error("file changed during sync: {0}")]
    Changed(String),
    #[error("請確認同步刪除範圍（{total} 個已同步檔案中有 {deleted} 個缺少）。")]
    MassDeletion {
        deleted: usize,
        total: usize,
        local_missing: usize,
        remote_missing: usize,
        fingerprint: u64,
    },
    #[error("WebDAV: {0}")]
    Auth(String),
    #[error("WebDAV: {0}")]
    WebDav(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Whether the WebDAV backend reported a 401 or 403 response.
    pub fn is_auth_failure(&self) -> bool {
        matches!(self, Self::Auth(_))
    }
}

/// 帳密存取錯誤。
#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    /// 只支援 macOS 鑰匙圈。
    #[error("credential store is not supported on this platform")]
    Unsupported,
    #[cfg(target_os = "macos")]
    #[error(transparent)]
    Keyring(#[from] keyring::Error),
}

impl CredentialError {
    /// Whether the platform store has no credential for the given account.
    pub fn is_missing(&self) -> bool {
        match self {
            Self::Unsupported => false,
            #[cfg(target_os = "macos")]
            Self::Keyring(error) => matches!(error, keyring::Error::NoEntry),
        }
    }
}

/// 系統鑰匙圈（service = "notepad"，account 依遠端區分）。
pub struct Credentials;

#[cfg(target_os = "macos")]
impl Credentials {
    pub fn store(account: &str, password: &str) -> std::result::Result<(), CredentialError> {
        Ok(keyring::Entry::new("notepad", account)?.set_password(password)?)
    }

    pub fn load(account: &str) -> std::result::Result<String, CredentialError> {
        Ok(keyring::Entry::new("notepad", account)?.get_password()?)
    }

    pub fn remove(account: &str) -> std::result::Result<(), CredentialError> {
        Ok(keyring::Entry::new("notepad", account)?.delete_credential()?)
    }
}

#[cfg(not(target_os = "macos"))]
impl Credentials {
    pub fn store(_account: &str, _password: &str) -> std::result::Result<(), CredentialError> {
        Err(CredentialError::Unsupported)
    }

    pub fn load(_account: &str) -> std::result::Result<String, CredentialError> {
        Err(CredentialError::Unsupported)
    }

    pub fn remove(_account: &str) -> std::result::Result<(), CredentialError> {
        Err(CredentialError::Unsupported)
    }
}
