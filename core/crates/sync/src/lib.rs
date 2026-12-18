//! Resumable synchronization, remote storage backends, and scheduling.

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use keyring::Error as KeyringError;
#[cfg(target_os = "ios")]
use keyring_core::Error as KeyringError;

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
    #[error("Confirm sync deletions ({deleted} of {total} synced files are missing).")]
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
    /// 只支援 macOS、iOS、Windows 與 Linux 系統帳密儲存區。
    #[error("credential store is not supported on this platform")]
    Unsupported,
    /// 編碼後的 account 超過 Windows Credential Manager 的使用者欄位上限。
    #[error("the WebDAV address is too long to store its password on Windows")]
    AccountTooLong,
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "linux"
    ))]
    #[error(transparent)]
    Keyring(KeyringError),
    #[cfg(target_os = "linux")]
    #[error("Could not reach the system keyring (Secret Service). Install and unlock a keyring such as GNOME Keyring or KWallet.")]
    SecretServiceUnavailable,
}

impl CredentialError {
    /// Whether the platform store has no credential for the given account.
    pub fn is_missing(&self) -> bool {
        match self {
            Self::Unsupported | Self::AccountTooLong => false,
            #[cfg(target_os = "linux")]
            Self::SecretServiceUnavailable => false,
            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "windows",
                target_os = "linux"
            ))]
            Self::Keyring(error) => matches!(error, KeyringError::NoEntry),
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
))]
impl From<KeyringError> for CredentialError {
    fn from(error: KeyringError) -> Self {
        #[cfg(target_os = "linux")]
        if matches!(
            error,
            KeyringError::NoDefaultStore
                | KeyringError::PlatformFailure(_)
                | KeyringError::NoStorageAccess(_)
        ) {
            return Self::SecretServiceUnavailable;
        }
        Self::Keyring(error)
    }
}

/// 系統帳密儲存區（service = "notepad"，account 依遠端區分）。
pub struct Credentials;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
))]
impl Credentials {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn entry(account: &str) -> std::result::Result<keyring::Entry, CredentialError> {
        Ok(keyring::Entry::new("notepad", account)?)
    }

    #[cfg(target_os = "windows")]
    fn entry(account: &str) -> std::result::Result<keyring::Entry, CredentialError> {
        let encoded = windows_account(account)?;
        Ok(keyring::Entry::new("notepad", &encoded)?)
    }

    #[cfg(target_os = "ios")]
    fn entry(account: &str) -> std::result::Result<keyring_core::Entry, CredentialError> {
        static STORE: std::sync::LazyLock<keyring_core::Result<()>> =
            std::sync::LazyLock::new(|| {
                let store = apple_native_keyring_store::protected::Store::new()?;
                keyring_core::set_default_store(store);
                Ok(())
            });
        if STORE.is_err() {
            return Err(KeyringError::NoDefaultStore.into());
        }
        Ok(keyring_core::Entry::new("notepad", account)?)
    }

    pub fn store(account: &str, password: &str) -> std::result::Result<(), CredentialError> {
        Ok(Self::entry(account)?.set_password(password)?)
    }

    pub fn load(account: &str) -> std::result::Result<String, CredentialError> {
        Ok(Self::entry(account)?.get_password()?)
    }

    pub fn remove(account: &str) -> std::result::Result<(), CredentialError> {
        Ok(Self::entry(account)?.delete_credential()?)
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_os = "linux"
)))]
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

/// Windows Credential Manager 的 `CRED_MAX_USERNAME_LENGTH` 上限。
#[cfg(any(target_os = "windows", test))]
pub(crate) const WINDOWS_MAX_ACCOUNT_LEN: usize = 513;

/// 將邏輯 account 編碼成不含大寫與非 ASCII 的名稱，避免 Windows Credential Manager
/// 不分大小寫比對 target name 時讓不同大小寫的網址或帳號共用同一筆憑證。
#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_account(account: &str) -> std::result::Result<String, CredentialError> {
    use std::fmt::Write;

    let mut encoded = String::with_capacity(account.len());
    for byte in account.bytes() {
        if byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || matches!(byte, b':' | b'@' | b'/' | b'.' | b'-' | b'_')
        {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02x}");
        }
    }
    if encoded.len() > WINDOWS_MAX_ACCOUNT_LEN {
        return Err(CredentialError::AccountTooLong);
    }
    Ok(encoded)
}
