use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant, SystemTime};

use notepad_index::{Index, SyncState};
use notepad_vault::{canonical_id, NoteId, Vault};

use super::*;

const DEFAULT_DELETION_LIMIT: DeletionLimit = DeletionLimit {
    percent: 30,
    min_files: 1,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("notepad-ffi-test-{}", NoteId::generate()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn open(&self) -> Arc<NotepadCore> {
        NotepadCore::open(self.0.join("vault").to_str().unwrap().into()).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn conditional_save_preserves_changed_disk_content() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("筆記".into(), String::new()).unwrap();
    let original = core.read_note(note.id.clone()).unwrap().text;
    let saved = core
        .save_note_if_unchanged(note.id.clone(), "本機".into(), original.clone())
        .unwrap();
    assert!(saved.text.contains("本機"));
    assert!(core
        .save_note_if_unchanged(note.id.clone(), "舊內容".into(), original)
        .is_err());
    assert_eq!(core.read_note(note.id).unwrap().text, saved.text);
}

#[test]
fn note_lifecycle_updates_the_index_and_moves_assets_with_trash() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    assert_eq!(root, scratch.0.join("vault").canonicalize().unwrap());
    let vault = Vault::open(&root).unwrap();
    let index = Index::open(&vault).unwrap();

    let note = core.create_note("初稿".into(), String::new()).unwrap();
    let id = canonical_id(&note.id).unwrap();
    assert_eq!(note.path, format!("{id}.md"));
    assert_eq!(index.get(id).unwrap().unwrap().title, "初稿");
    assert_eq!(
        core.read_note(note.id.clone()).unwrap().summary.title,
        "初稿"
    );

    let saved = core.save_note(note.id.clone(), "正文\r\n".into()).unwrap();
    assert_eq!(saved.created, note.created);
    let saved_entry = index.get(id).unwrap().unwrap();
    assert_eq!(saved_entry.sync_state, SyncState::Modified);
    let document = core.read_note(note.id.clone()).unwrap();
    assert!(document.text.starts_with("---\ntitle: 初稿\n"));
    assert!(document.text.ends_with("---\n正文\n"));
    assert_eq!(saved.modified_unix, saved_entry.modified.div_euclid(1_000));

    let renamed = core.rename_note(note.id.clone(), "定稿".into()).unwrap();
    assert_eq!(renamed.id, note.id);
    assert_eq!(index.get(id).unwrap().unwrap().title, "定稿");
    let folder = core.create_folder(String::new(), "專案".into()).unwrap();
    let moved = core.move_note(note.id.clone(), folder.clone()).unwrap();
    assert_eq!(moved.folder, folder);
    assert_eq!(moved.path, format!("{folder}/{id}.md"));
    let filename = format!("{id}.md");
    assert_eq!(
        index.get(id).unwrap().unwrap().path,
        Path::new(&folder).join(&filename)
    );
    assert!(!root.join(&filename).exists());
    assert!(matches!(
        core.delete_folder(folder.clone()),
        Err(CoreError::InvalidInput { .. })
    ));
    let folder = core.rename_folder(folder, "專案:一".into()).unwrap();
    assert_eq!(folder, "專案_一");
    assert_eq!(
        index.get(id).unwrap().unwrap().path,
        Path::new(&folder).join(filename)
    );

    let asset = core
        .add_asset(note.id.clone(), vec![1, 2, 3], ".png".into())
        .unwrap();
    core.delete_note(note.id.clone()).unwrap();
    assert!(index.get(id).unwrap().is_none());
    assert!(!root.join(&asset).exists());
    assert!(matches!(
        core.read_note(note.id.clone()),
        Err(CoreError::NotFound { .. })
    ));
    let trash = core.list_trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, note.id);
    assert_eq!(trash[0].title, "定稿");
    assert_eq!(trash[0].original_folder, folder);

    core.delete_folder(folder).unwrap();
    let restored = core.restore_note(note.id.clone()).unwrap();
    assert_eq!(restored.id, note.id);
    assert_eq!(restored.title, "定稿");
    assert!(restored.folder.is_empty());
    assert!(index.get(id).unwrap().is_some());
    assert_eq!(fs::read(root.join(asset)).unwrap(), [1, 2, 3]);
    assert!(core.list_trash().unwrap().is_empty());
}

#[test]
fn tree_sorts_notes_and_includes_empty_folders() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let folder = core.create_folder(String::new(), "專案".into()).unwrap();
    core.create_folder(folder.clone(), "空".into()).unwrap();
    for (title, created) in [
        ("Alpha", "2026-12-01T18:00:00Z"),
        ("Beta", "2026-12-02T01:00:00+08:00"),
    ] {
        let note = core.create_note(title.into(), folder.clone()).unwrap();
        core.save_note(
            note.id,
            format!("---\ntitle: {title}\ncreated: {created}\n---\n"),
        )
        .unwrap();
    }

    let title_tree = core.tree(TreeOrder::Title).unwrap();
    assert!(title_tree.path.is_empty());
    assert_eq!(title_tree.folders.len(), 1);
    assert_eq!(title_tree.folders[0].path, folder);
    assert_eq!(title_tree.folders[0].folders[0].path, "專案/空");
    assert_eq!(title_tree.folders[0].notes[0].title, "Alpha");
    assert_eq!(title_tree.folders[0].notes[1].title, "Beta");

    let created_tree = core.tree(TreeOrder::Created).unwrap();
    assert_eq!(created_tree.folders[0].notes[0].title, "Beta");
    assert_eq!(created_tree.folders[0].notes[1].title, "Alpha");
}

#[test]
fn tree_sorts_by_newest_modification_then_title() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    let folder = core.create_folder(String::new(), "Zeta".into()).unwrap();
    core.create_folder(String::new(), "Alpha".into()).unwrap();
    for (name, title, seconds) in [
        ("first.md", "Zeta", 200),
        ("second.md", "Alpha", 100),
        ("third.md", "Beta", 200),
    ] {
        let path = root.join(&folder).join(name);
        fs::write(&path, format!("---\ntitle: {title}\n---\n")).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }

    let tree = core.tree(TreeOrder::Modified).unwrap();
    assert_eq!(tree.folders[0].name, "Alpha");
    assert_eq!(tree.folders[1].name, "Zeta");
    let titles: Vec<_> = tree.folders[1]
        .notes
        .iter()
        .map(|note| note.title.as_str())
        .collect();
    assert_eq!(titles, ["Beta", "Zeta", "Alpha"]);
}

#[test]
fn tree_refresh_updates_externally_changed_notes() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    let index = Index::open(&Vault::open(&root).unwrap()).unwrap();
    let note = core.create_note("初稿".into(), String::new()).unwrap();
    let id = canonical_id(&note.id).unwrap();
    index.mark_sync_state(id, SyncState::Synced).unwrap();
    let initial = index.get(id).unwrap().unwrap();
    let path = root.join(&note.path);
    let original = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();

    fs::write(&path, [0xff]).unwrap();
    file.set_modified(modified).unwrap();
    drop(core);
    let core = scratch.open();
    assert_eq!(core.tree(TreeOrder::Title).unwrap().notes[0].title, "初稿");
    assert_eq!(index.get(id).unwrap().unwrap(), initial);

    fs::write(&path, original).unwrap();
    file.set_modified(modified + Duration::from_secs(2))
        .unwrap();
    core.tree(TreeOrder::Title).unwrap();
    let touched = index.get(id).unwrap().unwrap();
    assert_ne!(touched.modified, initial.modified);
    assert_eq!(touched.content_hash, initial.content_hash);
    assert_eq!(touched.sync_state, SyncState::Synced);

    fs::write(&path, "---\ntitle: 修訂\nkanban: true\n---\n").unwrap();
    file.set_modified(modified + Duration::from_secs(4))
        .unwrap();
    drop(file);
    let tree = core.tree(TreeOrder::Title).unwrap();
    assert_eq!(tree.notes[0].title, "修訂");
    assert!(tree.notes[0].is_kanban);
    let edited = index.get(id).unwrap().unwrap();
    assert_ne!(edited.content_hash, initial.content_hash);
    assert_eq!(edited.sync_state, SyncState::Modified);

    index.mark_sync_state(id, SyncState::Synced).unwrap();
    let folder = core.create_folder(String::new(), "專案".into()).unwrap();
    let moved_path = Path::new(&folder).join(&note.path);
    fs::rename(path, root.join(&moved_path)).unwrap();
    let tree = core.tree(TreeOrder::Title).unwrap();
    assert!(tree.notes.is_empty());
    assert_eq!(tree.folders[0].notes[0].id, note.id);
    let moved = index.get(id).unwrap().unwrap();
    assert_eq!(moved.path, moved_path);
    assert_eq!(moved.content_hash, edited.content_hash);
    assert_eq!(moved.sync_state, SyncState::Modified);

    fs::remove_file(root.join(moved_path)).unwrap();
    let tree = core.tree(TreeOrder::Title).unwrap();
    assert!(tree.folders[0].notes.is_empty());
    assert!(index.get(id).unwrap().is_none());
}

#[test]
fn moving_imported_notes_preserves_names_and_rejects_orphaning_assets() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    let source = Path::new("外部.md");
    fs::write(root.join(source), "# 匯入\n").unwrap();
    let folder = core.create_folder(String::new(), "資料夾".into()).unwrap();
    let source_id = notepad_vault::note_id(source).to_string();

    let moved = core.move_note(source_id.clone(), folder.clone()).unwrap();
    assert_ne!(moved.id, source_id);
    assert_eq!(moved.path, "資料夾/外部.md");
    assert_eq!(
        core.read_note(moved.id.clone()).unwrap().summary.path,
        moved.path
    );
    assert_eq!(
        core.tree(TreeOrder::Title).unwrap().folders[0].notes[0].path,
        moved.path
    );
    assert!(root.join(&folder).join(source).is_file());
    assert!(matches!(
        core.read_note(source_id),
        Err(CoreError::NotFound { .. })
    ));

    let asset = core
        .add_asset(moved.id.clone(), vec![7], "png".into())
        .unwrap();
    assert!(matches!(
        core.move_note(moved.id, String::new()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.rename_folder(folder.clone(), "新資料夾".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    let parent = core.create_folder(String::new(), "目標".into()).unwrap();
    assert!(matches!(
        core.move_folder(folder.clone(), parent),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(root.join(folder).join(source).is_file());
    assert!(root.join(asset).is_file());
}

#[test]
fn moving_a_folder_rejects_cycles_and_collisions_and_refreshes_index() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    let index = Index::open(&Vault::open(&root).unwrap()).unwrap();
    let source = core.create_folder(String::new(), "Source".into()).unwrap();
    let child = core.create_folder(source.clone(), "子".into()).unwrap();
    let parent = core.create_folder(String::new(), "目標".into()).unwrap();
    let note = core.create_note("筆記".into(), child.clone()).unwrap();
    let id = canonical_id(&note.id).unwrap();
    let imported = format!("{child}/external.md");
    fs::write(root.join(&imported), "# 外部\n").unwrap();
    core.tree(TreeOrder::Title).unwrap();

    for new_parent in [&source, &child] {
        assert!(matches!(
            core.move_folder(source.clone(), new_parent.to_owned()),
            Err(CoreError::InvalidInput { .. })
        ));
    }
    let collision = core.create_folder(parent.clone(), "source".into()).unwrap();
    assert!(matches!(
        core.move_folder(source.clone(), parent.clone()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert_eq!(index.get(id).unwrap().unwrap().path, Path::new(&note.path));
    core.delete_folder(collision).unwrap();

    assert_eq!(
        core.move_folder(source.clone(), parent).unwrap(),
        "目標/Source"
    );
    assert!(!root.join(source).exists());
    let entry = index.get(id).unwrap().unwrap();
    assert_eq!(entry.path, Path::new("目標").join(&note.path));
    assert_eq!(entry.sync_state, SyncState::Modified);
    assert_eq!(
        core.read_note(note.id).unwrap().summary.path,
        format!("目標/{}", note.path)
    );
    let previous_id = notepad_vault::note_id(Path::new(&imported));
    assert!(index.get(previous_id).unwrap().is_none());
    let imported = Path::new("目標").join(imported);
    let imported_id = notepad_vault::note_id(&imported);
    assert_eq!(index.get(imported_id).unwrap().unwrap().path, imported);
}

#[test]
fn local_sync_propagates_a_note_between_cores() {
    let scratch = Scratch::new();
    let source = scratch.open();
    let destination = NotepadCore::open(scratch.0.join("other").to_str().unwrap().into()).unwrap();
    let target = || SyncTarget::LocalDir {
        path: scratch.0.join("remote").to_str().unwrap().into(),
    };
    let folder = source.create_folder(String::new(), "專案".into()).unwrap();
    let note = source.create_note("同步".into(), folder).unwrap();
    source
        .save_note(note.id.clone(), "同步內容\n".into())
        .unwrap();

    let uploaded = source
        .sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
        .unwrap();
    assert_eq!(uploaded.uploaded, 1);
    assert!(uploaded.finished_unix > 0);
    assert_eq!(
        destination
            .sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
            .unwrap()
            .downloaded,
        1
    );
    let document = destination.read_note(note.id).unwrap();
    assert_eq!(document.summary.path, note.path);
    assert!(document.text.ends_with("同步內容\n"));
}

#[test]
fn sync_now_requires_new_confirmation_for_different_deleted_paths() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let remote = scratch.0.join("remote");
    let target = || SyncTarget::LocalDir {
        path: remote.to_str().unwrap().into(),
    };
    let first = core.create_note("第一篇".into(), String::new()).unwrap();
    let second = core.create_note("第二篇".into(), String::new()).unwrap();
    core.sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
        .unwrap();

    let first_remote = remote.join(&first.path);
    let original = fs::read(&first_remote).unwrap();
    fs::remove_file(&first_remote).unwrap();
    let Err(CoreError::MassDeletion {
        deleted: 1,
        total: 2,
        local_missing: 0,
        remote_missing: 1,
        fingerprint,
        ..
    }) = core.sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
    else {
        panic!("expected a mass deletion");
    };

    fs::write(&first_remote, original).unwrap();
    fs::remove_file(remote.join(&second.path)).unwrap();
    let Err(CoreError::MassDeletion {
        deleted: 1,
        total: 2,
        local_missing: 0,
        remote_missing: 1,
        fingerprint: updated,
        ..
    }) = core.sync_now(
        target(),
        DeletionPolicy::Allow { fingerprint },
        DEFAULT_DELETION_LIMIT,
    )
    else {
        panic!("expected a new confirmation for the changed path");
    };
    assert_ne!(fingerprint, updated);
    let second_local = Path::new(&core.vault_path()).join(&second.path);
    assert!(second_local.is_file());

    let report = core
        .sync_now(
            target(),
            DeletionPolicy::Allow {
                fingerprint: updated,
            },
            DEFAULT_DELETION_LIMIT,
        )
        .unwrap();
    assert_eq!(report.deleted, 1);
    assert!(!second_local.exists());
    assert!(first_remote.is_file());
}

enum SyncEvent {
    Started(ThreadId),
    Finished(ThreadId, SyncReport),
    Failed(CoreError),
}

struct SyncObserver(mpsc::Sender<SyncEvent>);

impl SyncListener for SyncObserver {
    fn on_sync_started(&self) {
        let _ = self.0.send(SyncEvent::Started(thread::current().id()));
    }

    fn on_sync_finished(&self, report: SyncReport) {
        let _ = self
            .0
            .send(SyncEvent::Finished(thread::current().id(), report));
    }

    fn on_sync_failed(&self, error: CoreError) {
        let _ = self.0.send(SyncEvent::Failed(error));
    }
}

#[test]
fn triggering_auto_sync_calls_started_and_finished_on_the_worker() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("同步".into(), String::new()).unwrap();
    let remote = scratch.0.join("remote");
    let (sender, events) = mpsc::channel();
    core.start_auto_sync(
        SyncTarget::LocalDir {
            path: remote.to_str().unwrap().into(),
        },
        5,
        DeletionLimit {
            percent: 30,
            min_files: 2,
        },
        Box::new(SyncObserver(sender)),
    )
    .unwrap();
    core.trigger_sync();

    let timeout = Duration::from_secs(5);
    let SyncEvent::Started(worker) = events.recv_timeout(timeout).unwrap() else {
        panic!("the first callback must report sync started");
    };
    assert_ne!(worker, thread::current().id());
    match events.recv_timeout(timeout).unwrap() {
        SyncEvent::Finished(thread, report) => {
            assert_eq!(thread, worker);
            assert_eq!(report.uploaded, 1);
        }
        SyncEvent::Failed(error) => panic!("sync failed: {error}"),
        SyncEvent::Started(_) => panic!("sync started twice"),
    }

    fs::remove_file(remote.join(note.path)).unwrap();
    core.trigger_sync();
    assert!(matches!(
        events.recv_timeout(timeout).unwrap(),
        SyncEvent::Started(thread) if thread == worker
    ));
    assert!(matches!(
        events.recv_timeout(timeout).unwrap(),
        SyncEvent::Finished(thread, report) if thread == worker && report.deleted == 1
    ));
    core.stop_auto_sync();
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[test]
fn webdav_credentials_are_unsupported_without_a_platform_store() {
    let url = "https://example.invalid/dav/".to_owned();
    let username = "user".to_owned();
    assert!(matches!(
        store_webdav_password(url.clone(), username.clone(), "secret".into()),
        Err(CoreError::Unsupported { .. })
    ));
    assert!(!has_webdav_password(url.clone(), username.clone()));
    assert!(matches!(
        remove_webdav_password(url.clone(), username.clone()),
        Err(CoreError::Unsupported { .. })
    ));
    let scratch = Scratch::new();
    assert!(matches!(
        scratch.open().sync_now(
            SyncTarget::WebDav { url, username },
            DeletionPolicy::Ask,
            DEFAULT_DELETION_LIMIT,
        ),
        Err(CoreError::Unsupported { .. })
    ));
}

#[test]
fn webdav_authentication_errors_are_reported_as_auth() {
    for detail in [
        "authentication failed (401 Unauthorized)",
        "access forbidden (403 Forbidden)",
    ] {
        let error = notepad_sync::Error::Auth(format!("PROPFIND /dav/: {detail}"));
        assert!(matches!(CoreError::from(error), CoreError::Auth { .. }));
    }
    let error =
        notepad_sync::Error::WebDav("PROPFIND /dav/: resource not found (404 Not Found)".into());
    assert!(matches!(CoreError::from(error), CoreError::Sync { .. }));
}

struct VaultObserver(mpsc::Sender<Vec<String>>);

impl VaultListener for VaultObserver {
    fn on_vault_changed(&self, paths: Vec<String>) {
        let _ = self.0.send(paths);
    }
}

#[test]
fn watching_reports_relative_paths_and_ignores_vault_state() {
    let scratch = Scratch::new();
    let core = scratch.open();
    core.create_folder(String::new(), "Folder".into()).unwrap();
    let root = PathBuf::from(core.vault_path());
    let (sender, changes) = mpsc::channel();
    core.start_watching(Box::new(VaultObserver(sender)))
        .unwrap();
    fs::write(root.join(".notepad/ignored.txt"), "private").unwrap();
    fs::write(root.join("Folder/external.md"), "# 外部\n").unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let paths = changes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        assert!(paths.iter().all(|path| !path.starts_with(".notepad")));
        if paths.iter().any(|path| path == "Folder/external.md") {
            break;
        }
    }
    core.stop_watching();
}

#[test]
fn image_cleanup_checks_references_and_trash_counts_expired_items() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let root = PathBuf::from(core.vault_path());
    let note = core.create_note("圖片".into(), String::new()).unwrap();
    let source = scratch.0.join("source.png");
    fs::write(&source, [1, 2, 3]).unwrap();
    let used = core
        .add_asset_from_path(note.id.clone(), source.to_str().unwrap().into())
        .unwrap();
    let unused = core
        .add_asset(note.id.clone(), vec![4], "png".into())
        .unwrap();
    core.save_note(note.id, format!("![圖片]({used})\n"))
        .unwrap();
    assert_eq!(core.unused_images().unwrap(), vec![unused.clone()]);
    assert!(matches!(
        core.trash_unused_images(vec![used.clone()]),
        Err(CoreError::InvalidInput { .. })
    ));
    core.trash_unused_images(vec![unused.clone()]).unwrap();
    assert!(root.join(used).is_file());
    assert!(!root.join(unused).exists());
    assert!(core.list_trash().unwrap().is_empty());

    let vault = Vault::open(&root).unwrap();
    let old_note = vault.create_note("舊筆記", "").unwrap();
    vault
        .delete_note_at(
            old_note,
            SystemTime::now() - Duration::from_secs(31 * 86_400),
        )
        .unwrap();
    assert_eq!(core.purge_trash().unwrap(), 1);
    assert_eq!(core.empty_trash().unwrap(), 1);
    assert_eq!(core.empty_trash().unwrap(), 0);
}

#[test]
fn conflicts_match_the_date_pattern_and_find_the_original() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let folder = core.create_folder(String::new(), "專案".into()).unwrap();
    core.create_note("會議".into(), String::new()).unwrap();
    let original = core.create_note("會議".into(), folder.clone()).unwrap();
    let copy = core
        .create_note("會議 (衝突 2026-12-02)".into(), folder.clone())
        .unwrap();
    let orphan = core
        .create_note("已刪除 (衝突 2026-12-02)".into(), folder.clone())
        .unwrap();
    core.create_note("會議 (衝突 2026-1-2)".into(), folder)
        .unwrap();

    let conflicts = core.conflicts().unwrap();
    assert_eq!(conflicts.len(), 2);
    let conflict = conflicts
        .iter()
        .find(|item| item.copy.id == copy.id)
        .unwrap();
    assert_eq!(conflict.original.as_ref().unwrap().id, original.id);
    let conflict = conflicts
        .iter()
        .find(|item| item.copy.id == orphan.id)
        .unwrap();
    assert!(conflict.original.is_none());
}

#[test]
fn highlight_keeps_utf16_offsets_and_resolves_editor_styles() {
    let result = highlight(
        "中😀 **文😀**\n\n```rust\nfn main() {}\n```\n".into(),
        "nord-dark".into(),
    );
    let editor = &crate::preview::theme_by_id("nord-dark").editor;
    let strong = result
        .spans
        .iter()
        .find(|span| span.kind == SpanKind::Strong)
        .unwrap();
    assert_eq!((strong.start, strong.end), (6, 9));
    assert!(strong.bold);
    assert_eq!(strong.color.as_deref(), Some(editor.strong.as_str()));
    assert!(result.spans.iter().any(|span| {
        span.kind == SpanKind::CodeToken
            && span.monospace
            && span.color.as_ref().is_some_and(|color| color.len() == 7)
    }));
    assert_eq!(result.code_boxes[0].language.as_deref(), Some("rust"));
    assert_eq!(result.code_boxes[0].background, editor.code_block_bg);
    assert_eq!(result.code_boxes[0].border, editor.code_block_border);
}

#[test]
fn highlight_exposes_code_box_content_and_closing_fence_offsets() {
    for (doc, expected) in [
        ("```\ncode\n```\n", (4, 9, Some(9))),
        ("```\n```\n", (4, 4, Some(4))),
        ("```\ncode", (4, 8, None)),
        ("~~~\ncode\n~~~  \n", (4, 9, Some(9))),
        ("````\n```\n`````\n", (5, 9, Some(9))),
        ("> ```\n> code\n> ```\n", (6, 13, Some(15))),
        ("- ```\n  code\n   ```\n", (6, 13, Some(16))),
        ("前😀\r\n\r\n```\r\n中😀\r\n```\r\n", (12, 17, Some(17))),
    ] {
        let result = highlight(doc.into(), "nord-dark".into());
        assert_eq!(result.code_boxes.len(), 1, "{doc:?}");
        let cb = &result.code_boxes[0];
        assert_eq!(
            (cb.content_start, cb.content_end, cb.closing_fence_start),
            expected,
            "{doc:?}"
        );
    }
}

fn apply_edit(text: &str, edit: &TextEdit) -> String {
    let start = notepad_format::utf16_to_utf8(text, edit.start);
    let end = notepad_format::utf16_to_utf8(text, edit.end);
    let mut text = text.to_owned();
    text.replace_range(start..end, &edit.new_text);
    text
}

#[test]
fn bold_round_trips_with_a_utf16_selection() {
    let text = "中😀";
    let add = apply_format(text.into(), 0, 3, FormatCommand::Bold);
    let bold = apply_edit(text, &add);
    assert_eq!(bold, "**中😀**");
    assert_eq!((add.sel_start, add.sel_end), (2, 5));
    assert!(format_state(bold.clone(), 3).bold);

    let remove = apply_format(
        bold.clone(),
        add.sel_start,
        add.sel_end,
        FormatCommand::Bold,
    );
    assert_eq!(apply_edit(&bold, &remove), text);
    assert_eq!((remove.sel_start, remove.sel_end), (0, 3));
}

#[test]
fn preview_and_palette_use_the_resolved_theme() {
    let theme = resolve_theme("nord".into(), true);
    assert_eq!(theme, "nord-dark");
    let themes = list_themes();
    assert!(themes.iter().any(|item| item.id == theme && item.dark));
    assert_eq!(resolve_theme("missing".into(), true), "default-dark");
    assert_eq!(resolve_theme("missing".into(), false), "default-light");

    let preview = render_preview(
        "---\ntitle: hidden\n---\n```rust\nfn main() {}\n```\n".into(),
        theme.clone(),
    );
    assert!(preview
        .body_html
        .contains("class=\"codebox\" data-lang=\"rust\""));
    assert!(!preview.body_html.contains("title: hidden"));
    assert_eq!(preview.data_theme, "dark");
    assert!(preview.theme_css.contains("--code-bg:"));
    let palette = editor_colors(theme);
    let editor = &crate::preview::theme_by_id("nord-dark").editor;
    assert_eq!(palette.background, editor.background);
    assert_eq!(palette.cursor, editor.caret);
}

#[test]
fn word_stats_range_uses_utf16_and_excludes_front_matter() {
    let text = "---\ntitle: skip\n---\n中😀 English";
    let body_start = notepad_stats::front_matter_end_byte(text) as u32;
    let range = word_stats_range(text.into(), 0, body_start + 3);
    assert_eq!(
        (range.total, range.cjk, range.words, range.chars),
        (1, 1, 0, 2)
    );
    let whole = word_stats(text.into());
    assert_eq!((whole.total, whole.cjk, whole.words), (2, 1, 1));
    assert!(list_languages()
        .iter()
        .any(|item| item.name == "Rust" && item.token == "rs"));
}

#[test]
fn boards_create_resolve_note_links_and_appear_in_the_tree() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let board = core
        .create_board("看板".into(), String::new(), Vec::new())
        .unwrap();
    let document = core.read_note(board.id.clone()).unwrap();
    assert!(board.is_kanban);
    assert!(document.summary.is_kanban);
    assert_eq!(document.summary.title, "看板");
    assert!(!document.summary.created.is_empty());
    assert!(document.text.contains("kanban: true\n"));
    assert!(document.text.contains("created: "));
    let parsed = kanban_parse(document.text.clone()).unwrap();
    let columns: Vec<_> = parsed
        .columns
        .iter()
        .map(|column| column.title.as_str())
        .collect();
    assert_eq!(columns, ["待辦", "進行中", "完成"]);

    let folder = core
        .create_folder(String::new(), "規格 (第一版)".into())
        .unwrap();
    let note = core
        .create_note(r"登入 [規格] \ 草案".into(), folder)
        .unwrap();
    let link = core.note_link(note.id.clone()).unwrap();
    assert!(link.starts_with(r"[登入 \[規格\] \\ 草案]("));
    let text = kanban_add_card(document.text, 0, link).unwrap();
    let parsed = kanban_parse(text.clone()).unwrap();
    let card = &parsed.columns[0].cards[0];
    assert_eq!(card.links.len(), 1);
    let href = &card.links[0];
    assert!(href.starts_with("%E8%A6%8F%E6%A0%BC%20%28%E7%AC%AC%E4%B8%80%E7%89%88%29/"));
    assert_eq!(core.resolve_note_link(href.clone()).unwrap().id, note.id);
    assert_eq!(
        core.resolve_note_link(format!("vault://{href}?mode=preview#heading"))
            .unwrap()
            .id,
        note.id
    );
    for invalid in [
        format!("/{href}"),
        format!("%2e%2e/{href}"),
        format!("https://{href}"),
        format!("https%3A//{href}"),
        format!(".trash/{href}"),
        "missing.md".into(),
        "%FF.md".into(),
    ] {
        assert!(core.resolve_note_link(invalid).is_none());
    }

    core.save_note(board.id.clone(), text).unwrap();
    let tree = core.tree(TreeOrder::Title).unwrap();
    assert_eq!(tree.notes.len(), 1);
    assert_eq!(tree.notes[0].id, board.id);
    assert!(tree.notes[0].is_kanban);
    assert_eq!(tree.folders[0].notes.len(), 1);
    assert_eq!(tree.folders[0].notes[0].id, note.id);
    assert!(!tree.folders[0].notes[0].is_kanban);
}

#[test]
fn boards_create_custom_columns_and_reject_invalid_titles() {
    let scratch = Scratch::new();
    let core = scratch.open();
    for title in [" \t", "甲\n乙"] {
        assert!(matches!(
            core.create_board("無效看板".into(), String::new(), vec![title.into()]),
            Err(CoreError::InvalidInput { .. })
        ));
    }
    let board = core
        .create_board(
            "看板".into(),
            String::new(),
            vec![" 排程 ".into(), "已發佈".into()],
        )
        .unwrap();
    let document = core.read_note(board.id).unwrap();
    let parsed = kanban_parse(document.text).unwrap();
    let titles: Vec<_> = parsed
        .columns
        .iter()
        .map(|column| column.title.as_str())
        .collect();
    assert_eq!(titles, ["排程", "已發佈"]);
    assert_eq!(core.tree(TreeOrder::Title).unwrap().notes.len(), 1);
}
