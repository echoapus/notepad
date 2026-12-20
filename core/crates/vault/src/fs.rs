use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

/// A validated relative path. Existing symbolic links are rejected at every level.
pub fn checked_path(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut path = root.to_owned();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid relative path",
            ));
        };
        let Some(name) = name.to_str() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-UTF-8 path",
            ));
        };
        if name.contains(['\\', ':']) || name.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid path component",
            ));
        }
        path.push(name);
        match path.symlink_metadata() {
            Ok(info) if info.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "symbolic link in path",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(path)
}

pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".notepad-write-{}", ulid::Ulid::generate()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&temporary, path)) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

pub fn lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

pub fn ignored_name(name: &str) -> bool {
    const WRITE_PREFIX: &str = ".notepad-write-";
    [".DS_Store", "Thumbs.db", ".notepad"]
        .iter()
        .any(|skip| name.eq_ignore_ascii_case(skip))
        || name
            .get(..WRITE_PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(WRITE_PREFIX))
}

/// Descend regular directories and return their contents, excluding app state and system files.
pub fn walk(root: &Path, exclude: &[&str]) -> io::Result<Vec<(PathBuf, bool)>> {
    fn visit(
        root: &Path,
        relative: &Path,
        exclude: &[&str],
        entries: &mut Vec<(PathBuf, bool)>,
    ) -> io::Result<()> {
        let directory = root.join(relative);
        for entry in fs::read_dir(&directory).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", directory.display()))
        })? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if ignored_name(name)
                || (relative.as_os_str().is_empty()
                    && exclude.iter().any(|skip| name.eq_ignore_ascii_case(skip)))
            {
                continue;
            }
            let path = relative.join(name);
            let path_error = |error: io::Error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            };
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(path_error(error)),
            };
            if kind.is_file() || kind.is_dir() {
                checked_path(root, &path).map_err(path_error)?;
                if kind.is_dir() {
                    visit(root, &path, exclude, entries)?;
                }
                entries.push((path, kind.is_dir()));
            }
        }
        Ok(())
    }

    let mut entries = Vec::new();
    visit(root, Path::new(""), exclude, &mut entries)?;
    entries.sort_unstable();
    Ok(entries)
}
