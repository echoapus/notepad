use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Barrier};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant, SystemTime};

use notepad_index::{Index, SyncState};
use notepad_vault::{canonical_id, NoteId, Vault};

use super::*;

const DEFAULT_DELETION_LIMIT: DeletionLimit = DeletionLimit {
    percent: 30,
    min_files: 1,
};

#[test]
fn html_paste_converts_web_content_to_markdown() {
    let markdown = |html: &str| html_to_markdown(html.into());
    assert_eq!(markdown("<h2>標題</h2>"), "## 標題");
    assert_eq!(markdown("<b>bold</b> <i>italic</i>"), "**bold** *italic*");
    assert_eq!(
        markdown(r#"<a href="https://example.com">連結</a>"#),
        "[連結](https://example.com)"
    );
    assert_eq!(
        markdown(r#"<img src="https://example.com/cat.png" alt="貓">"#),
        "![貓](https://example.com/cat.png)"
    );
    let lists = markdown("<ul><li>outer<ul><li>inner</li></ul></li></ul><ol><li>first</li></ol>");
    assert!(lists.contains("outer"));
    assert!(lists
        .lines()
        .any(|line| { line.starts_with("    ") && line.contains('*') && line.contains("inner") }));
    assert!(lists.contains("1.") && lists.contains("first"));
    assert_eq!(markdown("<code>inline</code>"), "`inline`");
    assert_eq!(markdown("<pre><code>block</code></pre>"), "```\nblock\n```");
    assert_eq!(markdown("<blockquote>引用</blockquote>"), "> 引用");
    let table = markdown("<table><tr><th>Name</th></tr><tr><td>貓</td></tr></table>");
    assert!(table.contains("| Name") && table.contains("| 貓") && table.contains("---"));
    let headerless = markdown("<table><tr><td>甲</td><td>乙</td></tr></table>");
    assert!(
        headerless.contains('甲') && headerless.contains('乙') && !headerless.contains("<table")
    );
    assert_eq!(
        markdown("<script>bad()</script><style>bad{}</style><p>中文日本語</p>"),
        "中文日本語"
    );
    assert!(markdown("<script>bad()</script>").is_empty());
    let too_deep = format!("{}text{}", "<div>".repeat(257), "</div>".repeat(257));
    assert!(html_to_markdown(too_deep).is_empty());
}

#[test]
fn body_start_matches_front_matter_highlighting_in_utf16() {
    for (header, ending) in [
        ("---\ntitle: 甲😀\n---\n", "\n"),
        ("--- \r\ntitle: 甲😀\r\n...\t\r\n", "\r\n"),
        ("---\ntitle: 甲😀\n---", ""),
    ] {
        let body = if ending.is_empty() { "" } else { "\n# Body" };
        let text = format!("{header}{body}");
        assert_eq!(
            body_start_utf16(text.clone()),
            count_u32(header.encode_utf16().count())
        );
        let visible = header.strip_suffix(ending).unwrap();
        let result = highlight(text, "default-light".into());
        assert!(result.spans.iter().any(|span| {
            span.kind == SpanKind::FrontMatter
                && span.end == count_u32(visible.encode_utf16().count())
        }));
    }
    for text in ["", "# Body", "---\nmissing close", "x\n---\n---", "---"] {
        assert_eq!(body_start_utf16(text.into()), 0);
    }
}

#[test]
fn note_text_merge_reports_clean_conflict_and_identical_edits() {
    let clean = merge_note_text(
        "A\nB\nC\n".into(),
        "A local\nB\nC\n".into(),
        "A\nB\nC remote\n".into(),
    );
    assert!(!clean.conflicted);
    assert_eq!(clean.text, "A local\nB\nC remote\n");

    let conflict = merge_note_text("A\n".into(), "local\n".into(), "remote\n".into());
    assert!(conflict.conflicted);
    assert!(conflict.text.contains("local"));
    assert!(conflict.text.contains("remote"));

    let identical = merge_note_text("A\n".into(), "same\r\n".into(), "same\n".into());
    assert!(!identical.conflicted);
    assert_eq!(identical.text, "same\n");
}

#[test]
fn sync_waits_for_note_save_gate() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let gate = core.sync_note_gate.clone();
    let guard = gate.lock().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        started_tx.send(()).unwrap();
        let result = core.sync_now(
            SyncTarget::None,
            DeletionPolicy::Ask,
            DEFAULT_DELETION_LIMIT,
        );
        done_tx.send(result.is_ok()).unwrap();
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(done_rx.recv_timeout(Duration::from_millis(20)).is_err());
    drop(guard);
    assert!(done_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    worker.join().unwrap();
}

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
fn conditional_body_save_preserves_existing_header_bytes() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("Title".into(), String::new()).unwrap();
    let path = scratch.0.join("vault").join(note.path);
    let header = format!(
        "---\ntitle:  'Title'\ncreated: {}\ncustom: 甲😀\n...\t",
        note.created
    );
    fs::write(&path, &header).unwrap();
    let text = format!("{header}\nBody\n");

    let saved = core
        .save_note_if_unchanged(note.id, text.clone(), header)
        .unwrap();
    assert_eq!(saved.text, text);
    assert_eq!(fs::read(&path).unwrap().as_slice(), text.as_bytes());
}

#[test]
fn purge_trashed_note_rejects_active_and_missing_ids() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let first = core.create_note("First".into(), String::new()).unwrap();
    let second = core.create_note("Second".into(), String::new()).unwrap();
    let live = core.create_note("Live".into(), String::new()).unwrap();
    core.delete_note(first.id.clone()).unwrap();
    core.delete_note(second.id.clone()).unwrap();

    for id in [live.id.clone(), NoteId::generate().to_string()] {
        assert!(matches!(
            core.purge_trashed_note(id),
            Err(CoreError::NotFound { .. })
        ));
    }
    assert_eq!(core.read_note(live.id).unwrap().summary.title, "Live");
    assert_eq!(core.list_trash().unwrap().len(), 2);

    core.purge_trashed_note(first.id.clone()).unwrap();
    assert!(matches!(
        core.restore_note(first.id),
        Err(CoreError::NotFound { .. })
    ));
    let trash = core.list_trash().unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].id, second.id);
    assert_eq!(core.restore_note(second.id).unwrap().title, "Second");
    assert!(core.list_trash().unwrap().is_empty());
}

#[test]
fn pinned_notes_are_listed_first() {
    let scratch = Scratch::new();
    let core = scratch.open();
    core.create_note("A".into(), String::new()).unwrap();
    let note = core.create_note("B".into(), String::new()).unwrap();
    assert!(!note.is_pinned);
    assert!(
        core.set_note_pinned(note.id.clone(), true)
            .unwrap()
            .is_pinned
    );
    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert!(notes[0].id == note.id && notes[0].is_pinned);
    assert!(
        !core
            .set_note_pinned(note.id.clone(), false)
            .unwrap()
            .is_pinned
    );
    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert_eq!(notes[0].title, "A");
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
    let notebook = core.create_notebook("專案".into()).unwrap();
    let moved = core
        .move_note(note.id.clone(), notebook.id.clone())
        .unwrap();
    assert_eq!(moved.notebook, notebook.id);
    let filename = format!("{id}.md");
    assert_eq!(moved.path, filename);
    assert_eq!(index.get(id).unwrap().unwrap().notebook, notebook.id);
    assert!(matches!(
        core.delete_notebook(notebook.id.clone(), Vec::new()),
        Err(CoreError::InvalidInput { .. })
    ));
    let renamed = core
        .rename_notebook(notebook.id.clone(), "專案一".into())
        .unwrap();
    assert_eq!((renamed.title.as_str(), renamed.note_count), ("專案一", 1));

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
    assert_eq!(trash[0].original_notebook, notebook.id);

    core.delete_notebook(notebook.id, Vec::new()).unwrap();
    assert!(core.list_trash().unwrap()[0].original_notebook.is_empty());
    let restored = core.restore_note(note.id.clone()).unwrap();
    assert_eq!(restored.id, note.id);
    assert_eq!(restored.title, "定稿");
    assert!(restored.notebook.is_empty());
    assert!(index.get(id).unwrap().is_some());
    assert_eq!(fs::read(root.join(asset)).unwrap(), [1, 2, 3]);
    assert!(core.list_trash().unwrap().is_empty());
}

#[test]
fn notebooks_group_notes_and_merge() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let work = core.create_notebook("工作".into()).unwrap();
    let empty = core.create_notebook("空".into()).unwrap();
    assert!(matches!(
        core.create_notebook("工作".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        core.create_note("x".into(), "bad".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    for (title, created) in [
        ("Alpha", "2026-12-01T18:00:00Z"),
        ("Beta", "2026-12-02T01:00:00+08:00"),
    ] {
        let note = core.create_note(title.into(), work.id.clone()).unwrap();
        assert_eq!(note.notebook, work.id);
        core.save_note(
            note.id,
            format!(
                "---\ntitle: {title}\ncreated: {created}\nnotebook: {}\n---\n",
                work.id
            ),
        )
        .unwrap();
    }
    core.create_note("Loose".into(), String::new()).unwrap();

    let notebooks = core.list_vault(TreeOrder::Title).unwrap().notebooks;
    let counts: Vec<_> = notebooks
        .iter()
        .map(|n| (n.title.as_str(), n.note_count))
        .collect();
    assert_eq!(counts, [("工作", 2), ("空", 0)]);
    let titles = |order| -> Vec<(String, String)> {
        core.list_vault(order)
            .unwrap()
            .notes
            .into_iter()
            .map(|n| (n.title, n.notebook))
            .collect()
    };
    let expected = |names: [&str; 3]| -> Vec<(String, String)> {
        names
            .iter()
            .map(|t| {
                (
                    t.to_string(),
                    if *t == "Loose" {
                        String::new()
                    } else {
                        work.id.clone()
                    },
                )
            })
            .collect()
    };
    assert_eq!(
        titles(TreeOrder::Title),
        expected(["Alpha", "Beta", "Loose"])
    );
    assert_eq!(
        titles(TreeOrder::Created)[..2],
        expected(["Beta", "Alpha", "Loose"])[..2]
    );

    let merged = core
        .merge_notebook(work.id.clone(), empty.id.clone())
        .unwrap();
    assert_eq!(
        (merged.id.as_str(), merged.note_count),
        (empty.id.as_str(), 2)
    );
    assert_eq!(
        core.list_vault(TreeOrder::Title).unwrap().notebooks.len(),
        1
    );
    assert!(core
        .list_vault(TreeOrder::Title)
        .unwrap()
        .notes
        .iter()
        .all(|n| n.title == "Loose" || n.notebook == empty.id));

    let listing = core.list_vault(TreeOrder::Title).unwrap();
    let members: Vec<_> = listing
        .notes
        .iter()
        .filter(|n| n.notebook == empty.id)
        .map(|n| n.id.clone())
        .collect();
    assert!(matches!(
        core.delete_notebook(empty.id.clone(), members[..1].to_vec()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(core.list_trash().unwrap().is_empty());
    core.delete_notebook(empty.id.clone(), members).unwrap();
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert!(listing.notebooks.is_empty());
    assert_eq!(listing.notes.len(), 1);
    assert_eq!(core.list_trash().unwrap().len(), 2);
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
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert_eq!(listing.notes[0].title, "初稿");
    assert!(listing.skipped.is_empty());
    assert_eq!(index.get(id).unwrap().unwrap(), initial);

    file.set_modified(modified + Duration::from_secs(2))
        .unwrap();
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert!(listing.notes.is_empty());
    assert_eq!(listing.skipped.len(), 1);
    assert_eq!(listing.skipped[0].path, note.path);
    assert!(matches!(listing.skipped[0].reason, SkipReason::NotUtf8));
    assert!(index.get(id).unwrap().is_none());
    // A skipped note has no index row, so it can recover with the same mtime.
    fs::write(&path, original).unwrap();
    file.set_modified(modified + Duration::from_secs(2))
        .unwrap();
    core.list_vault(TreeOrder::Title).unwrap();
    let touched = index.get(id).unwrap().unwrap();
    assert_ne!(touched.modified, initial.modified);
    assert_eq!(touched.content_hash, initial.content_hash);
    assert_eq!(touched.sync_state, SyncState::Modified);

    fs::write(&path, "---\ntitle: 修訂\nkanban: true\n---\n").unwrap();
    file.set_modified(modified + Duration::from_secs(4))
        .unwrap();
    drop(file);
    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert_eq!(notes[0].title, "修訂");
    assert!(notes[0].is_kanban);
    let edited = index.get(id).unwrap().unwrap();
    assert_ne!(edited.content_hash, initial.content_hash);
    assert_eq!(edited.sync_state, SyncState::Modified);

    index.mark_sync_state(id, SyncState::Synced).unwrap();
    // A file moved by another app is still found.
    fs::create_dir(root.join("專案")).unwrap();
    let moved_path = Path::new("專案").join(&note.path);
    fs::rename(path, root.join(&moved_path)).unwrap();
    assert_eq!(
        core.list_vault(TreeOrder::Title).unwrap().notes[0].id,
        note.id
    );
    let moved = index.get(id).unwrap().unwrap();
    assert_eq!(moved.path, moved_path);
    assert_eq!(moved.content_hash, edited.content_hash);
    assert_eq!(moved.sync_state, SyncState::Modified);

    fs::remove_file(root.join(moved_path)).unwrap();
    assert!(core.list_vault(TreeOrder::Title).unwrap().notes.is_empty());
    assert!(index.get(id).unwrap().is_none());
}

#[test]
fn bad_notes_and_notebooks_do_not_block_open_and_recover_after_removal() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let keep = core.create_note("Keep".into(), String::new()).unwrap();
    let notebook = core.create_notebook("Notebook".into()).unwrap();
    let from = core.create_notebook("From".into()).unwrap();
    let into = core.create_notebook("Into".into()).unwrap();
    let root = PathBuf::from(core.vault_path());
    let bad_note = root.join("bad.md");
    let notebook_path = format!(".notebooks/{}.md", notebook.id);
    fs::write(&bad_note, [0xff]).unwrap();
    fs::write(root.join(&notebook_path), [0xff]).unwrap();
    drop(core);

    let core = scratch.open();
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert_eq!(listing.notes.len(), 1);
    assert_eq!(listing.notes[0].id, keep.id);
    assert_eq!(listing.notebooks.len(), 2);
    assert_eq!(listing.skipped.len(), 2);
    assert_eq!(listing.skipped[0].path, notebook_path);
    assert_eq!(listing.skipped[1].path, "bad.md");
    assert!(listing
        .skipped
        .iter()
        .all(|file| matches!(file.reason, SkipReason::NotUtf8)));
    assert!(core
        .unused_images()
        .unwrap_err()
        .to_string()
        .contains("bad.md"));
    assert!(core
        .delete_notebook(from.id.clone(), Vec::new())
        .unwrap_err()
        .to_string()
        .contains("bad.md"));
    assert!(matches!(
        core.merge_notebook(from.id, into.id),
        Err(error) if error.to_string().contains("bad.md")
    ));
    assert!(!core.search_notes("Keep".into(), 10).unwrap().is_empty());
    fs::remove_file(bad_note).unwrap();
    fs::remove_file(root.join(notebook_path)).unwrap();
    assert!(core
        .list_vault(TreeOrder::Title)
        .unwrap()
        .skipped
        .is_empty());
}

#[test]
fn duplicate_id_lists_and_edits_the_shallowest_path() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("Winner".into(), String::new()).unwrap();
    let root = PathBuf::from(core.vault_path());
    let asset = core
        .add_asset(note.id.clone(), vec![1, 2, 3], "png".into())
        .unwrap();
    let copy = format!("a/{}", note.path);
    fs::create_dir(root.join("a")).unwrap();
    fs::write(root.join(&copy), b"# Copy\n").unwrap();
    drop(core);

    let core = scratch.open();
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert_eq!(listing.notes.len(), 1);
    assert_eq!(listing.notes[0].path, note.path);
    assert_eq!(listing.skipped.len(), 1);
    assert_eq!(listing.skipped[0].path, copy);
    assert!(matches!(listing.skipped[0].reason, SkipReason::Duplicate));
    assert_eq!(
        core.read_note(note.id.clone()).unwrap().summary.title,
        "Winner"
    );
    core.save_note(note.id.clone(), "Edited".into()).unwrap();
    core.rename_note(note.id.clone(), "Renamed".into()).unwrap();
    assert_eq!(
        core.read_note(note.id.clone()).unwrap().summary.title,
        "Renamed"
    );
    assert_eq!(fs::read(root.join(&copy)).unwrap(), b"# Copy\n");
    assert!(core
        .unused_images()
        .unwrap_err()
        .to_string()
        .contains(Path::new("a").join(&note.path).to_str().unwrap()));
    core.delete_note(note.id).unwrap();
    assert!(!root.join(note.path).exists());
    assert_eq!(fs::read(root.join(copy)).unwrap(), b"# Copy\n");
    assert_eq!(fs::read(root.join(asset)).unwrap(), [1, 2, 3]);
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert!(listing.skipped.is_empty());
    assert_eq!(listing.notes[0].title, "Copy");
}

#[cfg(unix)]
#[test]
fn unreadable_note_is_skipped_when_mtime_changes() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("Keep".into(), String::new()).unwrap();
    let path = PathBuf::from(core.vault_path()).join(&note.path);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&path).is_err() {
        assert_eq!(core.list_vault(TreeOrder::Title).unwrap().notes.len(), 1);
        assert!(core.read_note(note.id.clone()).is_err());
        file.set_modified(modified + Duration::from_secs(2))
            .unwrap();
        let listing = core.list_vault(TreeOrder::Title).unwrap();
        assert!(listing.notes.is_empty());
        assert_eq!(listing.skipped.len(), 1);
        assert_eq!(listing.skipped[0].path, note.path);
        assert!(matches!(listing.skipped[0].reason, SkipReason::Unreadable));
        assert!(core.delete_note(note.id.clone()).is_err());
        assert!(path.exists());
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let listing = core.list_vault(TreeOrder::Title).unwrap();
    assert!(listing.skipped.is_empty());
    assert_eq!(listing.notes[0].id, note.id);
}

#[test]
fn local_sync_propagates_a_note_between_cores() {
    let scratch = Scratch::new();
    let source = scratch.open();
    let destination = NotepadCore::open(scratch.0.join("other").to_str().unwrap().into()).unwrap();
    let target = || SyncTarget::LocalDir {
        path: scratch.0.join("remote").to_str().unwrap().into(),
    };
    let notebook = source.create_notebook("專案".into()).unwrap();
    let note = source
        .create_note("同步".into(), notebook.id.clone())
        .unwrap();
    source
        .save_note(note.id.clone(), "同步內容\n".into())
        .unwrap();

    let uploaded = source
        .sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
        .unwrap();
    assert_eq!(uploaded.uploaded, 2);
    assert!(uploaded.finished_unix > 0);
    assert_eq!(
        destination
            .sync_now(target(), DeletionPolicy::Ask, DEFAULT_DELETION_LIMIT)
            .unwrap()
            .downloaded,
        2
    );
    let document = destination.read_note(note.id).unwrap();
    assert_eq!(document.summary.path, note.path);
    assert_eq!(document.summary.notebook, notebook.id);
    assert_eq!(
        destination.list_vault(TreeOrder::Title).unwrap().notebooks[0].title,
        "專案"
    );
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

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows")))]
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

    let CoreError::InvalidInput { message } =
        CoreError::from(notepad_sync::CredentialError::AccountTooLong)
    else {
        panic!("expected InvalidInput for overlong Windows credential account");
    };
    assert_eq!(
        message,
        "the WebDAV address is too long to store its password on Windows"
    );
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
    let root = PathBuf::from(core.vault_path());
    fs::create_dir(root.join("Folder")).unwrap();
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
fn named_asset_links_keep_their_vault_relative_paths() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("圖片".into(), String::new()).unwrap();
    let path = core
        .add_asset_named(
            note.id.clone(),
            vec![1, 2, 3],
            "png".into(),
            Some("圖片 (🐹)".into()),
        )
        .unwrap();
    assert_eq!(path, format!("assets/{}/圖片 (🐹).png", note.id));
    let duplicate = core
        .add_asset_named(
            note.id.clone(),
            vec![4],
            "png".into(),
            Some("圖片 (🐹)".into()),
        )
        .unwrap();
    assert_eq!(duplicate, format!("assets/{}/圖片 (🐹) 2.png", note.id));
    let encoded = format!(
        "assets/{}/%E5%9C%96%E7%89%87%20%28%F0%9F%90%B9%29.png",
        note.id
    );
    let markdown = format!("![]({encoded})");
    core.save_note(note.id.clone(), markdown.clone()).unwrap();
    let preview = core
        .render_note_preview(note.id, markdown, "nord-dark".into())
        .unwrap();
    assert!(preview.body_html.contains(&format!("vault://{encoded}")));
    assert_eq!(
        fs::read(PathBuf::from(core.vault_path()).join(path)).unwrap(),
        vec![1, 2, 3]
    );
    assert_eq!(
        fs::read(PathBuf::from(core.vault_path()).join(duplicate)).unwrap(),
        vec![4]
    );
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
    let old_note = vault.create_note("舊筆記", None).unwrap();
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
    let folder = String::new();
    let original = core.create_note("會議".into(), folder.clone()).unwrap();
    let copy = core
        .create_note("會議 (conflict 2026-12-02)".into(), folder.clone())
        .unwrap();
    let orphan = core
        .create_note("已刪除 (conflict 2026-12-02)".into(), folder.clone())
        .unwrap();
    core.create_note("會議 (conflict 2026-1-2)".into(), folder.clone())
        .unwrap();
    core.create_note(
        "Release notes (conflict 2026-12-02) follow-up".into(),
        folder,
    )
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
fn wiki_resolution_prefers_notebook_then_creation_instant_then_id() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let notebook = core.create_notebook("Local".into()).unwrap().id;
    let source = core
        .create_note("Source".into(), notebook.clone())
        .unwrap()
        .id;
    let elsewhere = core
        .create_note("Elsewhere".into(), String::new())
        .unwrap()
        .id;
    let root = PathBuf::from(core.vault_path());
    let outside = NoteId::from(1_u128).to_string();
    let preferred = NoteId::from(3_u128).to_string();
    for (id, date, book) in [
        (1_u128, "2023-12-31T00:00:00Z", ""),
        (2, "2026-12-01T00:30:00Z", notebook.as_str()),
        (3, "2026-12-01T08:00:00+08:00", notebook.as_str()),
        (4, "2026-11-30T16:00:00-08:00", notebook.as_str()),
    ] {
        let id = NoteId::from(id);
        fs::write(
            root.join(format!("{id}.md")),
            format!("---\ntitle: \" Älpha \"\ncreated: {date}\nnotebook: {book}\n---\n"),
        )
        .unwrap();
    }
    assert_eq!(
        core.resolve_wiki_link(source.clone(), "  äLPHA ".into())
            .unwrap(),
        Some(preferred.clone())
    );
    assert_eq!(
        core.resolve_wiki_link(elsewhere, "Älpha".into()).unwrap(),
        Some(outside)
    );
    assert_eq!(
        core.resolve_wiki_link(source.clone(), "Source".into())
            .unwrap(),
        Some(source.clone())
    );
    assert_eq!(
        core.resolve_wiki_link(source.clone(), "Missing".into())
            .unwrap(),
        None
    );

    let preview = core
        .render_note_preview(
            source,
            "[[älpha|Open]] [[Missing]]".into(),
            "nord-dark".into(),
        )
        .unwrap();
    assert_eq!(preview.data_theme, "dark");
    assert!(preview
        .body_html
        .contains(&format!("href=\"notepad-note:{preferred}\">Open</a>")));
    assert!(preview
        .body_html
        .contains("<span class=\"wikilink missing\">Missing</span>"));
}

#[test]
fn backlinks_use_the_same_resolution_and_sort_by_title_then_id() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let local = core.create_notebook("Local".into()).unwrap().id;
    let remote = core.create_notebook("Other".into()).unwrap().id;
    let target = core
        .create_note_with_text("Target".into(), local.clone(), "[[Target]]")
        .unwrap();
    core.create_note("Target".into(), remote.clone()).unwrap();
    let zulu = core
        .create_note_with_text("Zulu".into(), local.clone(), "[[Target|Open]]")
        .unwrap();
    let alpha = core
        .create_note_with_text("Alpha".into(), local.clone(), "[[Target]]")
        .unwrap();
    let second_alpha = core
        .create_note_with_text("Alpha".into(), local.clone(), "[[target]]")
        .unwrap();
    let trashed = core
        .create_note_with_text("Trashed".into(), local.clone(), "[[Target]]")
        .unwrap();
    core.create_note_with_text("Other notebook".into(), remote, "[[Target]]")
        .unwrap();
    core.create_note_with_text("Code only".into(), local, "`[[Target]]`")
        .unwrap();
    core.delete_note(trashed.id).unwrap();

    let mut expected = vec![alpha.id, second_alpha.id];
    expected.sort();
    expected.push(zulu.id);
    let found: Vec<_> = core
        .backlinks(target.id.clone())
        .unwrap()
        .into_iter()
        .map(|note| note.id)
        .collect();
    assert_eq!(found, expected);
    core.delete_note(target.id.clone()).unwrap();
    assert!(matches!(
        core.backlinks(target.id),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn note_excerpt_tracks_saved_body_text() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("筆記".into(), String::new()).unwrap();
    assert!(note.excerpt.is_empty());
    let long = format!("{}🐹尾巴", "字".repeat(79));
    let shortened = format!("{}🐹", "字".repeat(79));

    for (body, expected) in [
        (
            "---\ntitle: 筆記\nother: hidden\n---\n\n# 筆記\n\n\
             > - [x] **中文**\t[🐹](https://example.com)\n> - later\n",
            "中文 🐹",
        ),
        ("# **筆記**\n\n# 筆記\n\nLater\n", "筆記"),
        ("## Other *heading*\n\nLater\n", "Other heading"),
        ("- Parent\n  - Child\n", "Parent"),
        (
            "~~~txt\n~~~\n\n```rust\n\n  let x = 1;\n  let y = 2;\n```\n",
            "let x = 1;",
        ),
        (long.as_str(), shortened.as_str()),
        ("# 筆記\n", ""),
    ] {
        let saved = core.save_note(note.id.clone(), body.into()).unwrap();
        assert_eq!(saved.excerpt, expected);
        let document = core.read_note(note.id.clone()).unwrap();
        assert_eq!(document.summary.excerpt, expected);
        let listing = core.list_vault(TreeOrder::Title).unwrap();
        assert_eq!(listing.notes[0].excerpt, expected);
    }
}

#[test]
fn note_excerpt_is_indexed_for_external_notes_and_blank_for_boards() {
    let scratch = Scratch::new();
    let core = scratch.open();
    fs::write(
        Path::new(&core.vault_path()).join("external.md"),
        "# **External**\n\nImported text\n",
    )
    .unwrap();
    let board = core
        .create_board("Board".into(), String::new(), vec!["To Do".into()])
        .unwrap();
    assert!(board.is_kanban && board.excerpt.is_empty());

    let listing = core.list_vault(TreeOrder::Title).unwrap();
    let board = listing
        .notes
        .iter()
        .find(|note| note.id == board.id)
        .unwrap();
    assert!(board.excerpt.is_empty());
    let external = listing
        .notes
        .iter()
        .find(|note| note.path == "external.md")
        .unwrap();
    assert_eq!(external.excerpt, "Imported text");
}

#[test]
fn search_notes_handles_cjk_terms_front_matter_snippets_limits_and_trash() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let title = core
        .create_note_with_text("中文 筆記".into(), String::new(), "First body line")
        .unwrap();
    let body = core
        .create_note_with_text(
            "Other".into(),
            String::new(),
            "A long prefix with many words before 中文 and 筆記 at the end",
        )
        .unwrap();
    let front = core
        .create_note_with_text("Hidden".into(), String::new(), "ordinary text")
        .unwrap();
    fs::write(
        PathBuf::from(core.vault_path()).join(&front.path),
        "---\ntitle: Hidden\ncustom: 中文 筆記\n---\nordinary text\n",
    )
    .unwrap();
    let trashed = core
        .create_note_with_text("中文 筆記 deleted".into(), String::new(), "body")
        .unwrap();
    core.delete_note(trashed.id).unwrap();

    let hits = core.search_notes("中 筆記".into(), 10).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].note.id, title.id);
    assert_eq!(hits[0].snippet, "First body line");
    assert_eq!(hits[1].note.id, body.id);
    assert!(hits[1].snippet.contains("中文 and 筆記"));
    assert!(hits[1].snippet.chars().count() <= 80);
    core.create_note_with_text(
        "Tasks".into(),
        String::new(),
        "- [ ] Write **release** notes\n\n[site](https://needle.example)",
    )
    .unwrap();
    let snippet = |query: &str| {
        let hits = core.search_notes(query.into(), 10).unwrap();
        hits[0].snippet.clone()
    };
    assert_eq!(snippet("release"), "Write release notes");
    assert!(snippet("needle").contains("needle"));
    assert_eq!(core.search_notes("中文 筆記".into(), 1).unwrap().len(), 1);
    assert!(core.search_notes("  \n ".into(), 10).unwrap().is_empty());
    assert!(core.search_notes("中文".into(), 0).unwrap().is_empty());
}

#[test]
fn preview_style_is_validated_and_applied_to_export() {
    let style = || PreviewStyle {
        font: "serif".into(),
        font_size: 21.5,
        width: "wide".into(),
    };
    let css = preview_style_css(style());
    assert!(css.contains("Georgia"));
    assert!(css.contains("font-size: 21.5px"));
    assert!(css.contains("max-width: 60em"));

    for (width, expected) in [
        ("narrow", "36em"),
        ("medium", "80ch"),
        ("medium-ios", "728px"),
        ("medium-macos", "calc(37.35em + 3rem)"),
        ("full", "none"),
    ] {
        let css = preview_style_css(PreviewStyle {
            font: "monospace".into(),
            width: width.into(),
            ..style()
        });
        assert!(css.contains("var(--font-mono"));
        assert!(css.contains(&format!("max-width: {expected};")));
    }
    let fallback = preview_style_css(PreviewStyle {
        font: "</style>".into(),
        font_size: f64::NAN,
        width: "</style>".into(),
    });
    assert!(fallback.contains("var(--font-sans"));
    assert!(fallback.contains("font-size: 17.0px"));
    assert!(fallback.contains("max-width: 80ch"));
    assert!(!fallback.contains("</style>"));
    for (size, expected) in [(1.0, "10.0px"), (100.0, "34.0px")] {
        let css = preview_style_css(PreviewStyle {
            font_size: size,
            ..style()
        });
        assert!(css.contains(&format!("font-size: {expected};")));
    }

    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core.create_note("Styled".into(), String::new()).unwrap();
    core.save_note(note.id.clone(), "Sample text".into())
        .unwrap();
    let html = core
        .export_html_with_style(note.id, "default-light".into(), style())
        .unwrap();
    assert!(html.contains(&format!("{css}</style>")));
    assert!(html.contains("<p>Sample text</p>"));
}

#[test]
fn html_export_inlines_contained_images_and_omits_scripts_and_app_links() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let note = core
        .create_note("<筆記> & \"title\"".into(), String::new())
        .unwrap();
    let target = core.create_note("Target".into(), String::new()).unwrap();
    let root = PathBuf::from(core.vault_path());
    let asset = core
        .add_asset(note.id.clone(), vec![1, 2, 3], "png".into())
        .unwrap();
    fs::write(scratch.0.join("outside.png"), [4, 5, 6]).unwrap();
    fs::write(root.join("outside.png"), [7, 8, 9]).unwrap();
    for dir in [".trash/assets/deleted", "assets/.private"] {
        fs::create_dir_all(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("hidden.png"), [10, 11, 12]).unwrap();
    }
    fs::File::create(root.join("large.png"))
        .unwrap()
        .set_len(20 * 1024 * 1024 + 1)
        .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(scratch.0.join("outside.png"), root.join("linked.png")).unwrap();
    let md = format!(
        "[[Target|Open]] [[Missing]] [App link](notepad-note:{})\n\n\
         ![local](./{asset}) ![outside](../outside.png) ![encoded](%2E%2E/outside.png)\n\n\
         ![trashed](.trash/assets/deleted/hidden.png) ![hidden](assets/%2Eprivate/hidden.png)\n\n\
         ![missing](missing.gif) ![large](large.png) ![linked](linked.png)\n\n\
         ```mermaid\ngraph TD\n```\n\n<script>alert(1)</script>",
        target.id
    );
    core.save_note(note.id.clone(), md).unwrap();

    let html = core.export_html(note.id, "nord-dark".into()).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>\n<html lang=\"en\" data-theme=\"dark\">"));
    assert!(html.contains("<meta charset=\"utf-8\">"));
    assert!(html.contains("<title>&lt;筆記&gt; &amp; &quot;title&quot;</title>"));
    assert!(html.contains("<style>"));
    assert!(html.contains("<span class=\"wikilink\">Open</span>"));
    assert!(html.contains("<span class=\"wikilink missing\">Missing</span>"));
    assert!(html.contains("src=\"data:image/png;base64,AQID\""));
    assert_eq!(html.matches("data:image/").count(), 1);
    for src in [
        "../outside.png",
        "%2E%2E/outside.png",
        ".trash/assets/deleted/hidden.png",
        "assets/%2Eprivate/hidden.png",
        "missing.gif",
        "large.png",
        "linked.png",
    ] {
        assert!(html.contains(&format!("src=\"{src}\"")));
    }
    assert!(html.contains("<pre class=\"mermaid\">graph TD"));
    assert!(!html.contains("<script"));
    assert!(!html.contains("notepad-note:"));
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
    let body_start = notepad_frontmatter::end_byte(text) as u32;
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
    assert_eq!(columns, ["To Do", "In Progress", "Done"]);

    // Notes created elsewhere may still sit in a folder; links keep the path.
    let note = core
        .create_note(r"登入 [規格] \ 草案".into(), String::new())
        .unwrap();
    fs::create_dir(PathBuf::from(core.vault_path()).join("規格 (第一版)")).unwrap();
    fs::rename(
        PathBuf::from(core.vault_path()).join(&note.path),
        PathBuf::from(core.vault_path())
            .join("規格 (第一版)")
            .join(&note.path),
    )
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
    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().any(|n| n.id == board.id && n.is_kanban));
    assert!(notes.iter().any(|n| n.id == note.id && !n.is_kanban));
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
    assert_eq!(core.list_vault(TreeOrder::Title).unwrap().notes.len(), 1);
}

#[test]
fn todo_list_creates_edits_and_sets_summary_flags() {
    let scratch = Scratch::new();
    let core = scratch.open();
    let list = core.create_todo_list("待辦".into(), String::new()).unwrap();
    assert!(list.is_todo);
    assert!(!list.is_kanban);
    assert!(list.daily.is_empty());

    let document = core.read_note(list.id.clone()).unwrap();
    assert!(document.summary.is_todo);
    assert!(document.text.contains("todo: true\n"));
    assert!(todo_parse(document.text.clone()).unwrap().is_empty());

    let text = todo_add(document.text, "買牛奶".into(), "2026-12-20".into()).unwrap();
    let text = todo_add(text, "繳電話費".into(), String::new()).unwrap();
    let text = todo_edit(text, 0, "買豆漿".into()).unwrap();
    let text = todo_set_done(text, 1, true).unwrap();
    let text = todo_set_due(text, 0, String::new()).unwrap();
    let text = todo_set_due(text, 1, "2026-12-25".into()).unwrap();
    let items = todo_parse(text.clone()).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        (items[0].text.as_str(), items[0].done, items[0].due.as_str()),
        ("買豆漿", false, "")
    );
    assert_eq!(
        (items[1].text.as_str(), items[1].done, items[1].due.as_str()),
        ("繳電話費", true, "2026-12-25")
    );

    let text = todo_delete(text, 0).unwrap();
    assert_eq!(todo_parse(text.clone()).unwrap().len(), 1);
    assert!(matches!(
        todo_add(text.clone(), "無效".into(), "2026-02-30".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        todo_add(text.clone(), "買牛奶 📅 2026-12-20".into(), String::new()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        todo_edit(text.clone(), 0, "買牛奶 📅 2026-12-20".into()),
        Err(CoreError::InvalidInput { .. })
    ));
    assert!(matches!(
        todo_edit(text.clone(), 5, "超出".into()),
        Err(CoreError::InvalidInput { .. })
    ));

    core.save_note(list.id.clone(), text).unwrap();
    let regular = core.create_note("一般".into(), String::new()).unwrap();
    assert!(!regular.is_todo);
    assert!(regular.daily.is_empty());
    assert!(todo_parse(core.read_note(regular.id.clone()).unwrap().text).is_none());

    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert!(notes
        .iter()
        .any(|n| n.id == list.id && n.is_todo && !n.is_kanban && n.daily.is_empty()));
    assert!(notes
        .iter()
        .any(|n| n.id == regular.id && !n.is_todo && n.daily.is_empty()));
}

#[test]
fn daily_note_reuses_earliest_existing_and_rejects_invalid_dates() {
    let scratch = Scratch::new();
    let core = scratch.open();
    for bad in ["", "2026-02-30", "2026-13-01"] {
        assert!(matches!(
            core.open_daily_note(bad.into(), String::new()),
            Err(CoreError::InvalidInput { .. })
        ));
    }
    assert!(core.list_vault(TreeOrder::Title).unwrap().notes.is_empty());

    let notebook = core.create_notebook("日記".into()).unwrap();
    let first = core
        .open_daily_note("2026-12-13".into(), String::new())
        .unwrap();
    assert_eq!(first.title, "2026-12-13");
    assert_eq!(first.daily, "2026-12-13");
    assert!(!first.is_todo);
    assert!(!first.is_kanban);
    assert!(first.notebook.is_empty());
    let first_doc = core.read_note(first.id.clone()).unwrap();
    assert!(first_doc.text.contains("daily: 2026-12-13\n"));

    let again = core
        .open_daily_note("2026-12-13".into(), notebook.id.clone())
        .unwrap();
    assert_eq!(again.id, first.id);
    assert!(again.notebook.is_empty());
    assert_eq!(
        core.read_note(first.id.clone()).unwrap().text,
        first_doc.text
    );
    assert_eq!(core.list_vault(TreeOrder::Title).unwrap().notes.len(), 1);

    // Nested daily keys must be ignored while top-level keys with trailing comments match.
    let nested_id = NoteId::generate();
    let nested_text =
        "---\ntitle: 巢狀\ncreated: 1999-01-01T00:00:00Z\nmeta:\n  daily: 2026-12-13\n---\n";
    fs::write(
        PathBuf::from(core.vault_path()).join(format!("{nested_id}.md")),
        nested_text,
    )
    .unwrap();

    // An existing daily note with an earlier created timestamp wins without being modified.
    let earlier_id = NoteId::generate();
    let earlier_text =
        "---\ntitle: 較早日記\ncreated: 2000-01-01T00:00:00Z\ndaily: 2026-12-13 # 日記\n---\n原文\n";
    let earlier_path = PathBuf::from(core.vault_path()).join(format!("{earlier_id}.md"));
    fs::write(&earlier_path, earlier_text).unwrap();
    let picked = core
        .open_daily_note("2026-12-13".into(), String::new())
        .unwrap();
    assert_eq!(picked.id, earlier_id.to_string());
    assert_eq!(picked.daily, "2026-12-13");
    assert_eq!(fs::read_to_string(&earlier_path).unwrap(), earlier_text);

    let leap = core
        .open_daily_note("2024-02-29".into(), notebook.id.clone())
        .unwrap();
    assert_eq!(leap.title, "2024-02-29");
    assert_eq!(leap.daily, "2024-02-29");
    assert_eq!(leap.notebook, notebook.id);
    let notes = core.list_vault(TreeOrder::Title).unwrap().notes;
    assert!(notes
        .iter()
        .any(|n| n.id == leap.id && n.daily == "2024-02-29" && n.notebook == notebook.id));
}

#[test]
fn concurrent_open_daily_note_across_two_cores_creates_single_note() {
    let scratch = Scratch::new();
    let core_a = scratch.open();
    let core_b = scratch.open();

    for day in 1..=5 {
        let date = format!("2026-12-{day:02}");
        let barrier = Arc::new(Barrier::new(2));
        let a = Arc::clone(&core_a);
        let b = Arc::clone(&core_b);
        let barrier_a = Arc::clone(&barrier);
        let barrier_b = Arc::clone(&barrier);
        let date_a = date.clone();
        let date_b = date.clone();

        let thread_a = thread::spawn(move || {
            barrier_a.wait();
            a.open_daily_note(date_a, String::new()).unwrap()
        });
        let thread_b = thread::spawn(move || {
            barrier_b.wait();
            b.open_daily_note(date_b, String::new()).unwrap()
        });

        let first = thread_a.join().unwrap();
        let second = thread_b.join().unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.daily, date);
        let matching = core_a
            .list_vault(TreeOrder::Title)
            .unwrap()
            .notes
            .into_iter()
            .filter(|note| note.daily == date)
            .count();
        assert_eq!(matching, 1);
    }
}
