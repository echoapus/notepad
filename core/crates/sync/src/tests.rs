use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use notepad_index::{Index, SyncState};
use notepad_merge::{conflict_text, merge, MergeResult};
use notepad_vault::{canonical_id, stem, NoteId, Vault};
use tempfile::{tempdir, TempDir};

use crate::engine::{case_key, plan_case_renames, sync_inner, CaseRename, CaseSide, Listing};
use crate::journal::{ConflictCopy, Pending, Resolution};
use crate::remote::{etag, validate_windows_path};
use crate::{
    sync, sync_with, sync_with_progress, windows_account, CredentialError, DeletionLimit,
    Deletions, Error, LocalDirRemote, Progress, RemoteStorage, WINDOWS_MAX_ACCOUNT_LEN,
};

struct Fixture {
    a: Vault,
    b: Vault,
    remote: LocalDirRemote,
    temp: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        Self {
            a: Vault::open(temp.path().join("a")).unwrap(),
            b: Vault::open(temp.path().join("b")).unwrap(),
            remote: LocalDirRemote::open(temp.path().join("remote")).unwrap(),
            temp,
        }
    }

    fn seed(&self, body: &str) -> NoteId {
        let id = self.a.create_note_with_text("Example", None, body).unwrap();
        sync(&self.a, &self.remote).unwrap();
        sync(&self.b, &self.remote).unwrap();
        id
    }

    fn remote_bytes(&self, path: &str) -> Vec<u8> {
        self.remote.get(path).unwrap().unwrap().bytes
    }
}

#[test]
fn notebook_rename_races_note_move_and_conflicts_keep_the_last_sync() {
    let pair = Fixture::new();
    let work = pair.a.create_notebook("工作").unwrap();
    let home = pair.a.create_notebook("家").unwrap();
    let id = pair.a.create_note("會議", Some(work.id)).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    // Renaming and moving touch different files, so both survive.
    pair.a.rename_notebook(work.id, "專案").unwrap();
    pair.b.move_note(id, Some(home.id)).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    assert!(sync(&pair.b, &pair.remote).unwrap().conflicts.is_empty());
    sync(&pair.a, &pair.remote).unwrap();
    for vault in [&pair.a, &pair.b] {
        assert_eq!(vault.read_notebook(work.id).unwrap().title, "專案");
        assert_eq!(vault.read_note(id).unwrap().notebook, home.id.to_string());
    }

    // Both rename the same notebook: no conflict copy, the later sync wins everywhere.
    pair.a.rename_notebook(home.id, "甲").unwrap();
    pair.b.rename_notebook(home.id, "乙").unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    assert!(sync(&pair.b, &pair.remote).unwrap().conflicts.is_empty());
    sync(&pair.a, &pair.remote).unwrap();
    for vault in [&pair.a, &pair.b] {
        assert_eq!(vault.list_notebooks().unwrap().len(), 2);
        assert_eq!(vault.read_notebook(home.id).unwrap().title, "乙");
    }
}

#[test]
fn propagates_new_note_and_checkpoints_index_and_base() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let note = pair.b.read_note(id).unwrap();
    assert_eq!(note.text, pair.a.read_note(id).unwrap().text);
    assert!(note.text.ends_with("original\n"));
    assert_eq!(
        fs::read(pair.b.root().join(".notepad/base").join(&note.path)).unwrap(),
        note.text.as_bytes()
    );

    let entry = Index::open(&pair.b).unwrap().get(id).unwrap().unwrap();
    assert_eq!(entry.path, note.path);
    assert_eq!(entry.sync_state, SyncState::Synced);
}

#[test]
fn switching_remotes_syncs_both_sides_without_deletions() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let note = pair.a.read_note(id).unwrap();
    let path = format!("{id}.md");
    let remote_b = LocalDirRemote::open(pair.temp.path().join("remote-b")).unwrap();
    remote_b.create("new.txt", b"from B\n").unwrap();

    let report = sync(&pair.a, &remote_b).unwrap();
    assert_eq!(report.uploaded, 1);
    assert_eq!(report.downloaded, 1);
    assert_eq!(report.deleted_local, 0);
    assert_eq!(report.deleted_remote, 0);
    assert_eq!(pair.a.read_note(id).unwrap().text, note.text);
    assert_eq!(pair.remote_bytes(&path), note.text.as_bytes());
    assert_eq!(
        remote_b.get(&path).unwrap().unwrap().bytes,
        note.text.as_bytes()
    );
    assert_eq!(
        fs::read(pair.a.root().join("new.txt")).unwrap(),
        b"from B\n"
    );
    assert_eq!(remote_b.get("new.txt").unwrap().unwrap().bytes, b"from B\n");
}

#[test]
fn mass_deletion_asks_first_and_can_restore() {
    let pair = Fixture::new();
    let limit = DeletionLimit::default();
    let ids: Vec<_> = (0..4)
        .map(|i| {
            pair.a
                .create_note_with_text("Example", None, &format!("{i}\n"))
                .unwrap()
        })
        .collect();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let path = |id: NoteId| format!("{id}.md");

    // 1 of 4 (25%) stays under the threshold.
    pair.remote.delete(&path(ids[0]), None).unwrap();
    sync_with(&pair.b, &pair.remote, Deletions::Ask, limit).unwrap();
    assert!(!pair.b.root().join(path(ids[0])).exists());

    // 1 of 3 (33%) asks and changes nothing.
    pair.remote.delete(&path(ids[1]), None).unwrap();
    let Err(Error::MassDeletion {
        deleted: 1,
        total: 3,
        local_missing: 0,
        remote_missing: 1,
        fingerprint,
    }) = sync_with(&pair.b, &pair.remote, Deletions::Ask, limit)
    else {
        panic!("expected a mass deletion on the remote");
    };
    assert!(pair.b.root().join(path(ids[1])).exists());

    let report = sync_with(
        &pair.b,
        &pair.remote,
        Deletions::Confirmed {
            fingerprint,
            restore: true,
        },
        limit,
    )
    .unwrap();
    assert_eq!(report.uploaded, 1);
    assert_eq!(report.deleted_local, 0);
    assert_eq!(
        pair.remote_bytes(&path(ids[1])),
        pair.b.read_note(ids[1]).unwrap().text.as_bytes()
    );
}

#[test]
fn mass_deletion_requires_both_configured_thresholds() {
    for (percent, min_files, should_ask) in [(50, 1, true), (51, 1, false), (50, 2, false)] {
        let pair = Fixture::new();
        let id = pair.a.create_note("Example", None).unwrap();
        pair.a.create_note("Another", None).unwrap();
        sync(&pair.a, &pair.remote).unwrap();
        sync(&pair.b, &pair.remote).unwrap();
        let path = format!("{id}.md");
        pair.remote.delete(&path, None).unwrap();

        let limit = DeletionLimit { percent, min_files };
        let result = sync_with(&pair.b, &pair.remote, Deletions::Ask, limit);
        if should_ask {
            assert!(matches!(
                result,
                Err(Error::MassDeletion {
                    deleted: 1,
                    total: 2,
                    ..
                })
            ));
        } else {
            assert_eq!(result.unwrap().deleted_local, 1);
        }
        assert_eq!(pair.b.root().join(path).exists(), should_ask);
    }
}

#[test]
fn stale_restore_asks_again_instead_of_deleting() {
    let pair = Fixture::new();
    let limit = DeletionLimit {
        percent: 30,
        min_files: 2,
    };
    let first = format!("{}.md", pair.a.create_note("First", None).unwrap());
    let second = format!("{}.md", pair.a.create_note("Second", None).unwrap());
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let original = pair.remote_bytes(&first);
    pair.remote.delete(&first, None).unwrap();
    pair.remote.delete(&second, None).unwrap();
    let Err(Error::MassDeletion { fingerprint, .. }) =
        sync_with(&pair.b, &pair.remote, Deletions::Ask, limit)
    else {
        panic!("expected a mass deletion on the remote");
    };

    // Another device puts one note back before the user picks restore.
    pair.remote.create(&first, &original).unwrap();
    let stale = Deletions::Confirmed {
        fingerprint,
        restore: true,
    };
    let Err(Error::MassDeletion {
        deleted: 1,
        fingerprint: updated,
        ..
    }) = sync_with(&pair.b, &pair.remote, stale, limit)
    else {
        panic!("expected a new question for the stale restore");
    };
    assert!(pair.b.root().join(&second).exists());

    let restore = Deletions::Confirmed {
        fingerprint: updated,
        restore: true,
    };
    sync_with(&pair.b, &pair.remote, restore, limit).unwrap();
    assert!(pair.b.root().join(&second).exists());
    assert!(pair.remote.get(&second).unwrap().is_some());
}

#[test]
fn confirmation_expires_when_the_missing_side_changes() {
    let pair = Fixture::new();
    let limit = DeletionLimit::default();
    let id = pair.seed("original\n");
    let path = format!("{id}.md");
    let original = pair.remote_bytes(&path);
    pair.remote.delete(&path, None).unwrap();
    let Err(Error::MassDeletion { fingerprint, .. }) =
        sync_with(&pair.b, &pair.remote, Deletions::Ask, limit)
    else {
        panic!("expected a mass deletion on the remote");
    };

    pair.remote.create(&path, &original).unwrap();
    fs::remove_file(pair.b.root().join(&path)).unwrap();
    let confirmation = Deletions::Confirmed {
        fingerprint,
        restore: true,
    };
    let Err(Error::MassDeletion {
        deleted: 1,
        total: 1,
        local_missing: 1,
        remote_missing: 0,
        fingerprint: updated,
    }) = sync_with(&pair.b, &pair.remote, confirmation, limit)
    else {
        panic!("expected a new mass deletion on the local side");
    };
    assert_ne!(fingerprint, updated);
    assert!(!pair.b.root().join(&path).exists());
    assert_eq!(pair.remote_bytes(&path), original);

    let limit = DeletionLimit {
        min_files: 2,
        ..limit
    };
    assert!(matches!(
        sync_with(&pair.b, &pair.remote, confirmation, limit),
        Err(Error::MassDeletion { fingerprint, .. }) if fingerprint == updated
    ));
    assert!(!pair.b.root().join(&path).exists());
    assert_eq!(pair.remote_bytes(&path), original);
}

#[test]
fn propagates_edits_in_both_directions() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    pair.b.save_note(id, "edited in B\n").unwrap();
    assert_eq!(sync(&pair.b, &pair.remote).unwrap().uploaded, 1);
    assert_eq!(sync(&pair.a, &pair.remote).unwrap().downloaded, 1);
    assert!(pair
        .a
        .read_note(id)
        .unwrap()
        .text
        .ends_with("edited in B\n"));

    pair.a.save_note(id, "edited in A\n").unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    assert!(pair
        .b
        .read_note(id)
        .unwrap()
        .text
        .ends_with("edited in A\n"));
}

#[test]
fn merges_non_overlapping_concurrent_edits() {
    let pair = Fixture::new();
    let id = pair.seed("first\nseparator\nlast\n");
    pair.a.save_note(id, "local\nseparator\nlast\n").unwrap();
    pair.b.save_note(id, "first\nseparator\nremote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report.merged, 1);
    assert!(report.conflicts.is_empty());
    let merged = pair.a.read_note(id).unwrap().text;
    assert!(merged.ends_with("local\nseparator\nremote\n"));
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(pair.b.read_note(id).unwrap().text, merged);
}

#[test]
fn concurrent_note_edits_keep_local_and_copy_remote_with_new_id() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    pair.a.save_note(id, "local\n").unwrap();
    pair.b.save_note(id, "remote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    let report = sync(&pair.a, &pair.remote).unwrap();
    let [path] = report.conflicts.as_slice() else {
        panic!("expected one conflict: {report:?}");
    };
    let copy_id = canonical_id(stem(path)).unwrap();
    assert_ne!(copy_id, id);
    assert!(pair.a.read_note(id).unwrap().text.ends_with("local\n"));
    let copy = pair.a.read_note(copy_id).unwrap();
    assert!(copy.title.starts_with("Example (conflict "));
    assert!(copy.title.ends_with(')'));
    assert!(copy.text.ends_with("remote\n"));
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(pair.b.read_note(copy_id).unwrap().text, copy.text);
    assert!(pair.b.read_note(id).unwrap().text.ends_with("local\n"));
    assert!(sync(&pair.a, &pair.remote).unwrap().conflicts.is_empty());
}

#[test]
fn independent_new_notes_at_the_same_path_conflict() {
    let pair = Fixture::new();
    let id = NoteId::generate();
    let path = format!("{id}.md");
    fs::write(pair.a.root().join(&path), "# New in A\n").unwrap();
    fs::write(pair.b.root().join(&path), "# New in B\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(pair.remote_bytes(&path), b"# New in A\n");
    let copy = pair
        .a
        .read_note(canonical_id(stem(&report.conflicts[0])).unwrap())
        .unwrap();
    assert!(copy.title.starts_with("New in B (conflict "));
    assert!(copy.text.ends_with("# New in B\n"));
}

#[test]
fn independent_creations_with_identical_contents_are_checkpointed() {
    let pair = Fixture::new();
    fs::write(pair.a.root().join("shared.txt"), b"same\n").unwrap();
    pair.remote.create("shared.txt", b"same\n").unwrap();
    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report, crate::SyncReport::default());
    assert_eq!(
        fs::read(pair.a.root().join(".notepad/base/shared.txt")).unwrap(),
        b"same\n"
    );
}

#[test]
fn trash_restore_and_purge_propagate_with_assets() {
    let pair = Fixture::new();
    let id = pair.a.create_note("Example", None).unwrap();
    let image = pair.a.add_asset(id, &[0xff, 0x00], "png").unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    pair.a.delete_note(id).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    assert!(pair.b.list_notes().unwrap().is_empty());
    assert_eq!(pair.b.list_trash().unwrap()[0].id, id);
    assert!(!pair.b.root().join("assets").join(id.to_string()).exists());
    assert!(pair.b.root().join(".trash").join(&image).exists());
    assert!(Index::open(&pair.b).unwrap().get(id).unwrap().is_none());

    let restored = pair.b.restore(id).unwrap();
    assert_eq!(restored, PathBuf::from(format!("{id}.md")));
    sync(&pair.b, &pair.remote).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(pair.a.read_note(id).unwrap().path, restored);
    assert_eq!(fs::read(pair.a.root().join(&image)).unwrap(), [0xff, 0x00]);
    assert!(pair.a.list_trash().unwrap().is_empty());

    pair.a.delete_note(id).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(pair.a.empty_trash().unwrap(), 1);
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    assert!(pair.b.list_trash().unwrap().is_empty());
    assert!(pair.b.list_notes().unwrap().is_empty());
    assert!(!pair.b.root().join(format!(".trash/{id}.md")).exists());
    assert!(pair
        .remote
        .get(&format!(".trash/{id}.md"))
        .unwrap()
        .is_none());
}

#[test]
fn edit_racing_trash_leaves_the_trashed_note_restorable() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    pair.a.delete_note(id).unwrap();
    pair.b.save_note(id, "concurrent edit\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report.conflicts.len(), 1);
    let copy = fs::read_to_string(pair.a.root().join(&report.conflicts[0])).unwrap();
    assert!(copy.ends_with("concurrent edit\n"));

    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(pair.b.list_trash().unwrap()[0].id, id);
    pair.b.restore(id).unwrap();
    assert!(pair.b.read_note(id).unwrap().text.ends_with("original\n"));
}

#[test]
fn crlf_and_bom_do_not_create_a_conflict() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let note = pair.a.read_note(id).unwrap();
    fs::write(
        pair.a.root().join(&note.path),
        format!("\u{feff}{}", note.text.replace('\n', "\r\n")),
    )
    .unwrap();
    pair.b.save_note(id, "edited\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    let report = sync(&pair.a, &pair.remote).unwrap();
    assert!(report.conflicts.is_empty());
    let actual = fs::read_to_string(pair.a.root().join(&note.path)).unwrap();
    assert_eq!(actual, pair.b.read_note(id).unwrap().text);
    assert!(actual.ends_with("edited\n"));
    assert!(!actual.contains('\r'));
}

#[test]
fn binary_conflict_keeps_both_images() {
    let pair = Fixture::new();
    let id = pair.seed("body\n");
    let image = pair.a.add_asset(id, &[0x00, 0xff], "png").unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    // Raster formats stay opaque when the fixture bytes happen to be valid UTF-8.
    let local = b"A\r\n";
    let remote = b"B\r\n";
    fs::write(pair.a.root().join(&image), local).unwrap();
    fs::write(pair.b.root().join(&image), remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let report = sync(&pair.a, &pair.remote).unwrap();
    let [copy] = report.conflicts.as_slice() else {
        panic!("expected one conflict: {report:?}");
    };
    assert!(canonical_id(stem(copy)).is_some());
    assert_ne!(copy.as_path(), Path::new(&image));
    assert_eq!(copy.parent(), Path::new(&image).parent());
    assert_eq!(copy.extension().unwrap(), "png");
    assert_eq!(fs::read(pair.a.root().join(&image)).unwrap(), local);
    assert_eq!(fs::read(pair.a.root().join(copy)).unwrap(), remote);
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(fs::read(pair.b.root().join(&image)).unwrap(), local);
    assert_eq!(fs::read(pair.b.root().join(copy)).unwrap(), remote);
}

#[test]
fn never_deletes_an_untracked_remote_file_and_ignores_private_paths() {
    let pair = Fixture::new();
    pair.remote.create("new.txt", b"keep\n").unwrap();
    fs::write(pair.a.root().join(".DS_Store"), b"os").unwrap();
    fs::write(pair.a.root().join(".notepad/private"), b"state").unwrap();
    fs::write(pair.temp.path().join("remote/Thumbs.db"), b"os").unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(fs::read(pair.a.root().join("new.txt")).unwrap(), b"keep\n");
    assert!(!pair.a.root().join("Thumbs.db").exists());
    assert!(!pair.temp.path().join("remote/.DS_Store").exists());
    assert!(!pair.temp.path().join("remote/.notepad/private").exists());

    fs::remove_file(pair.a.root().join("new.txt")).unwrap();
    assert_eq!(sync(&pair.a, &pair.remote).unwrap().deleted_remote, 1);
    assert!(pair.remote.get("new.txt").unwrap().is_none());
}

#[test]
fn resumes_a_conflict_after_publishing_the_copy_to_the_remote() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    pair.a.save_note(id, "local\n").unwrap();
    pair.b.save_note(id, "remote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    let local = pair.a.read_note(id).unwrap().text;
    let remote = pair.b.read_note(id).unwrap().text;
    let copy_path = format!("{}.md", NoteId::generate());
    let copy_bytes = conflict_text(&remote, "Example", SystemTime::now()).into_bytes();
    let pending = Pending {
        path: format!("{id}.md"),
        local: Some(etag(local.as_bytes())),
        remote: Some(etag(remote.as_bytes())),
        resolution: Resolution::KeepLocal,
        copy: Some(ConflictCopy {
            path: copy_path.clone(),
            bytes: copy_bytes.clone(),
        }),
    };
    pending
        .save(&pair.a.root().join(".notepad/sync-pending"))
        .unwrap();
    pair.remote.create(&copy_path, &copy_bytes).unwrap();

    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report.conflicts, [Path::new(&copy_path).to_path_buf()]);
    assert_eq!(pair.a.list_notes().unwrap().len(), 2);
    assert_eq!(pair.remote_bytes(&format!("{id}.md")), local.as_bytes());
    assert_eq!(fs::read(pair.a.root().join(copy_path)).unwrap(), copy_bytes);
    assert!(!pair.a.root().join(".notepad/sync-pending").exists());
    assert!(sync(&pair.a, &pair.remote).unwrap().conflicts.is_empty());
}

#[test]
fn resumes_initial_upload_without_an_independent_creation_conflict() {
    let pair = Fixture::new();
    sync(&pair.a, &pair.remote).unwrap();
    let path = "new.txt";
    let bytes = b"contents\n";
    fs::write(pair.a.root().join(path), bytes).unwrap();
    Pending {
        path: path.into(),
        local: Some(etag(bytes)),
        remote: None,
        resolution: Resolution::KeepLocal,
        copy: None,
    }
    .save(&pair.a.root().join(".notepad/sync-pending"))
    .unwrap();
    pair.remote.create(path, bytes).unwrap();

    assert!(sync(&pair.a, &pair.remote).unwrap().conflicts.is_empty());
    assert_eq!(
        fs::read(pair.a.root().join(".notepad/base").join(path)).unwrap(),
        bytes
    );
}

#[test]
fn resumes_a_merge_after_writing_the_remote() {
    let pair = Fixture::new();
    let id = pair.seed("first\nseparator\nlast\n");
    let base = pair.a.read_note(id).unwrap().text;
    pair.a.save_note(id, "local\nseparator\nlast\n").unwrap();
    pair.b.save_note(id, "first\nseparator\nremote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();

    let local = pair.a.read_note(id).unwrap().text;
    let remote = pair.b.read_note(id).unwrap().text;
    let MergeResult::Clean(merged) = merge(&base, &local, &remote) else {
        panic!("fixture must merge cleanly");
    };
    let path = format!("{id}.md");
    let pending = Pending {
        path: path.clone(),
        local: Some(etag(local.as_bytes())),
        remote: Some(etag(remote.as_bytes())),
        resolution: Resolution::Merge(merged.as_bytes().to_vec()),
        copy: None,
    };
    pending
        .save(&pair.a.root().join(".notepad/sync-pending"))
        .unwrap();
    let current = pair.remote.get(&path).unwrap().unwrap();
    pair.remote
        .put(&path, merged.as_bytes(), current.etag.as_deref())
        .unwrap();

    let report = sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(report.merged, 1);
    assert!(report.conflicts.is_empty());
    assert_eq!(pair.a.read_note(id).unwrap().text, merged);
    assert!(sync(&pair.a, &pair.remote).unwrap().conflicts.is_empty());
}

#[test]
fn remote_lists_size_and_checks_conditional_operations() {
    let pair = Fixture::new();
    let remote = &pair.remote;
    remote.mkdir("folder/nested").unwrap();
    remote.create("folder/nested/file", b"abc").unwrap();
    let listing = remote.list().unwrap();
    let entry = listing
        .iter()
        .find(|entry| entry.path == "folder/nested/file")
        .unwrap();
    assert_eq!(entry.size, 3);
    assert!(entry.modified.is_some());
    assert!(!entry.is_dir);
    assert!(entry.etag.is_none());
    let version = remote.get(&entry.path).unwrap().unwrap().etag.unwrap();
    assert!(matches!(
        remote.create(&entry.path, b"x"),
        Err(Error::Changed(_))
    ));

    remote.put(&entry.path, b"updated", Some(&version)).unwrap();
    assert!(matches!(
        remote.put(&entry.path, b"x", Some(&version)),
        Err(Error::Changed(_))
    ));
    assert!(matches!(
        remote.delete(&entry.path, Some(&version)),
        Err(Error::Changed(_))
    ));
    assert!(matches!(
        remote.move_file(&entry.path, "moved", Some(&version)),
        Err(Error::Changed(_))
    ));
    let latest = remote.get(&entry.path).unwrap().unwrap();
    remote
        .move_file(&entry.path, "moved", latest.etag.as_deref())
        .unwrap();
    assert_eq!(pair.remote_bytes("moved"), b"updated");
    assert!(remote.remove_empty_dir("moved").is_err());
    assert_eq!(pair.remote_bytes("moved"), b"updated");
    assert!(remote.get(&entry.path).unwrap().is_none());
    assert!(matches!(remote.get("../outside"), Err(Error::Invalid(_))));
    assert!(matches!(
        remote.get(".notepad/remote.guard"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn refuses_a_second_sync_for_the_same_vault() {
    let pair = Fixture::new();
    let guard = notepad_vault::fs::lock_file(&pair.a.root().join(".notepad/sync.guard")).unwrap();
    guard.lock().unwrap();
    assert!(matches!(sync(&pair.a, &pair.remote), Err(Error::Busy)));
    drop(guard);
    sync(&pair.a, &pair.remote).unwrap();
}

type RequestHook<'a> = Box<dyn Fn(&str, &str) + Send + Sync + 'a>;

struct CheckedRemote<'a> {
    inner: &'a LocalDirRemote,
    vault: &'a Vault,
    on_request: RequestHook<'a>,
    extra_entries: Vec<crate::RemoteEntry>,
    /// List ETags, as WebDAV servers do.
    lists_tags: bool,
    downloads: std::sync::atomic::AtomicUsize,
    cache_hits: std::sync::atomic::AtomicUsize,
}

impl<'a> CheckedRemote<'a> {
    fn new(inner: &'a LocalDirRemote, vault: &'a Vault) -> Self {
        Self {
            inner,
            vault,
            on_request: Box::new(|_, _| {}),
            extra_entries: Vec::new(),
            lists_tags: false,
            downloads: std::sync::atomic::AtomicUsize::new(0),
            cache_hits: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn request(&self, operation: &str, path: &str) {
        let guard =
            notepad_vault::fs::lock_file(&self.vault.root().join(".notepad/vault.guard")).unwrap();
        guard
            .try_lock()
            .expect("network request must not hold the vault lock");
        drop(guard);
        (self.on_request)(operation, path);
    }
}

impl RemoteStorage for CheckedRemote<'_> {
    fn list(&self) -> crate::Result<Vec<crate::RemoteEntry>> {
        self.request("list", "");
        let mut entries = self.inner.list()?;
        if self.lists_tags {
            for entry in entries.iter_mut().filter(|entry| !entry.is_dir) {
                entry.etag = self.inner.get(&entry.path)?.and_then(|file| file.etag);
            }
        }
        entries.extend(self.extra_entries.iter().cloned());
        Ok(entries)
    }

    fn get(&self, path: &str) -> crate::Result<Option<crate::RemoteFile>> {
        self.get_cached(path, None)
    }

    fn get_cached(
        &self,
        path: &str,
        cached: Option<crate::RemoteFile>,
    ) -> crate::Result<Option<crate::RemoteFile>> {
        use std::sync::atomic::Ordering::SeqCst;
        self.request("get", path);
        let current = self.inner.get(path)?;
        if let (Some(cached), Some(current)) = (&cached, &current) {
            if cached.etag.is_some() && cached.etag == current.etag {
                self.cache_hits.fetch_add(1, SeqCst);
                return Ok(Some(cached.clone()));
            }
        }
        if current.is_some() {
            self.downloads.fetch_add(1, SeqCst);
        }
        Ok(current)
    }

    fn put(&self, path: &str, bytes: &[u8], tag: Option<&str>) -> crate::Result<Option<String>> {
        self.request("put", path);
        self.inner.put(path, bytes, tag)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> crate::Result<Option<String>> {
        self.request("create", path);
        self.inner.create(path, bytes)
    }

    fn delete(&self, path: &str, tag: Option<&str>) -> crate::Result<()> {
        self.request("delete", path);
        self.inner.delete(path, tag)
    }

    fn mkdir(&self, path: &str) -> crate::Result<()> {
        self.request("mkdir", path);
        self.inner.mkdir(path)
    }

    fn remove_empty_dir(&self, path: &str) -> crate::Result<()> {
        self.request("remove_empty_dir", path);
        self.inner.remove_empty_dir(path)
    }

    fn move_file(&self, from: &str, to: &str, tag: Option<&str>) -> crate::Result<()> {
        self.request("move", from);
        self.inner.move_file(from, to, tag)
    }

    fn identity(&self) -> Option<String> {
        self.inner.identity()
    }

    fn local_root(&self) -> Option<&Path> {
        self.inner.local_root()
    }
}

#[test]
fn remote_operations_leave_the_vault_unlocked() {
    let pair = Fixture::new();
    let remote = CheckedRemote::new(&pair.remote, &pair.a);
    let id = pair
        .a
        .create_note_with_text("Note", None, "original\n")
        .unwrap();
    sync(&pair.a, &remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    pair.a.save_note(id, "local\n").unwrap();
    pair.b.save_note(id, "remote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(sync(&pair.a, &remote).unwrap().conflicts.len(), 1);
    pair.a.delete_note(id).unwrap();
    sync(&pair.a, &remote).unwrap();
    pair.a.restore(id).unwrap();
    sync(&pair.a, &remote).unwrap();
    pair.a.delete_note(id).unwrap();
    sync(&pair.a, &remote).unwrap();
    pair.a.empty_trash().unwrap();
    sync(&pair.a, &remote).unwrap();
    fs::create_dir(pair.a.root().join("empty")).unwrap();
    sync(&pair.a, &remote).unwrap();
    fs::remove_dir(pair.a.root().join("empty")).unwrap();
    sync(&pair.a, &remote).unwrap();
}

#[test]
fn remote_deletion_after_listing_requires_a_new_deletion_check() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let path = format!("{id}.md");
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, requested| {
        if operation == "get" && requested == path {
            pair.remote.delete(&path, None).unwrap();
        }
    });

    let limit = DeletionLimit::default();
    assert!(matches!(
        sync_with(&pair.a, &remote, Deletions::Ask, limit),
        Err(Error::Changed(changed)) if changed == path
    ));
    assert!(pair.a.root().join(&path).exists());
    assert!(matches!(
        sync_with(&pair.a, &pair.remote, Deletions::Ask, limit),
        Err(Error::MassDeletion {
            remote_missing: 1,
            ..
        })
    ));
    assert!(pair.a.root().join(&path).exists());
}

#[test]
fn an_edit_during_download_is_read_before_merging() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let pair = Fixture::new();
    let id = pair.seed("first\nseparator\nlast\n");
    pair.b.save_note(id, "first\nseparator\nremote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let edited = AtomicBool::new(false);
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, path| {
        if operation == "get" && path == format!("{id}.md") && !edited.swap(true, SeqCst) {
            pair.a.save_note(id, "local\nseparator\nlast\n").unwrap();
        }
    });
    assert_eq!(sync(&pair.a, &remote).unwrap().merged, 1);
    assert!(pair
        .a
        .read_note(id)
        .unwrap()
        .text
        .ends_with("local\nseparator\nremote\n"));
}

#[test]
fn an_edit_during_merge_upload_is_not_overwritten_on_commit_or_retry() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let pair = Fixture::new();
    let id = pair.seed("first\nseparator\nlast\n");
    pair.a.save_note(id, "local\nseparator\nlast\n").unwrap();
    pair.b.save_note(id, "first\nseparator\nremote\n").unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let edited = AtomicBool::new(false);
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, path| {
        if operation == "put" && path == format!("{id}.md") && !edited.swap(true, SeqCst) {
            pair.a.save_note(id, "latest\nseparator\nlast\n").unwrap();
        }
    });
    assert!(matches!(sync(&pair.a, &remote), Err(Error::Changed(_))));
    assert!(pair.a.read_note(id).unwrap().text.contains("latest\n"));
    sync(&pair.a, &remote).unwrap();
    let notes = pair.a.list_notes().unwrap();
    assert!(notes.iter().any(|note| note.text.contains("latest\n")));
    assert!(notes.iter().any(|note| note.text.contains("remote\n")));
}

#[test]
fn persisted_etags_skip_unchanged_bodies_and_revalidate_changes() {
    use std::sync::atomic::Ordering::SeqCst;
    let pair = Fixture::new();
    pair.remote.create("asset.bin", b"first").unwrap();
    let remote = CheckedRemote::new(&pair.remote, &pair.a);
    sync(&pair.a, &remote).unwrap();
    remote.downloads.store(0, SeqCst);
    sync(&pair.a, &remote).unwrap();
    assert_eq!(remote.downloads.load(SeqCst), 0);
    assert!(remote.cache_hits.load(SeqCst) > 0);

    pair.remote.put("asset.bin", b"changed", None).unwrap();
    sync(&pair.a, &remote).unwrap();
    assert_eq!(
        fs::read(pair.a.root().join("asset.bin")).unwrap(),
        b"changed"
    );
    assert!(remote.downloads.load(SeqCst) > 0);

    // A stale validator must never label unrelated base bytes as the remote contents.
    fs::write(pair.a.root().join(".notepad/base/asset.bin"), b"stale").unwrap();
    remote.downloads.store(0, SeqCst);
    sync(&pair.a, &remote).unwrap();
    assert!(remote.downloads.load(SeqCst) > 0);
    assert_eq!(
        fs::read(pair.a.root().join(".notepad/base/asset.bin")).unwrap(),
        b"changed"
    );
    pair.remote.delete("asset.bin", None).unwrap();
    sync(&pair.a, &remote).unwrap();
    assert!(!pair.a.root().join("asset.bin").exists());
}

#[test]
fn listed_etags_skip_requests_for_unchanged_files() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let pair = Fixture::new();
    // Sorts before the note, so it finishes before the failure below.
    pair.remote.create("0.bin", b"first").unwrap();
    let id = pair
        .a
        .create_note_with_text("Note", None, "original\n")
        .unwrap();
    let note = format!("{id}.md");
    let gets = std::sync::Mutex::new(Vec::new());
    let interrupt = AtomicBool::new(true);
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.lists_tags = true;
    remote.on_request = Box::new(|operation, path| {
        if operation == "get" {
            gets.lock().unwrap().push(path.to_owned());
        }
        if operation == "create" && path == note && interrupt.swap(false, SeqCst) {
            pair.a.save_note(id, "edited\n").unwrap();
        }
    });
    let synced_gets = || {
        gets.lock().unwrap().clear();
        sync(&pair.a, &remote).unwrap();
        std::mem::take(&mut *gets.lock().unwrap())
    };

    // Files finished before a failed sync are not requested again.
    assert!(matches!(sync(&pair.a, &remote), Err(Error::Changed(_))));
    assert!(!synced_gets().contains(&"0.bin".to_owned()));
    // Neither are files this device uploaded.
    assert!(synced_gets().is_empty());

    pair.remote.put("0.bin", b"changed", None).unwrap();
    assert_eq!(synced_gets(), ["0.bin"]);
    assert_eq!(fs::read(pair.a.root().join("0.bin")).unwrap(), b"changed");
    pair.a.save_note(id, "local\n").unwrap();
    assert_eq!(synced_gets(), [note.as_str()]);
    assert!(String::from_utf8(pair.remote_bytes(&note))
        .unwrap()
        .ends_with("local\n"));
    assert!(synced_gets().is_empty());
}

#[test]
fn an_edit_during_a_plain_upload_is_not_marked_synced() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    pair.a.save_note(id, "upload\n").unwrap();
    let edited = AtomicBool::new(false);
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, path| {
        if operation == "put" && path == format!("{id}.md") && !edited.swap(true, SeqCst) {
            pair.a.save_note(id, "latest\n").unwrap();
        }
    });
    assert!(matches!(sync(&pair.a, &remote), Err(Error::Changed(_))));
    assert!(pair.a.read_note(id).unwrap().text.ends_with("latest\n"));
    let base = fs::read_to_string(pair.a.root().join(format!(".notepad/base/{id}.md"))).unwrap();
    assert!(base.ends_with("original\n"));
    sync(&pair.a, &remote).unwrap();
    assert!(pair.a.read_note(id).unwrap().text.ends_with("latest\n"));
    assert!(String::from_utf8(pair.remote_bytes(&format!("{id}.md")))
        .unwrap()
        .ends_with("latest\n"));
}

fn sync_case_insensitive(
    vault: &Vault,
    remote: &dyn RemoteStorage,
) -> crate::Result<crate::SyncReport> {
    sync_inner(
        vault,
        remote,
        Deletions::Ask,
        DeletionLimit::default(),
        &|_| {},
        true,
        cfg!(target_os = "windows"),
    )
}

fn sync_windows(vault: &Vault, remote: &dyn RemoteStorage) -> crate::Result<crate::SyncReport> {
    sync_inner(
        vault,
        remote,
        Deletions::Allow,
        DeletionLimit::default(),
        &|_| {},
        true,
        true,
    )
}

#[test]
fn windows_path_rules_are_platform_independent() {
    for path in [
        "Work./note.md",
        "note.md.",
        "note.md ",
        "folder /note.md",
        "a<b",
        "a>b",
        "a:b",
        "a\"b",
        "a|b",
        "a?b",
        "a*b",
        "CON",
        "prn.txt",
        "aux.tar.gz",
        "Nul/file.md",
        "com1",
        "COM9.txt",
        "lpt1.md",
        "LpT9",
        "CON .md",
        "CONIN$",
        "CONOUT$.md",
        "COM¹.md",
    ] {
        assert!(
            matches!(validate_windows_path(path), Err(Error::Invalid(message)) if
            message.contains(path) && message.contains("Rename it on the other device")),
            "{path}"
        );
    }
    for path in [
        "Work/note.md",
        "a.b.c",
        "COM0",
        "COM10.txt",
        "LPT10",
        "console.md",
        ".trash/note.md",
        "筆記.md",
    ] {
        assert!(validate_windows_path(path).is_ok(), "{path}");
    }
}

#[test]
fn windows_rejects_remote_names_before_recovery_or_reconciliation() {
    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let path = format!("{id}.md");
    let other = format!("{}.md", pair.seed("second\n"));
    // Either deletion would propagate, and pending recovery would upload a copy.
    fs::remove_file(pair.a.root().join(&path)).unwrap();
    pair.remote.delete(&other, None).unwrap();
    fs::write(pair.a.root().join("upload.txt"), b"local").unwrap();
    pair.remote.create("download.txt", b"remote").unwrap();
    let journal = pair.a.root().join(".notepad/sync-pending");
    Pending {
        path: path.clone(),
        local: None,
        remote: Some(etag(&pair.remote_bytes(&path))),
        resolution: Resolution::Delete,
        copy: Some(ConflictCopy {
            path: "copy.txt".into(),
            bytes: b"copy".to_vec(),
        }),
    }
    .save(&journal)
    .unwrap();
    let pending = fs::read(&journal).unwrap();
    let cache = pair.a.root().join(".notepad/sync-etags");
    let cached = fs::read(&cache).unwrap();
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, _| assert_eq!(operation, "list"));
    for (bad, is_dir) in [
        ("Work.", true),
        ("note.md ", false),
        ("NUL.md", false),
        ("a:b", false),
    ] {
        remote.extra_entries = vec![crate::RemoteEntry {
            path: bad.into(),
            is_dir,
            etag: None,
            modified: None,
            size: 0,
        }];
        assert!(matches!(
            sync_windows(&pair.a, &remote), Err(Error::Invalid(message)) if message.contains(bad)
        ));
        assert_eq!(fs::read(&journal).unwrap(), pending);
        assert_eq!(fs::read(&cache).unwrap(), cached);
        assert!(!pair.a.root().join(&path).exists());
        assert!(pair.a.root().join(&other).exists());
        assert!(pair.remote.get(&path).unwrap().is_some());
        assert!(pair.remote.get(&other).unwrap().is_none());
        assert!(pair.remote.get("upload.txt").unwrap().is_none());
        assert!(!pair.a.root().join("download.txt").exists());
        assert!(!pair.a.root().join("copy.txt").exists());
        assert!(pair.remote.get("copy.txt").unwrap().is_none());
    }
}

#[test]
fn windows_rejects_invalid_pending_source_and_copy_before_writes() {
    let pair = Fixture::new();
    sync(&pair.a, &pair.remote).unwrap();
    let journal = pair.a.root().join(".notepad/sync-pending");
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, path| panic!("unexpected {operation} {path}"));
    for (path, copy) in [("NUL.txt", "copy.txt"), ("source.txt", "Work./copy.txt")] {
        Pending {
            path: path.into(),
            local: None,
            remote: None,
            resolution: Resolution::Delete,
            copy: Some(ConflictCopy {
                path: copy.into(),
                bytes: b"copy".to_vec(),
            }),
        }
        .save(&journal)
        .unwrap();
        let pending = fs::read(&journal).unwrap();
        assert!(
            matches!(sync_windows(&pair.a, &remote), Err(Error::Invalid(message)) if
            message.contains(if path == "NUL.txt" { path } else { copy }))
        );
        assert_eq!(fs::read(&journal).unwrap(), pending);
        assert!(!pair.a.root().join("copy.txt").exists());
        assert!(pair.remote.get("copy.txt").unwrap().is_none());
        assert!(!pair.a.root().join("Work").exists());
    }
}

#[test]
fn windows_ignores_system_paths_with_invalid_names() {
    let pair = Fixture::new();
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.extra_entries.push(crate::RemoteEntry {
        path: ".notepad/NUL.txt".into(),
        is_dir: false,
        etag: None,
        modified: None,
        size: 0,
    });
    sync_windows(&pair.a, &remote).unwrap();
}

#[cfg(not(target_os = "windows"))]
#[test]
fn windows_rejects_local_names_but_other_platforms_sync_them() {
    let pair = Fixture::new();
    fs::create_dir(pair.a.root().join("Work.")).unwrap();
    fs::write(pair.a.root().join("Work./NUL.md"), b"note").unwrap();
    assert!(matches!(
        sync_windows(&pair.a, &pair.remote), Err(Error::Invalid(message)) if message.contains("Work.")
    ));
    assert!(!pair.remote.local_root().unwrap().join("Work.").exists());
    assert!(!pair.a.root().join(".notepad/base").exists());
    sync(&pair.a, &pair.remote).unwrap();
    assert!(matches!(
        sync_windows(&pair.b, &pair.remote), Err(Error::Invalid(message)) if message.contains("Work.")
    ));
    assert!(!pair.b.root().join("Work.").exists());
    assert!(!pair.b.root().join(".notepad/base").exists());
    sync(&pair.b, &pair.remote).unwrap();
    assert!(pair.b.root().join("Work./NUL.md").exists());
}

#[test]
fn windows_checks_case_rename_destinations_before_recovery() {
    let pair = Fixture::new();
    sync(&pair.a, &pair.remote).unwrap();
    let name = ".notepad-case-00000000000000000000000000-4e554c2e747874";
    let temp = pair.a.root().join(name);
    fs::write(&temp, b"stranded").unwrap();
    assert!(matches!(
        sync_windows(&pair.a, &pair.remote), Err(Error::Invalid(message)) if message.contains("NUL.txt")
    ));
    assert_eq!(fs::read(&temp).unwrap(), b"stranded");
    assert!(pair.remote.get(name).unwrap().is_none());
}

#[test]
fn progress_counts_up_to_every_file_and_folder_including_moves() {
    let pair = Fixture::new();
    let moved = pair.seed("moved\n");
    pair.seed("unchanged\n");
    pair.a.create_note_with_text("New", None, "new\n").unwrap();
    fs::create_dir(pair.a.root().join("folder")).unwrap();
    fs::rename(
        pair.a.root().join(format!("{moved}.md")),
        pair.a.root().join(format!("folder/{moved}.md")),
    )
    .unwrap();

    let steps = std::cell::RefCell::new(Vec::new());
    let report = sync_with_progress(
        &pair.a,
        &pair.remote,
        Deletions::Ask,
        DeletionLimit::default(),
        &|step| {
            if let Progress::Syncing { done, total } = step {
                steps.borrow_mut().push((done, total));
            }
        },
    )
    .unwrap();
    assert_eq!(report.moved, 1);
    let steps = steps.into_inner();
    let &(done, total) = steps.last().unwrap();
    // Four note paths (old and new location of the moved one), `folder`, `assets` and `.trash`.
    assert_eq!((done, total), (7, 7));
    assert!(steps.iter().all(|step| step.1 == total));
    assert!(steps.windows(2).all(|pair| pair[0].0 <= pair[1].0));
}

#[test]
fn windows_account_encoding_preserves_case_and_distinctions() {
    let lower = windows_account("webdav:user@https://example.com/dav/").unwrap();
    let upper = windows_account("webdav:user@https://example.com/Dav/").unwrap();
    let escaped = windows_account("webdav:user@https://example.com/%44av/").unwrap();
    let sigma = windows_account("webdav:σ@https://example.com/dav/").unwrap();
    let final_sigma = windows_account("webdav:ς@https://example.com/dav/").unwrap();

    assert_eq!(lower, "webdav:user@https://example.com/dav/");
    assert_eq!(upper, "webdav:user@https://example.com/%44av/");
    assert_eq!(escaped, "webdav:user@https://example.com/%2544av/");
    let encoded = [
        lower.as_str(),
        upper.as_str(),
        escaped.as_str(),
        sigma.as_str(),
        final_sigma.as_str(),
    ];
    for value in encoded {
        assert!(value
            .bytes()
            .all(|byte| byte.is_ascii() && !byte.is_ascii_uppercase()));
    }
    let folded: std::collections::BTreeSet<_> = encoded.into_iter().map(case_key).collect();
    assert_eq!(folded.len(), encoded.len());
}

#[test]
fn windows_account_enforces_windows_length_limit() {
    let prefix = "webdav:user@https://example.com/";
    let exact = format!(
        "{prefix}{}",
        "a".repeat(WINDOWS_MAX_ACCOUNT_LEN - prefix.len())
    );
    let encoded = windows_account(&exact).unwrap();
    assert_eq!(encoded.len(), WINDOWS_MAX_ACCOUNT_LEN);

    let over = format!("{exact}a");
    let error = windows_account(&over).unwrap_err();
    assert!(matches!(error, CredentialError::AccountTooLong));
    assert!(!error.is_missing());
    assert_eq!(
        error.to_string(),
        "the WebDAV address is too long to store its password on Windows"
    );

    // Percent-encoding an uppercase byte expands it to 3 bytes (%41).
    let exact_escaped = format!(
        "{prefix}{}A",
        "a".repeat(WINDOWS_MAX_ACCOUNT_LEN - prefix.len() - 3)
    );
    assert_eq!(
        windows_account(&exact_escaped).unwrap().len(),
        WINDOWS_MAX_ACCOUNT_LEN
    );
    let over_escaped = format!(
        "{prefix}{}A",
        "a".repeat(WINDOWS_MAX_ACCOUNT_LEN - prefix.len() - 2)
    );
    assert!(over_escaped.len() < WINDOWS_MAX_ACCOUNT_LEN);
    assert!(matches!(
        windows_account(&over_escaped),
        Err(CredentialError::AccountTooLong)
    ));
}

#[test]
fn case_insensitive_sync_rejects_ntfs_upcase_aliases() {
    assert_eq!(case_key("K.md"), "k.md");
    assert_eq!(case_key("K.md"), case_key("\u{212A}.md"));
    assert_eq!(case_key("σ.md"), case_key("ς.md"));
    assert_eq!(case_key("Σ.md"), case_key("σ.md"));
    assert_eq!(case_key("\u{1F80}.md"), case_key("\u{1F88}.md"));
    assert_eq!(case_key("ſ.md"), case_key("s.md"));
    assert_ne!(case_key("straße.md"), case_key("strasse.md"));

    let pair = Fixture::new();
    fs::write(pair.a.root().join("σ.md"), "sigma\n").unwrap();
    pair.remote.create("ς.md", b"final sigma\n").unwrap();
    let Err(Error::Invalid(message)) = sync_case_insensitive(&pair.a, &pair.remote) else {
        panic!("expected a case-collision error for σ.md and ς.md");
    };
    assert!(message.contains("paths differ only by case"), "{message}");

    let pair = Fixture::new();
    fs::write(pair.a.root().join("Note.md"), "upper\n").unwrap();
    pair.remote.create("note.md", b"lower\n").unwrap();
    let Err(Error::Invalid(message)) = sync_case_insensitive(&pair.a, &pair.remote) else {
        panic!("expected a case-collision error for Note.md and note.md");
    };
    assert!(message.contains("paths differ only by case"), "{message}");
}

fn seed_case_file(pair: &Fixture, path: &str, content: &str) {
    let path = pair.a.root().join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    sync_case_insensitive(&pair.a, &pair.remote).unwrap();
}

fn rename_on_disk(root: &Path, old: &str, new: &str) {
    let source = root.join(old);
    let temporary = source.with_extension("moving");
    fs::rename(source, &temporary).unwrap();
    fs::rename(temporary, root.join(new)).unwrap();
}

fn has_spelling(root: &Path, path: &str) -> bool {
    let path = root.join(path);
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .any(|entry| entry.unwrap().file_name() == path.file_name().unwrap())
}

fn assert_case_file(pair: &Fixture, old: &str, new: &str, content: &str) {
    for root in [
        pair.a.root(),
        pair.remote.local_root().unwrap(),
        &pair.a.root().join(".notepad/base"),
    ] {
        assert!(has_spelling(root, new), "{}", root.display());
        assert!(!has_spelling(root, old), "{}", root.display());
        assert_eq!(fs::read_to_string(root.join(new)).unwrap(), content);
    }
}

#[test]
fn local_case_rename_moves_remote_and_base() {
    let pair = Fixture::new();
    seed_case_file(&pair, "note.md", "note\n");
    rename_on_disk(pair.a.root(), "note.md", "Note.md");

    assert_eq!(
        sync_case_insensitive(&pair.a, &pair.remote).unwrap(),
        crate::SyncReport {
            moved: 1,
            ..Default::default()
        }
    );
    assert_case_file(&pair, "note.md", "Note.md", "note\n");
    assert!(matches!(
        pair.remote.move_file("note.md", "NOTE.md", None),
        Err(Error::Changed(path)) if path == "note.md"
    ));
    assert_eq!(
        sync_case_insensitive(&pair.a, &pair.remote).unwrap(),
        crate::SyncReport::default()
    );
}

#[test]
fn remote_case_rename_updates_local_spelling_base_and_index() {
    let pair = Fixture::new();
    seed_case_file(&pair, "notes/note.md", "note\n");
    rename_on_disk(
        pair.remote.local_root().unwrap(),
        "notes/note.md",
        "notes/Note.md",
    );

    let report = sync_case_insensitive(&pair.a, &pair.remote).unwrap();
    assert_eq!(
        report,
        crate::SyncReport {
            moved: 1,
            ..Default::default()
        }
    );
    assert_case_file(&pair, "notes/note.md", "notes/Note.md", "note\n");
    let entries = Index::open(&pair.a).unwrap().entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, Path::new("notes/Note.md"));
    assert_eq!(entries[0].sync_state, SyncState::Synced);
}

#[test]
fn case_rename_merges_concurrent_edits_at_the_new_path() {
    for local_moved in [false, true] {
        let pair = Fixture::new();
        seed_case_file(&pair, "note.md", "first\n\nmiddle\n\nlast\n");
        let remote_root = pair.remote.local_root().unwrap();
        let moved_root = if local_moved {
            pair.a.root()
        } else {
            remote_root
        };
        rename_on_disk(moved_root, "note.md", "Note.md");
        let (local, remote) = if local_moved {
            ("Note.md", "note.md")
        } else {
            ("note.md", "Note.md")
        };
        fs::write(pair.a.root().join(local), "local\n\nmiddle\n\nlast\n").unwrap();
        pair.remote
            .put(remote, b"first\n\nmiddle\n\nremote\n", None)
            .unwrap();

        let report = sync_case_insensitive(&pair.a, &pair.remote).unwrap();
        assert_eq!(report.moved, 1);
        assert_eq!(report.merged, 1);
        assert_eq!(report.deleted_local, 0);
        assert_eq!(report.deleted_remote, 0);
        assert!(report.conflicts.is_empty());
        assert_case_file(&pair, "note.md", "Note.md", "local\n\nmiddle\n\nremote\n");
    }
}

#[test]
fn case_rename_aborts_when_the_remote_changes_during_move() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let pair = Fixture::new();
    seed_case_file(&pair, "note.md", "note\n");
    rename_on_disk(pair.a.root(), "note.md", "Note.md");
    let edited = AtomicBool::new(false);
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.on_request = Box::new(|operation, path| {
        if operation == "move" && !edited.swap(true, SeqCst) {
            pair.remote.put(path, b"edited\n", None).unwrap();
        }
    });
    assert!(matches!(
        sync_case_insensitive(&pair.a, &remote),
        Err(Error::Changed(_))
    ));
    assert!(has_spelling(
        &pair.a.root().join(".notepad/base"),
        "note.md"
    ));
    assert_eq!(pair.remote_bytes("note.md"), b"edited\n");

    sync_case_insensitive(&pair.a, &remote).unwrap();
    assert_case_file(&pair, "note.md", "Note.md", "edited\n");
}

#[test]
fn case_rename_resumes_when_only_base_has_the_old_spelling() {
    use std::sync::atomic::Ordering::SeqCst;
    for local_moved_first in [false, true] {
        let pair = Fixture::new();
        seed_case_file(&pair, "note.md", "note\n");
        let local = pair.a.root();
        let remote_root = pair.remote.local_root().unwrap();
        let sides = if local_moved_first {
            [local, remote_root]
        } else {
            [remote_root, local]
        };
        for root in sides {
            rename_on_disk(root, "note.md", "Note.md");
        }

        let remote = CheckedRemote::new(&pair.remote, &pair.a);
        assert_eq!(
            sync_case_insensitive(&pair.a, &remote).unwrap(),
            crate::SyncReport::default()
        );
        // 一次重新驗證下載可接受：重點是不產生傳輸或衝突。
        assert!(remote.downloads.load(SeqCst) <= 1);
        assert_case_file(&pair, "note.md", "Note.md", "note\n");
        let cache = fs::read(local.join(".notepad/sync-etags")).unwrap();
        let cache: serde_json::Value = serde_json::from_slice(&cache).unwrap();
        assert!(cache.get("note.md").is_none());
        assert!(cache.get("Note.md").is_some());
    }
}

#[test]
fn different_case_renames_abort_the_whole_plan() {
    let pair = Fixture::new();
    seed_case_file(&pair, "alpha.md", "alpha\n");
    seed_case_file(&pair, "note.md", "note\n");
    let remote = pair.remote.local_root().unwrap();
    rename_on_disk(pair.a.root(), "alpha.md", "Alpha.md");
    rename_on_disk(pair.a.root(), "note.md", "nOte.md");
    rename_on_disk(remote, "note.md", "noTE.md");

    let Err(Error::Invalid(message)) = sync_case_insensitive(&pair.a, &pair.remote) else {
        panic!("expected a case collision for different renames");
    };
    assert_eq!(message, "paths differ only by case: nOte.md, noTE.md");
    let base = pair.a.root().join(".notepad/base");
    for (root, paths) in [
        (pair.a.root(), ["Alpha.md", "nOte.md"]),
        (remote, ["alpha.md", "noTE.md"]),
        (base.as_path(), ["alpha.md", "note.md"]),
    ] {
        assert!(paths.into_iter().all(|path| has_spelling(root, path)));
    }
}

#[test]
fn directory_case_rename_still_collides() {
    let pair = Fixture::new();
    seed_case_file(&pair, "Dir/note.md", "note\n");
    rename_on_disk(pair.a.root(), "Dir", "dir");

    let Err(Error::Invalid(message)) = sync_case_insensitive(&pair.a, &pair.remote) else {
        panic!("expected a case collision for a directory rename");
    };
    assert_eq!(
        message,
        "paths differ only by case: Dir/note.md, dir/note.md"
    );
    assert!(has_spelling(pair.remote.local_root().unwrap(), "Dir"));
    assert!(has_spelling(&pair.a.root().join(".notepad/base"), "Dir"));
    assert!(has_spelling(pair.a.root(), "dir"));
}

#[test]
fn stranded_case_temps_recover_in_vault_base_and_local_remote() {
    let pair = Fixture::new();
    let old = "notes/σ.md";
    let new = "notes/Σ.md";
    seed_case_file(&pair, old, "note\n");
    rename_on_disk(pair.remote.local_root().unwrap(), old, new);
    let temp = "notes/.notepad-case-00000000000000000000000000-cea32e6d64";
    let base = pair.a.root().join(".notepad/base");
    let remote = pair.remote.local_root().unwrap();

    for (root, name) in [(pair.a.root(), old), (base.as_path(), new), (remote, new)] {
        fs::rename(root.join(name), root.join(temp)).unwrap();
        assert_eq!(
            sync_case_insensitive(&pair.a, &pair.remote).unwrap(),
            crate::SyncReport::default()
        );
        assert_case_file(&pair, old, new, "note\n");
        assert!(!has_spelling(root, temp));
    }
}

#[test]
fn case_temp_recovery_preserves_an_occupied_destination() {
    for (location, occupied) in [
        ("vault", "Note.md"),
        ("base", "NOTE.md"),
        ("remote", "NOTE.md"),
    ] {
        let pair = Fixture::new();
        seed_case_file(&pair, "note.md", "note\n");
        let base = pair.a.root().join(".notepad/base");
        let root = match location {
            "vault" => pair.a.root(),
            "base" => base.as_path(),
            "remote" => pair.remote.local_root().unwrap(),
            _ => unreachable!(),
        };
        let temp = ".notepad-case-00000000000000000000000000-4e6f74652e6d64";
        fs::rename(root.join("note.md"), root.join(temp)).unwrap();
        fs::write(root.join(occupied), "occupant\n").unwrap();

        let Err(Error::Invalid(message)) = sync_case_insensitive(&pair.a, &pair.remote) else {
            panic!("expected an occupied case rename destination");
        };
        assert!(message.contains(temp), "{message}");
        assert_eq!(fs::read_to_string(root.join(temp)).unwrap(), "note\n");
        assert_eq!(
            fs::read_to_string(root.join(occupied)).unwrap(),
            "occupant\n"
        );
    }
}

#[test]
fn case_insensitive_sync_ignores_remote_case_temps_with_lowercase_hex() {
    let pair = Fixture::new();
    let temp = ".notepad-case-00000000000000000000000000-4e6f74652e6d64";
    let ordinary = ".notepad-case-00000000000000000000000000-4E6F74652E6D64";
    pair.remote.create(ordinary, b"ordinary\n").unwrap();
    let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
    remote.extra_entries.push(crate::RemoteEntry {
        path: temp.into(),
        is_dir: false,
        etag: None,
        modified: None,
        size: 0,
    });
    remote.on_request = Box::new(|_, path| assert_ne!(path, temp));

    assert_eq!(
        sync_case_insensitive(&pair.a, &remote).unwrap().downloaded,
        1
    );
    assert_eq!(
        sync_case_insensitive(&pair.a, &remote).unwrap(),
        crate::SyncReport::default()
    );
    assert!(!has_spelling(pair.a.root(), temp));
    assert!(!pair.a.root().join("Note.md").exists());
    assert_eq!(
        fs::read(pair.a.root().join(ordinary)).unwrap(),
        b"ordinary\n"
    );
}

#[test]
fn duplicate_and_non_utf8_notes_sync_as_separate_files() {
    use notepad_vault::SkipReason;

    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let path = format!("{id}.md");
    let original = pair.remote_bytes(&path);
    let copy = format!("copy/{path}");
    let bad = "bad.md";
    fs::create_dir(pair.a.root().join("copy")).unwrap();
    fs::write(pair.a.root().join(&copy), b"copy\n").unwrap();
    fs::write(pair.a.root().join(bad), [0xff]).unwrap();

    sync(&pair.a, &pair.remote).unwrap();
    assert_eq!(pair.remote_bytes(&copy), b"copy\n");
    assert_eq!(pair.remote_bytes(bad), [0xff]);
    sync(&pair.b, &pair.remote).unwrap();
    assert_eq!(fs::read(pair.b.root().join(&copy)).unwrap(), b"copy\n");
    assert_eq!(fs::read(pair.b.root().join(bad)).unwrap(), [0xff]);

    fs::write(pair.b.root().join(&copy), b"edited copy\n").unwrap();
    fs::write(pair.b.root().join(bad), [0xfe]).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    for vault in [&pair.a, &pair.b] {
        assert_eq!(fs::read(vault.root().join(&path)).unwrap(), original);
        assert_eq!(
            fs::read(vault.root().join(&copy)).unwrap(),
            b"edited copy\n"
        );
        assert_eq!(fs::read(vault.root().join(bad)).unwrap(), [0xfe]);
        let (notes, skipped) = vault.scan_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].path, Path::new(&path));
        assert_eq!(skipped.len(), 2);
        assert!(skipped
            .iter()
            .any(|file| file.path == Path::new(&copy) && file.reason == SkipReason::Duplicate));
        assert!(skipped
            .iter()
            .any(|file| file.path == Path::new(bad) && file.reason == SkipReason::NotUtf8));
        let entries = Index::open(vault).unwrap().entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, Path::new(&path));
        assert_eq!(entries[0].sync_state, SyncState::Synced);
    }

    // If the winner becomes invalid, its readable duplicate must not enter the index.
    fs::write(pair.a.root().join(&path), [0xfd]).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    for vault in [&pair.a, &pair.b] {
        assert!(Index::open(vault).unwrap().entries().unwrap().is_empty());
        assert_eq!(fs::read(vault.root().join(&path)).unwrap(), [0xfd]);
        assert_eq!(
            fs::read(vault.root().join(&copy)).unwrap(),
            b"edited copy\n"
        );
    }

    // Removing the winner promotes the already synced duplicate.
    fs::remove_file(pair.a.root().join(&path)).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    for vault in [&pair.a, &pair.b] {
        let entries = Index::open(vault).unwrap().entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, Path::new(&copy));
        assert_eq!(entries[0].sync_state, SyncState::Synced);
    }
}

#[cfg(unix)]
#[test]
fn unreadable_local_note_is_never_synced_as_a_deletion() {
    use std::os::unix::fs::PermissionsExt;

    let pair = Fixture::new();
    let id = pair.seed("original\n");
    let path = format!("{id}.md");
    let local = pair.a.root().join(&path);
    let original = pair.remote_bytes(&path);
    // This path sorts before any generated ULID, so it completes before the error.
    fs::write(pair.a.root().join("0.md"), b"finished\n").unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&local).is_err() {
        let error = sync(&pair.a, &pair.remote).unwrap_err();
        assert!(error.to_string().contains(&path));
        assert_eq!(pair.remote_bytes(&path), original);
        assert!(local.exists());
        assert_eq!(pair.remote_bytes("0.md"), b"finished\n");
        assert_eq!(
            fs::read(pair.a.root().join(".notepad/base/0.md")).unwrap(),
            b"finished\n"
        );
    }
    fs::set_permissions(&local, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read(local).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn unreadable_local_file_blocks_moves_in_either_direction() {
    use std::os::unix::fs::PermissionsExt;

    for case_rename in [false, true] {
        for local_moved in [false, true] {
            let pair = Fixture::new();
            let id = pair.seed("original\n");
            let old = format!("{id}.md");
            let new = if case_rename {
                format!("{id}.MD")
            } else {
                format!("folder/{old}")
            };
            let remote_root = pair.remote.local_root().unwrap();
            let moved_root = if local_moved {
                pair.a.root()
            } else {
                remote_root
            };
            fs::create_dir_all(moved_root.join(&new).parent().unwrap()).unwrap();
            rename_on_disk(moved_root, &old, &new);
            let local_path = if local_moved { &new } else { &old };
            let remote_path = if local_moved { &old } else { &new };
            let local = pair.a.root().join(local_path);
            let original = fs::read(&local).unwrap();
            fs::set_permissions(&local, fs::Permissions::from_mode(0o000)).unwrap();
            if fs::read(&local).is_err() {
                let error = if case_rename {
                    sync_case_insensitive(&pair.a, &pair.remote).unwrap_err()
                } else {
                    sync(&pair.a, &pair.remote).unwrap_err()
                };
                assert!(error.to_string().contains(local_path.as_str()));
                assert!(has_spelling(pair.a.root(), local_path));
                assert!(has_spelling(remote_root, remote_path));
                assert_eq!(pair.remote_bytes(remote_path), original);
                assert_eq!(
                    fs::read(pair.a.root().join(".notepad/base").join(&old)).unwrap(),
                    original
                );
            }
            fs::set_permissions(&local, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(fs::read(local).unwrap(), original);
        }
    }
}

#[test]
fn case_renamed_markdown_with_invalid_utf8_does_not_abort_the_batch() {
    for local_moved in [false, true] {
        let pair = Fixture::new();
        seed_case_file(&pair, "a.md", "a\n");
        seed_case_file(&pair, "b.md", "b\n");
        let remote = pair.remote.local_root().unwrap();
        let (moved_root, local_a) = if local_moved {
            (pair.a.root(), "A.md")
        } else {
            (remote, "a.md")
        };
        rename_on_disk(moved_root, "a.md", "A.md");
        rename_on_disk(moved_root, "b.md", "B.md");
        let bytes = b"invalid \xff\n";
        fs::write(pair.a.root().join(local_a), bytes).unwrap();

        let report = sync_case_insensitive(&pair.a, &pair.remote).unwrap();
        assert_eq!(report.moved, 2);
        for root in [pair.a.root(), remote, &pair.a.root().join(".notepad/base")] {
            assert!(!has_spelling(root, "a.md"));
            assert!(has_spelling(root, "A.md"));
            assert_eq!(fs::read(root.join("A.md")).unwrap(), bytes);
        }
        assert_case_file(&pair, "b.md", "B.md", "b\n");
        let entries = Index::open(&pair.a).unwrap().entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, Path::new("B.md"));
    }
}

#[test]
fn switching_remotes_discards_stranded_case_temps_in_old_base() {
    let pair = Fixture::new();
    seed_case_file(&pair, "note.md", "note\n");
    let base = pair.a.root().join(".notepad/base");
    let temp = ".notepad-case-00000000000000000000000000-4e6f74652e6d64";
    fs::rename(base.join("note.md"), base.join(temp)).unwrap();
    fs::write(base.join("Note.md"), "stale\n").unwrap();

    let new_remote = LocalDirRemote::open(pair.temp.path().join("new-remote")).unwrap();
    let report = sync_case_insensitive(&pair.a, &new_remote).unwrap();
    assert_eq!(
        report,
        crate::SyncReport {
            uploaded: 1,
            ..Default::default()
        }
    );
    assert!(!has_spelling(&base, temp));
    assert_eq!(new_remote.get("note.md").unwrap().unwrap().bytes, b"note\n");
}

#[test]
fn case_rename_reports_changed_if_local_parent_disappears_during_remote_move() {
    for replace_with_file in [false, true] {
        let pair = Fixture::new();
        seed_case_file(&pair, "notes/note.md", "note\n");
        rename_on_disk(pair.a.root(), "notes/note.md", "notes/Note.md");
        let parent = pair.a.root().join("notes");
        let mut remote = CheckedRemote::new(&pair.remote, &pair.a);
        remote.on_request = Box::new(|operation, _| {
            if operation == "move" {
                fs::remove_dir_all(&parent).unwrap();
                if replace_with_file {
                    fs::write(&parent, "replacement\n").unwrap();
                }
            }
        });

        assert!(matches!(
            sync_case_insensitive(&pair.a, &remote),
            Err(Error::Changed(path)) if path == "notes/Note.md"
        ));
        assert!(has_spelling(
            &pair.a.root().join(".notepad/base"),
            "notes/note.md"
        ));
    }
}

#[test]
fn first_sync_removes_stale_index_entry_after_directory_case_rename() {
    let pair = Fixture::new();
    fs::create_dir(pair.a.root().join("Sub")).unwrap();
    fs::write(pair.a.root().join("Sub/note.md"), "note\n").unwrap();
    let note = pair.a.read_path(Path::new("Sub/note.md")).unwrap();
    let index = Index::open(&pair.a).unwrap();
    index
        .upsert(&notepad_index::Entry::from_note(&note, SyncState::Modified))
        .unwrap();
    rename_on_disk(pair.a.root(), "Sub", "sub");

    sync_case_insensitive(&pair.a, &pair.remote).unwrap();
    let entries = index.entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, Path::new("sub/note.md"));
}

fn listing(files: &[&str], dirs: &[&str]) -> Listing {
    let mut listing = Listing::default();
    for (paths, directory) in [(files, false), (dirs, true)] {
        for &path in paths {
            listing
                .insert(path.into(), directory, false, false)
                .unwrap();
        }
    }
    listing
}

#[test]
fn case_rename_planner_covers_all_presence_combinations() {
    let (old, new) = ("notes/note.md", "notes/Note.md");
    let base = listing(&[old], &[]);
    let sets: [&[&str]; 4] = [&[], &[old], &[new], &[old, new]];
    for (l, local) in sets.into_iter().enumerate() {
        for (r, remote) in sets.into_iter().enumerate() {
            let local = listing(local, &[]);
            let remote = listing(remote, &[]);
            let plan = plan_case_renames(&local, &remote, &base);
            let side = match (l, r) {
                (2, 1) => CaseSide::Remote,
                (1, 2) => CaseSide::Local,
                (2, 2) => CaseSide::BaseOnly,
                (0 | 1, 0 | 1) => {
                    assert!(plan.unwrap().is_empty());
                    continue;
                }
                _ => {
                    assert!(matches!(plan, Err(Error::Invalid(message)) if message ==
                        "paths differ only by case: notes/Note.md, notes/note.md"));
                    continue;
                }
            };
            assert_eq!(plan.unwrap(), [CaseRename { old, new, side }]);
        }
    }
}

#[test]
fn case_rename_planner_rejects_ambiguous_groups() {
    let old = "note.md";
    let new = "Note.md";
    for (local, remote, base) in [
        (
            listing(&[new], &[]),
            listing(&[old], &[]),
            listing(&[], &[]),
        ),
        (
            listing(&[new], &[]),
            listing(&[old], &[]),
            listing(&[old, new], &[]),
        ),
        (
            listing(&[new], &[]),
            listing(&["NOTE.md"], &[]),
            listing(&[old], &[]),
        ),
        (
            listing(&[new], &[]),
            listing(&[], &[old]),
            listing(&[new], &[]),
        ),
        (
            listing(&[new], &[]),
            listing(&["note.md/child"], &[]),
            listing(&[new], &[]),
        ),
        (
            listing(&["Dir/a.md"], &[]),
            listing(&["dir/b.md"], &[]),
            listing(&[], &[]),
        ),
    ] {
        assert!(matches!(plan_case_renames(&local, &remote, &base),
            Err(Error::Invalid(message)) if message.starts_with("paths differ only by case: ")));
    }

    for count in [48, 49] {
        let old = format!("a{}.md", "é".repeat(count));
        let new = format!("A{}.md", "é".repeat(count));
        let local = listing(&[&new], &[]);
        let remote = listing(&[&old], &[]);
        let plan = plan_case_renames(&local, &remote, &remote);
        assert_eq!(plan.is_ok(), count == 48);
    }
}

#[test]
fn case_rename_planner_rejects_a_case_temp_as_the_destination() {
    let old = ".NOTEPAD-CASE-00000000000000000000000000-4e6f74652e6d64";
    let new = ".notepad-case-00000000000000000000000000-4e6f74652e6d64";
    let base = listing(&[old], &[]);
    let remote = listing(&[new], &[]);
    assert!(matches!(
        plan_case_renames(&base, &remote, &base),
        Err(Error::Invalid(message)) if message.starts_with("paths differ only by case: ")
    ));
}

#[test]
#[cfg(not(windows))]
fn windows_incompatible_paths_lists_invalid_names_sorted() {
    let temp = tempdir().unwrap();
    fs::write(temp.path().join("ok.md"), b"ok").unwrap();
    fs::write(temp.path().join("con.md"), b"bad").unwrap();
    fs::write(temp.path().join("a."), b"bad").unwrap();
    fs::write(temp.path().join("a:b.md"), b"bad").unwrap();
    fs::create_dir_all(temp.path().join("bad:dir")).unwrap();
    fs::write(temp.path().join("bad:dir").join("inside.md"), b"bad").unwrap();
    fs::create_dir_all(temp.path().join(".notepad")).unwrap();
    fs::write(temp.path().join(".notepad").join("nul"), b"ignored").unwrap();

    assert_eq!(
        crate::windows_incompatible_paths(temp.path()).unwrap(),
        vec![
            "a.".to_string(),
            "a:b.md".to_string(),
            "bad:dir".to_string(),
            "con.md".to_string(),
        ]
    );
}

const ENCRYPTION_PASSWORD: &str = "correct horse battery staple";
const NEW_ENCRYPTION_PASSWORD: &str = "another long password";
const ENCRYPTION_ACCOUNT: &str = "local:encryption-test";

#[test]
fn encryption_migrates_both_vaults_and_supports_password_changes() {
    use crate::crypto::{ENCRYPTED_PREFIX, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    let first = pair.seed("first\n");
    let second = pair
        .b
        .create_note_with_text("Second", None, "second\n")
        .unwrap();
    sync(&pair.b, &pair.remote).unwrap();
    let third = pair
        .a
        .create_note_with_text("Third", None, "third\n")
        .unwrap();
    fs::create_dir_all(pair.a.root().join("empty/nested")).unwrap();
    sync(&pair.a, &pair.remote).unwrap();
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let a_keys = MemoryKeyStore::default();
    let b_keys = MemoryKeyStore::default();
    let account = ENCRYPTION_ACCOUNT;
    let limit = DeletionLimit::default();

    assert_eq!(
        encryption::status(&pair.a, &remote, &a_keys, account).unwrap(),
        State::Off
    );
    assert!(matches!(
        encryption::enable(
            &pair.a,
            &remote,
            &a_keys,
            account,
            "short",
            Deletions::Ask,
            limit
        ),
        Err(Error::WeakPassword)
    ));
    encryption::enable(
        &pair.a,
        &remote,
        &a_keys,
        account,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();

    let paths = [first, second, third].map(|id| format!("{id}.md"));
    let mut ciphertext = Vec::new();
    for entry in remote.list().unwrap() {
        if entry.path == KEY_FILE_NAME || entry.path == ENCRYPTED_PREFIX.trim_end_matches('/') {
            continue;
        }
        let name = entry.path.strip_prefix(ENCRYPTED_PREFIX).unwrap();
        assert!(name.split('/').all(|segment| {
            !segment.is_empty()
                && segment.len() <= 200
                && segment
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'z' | b'2'..=b'7'))
        }));
        if !entry.is_dir {
            let bytes = remote.get(&entry.path).unwrap().unwrap().bytes;
            assert!(bytes.starts_with(b"HNE1"));
            ciphertext.push((entry.path, bytes));
        }
    }
    assert!(ciphertext.len() >= paths.len());
    for path in &paths {
        assert!(pair.a.root().join(path).is_file());
        assert!(remote.get(path).unwrap().is_none());
    }
    assert_eq!(
        encryption::status(&pair.a, &remote, &a_keys, account).unwrap(),
        State::Unlocked
    );
    assert_eq!(
        encryption::status(&pair.b, &remote, &b_keys, account).unwrap(),
        State::Locked
    );
    assert!(matches!(
        encryption::resolve(&pair.b, &remote, &b_keys, account, false),
        Err(Error::EncryptionLocked)
    ));
    assert!(matches!(
        encryption::unlock(&remote, &b_keys, account, "wrong"),
        Err(Error::WrongPassword)
    ));
    encryption::unlock(&remote, &b_keys, account, ENCRYPTION_PASSWORD).unwrap();
    let b_remote = encryption::resolve(&pair.b, &remote, &b_keys, account, false).unwrap();
    sync(&pair.b, &*b_remote).unwrap();
    for path in &paths {
        assert_eq!(
            fs::read(pair.a.root().join(path)).unwrap(),
            fs::read(pair.b.root().join(path)).unwrap()
        );
    }
    assert!(pair.b.root().join("empty/nested").is_dir());

    assert!(matches!(
        encryption::change_password(&remote, &a_keys, account, ENCRYPTION_PASSWORD, "short"),
        Err(Error::WeakPassword)
    ));
    encryption::change_password(
        &remote,
        &a_keys,
        account,
        ENCRYPTION_PASSWORD,
        NEW_ENCRYPTION_PASSWORD,
    )
    .unwrap();
    for (path, bytes) in &ciphertext {
        assert_eq!(remote.get(path).unwrap().unwrap().bytes, *bytes);
    }
    // Rewrapping retains the key ID and the already unlocked device's access.
    assert_eq!(
        encryption::status(&pair.b, &remote, &b_keys, account).unwrap(),
        State::Unlocked
    );
    encryption::forget(&b_keys, account).unwrap();
    assert!(matches!(
        encryption::unlock(&remote, &b_keys, account, ENCRYPTION_PASSWORD),
        Err(Error::WrongPassword)
    ));
    encryption::unlock(&remote, &b_keys, account, NEW_ENCRYPTION_PASSWORD).unwrap();
    let b_remote = encryption::resolve(&pair.b, &remote, &b_keys, account, false).unwrap();
    for path in &paths {
        assert_eq!(
            b_remote.get(path).unwrap().unwrap().bytes,
            fs::read(pair.b.root().join(path)).unwrap()
        );
    }

    assert!(matches!(
        encryption::disable(
            &pair.b,
            &remote,
            &b_keys,
            account,
            ENCRYPTION_PASSWORD,
            Deletions::Ask,
            limit
        ),
        Err(Error::WrongPassword)
    ));
    encryption::disable(
        &pair.b,
        &remote,
        &b_keys,
        account,
        NEW_ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();
    assert_eq!(
        encryption::status(&pair.b, &remote, &b_keys, account).unwrap(),
        State::Off
    );
    assert!(remote
        .list()
        .unwrap()
        .iter()
        .all(|entry| !crate::remote::reserved(&entry.path)));
    assert!(remote.local_root().unwrap().join("empty/nested").is_dir());
    for path in &paths {
        assert_eq!(
            remote.get(path).unwrap().unwrap().bytes,
            fs::read(pair.b.root().join(path)).unwrap()
        );
    }
    assert!(matches!(
        encryption::resolve(&pair.a, &remote, &a_keys, account, false),
        Err(Error::EncryptionLocked)
    ));
    encryption::confirm_unencrypted(&pair.a, &remote, &a_keys, account).unwrap();
    let plain = encryption::resolve(&pair.a, &remote, &a_keys, account, false).unwrap();
    sync(&pair.a, &*plain).unwrap();
    assert_eq!(plain.identity(), remote.identity());
}

#[test]
fn encryption_requires_an_empty_new_remote() {
    use crate::crypto::KEY_FILE_NAME;
    use crate::encryption::{self, MemoryKeyStore};

    let pair = Fixture::new();
    let id = pair.seed("plain\n");
    assert!(matches!(
        encryption::enable(
            &pair.a,
            &pair.remote,
            &MemoryKeyStore::default(),
            ENCRYPTION_ACCOUNT,
            ENCRYPTION_PASSWORD,
            Deletions::Ask,
            DeletionLimit::default(),
        ),
        Err(Error::Invalid(_))
    ));
    assert!(pair.remote.get(KEY_FILE_NAME).unwrap().is_none());
    assert_eq!(
        pair.remote_bytes(&format!("{id}.md")),
        fs::read(pair.a.root().join(format!("{id}.md"))).unwrap()
    );
}

#[test]
fn encryption_resumes_initial_upload_without_plain_files() {
    use crate::crypto::{KeyFile, KeyState, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    let id = pair.seed("resume\n");
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let (mut file, _) = KeyFile::create(ENCRYPTION_PASSWORD).unwrap();
    file.state = KeyState::Encrypting;
    remote
        .create(KEY_FILE_NAME, &file.to_json().unwrap())
        .unwrap();
    let keys = MemoryKeyStore::default();
    encryption::enable(
        &pair.a,
        &remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        DeletionLimit::default(),
    )
    .unwrap();
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap(),
        State::Unlocked
    );
    assert!(remote.get(&format!("{id}.md")).unwrap().is_none());
    let encrypted = encryption::resolve(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT, true).unwrap();
    assert_eq!(
        encrypted.get(&format!("{id}.md")).unwrap().unwrap().bytes,
        fs::read(pair.a.root().join(format!("{id}.md"))).unwrap()
    );
}

#[test]
fn conversion_conflict_copy_is_stable_across_retries() {
    use crate::engine::pull_only;

    let pair = Fixture::new();
    fs::write(pair.a.root().join("conflict.bin"), b"local").unwrap();
    pair.remote.create("conflict.bin", b"remote").unwrap();
    pull_only(&pair.a, &pair.remote).unwrap();
    pull_only(&pair.a, &pair.remote).unwrap();
    let copies: Vec<_> = fs::read_dir(pair.a.root())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "bin")
                && path.file_name().unwrap().to_string_lossy() != "conflict.bin"
        })
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read(&copies[0]).unwrap(), b"remote");
    assert_eq!(
        fs::read(pair.a.root().join("conflict.bin")).unwrap(),
        b"local"
    );
}

#[test]
fn conversion_merges_independent_notebook_edits() {
    use crate::engine::pull_only;

    let pair = Fixture::new();
    let path = format!(".notebooks/{}.md", NoteId::generate());
    let base = "first\nsecond\nthird\n";
    let file = pair.a.root().join(&path);
    let ancestor = pair.a.root().join(".notepad/base").join(&path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::create_dir_all(ancestor.parent().unwrap()).unwrap();
    fs::write(&file, "FIRST\nsecond\nthird\n").unwrap();
    fs::write(&ancestor, base).unwrap();
    fs::write(
        pair.a.root().join(".notepad/sync-remote"),
        pair.remote.identity().unwrap(),
    )
    .unwrap();
    pair.remote
        .create(&path, b"first\nsecond\nTHIRD\n")
        .unwrap();
    pull_only(&pair.a, &pair.remote).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "FIRST\nsecond\nTHIRD\n");
    assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn encryption_resumes_after_partial_decryption_cleanup() {
    use crate::crypto::{KeyFile, KeyState, ENCRYPTED_PREFIX, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    let first = format!("{}.md", pair.seed("first\n"));
    let second = format!(
        "{}.md",
        pair.a
            .create_note_with_text("Second", None, "second\n")
            .unwrap()
    );
    let first_bytes = pair.remote_bytes(&first);
    let second_bytes = fs::read(pair.a.root().join(&second)).unwrap();
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let keys = MemoryKeyStore::default();
    let account = ENCRYPTION_ACCOUNT;
    let limit = DeletionLimit::default();
    encryption::enable(
        &pair.a,
        &remote,
        &keys,
        account,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();
    let mut key_file =
        KeyFile::from_json(&remote.get(KEY_FILE_NAME).unwrap().unwrap().bytes).unwrap();
    let master = key_file.unlock(ENCRYPTION_PASSWORD).unwrap();
    let first_object = format!("{ENCRYPTED_PREFIX}{}", master.encrypt_name(&first).unwrap());
    let second_object = format!(
        "{ENCRYPTED_PREFIX}{}",
        master.encrypt_name(&second).unwrap()
    );
    key_file.state = KeyState::Decrypting;
    remote
        .put(KEY_FILE_NAME, &key_file.to_json().unwrap(), None)
        .unwrap();
    remote.create(&first, &first_bytes).unwrap();
    remote.delete(&first_object, None).unwrap();
    assert!(remote.get(&second_object).unwrap().is_some());

    let third = Vault::open(pair.temp.path().join("third")).unwrap();
    let third_keys = MemoryKeyStore::default();
    assert_eq!(
        encryption::status(&third, &remote, &third_keys, account).unwrap(),
        State::Decrypting
    );
    assert!(matches!(
        encryption::resolve(&third, &remote, &third_keys, account, false),
        Err(Error::EncryptionLocked)
    ));
    encryption::disable(
        &third,
        &remote,
        &third_keys,
        account,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();
    assert_eq!(remote.get(&first).unwrap().unwrap().bytes, first_bytes);
    assert_eq!(remote.get(&second).unwrap().unwrap().bytes, second_bytes);
    assert_eq!(fs::read(third.root().join(&first)).unwrap(), first_bytes);
    assert_eq!(fs::read(third.root().join(&second)).unwrap(), second_bytes);
    assert!(remote
        .list()
        .unwrap()
        .iter()
        .all(|entry| !crate::remote::reserved(&entry.path)));
}

#[test]
fn plain_sync_rejects_encryption_reserved_paths() {
    use crate::crypto::{ENCRYPTED_PREFIX, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore};

    let pair = Fixture::new();
    let orphan = format!("{ENCRYPTED_PREFIX}orphan");
    pair.remote.create(&orphan, b"ciphertext").unwrap();
    pair.remote.create(KEY_FILE_NAME, b"key file").unwrap();
    pair.remote.create("visible.md", b"visible\n").unwrap();
    assert!(matches!(
        sync(&pair.a, &pair.remote),
        Err(Error::EncryptionLocked)
    ));
    assert!(!pair.a.root().join(KEY_FILE_NAME).exists());
    assert!(!pair.a.root().join(&orphan).exists());
    assert!(!pair.a.root().join("visible.md").exists());

    fs::write(pair.a.root().join(KEY_FILE_NAME), b"local reserved").unwrap();
    assert!(matches!(
        sync(&pair.a, &pair.remote),
        Err(Error::EncryptionLocked)
    ));
    assert_eq!(pair.remote_bytes(KEY_FILE_NAME), b"key file");
    assert_eq!(pair.remote_bytes(&orphan), b"ciphertext");
    pair.remote.delete(KEY_FILE_NAME, None).unwrap();
    assert!(matches!(
        encryption::resolve(
            &pair.b,
            &pair.remote,
            &MemoryKeyStore::default(),
            ENCRYPTION_ACCOUNT,
            false
        ),
        Err(Error::EncryptionLocked)
    ));
    assert!(matches!(
        sync(&pair.b, &pair.remote),
        Err(Error::EncryptionLocked)
    ));
    assert!(!pair.b.root().join(&orphan).exists());
    assert_eq!(pair.remote_bytes(&orphan), b"ciphertext");
}

#[test]
fn encrypted_remote_moves_deletes_and_preserves_empty_directories() {
    use crate::crypto::{KeyFile, ENCRYPTED_PREFIX, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore};

    let pair = Fixture::new();
    let keys = MemoryKeyStore::default();
    encryption::enable(
        &pair.a,
        &pair.remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        DeletionLimit::default(),
    )
    .unwrap();
    let remote =
        encryption::resolve(&pair.a, &pair.remote, &keys, ENCRYPTION_ACCOUNT, false).unwrap();
    assert!(remote
        .identity()
        .unwrap()
        .starts_with(&format!("{}#enc:", pair.remote.identity().unwrap())));
    let file = KeyFile::from_json(&pair.remote_bytes(KEY_FILE_NAME)).unwrap();
    let master = file.unlock(ENCRYPTION_PASSWORD).unwrap();
    let path = "virtual/child.md";
    let object = format!("{ENCRYPTED_PREFIX}{}", master.encrypt_name(path).unwrap());
    pair.remote
        .create(&object, &master.encrypt_content(path, b"child").unwrap())
        .unwrap();
    assert!(remote
        .list()
        .unwrap()
        .iter()
        .any(|entry| entry.path == "virtual" && entry.is_dir));
    assert!(matches!(
        remote.create("virtual", b"file"),
        Err(Error::Changed(_))
    ));
    assert!(matches!(
        remote.put("virtual", b"file", None),
        Err(Error::Changed(_))
    ));
    remote.delete(path, None).unwrap();
    let folder = "long folder".repeat(16);
    let from = format!("{folder}/source.md");
    let to = format!("{folder}/destination.md");
    remote.mkdir(&folder).unwrap();
    remote.mkdir(&format!("{folder}/empty")).unwrap();
    let tag = remote.create(&from, b"note contents").unwrap();
    assert!(matches!(
        remote.create(&folder, b"file"),
        Err(Error::Changed(_))
    ));
    assert!(matches!(remote.mkdir(&from), Err(Error::Changed(_))));
    assert!(matches!(
        remote.move_file(&from, &to, Some("wrong tag")),
        Err(Error::Changed(_))
    ));
    assert!(remote.get(&to).unwrap().is_none());
    remote.move_file(&from, &to, tag.as_deref()).unwrap();
    assert!(remote.get(&from).unwrap().is_none());
    let moved = remote.get(&to).unwrap().unwrap();
    assert_eq!(moved.bytes, b"note contents");
    assert_ne!(moved.etag, tag);
    assert!(remote.remove_empty_dir(&folder).is_err());
    let updated = remote.put(&to, b"updated", moved.etag.as_deref()).unwrap();
    assert_eq!(remote.get(&to).unwrap().unwrap().bytes, b"updated");
    assert!(matches!(
        remote.delete(&to, moved.etag.as_deref()),
        Err(Error::Changed(_))
    ));
    remote.delete(&to, updated.as_deref()).unwrap();
    remote.remove_empty_dir(&format!("{folder}/empty")).unwrap();
    assert!(remote
        .list()
        .unwrap()
        .iter()
        .any(|entry| entry.path == folder && entry.is_dir));
    remote.remove_empty_dir(&folder).unwrap();
    assert!(remote
        .list()
        .unwrap()
        .iter()
        .all(|entry| !entry.path.starts_with(&folder)));
}

#[test]
fn encryption_checks_key_identity_and_preserves_mass_deletion_error() {
    use crate::crypto::{KeyFile, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    let path = format!("{}.md", pair.seed("note\n"));
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let keys = MemoryKeyStore::default();
    let account = ENCRYPTION_ACCOUNT;
    let limit = DeletionLimit::default();
    encryption::enable(
        &pair.a,
        &remote,
        &keys,
        account,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();
    fs::remove_file(pair.a.root().join(&path)).unwrap();
    assert!(matches!(
        encryption::disable(
            &pair.a,
            &remote,
            &keys,
            account,
            ENCRYPTION_PASSWORD,
            Deletions::Ask,
            limit
        ),
        Err(Error::MassDeletion { .. })
    ));
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, account).unwrap(),
        State::Unlocked
    );
    let mut file = KeyFile::from_json(&remote.get(KEY_FILE_NAME).unwrap().unwrap().bytes).unwrap();
    file.key_id = if file.key_id == "0".repeat(32) {
        "1".repeat(32)
    } else {
        "0".repeat(32)
    };
    remote
        .put(KEY_FILE_NAME, &file.to_json().unwrap(), None)
        .unwrap();
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, account).unwrap(),
        State::Locked
    );
    assert!(matches!(
        encryption::resolve(&pair.a, &remote, &keys, account, false),
        Err(Error::EncryptionLocked)
    ));
}

#[test]
fn encryption_disable_accepts_confirmed_restore() {
    use crate::crypto::KEY_FILE_NAME;
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    let path = format!("{}.md", pair.seed("keep\n"));
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let keys = MemoryKeyStore::default();
    let limit = DeletionLimit::default();
    encryption::enable(
        &pair.a,
        &remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    )
    .unwrap();
    let expected = fs::read(pair.a.root().join(&path)).unwrap();
    fs::remove_file(pair.a.root().join(&path)).unwrap();
    let fingerprint = match encryption::disable(
        &pair.a,
        &remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        limit,
    ) {
        Err(Error::MassDeletion { fingerprint, .. }) => fingerprint,
        other => panic!("expected mass deletion, got {other:?}"),
    };
    encryption::disable(
        &pair.a,
        &remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Confirmed {
            fingerprint,
            restore: true,
        },
        limit,
    )
    .unwrap();
    assert_eq!(fs::read(pair.a.root().join(&path)).unwrap(), expected);
    assert!(remote.get(KEY_FILE_NAME).unwrap().is_none());
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap(),
        State::Off
    );
}

#[test]
fn encrypted_listing_ignores_system_files_before_decrypting_names() {
    use crate::crypto::ENCRYPTED_PREFIX;
    use crate::encryption::{self, MemoryKeyStore};

    let pair = Fixture::new();
    let keys = MemoryKeyStore::default();
    encryption::enable(
        &pair.a,
        &pair.remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        DeletionLimit::default(),
    )
    .unwrap();
    // LocalDirRemote filters these names itself, so simulate a backend returning them.
    let mut raw = CheckedRemote::new(&pair.remote, &pair.a);
    for name in [".DS_Store", "nested/Thumbs.db"] {
        raw.extra_entries.push(crate::RemoteEntry {
            path: format!("{ENCRYPTED_PREFIX}{name}"),
            is_dir: false,
            etag: None,
            modified: None,
            size: 8,
        });
    }
    let encrypted = encryption::resolve(&pair.a, &raw, &keys, ENCRYPTION_ACCOUNT, false).unwrap();
    encrypted.create("note.md", b"note").unwrap();
    assert!(encrypted
        .list()
        .unwrap()
        .iter()
        .any(|entry| entry.path == "note.md"));
    sync(&pair.a, &*encrypted).unwrap();
    assert_eq!(fs::read(pair.a.root().join("note.md")).unwrap(), b"note");
}

#[test]
fn encryption_missing_key_never_downgrades_without_confirmation() {
    use crate::crypto::{ENCRYPTED_PREFIX, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore, State};

    let pair = Fixture::new();
    pair.seed("private\n");
    let remote = LocalDirRemote::open(pair.temp.path().join("encrypted")).unwrap();
    let keys = MemoryKeyStore::default();
    encryption::enable(
        &pair.a,
        &remote,
        &keys,
        ENCRYPTION_ACCOUNT,
        ENCRYPTION_PASSWORD,
        Deletions::Ask,
        DeletionLimit::default(),
    )
    .unwrap();
    assert!(matches!(
        sync(&pair.b, &remote),
        Err(Error::EncryptionLocked)
    ));
    remote.delete(KEY_FILE_NAME, None).unwrap();
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap(),
        State::MissingKey
    );
    assert!(matches!(
        encryption::resolve(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT, false),
        Err(Error::EncryptionLocked)
    ));
    assert!(matches!(
        encryption::confirm_unencrypted(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT),
        Err(Error::EncryptionLocked)
    ));
    fs::remove_dir_all(
        remote
            .local_root()
            .unwrap()
            .join(ENCRYPTED_PREFIX.trim_end_matches('/')),
    )
    .unwrap();
    encryption::forget(&keys, ENCRYPTION_ACCOUNT).unwrap();
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap(),
        State::MissingKey
    );
    assert!(matches!(
        encryption::resolve(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT, true),
        Err(Error::EncryptionLocked)
    ));
    encryption::confirm_unencrypted(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap();
    assert_eq!(
        encryption::status(&pair.a, &remote, &keys, ENCRYPTION_ACCOUNT).unwrap(),
        State::Off
    );
}

#[test]
fn encryption_rejects_operations_in_incompatible_states() {
    use crate::crypto::{KeyFile, KeyState, KEY_FILE_NAME};
    use crate::encryption::{self, MemoryKeyStore};

    let pair = Fixture::new();
    let keys = MemoryKeyStore::default();
    let account = ENCRYPTION_ACCOUNT;
    let password = ENCRYPTION_PASSWORD;
    let limit = DeletionLimit::default();
    let enable = || {
        encryption::enable(
            &pair.a,
            &pair.remote,
            &keys,
            account,
            password,
            Deletions::Ask,
            limit,
        )
    };
    let disable = || {
        encryption::disable(
            &pair.a,
            &pair.remote,
            &keys,
            account,
            password,
            Deletions::Ask,
            limit,
        )
    };
    let change = || {
        encryption::change_password(
            &pair.remote,
            &keys,
            account,
            password,
            NEW_ENCRYPTION_PASSWORD,
        )
    };
    assert!(matches!(
        disable(),
        Err(Error::Invalid(message)) if message == "sync encryption is off"
    ));
    assert!(matches!(
        change(),
        Err(Error::Invalid(message)) if message == "sync encryption is off"
    ));
    let (mut file, _) = KeyFile::create(password).unwrap();
    pair.remote
        .create(KEY_FILE_NAME, &file.to_json().unwrap())
        .unwrap();
    assert!(matches!(
        enable(),
        Err(Error::Invalid(message)) if message == "sync encryption is already active"
    ));
    file.state = KeyState::Encrypting;
    pair.remote
        .put(KEY_FILE_NAME, &file.to_json().unwrap(), None)
        .unwrap();
    assert!(matches!(
        disable(),
        Err(Error::Invalid(message)) if message == "sync encryption is being enabled"
    ));
    assert!(matches!(
        change(),
        Err(Error::Invalid(message)) if message == "sync encryption conversion is in progress"
    ));
    file.state = KeyState::Decrypting;
    pair.remote
        .put(KEY_FILE_NAME, &file.to_json().unwrap(), None)
        .unwrap();
    assert!(matches!(
        enable(),
        Err(Error::Invalid(message)) if message == "sync encryption is being disabled"
    ));
    assert!(matches!(
        change(),
        Err(Error::Invalid(message)) if message == "sync encryption conversion is in progress"
    ));
}
