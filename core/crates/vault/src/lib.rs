//! Markdown notes, managed images, and the synchronized trash.

mod backup;
mod front_matter;
#[doc(hidden)]
pub mod fs;
mod notebook;
#[cfg(test)]
mod tests;
mod trash;

use std::collections::BTreeSet;
use std::fs as disk;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use front_matter::{heading, replace_field, FrontMatter};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, Parser, Tag};
pub use ulid::Ulid as NoteId;

pub use backup::BackupSnapshot;
pub use front_matter::{normalize, note_text, timestamp};
pub use notebook::Notebook;
use notebook::NOTEBOOKS;
pub use trash::TrashItem;
use trash::TrashOperation;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("{path}: {source}")]
    FileIo { path: PathBuf, source: io::Error },
    #[error("{path}: {source}")]
    FileUtf8 {
        path: PathBuf,
        source: std::string::FromUtf8Error,
    },
    #[error("{path}: {reason}")]
    Skipped { path: PathBuf, reason: SkipReason },
    #[error(transparent)]
    Watch(#[from] notify::Error),
    #[error("note, notebook, or trash item {0} was not found")]
    Missing(NoteId),
    #[error("invalid vault path: {0}")]
    InvalidPath(PathBuf),
    #[error("path or identifier already in use: {0}")]
    Exists(PathBuf),
    #[error("invalid trash metadata: {0}")]
    InvalidTrash(PathBuf),
    #[error("invalid or duplicate notebook name: {0}")]
    InvalidName(String),
    #[error("notebook {0} still has notes")]
    NotEmpty(NoteId),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SkipReason {
    #[error("Not UTF-8")]
    NotUtf8,
    #[error("Could not read file")]
    Unreadable,
    #[error("Duplicate note ID")]
    Duplicate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkippedFile {
    pub path: PathBuf,
    pub reason: SkipReason,
}

impl From<SkippedFile> for Error {
    fn from(file: SkippedFile) -> Self {
        Self::Skipped {
            path: file.path,
            reason: file.reason,
        }
    }
}

// A vanished file is absent; other per-file errors must be reported.
fn scanned_file<T>(result: Result<T>, skipped: &mut Vec<SkippedFile>) -> Result<Option<T>> {
    let (path, reason) = match result {
        Ok(value) => return Ok(Some(value)),
        Err(Error::FileIo { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(Error::FileIo { path, .. }) => (path, SkipReason::Unreadable),
        Err(Error::FileUtf8 { path, .. }) => (path, SkipReason::NotUtf8),
        Err(error) => return Err(error),
    };
    skipped.push(SkippedFile { path, reason });
    Ok(None)
}

fn file_io(path: &Path, source: io::Error) -> Error {
    Error::FileIo {
        path: path.to_owned(),
        source,
    }
}

fn file_text(path: &Path, bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes)
        .map(|text| normalize(&text))
        .map_err(|source| Error::FileUtf8 {
            path: path.to_owned(),
            source,
        })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    pub id: NoteId,
    pub path: PathBuf,
    pub title: String,
    pub created: String,
    /// Raw `notebook` front matter value; empty when absent.
    pub notebook: String,
    /// Front matter has `pinned: true`.
    pub is_pinned: bool,
    pub modified: SystemTime,
    /// Full normalized Markdown, including front matter when present.
    pub text: String,
}

impl Note {
    /// The first visible line of the Markdown body, shortened for a list row.
    pub fn body_excerpt(&self) -> String {
        front_matter::body_excerpt(&self.text, &self.title)
    }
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

    pub fn create_note(&self, title: &str, notebook: Option<NoteId>) -> Result<NoteId> {
        self.create_note_with_text(title, notebook, "")
    }

    pub fn create_note_with_text(
        &self,
        title: &str,
        notebook: Option<NoteId>,
        body: &str,
    ) -> Result<NoteId> {
        let guard = self.lock()?;
        self.create_note_with_text_locked(title, notebook, body, &guard)
    }

    #[doc(hidden)]
    pub fn create_note_with_text_locked(
        &self,
        title: &str,
        notebook: Option<NoteId>,
        body: &str,
        _lock: &disk::File,
    ) -> Result<NoteId> {
        if let Some(notebook) = notebook {
            self.read_notebook(notebook)?;
        }
        let now = SystemTime::now();
        let id = NoteId::from_datetime(now);
        let path = self.path(Path::new(&format!("{id}.md")))?;
        if path.try_exists()? {
            return Err(Error::Exists(path));
        }
        let body = normalize(body);
        let notebook = notebook.map(|id| id.to_string()).unwrap_or_default();
        let text =
            FrontMatter::parse(&body).serialize_with(title, &timestamp(now), Some(&notebook));
        fs::atomic_write(&path, text.as_bytes())?;
        Ok(id)
    }

    #[doc(hidden)]
    pub fn note_paths(&self) -> Result<Vec<PathBuf>> {
        let mut paths: Vec<_> = fs::walk(self.root(), &["assets", ".trash", NOTEBOOKS])?
            .into_iter()
            .filter_map(|(path, directory)| (!directory && is_markdown(&path)).then_some(path))
            .collect();
        // Both lookup and scanning choose the shallowest path, then path order.
        paths.sort_by(|a, b| {
            a.components()
                .count()
                .cmp(&b.components().count())
                .then(a.cmp(b))
        });
        Ok(paths)
    }

    #[doc(hidden)]
    pub fn locate(&self, id: NoteId) -> Result<PathBuf> {
        self.note_paths()?
            .into_iter()
            .find(|path| note_id(path) == id)
            .ok_or(Error::Missing(id))
    }

    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let (notes, skipped) = self.scan_notes()?;
        if let Some(file) = skipped.into_iter().next() {
            return Err(file.into());
        }
        Ok(notes)
    }

    pub fn scan_notes(&self) -> Result<(Vec<Note>, Vec<SkippedFile>)> {
        let mut ids = BTreeSet::new();
        let mut notes = Vec::new();
        let mut skipped = Vec::new();
        for path in self.note_paths()? {
            let result = self.read_path(&path);
            if matches!(&result, Err(Error::FileIo { source, .. }) if source.kind() == io::ErrorKind::NotFound)
            {
                continue;
            }
            if !ids.insert(note_id(&path)) {
                skipped.push(SkippedFile {
                    path,
                    reason: SkipReason::Duplicate,
                });
                continue;
            }
            if let Some(note) = scanned_file(result, &mut skipped)? {
                notes.push(note);
            }
        }
        Ok((notes, skipped))
    }

    #[doc(hidden)]
    pub fn read_path(&self, path: &Path) -> Result<Note> {
        let file = self.path(path).map_err(|error| match error {
            Error::Io(source) => file_io(path, source),
            error => error,
        })?;
        let metadata = disk::metadata(&file).map_err(|error| file_io(path, error))?;
        let modified = metadata.modified().map_err(|error| file_io(path, error))?;
        let text = file_text(
            path,
            disk::read(file).map_err(|error| file_io(path, error))?,
        )?;
        let parsed = FrontMatter::parse(&text);
        let title = parsed.title.unwrap_or_else(|| {
            heading(parsed.body)
                .unwrap_or_else(|| stem(path))
                .to_owned()
        });
        let created = parsed
            .created
            .unwrap_or_else(|| timestamp(metadata.created().unwrap_or(modified)));
        let notebook = parsed.notebook.unwrap_or_default();
        let is_pinned = parsed.pinned;
        Ok(Note {
            id: note_id(path),
            path: path.to_owned(),
            title,
            created,
            notebook,
            is_pinned,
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
        self.save_note_from(&note, text, false)
    }

    pub fn save_note_if_unchanged(&self, id: NoteId, text: &str, expected: &str) -> Result<Note> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        if note.text != normalize(expected) {
            return Err(io::Error::other(
                "This note was modified elsewhere. Keep and merge your edits before saving.",
            )
            .into());
        }
        self.save_note_from(&note, text, true)?;
        self.read_note(id)
    }

    fn save_note_from(
        &self,
        note: &Note,
        text: &str,
        preserve_unchanged_header: bool,
    ) -> Result<()> {
        let text = normalize(text);
        let parsed = FrontMatter::parse(&text);
        let previous = FrontMatter::parse(&note.text);
        // Keep an existing note's properties verbatim when a conditional save edits only the body.
        if preserve_unchanged_header && previous.title.is_some() && previous.created.is_some() {
            let old_header = &note.text[..note.text.len() - previous.body.len()];
            let new_header = &text[..text.len() - parsed.body.len()];
            let added_separator =
                !old_header.ends_with('\n') && new_header.strip_suffix('\n') == Some(old_header);
            if old_header == new_header || added_separator {
                return Ok(fs::atomic_write(&self.path(&note.path)?, text.as_bytes())?);
            }
        }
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

    /// Only the `pinned` line changes; other front matter lines stay byte for byte.
    pub fn set_note_pinned(&self, id: NoteId, pinned: bool) -> Result<()> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        if note.is_pinned == pinned {
            return Ok(());
        }
        let value = pinned.then_some("true");
        let saved = replace_field(&note.text, "pinned", value)
            .or_else(|| {
                let text = FrontMatter::parse(&note.text).serialize(&note.title, &note.created);
                replace_field(&text, "pinned", value)
            })
            .expect("serialized notes have front matter");
        Ok(fs::atomic_write(&self.path(&note.path)?, saved.as_bytes())?)
    }

    pub fn add_asset(&self, note: NoteId, bytes: &[u8], ext: &str) -> Result<String> {
        self.add_asset_named(note, bytes, ext, None)
    }

    pub fn add_asset_named(
        &self,
        note: NoteId,
        bytes: &[u8],
        ext: &str,
        preferred_base: Option<&str>,
    ) -> Result<String> {
        let _guard = self.lock()?;
        self.locate(note)?;
        let ext = ext.strip_prefix('.').unwrap_or(ext);
        if !asset_extension(ext) {
            return Err(Error::InvalidPath(PathBuf::from(ext)));
        }
        let directory = format!("assets/{note}");
        let Some(base) = preferred_base.and_then(sanitize_asset_base) else {
            let path = format!("{directory}/{}.{ext}", NoteId::generate());
            let destination = self.path(Path::new(&path))?;
            if destination.try_exists()? {
                return Err(Error::Exists(destination));
            }
            fs::atomic_write(&destination, bytes)?;
            return Ok(path);
        };
        let parent = self.path(Path::new(&directory))?;
        let mut existing = BTreeSet::new();
        match disk::read_dir(&parent) {
            Ok(entries) => {
                for entry in entries {
                    existing.insert(entry?.file_name().to_string_lossy().to_lowercase());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut number = 1_u64;
        loop {
            let name = if number == 1 {
                format!("{base}.{ext}")
            } else {
                format!("{base} {number}.{ext}")
            };
            if !existing.contains(&name.to_lowercase()) {
                let path = format!("{directory}/{name}");
                let destination = self.path(Path::new(&path))?;
                if !destination.try_exists()? {
                    fs::atomic_write(&destination, bytes)?;
                    return Ok(path);
                }
            }
            number += 1;
        }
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

fn sanitize_asset_base(preferred: &str) -> Option<String> {
    let cleaned: String = preferred
        .chars()
        .filter(|ch| !ch.is_control())
        .map(|ch| match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            _ => ch,
        })
        .collect();
    let mut base = String::new();
    for ch in cleaned
        .trim_matches(|ch: char| ch.is_whitespace() || ch == '.')
        .chars()
        .take(80)
    {
        // Leave room for the extension and a duplicate suffix on byte-limited filesystems.
        if base.len() + ch.len_utf8() > 200 {
            break;
        }
        base.push(ch);
    }
    let base = base.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '.');
    if base.is_empty() {
        return None;
    }
    let device = base
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        device.strip_prefix(*prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    Some(if reserved {
        format!("_{}", base.chars().take(79).collect::<String>())
    } else {
        base.to_owned()
    })
}

fn asset_extension(ext: &str) -> bool {
    !ext.is_empty() && ext.len() <= 32 && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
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
    canonical_id(stem(path)).unwrap_or_else(|| hashed_id(&portable_path(path)))
}

/// A reproducible ID (timestamp bits zero) derived from text.
fn hashed_id(text: &str) -> NoteId {
    let hash = text
        .bytes()
        .fold(0x6c62272e07bb014262b821756295c58du128, |hash, byte| {
            (hash ^ u128::from(byte)).wrapping_mul(0x1000000000000000000013b)
        });
    NoteId::from(hash & ((1 << 80) - 1))
}
