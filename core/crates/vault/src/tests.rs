use std::fs as disk;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::{canonical_id, fs, note_id, sanitize_folder_name, stem, Error, NoteId, Result, Vault};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("notepad-vault-test-{}", NoteId::generate()));
        disk::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = disk::remove_dir_all(&self.0);
    }
}

#[test]
fn note_title_and_creation_date_survive_edits() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let imported = "\u{feff}---\r\ncreated: 2000-01-01T00:00:00Z\r\ncreated: 2000-01-02T00:00:00Z\r\ntags: [工作]\r\n---\r\n初稿\r\n";
    let id = vault.create_note_with_text("會議記錄", "", imported)?;
    let note = vault.read_note(id)?;
    assert_eq!(note.path, PathBuf::from(format!("{id}.md")));
    assert_eq!(canonical_id(stem(&note.path)), Some(id));
    assert_eq!(note.title, "會議記錄");
    assert!(note.text.contains("\ntitle: 會議記錄\n"));
    assert_eq!(note.text.matches("\ncreated: ").count(), 1);
    assert!(!note.created.starts_with("2000-01-"));
    assert!(note.created.ends_with('Z'));
    assert!(note.text.ends_with("---\n初稿\n"));

    let title = "會議: \"第二版\"與 '待辦'";
    vault.rename_note(id, title)?;
    vault.save_note(id, "\u{feff}新稿\r\n下一行\r結尾")?;
    let saved = vault.read_note(id)?;
    assert_eq!(saved.title, title);
    assert_eq!(saved.created, note.created);
    assert_eq!(saved.path, note.path);
    assert!(saved.text.contains("\ntags: [工作]\n"));
    assert!(saved.text.ends_with("---\n新稿\n下一行\n結尾"));
    assert_eq!(
        disk::read(vault.root().join(&saved.path))?.as_slice(),
        saved.text.as_bytes()
    );
    vault.rename_note(id, "true")?;
    let saved = vault.read_note(id)?;
    assert_eq!(saved.title, "true");
    assert!(saved.text.contains("\ntitle: \"true\"\n"));
    Ok(())
}

#[test]
fn external_markdown_gets_metadata_on_first_save() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let path = Path::new("從外部匯入.md");
    let imported = "\u{feff}```text\r\n# 忽略\r\n```\r\n#\t真正標題 ##\r\n";
    disk::write(vault.root().join(path), imported)?;
    let id = note_id(path);
    let note = vault.read_note(id)?;
    assert_eq!(note.title, "真正標題");
    assert_eq!(disk::read_to_string(vault.root().join(path))?, imported);

    vault.save_note(id, &note.text)?;
    let saved = vault.read_note(id)?;
    assert_eq!(saved.created, note.created);
    assert!(saved.text.starts_with("---\ntitle: 真正標題\ncreated: "));
    assert_eq!(saved.path, path);

    let untitled = Path::new("檔名標題.md");
    disk::write(vault.root().join(untitled), "正文")?;
    assert_eq!(vault.read_note(note_id(untitled))?.title, "檔名標題");
    Ok(())
}

#[test]
fn folder_names_are_portable_and_unique() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    for (raw, expected) in [
        ("專案: \"附件\". ", "專案_ _附件_"),
        ("cOn.txt", "_cOn.txt"),
        ("COM¹", "_COM¹"),
        ("LPT9.備份", "_LPT9.備份"),
        ("...", "_"),
    ] {
        assert_eq!(sanitize_folder_name(raw), expected);
    }
    let folder = vault.create_folder("", "Project")?;
    assert!(matches!(
        vault.create_folder("", "pRoJeCt. "),
        Err(Error::Exists(_))
    ));
    assert!(matches!(
        vault.create_folder("", "ASSETS"),
        Err(Error::InvalidPath(_))
    ));
    let nested = vault.create_folder(&folder, "assets")?;
    let id = vault.create_note("內部筆記", &nested)?;
    vault.delete_note(id)?;
    assert_eq!(vault.restore(id)?, nested.join(format!("{id}.md")));
    Ok(())
}

#[test]
fn failed_atomic_write_cleans_up_its_temporary_file() -> Result<()> {
    let scratch = Scratch::new()?;
    let directory = scratch.0.join("destination");
    disk::create_dir(&directory)?;
    assert!(fs::atomic_write(&directory, b"replacement").is_err());
    assert!(directory.is_dir());
    assert_eq!(disk::read_dir(&scratch.0)?.count(), 1);
    Ok(())
}

#[test]
fn trash_persists_deletion_time_restores_and_purges_on_open() -> Result<()> {
    let scratch = Scratch::new()?;
    let deleted_at = UNIX_EPOCH - Duration::from_millis(500);
    let boundary = deleted_at + Duration::from_secs(30 * 24 * 60 * 60);
    let vault = Vault::open_at(&scratch.0, deleted_at)?;
    let folder = vault.create_folder("", "專案")?;
    let id = vault.create_note("會議", &folder)?;
    let asset = vault.add_asset(id, b"image", ".png")?;
    let original = vault.read_note(id)?.path;
    vault.delete_note_at(id, deleted_at)?;
    assert!(matches!(vault.read_note(id), Err(Error::Missing(_))));
    assert!(!vault.root().join(&asset).exists());
    assert!(vault.root().join(".trash").join(&asset).is_file());

    let vault = Vault::open_at(&scratch.0, boundary)?;
    let items = vault.list_trash()?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].original_path, original);
    assert_eq!(items[0].deleted_at, deleted_at);
    assert_eq!(vault.purge_trash(deleted_at - Duration::from_secs(1))?, 0);
    disk::remove_dir(vault.root().join(folder))?;
    assert_eq!(vault.restore(id)?, PathBuf::from(format!("{id}.md")));
    assert_eq!(disk::read(vault.root().join(&asset))?.as_slice(), b"image");
    vault.delete_note_at(id, deleted_at)?;

    let vault = Vault::open_at(&scratch.0, boundary + Duration::from_nanos(1))?;
    assert!(vault.list_trash()?.is_empty());
    assert!(!vault.root().join(format!(".trash/{id}.md")).exists());
    assert!(!vault.root().join(".trash").join(asset).exists());
    Ok(())
}

#[test]
fn imported_note_with_assets_keeps_its_id_when_restored_to_root() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let folder = vault.create_folder("", "外部")?;
    let original = folder.join("舊筆記.md");
    disk::write(vault.root().join(&original), "舊正文\n")?;
    let id = note_id(&original);
    let asset = vault.add_asset(id, b"image", "png")?;
    vault.delete_note(id)?;
    disk::remove_dir(vault.root().join(folder))?;
    assert_eq!(vault.restore(id)?, PathBuf::from(format!("{id}.md")));
    assert_eq!(vault.read_note(id)?.title, "舊筆記");
    assert_eq!(vault.unused_images()?, vec![PathBuf::from(asset)]);
    Ok(())
}

#[test]
fn reopening_finishes_an_interrupted_trash_move() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open_at(&scratch.0, UNIX_EPOCH)?;
    let id = vault.create_note("草稿", "")?;
    let original = format!("{id}.md");
    let payload = format!(".trash/{original}");
    let journal = vault.root().join(".notepad/trash-operation");
    disk::write(
        &journal,
        format!("move\t{original}\t{payload}\nwrite\t.trash/{id}.meta\t0\t0\tnote\t{original}\n",),
    )?;
    disk::rename(vault.root().join(&original), vault.root().join(&payload))?;

    let vault = Vault::open_at(&scratch.0, UNIX_EPOCH)?;
    assert!(!journal.exists());
    assert_eq!(vault.list_trash()?[0].id, id);
    assert_eq!(vault.restore(id)?, PathBuf::from(original));
    assert_eq!(vault.read_note(id)?.title, "草稿");
    Ok(())
}

#[test]
fn image_cleanup_respects_references_and_images_can_be_restored_first() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let owner = vault.create_note("圖片", "")?;
    let other = vault.create_note("引用", "")?;
    let markdown = vault.add_asset(owner, b"markdown", "png")?;
    let html = vault.add_asset(owner, b"html", "jpg")?;
    let attachment = vault.add_asset(owner, b"attachment", "pdf")?;
    let unused = PathBuf::from(vault.add_asset(owner, b"unused", "png")?);
    let image = canonical_id(stem(&unused)).unwrap();
    let encoded = markdown.replacen("assets/", "assets%2F./", 1);
    vault.save_note(other, &format!(
        "![引用][圖片]\n\n[圖片]: vault://{encoded}?size=2#view\n\n<img src=\"{html}\">\n\n`![程式碼]({})`",
        super::portable_path(&unused),
    ))?;

    assert_eq!(vault.unused_images()?, vec![unused.clone()]);
    assert!(vault
        .trash_unused_images(&[unused.clone(), PathBuf::from(markdown)])
        .is_err());
    assert!(vault.root().join(&unused).is_file());
    vault.trash_unused_images(std::slice::from_ref(&unused))?;
    assert!(vault.list_trash()?[0].is_image);
    vault.delete_note(owner)?;
    assert_eq!(vault.restore(image)?, Path::new(".trash").join(&unused));
    vault.restore(owner)?;
    assert_eq!(
        disk::read(vault.root().join(&unused))?.as_slice(),
        b"unused"
    );
    assert!(vault.root().join(attachment).is_file());
    assert_eq!(vault.unused_images()?, vec![unused]);
    Ok(())
}

#[test]
fn imported_metadata_delimiters_survive_save_and_rename() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let path = Path::new("import.md");
    for closing in ["...", "...  ", "---\t"] {
        let text = format!(
            "---  \ntitle: Original\ncreated: 2026-12-01T00:00:00Z\ntags: [work]\n{closing}\nBody\n"
        );
        disk::write(vault.root().join(path), &text)?;
        let id = note_id(path);
        assert_eq!(vault.read_note(id)?.title, "Original");
        vault.save_note(id, &text)?;
        vault.rename_note(id, "Renamed")?;
        let note = vault.read_note(id)?;
        assert_eq!(note.title, "Renamed");
        assert_eq!(note.created, "2026-12-01T00:00:00Z");
        assert_eq!(note.text.matches("title:").count(), 1);
        assert!(note.text.contains("tags: [work]\n"));
        assert!(note.text.ends_with("---\nBody\n"));
    }
    Ok(())
}
