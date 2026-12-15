use js_sys::Date;
use leptos::prelude::*;
use notepad_windows_api::{
    ConflictInfo, DeletionLimit, DeletionPolicy, Error, PendingDeletion, ScheduledSync, SyncEvent,
    SyncFailure, SyncReport, SyncTarget,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::spawn_local;

use crate::bridge::{delay, invoke_sync, io_error, load, store};
use crate::state::App;

const SETTINGS_KEY: &str = "notepad.sync";

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct WebDavAccount {
    pub url: String,
    pub username: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct SyncSettings {
    pub target: SyncTarget,
    #[serde(default)]
    pub webdav_account: Option<WebDavAccount>,
    pub automatic: bool,
    pub interval: u32,
    pub safety: DeletionLimit,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            target: SyncTarget::None,
            webdav_account: None,
            automatic: true,
            interval: 5,
            safety: DeletionLimit {
                percent: 30,
                min_files: 1,
            },
        }
    }
}

impl SyncSettings {
    fn load() -> Self {
        let mut settings: Self = load(SETTINGS_KEY).unwrap_or_default();
        if let SyncTarget::WebDav { url, username } = &settings.target {
            settings.webdav_account = Some(WebDavAccount {
                url: url.clone(),
                username: username.clone(),
            });
        }
        if ![1, 5, 15, 30, 60].contains(&settings.interval) {
            settings.interval = 5;
        }
        if ![20, 30, 50].contains(&settings.safety.percent) {
            settings.safety.percent = 30;
        }
        settings.safety.min_files = settings.safety.min_files.clamp(1, 50);
        settings
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sync {
    pub settings: RwSignal<SyncSettings>,
    pub conflicts: RwSignal<Vec<ConflictInfo>>,
    pub pending: RwSignal<Option<PendingDeletion>>,
    pub show_deletions: RwSignal<bool>,
    pub auto_active: RwSignal<bool>,
    core_active: RwSignal<bool>,
    pub can_listen: RwSignal<bool>,
    manual_active: RwSignal<bool>,
    last_sync: RwSignal<Option<i64>>,
    failure: RwSignal<Option<String>>,
    scheduled: RwSignal<bool>,
    generation: RwSignal<u32>,
    revision: RwSignal<u32>,
}

impl Sync {
    pub fn new() -> Self {
        Self {
            settings: RwSignal::new(SyncSettings::load()),
            conflicts: RwSignal::new(Vec::new()),
            pending: RwSignal::new(None),
            show_deletions: RwSignal::new(false),
            auto_active: RwSignal::new(false),
            core_active: RwSignal::new(false),
            can_listen: RwSignal::new(false),
            manual_active: RwSignal::new(false),
            last_sync: RwSignal::new(None),
            failure: RwSignal::new(None),
            scheduled: RwSignal::new(false),
            generation: RwSignal::new(0),
            revision: RwSignal::new(0),
        }
    }

    pub fn enabled(self) -> bool {
        self.settings
            .with(|settings| settings.target != SyncTarget::None)
    }

    pub fn running(self) -> bool {
        self.manual_active.get() || self.auto_active.get()
    }

    pub fn core_running(self) -> bool {
        self.manual_active.get_untracked() || self.core_active.get_untracked()
    }

    pub fn can_prepare_todo(self) -> bool {
        !self.manual_active.get()
            && !self.auto_active.get()
            && self.pending.with(Option::is_none)
            && self.failure.with(Option::is_none)
            && (!self.enabled() || self.last_sync.with(Option::is_some))
    }

    pub fn status(self) -> String {
        if self.manual_active.get() || self.auto_active.get() {
            "Syncing".into()
        } else if self.pending.with(Option::is_some) {
            "Sync paused. Review pending deletions.".into()
        } else if !self.enabled() {
            "Sync is off".into()
        } else if let Some(failure) = self.failure.get() {
            failure
        } else if self.last_sync.with(Option::is_some) {
            "Synced".into()
        } else {
            "Never synced".into()
        }
    }

    pub fn last_sync_text(self) -> Option<String> {
        let seconds = self.last_sync.get()?;
        let date = Date::new(&JsValue::from_f64(seconds as f64 * 1000.0));
        let local = date.to_locale_string("en-US", &JsValue::UNDEFINED);
        Some(format!("Last sync: {}", String::from(local)))
    }

    pub async fn start_scheduler(self) {
        let settings = self.settings.get_untracked();
        if !settings.automatic
            || settings.target == SyncTarget::None
            || self.pending.with_untracked(Option::is_some)
        {
            return;
        }
        if !self.can_listen.get_untracked() {
            return;
        }
        self.generation
            .update(|generation| *generation = generation.wrapping_add(1));
        let generation = self.generation.get_untracked();
        self.scheduled.set(true);
        if let Err(error) = invoke_sync::<()>(
            "sync_start",
            json!({
                "settings": settings.target, "interval": settings.interval,
                "safety": settings.safety, "generation": generation,
            }),
        )
        .await
        {
            self.scheduled.set(false);
            self.handle_failure(error);
        }
    }

    pub async fn stop_scheduler(self) -> Result<(), Error> {
        if self.scheduled.get_untracked() {
            invoke_sync::<()>("sync_stop", json!({}))
                .await
                .map_err(as_error)?;
            self.scheduled.set(false);
        }
        // Mass deletion can stop the scheduler before its event handler releases the editor.
        self.generation
            .update(|generation| *generation = generation.wrapping_add(1));
        self.auto_active.set(false);
        self.core_active.set(false);
        Ok(())
    }

    pub fn receive(self, app: App, update: ScheduledSync) {
        if update.generation != self.generation.get_untracked() {
            return;
        }
        self.revision
            .update(|revision| *revision = revision.wrapping_add(1));
        match update.event {
            SyncEvent::Started => {
                self.core_active.set(true);
                self.auto_active.set(true);
                return;
            }
            SyncEvent::Finished(report) if self.pending.with_untracked(Option::is_none) => {
                self.finish(report);
            }
            SyncEvent::Finished(_) => {}
            SyncEvent::Failed(error @ SyncFailure::MassDeletion(_)) => {
                self.scheduled.set(false);
                self.handle_failure(error);
            }
            SyncEvent::Failed(error) => self.handle_failure(error),
        }

        self.core_active.set(false);

        let revision = self.revision.get_untracked();
        spawn_local(async move {
            while app.working.get_untracked()
                || app.sync_working.get_untracked()
                || app.refreshing.get_untracked()
            {
                delay(25).await;
            }
            if update.generation != self.generation.get_untracked()
                || revision != self.revision.get_untracked()
            {
                return;
            }
            // Transfer the editor lock to the operation that reconciles the vault.
            self.auto_active.set(false);
            app.run(|| async { Ok(()) });
        });
    }

    pub fn request(self, app: App) {
        if !app.ready.get_untracked() || app.busy.get_untracked() || !untrack(|| self.enabled()) {
            return;
        }
        if self.pending.with_untracked(Option::is_some) {
            self.show_deletions.set(true);
        } else {
            app.run_sync(move || async move { self.run(app, DeletionPolicy::Ask).await });
        }
    }

    pub fn resolve(self, app: App, restore: bool) {
        if !self.show_deletions.get_untracked() {
            return;
        }
        let Some(pending) = self.pending.get_untracked() else {
            return;
        };
        let fingerprint = pending.fingerprint;
        let policy = if restore {
            DeletionPolicy::Restore { fingerprint }
        } else {
            DeletionPolicy::Allow { fingerprint }
        };
        app.run_sync(move || async move {
            self.show_deletions.set(false);
            self.run(app, policy).await
        });
    }

    pub async fn run(self, app: App, policy: DeletionPolicy) -> Result<(), Error> {
        self.stop_scheduler().await?;
        let reviewing_deletions = !matches!(&policy, DeletionPolicy::Ask);
        if (reviewing_deletions || self.pending.with_untracked(Option::is_none))
            && app.flush_tabs().await
        {
            self.sync_saved_notes(policy).await;
            if reviewing_deletions && self.pending.with_untracked(Option::is_some) {
                self.show_deletions.set(true);
            }
        }
        self.start_scheduler().await;
        Ok(())
    }

    pub async fn sync_saved_notes(self, policy: DeletionPolicy) {
        let settings = self.settings.get_untracked();
        if settings.target == SyncTarget::None {
            return;
        }
        self.manual_active.set(true);
        match invoke_sync(
            "sync_now",
            json!({ "settings": settings.target, "policy": policy, "safety": settings.safety }),
        )
        .await
        {
            Ok(report) => self.finish(report),
            Err(error) => self.handle_failure(error),
        }
        self.manual_active.set(false);
    }

    pub async fn save(
        self,
        app: App,
        mut settings: SyncSettings,
        password: String,
    ) -> Result<(), Error> {
        if let SyncTarget::WebDav { url, username } = &settings.target {
            settings.webdav_account = Some(WebDavAccount {
                url: url.clone(),
                username: username.clone(),
            });
        }
        invoke_sync::<()>(
            "sync_save_credentials",
            json!({ "settings": settings.target, "password": password }),
        )
        .await
        .map_err(as_error)?;
        self.stop_scheduler().await?;
        if let Err(error) = store(SETTINGS_KEY, &settings) {
            self.start_scheduler().await;
            return Err(error);
        }
        let changed = self
            .settings
            .with_untracked(|old| old.target != settings.target);
        self.settings.set(settings);
        if changed {
            self.reset_target_status();
        }
        self.run(app, DeletionPolicy::Ask).await
    }

    pub async fn sign_out(self) -> Result<(), Error> {
        let mut settings = self.settings.get_untracked();
        let Some(account) = settings.webdav_account.take() else {
            return Ok(());
        };
        let active = matches!(&settings.target, SyncTarget::WebDav { .. });
        if active {
            self.stop_scheduler().await?;
        }
        if let Err(error) = invoke_sync::<()>(
            "sync_remove_credentials",
            json!({ "url": account.url, "username": account.username }),
        )
        .await
        {
            if active {
                self.start_scheduler().await;
            }
            return Err(as_error(error));
        }
        if active {
            settings.target = SyncTarget::None;
            self.reset_target_status();
        }
        let persisted = store(SETTINGS_KEY, &settings);
        self.settings.set(settings);
        persisted
    }

    fn reset_target_status(self) {
        self.pending.set(None);
        self.show_deletions.set(false);
        self.last_sync.set(None);
        self.failure.set(None);
    }

    fn finish(self, report: SyncReport) {
        self.pending.set(None);
        self.show_deletions.set(false);
        self.last_sync.set(Some(report.finished_unix));
        self.failure.set(None);
    }

    fn handle_failure(self, error: SyncFailure) {
        match error {
            SyncFailure::MassDeletion(pending) => {
                let changed = self.pending.with_untracked(|existing| {
                    existing
                        .as_ref()
                        .is_none_or(|existing| existing.fingerprint != pending.fingerprint)
                });
                self.failure.set(None);
                self.pending.set(Some(pending));
                if changed {
                    self.show_deletions.set(true);
                }
            }
            error => {
                let error = as_error(error).message;
                self.failure.set(Some(error));
                if self.pending.with_untracked(Option::is_some) {
                    // Allow a retry after a network or permissions error during confirmation.
                    self.show_deletions.set(true);
                }
            }
        }
    }

    pub fn pending_error(self) -> Option<String> {
        self.failure.get()
    }
}

pub(crate) fn as_error(error: SyncFailure) -> Error {
    io_error(match error {
        SyncFailure::Offline => "Offline".into(),
        SyncFailure::Message(message) => message,
        SyncFailure::MassDeletion(_) => "Sync paused. Review pending deletions.".into(),
    })
}
