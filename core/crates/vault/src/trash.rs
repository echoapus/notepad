use std::fs as disk;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{canonical_id, fs, note_id, portable_path, stem, Error, NoteId, Result, Vault};

const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const JOURNAL: &str = ".notepad/trash-operation";

fn image_owner(path: &Path) -> Option<NoteId> {
    canonical_id(path.parent()?.file_name()?.to_str()?)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrashItem {
    pub id: NoteId,
    pub original_path: PathBuf,
    pub deleted_at: SystemTime,
    pub is_image: bool,
}

impl TrashItem {
    fn metadata_path(&self) -> PathBuf {
        PathBuf::from(format!(".trash/{}.meta", self.id))
    }

    fn payload_path(&self) -> PathBuf {
        if self.is_image {
            Path::new(".trash/images").join(
                self.original_path
                    .strip_prefix("assets")
                    .expect("image path"),
            )
        } else {
            PathBuf::from(format!(".trash/{}.md", self.id))
        }
    }

    fn encode(&self) -> String {
        let (sign, elapsed) = match self.deleted_at.duration_since(UNIX_EPOCH) {
            Ok(elapsed) => ("", elapsed),
            Err(error) => ("-", error.duration()),
        };
        let kind = if self.is_image { "image" } else { "note" };
        format!(
            "{sign}{}\n{}\n{kind}\n{}\n",
            elapsed.as_secs(),
            elapsed.subsec_nanos(),
            portable_path(&self.original_path)
        )
    }

    fn read(vault: &Vault, path: &Path) -> Result<Self> {
        let text = disk::read_to_string(vault.path(path)?)?;
        let invalid = || Error::InvalidTrash(path.to_owned());
        let mut fields = text.lines();
        let id = canonical_id(stem(path)).ok_or_else(invalid)?;
        let seconds = fields.next().ok_or_else(invalid)?;
        let secs: u64 = seconds
            .strip_prefix('-')
            .unwrap_or(seconds)
            .parse()
            .map_err(|_| invalid())?;
        let nanos: u32 = fields
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|n| *n < 1_000_000_000)
            .ok_or_else(invalid)?;
        let elapsed = Duration::new(secs, nanos);
        let deleted_at = if seconds.starts_with('-') {
            UNIX_EPOCH.checked_sub(elapsed)
        } else {
            UNIX_EPOCH.checked_add(elapsed)
        }
        .ok_or_else(invalid)?;
        let is_image = match fields.next() {
            Some("image") => true,
            Some("note") => false,
            _ => return Err(invalid()),
        };
        let original_path = PathBuf::from(fields.next().ok_or_else(invalid)?);
        if fields.next().is_some()
            || original_path.as_os_str().is_empty()
            || (is_image
                && (!original_path.starts_with("assets")
                    || original_path.components().count() != 3
                    || image_owner(&original_path).is_none()
                    || canonical_id(stem(&original_path)) != Some(id)
                    || !crate::valid_asset_extension(&original_path)))
            || (!is_image
                && (!crate::is_markdown(&original_path)
                    || crate::reserved_note_path(&original_path)
                    || crate::note_id(&original_path) != id))
        {
            return Err(invalid());
        }
        vault.path(&original_path)?;
        Ok(Self {
            id,
            original_path,
            deleted_at,
            is_image,
        })
    }
}

impl Vault {
    pub fn delete_note(&self, id: NoteId) -> Result<()> {
        self.delete_note_at(id, SystemTime::now())
    }

    pub fn delete_note_at(&self, id: NoteId, now: SystemTime) -> Result<()> {
        let _guard = self.lock()?;
        let note = self.read_note(id)?;
        // Copies share the same asset directory. Keep it for any copy left in the vault.
        let preserve_assets = self
            .note_paths()?
            .iter()
            .any(|path| path != &note.path && note_id(path) == id);
        self.trash_note(id, note.path, now, preserve_assets)
    }

    /// Callers hold the vault lock.
    pub(crate) fn trash_note(
        &self,
        id: NoteId,
        path: PathBuf,
        now: SystemTime,
        preserve_assets: bool,
    ) -> Result<()> {
        self.trash_item(
            TrashItem {
                id,
                original_path: path,
                deleted_at: now,
                is_image: false,
            },
            preserve_assets,
        )
    }

    pub fn trash_unused_images(&self, selected: &[PathBuf]) -> Result<()> {
        let _guard = self.lock()?;
        let unused = self.unused_images()?;
        let selected: std::collections::BTreeSet<_> = selected.iter().collect();
        for &path in &selected {
            if !unused.contains(path) {
                return Err(Error::InvalidPath(path.clone()));
            }
        }
        for path in selected {
            let id = canonical_id(stem(path)).expect("managed asset");
            self.trash_item(
                TrashItem {
                    id,
                    original_path: path.clone(),
                    deleted_at: SystemTime::now(),
                    is_image: true,
                },
                false,
            )?;
        }
        Ok(())
    }

    fn trash_item(&self, item: TrashItem, preserve_assets: bool) -> Result<()> {
        let mut operation = TrashOperation::default();
        operation.add_move(self, &item.original_path, &item.payload_path())?;
        if !item.is_image && !preserve_assets {
            operation.add_move(
                self,
                &Path::new("assets").join(item.id.to_string()),
                &Path::new(".trash/assets").join(item.id.to_string()),
            )?;
        }
        let metadata = item.metadata_path();
        if self.path(&metadata)?.try_exists()?
            || self
                .path(&metadata.with_extension("purged"))?
                .try_exists()?
        {
            return Err(Error::Exists(metadata));
        }
        operation.0.push(Step::Write(metadata, item.encode()));
        operation.run(self)
    }

    pub fn list_trash(&self) -> Result<Vec<TrashItem>> {
        let _guard = self.lock()?;
        self.trash_items()
    }

    fn trash_items(&self) -> Result<Vec<TrashItem>> {
        let mut items = Vec::new();
        for entry in disk::read_dir(self.path(Path::new(".trash"))?)? {
            let entry = entry?;
            let path = Path::new(".trash").join(entry.file_name());
            if path.extension().is_some_and(|ext| ext == "meta")
                && canonical_id(stem(&path)).is_some()
                && entry.file_type()?.is_file()
            {
                items.push(TrashItem::read(self, &path)?);
            }
        }
        items.sort_by_key(|item| (item.deleted_at, item.id));
        Ok(items)
    }

    pub fn restore(&self, id: NoteId) -> Result<PathBuf> {
        let _guard = self.lock()?;
        let items = self.trash_items()?;
        let item = items
            .iter()
            .find(|item| item.id == id)
            .ok_or(Error::Missing(id))?;
        let mut original = item.original_path.clone();
        let bundled_assets = Path::new(".trash/assets").join(id.to_string());
        if item.is_image {
            let owner = image_owner(&original);
            if items
                .iter()
                .any(|item| !item.is_image && Some(item.id) == owner)
            {
                original = Path::new(".trash/assets")
                    .join(original.strip_prefix("assets").expect("image path"));
            }
        } else if original.starts_with(crate::notebook::NOTEBOOKS)
            || !self
                .path(original.parent().expect("original path"))?
                .is_dir()
        {
            // `.notebooks` was an ordinary folder before M7; it now holds definitions only.
            original = PathBuf::from(original.file_name().expect("original filename"));
            // An imported filename has a path-derived ID. Keep the ID when assets use it.
            if crate::note_id(&original) != id
                && (self.path(&bundled_assets)?.try_exists()?
                    || items
                        .iter()
                        .any(|item| item.is_image && image_owner(&item.original_path) == Some(id)))
            {
                original = PathBuf::from(format!("{id}.md"));
            }
        }
        let payload = item.payload_path();
        if !self.path(&payload)?.is_file() {
            return Err(Error::Missing(id));
        }
        let mut operation = TrashOperation::default();
        operation.add_move(self, &payload, &original)?;
        if !item.is_image {
            operation.add_move(
                self,
                &bundled_assets,
                &Path::new("assets").join(id.to_string()),
            )?;
            if canonical_id(stem(&original)) == Some(id)
                && canonical_id(stem(&item.original_path)).is_none()
            {
                match self.read_path(&payload) {
                    Ok(note) => {
                        let parsed = crate::FrontMatter::parse(&note.text);
                        if parsed.title.is_none() && crate::heading(parsed.body).is_none() {
                            let text = parsed.serialize(stem(&item.original_path), &note.created);
                            fs::atomic_write(&self.path(&payload)?, text.as_bytes())?;
                        }
                    }
                    Err(Error::FileUtf8 { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        operation.0.push(Step::Remove(item.metadata_path()));
        operation.run(self)?;
        Ok(original)
    }

    pub fn purge_note(&self, id: NoteId) -> Result<()> {
        let _guard = self.lock()?;
        let item = self
            .trash_items()?
            .into_iter()
            .find(|item| item.id == id && !item.is_image)
            .ok_or(Error::Missing(id))?;
        self.purge_item(&item)
    }

    pub fn purge_trash(&self, now: SystemTime) -> Result<usize> {
        self.purge(|item| {
            now.duration_since(item.deleted_at)
                .is_ok_and(|age| age > RETENTION)
        })
    }

    pub fn empty_trash(&self) -> Result<usize> {
        self.purge(|_| true)
    }

    fn purge(&self, expired: impl Fn(&TrashItem) -> bool) -> Result<usize> {
        let _guard = self.lock()?;
        let mut count = 0;
        for item in self.trash_items()?.into_iter().filter(expired) {
            self.purge_item(&item)?;
            count += 1;
        }
        Ok(count)
    }

    // Callers hold the vault lock.
    fn purge_item(&self, item: &TrashItem) -> Result<()> {
        let metadata = item.metadata_path();
        let mut operation = TrashOperation(vec![
            Step::Write(metadata.with_extension("purged"), item.encode()),
            Step::Remove(item.payload_path()),
        ]);
        if !item.is_image {
            operation.0.push(Step::Remove(
                Path::new(".trash/assets").join(item.id.to_string()),
            ));
        }
        operation.0.push(Step::Remove(metadata));
        operation.run(self)
    }
}

enum Step {
    Move(PathBuf, PathBuf),
    Write(PathBuf, String),
    Remove(PathBuf),
}

#[derive(Default)]
pub(crate) struct TrashOperation(Vec<Step>);

impl TrashOperation {
    fn add_move(&mut self, vault: &Vault, from: &Path, to: &Path) -> Result<()> {
        if vault.path(from)?.try_exists()? {
            if vault.path(to)?.try_exists()? {
                return Err(Error::Exists(to.to_owned()));
            }
            self.0.push(Step::Move(from.to_owned(), to.to_owned()));
        }
        Ok(())
    }

    fn run(self, vault: &Vault) -> Result<()> {
        let mut manifest = String::new();
        for step in self.0 {
            match step {
                Step::Move(from, to) => manifest.push_str(&format!(
                    "move\t{}\t{}\n",
                    portable_path(&from),
                    portable_path(&to)
                )),
                Step::Write(path, bytes) => manifest.push_str(&format!(
                    "write\t{}\t{}\n",
                    portable_path(&path),
                    bytes.trim_end_matches('\n').replace('\n', "\t")
                )),
                Step::Remove(path) => {
                    manifest.push_str(&format!("remove\t{}\n", portable_path(&path)))
                }
            }
        }
        fs::atomic_write(&vault.path(Path::new(JOURNAL))?, manifest.as_bytes())?;
        Self::resume(vault)
    }

    pub(crate) fn resume(vault: &Vault) -> Result<()> {
        let journal = vault.path(Path::new(JOURNAL))?;
        let Some(bytes) = fs::read_optional(&journal)? else {
            return Ok(());
        };
        let text = String::from_utf8(bytes)?;
        for line in text.lines() {
            let mut fields = line.splitn(3, '\t');
            let invalid = || Error::InvalidTrash(PathBuf::from(JOURNAL));
            let action = fields.next().ok_or_else(invalid)?;
            let path = vault.path(Path::new(
                fields
                    .next()
                    .filter(|p| !p.is_empty())
                    .ok_or_else(invalid)?,
            ))?;
            match (action, fields.next()) {
                ("move", Some(destination)) if !destination.is_empty() => {
                    let destination = vault.path(Path::new(destination))?;
                    match (path.try_exists()?, destination.try_exists()?) {
                        (true, false) => {
                            disk::create_dir_all(destination.parent().expect("destination path"))?;
                            disk::rename(path, destination)?;
                        }
                        (false, true) => {}
                        (true, true) => return Err(Error::Exists(destination)),
                        (false, false) => return Err(invalid()),
                    }
                }
                ("write", Some(value)) => {
                    fs::atomic_write(&path, format!("{}\n", value.replace('\t', "\n")).as_bytes())?
                }
                ("remove", None) if path.is_dir() => disk::remove_dir_all(path)?,
                ("remove", None) => fs::remove_file(&path)?,
                _ => return Err(invalid()),
            }
        }
        Ok(fs::remove_file(&journal)?)
    }
}
