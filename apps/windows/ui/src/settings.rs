use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlInputElement};

use crate::state::{App, Appearance, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::sync_view::modal;

#[component]
pub(crate) fn SettingsButton(app: App) -> impl IntoView {
    let show = RwSignal::new(false);
    let dialog = modal(show);
    view! {
        <button type="button" on:click=move |_| show.set(true)>"Settings"</button>
        <dialog node_ref=dialog class="sync-dialog" aria-labelledby="settings-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                show.set(false);
            }>
            <h2 id="settings-title">"Settings"</h2>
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
            </div>
            <div class="dialog-actions">
                <button type="button" on:click=move |_| show.set(false)>"Close"</button>
            </div>
        </dialog>
    }
}
