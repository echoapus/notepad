use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notepad_vault::{fs as vault_fs, portable_path};

use crate::engine::{case_key, recover_case_temps, rename_case_file};
use crate::{Error, Result};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteEntry {
    pub path: String,
    pub is_dir: bool,
    pub etag: Option<String>,
    pub modified: Option<SystemTime>,
    pub size: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteFile {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
}

/// Paths use relative UTF-8 names and forward slashes. Listing is recursive.
/// Writes and moves create missing parents. A failed precondition returns Error::Changed.
pub trait RemoteStorage: Send + Sync {
    fn list(&self) -> Result<Vec<RemoteEntry>>;
    /// Like `list`, reporting the number of entries found after each remote response.
    fn list_with_progress(&self, _found: &dyn Fn(usize)) -> Result<Vec<RemoteEntry>> {
        self.list()
    }
    fn get(&self, path: &str) -> Result<Option<RemoteFile>>;
    /// Revalidate cached bytes before reusing them; backends may avoid transferring the body.
    fn get_cached(&self, path: &str, _cached: Option<RemoteFile>) -> Result<Option<RemoteFile>> {
        self.get(path)
    }
    /// Return the strong ETag of the written version when the backend reports one.
    fn put(&self, path: &str, bytes: &[u8], if_match: Option<&str>) -> Result<Option<String>>;
    /// Write only if the path is vacant. Returns the same as `put`.
    fn create(&self, path: &str, bytes: &[u8]) -> Result<Option<String>>;
    /// A missing path succeeds without a precondition. Directories must be empty.
    fn delete(&self, path: &str, if_match: Option<&str>) -> Result<()>;
    /// Remove an empty directory without deleting a file that replaced it.
    fn remove_empty_dir(&self, path: &str) -> Result<()>;
    /// Create a directory and its parents if needed.
    fn mkdir(&self, path: &str) -> Result<()>;
    /// Move to a vacant destination.
    fn move_file(&self, from: &str, to: &str, if_match: Option<&str>) -> Result<()>;

    /// A stable identifier used to associate the vault's base with a remote.
    fn identity(&self) -> Option<String> {
        None
    }

    fn local_root(&self) -> Option<&Path> {
        None
    }

    fn encryption_view(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug)]
pub struct LocalDirRemote {
    root: PathBuf,
}

impl LocalDirRemote {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(root.as_ref())?;
        let root = root.as_ref().canonicalize()?;
        fs::create_dir_all(vault_fs::checked_path(&root, Path::new(".notepad"))?)?;
        Ok(Self { root })
    }

    fn lock(&self) -> Result<fs::File> {
        let path = vault_fs::checked_path(&self.root, Path::new(".notepad/remote.guard"))?;
        let file = vault_fs::lock_file(&path)?;
        file.lock()?;
        Ok(file)
    }

    fn path(&self, path: &str) -> Result<PathBuf> {
        validate_path(path)?;
        if ignored(path) {
            return Err(Error::Invalid(format!("internal remote path: {path}")));
        }
        Ok(vault_fs::checked_path(&self.root, Path::new(path))?)
    }

    fn read(path: &Path) -> Result<Option<RemoteFile>> {
        Ok(read_file(path)?.map(|bytes| RemoteFile {
            etag: Some(etag(&bytes)),
            bytes,
        }))
    }

    fn check_match(path: &Path, name: &str, if_match: Option<&str>) -> Result<()> {
        if let Some(expected) = if_match {
            let actual = Self::read(path)?;
            if actual.as_ref().and_then(|file| file.etag.as_deref()) != Some(expected) {
                return Err(Error::Changed(name.into()));
            }
        }
        Ok(())
    }
}

impl RemoteStorage for LocalDirRemote {
    fn list(&self) -> Result<Vec<RemoteEntry>> {
        let _guard = self.lock()?;
        recover_case_temps(&self.root)?;
        vault_fs::walk(&self.root, &[])?
            .into_iter()
            .map(|(relative, is_dir)| {
                let path = self.root.join(&relative);
                let metadata = fs::metadata(&path)?;
                Ok(RemoteEntry {
                    path: portable_path(&relative),
                    is_dir,
                    etag: None,
                    modified: metadata.modified().ok(),
                    size: if is_dir { 0 } else { metadata.len() },
                })
            })
            .collect()
    }

    fn get(&self, path: &str) -> Result<Option<RemoteFile>> {
        let _guard = self.lock()?;
        Self::read(&self.path(path)?)
    }

    fn put(&self, path: &str, bytes: &[u8], if_match: Option<&str>) -> Result<Option<String>> {
        let _guard = self.lock()?;
        let file = self.path(path)?;
        Self::check_match(&file, path, if_match)?;
        vault_fs::atomic_write(&file, bytes)?;
        Ok(Some(etag(bytes)))
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<Option<String>> {
        let _guard = self.lock()?;
        let file = self.path(path)?;
        if file.try_exists()? {
            return Err(Error::Changed(path.into()));
        }
        vault_fs::atomic_write(&file, bytes)?;
        Ok(Some(etag(bytes)))
    }

    fn delete(&self, path: &str, if_match: Option<&str>) -> Result<()> {
        let _guard = self.lock()?;
        let file = self.path(path)?;
        Self::check_match(&file, path, if_match)?;
        if file.is_dir() {
            fs::remove_dir(file)?;
        } else {
            vault_fs::remove_file(&file)?;
        }
        Ok(())
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        let _guard = self.lock()?;
        Ok(fs::create_dir_all(self.path(path)?)?)
    }

    fn remove_empty_dir(&self, path: &str) -> Result<()> {
        let _guard = self.lock()?;
        match fs::remove_dir(self.path(path)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => Ok(result?),
        }
    }

    fn move_file(&self, from: &str, to: &str, if_match: Option<&str>) -> Result<()> {
        let _guard = self.lock()?;
        let source = self.path(from)?;
        let destination = self.path(to)?;
        if from != to && source.parent() == destination.parent() && case_key(from) == case_key(to) {
            recover_case_temps(&self.root)?;
            return rename_case_file(&self.root, from, to, |source| {
                Self::check_match(source, from, if_match)
            });
        }
        Self::check_match(&source, from, if_match)?;
        if destination.try_exists()? {
            return Err(Error::Changed(to.into()));
        }
        fs::create_dir_all(destination.parent().expect("remote destination"))?;
        Ok(fs::rename(source, destination)?)
    }

    fn identity(&self) -> Option<String> {
        Some(format!("local:{:?}", self.root))
    }

    fn local_root(&self) -> Option<&Path> {
        Some(&self.root)
    }
}

pub(crate) fn etag(bytes: &[u8]) -> String {
    let hash = bytes
        .iter()
        .fold(0x6c62272e07bb014262b821756295c58du128, |hash, byte| {
            (hash ^ u128::from(*byte)).wrapping_mul(0x1000000000000000000013b)
        });
    format!("\"{hash:032x}\"")
}

pub(crate) fn validate_path(path: &str) -> Result<()> {
    let invalid = path.split('/').any(|name| {
        name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(['\\', ':'])
            || name.chars().any(char::is_control)
    });
    if invalid {
        return Err(Error::Invalid(format!("invalid remote path: {path}")));
    }
    Ok(())
}

pub(crate) fn validate_windows_path(path: &str) -> Result<()> {
    if reserved(path) {
        return Ok(());
    }
    let invalid = path.split('/').any(|name| {
        let device = name.split('.').next().unwrap_or("").trim_end_matches(' ');
        let device = device.to_ascii_uppercase();
        name.ends_with(['.', ' '])
            || name.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
            || name.chars().any(char::is_control)
            || matches!(
                device.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || ["COM", "LPT"].iter().any(|prefix| {
                device.strip_prefix(*prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
    });
    if invalid {
        return Err(Error::Invalid(format!(
            "Windows cannot store the path \"{path}\". Rename it on the other device."
        )));
    }
    Ok(())
}

/// 掃描 Vault，回傳 Windows 無法儲存的相對路徑（已排序）。
pub fn windows_incompatible_paths(root: &Path) -> Result<Vec<String>> {
    fn visit(entries: fs::ReadDir, prefix: &str, paths: &mut Vec<String>) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if vault_fs::ignored_name(name) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_file() && !kind.is_dir() {
                continue;
            }
            let relative = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            if validate_windows_path(name).is_err() {
                paths.push(relative);
                continue;
            }
            if !kind.is_dir() {
                continue;
            }
            if let Ok(sub_entries) = fs::read_dir(entry.path()) {
                visit(sub_entries, &relative, paths);
            }
        }
    }

    let mut paths = Vec::new();
    visit(fs::read_dir(root)?, "", &mut paths);
    paths.sort();
    Ok(paths)
}

pub(crate) fn ignored(path: &str) -> bool {
    path.split('/').any(vault_fs::ignored_name)
}

/// Reserved at the sync root, but accessible to the raw storage backend.
pub(crate) fn reserved(path: &str) -> bool {
    let root = path.split('/').next().unwrap_or_default();
    root.eq_ignore_ascii_case(crate::crypto::KEY_FILE_NAME)
        || root.eq_ignore_ascii_case(crate::crypto::ENCRYPTED_PREFIX.trim_end_matches('/'))
}

pub(crate) fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            let bytes = fs::read(path).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })?;
            Ok(Some(bytes))
        }
        Ok(_) => Err(Error::Invalid(format!(
            "not a regular file: {}",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            Err(io::Error::new(error.kind(), format!("{}: {error}", path.display())).into())
        }
    }
}
