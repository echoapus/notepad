//! CLI commands for vault data and synchronization.

use std::collections::BTreeMap;
use std::error::Error;

use notepad_index::{Entry, Index, SyncState, TreeOrder};
use notepad_sync::{
    encryption::{self, SystemKeyStore},
    sync, LocalDirRemote, RemoteStorage, WebDavRemote,
};
use notepad_vault::{canonical_id, portable_path, NoteId, Vault};

pub const USAGE: &str = "  new <vault> <title> [notebook-id]
  list <vault>
  notebook <vault> [list|new <title>|rename <id> <title>|rm <id>]
  rename <vault> <id> <title>
  rm <vault> <id>
  trash <vault> [list|restore <id>|empty|purge]
  unused-images <vault> [--trash]
  sync <vault> <remote-dir> [--encrypted]
  sync-webdav <vault> <url> <user> [--encrypted]  (password from NOTEPAD_WEBDAV_PASSWORD)";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn run(args: &[String]) -> Option<i32> {
    let (command, args) = args.split_first()?;
    let code = match (command.as_str(), args) {
        ("new", [path, title]) => with_vault(path, |vault| new_note(vault, title, None)),
        ("new", [path, title, notebook]) => with_note(path, notebook, |vault, notebook| {
            new_note(vault, title, Some(notebook))
        }),
        ("notebook", [path]) => with_vault(path, list_notebooks),
        ("notebook", [path, action]) if action == "list" => with_vault(path, list_notebooks),
        ("notebook", [path, action, title]) if action == "new" => with_vault(path, |vault| {
            println!("{}", vault.create_notebook(title)?.id);
            Ok(())
        }),
        ("notebook", [path, action, id, title]) if action == "rename" => {
            with_note(path, id, |vault, id| {
                vault.rename_notebook(id, title)?;
                println!("Renamed {id}");
                Ok(())
            })
        }
        ("notebook", [path, action, id]) if action == "rm" => with_note(path, id, |vault, id| {
            vault.delete_notebook(id, &[])?;
            println!("Deleted notebook {id}");
            Ok(())
        }),
        ("list", [path]) => with_vault(path, list),
        ("rename", [path, id, title]) => with_note(path, id, |vault, id| {
            vault.rename_note(id, title)?;
            println!("Renamed {id}");
            Ok(())
        }),
        ("rm", [path, id]) => with_note(path, id, |vault, id| {
            vault.delete_note(id)?;
            println!("Moved {id} to trash");
            Ok(())
        }),
        ("trash", [path]) => with_vault(path, list_trash),
        ("trash", [path, action]) if action == "list" => with_vault(path, list_trash),
        ("trash", [path, action, id]) if action == "restore" => with_note(path, id, |vault, id| {
            let restored = vault.restore(id)?;
            println!("Restored {id} to {}", portable_path(&restored));
            Ok(())
        }),
        ("trash", [path, action]) if action == "empty" => with_vault(path, |vault| {
            vault.empty_trash()?;
            println!("Emptied trash");
            Ok(())
        }),
        ("trash", [path, action]) if action == "purge" => with_vault(path, |_| {
            // Opening the vault already purges expired items.
            println!("Purged expired trash");
            Ok(())
        }),
        ("unused-images", [path]) => with_vault(path, |vault| unused_images(vault, false)),
        ("unused-images", [path, flag]) if flag == "--trash" => {
            with_vault(path, |vault| unused_images(vault, true))
        }
        ("sync", [path, remote]) => with_vault(path, |vault| {
            run_sync(
                vault,
                &LocalDirRemote::open(remote)?,
                &format!("local:{remote}"),
                false,
            )
        }),
        ("sync", [path, remote, flag]) if flag == "--encrypted" => with_vault(path, |vault| {
            run_sync(
                vault,
                &LocalDirRemote::open(remote)?,
                &format!("local:{remote}"),
                true,
            )
        }),
        ("sync-webdav", [path, url, user]) => {
            with_vault(path, |vault| run_webdav_sync(vault, url, user, false))
        }
        ("sync-webdav", [path, url, user, flag]) if flag == "--encrypted" => {
            with_vault(path, |vault| run_webdav_sync(vault, url, user, true))
        }
        (
            "new" | "list" | "notebook" | "rename" | "rm" | "trash" | "unused-images" | "sync"
            | "sync-webdav",
            _,
        ) => {
            eprintln!("Invalid arguments for {command}\n{USAGE}");
            2
        }
        _ => return None,
    };
    Some(code)
}

fn with_vault(path: &str, action: impl FnOnce(&Vault) -> Result<()>) -> i32 {
    let result = Vault::open(path).map_err(Box::<dyn Error>::from);
    match result.and_then(|vault| action(&vault)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn with_note(path: &str, id: &str, action: impl FnOnce(&Vault, NoteId) -> Result<()>) -> i32 {
    let Some(id) = canonical_id(id) else {
        eprintln!("Invalid note or trash item ID: {id}");
        return 2;
    };
    with_vault(path, |vault| action(vault, id))
}

fn new_note(vault: &Vault, title: &str, notebook: Option<NoteId>) -> Result<()> {
    println!("{}", vault.create_note(title, notebook)?);
    Ok(())
}

fn list_notebooks(vault: &Vault) -> Result<()> {
    let (notebooks, skipped) = vault.scan_notebooks()?;
    for notebook in notebooks {
        println!("{}  {}", notebook.id, notebook.title);
    }
    for file in skipped {
        eprintln!("{}: {}", file.path.display(), file.reason);
    }
    Ok(())
}

fn list(vault: &Vault) -> Result<()> {
    let notes = {
        let _guard = vault.lock()?;
        let mut index = Index::open_locked(vault, &_guard)?;
        let cached: BTreeMap<_, _> = index
            .entries()?
            .into_iter()
            .map(|entry| (entry.id, entry))
            .collect();
        let skipped = index.refresh(vault, |note| {
            let current = Entry::from_note(note, SyncState::Unknown);
            cached
                .get(&note.id)
                .filter(|entry| {
                    entry.path == current.path && entry.content_hash == current.content_hash
                })
                .map_or(SyncState::Unknown, |entry| entry.sync_state)
        })?;
        for file in skipped {
            eprintln!("{}: {}", file.path.display(), file.reason);
        }

        index.list(TreeOrder::Title)?
    };
    // Notebooks first (empty ones too), then notes without a known notebook (未分類).
    let mut groups = BTreeMap::<&str, Vec<&Entry>>::new();
    for note in &notes {
        groups.entry(&note.notebook).or_default().push(note);
    }
    let (notebooks, skipped) = vault.scan_notebooks()?;
    for file in skipped {
        eprintln!("{}: {}", file.path.display(), file.reason);
    }
    for notebook in notebooks {
        println!("{}/", notebook.title);
        for note in groups
            .remove(notebook.id.to_string().as_str())
            .unwrap_or_default()
        {
            println!("  {} ({})", note.title, note.id);
        }
    }
    let mut unfiled: Vec<_> = groups.into_values().flatten().collect();
    unfiled.sort_by(|a, b| a.title.cmp(&b.title));
    for note in unfiled {
        println!("{} ({})", note.title, note.id);
    }
    Ok(())
}

fn list_trash(vault: &Vault) -> Result<()> {
    for item in vault.list_trash()? {
        println!("{}  {}", item.id, portable_path(&item.original_path));
    }
    Ok(())
}

fn unused_images(vault: &Vault, trash: bool) -> Result<()> {
    let images = vault.unused_images()?;
    if trash {
        vault.trash_unused_images(&images)?;
        println!("Moved {} unused image(s) to trash", images.len());
    }
    for image in images {
        println!("{}", portable_path(&image));
    }
    Ok(())
}

fn run_webdav_sync(vault: &Vault, url: &str, user: &str, required: bool) -> Result<()> {
    let password = std::env::var("NOTEPAD_WEBDAV_PASSWORD")
        .map_err(|_| "NOTEPAD_WEBDAV_PASSWORD must be set to a UTF-8 password")?;
    run_sync(
        vault,
        &WebDavRemote::new(url, user, password)?,
        &format!("webdav:{user}@{url}"),
        required,
    )
}

fn run_sync(
    vault: &Vault,
    remote: &dyn RemoteStorage,
    account: &str,
    required: bool,
) -> Result<()> {
    let resolved = encryption::resolve(vault, remote, &SystemKeyStore, account, required)?;
    let report = sync(vault, resolved.as_ref())?;
    println!(
        "uploaded: {}, downloaded: {}, merged: {}, conflicts: {}",
        report.uploaded,
        report.downloaded,
        report.merged,
        report.conflicts.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::run;

    #[test]
    fn leaves_other_commands_for_the_render_cli() {
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["render".into()]), None);
    }

    #[test]
    fn rejects_bad_data_command_arguments() {
        for args in [
            &["new", "vault"][..],
            &["trash", "vault", "restore"],
            &["rm", "vault", "invalid-id"],
            &["unused-images", "vault", "--unknown"],
            &["sync-webdav", "vault", "url", "user", "extra"],
        ] {
            let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
            assert_eq!(run(&args), Some(2));
        }
    }
}
