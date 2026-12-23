//! Remote encryption, device keys, and resumable conversion of sync folders.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use base64ct::{Base64, Encoding};
use notepad_vault::Vault;
use zeroize::Zeroizing;

use crate::crypto::{self, KeyFile, KeyState, MasterKey, ENCRYPTED_PREFIX, KEY_FILE_NAME};
use crate::engine::pull_only;
use crate::remote::{ignored, reserved, validate_path};
use crate::{
    sync_with_progress, Credentials, DeletionLimit, Deletions, Error, RemoteEntry, RemoteFile,
    RemoteStorage, Result,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Locked,
    Unlocked,
    Encrypting,
    Decrypting,
}

/// Where this device keeps master keys.
pub trait KeyStore: Send + Sync {
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>>;
    fn store(&self, account: &str, key: &[u8]) -> Result<()>;
    fn remove(&self, account: &str) -> Result<()>;
}

pub struct SystemKeyStore;

impl KeyStore for SystemKeyStore {
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>> {
        match Credentials::load(&format!("encryption:{account}")) {
            Ok(encoded) => {
                let encoded = Zeroizing::new(encoded);
                Base64::decode_vec(&encoded)
                    .map(Some)
                    .map_err(|_| Error::Invalid("invalid stored encryption key".into()))
            }
            Err(error) if error.is_missing() => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn store(&self, account: &str, key: &[u8]) -> Result<()> {
        let encoded = Zeroizing::new(Base64::encode_string(key));
        Credentials::store(&format!("encryption:{account}"), &encoded).map_err(Error::from)
    }

    fn remove(&self, account: &str) -> Result<()> {
        match Credentials::remove(&format!("encryption:{account}")) {
            Ok(()) => Ok(()),
            Err(error) if error.is_missing() => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[derive(Default)]
pub struct MemoryKeyStore {
    keys: Mutex<HashMap<String, Zeroizing<Vec<u8>>>>,
}

impl KeyStore for MemoryKeyStore {
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(account)
            .map(|key| key.to_vec()))
    }

    fn store(&self, account: &str, key: &[u8]) -> Result<()> {
        self.keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account.into(), Zeroizing::new(key.to_vec()));
        Ok(())
    }

    fn remove(&self, account: &str) -> Result<()> {
        self.keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(account);
        Ok(())
    }
}

fn read_key_file(remote: &dyn RemoteStorage) -> Result<Option<(KeyFile, Option<String>)>> {
    remote
        .get(KEY_FILE_NAME)?
        .map(|file| Ok((KeyFile::from_json(&file.bytes)?, file.etag)))
        .transpose()
}

fn require_key_file(remote: &dyn RemoteStorage) -> Result<(KeyFile, Option<String>)> {
    read_key_file(remote)?.ok_or_else(|| Error::Invalid("sync encryption is off".into()))
}

fn key_tag(
    remote: &dyn RemoteStorage,
    expected: &[u8],
    tag: Option<String>,
) -> Result<Option<String>> {
    if tag.is_some() {
        return Ok(tag);
    }
    let current = remote.get(KEY_FILE_NAME)?;
    match current {
        Some(file) if file.bytes == expected => Ok(file.etag),
        _ => Err(Error::Changed(KEY_FILE_NAME.into())),
    }
}

fn check_key_file(remote: &dyn RemoteStorage, file: &KeyFile, tag: Option<&str>) -> Result<()> {
    let (current, current_tag) = require_key_file(remote)?;
    if (tag.is_some() && tag != current_tag.as_deref()) || file.to_json()? != current.to_json()? {
        return Err(Error::Changed(KEY_FILE_NAME.into()));
    }
    Ok(())
}

// 儲存隨機 key_id 與 master key；密碼變更不會改變這兩個值。
fn store_key(keys: &dyn KeyStore, account: &str, file: &KeyFile, master: &MasterKey) -> Result<()> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(64));
    bytes.extend_from_slice(file.key_id.as_bytes());
    bytes.extend_from_slice(master.to_bytes());
    keys.store(account, &bytes)
}

fn load_key(keys: &dyn KeyStore, account: &str, file: &KeyFile) -> Result<Option<MasterKey>> {
    let Some(bytes) = keys.load(account)?.map(Zeroizing::new) else {
        return Ok(None);
    };
    let Some(master) = bytes.strip_prefix(file.key_id.as_bytes()) else {
        return Ok(None);
    };
    Ok(<[u8; 32]>::try_from(master).ok().map(MasterKey::from_bytes))
}

/// Wrap remote storage for a single normal sync run.
pub fn resolve<'a>(
    remote: &'a dyn RemoteStorage,
    keys: &dyn KeyStore,
    account: &str,
) -> Result<Box<dyn RemoteStorage + 'a>> {
    match read_key_file(remote)? {
        None => Ok(Box::new(PlainRemote::new(remote))),
        Some((file, _)) if file.state == KeyState::Active => {
            let master = load_key(keys, account, &file)?.ok_or(Error::EncryptionLocked)?;
            Ok(Box::new(EncryptedRemote::new(remote, &file, master)))
        }
        Some(_) => Err(Error::EncryptionLocked),
    }
}

pub fn status(remote: &dyn RemoteStorage, keys: &dyn KeyStore, account: &str) -> Result<State> {
    let Some((file, _)) = read_key_file(remote)? else {
        return Ok(State::Off);
    };
    Ok(match file.state {
        KeyState::Encrypting => State::Encrypting,
        KeyState::Decrypting => State::Decrypting,
        KeyState::Active if load_key(keys, account, &file)?.is_some() => State::Unlocked,
        KeyState::Active => State::Locked,
    })
}

pub fn unlock(
    remote: &dyn RemoteStorage,
    keys: &dyn KeyStore,
    account: &str,
    password: &str,
) -> Result<()> {
    let (file, _) = require_key_file(remote)?;
    let master = file.unlock(password)?;
    store_key(keys, account, &file, &master)
}

pub fn change_password(
    remote: &dyn RemoteStorage,
    keys: &dyn KeyStore,
    account: &str,
    old: &str,
    new: &str,
) -> Result<()> {
    let (file, tag) = require_key_file(remote)?;
    if file.state != KeyState::Active {
        return Err(Error::Invalid(
            "sync encryption conversion is in progress".into(),
        ));
    }
    let (updated, master) = file.rewrap(old, new)?;
    remote.put(KEY_FILE_NAME, &updated.to_json()?, tag.as_deref())?;
    store_key(keys, account, &updated, &master)
}

pub fn forget(keys: &dyn KeyStore, account: &str) -> Result<()> {
    keys.remove(account)
}

pub fn generate_passphrase() -> String {
    crypto::generate_passphrase()
}

fn migration_sync(vault: &Vault, remote: &dyn RemoteStorage, limit: DeletionLimit) -> Result<()> {
    sync_with_progress(vault, remote, Deletions::Ask, limit, &|_| {})?;
    Ok(())
}

// 確認來源在最後一次同步期間沒有改變，才可用這批 ETag 清除原始檔案。
fn sync_source(
    vault: &Vault,
    view: &dyn RemoteStorage,
    remote: &dyn RemoteStorage,
    encrypted: bool,
) -> Result<Vec<RemoteEntry>> {
    let mut before = cleanup_entries(remote, encrypted)?;
    for _ in 0..2 {
        pull_only(vault, view)?;
        let after = cleanup_entries(remote, encrypted)?;
        let same = before.len() == after.len()
            && before.iter().zip(&after).all(|(left, right)| {
                left.path == right.path && left.is_dir == right.is_dir && left.etag == right.etag
            });
        if same {
            return Ok(after);
        }
        before = after;
    }
    Err(Error::Changed("sync encryption source".into()))
}

/// Turn on encryption, or finish an interrupted turn-on.
pub fn enable(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    keys: &dyn KeyStore,
    account: &str,
    password: &str,
    limit: DeletionLimit,
) -> Result<()> {
    let plain = PlainRemote::new(remote);
    let (mut file, master, tag) = match read_key_file(remote)? {
        None => {
            let (mut file, master) = KeyFile::create(password)?;
            migration_sync(vault, &plain, limit)?;
            file.state = KeyState::Encrypting;
            let json = file.to_json()?;
            let tag = key_tag(remote, &json, remote.create(KEY_FILE_NAME, &json)?)?;
            (file, master, tag)
        }
        Some((file, tag)) => {
            match file.state {
                KeyState::Active => {
                    return Err(Error::Invalid("sync encryption is already active".into()));
                }
                KeyState::Decrypting => {
                    return Err(Error::Invalid("sync encryption is being disabled".into()));
                }
                KeyState::Encrypting => {}
            }
            let master = file.unlock(password)?;
            (file, master, tag)
        }
    };
    let source = sync_source(vault, &plain, remote, false)?;
    store_key(keys, account, &file, &master)?;
    let encrypted = EncryptedRemote::new(remote, &file, master);
    migration_sync(vault, &encrypted, limit)?;
    check_key_file(remote, &file, tag.as_deref())?;
    cleanup(remote, source, false)?;
    file.state = KeyState::Active;
    remote.put(KEY_FILE_NAME, &file.to_json()?, tag.as_deref())?;
    Ok(())
}

/// Turn off encryption, or finish an interrupted turn-off.
pub fn disable(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    keys: &dyn KeyStore,
    account: &str,
    password: &str,
    limit: DeletionLimit,
) -> Result<()> {
    let (mut file, mut tag) = require_key_file(remote)?;
    if file.state == KeyState::Encrypting {
        return Err(Error::Invalid("sync encryption is being enabled".into()));
    }
    let master = file.unlock(password)?;
    let encrypted = EncryptedRemote::new(remote, &file, master);
    if file.state == KeyState::Active {
        migration_sync(vault, &encrypted, limit)?;
        file.state = KeyState::Decrypting;
        let json = file.to_json()?;
        tag = key_tag(
            remote,
            &json,
            remote.put(KEY_FILE_NAME, &json, tag.as_deref())?,
        )?;
    }
    let source = sync_source(vault, &encrypted, remote, true)?;
    migration_sync(vault, &PlainRemote::new(remote), limit)?;
    check_key_file(remote, &file, tag.as_deref())?;
    cleanup(remote, source, true)?;
    remote.delete(KEY_FILE_NAME, tag.as_deref())?;
    forget(keys, account)
}

fn cleanup_entries(remote: &dyn RemoteStorage, encrypted: bool) -> Result<Vec<RemoteEntry>> {
    let mut entries = remote.list()?;
    entries.retain(|entry| {
        if ignored(&entry.path) {
            return false;
        }
        if encrypted {
            entry.path == ENCRYPTED_PREFIX.trim_end_matches('/')
                || entry.path.starts_with(ENCRYPTED_PREFIX)
        } else {
            !reserved(&entry.path)
        }
    });
    // LocalDir omits ETags and WebDAV listings may report weak validators.
    for entry in entries.iter_mut().filter(|entry| {
        !entry.is_dir
            && entry
                .etag
                .as_deref()
                .is_none_or(|tag| !tag.starts_with('"'))
    }) {
        entry.etag = remote
            .get(&entry.path)?
            .ok_or_else(|| Error::Changed(entry.path.clone()))?
            .etag;
        if entry
            .etag
            .as_deref()
            .is_none_or(|tag| !tag.starts_with('"'))
        {
            return Err(Error::Invalid(format!(
                "missing strong ETag: {}",
                entry.path
            )));
        }
    }
    entries.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

fn cleanup(
    remote: &dyn RemoteStorage,
    mut entries: Vec<RemoteEntry>,
    encrypted: bool,
) -> Result<()> {
    // Delete conditional on the version that was migrated, then remove directories inside out.
    entries.sort_by(|left, right| right.path.cmp(&left.path));
    for entry in entries {
        if entry.is_dir {
            remote.remove_empty_dir(&entry.path)?;
        } else {
            remote.delete(&entry.path, entry.etag.as_deref())?;
        }
    }
    if let Some(entry) = cleanup_entries(remote, encrypted)?.first() {
        return Err(Error::Changed(entry.path.clone()));
    }
    Ok(())
}

fn visible_path(path: &str) -> Result<()> {
    validate_path(path)?;
    if reserved(path) || ignored(path) {
        return Err(Error::Invalid(format!("reserved sync path: {path}")));
    }
    Ok(())
}

struct PlainRemote<'a> {
    inner: &'a dyn RemoteStorage,
    identity: String,
}

impl<'a> PlainRemote<'a> {
    fn new(inner: &'a dyn RemoteStorage) -> Self {
        Self {
            inner,
            identity: inner.identity().unwrap_or_else(|| "local".into()),
        }
    }
}

impl RemoteStorage for PlainRemote<'_> {
    fn list(&self) -> Result<Vec<RemoteEntry>> {
        self.list_with_progress(&|_| {})
    }

    fn list_with_progress(&self, found: &dyn Fn(usize)) -> Result<Vec<RemoteEntry>> {
        let mut entries = self.inner.list_with_progress(found)?;
        entries.retain(|entry| !reserved(&entry.path));
        Ok(entries)
    }

    fn get(&self, path: &str) -> Result<Option<RemoteFile>> {
        self.get_cached(path, None)
    }

    fn get_cached(&self, path: &str, cached: Option<RemoteFile>) -> Result<Option<RemoteFile>> {
        if reserved(path) {
            return Ok(None);
        }
        self.inner.get_cached(path, cached)
    }

    fn put(&self, path: &str, bytes: &[u8], if_match: Option<&str>) -> Result<Option<String>> {
        visible_path(path)?;
        self.inner.put(path, bytes, if_match)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<Option<String>> {
        visible_path(path)?;
        self.inner.create(path, bytes)
    }

    fn delete(&self, path: &str, if_match: Option<&str>) -> Result<()> {
        visible_path(path)?;
        self.inner.delete(path, if_match)
    }

    fn remove_empty_dir(&self, path: &str) -> Result<()> {
        visible_path(path)?;
        self.inner.remove_empty_dir(path)
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        visible_path(path)?;
        self.inner.mkdir(path)
    }

    fn move_file(&self, from: &str, to: &str, if_match: Option<&str>) -> Result<()> {
        visible_path(from)?;
        visible_path(to)?;
        self.inner.move_file(from, to, if_match)
    }

    fn identity(&self) -> Option<String> {
        Some(self.identity.clone())
    }

    fn local_root(&self) -> Option<&Path> {
        self.inner.local_root()
    }
}

struct EncryptedRemote<'a> {
    inner: &'a dyn RemoteStorage,
    master: MasterKey,
    identity: String,
    markers: Mutex<HashSet<String>>,
    directories: Mutex<Option<HashSet<String>>>,
}

impl<'a> EncryptedRemote<'a> {
    fn new(inner: &'a dyn RemoteStorage, file: &KeyFile, master: MasterKey) -> Self {
        Self {
            inner,
            master,
            identity: format!(
                "{}#enc:{}",
                inner.identity().as_deref().unwrap_or("local"),
                file.key_id
            ),
            markers: Mutex::new(HashSet::new()),
            directories: Mutex::new(None),
        }
    }

    fn object(&self, path: &str) -> Result<String> {
        visible_path(path.strip_suffix('/').unwrap_or(path))?;
        Ok(format!(
            "{ENCRYPTED_PREFIX}{}",
            self.master.encrypt_name(path)?
        ))
    }

    fn read_object(&self, path: &str) -> Result<Option<RemoteFile>> {
        self.inner
            .get(&self.object(path)?)?
            .map(|mut file| {
                file.bytes = self.master.decrypt_content(path, &file.bytes)?;
                Ok(file)
            })
            .transpose()
    }

    fn marker(&self, path: &str) -> Result<()> {
        if self
            .markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(path)
        {
            return Ok(());
        }
        let marker = format!("{path}/");
        if self.read_object(path)?.is_some() {
            return Err(Error::Changed(path.into()));
        }
        if let Some(file) = self.read_object(&marker)? {
            if !file.bytes.is_empty() {
                return Err(Error::Decrypt);
            }
        } else {
            match self.inner.create(
                &self.object(&marker)?,
                &self.master.encrypt_content(&marker, b"")?,
            ) {
                Ok(_) => {}
                Err(Error::Changed(_)) => match self.read_object(&marker)? {
                    Some(file) if file.bytes.is_empty() => {}
                    Some(_) => return Err(Error::Decrypt),
                    None => return Err(Error::Changed(path.into())),
                },
                Err(error) => return Err(error),
            }
        }
        self.markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.into());
        if let Some(dirs) = self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            dirs.insert(path.into());
        }
        Ok(())
    }

    fn file_destination(&self, path: &str) -> Result<String> {
        visible_path(path)?;
        if self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            self.list()?;
        }
        if self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|dirs| dirs.contains(path))
            || self.read_object(&format!("{path}/"))?.is_some()
        {
            return Err(Error::Changed(path.into()));
        }
        if let Some((parent, _)) = path.rsplit_once('/') {
            self.mkdir(parent)?;
        }
        self.object(path)
    }
}

fn directory(path: &str) -> RemoteEntry {
    RemoteEntry {
        path: path.into(),
        is_dir: true,
        etag: None,
        modified: None,
        size: 0,
    }
}

impl RemoteStorage for EncryptedRemote<'_> {
    fn list(&self) -> Result<Vec<RemoteEntry>> {
        self.list_with_progress(&|_| {})
    }

    fn list_with_progress(&self, found: &dyn Fn(usize)) -> Result<Vec<RemoteEntry>> {
        let mut entries = BTreeMap::<String, RemoteEntry>::new();
        let mut listed_markers = HashSet::new();
        for mut entry in self.inner.list_with_progress(found)? {
            let Some(name) = entry.path.strip_prefix(ENCRYPTED_PREFIX) else {
                continue;
            };
            if entry.is_dir || ignored(name) {
                continue;
            }
            let path = self.master.decrypt_name(name)?;
            let (path, is_dir) = match path.strip_suffix('/') {
                Some(path) => (path, true),
                None => (path.as_str(), false),
            };
            visible_path(path)?;
            entry.path = path.into();
            entry.is_dir = is_dir;
            // PROPFIND may omit the size, represented as zero by the backend.
            entry.size = entry.size.saturating_sub(4 + 32 + 16);
            if is_dir {
                if entry.size != 0 {
                    return Err(Error::Decrypt);
                }
                listed_markers.insert(path.to_owned());
            }
            if let Some(previous) = entries.insert(path.into(), entry) {
                if !previous.is_dir || !is_dir {
                    return Err(Error::Invalid(format!("duplicate encrypted path: {path}")));
                }
            }
            for (end, _) in path.match_indices('/') {
                let parent = &path[..end];
                if !entries
                    .entry(parent.into())
                    .or_insert_with(|| directory(parent))
                    .is_dir
                {
                    return Err(Error::Invalid(format!(
                        "file is also a directory: {parent}"
                    )));
                }
            }
        }
        self.markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|path| listed_markers.contains(path));
        *self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(
            entries
                .values()
                .filter(|entry| entry.is_dir)
                .map(|entry| entry.path.clone())
                .collect(),
        );
        Ok(entries.into_values().collect())
    }

    fn get(&self, path: &str) -> Result<Option<RemoteFile>> {
        visible_path(path)?;
        self.read_object(path)
    }

    fn put(&self, path: &str, bytes: &[u8], if_match: Option<&str>) -> Result<Option<String>> {
        self.inner.put(
            &self.file_destination(path)?,
            &self.master.encrypt_content(path, bytes)?,
            if_match,
        )
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<Option<String>> {
        self.inner.create(
            &self.file_destination(path)?,
            &self.master.encrypt_content(path, bytes)?,
        )
    }

    fn delete(&self, path: &str, if_match: Option<&str>) -> Result<()> {
        visible_path(path)?;
        let object = self.object(path)?;
        if if_match.is_none() && self.inner.get(&object)?.is_none() {
            return self.remove_empty_dir(path);
        }
        self.inner.delete(&object, if_match)?;
        *self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    fn remove_empty_dir(&self, path: &str) -> Result<()> {
        visible_path(path)?;
        let prefix = format!("{path}/");
        for entry in self.list()? {
            if entry.path == path && !entry.is_dir {
                return Err(Error::Changed(path.into()));
            }
            if entry.path.starts_with(&prefix) {
                return Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty).into());
            }
        }
        if let Some(marker) = self.read_object(&prefix)? {
            if !marker.bytes.is_empty() {
                return Err(Error::Decrypt);
            }
            self.inner
                .delete(&self.object(&prefix)?, marker.etag.as_deref())?;
        }
        self.markers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(path);
        *self
            .directories
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        visible_path(path)?;
        for (end, _) in path.match_indices('/') {
            self.marker(&path[..end])?;
        }
        self.marker(path)
    }

    fn move_file(&self, from: &str, to: &str, if_match: Option<&str>) -> Result<()> {
        let file = self.get(from)?.ok_or_else(|| Error::Changed(from.into()))?;
        if if_match.is_some() && file.etag.as_deref() != if_match {
            return Err(Error::Changed(from.into()));
        }
        // The authentication data binds ciphertext to its original path.
        self.create(to, &file.bytes)?;
        // 若刪除失敗，保留目的檔案，避免在遠端請求結果不明時遺失資料。
        self.delete(from, file.etag.as_deref())
    }

    fn identity(&self) -> Option<String> {
        Some(self.identity.clone())
    }

    fn local_root(&self) -> Option<&Path> {
        self.inner.local_root()
    }
}
