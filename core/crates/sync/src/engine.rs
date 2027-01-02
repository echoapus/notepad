use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::str;
use std::time::SystemTime;

use base64ct::{Base64, Encoding};
use ring::digest::{digest, SHA256};
use serde::{Deserialize, Serialize};

use notepad_index::{Entry, Index, SyncState};
use notepad_merge::{conflict_text, merge, MergeResult};
use notepad_vault::{
    canonical_id, fs as vault_fs, is_markdown, normalize, note_id, portable_path, stem, NoteId,
    Vault,
};

use crate::journal::{ConflictCopy, Pending, Resolution};
use crate::remote::{etag, read_file, reserved, validate_path, validate_windows_path};
use crate::{Error, RemoteEntry, RemoteFile, RemoteStorage, Result};

fn ignored(path: &str) -> bool {
    reserved(path) || crate::remote::ignored(path)
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct SyncReport {
    pub uploaded: usize,
    pub downloaded: usize,
    pub moved: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    pub merged: usize,
    /// Newly synchronized conflict copy paths, relative to the vault.
    pub conflicts: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    /// The remote answered and is being listed.
    Listing { found: usize },
    /// Files and folders handled so far, including unchanged ones.
    Syncing { done: usize, total: usize },
}

/// What to do when a sync reaches the mass-deletion threshold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Deletions {
    /// Return `Error::MassDeletion` when the threshold is reached.
    #[default]
    Ask,
    /// Propagate the deletions without confirmation.
    Allow,
    /// Propagate or restore only the confirmed set of deletions.
    Confirmed { fingerprint: u64, restore: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeletionLimit {
    /// Minimum percentage of synchronized files, clamped to 1–100.
    pub percent: u32,
    /// Minimum number of files, clamped to at least one.
    pub min_files: usize,
}

impl Default for DeletionLimit {
    fn default() -> Self {
        Self {
            percent: 30,
            min_files: 1,
        }
    }
}

/// Synchronize a vault against its configured remote. Completed files are checkpointed
/// individually. A later call resumes an interrupted merge or conflict copy.
pub fn sync(vault: &Vault, remote: &dyn RemoteStorage) -> Result<SyncReport> {
    sync_with(vault, remote, Deletions::Allow, DeletionLimit::default())
}

/// Like [`sync`], but checks for mass deletions first.
pub fn sync_with(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    deletions: Deletions,
    limit: DeletionLimit,
) -> Result<SyncReport> {
    sync_with_progress(vault, remote, deletions, limit, &|_| {})
}

/// Like [`sync_with`], reporting progress on the calling thread.
pub fn sync_with_progress(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    deletions: Deletions,
    limit: DeletionLimit,
    progress: &dyn Fn(Progress),
) -> Result<SyncReport> {
    sync_inner(
        vault,
        remote,
        deletions,
        limit,
        progress,
        cfg!(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "windows"
        )),
        cfg!(target_os = "windows"),
    )
}

pub(crate) fn sync_inner(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    deletions: Deletions,
    limit: DeletionLimit,
    progress: &dyn Fn(Progress),
    case_insensitive: bool,
    windows: bool,
) -> Result<SyncReport> {
    if remote
        .local_root()
        .is_some_and(|root| root.starts_with(vault.root()) || vault.root().starts_with(root))
    {
        return Err(Error::Invalid("vault and remote folders overlap".into()));
    }

    let guard = vault_fs::lock_file(&state_path(vault, "sync.guard")?)?;
    match guard.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(Error::Busy),
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }

    let base = state_path(vault, "base")?;
    let cache_path = state_path(vault, "sync-etags")?;
    let journal = state_path(vault, "sync-pending")?;
    let identity_change = if let Some(identity) = remote.identity() {
        let path = state_path(vault, "sync-remote")?;
        (read_file(&path)?.as_deref() != Some(identity.as_bytes())).then_some((path, identity))
    } else {
        None
    };
    // Reject unrepresentable names before recovery or reconciliation can change either side.
    let mut entries = if windows {
        {
            // Vault::lock also resumes trash operations, so take only its file lock here.
            let guard = vault_fs::lock_file(&state_path(vault, "vault.guard")?)?;
            guard.lock()?;
            validate_windows_disk(vault.root())?;
            if identity_change.is_none() {
                if base.try_exists()? {
                    validate_windows_disk(&base)?;
                }
                if let Some(pending) = Pending::load(&journal)? {
                    validate_windows_pending(&pending)?;
                }
            }
        }
        let entries = remote.list_with_progress(&|found| progress(Progress::Listing { found }))?;
        for entry in &entries {
            if !ignored(&entry.path) {
                validate_windows_path(&entry.path)?;
            }
        }
        Some(entries)
    } else {
        None
    };
    if !remote.encryption_view() {
        let encrypted = |entries: &[RemoteEntry]| entries.iter().any(|entry| reserved(&entry.path));
        if match &entries {
            Some(entries) => encrypted(entries),
            None => encrypted(&remote.list()?),
        } {
            return Err(Error::EncryptionLocked);
        }
    }
    if case_insensitive {
        let _guard = vault.lock()?;
        recover_case_temps(vault.root())?;
    }
    if let Some((identity_path, identity)) = identity_change {
        // Without a base, reconciliation infers no deletions and preserves differing overlaps.
        match fs::remove_dir_all(&base) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            result => result?,
        }
        vault_fs::remove_file(&cache_path)?;
        vault_fs::remove_file(&journal)?;
        vault_fs::atomic_write(&identity_path, identity.as_bytes())?;
    }
    fs::create_dir_all(&base)?;
    if case_insensitive {
        let _guard = vault.lock()?;
        recover_case_temps(&base)?;
    }

    let cached = read_file(&cache_path)?
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut engine = Engine {
        vault,
        remote,
        base,
        journal,
        index: Index::open(vault)?,
        report: SyncReport::default(),
        cached,
        listed_tags: BTreeMap::new(),
        deletions,
        limit,
        progress,
        case_insensitive,
        windows,
    };
    let result = (|| {
        if let Some(mut pending) = Pending::load(&engine.journal)? {
            let _ = engine.apply_pending(&mut pending)?;
            entries = None;
        }
        engine.run(entries)
    })();
    // Keep validators after a failure too, so a retry does not download finished files again.
    let saved = serde_json::to_vec(&engine.cached)
        .map_err(Error::from)
        .and_then(|bytes| Ok(vault_fs::atomic_write(&cache_path, &bytes)?));
    result?;
    saved?;
    Ok(engine.report)
}

/// Catch up a conversion source without publishing changes or propagating deletions.
pub(crate) fn pull_only(vault: &Vault, remote: &dyn RemoteStorage) -> Result<()> {
    if remote
        .local_root()
        .is_some_and(|root| root.starts_with(vault.root()) || vault.root().starts_with(root))
    {
        return Err(Error::Invalid("vault and remote folders overlap".into()));
    }
    let guard = vault_fs::lock_file(&state_path(vault, "sync.guard")?)?;
    match guard.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(Error::Busy),
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    let case_insensitive = cfg!(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ));
    let windows = cfg!(target_os = "windows");
    let source = Listing::remote(remote, case_insensitive, windows)?;
    let base = state_path(vault, "base")?;
    let copies_path = state_path(vault, "sync-conversion-copies")?;
    let mut copies: ConversionCopies = read_file(&copies_path)?
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?
        .unwrap_or_default();
    let source_identity = remote.identity().unwrap_or_else(|| "local".into());
    if copies.source != source_identity {
        vault_fs::remove_file(&copies_path)?;
        copies = ConversionCopies {
            source: source_identity,
            ..ConversionCopies::default()
        };
    }
    {
        let _guard = vault.lock()?;
        for copy in copies.copies.values() {
            let file = checked(vault.root(), &copy.path)?;
            if read_file(&file)?.is_none() {
                vault_fs::atomic_write(&file, &copy.bytes)?;
            }
        }
    }
    let current_identity = read_file(&state_path(vault, "sync-remote")?)?;
    let same_identity = remote
        .identity()
        .is_some_and(|identity| current_identity.as_deref() == Some(identity.as_bytes()));
    {
        let _guard = vault.lock()?;
        if case_insensitive {
            recover_case_temps(vault.root())?;
        }
        let local = Listing::disk(vault.root(), case_insensitive, windows)?;
        let empty = Listing::default();
        sync_paths(&local, &source, &empty)?;
        if case_insensitive {
            plan_case_renames(&local, &source, &empty)?;
        }
        for path in &source.dirs {
            fs::create_dir_all(checked(vault.root(), path)?)?;
        }
    }
    for path in &source.files {
        let remote = remote
            .get(path)?
            .ok_or_else(|| Error::Changed(path.clone()))?;
        let bytes = normalize_bytes(path, remote.bytes);
        let _guard = vault.lock()?;
        let file = checked(vault.root(), path)?;
        let local = read_file(&file)?.map(|bytes| normalize_bytes(path, bytes));
        let previous = if same_identity {
            read_file(&checked(&base, path)?)?.map(|bytes| normalize_bytes(path, bytes))
        } else {
            None
        };
        if local.is_none() || (local == previous && local.as_deref() != Some(bytes.as_slice())) {
            vault_fs::atomic_write(&file, &bytes)?;
        } else if local.as_deref() != Some(bytes.as_slice())
            && previous.as_deref() != Some(bytes.as_slice())
            && notebook_file(path)
        {
            if let (Some(base), Some(local)) = (previous.as_deref(), local.as_deref()) {
                if let (Some(base), Some(local), Some(remote)) = (
                    as_text(path, base),
                    as_text(path, local),
                    as_text(path, &bytes),
                ) {
                    if let MergeResult::Clean(merged) = merge(base, local, remote) {
                        vault_fs::atomic_write(&file, merged.as_bytes())?;
                    }
                }
            }
        } else if local.as_deref() != Some(bytes.as_slice())
            && previous.as_deref() != Some(bytes.as_slice())
        {
            let digest = Base64::encode_string(digest(&SHA256, &bytes).as_ref());
            let key = format!("{path}\0{digest}");
            if !copies.copies.contains_key(&key) {
                copies
                    .copies
                    .insert(key.clone(), conflict_copy(path, path, &bytes, windows)?);
                vault_fs::atomic_write(&copies_path, &serde_json::to_vec(&copies)?)?;
            }
            let copy = &copies.copies[&key];
            let destination = checked(vault.root(), &copy.path)?;
            if read_file(&destination)?.is_none() {
                vault_fs::atomic_write(&destination, &copy.bytes)?;
            }
        }
        if same_identity {
            // Remember the captured source version while keeping the current sync identity.
            vault_fs::atomic_write(&checked(&base, path)?, &bytes)?;
        }
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
struct ConversionCopies {
    source: String,
    copies: BTreeMap<String, ConflictCopy>,
}

pub(crate) fn clear_conversion_copies(vault: &Vault) -> Result<()> {
    Ok(vault_fs::remove_file(&state_path(
        vault,
        "sync-conversion-copies",
    )?)?)
}

#[derive(Default)]
pub(crate) struct Listing {
    files: BTreeSet<String>,
    dirs: BTreeSet<String>,
}

impl Listing {
    fn disk(root: &Path, case_insensitive: bool, windows: bool) -> Result<Self> {
        let mut listing = Self::default();
        for (path, is_dir) in vault_fs::walk(root, &[])? {
            listing.insert(portable_path(&path), is_dir, case_insensitive, windows)?;
        }
        Ok(listing)
    }

    fn remote(remote: &dyn RemoteStorage, case_insensitive: bool, windows: bool) -> Result<Self> {
        Self::from_entries(remote.list()?, case_insensitive, windows)
    }

    fn from_entries(
        entries: Vec<RemoteEntry>,
        case_insensitive: bool,
        windows: bool,
    ) -> Result<Self> {
        let mut listing = Self::default();
        for entry in entries {
            listing.insert(entry.path, entry.is_dir, case_insensitive, windows)?;
        }
        Ok(listing)
    }

    pub(crate) fn insert(
        &mut self,
        path: String,
        directory: bool,
        case_insensitive: bool,
        windows: bool,
    ) -> Result<()> {
        if reserved(&path) {
            return Ok(());
        }
        if windows {
            if ignored(&path) {
                return Ok(());
            }
            validate_windows_path(&path)?;
        }
        validate_path(&path)?;
        if ignored(&path)
            || (case_insensitive
                && !directory
                && case_temp_destination(file_name(Path::new(&path))).is_some())
        {
            return Ok(());
        }
        if self.files.contains(&path) || self.dirs.contains(&path) {
            return Err(Error::Invalid(format!("duplicate listing entry: {path}")));
        }
        if directory {
            self.dirs.insert(path);
        } else {
            self.files.insert(path);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct CachedVersion {
    tag: String,
    hash: String,
}

struct Engine<'a> {
    vault: &'a Vault,
    remote: &'a dyn RemoteStorage,
    base: PathBuf,
    journal: PathBuf,
    index: Index,
    report: SyncReport,
    cached: BTreeMap<String, CachedVersion>,
    /// ETags from this run's remote listing. Stale once a path is written.
    listed_tags: BTreeMap<String, String>,
    deletions: Deletions,
    limit: DeletionLimit,
    progress: &'a dyn Fn(Progress),
    case_insensitive: bool,
    windows: bool,
}

#[derive(Clone, Copy)]
struct Move<'a> {
    to: &'a str,
    local_moved: bool,
}

impl Engine<'_> {
    fn local_listing(&self) -> Result<Listing> {
        let _guard = self.vault.lock()?;
        Listing::disk(self.vault.root(), self.case_insensitive, self.windows)
    }

    fn run(&mut self, entries: Option<Vec<RemoteEntry>>) -> Result<()> {
        let mut local = self.local_listing()?;
        let progress = self.progress;
        let entries = match entries {
            Some(entries) => entries,
            None => self
                .remote
                .list_with_progress(&|found| progress(Progress::Listing { found }))?,
        };
        self.listed_tags = entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .filter_map(|entry| Some((entry.path.clone(), entry.etag.clone()?)))
            .collect();
        let mut remote = Listing::from_entries(entries, self.case_insensitive, self.windows)?;
        let mut base = Listing::disk(&self.base, self.case_insensitive, self.windows)?;
        if self.case_insensitive {
            let renames = plan_case_renames(&local, &remote, &base)?;
            if !renames.is_empty() {
                self.apply_case_renames(&renames)?;
                // The listing below replaces the one these tags came from.
                self.listed_tags.clear();
                let new_local = self.local_listing()?;
                let new_remote = Listing::remote(self.remote, true, self.windows)?;
                let new_base = Listing::disk(&self.base, true, self.windows)?;
                for rename in renames {
                    if [&new_local, &new_remote, &new_base]
                        .iter()
                        .any(|listing| !listing.files.contains(rename.new))
                    {
                        return Err(Error::Changed(rename.new.into()));
                    }
                }
                (local, remote, base) = (new_local, new_remote, new_base);
                if let Some(rename) = plan_case_renames(&local, &remote, &base)?.first() {
                    return Err(Error::Changed(rename.new.into()));
                }
            }
            self.cached.retain(|path, _| base.files.contains(path));
        }
        if self.check_deletions(&local, &remote, &base)? {
            base = Listing::disk(&self.base, self.case_insensitive, self.windows)?;
        }

        let (files, dirs) = sync_paths(&local, &remote, &base)?;
        {
            let _guard = self.vault.lock()?;
            for entry in self.index.entries()? {
                let path = portable_path(&entry.path);
                // A filesystem lookup can still find an old spelling after a case rename.
                let exists = if self.case_insensitive && !local.files.contains(&path) {
                    has_exact_file(self.vault.root(), &path)?
                } else {
                    checked(self.vault.root(), &path)?.is_file()
                };
                if !exists {
                    self.index.remove(entry.id)?;
                }
            }
        }
        let total = dirs.len() + files.len();
        let mut done = 0;
        for &path in &dirs {
            progress(Progress::Syncing { done, total });
            done += 1;
            if !base.dirs.contains(path)
                && (local.dirs.contains(path) || remote.dirs.contains(path))
            {
                if !remote.dirs.contains(path) {
                    self.remote.mkdir(path)?;
                }
                let _guard = self.vault.lock()?;
                if !local.dirs.contains(path) {
                    fs::create_dir_all(checked(self.vault.root(), path)?)?;
                }
                fs::create_dir_all(checked(&self.base, path)?)?;
            }
        }

        self.inherit_move_bases(&local, &remote, &base)?;
        let moves = find_moves(&local, &remote, &base);
        let mut moved = BTreeSet::new();
        for (&from, &movement) in &moves {
            progress(Progress::Syncing {
                done: done + moved.len(),
                total,
            });
            if self.try_move(from, movement)? {
                moved.extend([from, movement.to]);
            }
        }
        done += moved.len();

        let mut files: Vec<_> = files.into_iter().collect();
        files.sort_by_key(|&path| {
            let removal = base.files.contains(path)
                && (!local.files.contains(path) || !remote.files.contains(path));
            (removal, trash_metadata(path), path)
        });
        for path in files {
            if !moved.contains(path) {
                progress(Progress::Syncing { done, total });
                self.reconcile(path, moves.get(path).copied(), remote.files.contains(path))?;
                done += 1;
            }
        }
        if base
            .dirs
            .iter()
            .any(|path| !local.dirs.contains(path) || !remote.dirs.contains(path))
        {
            self.remove_empty_dirs(&base)?;
        }
        progress(Progress::Syncing { done, total });
        Ok(())
    }

    fn apply_case_renames(&mut self, renames: &[CaseRename<'_>]) -> Result<()> {
        for rename in renames
            .iter()
            .filter(|rename| rename.side == CaseSide::Remote)
        {
            // Revalidate the base ETag so a remote edit can move with the file.
            let file = self
                .remote_file(rename.old)?
                .ok_or_else(|| Error::Changed(rename.old.into()))?;
            {
                let _guard = self.vault.lock()?;
                if self.read_local_bytes(rename.new)?.is_none() {
                    return Err(Error::Changed(rename.new.into()));
                }
            }
            self.remote
                .move_file(rename.old, rename.new, file.etag.as_deref())?;
            self.report.moved += 1;
        }
        let _guard = self.vault.lock()?;
        for rename in renames
            .iter()
            .filter(|rename| rename.side == CaseSide::Local)
        {
            rename_case_file(self.vault.root(), rename.old, rename.new, |source| {
                read_file(source)?.ok_or_else(|| Error::Changed(rename.old.into()))?;
                Ok(())
            })?;
            self.report.moved += 1;
        }
        for rename in renames {
            if !has_exact_file(self.vault.root(), rename.new)? {
                return Err(Error::Changed(rename.new.into()));
            }
        }
        for rename in renames {
            rename_case_file(&self.base, rename.old, rename.new, |_| Ok(()))?;
            // ETags belong to one URL; the same tag at the new path may be another version.
            self.cached.remove(rename.old);
            self.cached.remove(rename.new);
            self.checkpoint_index(rename.new, self.base_file(rename.new)?.as_deref())?;
            let old = Path::new(rename.old);
            let old_id = note_id(old);
            if old_id != note_id(Path::new(rename.new))
                && self
                    .index
                    .get(old_id)?
                    .is_some_and(|entry| entry.path.as_path() == old)
            {
                self.index.remove(old_id)?;
            }
        }
        Ok(())
    }

    /// Require confirmation at the configured threshold when the deletion set is unconfirmed.
    /// Returns true when base files were removed so the caller must reread the base.
    fn check_deletions(&self, local: &Listing, remote: &Listing, base: &Listing) -> Result<bool> {
        if self.deletions == Deletions::Allow {
            return Ok(false);
        }
        // Trash payloads leave on purge, and notes moved to the trash are moves, not deletions.
        let moves = find_moves(local, remote, base);
        let mut total = 0;
        let mut deleted = Vec::new();
        let mut local_missing = 0;
        let mut remote_missing = 0;
        let mut fingerprint = 0xcbf29ce484222325u64;
        for path in base.files.iter().map(String::as_str) {
            if first_component(path).eq_ignore_ascii_case(".trash") {
                continue;
            }
            total += 1;
            if moves.contains_key(path) {
                continue;
            }
            let side = match (!local.files.contains(path), !remote.files.contains(path)) {
                (true, false) => {
                    local_missing += 1;
                    1
                }
                (false, true) => {
                    remote_missing += 1;
                    2
                }
                (true, true) => 3,
                (false, false) => continue,
            };
            deleted.push(path);
            // FNV-1a over sorted paths, using NUL (invalid in paths) to delimit entries.
            for byte in std::iter::once(side).chain(path.bytes()).chain([0]) {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
        let percent = u128::from(self.limit.percent.clamp(1, 100));
        let reached_limit = deleted.len() >= self.limit.min_files.max(1)
            && deleted.len() as u128 * 100 >= total as u128 * percent;
        match self.deletions {
            Deletions::Allow => Ok(false),
            Deletions::Confirmed {
                fingerprint: confirmed,
                restore,
            } if confirmed == fingerprint => {
                if !restore {
                    return Ok(false);
                }
                // Without a base, reconciliation copies a one-sided file to the other side.
                for path in deleted {
                    vault_fs::remove_file(&checked(&self.base, path)?)?;
                }
                Ok(true)
            }
            // A stale restore must not turn into deletions, so it always asks again.
            Deletions::Confirmed { restore: true, .. } if !deleted.is_empty() => {
                Err(Error::MassDeletion {
                    deleted: deleted.len(),
                    total,
                    local_missing,
                    remote_missing,
                    fingerprint,
                })
            }
            // A stale allow needs no new question once the deletions fall below the threshold.
            _ if !reached_limit => Ok(false),
            Deletions::Ask | Deletions::Confirmed { .. } => Err(Error::MassDeletion {
                deleted: deleted.len(),
                total,
                local_missing,
                remote_missing,
                fingerprint,
            }),
        }
    }

    fn inherit_move_bases(&self, local: &Listing, remote: &Listing, base: &Listing) -> Result<()> {
        // Both sides may have moved a file independently, or a rename may have
        // completed just before interruption. Carry the ancestor to its new path.
        let mut removed = BTreeMap::new();
        for old in &base.files {
            if !local.files.contains(old) && !remote.files.contains(old) {
                if let Some(key) = move_key(old) {
                    removed
                        .entry(key)
                        .and_modify(|source| *source = None)
                        .or_insert(Some(old.as_str()));
                }
            }
        }
        for path in local.files.intersection(&remote.files) {
            if base.files.contains(path) {
                continue;
            }
            let Some(old) = move_key(path).and_then(|key| removed.get(&key).copied().flatten())
            else {
                continue;
            };
            if let Some(bytes) = self.base_file(old)? {
                vault_fs::atomic_write(&checked(&self.base, path)?, &bytes)?;
            }
        }
        Ok(())
    }

    fn try_move(&mut self, from: &str, movement: Move<'_>) -> Result<bool> {
        let to = movement.to;
        let source = checked(self.vault.root(), from)?;
        let destination = checked(self.vault.root(), to)?;
        let Some(base) = self.base_file(from)? else {
            return Ok(false);
        };
        let remote = self.remote_file(from)?;
        let new_remote = self.remote_file(to)?;
        let guard = self.vault.lock()?;
        let local = self.read_local(from)?;
        let new_local = self.read_local(to)?;
        if movement.local_moved {
            let Some(remote) = remote else {
                return Ok(false);
            };
            if local.is_some()
                || new_remote.is_some()
                || new_local.as_deref() != Some(base.as_slice())
                || remote.bytes != base
            {
                return Ok(false);
            }
            drop(guard);
            self.remote.move_file(from, to, remote.etag.as_deref())?;
            let _guard = self.vault.lock()?;
            if self.read_local(from)? != local || self.read_local(to)? != new_local {
                return Err(Error::Changed(to.into()));
            }
            self.checkpoint(to, Some(&base))?;
            self.checkpoint(from, None)?;
        } else {
            if remote.is_some()
                || new_local.is_some()
                || new_remote.as_ref().map(|file| file.bytes.as_slice()) != Some(base.as_slice())
                || local.as_deref() != Some(base.as_slice())
            {
                return Ok(false);
            }
            fs::create_dir_all(destination.parent().expect("move destination"))?;
            fs::rename(source, destination)?;
            self.checkpoint(to, Some(&base))?;
            self.checkpoint(from, None)?;
        }
        self.report.moved += 1;
        Ok(true)
    }

    fn reconcile(
        &mut self,
        path: &str,
        movement: Option<Move<'_>>,
        remote_was_listed: bool,
    ) -> Result<()> {
        let file = checked(self.vault.root(), path)?;
        let base = self.base_file(path)?;
        if let Some(base) = base
            .as_deref()
            .filter(|base| self.listed_unchanged(path, base))
        {
            let _guard = self.vault.lock()?;
            let local = self.read_local(path)?;
            if local.as_deref() == Some(base) {
                return self.checkpoint(path, Some(base));
            }
        }
        // Anything that may transfer data is revalidated first, since the listing can be outdated.
        let remote = self.remote_file(path)?;
        let moved_destination = self.move_destination_exists(movement)?;
        let guard = self.vault.lock()?;
        let local = self.read_local(path)?;
        let remote_bytes = remote.as_ref().map(|file| file.bytes.as_slice());
        let local_bytes = local.as_deref();
        if local_bytes == remote_bytes {
            return self.checkpoint(path, local_bytes);
        }
        if base.is_some() && remote_bytes == base.as_deref() {
            drop(guard);
            self.write_remote(path, remote.as_ref(), local_bytes)?;
            let _guard = self.vault.lock()?;
            self.check_local(path, local_bytes)?;
            return self.checkpoint(path, local_bytes);
        }
        if base.is_some() && local_bytes == base.as_deref() {
            if remote_bytes.is_none() && remote_was_listed {
                return Err(Error::Changed(path.into()));
            }
            self.write_local(&file, remote_bytes)?;
            return self.checkpoint(path, remote_bytes);
        }

        let (resolution, copy) = match (local_bytes, remote_bytes) {
            // Journal initial transfers so interrupted writes can resume safely.
            (Some(_), None) if base.is_none() => (Resolution::KeepLocal, None),
            (None, Some(_)) if base.is_none() => (Resolution::KeepRemote, None),
            (Some(local), Some(remote)) => {
                let merged = base
                    .as_deref()
                    .filter(|_| !trash_metadata(path))
                    .and_then(|base| {
                        Some((
                            as_text(path, base)?,
                            as_text(path, local)?,
                            as_text(path, remote)?,
                        ))
                    })
                    .map(|(base, local, remote)| merge(base, local, remote));
                if let Some(MergeResult::Clean(text)) = merged {
                    (Resolution::Merge(text.into_bytes()), None)
                } else if notebook_file(path) {
                    // A copy would show up as an extra, empty notebook; the last device to sync wins.
                    (Resolution::KeepLocal, None)
                } else {
                    (
                        Resolution::KeepLocal,
                        Some(conflict_copy(path, path, remote, self.windows)?),
                    )
                }
            }
            // Preserve edits racing a move or purge without recreating the old trash payload.
            (Some(edited), None) | (None, Some(edited))
                if first_component(path).eq_ignore_ascii_case(".trash") || moved_destination =>
            {
                if remote_bytes.is_none() && remote_was_listed {
                    return Err(Error::Changed(path.into()));
                }
                let destination = movement.map_or(path, |movement| movement.to);
                (
                    Resolution::Delete,
                    Some(conflict_copy(path, destination, edited, self.windows)?),
                )
            }
            // Deletion racing an edit keeps the edited version.
            (Some(local), None) => {
                drop(guard);
                self.write_remote(path, None, Some(local))?;
                let _guard = self.vault.lock()?;
                self.check_local(path, Some(local))?;
                return self.checkpoint(path, Some(local));
            }
            (None, Some(remote)) => {
                self.write_local(&file, Some(remote))?;
                return self.checkpoint(path, Some(remote));
            }
            (None, None) => unreachable!("matching absence handled above"),
        };
        let mut pending = Pending {
            path: path.into(),
            local: local_bytes.map(etag),
            remote: remote_bytes.map(etag),
            resolution,
            copy,
        };
        pending.save(&self.journal)?;
        drop(guard);
        if !self.apply_pending(&mut pending)? {
            return Err(Error::Changed(path.into()));
        }
        Ok(())
    }

    fn apply_pending(&mut self, pending: &mut Pending) -> Result<bool> {
        if self.windows {
            validate_windows_pending(pending)?;
        }
        let path = &pending.path;
        let file = checked(self.vault.root(), path)?;
        while let Some(copy) = &mut pending.copy {
            if path == &copy.path {
                return Err(Error::Invalid(format!(
                    "conflict copy matches source: {path}"
                )));
            }
            if self.stage_copy(copy)? {
                self.report.conflicts.push(PathBuf::from(&copy.path));
                break;
            }
            // A partially published copy can itself be edited before retry.
            let previous = Path::new(&copy.path);
            copy.path = new_copy_path(previous.parent().expect("relative copy path"), previous);
            if self.windows {
                validate_windows_path(&copy.path)?;
            }
            pending.save(&self.journal)?;
        }

        let remote = self.remote_file(path)?;
        let guard = self.vault.lock()?;
        let local = self.read_local(path)?;
        let remote_bytes = remote.as_ref().map(|file| file.bytes.as_slice());
        let output = match &pending.resolution {
            Resolution::Merge(bytes) => Some(bytes.as_slice()),
            Resolution::KeepLocal => local.as_deref(),
            Resolution::KeepRemote => remote_bytes,
            Resolution::Delete => None,
        };
        let local_changed = local.as_deref().map(etag) != pending.local;
        let remote_changed = remote_bytes.map(etag) != pending.remote;
        if (local_changed
            && (matches!(&pending.resolution, Resolution::KeepLocal) || local.as_deref() != output))
            || (remote_changed
                && (matches!(&pending.resolution, Resolution::KeepRemote)
                    || remote_bytes != output))
        {
            // Another edit superseded the saved inputs. Leave the old base for reclassification.
            vault_fs::remove_file(&self.journal)?;
            return Ok(false);
        }
        drop(guard);
        if remote_bytes != output {
            self.write_remote(path, remote.as_ref(), output)?;
        }
        let _guard = self.vault.lock()?;
        self.check_local(path, local.as_deref())?;
        if local.as_deref() != output {
            self.write_local(&file, output)?;
        }
        self.checkpoint(path, output)?;
        if matches!(&pending.resolution, Resolution::Merge(_)) {
            self.report.merged += 1;
        }
        vault_fs::remove_file(&self.journal)?;
        Ok(true)
    }

    fn stage_copy(&mut self, copy: &ConflictCopy) -> Result<bool> {
        let destination = checked(self.vault.root(), &copy.path)?;
        let bytes = copy.bytes.as_slice();
        // Once checkpointed, ordinary reconciliation owns further edits to the copy.
        if read_file(&checked(&self.base, &copy.path)?)?.as_deref() == Some(bytes) {
            return Ok(true);
        }
        let remote = self.remote.get(&copy.path)?;
        let guard = self.vault.lock()?;
        let local = self.read_local_bytes(&copy.path)?;
        if local.as_deref().is_some_and(|local| local != bytes)
            || remote
                .as_ref()
                .is_some_and(|remote| remote.bytes.as_slice() != bytes)
        {
            return Ok(false);
        }
        drop(guard);
        if remote.is_none() {
            self.write_remote(&copy.path, None, Some(bytes))?;
        }
        let _guard = self.vault.lock()?;
        if self.read_local_bytes(&copy.path)? != local {
            return Ok(false);
        }
        if local.is_none() {
            self.write_local(&destination, Some(bytes))?;
        }
        self.checkpoint(&copy.path, Some(bytes))?;
        Ok(true)
    }

    fn move_destination_exists(&self, movement: Option<Move<'_>>) -> Result<bool> {
        let Some(Move { to, .. }) = movement else {
            return Ok(false);
        };
        let remote_exists = self.remote.get(to)?.is_some();
        let _guard = self.vault.lock()?;
        Ok(remote_exists && self.read_local(to)?.is_some())
    }

    /// Whether the remote listing still has the version that produced the base.
    fn listed_unchanged(&self, path: &str, base: &[u8]) -> bool {
        self.cached.get(path).is_some_and(|version| {
            self.listed_tags.get(path) == Some(&version.tag) && version.hash == etag(base)
        })
    }

    fn remote_file(&mut self, path: &str) -> Result<Option<RemoteFile>> {
        // A crash can leave the base and validator cache at different versions.
        let cached = match (self.cached.get(path), self.base_file(path)?) {
            (Some(version), Some(bytes)) if etag(&bytes) == version.hash => Some(RemoteFile {
                bytes,
                etag: Some(version.tag.clone()),
            }),
            _ => None,
        };
        let file = self.remote.get_cached(path, cached)?.map(|mut file| {
            file.bytes = normalize_bytes(path, file.bytes);
            file
        });
        self.cached.remove(path);
        if let Some(file) = &file {
            if let Some(tag) = &file.etag {
                self.cached.insert(
                    path.into(),
                    CachedVersion {
                        tag: tag.clone(),
                        hash: etag(&file.bytes),
                    },
                );
            }
        }
        Ok(file)
    }

    fn read_local_bytes(&self, path: &str) -> Result<Option<Vec<u8>>> {
        read_file(&checked(self.vault.root(), path)?)
    }

    fn read_local(&self, path: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .read_local_bytes(path)?
            .map(|bytes| normalize_bytes(path, bytes)))
    }

    fn check_local(&self, path: &str, expected: Option<&[u8]>) -> Result<()> {
        let current = self.read_local(path)?;
        if current.as_deref() != expected {
            return Err(Error::Changed(path.into()));
        }
        Ok(())
    }

    fn base_file(&self, path: &str) -> Result<Option<Vec<u8>>> {
        Ok(read_file(&checked(&self.base, path)?)?.map(|bytes| normalize_bytes(path, bytes)))
    }

    fn write_remote(
        &mut self,
        path: &str,
        previous: Option<&RemoteFile>,
        bytes: Option<&[u8]>,
    ) -> Result<()> {
        self.listed_tags.remove(path);
        match (previous, bytes) {
            (Some(previous), Some(bytes)) => {
                let tag = self.remote.put(path, bytes, previous.etag.as_deref())?;
                self.uploaded(path, bytes, tag);
            }
            (None, Some(bytes)) => {
                let tag = self.remote.create(path, bytes)?;
                self.uploaded(path, bytes, tag);
            }
            (Some(previous), None) => {
                self.remote.delete(path, previous.etag.as_deref())?;
                self.report.deleted_remote += 1;
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// Remember the uploaded version so the next sync does not download it again.
    fn uploaded(&mut self, path: &str, bytes: &[u8], tag: Option<String>) {
        self.report.uploaded += 1;
        if let Some(tag) = tag {
            let hash = etag(bytes);
            self.cached.insert(path.into(), CachedVersion { tag, hash });
        }
    }

    fn write_local(&mut self, path: &Path, bytes: Option<&[u8]>) -> Result<()> {
        if let Some(bytes) = bytes {
            vault_fs::atomic_write(path, bytes)?;
            self.report.downloaded += 1;
        } else {
            vault_fs::remove_file(path)?;
            self.report.deleted_local += 1;
        }
        Ok(())
    }

    fn checkpoint(&mut self, path: &str, bytes: Option<&[u8]>) -> Result<()> {
        let base = checked(&self.base, path)?;
        if let Some(bytes) = bytes {
            if read_file(&base)?.as_deref() != Some(bytes) {
                vault_fs::atomic_write(&base, bytes)?;
            }
        } else {
            vault_fs::remove_file(&base)?;
            self.cached.remove(path);
        }
        self.checkpoint_index(path, bytes)
    }

    fn checkpoint_index(&self, path: &str, bytes: Option<&[u8]>) -> Result<()> {
        let relative = Path::new(path);
        if !active_note(path) {
            return Ok(());
        }
        let id = note_id(relative);
        let previous = self.index.get(id)?;
        let winner = match self.vault.locate(id) {
            Ok(winner) => winner,
            Err(notepad_vault::Error::Missing(_)) => {
                if previous.is_some() {
                    self.index.remove(id)?;
                }
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        match self.vault.read_path(&winner) {
            Ok(note) => {
                let other_base;
                let winner_base = if winner == relative {
                    bytes
                } else {
                    other_base = self.base_file(&portable_path(&winner))?;
                    other_base.as_deref()
                };
                let state = if winner_base == Some(note.text.as_bytes()) {
                    SyncState::Synced
                } else {
                    SyncState::Modified
                };
                let entry = Entry::from_note(&note, state);
                if previous.as_ref() != Some(&entry) {
                    self.index.upsert(&entry)?;
                }
            }
            Err(notepad_vault::Error::FileIo { source, .. })
                if winner == relative && source.kind() != io::ErrorKind::NotFound =>
            {
                return Err(notepad_vault::Error::FileIo {
                    path: winner,
                    source,
                }
                .into());
            }
            Err(notepad_vault::Error::FileIo { .. } | notepad_vault::Error::FileUtf8 { .. }) => {
                if previous.is_some() {
                    self.index.remove(id)?;
                }
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    fn remove_empty_dirs(&self, old_base: &Listing) -> Result<()> {
        let remote = Listing::remote(self.remote, self.case_insensitive, self.windows)?;
        let local = self.local_listing()?;
        let mut local_dirs = local.dirs;
        let mut remote_dirs = remote.dirs;
        for path in old_base.dirs.iter().rev() {
            if path.eq_ignore_ascii_case(".trash") || path.eq_ignore_ascii_case("assets") {
                continue;
            }
            let prefix = format!("{path}/");
            let local_exists = local_dirs.contains(path);
            let remote_exists = remote_dirs.contains(path);
            if local_exists && !remote_exists && !has_child(&local.files, &local_dirs, &prefix) {
                let _guard = self.vault.lock()?;
                match fs::remove_dir(checked(self.vault.root(), path)?) {
                    Ok(()) => {
                        local_dirs.remove(path);
                    }
                    Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                    Err(error) => return Err(error.into()),
                }
            } else if remote_exists
                && !local_exists
                && !has_child(&remote.files, &remote_dirs, &prefix)
            {
                match self.remote.remove_empty_dir(path) {
                    Ok(()) => {
                        remote_dirs.remove(path);
                    }
                    Err(Error::Io(error)) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                    Err(error) => return Err(error),
                }
            }
            if !local_dirs.contains(path) && !remote_dirs.contains(path) {
                match fs::remove_dir(checked(&self.base, path)?) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(())
    }
}

/// Fold a path by applying single-character uppercasing per character (keeping
/// characters whose uppercase mapping expands to multiple chars, such as `ß` or
/// `ᾀ`) and then lowercasing the result. This preserves lowercase equivalence
/// (e.g. `K` and Kelvin sign `K` -> `k`, `ᾀ` and `ᾈ` -> `ᾀ`) while also
/// colliding characters that share an uppercase mapping (e.g. `σ` and `ς`) and
/// keeping `straße` distinct from `strasse`.
pub(crate) fn case_key(path: &str) -> String {
    path.chars()
        .flat_map(|ch| {
            let mut upper = ch.to_uppercase();
            let folded = match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => ch,
            };
            folded.to_lowercase()
        })
        .collect()
}

fn sync_paths<'a>(
    local: &'a Listing,
    remote: &'a Listing,
    base: &'a Listing,
) -> Result<(BTreeSet<&'a str>, BTreeSet<&'a str>)> {
    let files: BTreeSet<_> = local
        .files
        .union(&remote.files)
        .chain(base.files.iter())
        .map(String::as_str)
        .collect();
    let dirs: BTreeSet<_> = local
        .dirs
        .union(&remote.dirs)
        .chain(base.dirs.iter())
        .map(String::as_str)
        .collect();
    if let Some(path) = files.intersection(&dirs).next() {
        return Err(Error::Invalid(format!(
            "file and directory share a path: {path}"
        )));
    }
    Ok((files, dirs))
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CaseSide {
    Remote,
    Local,
    BaseOnly,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct CaseRename<'a> {
    pub(crate) old: &'a str,
    pub(crate) new: &'a str,
    pub(crate) side: CaseSide,
}

struct CaseGroup<'a> {
    first: &'a str,
    second: Option<&'a str>,
    ambiguous: bool,
    directory: bool,
}

pub(crate) fn plan_case_renames<'a>(
    local: &'a Listing,
    remote: &'a Listing,
    base: &'a Listing,
) -> Result<Vec<CaseRename<'a>>> {
    let (files, dirs) = sync_paths(local, remote, base)?;
    let mut groups = BTreeMap::<_, CaseGroup<'_>>::new();
    let mut collisions = Vec::new();
    for (path, mut directory) in files
        .into_iter()
        .map(|path| (path, false))
        .chain(dirs.into_iter().map(|path| (path, true)))
    {
        let mut prefix = path;
        loop {
            let key = case_key(prefix);
            let group = groups.entry(key.clone()).or_insert(CaseGroup {
                first: prefix,
                second: None,
                ambiguous: false,
                directory,
            });
            group.directory |= directory;
            if group.first != prefix {
                match group.second {
                    Some(second) => group.ambiguous |= second != prefix,
                    None => {
                        group.second = Some(prefix);
                        collisions.push(key);
                    }
                }
            }
            // A remote may omit explicit directory entries.
            let Some((parent, _)) = prefix.rsplit_once('/') else {
                break;
            };
            prefix = parent;
            directory = true;
        }
    }

    let mut renames = Vec::new();
    for key in collisions {
        let group = &groups[&key];
        let first = group.first;
        let second = group.second.expect("case collision has two spellings");
        let collision = || Error::Invalid(format!("paths differ only by case: {first}, {second}"));
        if group.directory || group.ambiguous {
            return Err(collision());
        }
        let (old, new) = match (base.files.contains(first), base.files.contains(second)) {
            (true, false) => (first, second),
            (false, true) => (second, first),
            _ => return Err(collision()),
        };
        let new_name = file_name(Path::new(new));
        if old.rsplit_once('/').map(|(parent, _)| parent)
            != new.rsplit_once('/').map(|(parent, _)| parent)
            || new_name.len() > MAX_CASE_HEX_LEN / 2
            || case_temp_destination(new_name).is_some()
        {
            return Err(collision());
        }
        let presence =
            |listing: &Listing| (listing.files.contains(old), listing.files.contains(new));
        let side = match (presence(local), presence(remote)) {
            ((false, true), (true, false)) => CaseSide::Remote,
            ((true, false), (false, true)) => CaseSide::Local,
            ((false, true), (false, true)) => CaseSide::BaseOnly,
            _ => return Err(collision()),
        };
        renames.push(CaseRename { old, new, side });
    }
    Ok(renames)
}

const CASE_TEMP_PREFIX: &str = ".notepad-case-";
const MAX_CASE_HEX_LEN: usize = 200;

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn case_temp_destination(name: &str) -> Option<String> {
    let (id, hex) = name.strip_prefix(CASE_TEMP_PREFIX)?.split_once('-')?;
    canonical_id(id)?;
    let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
    if hex.is_empty()
        || hex.len() > MAX_CASE_HEX_LEN
        || !remainder.is_empty()
        || !hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|pair| {
            let high = char::from(pair[0]).to_digit(16)?;
            let low = char::from(pair[1]).to_digit(16)?;
            Some((high * 16 + low) as u8)
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

fn validate_windows_pending(pending: &Pending) -> Result<()> {
    validate_windows_path(&pending.path)?;
    if let Some(copy) = &pending.copy {
        validate_windows_path(&copy.path)?;
    }
    Ok(())
}

fn validate_windows_disk(root: &Path) -> Result<()> {
    for (path, is_dir) in vault_fs::walk(root, &[])? {
        let relative = portable_path(&path);
        if reserved(&relative) {
            continue;
        }
        validate_windows_path(&relative)?;
        if !is_dir {
            if let Some(new) = case_temp_destination(file_name(&path)) {
                let parent = portable_path(path.parent().expect("case rename parent"));
                let destination = if parent.is_empty() {
                    new
                } else {
                    format!("{parent}/{new}")
                };
                validate_windows_path(&destination)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn recover_case_temps(root: &Path) -> Result<()> {
    // Local directory remotes can recover a rename while listing their contents.
    if cfg!(target_os = "windows") {
        validate_windows_disk(root)?;
    }
    for (path, is_dir) in vault_fs::walk(root, &[])? {
        if is_dir {
            continue;
        }
        let Some(new) = case_temp_destination(file_name(&path)) else {
            continue;
        };
        if new.contains('/')
            || validate_path(&new).is_err()
            || ignored(&new)
            || case_temp_destination(&new).is_some()
        {
            return Err(Error::Invalid(format!(
                "invalid case rename destination in {}",
                root.join(&path).display()
            )));
        }
        let source = root.join(&path);
        read_file(&source)?.ok_or_else(|| Error::Changed(portable_path(&path)))?;
        rename_case_temp(&source, &root.join(path.with_file_name(new)))?;
    }
    Ok(())
}

pub(crate) fn rename_case_file(
    root: &Path,
    old: &str,
    new: &str,
    check_source: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    if !has_exact_file(root, old)? {
        return Err(Error::Changed(old.into()));
    }
    let source = checked(root, old)?;
    let destination = checked(root, new)?;
    let parent = source.parent().expect("case rename parent");
    let new_name = file_name(&destination);
    if new_name.len() > MAX_CASE_HEX_LEN / 2 || case_temp_destination(new_name).is_some() {
        return Err(Error::Invalid(format!(
            "invalid case rename destination: {new}"
        )));
    }
    if has_case_alias(&destination, Some(file_name(&source)))? {
        return Err(Error::Changed(new.into()));
    }
    check_source(&source)?;
    let mut name = format!("{CASE_TEMP_PREFIX}{}-", NoteId::generate());
    for byte in new_name.bytes() {
        write!(name, "{byte:02x}").expect("writing into a String");
    }
    let temporary = parent.join(name);
    rename_vacant(&source, &temporary)?;
    if let Err(error) = rename_case_temp(&temporary, &destination) {
        let _ = rename_vacant(&temporary, &source);
        return Err(error);
    }
    Ok(())
}

fn has_exact_file(root: &Path, relative: &str) -> Result<bool> {
    validate_path(relative)?;
    let mut parent = root.to_owned();
    let mut names = relative.split('/').peekable();
    let path_error =
        |error: io::Error| io::Error::new(error.kind(), format!("{relative}: {error}"));
    'components: while let Some(name) = names.next() {
        let entries = match fs::read_dir(&parent) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(false);
            }
            result => result.map_err(path_error)?,
        };
        for entry in entries {
            let entry = entry.map_err(path_error)?;
            if entry.file_name().to_str() == Some(name) {
                let kind = entry.file_type().map_err(path_error)?;
                if names.peek().is_none() {
                    return Ok(kind.is_file());
                }
                if !kind.is_dir() {
                    return Ok(false);
                }
                parent.push(name);
                continue 'components;
            }
        }
        return Ok(false);
    }
    Ok(false)
}

fn rename_case_temp(temporary: &Path, destination: &Path) -> Result<()> {
    let occupied = || {
        Error::Invalid(format!(
            "case rename destination is occupied for {}",
            temporary.display()
        ))
    };
    match rename_vacant(temporary, destination) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(occupied()),
        result => Ok(result?),
    }
}

fn has_case_alias(destination: &Path, except: Option<&str>) -> io::Result<bool> {
    let key = case_key(file_name(destination));
    for entry in fs::read_dir(destination.parent().expect("case rename parent"))? {
        if entry?
            .file_name()
            .to_str()
            .is_some_and(|name| Some(name) != except && case_key(name) == key)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn rename_vacant(source: &Path, destination: &Path) -> io::Result<()> {
    if destination.try_exists()? || has_case_alias(destination, None)? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // shortcut: another program could create the destination between the check and the rename; acceptable because the window is tiny and the source is our own temp
    fs::rename(source, destination)
}

fn has_child(files: &BTreeSet<String>, dirs: &BTreeSet<String>, prefix: &str) -> bool {
    files
        .range(prefix.to_owned()..)
        .next()
        .is_some_and(|path| path.starts_with(prefix))
        || dirs
            .range(prefix.to_owned()..)
            .next()
            .is_some_and(|path| path.starts_with(prefix))
}

fn checked(root: &Path, path: &str) -> Result<PathBuf> {
    validate_path(path)?;
    if ignored(path) {
        return Err(Error::Invalid(format!("ignored sync path: {path}")));
    }
    Ok(vault_fs::checked_path(root, Path::new(path))
        .map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))?)
}

fn state_path(vault: &Vault, name: &str) -> Result<PathBuf> {
    Ok(vault_fs::checked_path(
        vault.root(),
        &Path::new(".notepad").join(name),
    )?)
}

fn conflict_copy(
    path: &str,
    destination: &str,
    bytes: &[u8],
    windows: bool,
) -> Result<ConflictCopy> {
    let original = Path::new(path);
    let mut parent = Path::new(destination).parent().expect("relative path");
    if first_component(destination).eq_ignore_ascii_case(".trash") || trash_metadata(path) {
        parent = Path::new("");
    }
    let copy_path = new_copy_path(parent, original);
    let bytes = match as_text(path, bytes) {
        Some(text) if is_markdown(original) && !attachment(path) => {
            conflict_text(text, stem(original), SystemTime::now()).into_bytes()
        }
        _ => bytes.to_vec(),
    };
    validate_path(&copy_path)?;
    if windows {
        validate_windows_path(&copy_path)?;
    }
    Ok(ConflictCopy {
        path: copy_path,
        bytes,
    })
}

fn new_copy_path(parent: &Path, original: &Path) -> String {
    let mut path = parent.join(NoteId::generate().to_string());
    if let Some(extension) = original.extension() {
        path.set_extension(extension);
    }
    portable_path(&path)
}

fn first_component(path: &str) -> &str {
    path.split('/').next().unwrap_or_default()
}

fn trash_metadata(path: &str) -> bool {
    first_component(path).eq_ignore_ascii_case(".trash")
        && (path.ends_with(".meta") || path.ends_with(".purged"))
}

fn active_note(path: &str) -> bool {
    is_markdown(Path::new(path))
        && !["assets", ".trash", ".notebooks"]
            .iter()
            .any(|name| first_component(path).eq_ignore_ascii_case(name))
}

/// A notebook definition: `.notebooks/<ULID>.md` directly in that folder.
fn notebook_file(path: &str) -> bool {
    path.strip_prefix(".notebooks/")
        .and_then(|name| name.strip_suffix(".md"))
        .is_some_and(|id| canonical_id(id).is_some())
}

fn attachment(path: &str) -> bool {
    first_component(path).eq_ignore_ascii_case("assets")
        || path.starts_with(".trash/assets/")
        || path.starts_with(".trash/images/")
}

fn as_text<'a>(path: &str, bytes: &'a [u8]) -> Option<&'a str> {
    let opaque = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            [
                "apng", "avif", "bin", "bmp", "gif", "heic", "heif", "ico", "jpeg", "jpg", "jxl",
                "pdf", "png", "svgz", "tif", "tiff", "webp",
            ]
            .iter()
            .any(|format| ext.eq_ignore_ascii_case(format))
        });
    if opaque {
        return None;
    }
    let text = str::from_utf8(bytes).ok()?;
    (!text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')))
    .then_some(text)
}

fn normalize_bytes(path: &str, bytes: Vec<u8>) -> Vec<u8> {
    match as_text(path, &bytes) {
        Some(text) if text.contains('\r') || text.starts_with('\u{feff}') => {
            normalize(text).into_bytes()
        }
        _ => bytes,
    }
}

fn move_key(path: &str) -> Option<(NoteId, String)> {
    let path = Path::new(path);
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let id = if is_markdown(path) {
        note_id(path)
    } else {
        canonical_id(stem(path))?
    };
    Some((id, extension))
}

fn find_moves<'a>(
    local: &'a Listing,
    remote: &'a Listing,
    base: &'a Listing,
) -> BTreeMap<&'a str, Move<'a>> {
    let mut moves = BTreeMap::new();
    for (moved, stayed, local_moved) in [(local, remote, true), (remote, local, false)] {
        let mut destinations = BTreeMap::new();
        for path in &moved.files {
            if !base.files.contains(path) || stayed.files.contains(path) {
                if let Some(key) = move_key(path) {
                    destinations
                        .entry(key)
                        .and_modify(|destination| *destination = None)
                        .or_insert(Some(path.as_str()));
                }
            }
        }
        for path in base.files.difference(&moved.files) {
            if stayed.files.contains(path) {
                if let Some(to) =
                    move_key(path).and_then(|key| destinations.get(&key).copied().flatten())
                {
                    moves.insert(path.as_str(), Move { to, local_moved });
                }
            }
        }
    }
    moves
}
