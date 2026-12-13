use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use notepad_vault::{timestamp, NoteId, Vault};
use tempfile::{tempdir, TempDir};

const TITLE: &str = "測試筆記";

struct Pair {
    a: Vault,
    b: Vault,
    remote: PathBuf,
    _temp: TempDir,
}

impl Pair {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        Self {
            a: Vault::open(temp.path().join("a")).unwrap(),
            b: Vault::open(temp.path().join("b")).unwrap(),
            remote: temp.path().join("remote"),
            _temp: temp,
        }
    }

    fn seed(&self, body: &str) -> NoteId {
        let id = cli("new", &self.a, &[TITLE]).trim().parse().unwrap();
        self.a.save_note(id, body).unwrap();
        self.sync(&self.a);
        self.sync(&self.b);
        id
    }

    fn sync(&self, vault: &Vault) -> String {
        cli("sync", vault, &[self.remote.to_str().unwrap()])
    }
}

fn cli(command: &str, vault: &Vault, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_notepad"))
        .arg(command)
        .arg(vault.root())
        .args(args)
        .output()
        .expect("run notepad");
    assert!(
        output.status.success(),
        "{command} {args:?} exited with {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn new_note_syncs_to_a_second_vault() {
    let pair = Pair::new();
    let notebook = cli("notebook", &pair.a, &["new", "專案"]);
    cli("notebook", &pair.a, &["new", "空筆記本"]);
    let id = cli("new", &pair.a, &[TITLE, notebook.trim()]);
    let id = id.trim();
    let listing = cli("list", &pair.a, &[]);
    assert!(listing.contains(&format!("專案/\n  {TITLE} ({id})\n")));
    assert!(listing.contains("空筆記本/\n"));
    assert!(cli("notebook", &pair.a, &["list"]).contains("  專案\n"));

    assert!(pair.sync(&pair.a).contains("uploaded: 3,"));
    assert!(pair.sync(&pair.b).contains("downloaded: 3,"));
    let note = pair.b.read_note(id.parse().unwrap()).unwrap();
    assert_eq!(note.title, TITLE);
    assert_eq!(note.path, Path::new(&format!("{id}.md")));
    assert!(cli("list", &pair.b, &[]).contains(&format!("專案/\n  {TITLE} ({id})\n")));
}

#[test]
fn edit_propagates_to_the_other_vault() {
    let pair = Pair::new();
    let id = pair.seed("original\n");
    pair.a.save_note(id, "edited in A\n").unwrap();

    pair.sync(&pair.a);
    pair.sync(&pair.b);
    let text = pair.b.read_note(id).unwrap().text;
    assert!(text.ends_with("edited in A\n"));
    assert_eq!(text, pair.a.read_note(id).unwrap().text);
}

#[test]
fn non_overlapping_edits_merge() {
    let pair = Pair::new();
    let id = pair.seed("first\nseparator\nlast\n");
    pair.a.save_note(id, "local\nseparator\nlast\n").unwrap();
    pair.b.save_note(id, "first\nseparator\nremote\n").unwrap();

    pair.sync(&pair.b);
    let report = pair.sync(&pair.a);
    assert!(report.contains("merged: 1, conflicts: 0"), "{report}");
    pair.sync(&pair.b);

    let text = pair.a.read_note(id).unwrap().text;
    assert!(text.ends_with("local\nseparator\nremote\n"));
    assert_eq!(text, pair.b.read_note(id).unwrap().text);
}

#[test]
fn conflicting_edits_create_a_dated_copy() {
    let pair = Pair::new();
    let id = pair.seed("original\n");
    pair.a.save_note(id, "edited in A\n").unwrap();
    pair.b.save_note(id, "edited in B\n").unwrap();

    pair.sync(&pair.b);
    let before = timestamp(SystemTime::now());
    let report = pair.sync(&pair.a);
    let after = timestamp(SystemTime::now());
    assert!(report.contains("conflicts: 1"), "{report}");
    assert!(pair
        .a
        .read_note(id)
        .unwrap()
        .text
        .ends_with("edited in A\n"));

    let copies: Vec<_> = pair
        .a
        .list_notes()
        .unwrap()
        .into_iter()
        .filter(|note| note.id != id)
        .collect();
    let [copy] = copies.as_slice() else {
        panic!("expected one conflict copy, found {}", copies.len());
    };
    let date = copy
        .title
        .strip_prefix(&format!("{TITLE} (conflict "))
        .and_then(|suffix| suffix.strip_suffix(')'))
        .expect("dated conflict title");
    assert!([&before[..10], &after[..10]].contains(&date));
    assert!(copy.text.ends_with("edited in B\n"));

    pair.sync(&pair.b);
    assert_eq!(pair.b.read_note(copy.id).unwrap().text, copy.text);
}

#[test]
fn trash_and_restore_propagate_between_vaults() {
    let pair = Pair::new();
    let id = pair.seed("keep this\n");
    let original = pair.a.read_note(id).unwrap();
    let id_arg = id.to_string();

    cli("rm", &pair.a, &[&id_arg]);
    pair.sync(&pair.a);
    pair.sync(&pair.b);
    assert!(cli("list", &pair.b, &[]).is_empty());
    assert!(cli("trash", &pair.b, &[]).contains(&id_arg));

    cli("trash", &pair.b, &["restore", &id_arg]);
    pair.sync(&pair.b);
    pair.sync(&pair.a);
    assert!(cli("trash", &pair.a, &["list"]).is_empty());
    let restored = pair.a.read_note(id).unwrap();
    assert_eq!(restored.path, original.path);
    assert_eq!(restored.text, original.text);
}

#[test]
fn crlf_only_edit_in_b_does_not_conflict_with_an_edit_in_a() {
    let pair = Pair::new();
    let id = pair.seed("original\n");
    let note = pair.b.read_note(id).unwrap();
    let path = pair.b.root().join(note.path);
    fs::write(&path, note.text.replace('\n', "\r\n")).unwrap();
    pair.a.save_note(id, "edited in A\n").unwrap();

    pair.sync(&pair.a);
    let report = pair.sync(&pair.b);
    assert!(report.contains("conflicts: 0"), "{report}");
    let actual = fs::read_to_string(path).unwrap();
    assert!(actual.ends_with("edited in A\n"));
    assert!(!actual.contains('\r'));
    assert_eq!(pair.b.list_notes().unwrap().len(), 1);
}
