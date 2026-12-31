use leptos::html::{Dialog, Input};
use leptos::prelude::*;
use notepad_windows_api::SyncTarget;
use serde_json::json;
use web_sys::Event;

use crate::bridge::invoke_sync;
use crate::encryption_view::EncryptionSection;
use crate::state::App;
use crate::sync::{as_error, SyncSettings};

#[component]
pub(crate) fn SyncBar(app: App) -> impl IntoView {
    let sync = app.sync;
    let show_conflicts = RwSignal::new(false);
    let conflicts_dialog = modal(show_conflicts);
    let deletion_dialog = modal(sync.show_deletions);
    let count = Memo::new(move |_| sync.conflicts.with(Vec::len));

    view! {
        <footer class="status sync-status" aria-label="Sync status" hidden=move || {
            !sync.running() && !sync.pending.with(Option::is_some) && sync.pending_error().is_none() && count.get() == 0
        }>
            <span role="status" title=move || sync.status()>{move || {
                if sync.running() {
                    Some(sync.short_status())
                } else if sync.pending.with(Option::is_some) {
                    Some("Sync paused. Review pending deletions.".to_owned())
                } else {
                    sync.pending_error()
                }
            }}</span>
            <Show when=move || sync.pending.with(Option::is_some)>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| sync.request(app)>"Review Deletions"</button>
            </Show>
            <Show when=move || { count.get() > 0 }>
                <button type="button" title="Review sync conflicts"
                    on:click=move |_| show_conflicts.set(true)>
                    {move || {
                        let count = count.get();
                        format!("{count} {}", if count == 1 { "conflict" } else { "conflicts" })
                    }}
                </button>
            </Show>
        </footer>

        <dialog node_ref=conflicts_dialog class="sync-dialog" aria-labelledby="sync-conflicts-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                show_conflicts.set(false);
            }>
            <h2 id="sync-conflicts-title">"Sync Conflicts"</h2>
            <p>"Conflicting edits are saved in a separate note. Review both versions before deleting a conflict copy."</p>
            <ul class="sync-conflicts">
                {move || sync.conflicts.get().into_iter().map(|entry| {
                    let copy = entry.copy.id;
                    let copy_title = entry.copy.title;
                    view! {
                        <li>
                            <button type="button" disabled=move || app.busy.get()
                                on:click=move |_| {
                                    show_conflicts.set(false);
                                    app.open(copy.clone());
                                }>{copy_title}</button>
                            {entry.original.map(|original| {
                                let title = format!("Original: {}", original.title);
                                view! {
                                    <button type="button" disabled=move || app.busy.get()
                                        on:click=move |_| {
                                            show_conflicts.set(false);
                                            app.open(original.id.clone());
                                        }>{title}</button>
                                }
                            })}
                        </li>
                    }
                }).collect_view()}
            </ul>
            <div class="dialog-actions">
                <button type="button" on:click=move |_| show_conflicts.set(false)>"Close"</button>
            </div>
        </dialog>

        <dialog node_ref=deletion_dialog class="sync-dialog" aria-labelledby="sync-deletion-title"
            aria-describedby="sync-deletion-counts"
            on:cancel=move |event: Event| {
                event.prevent_default();
                sync.show_deletions.set(false);
            }>
            <h2 id="sync-deletion-title">"Sync will delete many files"</h2>
            <p id="sync-deletion-counts">{move || sync.pending.get().map(|pending| format!(
                "Of the {} synced {}, {} {} missing on this device and {} {} missing at the sync destination. Syncing will delete {} {}.",
                pending.total, files(pending.total),
                pending.local_missing, if pending.local_missing == 1 { "file is" } else { "files are" },
                pending.remote_missing, if pending.remote_missing == 1 { "file is" } else { "files are" },
                pending.deleted, files(pending.deleted),
            ))}</p>
            <p role="status">{move || sync.pending_error()}</p>
            <div class="dialog-actions">
                <button type="button" autofocus on:click=move |_| sync.show_deletions.set(false)>"Cancel"</button>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| sync.resolve(app, true)>"Restore Missing Files"</button>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| sync.resolve(app, false)>"Sync Deletions"</button>
            </div>
        </dialog>
    }
}

fn files(count: u32) -> &'static str {
    if count == 1 {
        "file"
    } else {
        "files"
    }
}

pub(crate) fn modal(show: RwSignal<bool>) -> NodeRef<Dialog> {
    let dialog = NodeRef::<Dialog>::new();
    Effect::new(move |_| {
        let open = show.get();
        if let Some(element) = dialog.get() {
            if open && !element.open() {
                let _ = element.show_modal();
            } else if !open && element.open() {
                element.close();
            }
        }
    });
    dialog
}

#[component]
pub(crate) fn SyncSettingsPanel(
    app: App,
    show: RwSignal<bool>,
    visible: Signal<bool>,
) -> impl IntoView {
    let sync = app.sync;
    let draft = RwSignal::new(sync.settings.get_untracked());
    let method = RwSignal::new("none");
    let url = RwSignal::new(String::new());
    let username = RwSignal::new(String::new());
    let folder = RwSignal::new(String::new());
    let encryption_required = RwSignal::new(false);
    let password = NodeRef::<Input>::new();
    let message = RwSignal::new(None::<String>);

    let load_draft = move || {
        let saved = sync.settings.get_untracked();
        if let Some(account) = &saved.webdav_account {
            url.set(account.url.clone());
            username.set(account.username.clone());
        } else {
            url.set(String::new());
            username.set(String::new());
        }
        let (saved_method, saved_folder) = match &saved.target {
            SyncTarget::None => ("none", String::new()),
            SyncTarget::LocalDir { path, .. } => ("local_dir", path.clone()),
            SyncTarget::WebDav { .. } => ("web_dav", String::new()),
        };
        method.set(saved_method);
        folder.set(saved_folder);
        encryption_required.set(match &saved.target {
            SyncTarget::LocalDir {
                requires_encryption,
                ..
            }
            | SyncTarget::WebDav {
                requires_encryption,
                ..
            } => *requires_encryption,
            SyncTarget::None => false,
        });
        draft.set(saved);
    };
    let clear_password = move || {
        if let Some(input) = password.get_untracked() {
            input.set_value("");
        }
    };
    let read_password = move || {
        password
            .get_untracked()
            .map(|input| input.value())
            .unwrap_or_default()
    };
    Effect::new(move |_| {
        if show.get() {
            load_draft();
            message.set(None);
        }
        clear_password();
    });
    // 停用加密會在表單外改寫設定；表單正在編輯其他目標時不套用，避免把新目標降為明文。
    Effect::new(move |_| {
        let required = match sync.settings.with(|settings| settings.target.clone()) {
            SyncTarget::WebDav {
                url: saved_url,
                username: saved_username,
                requires_encryption,
            } if method.get_untracked() == "web_dav"
                && url.get_untracked().trim() == saved_url
                && username.get_untracked().trim() == saved_username =>
            {
                requires_encryption
            }
            SyncTarget::LocalDir {
                path,
                requires_encryption,
            } if method.get_untracked() == "local_dir" && folder.get_untracked().trim() == path => {
                requires_encryption
            }
            _ => return,
        };
        encryption_required.set(required);
    });
    let save = move || {
        let mut settings: SyncSettings = draft.get_untracked();
        settings.target = match method.get_untracked() {
            "web_dav" => SyncTarget::WebDav {
                url: url.get_untracked().trim().to_owned(),
                username: username.get_untracked().trim().to_owned(),
                requires_encryption: encryption_required.get_untracked(),
            },
            "local_dir" => SyncTarget::LocalDir {
                path: folder.get_untracked().trim().to_owned(),
                requires_encryption: encryption_required.get_untracked(),
            },
            _ => SyncTarget::None,
        };
        let secret = read_password();
        app.run_sync(move || async move {
            message.set(None);
            match sync.save(app, settings, secret).await {
                Ok(()) => {
                    load_draft();
                    clear_password();
                    message.set(Some("Sync settings saved.".into()));
                }
                Err(error) => message.set(Some(error.message)),
            }
            Ok(())
        });
    };
    let test = move || {
        let args = json!({
            "url": url.get_untracked().trim(),
            "username": username.get_untracked().trim(),
            "password": read_password(),
        });
        app.run_sync(move || async move {
            message.set(None);
            let result = invoke_sync::<()>("sync_test", args).await;
            message.set(Some(match result {
                Ok(()) => "Connection successful.".into(),
                Err(error) => as_error(error).message,
            }));
            Ok(())
        });
    };
    let sign_out = move || {
        app.confirm(
            "Sign out of WebDAV?",
            "This turns off WebDAV sync and removes the saved password from Windows Credential Manager. Your local notes stay on this device.",
            "Sign Out",
            move || {
                app.run_sync(move || async move {
                    message.set(None);
                    match sync.sign_out().await {
                        Ok(()) => {
                            clear_password();
                            load_draft();
                            message.set(Some("Signed out of WebDAV.".into()));
                        }
                        Err(error) => message.set(Some(error.message)),
                    }
                    Ok(())
                });
            },
        );
    };

    view! {
        <fieldset disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get()>
            <div class="sync-fields">
                <label for="sync-method">"Sync Method"</label>
                <select id="sync-method" prop:value=move || method.get()
                    on:change=move |event| {
                        clear_password();
                        method.set(match event_target_value(&event).as_str() {
                            "local_dir" => "local_dir",
                            "web_dav" => "web_dav",
                            _ => "none",
                        });
                    }>
                    <option value="none">"Off"</option>
                    <option value="web_dav">"WebDAV"</option>
                    <option value="local_dir">"Local Folder"</option>
                </select>

                <label for="sync-url" hidden=move || method.get() != "web_dav">"Server URL"</label>
                <input id="sync-url" type="url" autocomplete="off"
                    hidden=move || method.get() != "web_dav" prop:value=move || url.get()
                    on:input=move |event| url.set(event_target_value(&event))/>
                <label for="sync-user" hidden=move || method.get() != "web_dav">"Username"</label>
                <input id="sync-user" autocomplete="off"
                    hidden=move || method.get() != "web_dav" prop:value=move || username.get()
                    on:input=move |event| username.set(event_target_value(&event))/>
                <label for="sync-password" hidden=move || method.get() != "web_dav">"Password"</label>
                <input id="sync-password" type="password" autocomplete="off" node_ref=password
                    hidden=move || method.get() != "web_dav"
                    placeholder="Leave blank to use the saved password"/>

                <label for="sync-folder" hidden=move || method.get() != "local_dir">"Sync Folder Path"</label>
                <input id="sync-folder" hidden=move || method.get() != "local_dir"
                    prop:value=move || folder.get()
                    on:input=move |event| folder.set(event_target_value(&event))/>

                <label for="sync-encryption-mode" hidden=move || method.get() == "none">"Sync Data"</label>
                <select id="sync-encryption-mode" hidden=move || method.get() == "none"
                    prop:value=move || if encryption_required.get() { "encrypted" } else { "plain" }
                    on:change=move |event| encryption_required.set(event_target_value(&event) == "encrypted")>
                    <option value="plain">"Plain Text"</option>
                    <option value="encrypted">"Encrypted"</option>
                </select>
                <p hidden=move || method.get() == "none" || !encryption_required.get()>
                    "Sync your old folder first. Choose a new empty sync folder, save these settings, then turn on encryption below."
                </p>

                <label for="sync-automatic">"Automatic Sync"</label>
                <input id="sync-automatic" type="checkbox"
                    prop:checked=move || draft.with(|draft| draft.automatic)
                    on:change=move |event| draft.update(|draft| draft.automatic = event_target_checked(&event))/>
                <label for="sync-interval">"Sync Interval"</label>
                <select id="sync-interval" prop:value=move || draft.with(|draft| draft.interval.to_string())
                    disabled=move || !draft.with(|draft| draft.automatic)
                    on:change=move |event| {
                        if let Ok(interval) = event_target_value(&event).parse() {
                            draft.update(|draft| draft.interval = interval);
                        }
                    }>
                    <option value="1">"Every 1 min"</option>
                    <option value="5">"Every 5 min"</option>
                    <option value="15">"Every 15 min"</option>
                    <option value="30">"Every 30 min"</option>
                    <option value="60">"Hourly"</option>
                </select>
                <label for="sync-ratio">"Deletion Warning Threshold"</label>
                <select id="sync-ratio" prop:value=move || draft.with(|draft| draft.safety.percent.to_string())
                    on:change=move |event| {
                        if let Ok(percent) = event_target_value(&event).parse() {
                            draft.update(|draft| draft.safety.percent = percent);
                        }
                    }>
                    <option value="20">"20%"</option>
                    <option value="30">"30%"</option>
                    <option value="50">"50%"</option>
                </select>
                <label for="sync-minimum">"Minimum Files for Deletion Warning"</label>
                <input id="sync-minimum" type="number" min="1" max="50" step="1"
                    prop:value=move || draft.with(|draft| draft.safety.min_files.to_string())
                    on:change=move |event| {
                        let count = event_target_value(&event).parse::<u32>().unwrap_or(1);
                        draft.update(|draft| draft.safety.min_files = count.clamp(1, 50));
                    }/>
            </div>
            <div class="dialog-actions">
                <button type="button" hidden=move || method.get() != "web_dav"
                    on:click=move |_| test()>"Test Connection"</button>
                <button type="button" on:click=move |_| save()>"Save"</button>
                <button type="button" hidden=move || sync.settings.with(|settings| settings.webdav_account.is_none())
                    on:click=move |_| sign_out()>"Sign Out"</button>
            </div>
        </fieldset>
        <p role="status">{move || message.get()}</p>
        <p>
            {move || sync.status()}
            {move || sync.last_sync_text().map(|text| format!(" · {text}"))}
        </p>
        <div class="dialog-actions">
            <button type="button" disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get() || !sync.enabled()
                on:click=move |_| sync.request(app)>"Sync Now"</button>
        </div>
        <Show when=move || sync.enabled()>
            <EncryptionSection app=app visible=visible/>
        </Show>
    }
}
