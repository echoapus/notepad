//! Markdown notes, managed images, and the synchronized trash.

mod front_matter;
#[doc(hidden)]
pub mod fs;
#[cfg(test)]
mod tests;
mod trash;

use std::collections::BTreeSet;
use std::fs as disk;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use front_matter::{heading, FrontMatter};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, Parser, Tag};
pub use ulid::Ulid as NoteId;

pub use front_matter::{normalize, note_text, timestamp};
pub use trash::TrashItem;
use trash::TrashOperation;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error(transparent)]
    Watch(#[from] notify::Error),
    #[error("note or trash item {0} was not found")]
    Missing(NoteId),
    #[error("invalid vault path: {0}")]
    InvalidPath(PathBuf),
    #[error("path or identifier already in use: {0}")]
    Exists(PathBuf),
    #[error("invalid trash metadata: {0}")]
    InvalidTrash(PathBuf),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    pub id: NoteId,
    pub path: PathBuf,
    pub title: String,
    pub created: String,
    pub modified: SystemTime,
    /// Full normalized Markdown, including front matter when present.
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tree {
    pub path: PathBuf,
    pub folders: Vec<Tree>,
    pub notes: Vec<Note>,
}

#[derive(Clone, Debug)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        Self::open_at(root, SystemTime::now())
    }

    pub fn open_at(root: impl AsRef<Path>, now: SystemTime) -> Result<Self> {
        disk::create_dir_all(root.as_ref())?;
        let vault = Self {
            root: root.as_ref().canonicalize()?,
        };
        for dir in ["assets", ".trash", ".notepad"] {
            disk::create_dir_all(vault.path(Path::new(dir))?)?;
        }
        vault.purge_trash(now)?;
        Ok(vault)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn path(&self, relative: &Path) -> Result<PathBuf> {
        Ok(fs::checked_path(self.root(), relative)?)
    }

    #[doc(hidden)]
    pub fn lock(&self) -> Result<disk::File> {
        let guard = fs::lock_file(&self.path(Path::new(".notepad/vault.guard"))?)?;
        guard.lock()?;
        TrashOperation::resume(self)?;
        Ok(guard)
    }

    pub fn create_note(&self, title: &str, folder: impl AsRef<Path>) -> Result<NoteId> {
        self.create_note_with_text(title, folder, "")
    }

    pub fn create_note_with_text(
        &self,
        title: &str,
        folder: impl AsRef<Path>,
        body: &str,
    ) -> Result<NoteId> {
        let _guard = self.lock()?;
        let folder = self.active_folder(folder.as_ref())?;
        let now = SystemTime::now();
        let id = NoteId::from_datetime(now);
        let path = folder.join(format!("{id}.md"));
        if path.try_exists()? {
            return Err(Error::Exists(path));
        }
        let body = normalize(body);
        let text = FrontMatter::parse(&body).serialize(title, &timestamp(now));
        fs::atomic_write(&path, text.as_bytes())?;
        Ok(id)
    }

    fn active_folder(&self, relative: &Path) -> Result<PathBuf> {
        if reserved_note_path(relative) {
            return Err(Error::InvalidPath(relative.to_owned()));
        }
        let folder = self.path(relative)?;
        if !folder.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("folder not found: {}", relative.display()),
            )
            .into());
        }
        Ok(folder)
    }

    pub fn create_folder(&self, parent: impl AsRef<Path>, name: &str) -> Result<PathBuf> {
        let _guard = self.lock()?;
        let parent = parent.as_ref();
        let directory = self.active_folder(parent)?;
        let name = sanitize_folder_name(name);
        let folded = name.to_lowercase();
        let relative = parent.join(&name);
        if reserved_note_path(&relative) {
            return Err(Error::InvalidPath(relative));
        }
        for entry in disk::read_dir(&directory)? {
            if entry?
                .file_name()
                .to_string_lossy()
                .trim_end_matches(['.', ' '])
                .to_lowercase()
                == folded
            {
                return Err(Error::Exists(relative));
            }
        }
        disk::create_dir(directory.join(name))?;
        Ok(relative)
    }

    /// Move an active note and return its new relative path, preserving the filename.
    pub fn move_note(&self, id: NoteId, folder: impl AsRef<Path>) -> Result<PathBuf> {
        let _guard = self.lock()?;
        let folder = folder.as_ref();
        self.active_folder(folder)?;
        let source = self.locate(id)?;
        let destination = folder.join(source.file_name().expect("relative note path"));
        if source == destination {
            return Ok(destination);
        }
        let target = self.path(&destination)?;
        if target.try_exists()? {
            return Err(Error::Exists(destination));
        }
        if note_id(&destination) != id {
            // shortcut: imported notes with assets need persistent IDs before they can move.
            for directory in ["assets", ".trash/images"] {
                let assets = self.path(&Path::new(directory).join(id.to_string()))?;
                if assets.try_exists()? && disk::read_dir(assets)?.next().transpose()?.is_some() {
                    return Err(Error::InvalidPath(source));
                }
            }
        }
        disk::rename(self.path(&source)?, target)?;
        Ok(destination)
    }

    /// Rename an active folder and return its new relative path.
    pub fn rename_folder(&self, path: impl AsRef<Path>, new_name: &str) -> Result<PathBuf> {
        let _guard = self.lock()?;
        let path = path.as_ref();
        let parent = path
            .parent()
            .ok_or_else(|| Error::InvalidPath(path.to_owned()))?;
        let source = self.active_folder(path)?;
        let name = sanitize_folder_name(new_name);
        let destination = parent.join(&name);
        if reserved_note_path(&destination) {
            return Err(Error::InvalidPath(destination));
        }
        if path == destination.as_path() {
            return Ok(destination);
        }
        let target = self.path(&destination)?;
        if target.try_exists()? && source.canonicalize()? != target.canonicalize()? {
            return Err(Error::Exists(destination));
        }
        let folded = name.to_lowercase();
        for entry in disk::read_dir(self.active_folder(parent)?)? {
            let entry = entry?.file_name();
            if Some(entry.as_os_str()) != path.file_name()
                && entry
                    .to_string_lossy()
                    .trim_end_matches(['.', ' '])
                    .to_lowercase()
                    == folded
            {
                return Err(Error::Exists(destination));
            }
        }
        let entries = fs::walk(self.root(), &["assets", ".trash"])?;
        if !entries
            .iter()
            .any(|(entry, is_dir)| *is_dir && entry.as_path() == path)
        {
            return Err(Error::InvalidPath(path.to_owned()));
        }
        for (note, is_dir) in entries {
            if !is_dir
                && note.starts_with(path)
                && is_markdown(&note)
                && canonical_id(stem(&note)).is_none()
            {
                let id = note_id(&note).to_string();
                for directory in ["assets", ".trash/images"] {
                    let assets = self.path(&Path::new(directory).join(&id))?;
                    if assets.try_exists()? && disk::read_dir(assets)?.next().transpose()?.is_some()
                    {
                        return Err(Error::InvalidPath(note));
                    }
                }
            }
        }
        disk::rename(source, target)?;
        Ok(destination)
    }

    /// Move an active folder to an existing parent, keeping its name.
    pub fn move_folder(
        &self,
        path: impl AsRef<Path>,
        new_parent: impl AsRef<Path>,
    ) -> Result<PathBuf> {
        let _guard = self.lock()?;
        let path = path.as_ref();
        let new_parent = new_parent.as_ref();
        let name = path
            .file_name()
            .ok_or_else(|| Error::InvalidPath(path.to_owned()))?;
        let source = self.active_folder(path)?;
        if new_parent.starts_with(path) {
            return Err(Error::InvalidPath(new_parent.to_owned()));
        }
        let parent = self.active_folder(new_parent)?;
        if parent.canonicalize()?.starts_with(source.canonicalize()?) {
            return Err(Error::InvalidPath(new_parent.to_owned()));
        }
        let destination = new_parent.join(name);
        if reserved_note_path(&destination) {
            return Err(Error::InvalidPath(destination));
        }
        if path == destination.as_path() {
            return Ok(destination);
        }
        let folded = name
            .to_string_lossy()
            .trim_end_matches(['.', ' '])
            .to_lowercase();
        for entry in disk::read_dir(parent)? {
            if entry?
                .file_name()
                .to_string_lossy()
                .trim_end_matches(['.', ' '])
                .to_lowercase()
                == folded
            {
                return Err(Error::Exists(destination));
            }
        }
        let target = self.path(&destination)?;
        if target.try_exists()? {
            return Err(Error::Exists(destination));
        }
        let entries = fs::walk(self.root(), &["assets", ".trash"])?;
        if !entries
            .iter()
            .any(|(entry, is_dir)| *is_dir && entry.as_path() == path)
        {
            return Err(Error::InvalidPath(path.to_owned()));
        }
        for (note, is_dir) in entries {
            if !is_dir && note.starts_with(path) && is_markdown(&note) {
                let new_note = destination.join(note.strip_prefix(path).expect("checked prefix"));
                let id = note_id(&note);
                if note_id(&new_note) != id {
                    // shortcut: imported notes with assets need persistent IDs before they can move.
                    for directory in ["assets", ".trash/images"] {
                        let assets = self.path(&Path::new(directory).join(id.to_string()))?;
                        if assets.try_exists()?
                            && disk::read_dir(assets)?.next().transpose()?.is_some()
                        {
                            return Err(Error::InvalidPath(note));
                        }
                    }
                }
            }
        }
        disk::rename(source, target)?;
        Ok(destination)
    }

    /// Remove an empty active folder.
    pub fn delete_folder(&self, path: impl AsRef<Path>) -> Result<()> {
        let _guard = self.lock()?;
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(Error::InvalidPath(path.to_owned()));
        }
        Ok(disk::remove_dir(self.active_folder(path)?)?)
    }

    fn note_paths(&self) -> Result<Vec<PathBuf>> {
        Ok(fs::walk(self.root(), &["assets", ".trash"])?
            .into_iter()
            .filter_map(|(path, directory)| (!directory && is_markdown(&path)).then_some(path))
            .collect())
    }

    /// List active note paths and modification times without opening the files.
    pub fn note_files(&self) -> Result<Vec<(PathBuf, SystemTime)>> {
        self.note_paths()?
            .into_iter()
            .map(|path| {
                let modified = disk::metadata(self.path(&path)?)?.modified()?;
                Ok((path, modified))
            })
            .collect()
    }

    fn locate(&self, id: NoteId) -> Result<PathBuf> {
        let mut found = None;
        for path in self.note_paths()? {
            if note_id(&path) == id && found.replace(path.clone()).is_some() {
                return Err(Error::Exists(path));
            }
        }
        found.ok_or(Error::Missing(id))
    }

    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let mut ids = BTreeSet::new();
        self.note_paths()?
            .into_iter()
            .map(|path| {
                let note = self.read_path(&path)?;
                if !ids.insert(note.id) {
                    return Err(Error::Exists(path));
                }
                Ok(note)
            })
            .collect()
    }

    pub fn tree(&self) -> Result<Tree> {
        let mut root = Tree {
            path: PathBuf::new(),
            folders: Vec::new(),
            notes: Vec::new(),
        };
        for (path, is_dir) in fs::walk(self.root(), &["assets", ".trash"])? {
            if is_dir {
                tree_folder(&mut root, &path);
            }
        }
        for note in self.list_notes()? {
            tree_folder(&mut root, note.path.parent().expect("relative note path"))
                .notes
                .push(note);
        }
        Ok(root)
    }

    #[doc(hidden)]
    pub fn read_path(&self, path: &Path) -> Result<Note> {
        let file = self.path(path)?;
        let metadata = disk::metadata(&file)?;
        let modified = metadata.modified()?;
        let text = normalize(&String::from_utf8(disk::read(file)?)?);
        let parsed = FrontMatter::parse(&text);
        let title = parsed.title.unwrap_or_else(|| {
            heading(parsed.body)
                .unwrap_or_else(|| stem(path))
                .to_owned()
        });
        let created = parsed
            .created
            .unwrap_or_else(|| timestamp(metadata.created().unwrap_or(modified)));
        Ok(Note {
            id: note_id(path),
            path: path.to_owned(),
            title,
            created,
            modified,
            text,
        })
    }

    pub fn read_note(&self, id: NoteId) -> Result<Note> {
        self.read_path(&self.locate(id)?)
    }

    pub fn save_note(&self, id: NoteId, text: &str) -> Result<()> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        self.save_note_from(&note, text)
    }

    pub fn save_note_if_unchanged(&self, id: NoteId, text: &str, expected: &str) -> Result<Note> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        if note.text != normalize(expected) {
            return Err(io::Error::other("筆記已在其他位置修改，請先保留並合併編輯內容").into());
        }
        self.save_note_from(&note, text)?;
        self.read_note(id)
    }

    fn save_note_from(&self, note: &Note, text: &str) -> Result<()> {
        let text = normalize(text);
        let parsed = FrontMatter::parse(&text);
        let previous = FrontMatter::parse(&note.text);
        let title = parsed.title.as_deref().unwrap_or(&note.title);
        let created = parsed.created.as_deref().unwrap_or(&note.created);
        let saved = if parsed.body == text && previous.body != note.text {
            previous.with_body(&text).serialize(title, created)
        } else {
            parsed.serialize(title, created)
        };
        Ok(fs::atomic_write(&self.path(&note.path)?, saved.as_bytes())?)
    }

    pub fn rename_note(&self, id: NoteId, title: &str) -> Result<()> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        let saved = FrontMatter::parse(&note.text).serialize(title, &note.created);
        Ok(fs::atomic_write(&self.path(&note.path)?, saved.as_bytes())?)
    }

    pub fn add_asset(&self, note: NoteId, bytes: &[u8], ext: &str) -> Result<String> {
        let _guard = self.lock()?;
        self.locate(note)?;
        let ext = ext.strip_prefix('.').unwrap_or(ext);
        if !asset_extension(ext) {
            return Err(Error::InvalidPath(PathBuf::from(ext)));
        }
        let path = format!("assets/{note}/{}.{ext}", NoteId::generate());
        let destination = self.path(Path::new(&path))?;
        if destination.try_exists()? {
            return Err(Error::Exists(destination));
        }
        fs::atomic_write(&destination, bytes)?;
        Ok(path)
    }

    pub fn add_asset_from_path(
        &self,
        note: NoteId,
        source: impl AsRef<Path>,
        ext: &str,
    ) -> Result<String> {
        self.add_asset(note, &disk::read(source)?, ext)
    }

    pub fn unused_images(&self) -> Result<Vec<PathBuf>> {
        let notes = self.list_notes()?;
        let mut references = BTreeSet::new();
        let mut html = Vec::new();
        for note in &notes {
            let body = FrontMatter::parse(&note.text).body;
            for event in Parser::new(body) {
                match event {
                    Event::Start(Tag::Image { dest_url, .. } | Tag::Link { dest_url, .. }) => {
                        let path = dest_url.split(['#', '?']).next().unwrap_or("");
                        if let Some(path) = managed_asset_reference(path) {
                            references.insert(path);
                        }
                    }
                    Event::Html(text) | Event::InlineHtml(text) => {
                        html.push(
                            percent_decode_str(&text)
                                .decode_utf8_lossy()
                                .to_ascii_lowercase(),
                        );
                    }
                    _ => {}
                }
            }
        }
        let mut unused = Vec::new();
        for note in notes {
            let relative_dir = Path::new("assets").join(note.id.to_string());
            let entries = match disk::read_dir(self.path(&relative_dir)?) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            for entry in entries {
                let entry = entry?;
                let file = PathBuf::from(entry.file_name());
                if !entry.file_type()?.is_file()
                    || canonical_id(stem(&file)).is_none()
                    || !is_image(&file)
                {
                    continue;
                }
                let path = relative_dir.join(file);
                let markdown_path = portable_path(&path).to_ascii_lowercase();
                if !references.contains(&markdown_path)
                    && !html.iter().any(|text| text.contains(&markdown_path))
                {
                    unused.push(path);
                }
            }
        }
        unused.sort_unstable();
        Ok(unused)
    }

    pub fn watch(
        &self,
        callback: impl FnMut(notify::Result<notify::Event>) + Send + 'static,
    ) -> Result<RecommendedWatcher> {
        let mut watcher = notify::recommended_watcher(callback)?;
        watcher.watch(self.root(), RecursiveMode::Recursive)?;
        Ok(watcher)
    }
}

fn managed_asset_reference(url: &str) -> Option<String> {
    let url = url.to_ascii_lowercase();
    let path = percent_decode_str(url.strip_prefix("vault://").unwrap_or(&url)).decode_utf8_lossy();
    if path.contains(':') || path.starts_with("//") {
        return None;
    }
    let mut components = path.rsplit('/').filter(|part| !matches!(*part, "" | "."));
    let file = components.next()?;
    let note = components.next()?;
    let assets = components.next()?;
    assets
        .eq_ignore_ascii_case("assets")
        .then(|| format!("assets/{note}/{file}").to_ascii_lowercase())
}

fn reserved_note_path(path: &Path) -> bool {
    path.components().enumerate().any(|(index, component)| {
        component.as_os_str().to_str().is_some_and(|name| {
            fs::ignored_name(name)
                || (index == 0
                    && ["assets", ".trash"]
                        .iter()
                        .any(|reserved| name.eq_ignore_ascii_case(reserved)))
        })
    })
}

fn valid_asset_extension(file: &Path) -> bool {
    file.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(asset_extension)
}

fn is_image(file: &Path) -> bool {
    file.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "apng"
                    | "avif"
                    | "bmp"
                    | "gif"
                    | "heic"
                    | "heif"
                    | "ico"
                    | "jpeg"
                    | "jpg"
                    | "jxl"
                    | "png"
                    | "svg"
                    | "svgz"
                    | "tif"
                    | "tiff"
                    | "webp"
            )
        })
}

fn asset_extension(ext: &str) -> bool {
    !ext.is_empty() && ext.len() <= 32 && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn tree_folder<'a>(mut tree: &'a mut Tree, path: &Path) -> &'a mut Tree {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        let index = tree
            .folders
            .iter()
            .position(|folder| folder.path == current)
            .unwrap_or_else(|| {
                tree.folders.push(Tree {
                    path: current.clone(),
                    folders: Vec::new(),
                    notes: Vec::new(),
                });
                tree.folders.len() - 1
            });
        tree = &mut tree.folders[index];
    }
    tree
}

pub fn sanitize_folder_name(name: &str) -> String {
    let mut sanitized: String = name
        .chars()
        .map(|ch| {
            if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    sanitized.truncate(sanitized.trim_end_matches(['.', ' ']).len());
    let device = sanitized
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if sanitized.is_empty()
        || matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || ["COM", "LPT"].iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    {
        sanitized.insert(0, '_');
    }
    sanitized
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

pub fn stem(path: &Path) -> &str {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
}

pub fn portable_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn canonical_id(text: &str) -> Option<NoteId> {
    NoteId::from_string(text)
        .ok()
        .filter(|id| id.to_string() == text)
}

/// External Markdown files keep their names and get a reproducible identity from their path.
pub fn note_id(path: &Path) -> NoteId {
    canonical_id(stem(path)).unwrap_or_else(|| {
        let hash = portable_path(path)
            .bytes()
            .fold(0x6c62272e07bb014262b821756295c58du128, |hash, byte| {
                (hash ^ u128::from(byte)).wrapping_mul(0x1000000000000000000013b)
            });
        NoteId::from(hash & ((1 << 80) - 1))
    })
}
