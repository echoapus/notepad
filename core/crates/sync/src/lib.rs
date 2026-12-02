//! Resumable synchronization, remote storage backends, and scheduling.

mod engine;
mod journal;
mod remote;
mod scheduler;
#[cfg(test)]
mod tests;
mod webdav;

pub use engine::{sync, SyncReport};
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
    #[error("WebDAV: {0}")]
    WebDav(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Whether the WebDAV backend reported a 401 or 403 response.
    pub fn is_auth_failure(&self) -> bool {
        matches!(self, Self::WebDav(message) if matches!(
            message.rsplit_once(": ").map(|(_, detail)| detail),
            Some("authentication failed (401 Unauthorized)" | "access forbidden (403 Forbidden)")
        ))
    }
}

/// 帳密存取錯誤。
#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    /// 只支援 macOS 鑰匙圈與 Windows 認證管理員。
    #[error("credential store is not supported on this platform")]
    Unsupported,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[error(transparent)]
    Keyring(#[from] keyring::Error),
}

impl CredentialError {
    /// Whether the platform store has no credential for the given account.
    pub fn is_missing(&self) -> bool {
        match self {
            Self::Unsupported => false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::Keyring(error) => matches!(error, keyring::Error::NoEntry),
        }
    }
}

/// 系統鑰匙圈（service = "notepad"，account 依遠端區分）。
pub struct Credentials;

#[cfg(any(target_os = "macos", target_os = "windows"))]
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

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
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
