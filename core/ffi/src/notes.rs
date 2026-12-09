use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use notepad_index::{Entry, Index, SyncState};
use notepad_sync::Scheduler;
use notepad_vault::{canonical_id, note_id, portable_path, Note, NoteId, Vault};

use crate::watch::VaultWatch;
use crate::{count_u32, CoreError};

#[derive(uniffi::Object)]
pub struct NotepadCore {
    state: Mutex<State>,
    pub(crate) scheduler: Mutex<Option<Scheduler>>,
    pub(crate) watcher: Mutex<Option<VaultWatch>>,
}

struct State {
    vault: Vault,
    index: Index,
}

#[derive(uniffi::Record)]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub path: String,
    pub created: String,
    pub modified_unix: i64,
    pub is_kanban: bool,
}

#[derive(uniffi::Record)]
pub struct NoteDocument {
    pub summary: NoteSummary,
    pub text: String,
}

#[derive(uniffi::Record)]
pub struct FolderNode {
    pub name: String,
    pub path: String,
    pub folders: Vec<FolderNode>,
    pub notes: Vec<NoteSummary>,
}

#[derive(uniffi::Enum)]
pub enum TreeOrder {
    Title,
    Created,
    Modified,
}

#[derive(uniffi::Record)]
pub struct TrashEntry {
    pub id: String,
    pub title: String,
    pub original_folder: String,
    pub deleted_unix: i64,
}

#[derive(uniffi::Record)]
pub struct ConflictInfo {
    pub copy: NoteSummary,
    pub original: Option<NoteSummary>,
}

#[uniffi::export]
impl NotepadCore {
    #[uniffi::constructor]
    pub fn open(vault_path: String) -> Result<Arc<Self>, CoreError> {
        let vault = Vault::open(vault_path)?;
        let _guard = vault.lock()?;
        let index = Index::open(&vault)?;
        let mut state = State { vault, index };
        state.refresh_index()?;
        Ok(Arc::new(Self {
            state: Mutex::new(state),
            scheduler: Mutex::new(None),
            watcher: Mutex::new(None),
        }))
    }

    pub fn vault_path(&self) -> String {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .vault
            .root()
            .to_string_lossy()
            .into_owned()
    }

    pub fn tree(&self, order: TreeOrder) -> Result<FolderNode, CoreError> {
        let mut state = self.lock()?;
        let _guard = state.vault.lock()?;
        state.refresh_index()?;
        let order = match order {
            TreeOrder::Title => notepad_index::TreeOrder::Title,
            TreeOrder::Created => notepad_index::TreeOrder::Created,
            TreeOrder::Modified => notepad_index::TreeOrder::Modified,
        };
        let mut tree = state.index.list_tree(order)?;
        // SQLite stores notes, so include any directories with no indexed notes.
        for (path, is_dir) in notepad_vault::fs::walk(state.vault.root(), &["assets", ".trash"])? {
            if is_dir {
                let mut folder = &mut tree;
                for component in path.components() {
                    folder = folder
                        .folders
                        .entry(component.as_os_str().to_string_lossy().into_owned())
                        .or_default();
                }
            }
        }
        Ok(folder_node(tree, String::new(), Path::new("")))
    }

    pub fn create_note(&self, title: String, folder: String) -> Result<NoteSummary, CoreError> {
        self.create_note_with_text(title, folder, "")
    }

    pub fn read_note(&self, id: String) -> Result<NoteDocument, CoreError> {
        let state = self.lock()?;
        let _guard = state.vault.lock()?;
        let note = state.vault.read_note(parse_id(&id)?)?;
        Ok(NoteDocument {
            summary: note_summary(&note),
            text: note.text,
        })
    }

    pub fn save_note(&self, id: String, text: String) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        let summary = {
            let state = self.lock()?;
            state.vault.save_note(id, &text)?;
            state.update_note(id)
        };
        self.notify_edited();
        summary
    }

    pub fn save_note_if_unchanged(
        &self,
        id: String,
        text: String,
        expected: String,
    ) -> Result<NoteDocument, CoreError> {
        let id = parse_id(&id)?;
        let document = {
            let state = self.lock()?;
            let note = state.vault.save_note_if_unchanged(id, &text, &expected)?;
            state.update_note(id)?;
            NoteDocument {
                summary: note_summary(&note),
                text: note.text,
            }
        };
        self.notify_edited();
        Ok(document)
    }

    pub fn rename_note(&self, id: String, title: String) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        validate_title(&title)?;
        let state = self.lock()?;
        state.vault.rename_note(id, &title)?;
        state.update_note(id)
    }

    pub fn move_note(&self, id: String, folder: String) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        let mut state = self.lock()?;
        let path = state.vault.move_note(id, folder)?;
        let moved_id = note_id(&path);
        if moved_id != id {
            let _guard = state.vault.lock()?;
            state.refresh_index()?;
            return Ok(note_summary(&state.vault.read_note(moved_id)?));
        }
        state.update_note(id)
    }

    pub fn delete_note(&self, id: String) -> Result<(), CoreError> {
        let id = parse_id(&id)?;
        let state = self.lock()?;
        state.vault.delete_note(id)?;
        let _guard = state.vault.lock()?;
        match state.vault.read_note(id) {
            Ok(note) => state
                .index
                .upsert(&Entry::from_note(&note, SyncState::Modified))?,
            Err(notepad_vault::Error::Missing(_)) => state.index.remove(id)?,
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    pub fn create_folder(&self, parent: String, name: String) -> Result<String, CoreError> {
        let path = self.lock()?.vault.create_folder(parent, &name)?;
        Ok(portable_path(&path))
    }

    pub fn rename_folder(&self, path: String, new_name: String) -> Result<String, CoreError> {
        let mut state = self.lock()?;
        let path = state.vault.rename_folder(path, &new_name)?;
        let _guard = state.vault.lock()?;
        state.refresh_index()?;
        Ok(portable_path(&path))
    }

    pub fn delete_folder(&self, path: String) -> Result<(), CoreError> {
        Ok(self.lock()?.vault.delete_folder(path)?)
    }

    pub fn move_folder(&self, path: String, new_parent: String) -> Result<String, CoreError> {
        let mut state = self.lock()?;
        let path = state.vault.move_folder(path, new_parent)?;
        let _guard = state.vault.lock()?;
        state.refresh_index()?;
        Ok(portable_path(&path))
    }

    pub fn add_asset(
        &self,
        note_id: String,
        bytes: Vec<u8>,
        ext: String,
    ) -> Result<String, CoreError> {
        Ok(self
            .lock()?
            .vault
            .add_asset(parse_id(&note_id)?, &bytes, &ext)?)
    }

    pub fn add_asset_from_path(&self, note_id: String, path: String) -> Result<String, CoreError> {
        let source = Path::new(&path);
        let ext = source
            .extension()
            .and_then(|ext| ext.to_str())
            .ok_or_else(|| CoreError::InvalidInput {
                message: format!("找不到圖片的副檔名：{path}"),
            })?;
        Ok(self
            .lock()?
            .vault
            .add_asset_from_path(parse_id(&note_id)?, source, ext)?)
    }

    pub fn unused_images(&self) -> Result<Vec<String>, CoreError> {
        let state = self.lock()?;
        let _guard = state.vault.lock()?;
        Ok(state
            .vault
            .unused_images()?
            .iter()
            .map(|path| portable_path(path))
            .collect())
    }

    pub fn trash_unused_images(&self, paths: Vec<String>) -> Result<(), CoreError> {
        let selected: Vec<_> = paths.into_iter().map(PathBuf::from).collect();
        Ok(self.lock()?.vault.trash_unused_images(&selected)?)
    }

    pub fn list_trash(&self) -> Result<Vec<TrashEntry>, CoreError> {
        let state = self.lock()?;
        let mut entries = Vec::new();
        for item in state
            .vault
            .list_trash()?
            .into_iter()
            .filter(|item| !item.is_image)
        {
            let note = state
                .vault
                .read_path(Path::new(&format!(".trash/{}.md", item.id)))?;
            let (title, _) = notepad_vault::note_text(
                &note.text,
                notepad_vault::stem(&item.original_path),
                &note.created,
                &note.title,
            );
            entries.push(TrashEntry {
                id: item.id.to_string(),
                title,
                original_folder: parent_folder(&item.original_path),
                deleted_unix: unix_seconds(item.deleted_at),
            });
        }
        Ok(entries)
    }

    pub fn restore_note(&self, id: String) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        let state = self.lock()?;
        if !state
            .vault
            .list_trash()?
            .iter()
            .any(|item| !item.is_image && item.id == id)
        {
            return Err(notepad_vault::Error::Missing(id).into());
        }
        let path = state.vault.restore(id)?;
        state.update_note(note_id(&path))
    }

    pub fn empty_trash(&self) -> Result<u32, CoreError> {
        Ok(count_u32(self.lock()?.vault.empty_trash()?))
    }

    pub fn purge_trash(&self) -> Result<u32, CoreError> {
        let count = self.lock()?.vault.purge_trash(SystemTime::now())?;
        Ok(count_u32(count))
    }

    pub fn conflicts(&self) -> Result<Vec<ConflictInfo>, CoreError> {
        let mut state = self.lock()?;
        let _guard = state.vault.lock()?;
        state.refresh_index()?;
        let entries = state.index.entries()?;
        let mut by_title = BTreeMap::<&str, Vec<&Entry>>::new();
        for entry in &entries {
            by_title.entry(&entry.title).or_default().push(entry);
        }
        Ok(entries
            .iter()
            .filter_map(|copy| {
                let title = conflict_original_title(&copy.title)?;
                let original = by_title.get(title).and_then(|entries| {
                    let mut same_folder = entries
                        .iter()
                        .copied()
                        .filter(|entry| entry.path.parent() == copy.path.parent());
                    match (same_folder.next(), same_folder.next(), entries.as_slice()) {
                        (Some(entry), None, _) => Some(entry),
                        (None, None, [entry]) => Some(*entry),
                        _ => None,
                    }
                });
                Some(ConflictInfo {
                    copy: entry_summary(copy),
                    original: original.map(entry_summary),
                })
            })
            .collect())
    }
}

impl NotepadCore {
    pub(crate) fn create_note_with_text(
        &self,
        title: String,
        folder: String,
        text: &str,
    ) -> Result<NoteSummary, CoreError> {
        validate_title(&title)?;
        let state = self.lock()?;
        let id = state.vault.create_note_with_text(&title, folder, text)?;
        state.update_note(id)
    }

    pub(crate) fn vault(&self) -> Result<Vault, CoreError> {
        Ok(self.lock()?.vault.clone())
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, CoreError> {
        self.state.lock().map_err(|error| CoreError::Io {
            message: error.to_string(),
        })
    }
}

impl State {
    // Callers hold the vault lock so other processes cannot change the snapshot during refresh.
    fn refresh_index(&mut self) -> Result<(), CoreError> {
        self.index
            .sync_with_vault(&self.vault, |current, previous| {
                previous
                    .filter(|entry| entry.content_hash == current.content_hash)
                    .map_or(SyncState::Modified, |entry| entry.sync_state)
            })?;
        Ok(())
    }

    fn update_note(&self, id: NoteId) -> Result<NoteSummary, CoreError> {
        let _guard = self.vault.lock()?;
        let note = self.vault.read_note(id)?;
        self.index
            .upsert(&Entry::from_note(&note, SyncState::Modified))?;
        Ok(note_summary(&note))
    }
}

fn parse_id(id: &str) -> Result<NoteId, CoreError> {
    canonical_id(id).ok_or_else(|| CoreError::InvalidInput {
        message: format!("無效的筆記 ID：{id}"),
    })
}

fn validate_title(title: &str) -> Result<(), CoreError> {
    if title.trim().is_empty() || title.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput {
            message: "筆記標題必須包含文字，且不能含控制字元".into(),
        });
    }
    Ok(())
}

fn parent_folder(path: &Path) -> String {
    path.parent().map_or_else(String::new, portable_path)
}

pub(crate) fn unix_seconds(time: SystemTime) -> i64 {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i128::from(elapsed.as_secs()),
        Err(error) => {
            let elapsed = error.duration();
            -i128::from(elapsed.as_secs()) - (elapsed.subsec_nanos() != 0) as i128
        }
    };
    seconds.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

fn note_summary(note: &Note) -> NoteSummary {
    NoteSummary {
        id: note.id.to_string(),
        title: note.title.clone(),
        folder: parent_folder(&note.path),
        path: portable_path(&note.path),
        created: note.created.clone(),
        modified_unix: unix_seconds(note.modified),
        is_kanban: notepad_kanban::is_board(&note.text),
    }
}

fn entry_summary(entry: &Entry) -> NoteSummary {
    NoteSummary {
        id: entry.id.to_string(),
        title: entry.title.clone(),
        folder: parent_folder(&entry.path),
        path: portable_path(&entry.path),
        created: entry.created.clone(),
        modified_unix: entry.modified.div_euclid(1_000),
        is_kanban: entry.is_kanban,
    }
}

fn folder_node(tree: notepad_index::Tree, name: String, path: &Path) -> FolderNode {
    FolderNode {
        name,
        path: portable_path(path),
        folders: tree
            .folders
            .into_iter()
            .map(|(name, child)| {
                let path = path.join(&name);
                folder_node(child, name, &path)
            })
            .collect(),
        notes: tree.notes.iter().map(entry_summary).collect(),
    }
}

fn conflict_original_title(title: &str) -> Option<&str> {
    title.rmatch_indices("(衝突 ").find_map(|(start, marker)| {
        let suffix = &title.as_bytes()[start + marker.len()..];
        let date = suffix.get(..10)?;
        (suffix.get(10) == Some(&b')')
            && date.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            }))
        .then(|| title[..start].strip_suffix(' ').unwrap_or(&title[..start]))
    })
}
