//! Disposable SQLite index for the local vault.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notepad_vault::{canonical_id, portable_path, Note, NoteId, Vault};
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
        let path = notepad_vault::fs::checked_path(vault.root(), Path::new(INDEX_PATH))?;
        let mut connection = Connection::open(path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i32 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            SCHEMA_VERSION => {}
            3..=5 => Self::migrate_in_place(&transaction, vault, version)?,
            0..=2 => {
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

    fn migrate_in_place(
        transaction: &rusqlite::Transaction<'_>,
        vault: &Vault,
        version: i32,
    ) -> Result<()> {
        // Migrate in place so existing rows preserve their sync_state.
        if version == 3 {
            transaction.execute_batch(
                "ALTER TABLE notes ADD COLUMN is_todo INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE notes ADD COLUMN daily TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if version < 5 {
            transaction.execute_batch(
                "ALTER TABLE notes ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        transaction
            .execute_batch("ALTER TABLE notes ADD COLUMN excerpt TEXT NOT NULL DEFAULT '';")?;
        let existing: Vec<(String, String)> = {
            let mut statement = transaction.prepare("SELECT id, path FROM notes")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !existing.is_empty() {
            let active_paths: BTreeMap<String, PathBuf> = vault
                .note_files()?
                .into_iter()
                .map(|(path, _)| (portable_path(&path), path))
                .collect();
            for (id, rel_path) in existing {
                let Some(path) = active_paths.get(&rel_path) else {
                    transaction.execute("DELETE FROM notes WHERE id=?1", [id])?;
                    continue;
                };
                match vault.read_path(path) {
                    Ok(note) => {
                        let excerpt = if notepad_kanban::is_board(&note.text) {
                            String::new()
                        } else {
                            note.body_excerpt()
                        };
                        if version < 5 {
                            let is_todo = notepad_todo::is_todo_list(&note.text);
                            let daily = notepad_todo::daily_date(&note.text).unwrap_or_default();
                            transaction.execute(
                                "UPDATE notes SET is_todo=?1, daily=?2, is_pinned=?3, excerpt=?4 WHERE id=?5",
                                params![is_todo, daily, note.is_pinned, excerpt, id],
                            )?;
                        } else {
                            transaction.execute(
                                "UPDATE notes SET excerpt=?1 WHERE id=?2",
                                params![excerpt, id],
                            )?;
                        }
                    }
                    Err(notepad_vault::Error::Io(e))
                        if e.kind() == std::io::ErrorKind::NotFound =>
                    {
                        transaction.execute("DELETE FROM notes WHERE id=?1", [id])?;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(())
    }

    pub fn rebuild(&mut self, vault: &Vault) -> Result<()> {
        self.rebuild_from_vault(vault)
    }

    /// Reconstruct the cache from active notes with unknown sync state.
    pub fn rebuild_from_vault(&mut self, vault: &Vault) -> Result<()> {
        self.refresh(vault, |_| SyncState::Unknown)
    }

    pub fn refresh(&mut self, vault: &Vault, state: impl Fn(&Note) -> SyncState) -> Result<()> {
        let transaction = self.0.transaction()?;
        transaction.execute("DELETE FROM notes", [])?;
        let mut ids = BTreeSet::new();
        for (path, _) in vault.note_files()? {
            let note = vault.read_path(&path)?;
            if !ids.insert(note.id) {
                return Err(notepad_vault::Error::Exists(path).into());
            }
            Self::write(&transaction, &Entry::from_note(&note, state(&note)))?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Update the cache while reusing entries whose path and modification time match.
    /// For files read, `state` receives the new entry and any previous entry at that path.
    pub fn sync_with_vault(
        &mut self,
        vault: &Vault,
        state: impl Fn(&Entry, Option<&Entry>) -> SyncState,
    ) -> Result<()> {
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut remaining: BTreeMap<_, _> = Self::read_entries(&transaction)?
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect();
        let mut ids = BTreeSet::new();
        for (path, modified) in vault.note_files()? {
            let previous = remaining.remove(&path);
            // shortcut: same-mtime edits go unseen until mtime changes, track file change times if needed.
            if let Some(entry) = previous
                .as_ref()
                .filter(|entry| entry.modified == modified_millis(modified))
            {
                if !ids.insert(entry.id) {
                    return Err(notepad_vault::Error::Exists(path).into());
                }
                continue;
            }
            let note = vault.read_path(&path)?;
            if !ids.insert(note.id) {
                return Err(notepad_vault::Error::Exists(path).into());
            }
            let mut entry = Entry::from_note(&note, SyncState::Unknown);
            entry.sync_state = state(&entry, previous.as_ref());
            // Another note's stale row may still hold this path (paths are unique).
            transaction.execute(
                "DELETE FROM notes WHERE path=?1 AND id<>?2",
                [portable_path(&path), note.id.to_string()],
            )?;
            Self::write(&transaction, &entry)?;
        }
        // A moved note may still have the same ID after its path has been updated.
        for path in remaining.keys() {
            transaction.execute("DELETE FROM notes WHERE path=?1", [portable_path(path)])?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn replace_notes(
        &mut self,
        notes: &[Note],
        state: impl Fn(&Note) -> SyncState,
    ) -> Result<()> {
        let transaction = self.0.transaction()?;
        transaction.execute("DELETE FROM notes", [])?;
        for note in notes {
            Self::write(&transaction, &Entry::from_note(note, state(note)))?;
        }
        transaction.commit()?;
        Ok(())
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
    fn incremental_refresh_rejects_duplicate_ids_and_rolls_back() -> Result<()> {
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
        assert!(matches!(
            index.sync_with_vault(&vault, |_, _| SyncState::Modified),
            Err(Error::Vault(notepad_vault::Error::Exists(path))) if path == duplicate
        ));
        assert_eq!(index.entries()?, vec![initial]);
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
    fn migrates_version_four_schema_and_lists_pinned_notes_first() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let plain = vault.create_note("A", None)?;
        let pinned = vault.create_note_with_text("B", None, "# B\n\n**Pinned text**\n")?;
        vault.set_note_pinned(pinned, true)?;
        let index = Index::open(&vault)?;
        for id in [plain, pinned] {
            index.upsert(&Entry::from_note(&vault.read_note(id)?, SyncState::Synced))?;
        }
        index.0.execute_batch(
            "ALTER TABLE notes DROP COLUMN excerpt;
             ALTER TABLE notes DROP COLUMN is_pinned;
             PRAGMA user_version = 4;",
        )?;
        drop(index);

        let index = Index::open(&vault)?;
        let entry = index.get(pinned)?.expect("migrated pinned note");
        assert!(entry.is_pinned);
        assert_eq!(entry.excerpt, "Pinned text");
        assert_eq!(entry.sync_state, SyncState::Synced);
        assert!(!index.get(plain)?.expect("migrated note").is_pinned);
        for order in [TreeOrder::Title, TreeOrder::Created, TreeOrder::Modified] {
            assert_eq!(index.list(order)?[0].id, pinned);
        }
        Ok(())
    }

    #[test]
    fn migrates_version_five_schema_preserving_indexed_metadata() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let id = vault.create_note_with_text("Notes", None, "> Indexed body\n")?;
        vault.set_note_pinned(id, true)?;
        let note = vault.read_note(id)?;
        let entry = Entry::from_note(&note, SyncState::Modified);
        let index = Index::open(&vault)?;
        index.upsert(&entry)?;
        index.0.execute_batch(
            "ALTER TABLE notes DROP COLUMN excerpt;
             PRAGMA user_version = 5;",
        )?;
        drop(index);

        let index = Index::open(&vault)?;
        let version: i32 = index
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, SCHEMA_VERSION);
        let migrated = index.get(id)?.expect("migrated note");
        assert_eq!(migrated.excerpt, "Indexed body");
        assert_eq!(migrated, entry);
        Ok(())
    }

    #[test]
    fn migrates_version_three_schema_in_place_preserving_sync_state() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let todo_id = vault.create_note_with_text("待辦", None, notepad_todo::TEMPLATE)?;
        let daily_id = vault.create_note_with_text(
            "2026-12-13",
            None,
            "---\ndaily: 2026-12-13 # 日記\n---\n日記內容\n",
        )?;
        let bad_daily_id =
            vault.create_note_with_text("無效日期", None, "---\ndaily: 2026-02-30\n---\n")?;

        let connection = Connection::open(vault.root().join(INDEX_PATH))?;
        connection.execute_batch(
            "CREATE TABLE notes (
                id TEXT NOT NULL PRIMARY KEY, path TEXT UNIQUE NOT NULL, title TEXT NOT NULL,
                created TEXT NOT NULL, modified INTEGER NOT NULL, content_hash TEXT NOT NULL,
                sync_state TEXT NOT NULL, is_kanban INTEGER NOT NULL, notebook TEXT NOT NULL
            );
            PRAGMA user_version = 3;",
        )?;
        for (id, sync_state) in [
            (todo_id, SyncState::Synced),
            (daily_id, SyncState::Synced),
            (bad_daily_id, SyncState::Modified),
        ] {
            let note = vault.read_note(id)?;
            let entry = Entry::from_note(&note, sync_state);
            connection.execute(
                "INSERT INTO notes (
                     id, path, title, created, modified, content_hash,
                     sync_state, is_kanban, notebook
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
                ],
            )?;
        }
        let stale_id = NoteId::generate();
        let dir_stale_id = NoteId::generate();
        let dir_stale_path = format!("{dir_stale_id}.md");
        fs::create_dir(vault.root().join(&dir_stale_path))?;
        for (id, path, title) in [
            (stale_id, format!("{stale_id}.md"), "已刪除"),
            (dir_stale_id, dir_stale_path, "改為資料夾"),
        ] {
            connection.execute(
                "INSERT INTO notes (
                     id, path, title, created, modified, content_hash,
                     sync_state, is_kanban, notebook
                 ) VALUES (
                     ?1, ?2, ?3, '2026-12-01T00:00:00Z', 0, '0000000000000000',
                     'synced', 0, ''
                 )",
                params![id.to_string(), path, title],
            )?;
        }
        drop(connection);

        let mut index = Index::open(&vault)?;
        let version: i32 = index
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, SCHEMA_VERSION);

        let todo = index.get(todo_id)?.expect("migrated todo");
        assert!(todo.is_todo);
        assert!(todo.daily.is_empty());
        assert_eq!(todo.sync_state, SyncState::Synced);

        let daily = index.get(daily_id)?.expect("migrated daily");
        assert!(!daily.is_todo);
        assert_eq!(daily.daily, "2026-12-13");
        assert_eq!(daily.excerpt, "日記內容");
        assert_eq!(daily.sync_state, SyncState::Synced);

        let bad_daily = index.get(bad_daily_id)?.expect("migrated bad daily");
        assert!(!bad_daily.is_todo);
        assert!(bad_daily.daily.is_empty());
        assert_eq!(bad_daily.sync_state, SyncState::Modified);

        assert!(index.get(stale_id)?.is_none());
        assert!(index.get(dir_stale_id)?.is_none());

        index.sync_with_vault(&vault, |_, _| SyncState::Modified)?;
        assert_eq!(index.get(todo_id)?.unwrap().sync_state, SyncState::Synced);
        assert_eq!(index.get(daily_id)?.unwrap().sync_state, SyncState::Synced);
        assert_eq!(
            index.get(bad_daily_id)?.unwrap().sync_state,
            SyncState::Modified
        );
        assert!(index.get(stale_id)?.is_none());
        assert!(index.get(dir_stale_id)?.is_none());
        Ok(())
    }
}
