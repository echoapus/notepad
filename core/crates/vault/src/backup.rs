//! ZIP copies of the whole vault.

use std::fs::{self as disk, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use time::{OffsetDateTime, UtcOffset};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::{fs, is_markdown, portable_path, NoteId, Result, Vault};

enum Entry {
    Folder,
    /// Notes are read while the vault is locked, so every image they use is in the same listing.
    Note(Vec<u8>, SystemTime),
    File,
}

/// The files a backup will hold. See [`Vault::backup_snapshot`].
pub struct BackupSnapshot(Vec<(PathBuf, Entry)>);

impl Vault {
    /// Write a snapshot to a ZIP and return the number of files.
    ///
    /// The vault stays unlocked, so editing can continue. Files are replaced atomically, and one
    /// that moves before it is read fails the backup. `destination` is replaced only after the
    /// new archive has been read back.
    pub fn write_backup(
        &self,
        BackupSnapshot(entries): &BackupSnapshot,
        destination: &Path,
        utc_offset_seconds: i32,
    ) -> Result<usize> {
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
        let (Some(parent), Some(name)) = (destination.parent(), destination.file_name()) else {
            return Err(invalid("Choose a file name for the backup.").into());
        };
        let parent = parent.canonicalize()?;
        if parent.starts_with(self.root()) {
            return Err(invalid("Choose a location outside your notes folder.").into());
        }
        // ZIP stores local time without a time zone.
        let offset = UtcOffset::from_whole_seconds(utc_offset_seconds).unwrap_or(UtcOffset::UTC);
        let temporary = parent.join(format!(".notepad-write-{}", NoteId::generate()));
        let result = self
            .write_zip(&temporary, entries, offset)
            .and_then(|()| Ok(verify(&temporary, entries.len())?))
            .and_then(|()| Ok(disk::rename(&temporary, parent.join(name))?));
        if result.is_err() {
            let _ = disk::remove_file(&temporary);
        }
        result?;
        Ok(entries
            .iter()
            .filter(|(_, entry)| !matches!(entry, Entry::Folder))
            .count())
    }

    /// List every file except app state and read the notes, while the vault is locked.
    pub fn backup_snapshot(&self) -> Result<BackupSnapshot> {
        let _guard = self.lock()?;
        let entries = fs::walk(self.root(), &[])?
            .into_iter()
            .map(|(path, is_dir)| {
                let entry = if is_dir {
                    Entry::Folder
                } else if is_markdown(&path) {
                    let source = self.path(&path)?;
                    Entry::Note(disk::read(&source)?, disk::metadata(&source)?.modified()?)
                } else {
                    Entry::File
                };
                Ok((path, entry))
            })
            .collect::<Result<_>>()?;
        Ok(BackupSnapshot(entries))
    }

    fn write_zip(
        &self,
        path: &Path,
        entries: &[(PathBuf, Entry)],
        offset: UtcOffset,
    ) -> Result<()> {
        let mut zip = ZipWriter::new(BufWriter::new(File::create_new(path)?));
        for (path, entry) in entries {
            let name = portable_path(path);
            let options = |modified| {
                SimpleFileOptions::default()
                    .last_modified_time(zip_time(modified, offset))
                    .compression_method(CompressionMethod::Deflated)
                    .compression_level(Some(9))
            };
            match entry {
                Entry::Folder => zip
                    .add_directory(
                        name,
                        SimpleFileOptions::default()
                            .last_modified_time(zip_time(SystemTime::now(), offset)),
                    )
                    .map_err(io::Error::from)?,
                Entry::Note(bytes, modified) => {
                    zip.start_file(name, options(*modified))
                        .map_err(io::Error::from)?;
                    zip.write_all(bytes)?;
                }
                Entry::File => {
                    let mut source = File::open(self.path(path)?)?;
                    let info = source.metadata()?;
                    // Compressed data can be slightly larger than its source, so leave a margin.
                    let mut options =
                        options(info.modified()?).large_file(info.len() >= 4_000_000_000);
                    if is_compressed(path) {
                        options = options
                            .compression_method(CompressionMethod::Stored)
                            .compression_level(None);
                    }
                    zip.start_file(name, options).map_err(io::Error::from)?;
                    io::copy(&mut source, &mut zip)?;
                }
            }
        }
        let file = zip
            .finish()
            .map_err(io::Error::from)?
            .into_inner()
            .map_err(|error| error.into_error())?;
        Ok(file.sync_all()?)
    }
}

/// Read every entry back; the reader checks each CRC.
fn verify(path: &Path, expected: usize) -> io::Result<()> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    if zip.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The backup is incomplete.",
        ));
    }
    for index in 0..zip.len() {
        io::copy(&mut zip.by_index(index)?, &mut io::sink())?;
    }
    Ok(())
}

fn is_compressed(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "avif"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn zip_time(time: SystemTime, offset: UtcOffset) -> DateTime {
    let time = OffsetDateTime::from(time).to_offset(offset);
    // Dates ZIP cannot represent fall back to its default, 1980-01-01.
    u16::try_from(time.year())
        .ok()
        .and_then(|year| {
            DateTime::from_date_and_time(
                year,
                time.month().into(),
                time.day(),
                time.hour(),
                time.minute(),
                time.second(),
            )
            .ok()
        })
        .unwrap_or_default()
}
