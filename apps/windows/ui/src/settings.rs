use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, HtmlInputElement, KeyboardEvent};

use crate::state::{
    App, Appearance, ImageFileNames, MAX_FONT_SIZE, MAX_PREVIEW_FONT_SIZE, MIN_FONT_SIZE,
};
use crate::sync_view::{modal, SyncSettingsPanel};

// Only include tabs that have a corresponding settings panel.
const TABS: &[(&str, &str)] = &[
    ("appearance", "Appearance"),
    ("editor", "Editor"),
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
    let dialog = modal(show);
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
            <div id="settings-panel-sync" role="tabpanel" aria-labelledby="settings-tab-sync"
                tabindex="0" hidden=move || selected.get() != "sync">
                <SyncSettingsPanel app=app show=show/>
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
    }
}

#[cfg(test)]
mod tests {
    use super::{next_tab, TABS};

    #[test]
    fn settings_navigation_wraps_between_available_tabs() {
        assert_eq!(TABS[0].0, "appearance");
        assert_eq!(TABS[1].0, "editor");
        assert_eq!(TABS[2].0, "sync");
        assert_eq!(next_tab(0, "ArrowLeft"), Some(2));
        assert_eq!(next_tab(2, "ArrowRight"), Some(0));
        assert_eq!(next_tab(0, "ArrowRight"), Some(1));
        assert_eq!(next_tab(1, "ArrowLeft"), Some(0));
        assert_eq!(next_tab(1, "Home"), Some(0));
        assert_eq!(next_tab(0, "End"), Some(2));
        assert_eq!(next_tab(0, "Tab"), None);
    }
}
