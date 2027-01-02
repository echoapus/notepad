use leptos::prelude::*;
use notepad_windows_api::{
    DeletionPolicy, PendingDeletion, SyncEncryptionStatus, SyncFailure, SyncTarget,
};
use wasm_bindgen_futures::spawn_local;
use web_sys::Event;

use crate::bridge;
use crate::state::App;
use crate::sync::as_error;
use crate::sync_view::modal;

const MIN_PASSWORD_CHARS: usize = 12;

fn encryption_error(error: SyncFailure) -> String {
    match error {
        SyncFailure::WrongPassword(_) => "Incorrect password.".into(),
        other => as_error(other).message,
    }
}

fn working_indicator() -> impl IntoView {
    view! {
        <p class="encryption-working" aria-busy="true">
            <span class="spinner" aria-hidden="true"></span>
            <span role="status">"Working…"</span>
        </p>
    }
}

#[component]
pub(crate) fn EncryptionSection(app: App, visible: Signal<bool>) -> impl IntoView {
    let sync = app.sync;
    let status = RwSignal::new(None::<SyncEncryptionStatus>);
    let loading_status = RwSignal::new(false);
    let action_busy = RwSignal::new(false);
    let refresh_generation = RwSignal::new(0u32);
    let error_message = RwSignal::new(None::<String>);
    let notice_message = RwSignal::new(None::<String>);
    let pending_deletion = RwSignal::new(None::<PendingDeletion>);
    let confirmed_deletion = RwSignal::new(None::<DeletionPolicy>);

    // 解鎖與續傳輸入欄
    let unlock_password = RwSignal::new(String::new());
    let resume_password = RwSignal::new(String::new());

    // 啟用加密對話框
    let show_enable = RwSignal::new(false);
    let enable_dialog = modal(show_enable);
    let enable_password = RwSignal::new(String::new());
    let enable_confirm = RwSignal::new(String::new());
    let generated_passphrase = RwSignal::new(None::<String>);
    let enable_error = RwSignal::new(None::<String>);

    // 變更密碼對話框
    let show_change = RwSignal::new(false);
    let change_dialog = modal(show_change);
    let change_old = RwSignal::new(String::new());
    let change_new = RwSignal::new(String::new());
    let change_confirm = RwSignal::new(String::new());
    let change_error = RwSignal::new(None::<String>);

    // 關閉加密對話框
    let show_disable = RwSignal::new(false);
    let disable_dialog = modal(show_disable);
    let disable_password = RwSignal::new(String::new());
    let disable_error = RwSignal::new(None::<String>);

    let busy = move || loading_status.get() || action_busy.get();
    let controls_disabled = move || {
        !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get() || busy()
    };

    let clear_enable_passwords = move || {
        let _ = enable_password.try_set(String::new());
        let _ = enable_confirm.try_set(String::new());
        let _ = generated_passphrase.try_set(None);
    };
    let clear_enable_fields = move || {
        clear_enable_passwords();
        let _ = enable_error.try_set(None);
    };
    let clear_change_passwords = move || {
        let _ = change_old.try_set(String::new());
        let _ = change_new.try_set(String::new());
        let _ = change_confirm.try_set(String::new());
    };
    let clear_change_fields = move || {
        clear_change_passwords();
        let _ = change_error.try_set(None);
    };
    let clear_disable_passwords = move || {
        let _ = disable_password.try_set(String::new());
    };
    let clear_disable_fields = move || {
        clear_disable_passwords();
        let _ = disable_error.try_set(None);
    };
    let clear_all_passwords = move || {
        let _ = unlock_password.try_set(String::new());
        let _ = resume_password.try_set(String::new());
        clear_enable_fields();
        clear_change_fields();
        clear_disable_fields();
    };

    let refresh = move |target: SyncTarget, clear_error: bool| {
        let Some(current) = refresh_generation.try_update(|generation| {
            *generation = generation.wrapping_add(1);
            *generation
        }) else {
            return;
        };
        if target == SyncTarget::None {
            let _ = status.try_set(None);
            let _ = loading_status.try_set(false);
            return;
        }
        let _ = loading_status.try_set(true);
        if clear_error {
            let _ = error_message.try_set(None);
        }
        let expected_target = target.clone();
        spawn_local(async move {
            let result = bridge::sync_encryption_status(target).await;
            if refresh_generation.try_get_untracked() != Some(current) {
                return;
            }
            let current_target = sync
                .settings
                .try_with_untracked(|settings| settings.target.clone());
            if current_target.as_ref() != Some(&expected_target) {
                let _ = loading_status.try_set(false);
                return;
            }
            let _ = loading_status.try_set(false);
            match result {
                Ok(state) => {
                    let _ = status.try_set(Some(state));
                }
                Err(error) => {
                    let _ = status.try_set(None);
                    if clear_error || error_message.try_get_untracked().flatten().is_none() {
                        let _ = error_message.try_set(Some(encryption_error(error)));
                    }
                }
            }
        });
    };

    // 顯示 Sync 分頁或同步目標變更時重新查詢加密狀態；切換目標或隱藏時清除密碼欄位
    let last_target = RwSignal::new(
        sync.settings
            .with_untracked(|settings| settings.target.clone()),
    );
    Effect::new(move |_| {
        let open = visible.get();
        let target = sync.settings.with(|settings| settings.target.clone());
        let target_changed = last_target.with_untracked(|prev| *prev != target);
        if target_changed {
            last_target.set(target.clone());
            let _ = pending_deletion.try_set(None);
            let _ = confirmed_deletion.try_set(None);
            let _ = show_enable.try_set(false);
            let _ = show_change.try_set(false);
            let _ = show_disable.try_set(false);
            clear_all_passwords();
            let _ = error_message.try_set(None);
            let _ = notice_message.try_set(None);
        }
        if open && target != SyncTarget::None {
            let _ = notice_message.try_set(None);
            refresh(target, true);
        } else if !open {
            let _ = refresh_generation.try_update(|generation| {
                *generation = generation.wrapping_add(1);
            });
            let _ = loading_status.try_set(false);
            let _ = show_enable.try_set(false);
            let _ = show_change.try_set(false);
            let _ = show_disable.try_set(false);
            clear_all_passwords();
            let _ = error_message.try_set(None);
            let _ = notice_message.try_set(None);
        } else {
            refresh(target, true);
        }
    });

    // 同步因加密鎖定失敗時重新查詢實際狀態（可能是 Locked、Encrypting 或 Decrypting）
    let last_locked = RwSignal::new(sync.encryption_locked.get_untracked());
    Effect::new(move |_| {
        let count = sync.encryption_locked.get();
        if count != last_locked.get_untracked() {
            last_locked.set(count);
            let target = sync
                .settings
                .with_untracked(|settings| settings.target.clone());
            if target != SyncTarget::None {
                refresh(target, false);
            }
        }
    });

    let can_enable = move || {
        enable_password.with(|password| {
            password.chars().count() >= MIN_PASSWORD_CHARS
                && enable_confirm.with(|confirm| password == confirm)
        })
    };
    let can_change = move || {
        !change_old.with(String::is_empty)
            && change_new.with(|password| {
                password.chars().count() >= MIN_PASSWORD_CHARS
                    && change_confirm.with(|confirm| password == confirm)
            })
    };

    let on_generate = move || {
        if action_busy.get_untracked() {
            return;
        }
        action_busy.set(true);
        enable_error.set(None);
        spawn_local(async move {
            let result = bridge::generate_sync_passphrase().await;
            let _ = action_busy.try_set(false);
            match result {
                Ok(passphrase) => {
                    let _ = enable_password.try_set(passphrase.clone());
                    let _ = enable_confirm.try_set(passphrase.clone());
                    let _ = generated_passphrase.try_set(Some(passphrase));
                }
                Err(error) => {
                    clear_enable_passwords();
                    let _ = enable_error.try_set(Some(encryption_error(error)));
                }
            }
        });
    };

    let on_enable = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        let password = enable_password.get_untracked();
        let confirm = enable_confirm.get_untracked();
        if target == SyncTarget::None
            || password.chars().count() < MIN_PASSWORD_CHARS
            || password != confirm
        {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = enable_error.try_set(None);
            let _ = notice_message.try_set(None);
            let _ = error_message.try_set(None);
            clear_enable_passwords();
            if let Err(error) = sync.stop_scheduler().await {
                let _ = enable_error.try_set(Some(error.message));
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            if !app.flush_tabs().await {
                sync.start_scheduler().await;
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            let safety = sync.settings.with_untracked(|settings| settings.safety);
            let policy = confirmed_deletion
                .get_untracked()
                .unwrap_or(DeletionPolicy::Ask);
            let result =
                bridge::enable_sync_encryption(target.clone(), password, policy, safety).await;
            sync.start_scheduler().await;
            let _ = action_busy.try_set(false);
            match result {
                Ok(()) => {
                    let _ = pending_deletion.try_set(None);
                    let _ = confirmed_deletion.try_set(None);
                    let _ = show_enable.try_set(false);
                    clear_enable_fields();
                    refresh(target, true);
                }
                Err(error) => {
                    if let SyncFailure::MassDeletion(pending) = &error {
                        let _ = pending_deletion.try_set(Some(pending.clone()));
                        let _ = confirmed_deletion.try_set(None);
                    }
                    let _ = enable_error.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            Ok(())
        });
    };

    let on_unlock = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        let password = unlock_password.get_untracked();
        if target == SyncTarget::None || password.is_empty() {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = error_message.try_set(None);
            let _ = notice_message.try_set(None);
            let _ = unlock_password.try_set(String::new());
            let result = bridge::unlock_sync_encryption(target.clone(), password).await;
            match result {
                Ok(()) => {
                    let sync_result = sync.run(app, DeletionPolicy::Ask).await;
                    let _ = action_busy.try_set(false);
                    match sync_result {
                        Ok(()) => refresh(target, true),
                        Err(error) => {
                            let _ = error_message.try_set(Some(error.message));
                            refresh(target, false);
                        }
                    }
                }
                Err(error) => {
                    let _ = action_busy.try_set(false);
                    let _ = error_message.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            Ok(())
        });
    };

    let on_change_password = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        let old_password = change_old.get_untracked();
        let new_password = change_new.get_untracked();
        let confirm = change_confirm.get_untracked();
        if target == SyncTarget::None
            || old_password.is_empty()
            || new_password.chars().count() < MIN_PASSWORD_CHARS
            || new_password != confirm
        {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = change_error.try_set(None);
            let _ = notice_message.try_set(None);
            let _ = error_message.try_set(None);
            clear_change_passwords();
            let result =
                bridge::change_sync_encryption_password(target.clone(), old_password, new_password)
                    .await;
            let _ = action_busy.try_set(false);
            match result {
                Ok(()) => {
                    let _ = show_change.try_set(false);
                    clear_change_fields();
                    let _ = notice_message.try_set(Some("Encryption password changed.".into()));
                    refresh(target, true);
                }
                Err(error) => {
                    let _ = change_error.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            Ok(())
        });
    };

    let on_disable = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        let password = disable_password.get_untracked();
        if target == SyncTarget::None || password.is_empty() {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = disable_error.try_set(None);
            let _ = notice_message.try_set(None);
            let _ = error_message.try_set(None);
            clear_disable_passwords();
            if let Err(error) = sync.stop_scheduler().await {
                let _ = disable_error.try_set(Some(error.message));
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            if !app.flush_tabs().await {
                sync.start_scheduler().await;
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            let safety = sync.settings.with_untracked(|settings| settings.safety);
            let policy = confirmed_deletion
                .get_untracked()
                .unwrap_or(DeletionPolicy::Ask);
            let result =
                bridge::disable_sync_encryption(target.clone(), password, policy, safety).await;
            match result {
                Ok(()) => {
                    let _ = pending_deletion.try_set(None);
                    let _ = confirmed_deletion.try_set(None);
                    let _ = show_disable.try_set(false);
                    clear_disable_fields();
                    let mut settings = sync.settings.get_untracked();
                    if settings.target == target {
                        match &mut settings.target {
                            SyncTarget::LocalDir {
                                requires_encryption,
                                ..
                            }
                            | SyncTarget::WebDav {
                                requires_encryption,
                                ..
                            } => *requires_encryption = false,
                            SyncTarget::None => {}
                        }
                        if let Err(error) = sync.save(app, settings, String::new()).await {
                            let _ = error_message.try_set(Some(error.message));
                        }
                    }
                    refresh(
                        sync.settings
                            .with_untracked(|settings| settings.target.clone()),
                        true,
                    );
                }
                Err(error) => {
                    if let SyncFailure::MassDeletion(pending) = &error {
                        let _ = pending_deletion.try_set(Some(pending.clone()));
                        let _ = confirmed_deletion.try_set(None);
                    }
                    let _ = disable_error.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            sync.start_scheduler().await;
            let _ = action_busy.try_set(false);
            Ok(())
        });
    };

    let on_forget = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        if target == SyncTarget::None {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = error_message.try_set(None);
            let _ = notice_message.try_set(None);
            let result = bridge::forget_sync_encryption_key(target.clone()).await;
            let _ = action_busy.try_set(false);
            match result {
                Ok(()) => refresh(target, true),
                Err(error) => {
                    let _ = error_message.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            Ok(())
        });
    };

    let on_confirm_plain = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        app.confirm(
            "Use this folder without encryption?",
            "Only continue if you intentionally turned off encryption on another device. Sync will upload notes as plain text.",
            "Use Plain Text",
            move || {
                let target = target.clone();
                app.run_sync(move || async move {
                    let _ = action_busy.try_set(true);
                    if let Err(error) = sync.stop_scheduler().await {
                        let _ = error_message.try_set(Some(error.message));
                        let _ = action_busy.try_set(false);
                        return Ok(());
                    }
                    if !app.flush_tabs().await {
                        sync.start_scheduler().await;
                        let _ = action_busy.try_set(false);
                        return Ok(());
                    }
                    let result = bridge::confirm_sync_unencrypted(target.clone()).await;
                    match result {
                        Ok(()) => {
                            let mut settings = sync.settings.get_untracked();
                            if settings.target == target {
                                match &mut settings.target {
                                    SyncTarget::LocalDir { requires_encryption, .. }
                                    | SyncTarget::WebDav { requires_encryption, .. } => *requires_encryption = false,
                                    SyncTarget::None => {}
                                }
                                if let Err(error) = sync.save(app, settings, String::new()).await {
                                    let _ = error_message.try_set(Some(error.message));
                                }
                            }
                        }
                        Err(error) => { let _ = error_message.try_set(Some(encryption_error(error))); }
                    }
                    refresh(sync.settings.with_untracked(|settings| settings.target.clone()), false);
                    sync.start_scheduler().await;
                    let _ = action_busy.try_set(false);
                    Ok(())
                });
            },
        );
    };

    let on_resume = move || {
        let target = sync
            .settings
            .with_untracked(|settings| settings.target.clone());
        let password = resume_password.get_untracked();
        let current = status.get_untracked();
        if target == SyncTarget::None
            || password.is_empty()
            || !matches!(
                current,
                Some(SyncEncryptionStatus::Encrypting | SyncEncryptionStatus::Decrypting)
            )
        {
            return;
        }
        app.run_sync(move || async move {
            let _ = action_busy.try_set(true);
            let _ = error_message.try_set(None);
            let _ = notice_message.try_set(None);
            let _ = resume_password.try_set(String::new());
            if let Err(error) = sync.stop_scheduler().await {
                let _ = error_message.try_set(Some(error.message));
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            if !app.flush_tabs().await {
                sync.start_scheduler().await;
                let _ = action_busy.try_set(false);
                refresh(target, false);
                return Ok(());
            }
            let safety = sync.settings.with_untracked(|settings| settings.safety);
            let policy = confirmed_deletion
                .get_untracked()
                .unwrap_or(DeletionPolicy::Ask);
            let result = match current {
                Some(SyncEncryptionStatus::Encrypting) => {
                    bridge::enable_sync_encryption(target.clone(), password, policy, safety).await
                }
                Some(SyncEncryptionStatus::Decrypting) => {
                    bridge::disable_sync_encryption(target.clone(), password, policy, safety).await
                }
                _ => Ok(()),
            };
            match result {
                Ok(()) => {
                    let _ = pending_deletion.try_set(None);
                    let _ = confirmed_deletion.try_set(None);
                    if current == Some(SyncEncryptionStatus::Decrypting) {
                        let mut settings = sync.settings.get_untracked();
                        if settings.target == target {
                            match &mut settings.target {
                                SyncTarget::LocalDir {
                                    requires_encryption,
                                    ..
                                }
                                | SyncTarget::WebDav {
                                    requires_encryption,
                                    ..
                                } => *requires_encryption = false,
                                SyncTarget::None => {}
                            }
                            if let Err(error) = sync.save(app, settings, String::new()).await {
                                let _ = error_message.try_set(Some(error.message));
                            }
                        }
                    }
                    refresh(
                        sync.settings
                            .with_untracked(|settings| settings.target.clone()),
                        true,
                    )
                }
                Err(error) => {
                    if let SyncFailure::MassDeletion(pending) = &error {
                        let _ = pending_deletion.try_set(Some(pending.clone()));
                        let _ = confirmed_deletion.try_set(None);
                    }
                    let _ = error_message.try_set(Some(encryption_error(error)));
                    refresh(target, false);
                }
            }
            sync.start_scheduler().await;
            let _ = action_busy.try_set(false);
            Ok(())
        });
    };

    view! {
        <section class="sync-encryption" aria-labelledby="sync-encryption-title">
            <h3 id="sync-encryption-title">"Encryption"</h3>
            <Show when=move || busy()>
                {working_indicator()}
            </Show>
            <fieldset disabled=controls_disabled>
                <Show when=move || pending_deletion.get().is_some()>
                    <p>{move || pending_deletion.get().map(|pending| format!(
                        "Of {} synced files, this device is missing {} and the sync destination is missing {}. Choose how to continue, then enter the password again.",
                        pending.total, pending.local_missing, pending.remote_missing,
                    ))}</p>
                    <button type="button" on:click=move |_| {
                        if let Some(pending) = pending_deletion.get_untracked() {
                            let _ = confirmed_deletion.try_set(Some(DeletionPolicy::Restore { fingerprint: pending.fingerprint }));
                            let _ = pending_deletion.try_set(None);
                            notice_message.set(Some("Restore choice saved. Retry the encryption change.".into()));
                        }
                    }>"Restore Files"</button>
                    <button type="button" on:click=move |_| {
                        if let Some(pending) = pending_deletion.get_untracked() {
                            let _ = confirmed_deletion.try_set(Some(DeletionPolicy::Allow { fingerprint: pending.fingerprint }));
                            let _ = pending_deletion.try_set(None);
                            notice_message.set(Some("Deletion choice saved. Retry the encryption change.".into()));
                        }
                    }>"Sync Deletions"</button>
                </Show>
                <Show when=move || status.get() == Some(SyncEncryptionStatus::Off)>
                    <div class="dialog-actions">
                        <button type="button" disabled=move || sync.settings.with(|settings| match &settings.target {
                            SyncTarget::LocalDir { requires_encryption, .. }
                            | SyncTarget::WebDav { requires_encryption, .. } => !requires_encryption,
                            SyncTarget::None => true,
                        }) on:click=move |_| {
                            clear_enable_fields();
                            show_enable.set(true);
                        }>"Encrypt Synced Data"</button>
                    </div>
                </Show>

                <Show when=move || status.get() == Some(SyncEncryptionStatus::MissingKey)>
                    <p>"The encryption key file is missing. Sync is stopped to protect your notes."</p>
                    <button type="button" on:click=move |_| on_confirm_plain()>"Use as Plain Text…"</button>
                </Show>

                <Show when=move || status.get() == Some(SyncEncryptionStatus::Locked)>
                    <p>"This sync folder is encrypted. Enter its password to continue syncing."</p>
                    <div class="sync-fields">
                        <label for="sync-enc-unlock-password">"Encryption Password"</label>
                        <input id="sync-enc-unlock-password" type="password" autocomplete="current-password"
                            prop:value=move || unlock_password.get()
                            on:input=move |event| unlock_password.set(event_target_value(&event))/>
                    </div>
                    <div class="dialog-actions">
                        <button type="button" disabled=move || unlock_password.with(String::is_empty)
                            on:click=move |_| on_unlock()>"Unlock"</button>
                    </div>
                </Show>

                <Show when=move || status.get() == Some(SyncEncryptionStatus::Unlocked)>
                    <p>"Synced data is encrypted."</p>
                    <div class="dialog-actions">
                        <button type="button" on:click=move |_| {
                            clear_change_fields();
                            show_change.set(true);
                        }>"Change Password…"</button>
                        <button type="button" on:click=move |_| {
                            clear_disable_fields();
                            show_disable.set(true);
                        }>"Turn Off Encryption…"</button>
                        <button type="button" on:click=move |_| on_forget()>"Forget Password on This PC"</button>
                    </div>
                </Show>

                <Show when=move || matches!(
                    status.get(),
                    Some(SyncEncryptionStatus::Encrypting | SyncEncryptionStatus::Decrypting)
                )>
                    <p>"Encryption change was interrupted."</p>
                    <div class="sync-fields">
                        <label for="sync-enc-resume-password">"Encryption Password"</label>
                        <input id="sync-enc-resume-password" type="password" autocomplete="current-password"
                            prop:value=move || resume_password.get()
                            on:input=move |event| resume_password.set(event_target_value(&event))/>
                    </div>
                    <div class="dialog-actions">
                        <button type="button" disabled=move || resume_password.with(String::is_empty)
                            on:click=move |_| on_resume()>"Resume"</button>
                    </div>
                </Show>
            </fieldset>
            <p role="status">{move || error_message.get().or_else(|| notice_message.get())}</p>
        </section>

        <dialog node_ref=enable_dialog class="sync-dialog" aria-labelledby="sync-enc-enable-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                if !action_busy.get_untracked() {
                    show_enable.set(false);
                    clear_enable_fields();
                }
            }>
            <h2 id="sync-enc-enable-title">"Encrypt Synced Data"</h2>
            <p>"If you forget this password, the synced data can’t be recovered."</p>
            <fieldset disabled=controls_disabled>
                <div class="sync-fields">
                    <label for="sync-enc-new-password">"Encryption Password"</label>
                    <input id="sync-enc-new-password" type="password" autocomplete="new-password"
                        prop:value=move || enable_password.get()
                        on:input=move |event| {
                            enable_password.set(event_target_value(&event));
                            generated_passphrase.set(None);
                        }/>
                    <label for="sync-enc-confirm-password">"Confirm Password"</label>
                    <input id="sync-enc-confirm-password" type="password" autocomplete="new-password"
                        prop:value=move || enable_confirm.get()
                        on:input=move |event| enable_confirm.set(event_target_value(&event))/>
                </div>
                <Show when=move || generated_passphrase.with(Option::is_some)>
                    <div class="sync-fields">
                        <label for="sync-enc-generated">"Generated Password"</label>
                        <input id="sync-enc-generated" type="text" readonly=true
                            prop:value=move || generated_passphrase.get().unwrap_or_default()/>
                    </div>
                </Show>
                <div class="dialog-actions">
                    <button type="button" on:click=move |_| on_generate()>"Generate Password"</button>
                </div>
            </fieldset>
            <Show when=move || action_busy.get()>
                {working_indicator()}
            </Show>
            <p role="status">{move || enable_error.get()}</p>
            <div class="dialog-actions">
                <button type="button" disabled=move || action_busy.get() on:click=move |_| {
                    show_enable.set(false);
                    clear_enable_fields();
                }>"Cancel"</button>
                <button type="button" disabled=move || controls_disabled() || !can_enable()
                    on:click=move |_| on_enable()>"Turn On"</button>
            </div>
        </dialog>

        <dialog node_ref=change_dialog class="sync-dialog" aria-labelledby="sync-enc-change-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                if !action_busy.get_untracked() {
                    show_change.set(false);
                    clear_change_fields();
                }
            }>
            <h2 id="sync-enc-change-title">"Change Password"</h2>
            <fieldset disabled=controls_disabled>
                <div class="sync-fields">
                    <label for="sync-enc-old-password">"Current Password"</label>
                    <input id="sync-enc-old-password" type="password" autocomplete="current-password"
                        prop:value=move || change_old.get()
                        on:input=move |event| change_old.set(event_target_value(&event))/>
                    <label for="sync-enc-change-new">"New Password"</label>
                    <input id="sync-enc-change-new" type="password" autocomplete="new-password"
                        prop:value=move || change_new.get()
                        on:input=move |event| change_new.set(event_target_value(&event))/>
                    <label for="sync-enc-change-confirm">"Confirm Password"</label>
                    <input id="sync-enc-change-confirm" type="password" autocomplete="new-password"
                        prop:value=move || change_confirm.get()
                        on:input=move |event| change_confirm.set(event_target_value(&event))/>
                </div>
            </fieldset>
            <Show when=move || action_busy.get()>
                {working_indicator()}
            </Show>
            <p role="status">{move || change_error.get()}</p>
            <div class="dialog-actions">
                <button type="button" disabled=move || action_busy.get() on:click=move |_| {
                    show_change.set(false);
                    clear_change_fields();
                }>"Cancel"</button>
                <button type="button" disabled=move || controls_disabled() || !can_change()
                    on:click=move |_| on_change_password()>"Change Password"</button>
            </div>
        </dialog>

        <dialog node_ref=disable_dialog class="sync-dialog" aria-labelledby="sync-enc-disable-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                if !action_busy.get_untracked() {
                    show_disable.set(false);
                    clear_disable_fields();
                }
            }>
            <h2 id="sync-enc-disable-title">"Turn Off Encryption"</h2>
            <p>"Synced data will be stored unencrypted at the sync destination."</p>
            <fieldset disabled=controls_disabled>
                <div class="sync-fields">
                    <label for="sync-enc-disable-password">"Encryption Password"</label>
                    <input id="sync-enc-disable-password" type="password" autocomplete="current-password"
                        prop:value=move || disable_password.get()
                        on:input=move |event| disable_password.set(event_target_value(&event))/>
                </div>
            </fieldset>
            <Show when=move || action_busy.get()>
                {working_indicator()}
            </Show>
            <p role="status">{move || disable_error.get()}</p>
            <div class="dialog-actions">
                <button type="button" disabled=move || action_busy.get() on:click=move |_| {
                    show_disable.set(false);
                    clear_disable_fields();
                }>"Cancel"</button>
                <button type="button" disabled=move || controls_disabled() || disable_password.with(String::is_empty)
                    on:click=move |_| on_disable()>"Turn Off"</button>
            </div>
        </dialog>
    }
}
