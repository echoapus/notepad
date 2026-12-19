//! App-level notebooks: `.notebooks/<ULID>.md` files referenced by a note's `notebook` field.

use std::collections::BTreeSet;
use std::fs as disk;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::front_matter::{replace_notebook, FrontMatter};
use crate::{canonical_id, fs, hashed_id, is_markdown, normalize, portable_path, stem, timestamp};
use crate::{Error, NoteId, Result, Vault};

pub(crate) const NOTEBOOKS: &str = ".notebooks";
const MIGRATED: &str = ".notepad/notebooks-migrated";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notebook {
    pub id: NoteId,
    pub title: String,
    pub created: String,
}

fn notebook_path(id: NoteId) -> PathBuf {
    Path::new(NOTEBOOKS).join(format!("{id}.md"))
}

fn same_name(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Notebook name for a legacy folder path such as `工作/會議`.
fn folder_name(folder: &Path) -> String {
    let name = portable_path(folder).trim().to_owned();
    if name.is_empty() {
        // Legacy migration fallback hashed into the persisted notebook ID; do not translate.
        "未命名".into()
    } else {
        name
    }
}

/// A notebook definition is front matter with an empty body; anything else is a note.
fn definition(text: &str) -> bool {
    let parsed = FrontMatter::parse(text);
    parsed.body.len() < text.len() && parsed.body.trim().is_empty()
}

impl Vault {
    /// All notebooks sorted by title, then ID.
    pub fn list_notebooks(&self) -> Result<Vec<Notebook>> {
        let directory = self.path(Path::new(NOTEBOOKS))?;
        if !directory.try_exists()? {
            return Ok(Vec::new());
        }
        let mut notebooks = Vec::new();
        for entry in disk::read_dir(directory)? {
            let name = entry?.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".md"))
                .and_then(canonical_id)
            else {
                continue;
            };
            if let Some(notebook) = self.read_definition(id)? {
                notebooks.push(notebook);
            }
        }
        notebooks.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
        Ok(notebooks)
    }

    fn read_definition(&self, id: NoteId) -> Result<Option<Notebook>> {
        let Some(bytes) = fs::read_optional(&self.path(&notebook_path(id))?)? else {
            return Ok(None);
        };
        let text = normalize(&String::from_utf8(bytes)?);
        if !definition(&text) {
            return Ok(None);
        }
        let parsed = FrontMatter::parse(&text);
        Ok(Some(Notebook {
            id,
            title: parsed.title.unwrap_or_else(|| id.to_string()),
            created: parsed.created.unwrap_or_default(),
        }))
    }

    pub fn read_notebook(&self, id: NoteId) -> Result<Notebook> {
        self.read_definition(id)?.ok_or(Error::Missing(id))
    }

    fn checked_name(&self, title: &str, except: Option<NoteId>) -> Result<String> {
        let title = title.trim();
        if title.is_empty() || title.chars().any(char::is_control) {
            return Err(Error::InvalidName(title.to_owned()));
        }
        if self
            .list_notebooks()?
            .iter()
            .any(|notebook| Some(notebook.id) != except && same_name(&notebook.title, title))
        {
            return Err(Error::InvalidName(title.to_owned()));
        }
        Ok(title.to_owned())
    }

    fn write_notebook(&self, id: NoteId, title: &str, created: &str) -> Result<()> {
        disk::create_dir_all(self.path(Path::new(NOTEBOOKS))?)?;
        let path = self.path(&notebook_path(id))?;
        let previous = match fs::read_optional(&path)? {
            Some(bytes) => normalize(&String::from_utf8(bytes)?),
            None => String::new(),
        };
        let text = FrontMatter::parse(&previous).serialize(title, created);
        Ok(fs::atomic_write(&path, text.as_bytes())?)
    }

    pub fn create_notebook(&self, title: &str) -> Result<Notebook> {
        let _guard = self.lock()?;
        let title = self.checked_name(title, None)?;
        let now = SystemTime::now();
        let id = NoteId::from_datetime(now);
        let created = timestamp(now);
        self.write_notebook(id, &title, &created)?;
        Ok(Notebook { id, title, created })
    }

    pub fn rename_notebook(&self, id: NoteId, title: &str) -> Result<Notebook> {
        let _guard = self.lock()?;
        let notebook = self.read_notebook(id)?;
        let title = self.checked_name(title, Some(id))?;
        self.write_notebook(id, &title, &notebook.created)?;
        Ok(Notebook { title, ..notebook })
    }

    /// Trash the notebook's notes and delete it, all under one lock. `confirmed` lists the
    /// notes the user agreed to trash; a note outside that list (for example one synced in
    /// meanwhile) aborts the whole operation before anything changes.
    pub fn delete_notebook(&self, id: NoteId, confirmed: &[NoteId]) -> Result<()> {
        let _guard = self.lock()?;
        self.read_notebook(id)?;
        let id_text = id.to_string();
        let members: Vec<_> = self
            .list_notes()?
            .into_iter()
            .filter(|note| note.notebook == id_text)
            .collect();
        if members.iter().any(|note| !confirmed.contains(&note.id)) {
            return Err(Error::NotEmpty(id));
        }
        let now = SystemTime::now();
        for note in members {
            self.trash_note(note.id, note.path, now)?;
        }
        Ok(fs::remove_file(&self.path(&notebook_path(id))?)?)
    }

    /// Move every note of `from` into `into`, then delete `from`.
    pub fn merge_notebook(&self, from: NoteId, into: NoteId) -> Result<Notebook> {
        let _guard = self.lock()?;
        self.read_notebook(from)?;
        let target = self.read_notebook(into)?;
        if from == into {
            return Err(Error::InvalidName(target.title));
        }
        let from_text = from.to_string();
        for note in self.list_notes()? {
            if note.notebook == from_text {
                self.set_notebook(&note.path, Some(into))?;
            }
        }
        fs::remove_file(&self.path(&notebook_path(from))?)?;
        Ok(target)
    }

    /// Point a note at a notebook (`None` = 未分類). The file stays where it is.
    pub fn move_note(&self, id: NoteId, notebook: Option<NoteId>) -> Result<()> {
        let _guard = self.lock()?;
        if let Some(notebook) = notebook {
            self.read_notebook(notebook)?;
        }
        self.set_notebook(&self.locate(id)?, notebook)
    }

    pub(crate) fn set_notebook(&self, path: &Path, notebook: Option<NoteId>) -> Result<()> {
        let note = self.read_path(path)?;
        let id = notebook.map(|id| id.to_string()).unwrap_or_default();
        if note.notebook == id {
            return Ok(());
        }
        // Only the notebook line changes; other front matter lines stay byte for byte.
        let text = replace_notebook(&note.text, &id).unwrap_or_else(|| {
            FrontMatter::parse(&note.text).serialize_with(&note.title, &note.created, Some(&id))
        });
        Ok(fs::atomic_write(&self.path(path)?, text.as_bytes())?)
    }

    /// The notebook for a legacy folder: an existing one with the same name, else one whose
    /// ID derives from the name so every device migrating on its own creates the same file.
    pub(crate) fn legacy_notebook(
        &self,
        folder: &Path,
        known: &mut Vec<Notebook>,
    ) -> Result<NoteId> {
        let name = folder_name(folder);
        if let Some(found) = known.iter().find(|n| same_name(&n.title, &name)) {
            return Ok(found.id);
        }
        let id = hashed_id(&format!("notebook:{}", name.to_lowercase()));
        let notebook = match self.read_definition(id)? {
            Some(notebook) => notebook,
            None => {
                // A fixed creation time keeps the file identical across devices.
                let created = timestamp(SystemTime::UNIX_EPOCH);
                self.write_notebook(id, &name, &created)?;
                Notebook {
                    id,
                    title: name,
                    created,
                }
            }
        };
        known.push(notebook);
        Ok(id)
    }

    /// One-time switch from physical folders to notebooks (ARCHITECTURE 5.4). Files stay
    /// in place. Callers hold the vault lock.
    pub(crate) fn migrate_folders(&self) -> Result<()> {
        let marker = self.path(Path::new(MIGRATED))?;
        if marker.try_exists()? {
            return Ok(());
        }
        let mut known = self.list_notebooks()?;
        self.migrate_legacy_notebooks_folder(&mut known)?;
        let entries = fs::walk(self.root(), &["assets", ".trash", NOTEBOOKS, crate::TODOS])?;
        let parents: BTreeSet<&Path> = entries
            .iter()
            .filter_map(|(path, _)| path.parent())
            .collect();
        for (path, is_dir) in &entries {
            if *is_dir {
                if !parents.contains(path.as_path()) {
                    self.legacy_notebook(path, &mut known)?;
                }
                continue;
            }
            let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
                continue;
            };
            if is_markdown(path) && self.read_path(path)?.notebook.is_empty() {
                let notebook = self.legacy_notebook(parent, &mut known)?;
                self.set_notebook(path, Some(notebook))?;
            }
        }
        // Children sort after their parents, so reverse order empties the deepest first.
        for (path, is_dir) in entries.iter().rev() {
            let full = self.path(path)?;
            if *is_dir && disk::read_dir(&full)?.next().is_none() {
                disk::remove_dir(full)?;
            }
        }
        Ok(fs::atomic_write(&marker, b"1\n")?)
    }

    /// Before M7 `.notebooks` was an ordinary folder. Its notes move to the root so the
    /// reserved directory only holds notebook definitions.
    fn migrate_legacy_notebooks_folder(&self, known: &mut Vec<Notebook>) -> Result<()> {
        let directory = self.path(Path::new(NOTEBOOKS))?;
        if !directory.is_dir() {
            return Ok(());
        }
        for (path, is_dir) in fs::walk(&directory, &[])? {
            let relative = Path::new(NOTEBOOKS).join(&path);
            if is_dir || !is_markdown(&path) {
                continue;
            }
            let id = canonical_id(stem(&path)).filter(|id| path == Path::new(&format!("{id}.md")));
            let is_definition = match id {
                Some(id) => self.read_definition(id)?.is_some(),
                None => false,
            };
            let target = self.path(Path::new(path.file_name().expect("note file name")))?;
            // shortcut: a root file with the same name keeps the note hidden; rename it by hand.
            if is_definition || target.try_exists()? {
                continue;
            }
            let notebook = self.legacy_notebook(Path::new(NOTEBOOKS), known)?;
            self.set_notebook(&relative, Some(notebook))?;
            disk::rename(self.path(&relative)?, target)?;
        }
        Ok(())
    }
}
