//! Disposable SQLite index for the local vault.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notepad_vault::{canonical_id, portable_path, Note, NoteId, Vault};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const INDEX_PATH: &str = ".notepad/index.sqlite";
const SCHEMA_VERSION: i32 = 2;
const ENTRY_COLUMNS: &str =
    "id, path, title, created, modified, content_hash, sync_state, is_kanban";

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
}

impl Entry {
    pub fn from_note(note: &Note, sync_state: SyncState) -> Self {
        // The hash is advisory. Sync compares the actual normalized bytes.
        let hash = note.text.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        Self {
            id: note.id,
            path: note.path.clone(),
            title: note.title.clone(),
            created: note.created.clone(),
            modified: modified_millis(note.modified),
            content_hash: format!("{hash:016x}"),
            sync_state,
            is_kanban: notepad_kanban::is_board(&note.text),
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
        })
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Tree {
    pub folders: BTreeMap<String, Tree>,
    pub notes: Vec<Entry>,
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
            0 | 1 => {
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
                         is_kanban INTEGER NOT NULL
                     );",
                )?;
                transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            version => return Err(Error::UnsupportedSchema(version)),
        }
        transaction.commit()?;
        Ok(Self(connection))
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
            "INSERT INTO notes (id,path,title,created,modified,content_hash,sync_state,is_kanban)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
            ON CONFLICT(id) DO UPDATE SET path=excluded.path,title=excluded.title,created=excluded.created,
            modified=excluded.modified,content_hash=excluded.content_hash,
            sync_state=excluded.sync_state,is_kanban=excluded.is_kanban",
            params![
                entry.id.to_string(),
                portable_path(&entry.path),
                entry.title,
                entry.created,
                entry.modified,
                entry.content_hash,
                entry.sync_state.as_str(),
                entry.is_kanban,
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

    pub fn tree(&self) -> Result<Tree> {
        self.list_tree(TreeOrder::Title)
    }

    /// List notes within each folder. Modification times sort newest first, then by title.
    /// Other orders are ascending. Remaining ties are broken by path.
    /// Invalid creation timestamps sort before valid ones.
    pub fn list_tree(&self, order: TreeOrder) -> Result<Tree> {
        let mut entries = self.entries()?;
        match order {
            TreeOrder::Title => entries.sort_by(|left, right| left.title.cmp(&right.title)),
            TreeOrder::Created => {
                entries.sort_by_cached_key(|entry| {
                    OffsetDateTime::parse(&entry.created, &Rfc3339).ok()
                });
            }
            TreeOrder::Modified => entries.sort_by(|left, right| {
                right
                    .modified
                    .cmp(&left.modified)
                    .then_with(|| left.title.cmp(&right.title))
            }),
        }
        let mut root = Tree::default();
        for entry in entries {
            let mut parent = &mut root;
            if let Some(path) = entry.path.parent() {
                for component in path {
                    parent = parent
                        .folders
                        .entry(component.to_string_lossy().into_owned())
                        .or_default();
                }
            }
            parent.notes.push(entry);
        }
        Ok(root)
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
        let duplicate_folder = vault.create_folder("", "a")?;
        let original_folder = vault.create_folder("", "z")?;
        let id = vault.create_note("初稿", original_folder)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        let initial = index.get(id)?.expect("rebuilt note");

        let duplicate = duplicate_folder.join(format!("{id}.md"));
        fs::write(vault.root().join(duplicate), "# 修訂\n")?;
        assert!(matches!(
            index.sync_with_vault(&vault, |_, _| SyncState::Modified),
            Err(Error::Vault(notepad_vault::Error::Exists(path))) if path == initial.path
        ));
        assert_eq!(index.entries()?, vec![initial]);
        Ok(())
    }

    #[test]
    fn rebuild_and_update() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let folder = vault.create_folder("", "專案")?;
        let id = vault.create_note("初稿", &folder)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        let initial = index.get(id)?.expect("rebuilt note");
        assert_eq!(initial.path.parent(), Some(folder.as_path()));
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
    fn tree_sorts_titles_and_creation_instants_within_folders() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let folder = vault.create_folder("", "專案")?;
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

        let by_title = index.list_tree(TreeOrder::Title)?;
        let notes = &by_title.folders["專案"].notes;
        assert_eq!(notes[0].title, "Alpha");
        assert_eq!(notes[1].title, "Beta");
        let by_created = index.list_tree(TreeOrder::Created)?;
        let notes = &by_created.folders["專案"].notes;
        assert_eq!(notes[0].title, "Beta");
        assert_eq!(notes[1].title, "Alpha");
        Ok(())
    }

    #[test]
    fn tree_sorts_by_newest_modification_then_title() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let folder = vault.create_folder("", "專案")?;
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

        let tree = index.list_tree(TreeOrder::Modified)?;
        let titles: Vec<_> = tree.folders["專案"]
            .notes
            .iter()
            .map(|note| note.title.as_str())
            .collect();
        assert_eq!(titles, ["Beta", "Zeta", "Alpha"]);
        Ok(())
    }

    #[test]
    fn deleted_database_can_be_rebuilt_from_active_notes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let vault = Vault::open(directory.path())?;
        let keep = vault.create_note("保留", "")?;
        let trash = vault.create_note("丟棄", "")?;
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
        vault.create_note("筆記", "")?;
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

        let id = vault.create_note_with_text("看板", "", notepad_kanban::TEMPLATE)?;
        let mut index = Index::open(&vault)?;
        index.rebuild_from_vault(&vault)?;
        assert!(index.get(id)?.expect("rebuilt board").is_kanban);
        Ok(())
    }
}
