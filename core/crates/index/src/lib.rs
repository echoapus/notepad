//! Disposable SQLite index for the local vault.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notepad_vault::{
    canonical_id, note_id, portable_path, Note, NoteId, SkipReason, SkippedFile, Vault,
};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const INDEX_PATH: &str = ".notepad/index.sqlite";
const SCHEMA_VERSION: i32 = 6;
const ENTRY_COLUMNS: &str =
    "id, path, title, created, modified, content_hash, sync_state, is_kanban, notebook, is_todo, daily, is_pinned, excerpt";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Vault(#[from] notepad_vault::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("unsupported index schema version: {0}")]
    UnsupportedSchema(i32),
}

pub type Result<T> = std::result::Result<T, Error>;

fn modified_millis(time: SystemTime) -> i64 {
    OffsetDateTime::from(time)
        .unix_timestamp_nanos()
        .div_euclid(1_000_000) as i64
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncState {
    Unknown,
    Synced,
    Modified,
}

impl SyncState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Synced => "synced",
            Self::Modified => "modified",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub id: NoteId,
    pub path: PathBuf,
    pub title: String,
    pub created: String,
    /// Modification time in Unix milliseconds.
    pub modified: i64,
    pub content_hash: String,
    pub sync_state: SyncState,
    pub is_kanban: bool,
    /// Raw `notebook` front matter value; empty when absent.
    pub notebook: String,
    pub is_todo: bool,
    /// Valid `daily` front matter date (YYYY-MM-DD); empty when absent.
    pub daily: String,
    pub is_pinned: bool,
    pub excerpt: String,
}

impl Entry {
    pub fn created_at(&self) -> Option<OffsetDateTime> {
        OffsetDateTime::parse(&self.created, &Rfc3339).ok()
    }

    pub fn from_note(note: &Note, sync_state: SyncState) -> Self {
        // The hash is advisory. Sync compares the actual normalized bytes.
        let hash = note.text.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        let is_kanban = notepad_kanban::is_board(&note.text);
        Self {
            id: note.id,
            path: note.path.clone(),
            title: note.title.clone(),
            created: note.created.clone(),
            modified: modified_millis(note.modified),
            content_hash: format!("{hash:016x}"),
            sync_state,
            is_kanban,
            notebook: note.notebook.clone(),
            is_todo: notepad_todo::is_todo_list(&note.text),
            daily: notepad_todo::daily_date(&note.text).unwrap_or_default(),
            is_pinned: note.is_pinned,
            excerpt: if is_kanban {
                String::new()
            } else {
                note.body_excerpt()
            },
        }
    }

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let id: String = row.get(0)?;
        let path: String = row.get(1)?;
        let state: String = row.get(6)?;
        Ok(Self {
            id: canonical_id(&id).ok_or(rusqlite::Error::InvalidQuery)?,
            path: PathBuf::from(path),
            title: row.get(2)?,
            created: row.get(3)?,
            modified: row.get(4)?,
            content_hash: row.get(5)?,
            sync_state: match state.as_str() {
                "synced" => SyncState::Synced,
                "modified" => SyncState::Modified,
                _ => SyncState::Unknown,
            },
            is_kanban: row.get(7)?,
            notebook: row.get(8)?,
            is_todo: row.get(9)?,
            daily: row.get(10)?,
            is_pinned: row.get(11)?,
            excerpt: row.get(12)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TreeOrder {
    Title,
    Created,
    Modified,
}

pub struct Index(Connection);

impl Index {
    pub fn open(vault: &Vault) -> Result<Self> {
        let guard = vault.lock()?;
        Self::open_locked(vault, &guard)
    }

    pub fn open_locked(vault: &Vault, _guard: &std::fs::File) -> Result<Self> {
        match Self::open_database(vault) {
            Err(Error::Sql(rusqlite::Error::SqliteFailure(error, _)))
                if matches!(
                    error.code,
                    rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
                ) =>
            {
                for suffix in ["-wal", "-shm", "-journal", ""] {
                    let relative = format!("{INDEX_PATH}{suffix}");
                    let path = notepad_vault::fs::checked_path(vault.root(), Path::new(&relative))?;
                    notepad_vault::fs::remove_file(&path)?;
                }
                let mut index = Self::open_database(vault)?;
                index.rebuild_from_vault(vault)?;
                Ok(index)
            }
            result => result,
        }
    }

    fn open_database(vault: &Vault) -> Result<Self> {
        let path = notepad_vault::fs::checked_path(vault.root(), Path::new(INDEX_PATH))?;
        let mut connection = Connection::open(path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i32 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::UnsupportedSchema(version));
        }
        let check: String =
            transaction.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        if check != "ok" {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                Some(check),
            )
            .into());
        }
        match version {
            SCHEMA_VERSION => {}
            ..SCHEMA_VERSION => {
                // Older caches are reconstructed from the vault.
                transaction.execute_batch(
                    "DROP TABLE IF EXISTS notes;
                     CREATE TABLE notes (
                         id TEXT NOT NULL PRIMARY KEY,
                         path TEXT UNIQUE NOT NULL,
                         title TEXT NOT NULL,
                         created TEXT NOT NULL,
                         modified INTEGER NOT NULL,
                         content_hash TEXT NOT NULL,
                         sync_state TEXT NOT NULL,
                         is_kanban INTEGER NOT NULL,
                         notebook TEXT NOT NULL,
                         is_todo INTEGER NOT NULL,
                         daily TEXT NOT NULL,
                         is_pinned INTEGER NOT NULL,
                         excerpt TEXT NOT NULL
                     );",
                )?;
                transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            version => return Err(Error::UnsupportedSchema(version)),
        }
        transaction.commit()?;
        Ok(Self(connection))
    }

    /// Reconstruct the cache from active notes with unknown sync state.
    pub fn rebuild_from_vault(&mut self, vault: &Vault) -> Result<Vec<SkippedFile>> {
        self.refresh(vault, |_| SyncState::Unknown)
    }

    pub fn refresh(
        &mut self,
        vault: &Vault,
        state: impl Fn(&Note) -> SyncState,
    ) -> Result<Vec<SkippedFile>> {
        self.update_from_vault(vault, false, |note, _| Entry::from_note(note, state(note)))
    }

    /// Update the cache while reusing entries whose path and modification time match.
    /// For files read, `state` receives the new entry and any previous entry at that path.
    pub fn sync_with_vault(
        &mut self,
        vault: &Vault,
        state: impl Fn(&Entry, Option<&Entry>) -> SyncState,
    ) -> Result<Vec<SkippedFile>> {
        self.update_from_vault(vault, true, |note, previous| {
            let mut entry = Entry::from_note(note, SyncState::Unknown);
            entry.sync_state = state(&entry, previous);
            entry
        })
    }

    fn update_from_vault(
        &mut self,
        vault: &Vault,
        reuse: bool,
        entry_for: impl Fn(&Note, Option<&Entry>) -> Entry,
    ) -> Result<Vec<SkippedFile>> {
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !reuse {
            transaction.execute("DELETE FROM notes", [])?;
        }
        let mut remaining: BTreeMap<_, _> = Self::read_entries(&transaction)?
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect();
        let mut ids = BTreeSet::new();
        let mut skipped = Vec::new();
        for path in vault.note_paths()? {
            let id = note_id(&path);
            let previous = remaining.get(&path);
            // shortcut: same-mtime edits go unseen until mtime changes, track file change times if needed.
            if !ids.contains(&id)
                && previous.is_some_and(|entry| {
                    std::fs::metadata(vault.root().join(&path))
                        .and_then(|metadata| metadata.modified())
                        .is_ok_and(|modified| entry.modified == modified_millis(modified))
                })
            {
                ids.insert(id);
                remaining.remove(&path);
                continue;
            }
            let result = vault.read_path(&path);
            if matches!(&result, Err(notepad_vault::Error::FileIo { source, .. }) if source.kind() == io::ErrorKind::NotFound)
            {
                continue;
            }
            let reason = if !ids.insert(id) {
                SkipReason::Duplicate
            } else {
                match result {
                    Ok(note) => {
                        let entry = entry_for(&note, previous);
                        // Another note's stale row may still hold this path (paths are unique).
                        transaction.execute(
                            "DELETE FROM notes WHERE path=?1 AND id<>?2",
                            [portable_path(&path), id.to_string()],
                        )?;
                        Self::write(&transaction, &entry)?;
                        remaining.remove(&path);
                        continue;
                    }
                    Err(notepad_vault::Error::FileIo { .. }) => SkipReason::Unreadable,
                    Err(notepad_vault::Error::FileUtf8 { .. }) => SkipReason::NotUtf8,
                    Err(error) => return Err(error.into()),
                }
            };
            skipped.push(SkippedFile { path, reason });
        }
        // A moved note may still have the same ID after its path has been updated.
        for path in remaining.keys() {
            transaction.execute("DELETE FROM notes WHERE path=?1", [portable_path(path)])?;
        }
        transaction.commit()?;
        Ok(skipped)
    }

    pub fn upsert(&self, entry: &Entry) -> Result<()> {
        Ok(Self::write(&self.0, entry)?)
    }

    fn write(connection: &Connection, entry: &Entry) -> rusqlite::Result<()> {
        connection.execute(
            "INSERT INTO notes (id,path,title,created,modified,content_hash,sync_state,is_kanban,notebook,is_todo,daily,is_pinned,excerpt)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
            ON CONFLICT(id) DO UPDATE SET path=excluded.path,title=excluded.title,created=excluded.created,
            modified=excluded.modified,content_hash=excluded.content_hash,
            sync_state=excluded.sync_state,is_kanban=excluded.is_kanban,notebook=excluded.notebook,
            is_todo=excluded.is_todo,daily=excluded.daily,is_pinned=excluded.is_pinned,
            excerpt=excluded.excerpt",
            params![
                entry.id.to_string(),
                portable_path(&entry.path),
                entry.title,
                entry.created,
                entry.modified,
                entry.content_hash,
                entry.sync_state.as_str(),
                entry.is_kanban,
                entry.notebook,
                entry.is_todo,
                entry.daily,
                entry.is_pinned,
                entry.excerpt,
            ],
        )?;
        Ok(())
    }

    pub fn remove(&self, id: NoteId) -> Result<()> {
        self.0
            .execute("DELETE FROM notes WHERE id=?1", [id.to_string()])?;
        Ok(())
    }

    pub fn get(&self, id: NoteId) -> Result<Option<Entry>> {
        let sql = format!("SELECT {ENTRY_COLUMNS} FROM notes WHERE id=?1");
        Ok(self
            .0
            .query_row(&sql, [id.to_string()], Entry::from_row)
            .optional()?)
    }

    /// Update the sync state of an indexed note. A missing note is left absent.
    pub fn mark_sync_state(&self, id: NoteId, state: SyncState) -> Result<()> {
        self.0.execute(
            "UPDATE notes SET sync_state=?1 WHERE id=?2",
            params![state.as_str(), id.to_string()],
        )?;
        Ok(())
    }

    pub fn entries(&self) -> Result<Vec<Entry>> {
        Self::read_entries(&self.0)
    }

    fn read_entries(connection: &Connection) -> Result<Vec<Entry>> {
        let sql = format!("SELECT {ENTRY_COLUMNS} FROM notes ORDER BY path");
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map([], Entry::from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// List notes, pinned notes first. Modification times sort newest first, then by title.
    /// Other orders are ascending. Remaining ties are broken by path.
    /// Invalid creation timestamps sort before valid ones.
    pub fn list(&self, order: TreeOrder) -> Result<Vec<Entry>> {
        let mut entries = self.entries()?;
        match order {
            TreeOrder::Title => entries.sort_by(|left, right| left.title.cmp(&right.title)),
            TreeOrder::Created => entries.sort_by_cached_key(Entry::created_at),
            TreeOrder::Modified => entries.sort_by(|left, right| {
                right
                    .modified
                    .cmp(&left.modified)
                    .then_with(|| left.title.cmp(&right.title))
            }),
        }
        entries.sort_by_key(|entry| !entry.is_pinned);
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn incremental_refresh_skips_duplicate_ids() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let duplicate_folder = PathBuf::from("a");
        fs::create_dir(vault.root().join(&duplicate_folder))?;
        let id = vault.create_note("初稿", None)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        let initial = index.get(id)?.expect("rebuilt note");

        let duplicate = duplicate_folder.join(format!("{id}.md"));
        fs::write(vault.root().join(&duplicate), "# 修訂\n")?;
        assert_eq!(
            index.sync_with_vault(&vault, |_, _| SyncState::Modified)?,
            vec![SkippedFile {
                path: duplicate,
                reason: notepad_vault::SkipReason::Duplicate,
            }]
        );
        assert_eq!(index.entries()?, vec![initial]);
        Ok(())
    }

    #[test]
    fn equal_depth_duplicates_use_path_order_even_if_winner_is_bad() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let id = NoteId::generate();
        for folder in ["b", "a"] {
            fs::create_dir(vault.root().join(folder))?;
            fs::write(vault.root().join(folder).join(format!("{id}.md")), folder)?;
        }
        let winner = PathBuf::from(format!("a/{id}.md"));
        let mut index = Index::open(&vault)?;
        assert_eq!(index.rebuild_from_vault(&vault)?.len(), 1);
        assert_eq!(index.get(id)?.unwrap().path, winner);
        assert_eq!(vault.read_note(id)?.path, winner);

        let modified = fs::metadata(vault.root().join(&winner))?.modified()?;
        fs::write(vault.root().join(&winner), [0xff])?;
        fs::File::options()
            .write(true)
            .open(vault.root().join(&winner))?
            .set_modified(modified + Duration::from_secs(2))?;
        let skipped = index.sync_with_vault(&vault, |_, _| SyncState::Modified)?;
        let duplicate = PathBuf::from("b").join(format!("{id}.md"));
        assert_eq!(
            skipped,
            vec![
                SkippedFile {
                    path: winner.clone(),
                    reason: SkipReason::NotUtf8,
                },
                SkippedFile {
                    path: duplicate.clone(),
                    reason: SkipReason::Duplicate,
                },
            ]
        );
        assert!(index.get(id)?.is_none());
        assert!(vault.save_note(id, "changed").is_err());
        assert_eq!(fs::read(vault.root().join(winner))?, [0xff]);
        assert_eq!(fs::read(vault.root().join(duplicate))?, b"b");
        Ok(())
    }

    #[test]
    fn rebuild_and_update() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let notebook = vault.create_notebook("專案")?;
        let id = vault.create_note("初稿", Some(notebook.id))?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        let initial = index.get(id)?.expect("rebuilt note");
        assert_eq!(initial.notebook, notebook.id.to_string());
        assert_eq!(initial.title, "初稿");
        assert_eq!(initial.sync_state, SyncState::Unknown);

        vault.rename_note(id, "修訂 📝")?;
        let mut note = vault.read_note(id)?;
        note.modified = UNIX_EPOCH + Duration::from_millis(1234);
        let mut entry = Entry::from_note(&note, SyncState::Modified);
        assert_eq!(entry.modified, 1234);
        assert_ne!(entry.content_hash, initial.content_hash);
        index.upsert(&entry)?;
        assert_eq!(index.get(id)?, Some(entry.clone()));

        index.mark_sync_state(id, SyncState::Synced)?;
        entry.sync_state = SyncState::Synced;
        assert_eq!(index.get(id)?, Some(entry));
        index.remove(id)?;
        index.mark_sync_state(id, SyncState::Modified)?;
        assert_eq!(index.get(id)?, None);
        assert!(index.entries()?.is_empty());
        Ok(())
    }

    #[test]
    fn list_sorts_titles_and_creation_instants() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let folder = PathBuf::new();
        fs::write(
            vault.root().join(&folder).join("first.md"),
            "---\ntitle: Beta\ncreated: 2026-12-02T01:00:00+08:00\n---\n",
        )?;
        fs::write(
            vault.root().join(&folder).join("second.md"),
            "---\ntitle: Alpha\ncreated: 2026-12-01T18:00:00Z\n---\n",
        )?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;

        let notes = index.list(TreeOrder::Title)?;
        assert_eq!(notes[0].title, "Alpha");
        assert_eq!(notes[1].title, "Beta");
        let notes = index.list(TreeOrder::Created)?;
        assert_eq!(notes[0].title, "Beta");
        assert_eq!(notes[1].title, "Alpha");
        Ok(())
    }

    #[test]
    fn list_sorts_by_newest_modification_then_title() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let folder = PathBuf::new();
        for (name, title, seconds) in [
            ("first.md", "Zeta", 200),
            ("second.md", "Alpha", 100),
            ("third.md", "Beta", 200),
        ] {
            let path = vault.root().join(&folder).join(name);
            fs::write(&path, format!("---\ntitle: {title}\n---\n"))?;
            fs::File::options()
                .write(true)
                .open(path)?
                .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))?;
        }
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;

        let titles: Vec<_> = index
            .list(TreeOrder::Modified)?
            .into_iter()
            .map(|note| note.title)
            .collect();
        assert_eq!(titles, ["Beta", "Zeta", "Alpha"]);
        Ok(())
    }

    #[test]
    fn deleted_database_can_be_rebuilt_from_active_notes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let keep = vault.create_note("保留", None)?;
        let trash = vault.create_note("丟棄", None)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        assert_eq!(index.entries()?.len(), 2);
        vault.delete_note(trash)?;
        index.rebuild_from_vault(&vault)?;
        assert_eq!(index.get(trash)?, None);
        let entries = index.entries()?;
        drop(index);

        fs::remove_file(vault.root().join(INDEX_PATH))?;
        let mut index = Index::open(&vault)?;
        assert!(index.entries()?.is_empty());
        index.rebuild_from_vault(&vault)?;
        assert_eq!(index.entries()?, entries);
        assert_eq!(entries[0].id, keep);
        Ok(())
    }

    #[test]
    fn corrupt_header_and_page_are_rebuilt() -> Result<()> {
        use std::io::{Seek, SeekFrom, Write};

        for corrupt_header in [true, false] {
            let directory = tempfile::tempdir()?;
            let vault = Vault::open(directory.path())?;
            let id = vault.create_note("Keep", None)?;
            let mut index = Index::open(&vault)?;
            index.rebuild_from_vault(&vault)?;
            let page_size = index
                .0
                .pragma_query_value(None, "page_size", |row| row.get::<_, u32>(0))?;
            let root_page = index.0.query_row(
                "SELECT rootpage FROM sqlite_schema WHERE name='notes'",
                [],
                |row| row.get::<_, u32>(0),
            )?;
            assert!(root_page > 1);
            drop(index);

            let mut file = fs::OpenOptions::new()
                .write(true)
                .open(vault.root().join(INDEX_PATH))?;
            let offset = if corrupt_header {
                0
            } else {
                u64::from(root_page - 1) * u64::from(page_size)
            };
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(&[0; 16])?;
            drop(file);
            let base = vault.root().join(".notepad/base");
            fs::create_dir_all(&base)?;
            fs::write(base.join("keep"), b"base")?;
            let index = Index::open(&vault)?;
            assert_eq!(index.get(id)?.unwrap().title, "Keep");
            assert_eq!(fs::read(base.join("keep"))?, b"base");
        }
        Ok(())
    }

    #[test]
    fn replaces_unversioned_schema_and_rejects_unknown_version() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let connection = Connection::open(vault.root().join(INDEX_PATH))?;
        connection.execute_batch("CREATE TABLE notes (id TEXT PRIMARY KEY, modified TEXT)")?;
        drop(connection);

        let mut index = Index::open(&vault)?;
        vault.create_note("筆記", None)?;
        index.rebuild_from_vault(&vault)?;
        let version: i32 = index
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        let sql = "SELECT typeof(modified) FROM notes";
        let modified_type: String = index.0.query_row(sql, [], |row| row.get(0))?;
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(modified_type, "integer");

        let newer = SCHEMA_VERSION + 1;
        index.0.pragma_update(None, "user_version", newer)?;
        drop(index);
        assert!(matches!(
            Index::open(&vault),
            Err(Error::UnsupportedSchema(version)) if version == newer
        ));
        Ok(())
    }

    #[test]
    fn replaces_version_one_schema_and_rebuilds_board_marker() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let connection = Connection::open(vault.root().join(INDEX_PATH))?;
        connection.execute_batch(
            "CREATE TABLE notes (
                id TEXT NOT NULL PRIMARY KEY, path TEXT UNIQUE NOT NULL, title TEXT NOT NULL,
                created TEXT NOT NULL, modified INTEGER NOT NULL, content_hash TEXT NOT NULL,
                sync_state TEXT NOT NULL
            );
            PRAGMA user_version = 1;",
        )?;
        drop(connection);

        let id = vault.create_note_with_text("看板", None, notepad_kanban::TEMPLATE)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        assert!(index.get(id)?.expect("rebuilt board").is_kanban);
        Ok(())
    }

    #[test]
    fn lists_pinned_notes_first() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        vault.create_note("A", None)?;
        let pinned = vault.create_note("B", None)?;
        vault.set_note_pinned(pinned, true)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        for order in [TreeOrder::Title, TreeOrder::Created, TreeOrder::Modified] {
            assert_eq!(index.list(order)?[0].id, pinned);
        }
        Ok(())
    }
}
