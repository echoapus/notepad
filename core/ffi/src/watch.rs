use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::PoisonError;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use notepad_vault::{fs::ignored_name, portable_path, Vault};

use crate::{CoreError, NotepadCore};

#[uniffi::export(callback_interface)]
pub trait VaultListener: Send + Sync {
    fn on_vault_changed(&self, paths: Vec<String>);
}

#[uniffi::export]
impl NotepadCore {
    pub fn start_watching(&self, listener: Box<dyn VaultListener>) -> Result<(), CoreError> {
        let watcher = VaultWatch::start(&self.vault()?, listener)?;
        let previous = self
            .watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(watcher);
        drop(previous);
        Ok(())
    }

    pub fn stop_watching(&self) {
        let watcher = self
            .watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(watcher);
    }
}

pub(crate) struct VaultWatch {
    events: Sender<Option<Vec<String>>>,
    worker: Option<JoinHandle<()>>,
}

impl VaultWatch {
    fn start(vault: &Vault, listener: Box<dyn VaultListener>) -> Result<Self, CoreError> {
        const DEBOUNCE: Duration = Duration::from_millis(250);

        let (events, receiver) = mpsc::channel();
        let sender = events.clone();
        let root = vault.root().to_owned();
        let watcher = vault.watch(move |result| {
            let Ok(event) = result else { return };
            if event.kind.is_access() {
                return;
            }
            let paths: Vec<_> = event
                .paths
                .iter()
                .filter_map(|path| relative_change(&root, path))
                .collect();
            if !paths.is_empty() {
                let _ = sender.send(Some(paths));
            }
        })?;
        let worker = thread::Builder::new().spawn(move || {
            let _watcher = watcher;
            while let Ok(Some(paths)) = receiver.recv() {
                let mut pending: BTreeSet<_> = paths.into_iter().collect();
                loop {
                    match receiver.recv_timeout(DEBOUNCE) {
                        Ok(Some(paths)) => pending.extend(paths),
                        Err(RecvTimeoutError::Timeout) => break,
                        Ok(None) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                listener.on_vault_changed(pending.into_iter().collect());
            }
        })?;
        Ok(Self {
            events,
            worker: Some(worker),
        })
    }
}

impl Drop for VaultWatch {
    fn drop(&mut self) {
        let _ = self.events.send(None);
        if let Some(worker) = self
            .worker
            .take()
            .filter(|worker| worker.thread().id() != thread::current().id())
        {
            let _ = worker.join();
        }
    }
}

fn relative_change(root: &Path, path: &Path) -> Option<String> {
    let path = path.strip_prefix(root).ok()?;
    (!path.as_os_str().is_empty()
        && !path
            .components()
            .filter_map(|part| part.as_os_str().to_str())
            .any(ignored_name))
    .then(|| portable_path(path))
}
