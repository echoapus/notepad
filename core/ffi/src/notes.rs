use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use notepad_index::{Entry, Index, SyncState};
use notepad_sync::Scheduler;
use notepad_vault::{canonical_id, note_id, portable_path, Note, NoteId, Notebook, Vault};

use crate::preview::{
    preview_style_css, render_export, render_with_theme, PreviewContent, PreviewStyle,
};
use crate::sync::SyncProgress;
use crate::watch::VaultWatch;
use crate::{count_u32, CoreError};

#[derive(uniffi::Object)]
pub struct NotepadCore {
    state: Mutex<State>,
    pub(crate) sync_note_gate: Arc<Mutex<()>>,
    pub(crate) sync_progress: Arc<Mutex<SyncProgress>>,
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
    pub notebook: String,
    pub path: String,
    pub created: String,
    pub modified_unix: i64,
    pub is_kanban: bool,
    pub daily: String,
    pub is_pinned: bool,
    pub excerpt: String,
}

#[derive(uniffi::Record)]
pub struct SearchHit {
    pub note: NoteSummary,
    pub snippet: String,
}

fn search_snippet(line: &str, position: usize) -> String {
    let start = position.saturating_sub(30);
    line.chars()
        .skip(start)
        .take(80)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(uniffi::Record)]
pub struct NoteDocument {
    pub summary: NoteSummary,
    pub text: String,
}

#[derive(uniffi::Record)]
pub struct NotebookInfo {
    pub id: String,
    pub title: String,
    pub created: String,
    pub note_count: u32,
}

#[derive(uniffi::Record)]
pub struct VaultListing {
    pub notebooks: Vec<NotebookInfo>,
    pub notes: Vec<NoteSummary>,
    pub skipped: Vec<SkippedFile>,
}

#[derive(uniffi::Record)]
pub struct SkippedFile {
    pub path: String,
    pub reason: SkipReason,
}

#[derive(Clone, Copy, uniffi::Enum)]
pub enum SkipReason {
    NotUtf8,
    Unreadable,
    Duplicate,
}

impl From<notepad_vault::SkippedFile> for SkippedFile {
    fn from(file: notepad_vault::SkippedFile) -> Self {
        Self {
            path: portable_path(&file.path),
            reason: match file.reason {
                notepad_vault::SkipReason::NotUtf8 => SkipReason::NotUtf8,
                notepad_vault::SkipReason::Unreadable => SkipReason::Unreadable,
                notepad_vault::SkipReason::Duplicate => SkipReason::Duplicate,
            },
        }
    }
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
    pub original_notebook: String,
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
        let index = Index::open_locked(&vault, &_guard)?;
        let mut state = State { vault, index };
        state.refresh_index()?;
        Ok(Arc::new(Self {
            state: Mutex::new(state),
            sync_note_gate: Arc::new(Mutex::new(())),
            sync_progress: Arc::new(Mutex::new(SyncProgress::Connecting)),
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

    pub fn list_vault(&self, order: TreeOrder) -> Result<VaultListing, CoreError> {
        let mut state = self.lock()?;
        let _guard = state.vault.lock()?;
        let mut skipped = state.refresh_index()?;
        let order = match order {
            TreeOrder::Title => notepad_index::TreeOrder::Title,
            TreeOrder::Created => notepad_index::TreeOrder::Created,
            TreeOrder::Modified => notepad_index::TreeOrder::Modified,
        };
        let entries = state.index.list(order)?;
        let mut counts = BTreeMap::<&str, u32>::new();
        for entry in &entries {
            *counts.entry(&entry.notebook).or_default() += 1;
        }
        let (notebooks, skipped_notebooks) = state.vault.scan_notebooks()?;
        skipped.extend(skipped_notebooks);
        skipped.sort_by(|a, b| a.path.cmp(&b.path));
        let notebooks: Vec<_> = notebooks
            .into_iter()
            .map(|notebook| {
                let count = counts.get(notebook.id.to_string().as_str()).copied();
                notebook_info(notebook, count.unwrap_or(0))
            })
            .collect();
        let known: BTreeSet<_> = notebooks.iter().map(|n| n.id.clone()).collect();
        let notes = entries
            .iter()
            .map(|entry| entry_summary(entry, &known))
            .collect();
        Ok(VaultListing {
            notebooks,
            notes,
            skipped: skipped.into_iter().map(SkippedFile::from).collect(),
        })
    }

    pub fn windows_incompatible_paths(&self) -> Result<Vec<String>, CoreError> {
        let root = self.lock()?.vault.root().to_path_buf();
        Ok(notepad_sync::windows_incompatible_paths(&root)?)
    }

    pub fn create_notebook(&self, title: String) -> Result<NotebookInfo, CoreError> {
        Ok(notebook_info(
            self.lock()?.vault.create_notebook(&title)?,
            0,
        ))
    }

    pub fn rename_notebook(&self, id: String, title: String) -> Result<NotebookInfo, CoreError> {
        let id = parse_id(&id)?;
        let state = self.lock()?;
        let notebook = state.vault.rename_notebook(id, &title)?;
        let count = state.notebook_count(id)?;
        Ok(notebook_info(notebook, count))
    }

    pub fn delete_notebook(&self, id: String, notes: Vec<String>) -> Result<(), CoreError> {
        let id = parse_id(&id)?;
        let confirmed = notes
            .iter()
            .map(|note| parse_id(note))
            .collect::<Result<Vec<_>, _>>()?;
        let mut state = self.lock()?;
        state.vault.delete_notebook(id, &confirmed)?;
        let _guard = state.vault.lock()?;
        state.refresh_index().map(|_| ())
    }

    pub fn merge_notebook(&self, from: String, into: String) -> Result<NotebookInfo, CoreError> {
        let (from, into) = (parse_id(&from)?, parse_id(&into)?);
        let mut state = self.lock()?;
        let notebook = state.vault.merge_notebook(from, into)?;
        let _guard = state.vault.lock()?;
        state.refresh_index()?;
        let count = state.notebook_count(into)?;
        Ok(notebook_info(notebook, count))
    }

    pub fn create_note(&self, title: String, notebook: String) -> Result<NoteSummary, CoreError> {
        self.create_note_with_text(title, notebook, "")
    }

    pub fn read_note(&self, id: String) -> Result<NoteDocument, CoreError> {
        let state = self.lock()?;
        let _guard = state.vault.lock()?;
        let note = state.vault.read_note(parse_id(&id)?)?;
        Ok(NoteDocument {
            summary: note_summary(&state.vault, &note),
            text: note.text,
        })
    }

    pub fn save_note(&self, id: String, text: String) -> Result<NoteSummary, CoreError> {
        let _sync_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let _sync_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = parse_id(&id)?;
        let document = {
            let state = self.lock()?;
            let note = state.vault.save_note_if_unchanged(id, &text, &expected)?;
            state.update_note(id)?;
            NoteDocument {
                summary: note_summary(&state.vault, &note),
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

    pub fn move_note(&self, id: String, notebook: String) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        let notebook = parse_notebook(&notebook)?;
        let state = self.lock()?;
        state.vault.move_note(id, notebook)?;
        state.update_note(id)
    }

    pub fn set_note_pinned(&self, id: String, pinned: bool) -> Result<NoteSummary, CoreError> {
        let id = parse_id(&id)?;
        let state = self.lock()?;
        state.vault.set_note_pinned(id, pinned)?;
        state.update_note(id)
    }

    pub fn delete_note(&self, id: String) -> Result<(), CoreError> {
        let id = parse_id(&id)?;
        let state = self.lock()?;
        state.vault.delete_note(id)?;
        let _guard = state.vault.lock()?;
        state.index.remove(id)?;
        Ok(())
    }

    pub fn render_note_preview(
        &self,
        id: String,
        markdown: String,
        theme_id: String,
    ) -> Result<PreviewContent, CoreError> {
        let id = parse_id(&id)?;
        let (entries, known) = {
            let mut state = self.lock()?;
            let _guard = state.vault.lock()?;
            state.wiki_entries()?
        };
        let source = wiki_source(&entries, id)?;
        let resolve = |title: &str| {
            resolve_wiki_title(&entries, &known, source, title).map(|id| id.to_string())
        };
        Ok(render_with_theme(
            &markdown,
            &theme_id,
            notepad_markdown::RenderOptions {
                wiki_link: Some(&resolve),
                ..Default::default()
            },
        ))
    }

    pub fn backlinks(&self, id: String) -> Result<Vec<NoteSummary>, CoreError> {
        let id = parse_id(&id)?;
        // 編輯時也會呼叫，掃描期間不占用鎖，免得卡住存檔
        let (vault, entries, known) = {
            let mut state = self.lock()?;
            let _guard = state.vault.lock()?;
            let (entries, known) = state.wiki_entries()?;
            (state.vault.clone(), entries, known)
        };
        let target_title = wiki_source(&entries, id)?.title.trim().to_lowercase();
        let mut backlinks = Vec::new();
        // shortcut: scans every note per call, add an index if vaults get large.
        for entry in entries.iter().filter(|entry| entry.id != id) {
            let Ok(note) = vault.read_path(&entry.path) else {
                continue;
            };
            if notepad_markdown::wiki_links(&note.text)
                .iter()
                .any(|title| title.to_lowercase() == target_title)
                && resolve_wiki_title(&entries, &known, entry, &target_title) == Some(id)
            {
                backlinks.push(entry_summary(entry, &known));
            }
        }
        backlinks.sort_by(|left, right| (&left.title, &left.id).cmp(&(&right.title, &right.id)));
        Ok(backlinks)
    }

    pub fn search_notes(&self, query: String, limit: u32) -> Result<Vec<SearchHit>, CoreError> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if terms.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let (vault, entries, known) = {
            let mut state = self.lock()?;
            let _guard = state.vault.lock()?;
            let (entries, known) = state.wiki_entries()?;
            (state.vault.clone(), entries, known)
        };
        let mut hits = Vec::new();
        // shortcut: scans every note per search, add an index if vaults get large
        for entry in entries {
            let Ok(note) = vault.read_path(&entry.path) else {
                continue;
            };
            let body = notepad_markdown::strip_front_matter(&note.text);
            let title = note.title.to_lowercase();
            let body_lower = body.to_lowercase();
            if !terms
                .iter()
                .all(|term| title.contains(term) || body_lower.contains(term))
            {
                continue;
            }
            let title_match = terms.iter().any(|term| title.contains(term));
            // 位置取自小寫化後的文字；少數字元小寫後字數會變，只影響摘要起點
            let position = |text: &str| {
                let lower = text.to_lowercase();
                terms
                    .iter()
                    .filter_map(|term| lower.find(term.as_str()))
                    .min()
                    .map(|byte| lower[..byte].chars().count())
            };
            let matched_line = body
                .lines()
                .find_map(|line| position(line).map(|at| (line, at)));
            let snippet = if let Some((line, at)) = matched_line {
                // 命中的字可能只在網址等被去掉的部分，這時顯示原文
                let plain = notepad_markdown::plain_line(line);
                match position(&plain) {
                    Some(at) => search_snippet(&plain, at),
                    None => search_snippet(line, at),
                }
            } else {
                body.lines()
                    .find(|line| !line.trim().is_empty())
                    .map(|line| search_snippet(&notepad_markdown::plain_line(line), 0))
                    .unwrap_or_default()
            };
            hits.push((
                title_match,
                SearchHit {
                    note: entry_summary(&entry, &known),
                    snippet,
                },
            ));
        }
        hits.sort_by(|(left_title, left), (right_title, right)| {
            right_title
                .cmp(left_title)
                .then_with(|| right.note.modified_unix.cmp(&left.note.modified_unix))
                .then_with(|| left.note.id.cmp(&right.note.id))
        });
        Ok(hits
            .into_iter()
            .take(limit as usize)
            .map(|(_, hit)| hit)
            .collect())
    }

    pub fn resolve_wiki_link(
        &self,
        from_id: String,
        title: String,
    ) -> Result<Option<String>, CoreError> {
        let id = parse_id(&from_id)?;
        let mut state = self.lock()?;
        let _guard = state.vault.lock()?;
        let (entries, known) = state.wiki_entries()?;
        let source = wiki_source(&entries, id)?;
        Ok(resolve_wiki_title(&entries, &known, source, &title).map(|id| id.to_string()))
    }

    pub fn export_html(&self, id: String, theme_id: String) -> Result<String, CoreError> {
        self.export_html_styled(id, theme_id, "")
    }

    pub fn export_html_with_style(
        &self,
        id: String,
        theme_id: String,
        style: PreviewStyle,
    ) -> Result<String, CoreError> {
        self.export_html_styled(id, theme_id, &preview_style_css(style))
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

    pub fn add_asset_named(
        &self,
        note_id: String,
        bytes: Vec<u8>,
        ext: String,
        preferred_base: Option<String>,
    ) -> Result<String, CoreError> {
        Ok(self.lock()?.vault.add_asset_named(
            parse_id(&note_id)?,
            &bytes,
            &ext,
            preferred_base.as_deref(),
        )?)
    }

    pub fn add_asset_from_path(&self, note_id: String, path: String) -> Result<String, CoreError> {
        let source = Path::new(&path);
        let ext = source
            .extension()
            .and_then(|ext| ext.to_str())
            .ok_or_else(|| CoreError::InvalidInput {
                message: format!("Could not determine image file extension: {path}"),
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

    /// 把整個 Vault（不含 `.notepad/`）存成 ZIP，回傳檔案數；壓縮期間可繼續編輯與存檔
    pub fn backup(&self, destination: String, utc_offset_seconds: i32) -> Result<u32, CoreError> {
        let vault = self.vault()?;
        let snapshot = {
            // 同步中可能筆記已下載、圖片還沒下載，等它結束再讀
            let _sync_gate = self
                .sync_note_gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            vault.backup_snapshot()?
        };
        let count = vault.write_backup(&snapshot, Path::new(&destination), utc_offset_seconds)?;
        Ok(count_u32(count))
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
                original_notebook: known_notebook(&state.vault, &note.notebook),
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

    pub fn purge_trashed_note(&self, id: String) -> Result<(), CoreError> {
        let id = parse_id(&id)?;
        self.lock()?.vault.purge_note(id)?;
        Ok(())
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
        let known = state.notebook_ids()?;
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
                    copy: entry_summary(copy, &known),
                    original: original.map(|entry| entry_summary(entry, &known)),
                })
            })
            .collect())
    }
}

impl NotepadCore {
    fn export_html_styled(
        &self,
        id: String,
        theme_id: String,
        style_css: &str,
    ) -> Result<String, CoreError> {
        let id = parse_id(&id)?;
        let mut state = self.lock()?;
        let _guard = state.vault.lock()?;
        let (entries, known) = state.wiki_entries()?;
        let source = wiki_source(&entries, id)?;
        let note = state.vault.read_path(&source.path)?;
        let resolve = |title: &str| {
            resolve_wiki_title(&entries, &known, source, title).map(|id| id.to_string())
        };
        Ok(render_export(
            &note,
            &theme_id,
            state.vault.root(),
            &resolve,
            style_css,
        ))
    }

    pub(crate) fn create_note_with_text(
        &self,
        title: String,
        notebook: String,
        text: &str,
    ) -> Result<NoteSummary, CoreError> {
        validate_title(&title)?;
        let notebook = parse_notebook(&notebook)?;
        let state = self.lock()?;
        let guard = state.vault.lock()?;
        let id = state
            .vault
            .create_note_with_text_locked(&title, notebook, text, &guard)?;
        state.update_note_locked(id, &guard)
    }

    pub(crate) fn open_or_create_daily_note(
        &self,
        date: &str,
        notebook: &str,
        template: &str,
    ) -> Result<NoteSummary, CoreError> {
        let mut state = self.lock()?;
        let guard = state.vault.lock()?;
        state.refresh_index()?;
        if let Some(entry) = state
            .index
            .list(notepad_index::TreeOrder::Created)?
            .into_iter()
            .find(|entry| entry.daily == date)
        {
            let known = state.notebook_ids()?;
            return Ok(entry_summary(&entry, &known));
        }
        let notebook = parse_notebook(notebook)?;
        let id = state
            .vault
            .create_note_with_text_locked(date, notebook, template, &guard)?;
        state.update_note_locked(id, &guard)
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
    fn refresh_index(&mut self) -> Result<Vec<notepad_vault::SkippedFile>, CoreError> {
        Ok(self
            .index
            .sync_with_vault(&self.vault, |current, previous| {
                previous
                    .filter(|entry| entry.content_hash == current.content_hash)
                    .map_or(SyncState::Modified, |entry| entry.sync_state)
            })?)
    }

    fn wiki_entries(&mut self) -> Result<(Vec<Entry>, BTreeSet<String>), CoreError> {
        self.refresh_index()?;
        Ok((self.index.entries()?, self.notebook_ids()?))
    }

    fn update_note(&self, id: NoteId) -> Result<NoteSummary, CoreError> {
        let guard = self.vault.lock()?;
        self.update_note_locked(id, &guard)
    }

    fn update_note_locked(
        &self,
        id: NoteId,
        _lock: &std::fs::File,
    ) -> Result<NoteSummary, CoreError> {
        let note = self.vault.read_note(id)?;
        let entry = Entry::from_note(&note, SyncState::Modified);
        self.index.upsert(&entry)?;
        let notebook = known_notebook(&self.vault, &entry.notebook);
        Ok(summary_from_entry(&entry, notebook))
    }

    fn notebook_ids(&self) -> Result<BTreeSet<String>, CoreError> {
        Ok(self
            .vault
            .scan_notebooks()?
            .0
            .into_iter()
            .map(|notebook| notebook.id.to_string())
            .collect())
    }

    fn notebook_count(&self, id: NoteId) -> Result<u32, CoreError> {
        let id = id.to_string();
        let count = self
            .index
            .entries()?
            .iter()
            .filter(|e| e.notebook == id)
            .count();
        Ok(count_u32(count))
    }
}

fn notebook_info(notebook: Notebook, note_count: u32) -> NotebookInfo {
    NotebookInfo {
        id: notebook.id.to_string(),
        title: notebook.title,
        created: notebook.created,
        note_count,
    }
}

fn parse_notebook(id: &str) -> Result<Option<NoteId>, CoreError> {
    if id.is_empty() {
        return Ok(None);
    }
    canonical_id(id)
        .map(Some)
        .ok_or_else(|| CoreError::InvalidInput {
            message: format!("Invalid notebook ID: {id}"),
        })
}

/// Notes pointing at a missing notebook are shown as 未分類 ("").
fn known_notebook(vault: &Vault, raw: &str) -> String {
    canonical_id(raw)
        .filter(|id| vault.read_notebook(*id).is_ok())
        .map_or_else(String::new, |_| raw.to_owned())
}

fn parse_id(id: &str) -> Result<NoteId, CoreError> {
    canonical_id(id).ok_or_else(|| CoreError::InvalidInput {
        message: format!("Invalid note ID: {id}"),
    })
}

fn validate_title(title: &str) -> Result<(), CoreError> {
    if title.trim().is_empty() || title.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput {
            message: "Note title cannot be empty or contain control characters.".into(),
        });
    }
    Ok(())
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

fn note_summary(vault: &Vault, note: &Note) -> NoteSummary {
    let is_kanban = notepad_kanban::is_board(&note.text);
    NoteSummary {
        id: note.id.to_string(),
        title: note.title.clone(),
        notebook: known_notebook(vault, &note.notebook),
        path: portable_path(&note.path),
        created: note.created.clone(),
        modified_unix: unix_seconds(note.modified),
        is_kanban,
        daily: notepad_todo::daily_date(&note.text).unwrap_or_default(),
        is_pinned: note.is_pinned,
        excerpt: if is_kanban {
            String::new()
        } else {
            note.body_excerpt()
        },
    }
}

fn entry_summary(entry: &Entry, known: &BTreeSet<String>) -> NoteSummary {
    let notebook = if known.contains(&entry.notebook) {
        entry.notebook.clone()
    } else {
        String::new()
    };
    summary_from_entry(entry, notebook)
}

fn summary_from_entry(entry: &Entry, notebook: String) -> NoteSummary {
    NoteSummary {
        id: entry.id.to_string(),
        title: entry.title.clone(),
        notebook,
        path: portable_path(&entry.path),
        created: entry.created.clone(),
        modified_unix: entry.modified.div_euclid(1_000),
        is_kanban: entry.is_kanban,
        daily: entry.daily.clone(),
        is_pinned: entry.is_pinned,
        excerpt: entry.excerpt.clone(),
    }
}

fn wiki_source(entries: &[Entry], id: NoteId) -> Result<&Entry, CoreError> {
    entries
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| notepad_vault::Error::Missing(id).into())
}

fn resolve_wiki_title(
    entries: &[Entry],
    known: &BTreeSet<String>,
    source: &Entry,
    title: &str,
) -> Option<NoteId> {
    let title = title.trim().to_lowercase();
    if title.is_empty() {
        return None;
    }
    let source_notebook = known.get(&source.notebook);
    entries
        .iter()
        .filter(|entry| entry.title.trim().to_lowercase() == title)
        .min_by_key(|entry| {
            let other_notebook = known.get(&entry.notebook) != source_notebook;
            let created = entry.created_at();
            (other_notebook, created.is_none(), created, entry.id)
        })
        .map(|entry| entry.id)
}

fn is_conflict_date(date: &[u8]) -> bool {
    date.len() == 10
        && date.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn conflict_original_title(title: &str) -> Option<&str> {
    let prefix = title.strip_suffix(')')?;
    let date_start = prefix.len().checked_sub(10)?;
    let date = prefix.as_bytes().get(date_start..)?;
    if !is_conflict_date(date) {
        return None;
    }
    let before_marker = prefix.get(..date_start)?.strip_suffix("(conflict ")?;
    Some(before_marker.strip_suffix(' ').unwrap_or(before_marker))
}
