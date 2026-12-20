use std::fs as disk;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::{canonical_id, fs, note_id, stem, Error, NoteId, Result, Vault};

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
    let id = vault.create_note_with_text("會議記錄", None, imported)?;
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
fn notebooks_rename_move_delete_and_merge() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let work = vault.create_notebook(" 工作 ")?;
    assert_eq!(work.title, "工作");
    for bad in ["", "  ", "工\n作"] {
        assert!(matches!(
            vault.create_notebook(bad),
            Err(Error::InvalidName(_))
        ));
    }
    let home = vault.create_notebook("Home")?;
    assert!(matches!(
        vault.create_notebook("hOME"),
        Err(Error::InvalidName(_))
    ));
    assert!(matches!(
        vault.rename_notebook(work.id, "HOME"),
        Err(Error::InvalidName(_))
    ));

    let id = vault.create_note("會議", Some(work.id))?;
    let path = vault.read_note(id)?.path;
    assert_eq!(path, PathBuf::from(format!("{id}.md")));
    assert_eq!(vault.read_note(id)?.notebook, work.id.to_string());
    assert!(matches!(
        vault.delete_notebook(work.id, &[]),
        Err(Error::NotEmpty(_))
    ));
    assert!(matches!(
        vault.create_note("x", Some(NoteId::generate())),
        Err(Error::Missing(_))
    ));

    // Renaming touches only the notebook file.
    let before = disk::read(vault.root().join(&path))?;
    assert_eq!(vault.rename_notebook(work.id, "專案")?.title, "專案");
    assert_eq!(disk::read(vault.root().join(&path))?, before);
    let titles: Vec<_> = vault
        .list_notebooks()?
        .into_iter()
        .map(|n| n.title)
        .collect();
    assert_eq!(titles, ["Home", "專案"]);

    vault.move_note(id, Some(home.id))?;
    assert_eq!(vault.read_note(id)?.path, path);
    assert_eq!(vault.read_note(id)?.notebook, home.id.to_string());
    vault.move_note(id, None)?;
    let note = vault.read_note(id)?;
    assert!(note.notebook.is_empty());
    assert!(!note.text.contains("notebook:"));
    vault.move_note(id, Some(work.id))?;

    // The trash keeps the notebook in front matter; a deleted notebook means 未分類.
    assert_eq!(vault.merge_notebook(work.id, home.id)?.id, home.id);
    assert!(matches!(
        vault.read_notebook(work.id),
        Err(Error::Missing(_))
    ));
    assert_eq!(vault.read_note(id)?.notebook, home.id.to_string());
    vault.delete_note(id)?;
    vault.delete_notebook(home.id, &[])?;
    vault.restore(id)?;
    assert_eq!(vault.read_note(id)?.notebook, home.id.to_string());
    assert!(vault.list_notebooks()?.is_empty());
    Ok(())
}

#[test]
fn deleting_a_notebook_trashes_only_confirmed_notes() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let notebook = vault.create_notebook("工作")?;
    let first = vault.create_note("一", Some(notebook.id))?;
    let second = vault.create_note("二", Some(notebook.id))?;
    // A note that arrived after confirmation blocks the whole deletion.
    assert!(matches!(
        vault.delete_notebook(notebook.id, &[first]),
        Err(Error::NotEmpty(_))
    ));
    assert!(vault.list_trash()?.is_empty());
    vault.delete_notebook(notebook.id, &[first, second, NoteId::generate()])?;
    assert_eq!(vault.list_trash()?.len(), 2);
    assert!(vault.list_notebooks()?.is_empty());
    Ok(())
}

#[test]
fn pinning_a_note_only_touches_its_pinned_line() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let id = NoteId::generate();
    let file = vault.root().join(format!("{id}.md"));
    let text = "---\ntitle:  '標題'\npinned: no # later\ntags: [a, b]\n---\n\n內文 pinned: true\n";
    disk::write(&file, text)?;

    vault.set_note_pinned(id, false)?;
    assert_eq!(disk::read_to_string(&file)?, text);
    vault.set_note_pinned(id, true)?;
    vault.set_note_pinned(id, true)?;
    assert_eq!(
        disk::read_to_string(&file)?,
        "---\ntitle:  '標題'\ntags: [a, b]\npinned: true\n---\n\n內文 pinned: true\n"
    );
    vault.save_note(id, "只有內文\n")?;
    assert!(vault.read_note(id)?.is_pinned);
    vault.set_note_pinned(id, false)?;
    assert!(!disk::read_to_string(&file)?.contains("pinned"));

    disk::write(&file, "# 外部筆記\n")?;
    vault.set_note_pinned(id, true)?;
    let note = vault.read_note(id)?;
    assert!(note.is_pinned && note.text.ends_with("---\n# 外部筆記\n"));
    assert_eq!(note.title, "外部筆記");
    Ok(())
}

#[test]
fn moving_a_note_only_touches_its_notebook_line() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let notebook = vault.create_notebook("工作")?;
    let path = Path::new("imported.md");
    let text =
        "---  \ntitle: \"Weekly\" # from calendar\ncreated: 2026-12-01T00:00:00Z\n...\nBody\n";
    disk::write(vault.root().join(path), text)?;
    let id = note_id(path);
    vault.move_note(id, Some(notebook.id))?;
    let moved = format!(
        "---  \ntitle: \"Weekly\" # from calendar\ncreated: 2026-12-01T00:00:00Z\nnotebook: \"{}\"\n...\nBody\n",
        notebook.id
    );
    assert_eq!(disk::read_to_string(vault.root().join(path))?, moved);
    vault.move_note(id, None)?;
    assert_eq!(disk::read_to_string(vault.root().join(path))?, text);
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
fn named_assets_are_sanitized_and_deduplicated() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let id = vault.create_note("圖片 🐹", None)?;
    let first = vault.add_asset_named(id, b"first", ".png", Some("  ...圖片 🐹  "))?;
    let second = vault.add_asset_named(id, b"second", "png", Some("圖片 🐹"))?;
    assert_eq!(first, format!("assets/{id}/圖片 🐹.png"));
    assert_eq!(second, format!("assets/{id}/圖片 🐹 2.png"));
    assert_eq!(disk::read(vault.root().join(&first))?.as_slice(), b"first");
    assert_eq!(
        disk::read(vault.root().join(&second))?.as_slice(),
        b"second"
    );

    let sanitized = vault.add_asset_named(id, b"image", "jpg", Some(" ../a\\b:c*?\u{0000} "))?;
    assert_eq!(sanitized, format!("assets/{id}/a b c.jpg"));
    let reserved = vault.add_asset_named(id, b"image", "jpg", Some("con.txt"))?;
    assert_eq!(reserved, format!("assets/{id}/_con.txt.jpg"));
    let reserved = vault.add_asset_named(id, b"image", "jpg", Some("LPT¹"))?;
    assert_eq!(reserved, format!("assets/{id}/_LPT¹.jpg"));
    for empty in ["", " .. / "] {
        let random = vault.add_asset_named(id, b"image", "png", Some(empty))?;
        assert!(canonical_id(stem(Path::new(&random))).is_some());
    }
    let long = vault.add_asset_named(id, b"image", "png", Some(&"a".repeat(100)))?;
    assert_eq!(stem(Path::new(&long)).chars().count(), 80);
    let case = vault.add_asset_named(id, b"image", "png", Some("A"))?;
    let duplicate = vault.add_asset_named(id, b"image", "PNG", Some("a"))?;
    assert_eq!(case, format!("assets/{id}/A.png"));
    assert_eq!(duplicate, format!("assets/{id}/a 2.PNG"));
    Ok(())
}

#[test]
fn trash_persists_deletion_time_restores_and_purges_on_open() -> Result<()> {
    let scratch = Scratch::new()?;
    let deleted_at = UNIX_EPOCH - Duration::from_millis(500);
    let boundary = deleted_at + Duration::from_secs(30 * 24 * 60 * 60);
    let vault = Vault::open_at(&scratch.0, deleted_at)?;
    let id = vault.create_note("會議", None)?;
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
fn purging_one_trashed_note_leaves_other_notes_and_images() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let first = vault.create_note("First", None)?;
    let second = vault.create_note("Second", None)?;
    let live = vault.create_note("Live", None)?;
    let bundled = vault.add_asset(first, b"bundled", "png")?;
    let unused = PathBuf::from(vault.add_asset(live, b"unused", "png")?);
    let image = canonical_id(stem(&unused)).unwrap();
    vault.trash_unused_images(&[unused])?;
    vault.delete_note(first)?;
    vault.delete_note(second)?;

    let before = vault.list_trash()?;
    for id in [live, image, NoteId::generate()] {
        assert!(matches!(vault.purge_note(id), Err(Error::Missing(missing)) if missing == id));
    }
    assert_eq!(vault.list_trash()?, before);
    assert_eq!(vault.read_note(live)?.title, "Live");

    vault.purge_note(first)?;
    assert!(matches!(vault.restore(first), Err(Error::Missing(id)) if id == first));
    assert!(!vault.root().join(format!(".trash/{first}.md")).exists());
    assert!(!vault.root().join(".trash").join(bundled).exists());
    assert!(vault
        .root()
        .join(format!(".trash/{first}.purged"))
        .is_file());
    assert_eq!(vault.list_trash()?.len(), 2);
    vault.restore(second)?;
    assert_eq!(vault.read_note(second)?.title, "Second");
    assert_eq!(vault.list_trash()?[0].id, image);
    Ok(())
}

#[test]
fn imported_note_with_assets_keeps_its_id_when_restored_to_root() -> Result<()> {
    let scratch = Scratch::new()?;
    let vault = Vault::open(&scratch.0)?;
    let folder = PathBuf::from("外部");
    disk::create_dir(vault.root().join(&folder))?;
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
    let id = vault.create_note("草稿", None)?;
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
    let owner = vault.create_note("圖片", None)?;
    let other = vault.create_note("引用", None)?;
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

#[test]
fn backup_holds_every_file_except_app_state() -> Result<()> {
    use std::io::Read;

    let scratch = Scratch::new()?;
    let vault = Vault::open(scratch.0.join("vault"))?;
    let id = vault.create_note_with_text("備份", None, "內容\n")?;
    let trashed = vault.create_note("Trashed", None)?;
    vault.delete_note(trashed)?;
    disk::create_dir(vault.root().join("工作"))?;
    disk::write(vault.root().join("工作/說明.md"), "說明\n")?;
    disk::write(vault.root().join("assets/photo.png"), b"image")?;

    let destination = scratch.0.join("backup.zip");
    disk::write(&destination, b"older backup")?;
    let count = vault.write_backup(&vault.backup_snapshot()?, &destination, 8 * 60 * 60)?;

    let mut zip = zip::ZipArchive::new(disk::File::open(&destination)?).unwrap();
    let names: Vec<_> = zip
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    assert_eq!(
        names.iter().filter(|name| !name.ends_with('/')).count(),
        count
    );
    for name in ["md", "meta"].map(|kind| format!(".trash/{trashed}.{kind}")) {
        assert!(names.contains(&name), "{name}");
    }
    assert!(names.iter().all(|name| !name.starts_with(".notepad")));
    for (name, expected) in [
        (format!("{id}.md"), vault.read_note(id)?.text.into_bytes()),
        ("工作/說明.md".into(), "說明\n".into()),
        ("assets/photo.png".into(), b"image".to_vec()),
    ] {
        let mut entry = zip.by_name(&name).unwrap();
        assert!(entry.last_modified().unwrap().year() > 1980);
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        assert_eq!(bytes, expected);
    }

    assert!(vault
        .write_backup(
            &vault.backup_snapshot()?,
            &vault.root().join("assets/backup.zip"),
            0
        )
        .is_err());
    // Neither attempt leaves a temporary file behind.
    assert_eq!(disk::read_dir(&scratch.0)?.count(), 2);
    Ok(())
}
