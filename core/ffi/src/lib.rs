uniffi::setup_scaffolding!();

mod daily;
mod editor;
mod kanban;
mod notes;
mod preview;
mod sync;
#[cfg(test)]
mod tests;
mod watch;

pub use editor::*;
pub use kanban::*;
pub use notes::*;
pub use preview::*;
pub use sync::*;
pub use watch::VaultListener;

#[derive(uniffi::Error, thiserror::Error, Debug)]
pub enum CoreError {
    #[error("{message}")]
    NotFound { message: String },
    #[error("{message}")]
    InvalidInput { message: String },
    #[error("{message}")]
    Io { message: String },
    #[error("{message}")]
    Sync { message: String },
    #[error("{message}")]
    Auth { message: String },
    /// 遠端已啟用同步加密，但本機尚未解鎖或金鑰不符。
    #[error("{message}")]
    EncryptionLocked { message: String },
    /// 同步加密密碼錯誤。
    #[error("{message}")]
    WrongPassword { message: String },
    /// 未確認的刪除範圍同時達到比例與檔案數門檻。
    #[error("{message}")]
    MassDeletion {
        message: String,
        deleted: u32,
        total: u32,
        local_missing: u32,
        remote_missing: u32,
        fingerprint: u64,
    },
    #[error("{message}")]
    Unsupported { message: String },
}

impl From<std::io::Error> for CoreError {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind;

        let message = error.to_string();
        match error.kind() {
            ErrorKind::NotFound => Self::NotFound { message },
            ErrorKind::InvalidInput
            | ErrorKind::AlreadyExists
            | ErrorKind::NotADirectory
            | ErrorKind::DirectoryNotEmpty => Self::InvalidInput { message },
            ErrorKind::Unsupported => Self::Unsupported { message },
            _ => Self::Io { message },
        }
    }
}

impl From<notepad_vault::Error> for CoreError {
    fn from(error: notepad_vault::Error) -> Self {
        use notepad_vault::Error;

        let message = error.to_string();
        match error {
            Error::Io(error) => error.into(),
            Error::FileIo { source, .. } => std::io::Error::new(source.kind(), message).into(),
            Error::Missing(_) => Self::NotFound { message },
            Error::InvalidPath(_) | Error::Exists(_) => Self::InvalidInput { message },
            Error::InvalidName(_) => Self::InvalidInput {
                message: "Notebook name cannot be empty, contain line breaks, or already exist."
                    .into(),
            },
            Error::NotEmpty(_) => Self::InvalidInput {
                message: "This notebook still has notes. Move or delete them first.".into(),
            },
            Error::Utf8(_)
            | Error::FileUtf8 { .. }
            | Error::Skipped { .. }
            | Error::Watch(_)
            | Error::InvalidTrash(_) => Self::Io { message },
        }
    }
}

impl From<notepad_index::Error> for CoreError {
    fn from(error: notepad_index::Error) -> Self {
        use notepad_index::Error;

        match error {
            Error::Vault(error) => error.into(),
            Error::Io(error) => error.into(),
            Error::Sql(error) => Self::Io {
                message: error.to_string(),
            },
            Error::UnsupportedSchema(_) => Self::Unsupported {
                message: error.to_string(),
            },
        }
    }
}

fn count_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
