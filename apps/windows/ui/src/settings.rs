use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, HtmlInputElement, KeyboardEvent};

use crate::bridge::invoke;
use crate::state::{
    App, Appearance, ImageFileNames, Mode, MAX_FONT_SIZE, MAX_PREVIEW_FONT_SIZE, MIN_FONT_SIZE,
};
use crate::sync_view::{modal, SyncSettingsPanel};

// Only include tabs that have a corresponding settings panel.
const TABS: &[(&str, &str)] = &[
    ("appearance", "Appearance"),
    ("editor", "Editor"),
    ("vault", "Notes Folder"),
    ("sync", "Sync"),
];

fn next_tab(index: usize, key: &str) -> Option<usize> {
    match key {
        "ArrowLeft" => Some((index + TABS.len() - 1) % TABS.len()),
        "ArrowRight" => Some((index + 1) % TABS.len()),
        "Home" => Some(0),
        "End" => Some(TABS.len() - 1),
        _ => None,
    }
}

#[component]
pub(crate) fn SettingsButton(app: App) -> impl IntoView {
    let show: RwSignal<bool> = RwSignal::new(false);
    let selected: RwSignal<&'static str> = RwSignal::new(TABS[0].0);
    let sync_visible = Signal::derive(move || show.get() && selected.get() == "sync");
    let dialog = modal(show);
    Effect::new(move |_| {
        if app.ready.get() && app.vault_location.with(Option::is_none) {
            selected.set("vault");
            show.set(true);
        }
    });
    view! {
        <button type="button" on:click=move |_| show.set(true)>"Settings"</button>
        <dialog node_ref=dialog class="sync-dialog" aria-labelledby="settings-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                show.set(false);
            }>
            <h2 id="settings-title">"Settings"</h2>
            <div class="settings-tabs" role="tablist" aria-label="Settings">
                {TABS.iter().copied().enumerate().map(|(index, (id, label))| view! {
                    <button type="button" role="tab" id=format!("settings-tab-{id}")
                        aria-controls=format!("settings-panel-{id}")
                        aria-selected=move || (selected.get() == id).to_string()
                        tabindex=move || if selected.get() == id { "0" } else { "-1" }
                        autofocus=move || selected.get() == id
                        on:click=move |_| selected.set(id)
                        on:keydown=move |event: KeyboardEvent| {
                            if let Some(next) = next_tab(index, &event.key()) {
                                event.prevent_default();
                                let id = TABS[next].0;
                                selected.set(id);
                                if let Some(button) = document().get_element_by_id(&format!("settings-tab-{id}")) {
                                    let _ = button.unchecked_into::<HtmlElement>().focus();
                                }
                            }
                        }>{label}</button>
                }).collect_view()}
            </div>
            <div id="settings-panel-appearance" role="tabpanel" aria-labelledby="settings-tab-appearance"
                tabindex="0" hidden=move || selected.get() != "appearance">
                <AppearanceSettings app=app/>
            </div>
            <div id="settings-panel-editor" role="tabpanel" aria-labelledby="settings-tab-editor"
                tabindex="0" hidden=move || selected.get() != "editor">
                <EditorSettings app=app/>
            </div>
            <div id="settings-panel-vault" role="tabpanel" aria-labelledby="settings-tab-vault"
                tabindex="0" hidden=move || selected.get() != "vault">
                <VaultSettings app=app/>
            </div>
            <div id="settings-panel-sync" role="tabpanel" aria-labelledby="settings-tab-sync"
                tabindex="0" hidden=move || selected.get() != "sync">
                <SyncSettingsPanel app=app show=show visible=sync_visible/>
            </div>
            <div class="dialog-actions">
                <button type="button" on:click=move |_| show.set(false)>"Close"</button>
            </div>
        </dialog>
    }
}

#[component]
fn AppearanceSettings(app: App) -> impl IntoView {
    view! {
        <div class="sync-fields">
            <label for="settings-theme">"Theme"</label>
            <select id="settings-theme"
                prop:value=move || app.prefs.with(|prefs| prefs.family.clone())
                on:change=move |event| app.set_theme(|prefs| prefs.family = event_target_value(&event))>
                {move || app.themes.with(|themes| themes.iter().filter(|theme| !theme.dark)
                    .map(|theme| {
                        let family = theme.family.clone();
                        let selected = family.clone();
                        let label = theme.display_name.strip_suffix(" Light")
                            .unwrap_or(&theme.display_name).to_owned();
                        view! {
                            <option value=family selected=move || app.prefs.with(|prefs| prefs.family == selected)>
                                {label}
                            </option>
                        }
                    }).collect_view())}
            </select>
            <label for="settings-appearance">"Appearance"</label>
            <select id="settings-appearance"
                prop:value=move || app.prefs.with(|prefs| prefs.appearance.as_str())
                on:change=move |event| app.set_theme(|prefs| {
                    prefs.appearance = match event_target_value(&event).as_str() {
                        "light" => Appearance::Light,
                        "dark" => Appearance::Dark,
                        _ => Appearance::System,
                    };
                })>
                <option value="system">"System"</option>
                <option value="light">"Light"</option>
                <option value="dark">"Dark"</option>
            </select>
            <label for="settings-editor-font">"Editor Font"</label>
            <input id="settings-editor-font" list="editor-fonts" placeholder="System Font"
                prop:value=move || app.editor_prefs.with(|prefs| prefs.font_family.clone())
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.font_family = event_target_value(&event).trim().to_owned())/>
            <datalist id="editor-fonts">
                {["Arial", "Cascadia Mono", "Consolas", "Courier New", "Georgia", "Segoe UI", "Times New Roman"]
                    .into_iter().map(|font| view! { <option value=font/> }).collect_view()}
            </datalist>
            <label for="settings-line-spacing">"Line Spacing"</label>
            <select id="settings-line-spacing"
                prop:value=move || app.editor_prefs.with(|prefs| prefs.line_spacing.to_string())
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.line_spacing = event_target_value(&event).parse().unwrap_or(1.6))>
                <option value="1">"Standard"</option>
                <option value="1.3">"Comfortable"</option>
                <option value="1.6">"Loose"</option>
            </select>
            <label for="settings-limit-width">"Limit Line Width"</label>
            <input id="settings-limit-width" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.limit_line_width)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.limit_line_width = event_target_checked(&event))/>
            <label for="settings-max-width">"Maximum Line Width (characters)"</label>
            <select id="settings-max-width" disabled=move || !app.editor_prefs.with(|prefs| prefs.limit_line_width)
                prop:value=move || app.editor_prefs.with(|prefs| prefs.max_line_width.to_string())
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.max_line_width = event_target_value(&event).parse().unwrap_or(80))>
                {(60..=140).step_by(10).map(|width| view! { <option value=width.to_string()>{width}</option> }).collect_view()}
            </select>
            <label for="settings-font-size">"Editor Font Size"</label>
            <input id="settings-font-size" type="number" step="1"
                min=MIN_FONT_SIZE.to_string() max=MAX_FONT_SIZE.to_string()
                prop:value=move || app.font_size.get().to_string()
                on:change=move |event: Event| {
                    if let Ok(size) = event_target_value(&event).parse() {
                        app.set_font_size(size);
                    }
                    // 超出範圍或無法解析時，把欄位改回實際大小
                    if let Some(input) = event.target().and_then(|target| target.dyn_into::<HtmlInputElement>().ok()) {
                        input.set_value(&app.font_size.get_untracked().to_string());
                    }
                }/>
            <label for="settings-preview-font">"Preview Font"</label>
            <select id="settings-preview-font"
                prop:value=move || app.preview_style.with(|style| style.font.clone())
                on:change=move |event| app.set_preview_style(|style| style.font = event_target_value(&event))>
                <option value="system">"System"</option>
                <option value="serif">"Serif"</option>
                <option value="monospace">"Monospace"</option>
            </select>
            <label for="settings-preview-size">"Preview Font Size"</label>
            <input id="settings-preview-size" type="number" step="1"
                min=MIN_FONT_SIZE.to_string() max=MAX_PREVIEW_FONT_SIZE.to_string()
                prop:value=move || app.preview_style.with(|style| style.font_size.to_string())
                on:change=move |event: Event| {
                    if let Ok(size) = event_target_value(&event).parse() {
                        app.set_preview_style(|style| style.font_size = size);
                    }
                    if let Some(input) = event.target().and_then(|target| target.dyn_into::<HtmlInputElement>().ok()) {
                        input.set_value(&app.preview_style.with_untracked(|style| style.font_size.to_string()));
                    }
                }/>
            <label for="settings-preview-width">"Preview Width"</label>
            <select id="settings-preview-width"
                prop:value=move || app.preview_style.with(|style| style.width.clone())
                on:change=move |event| app.set_preview_style(|style| style.width = event_target_value(&event))>
                <option value="narrow">"Narrow"</option>
                <option value="medium">"Medium"</option>
                <option value="wide">"Wide"</option>
                <option value="full">"Full"</option>
            </select>
        </div>
    }
}

#[component]
fn EditorSettings(app: App) -> impl IntoView {
    view! {
        <div class="sync-fields">
            <label for="settings-open-mode">"Open Notes in"</label>
            <select id="settings-open-mode"
                prop:value=move || app.editor_prefs.with(|prefs| if prefs.open_mode == Mode::Preview { "preview" } else { "edit" })
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.open_mode = if event_target_value(&event) == "preview" { Mode::Preview } else { Mode::Edit })>
                <option value="edit">"Edit"</option>
                <option value="preview">"Preview"</option>
            </select>
            <label for="settings-tab-width">"Tab Width (spaces)"</label>
            <select id="settings-tab-width"
                prop:value=move || app.editor_prefs.with(|prefs| prefs.tab_width.to_string())
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.tab_width = event_target_value(&event).parse().unwrap_or(4))>
                {(1..=8).map(|width| view! { <option value=width.to_string()>{width}</option> }).collect_view()}
            </select>
            <label for="settings-autosave">"Autosave Delay (s)"</label>
            <select id="settings-autosave"
                prop:value=move || app.editor_prefs.with(|prefs| prefs.autosave_delay.to_string())
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.autosave_delay = event_target_value(&event).parse().unwrap_or(1.0))>
                {(1..=20).map(|step| {
                    let value = (step as f64 / 2.0).to_string();
                    let label = value.clone();
                    view! { <option value=value>{label}</option> }
                }).collect_view()}
            </select>
            <label for="settings-smart-quotes">"Smart Quotes"</label>
            <input id="settings-smart-quotes" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.smart_quotes)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.smart_quotes = event_target_checked(&event))/>
            <label for="settings-smart-dashes">"Smart Dashes"</label>
            <input id="settings-smart-dashes" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.smart_dashes)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.smart_dashes = event_target_checked(&event))/>
            <label for="settings-spell-check">"Check Spelling"</label>
            <input id="settings-spell-check" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.spell_check)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.spell_check = event_target_checked(&event))/>
            <label for="settings-auto-pair">"Auto-Pair Brackets and Quotes"</label>
            <input id="settings-auto-pair" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.auto_pair)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.auto_pair = event_target_checked(&event))/>
            <label for="settings-continue-lists">"Continue Lists on Return"</label>
            <input id="settings-continue-lists" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.continue_lists)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.continue_lists = event_target_checked(&event))/>
            <label for="settings-paste-urls">"Paste URLs as Links"</label>
            <input id="settings-paste-urls" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.paste_urls_as_links)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.paste_urls_as_links = event_target_checked(&event))/>
            <label for="settings-paste-web">"Paste Web Content as"</label>
            <select id="settings-paste-web"
                prop:value=move || app.editor_prefs.with(|prefs| if prefs.paste_web_content_as_markdown { "markdown" } else { "plain" })
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.paste_web_content_as_markdown = event_target_value(&event) == "markdown")>
                <option value="markdown">"Markdown"</option>
                <option value="plain">"Plain Text"</option>
            </select>
            <label for="settings-typewriter-mode">"Typewriter Mode"</label>
            <input id="settings-typewriter-mode" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.typewriter_mode)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.typewriter_mode = event_target_checked(&event))/>
        </div>
        <h3>"Images"</h3>
        <div class="sync-fields">
            <label for="settings-image-size">"Resize Large Images"</label>
            <select id="settings-image-size"
                prop:value=move || app.editor_prefs.with(|prefs| prefs.resize_large_images.to_string())
                on:change=move |event| app.set_editor_prefs(|prefs| {
                    prefs.resize_large_images = event_target_value(&event).parse().unwrap_or(2400);
                })>
                <option value="0">"Off"</option>
                <option value="1600">"1600 px"</option>
                <option value="2400">"2400 px"</option>
            </select>
            <label for="settings-image-names">"Image File Names"</label>
            <select id="settings-image-names"
                prop:value=move || app.editor_prefs.with(|prefs| match prefs.image_file_names {
                    ImageFileNames::Random => "random",
                    ImageFileNames::DateAndTime => "date",
                    ImageFileNames::NoteTitle => "title",
                })
                on:change=move |event| app.set_editor_prefs(|prefs| {
                    prefs.image_file_names = match event_target_value(&event).as_str() {
                        "date" => ImageFileNames::DateAndTime,
                        "title" => ImageFileNames::NoteTitle,
                        _ => ImageFileNames::Random,
                    };
                })>
                <option value="random">"Random"</option>
                <option value="date">"Date and Time"</option>
                <option value="title">"Note Title"</option>
            </select>
        </div>
        <h3>"Kanban"</h3>
        <div class="sync-fields">
            <label for="settings-kanban-auto-done">"Mark Cards Complete in the Last Column"</label>
            <input id="settings-kanban-auto-done" type="checkbox"
                prop:checked=move || app.editor_prefs.with(|prefs| prefs.kanban_auto_done)
                on:change=move |event| app.set_editor_prefs(|prefs| prefs.kanban_auto_done = event_target_checked(&event))/>
        </div>
    }
}

#[component]
fn VaultSettings(app: App) -> impl IntoView {
    let message = RwSignal::new(None::<String>);
    let paths = RwSignal::new(Vec::<String>::new());
    let selected = RwSignal::new(std::collections::BTreeSet::<String>::new());
    let scanned_location = RwSignal::new(None::<String>);
    let disabled = move || !app.ready.get() || app.working.get() || app.vault_working.get();
    view! {
        <p>"Current Location"</p>
        <p style="overflow-wrap: anywhere">{move || app.vault_location.get().unwrap_or_else(|| "No folder selected".into())}</p>
        <p role="status">{move || app.warning.get()}</p>
        <button type="button" disabled=disabled
            on:click=move |_| app.vault_action(false, message)>"Change Notes Folder…"</button>
        <h3>"Backup"</h3>
        <button type="button" disabled=move || disabled() || app.vault_location.with(Option::is_none)
            on:click=move |_| app.vault_action(true, message)>"Back Up…"</button>
        <p>"Saves all notes, images, and Trash as a ZIP file. Sync settings aren’t included."</p>
        <h3>"Images"</h3>
        <button type="button" disabled=move || app.busy.get() || app.vault_location.with(Option::is_none)
            on:click=move |_| {
                paths.set(Vec::new());
                selected.update(|items| items.clear());
                app.run(move || async move {
                    if !app.flush_tabs().await { return Ok(()); }
                    let location = app.vault_location.get_untracked();
                    let found: Vec<String> = invoke("unused_images", json!({})).await?;
                    if app.vault_location.get_untracked() != location { return Ok(()); }
                    scanned_location.set(location);
                    message.set(found.is_empty().then(|| "No unused images found.".into()));
                    paths.set(found);
                    Ok(())
                });
            }>"Clean Up Unused Images…"</button>
        <div hidden=move || paths.with(Vec::is_empty) || scanned_location.get() != app.vault_location.get()>
            <p>"Select images to move to Trash"</p>
            <button type="button" on:click=move |_| {
                if selected.with_untracked(|items| items.len()) == paths.with_untracked(Vec::len) {
                    selected.update(|items| items.clear());
                } else {
                    selected.set(paths.get_untracked().into_iter().collect());
                }
            }>{move || if selected.with(|items| items.len()) == paths.with(Vec::len) { "Deselect All" } else { "Select All" }}</button>
            <div class="unused-images">
                {move || paths.get().into_iter().map(|path| {
                    let checked = path.clone();
                    let change = path.clone();
                    view! {
                        <label><input type="checkbox" prop:checked=move || selected.with(|items| items.contains(&checked))
                            on:change=move |event| selected.update(|items| {
                                if event_target_checked(&event) { items.insert(change.clone()); }
                                else { items.remove(&change); }
                            })/>{path}</label>
                    }
                }).collect_view()}
            </div>
            <button type="button" on:click=move |_| {
                paths.set(Vec::new());
                selected.update(|items| items.clear());
            }>"Cancel"</button>
            <button type="button" disabled=move || app.busy.get() || selected.with(|items| items.is_empty())
                on:click=move |_| {
                    let chosen: Vec<_> = selected.get_untracked().into_iter().collect();
                    app.run(move || async move {
                        if scanned_location.get_untracked() != app.vault_location.get_untracked() {
                            return Err(crate::bridge::io_error("The notes folder changed. Scan again."));
                        }
                        if !app.flush_tabs().await { return Ok(()); }
                        invoke::<()>("trash_unused_images", json!({ "paths": chosen })).await?;
                        message.set(Some(format!("Moved {} {} to Trash.", chosen.len(), if chosen.len() == 1 { "image" } else { "images" })));
                        paths.set(Vec::new());
                        selected.update(|items| items.clear());
                        Ok(())
                    });
                }>{move || format!("Move to Trash ({})", selected.with(|items| items.len()))}</button>
        </div>
        <h3>"Reset"</h3>
        <button type="button" disabled=move || app.busy.get()
            on:click=move |_| {
                if window().confirm_with_message("Reset all settings? This clears all settings, signs out of sync, and forgets your notes folder. Your notes stay in their folder and on the sync server. HamsterNut will quit; open it again to start over.").unwrap_or(false) {
                    app.reset_settings();
                }
            }>"Reset All Settings…"</button>
        <p role="status">{move || message.get()}</p>
    }
}

#[cfg(test)]
mod tests {
    use super::{next_tab, TABS};

    #[test]
    fn settings_navigation_wraps_between_available_tabs() {
        assert_eq!(TABS[0].0, "appearance");
        assert_eq!(TABS[1].0, "editor");
        assert_eq!(TABS[2].0, "vault");
        assert_eq!(TABS[3].0, "sync");
        assert_eq!(next_tab(0, "ArrowLeft"), Some(3));
        assert_eq!(next_tab(3, "ArrowRight"), Some(0));
        assert_eq!(next_tab(0, "ArrowRight"), Some(1));
        assert_eq!(next_tab(1, "ArrowLeft"), Some(0));
        assert_eq!(next_tab(1, "Home"), Some(0));
        assert_eq!(next_tab(0, "End"), Some(3));
        assert_eq!(next_tab(0, "Tab"), None);
    }
}
