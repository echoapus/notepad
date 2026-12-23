mod bridge;
mod calendar;
mod editor;
mod editor_keys;
mod editor_text;
mod encryption_view;
mod kanban;
mod prompt;
mod quick_open;
mod quick_open_view;
mod settings;
mod sidebar;
mod state;
mod sync;
mod sync_view;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::calendar::Calendar;
use crate::editor::{Editor, MoreActions};
use crate::kanban::{Board, NewBoardDialog};
use crate::prompt::PromptDialog;
use crate::quick_open_view::QuickOpen;
use crate::sidebar::{new_note, Sidebar, Trash};
use crate::state::{App, Appearance, Mode, CALENDAR_TAB};
use crate::sync_view::SyncBar;

fn main() {
    leptos::mount::mount_to_body(|| view! { <Notepad/> });
}

#[component]
fn Notepad() -> impl IntoView {
    let app = App::new();
    app.start();
    let active = Memo::new(move |_| {
        if app.show_trash.get() {
            None
        } else {
            app.active.get()
        }
    });
    let dark = move || match app.prefs.with(|prefs| prefs.appearance) {
        Appearance::System => app.system_dark.get(),
        Appearance::Light => false,
        Appearance::Dark => true,
    };

    view! {
        <div class="app" class:dark=dark class:sidebar-collapsed=move || app.sidebar_collapsed.get()
            style=move || format!("--editor-font-size:{}px", app.font_size.get())>
            <Sidebar app=app/>
            <main class="workspace">
                <header class="work-header">
                    <button type="button" class="sidebar-toggle" aria-label="Sidebar" title="Toggle Sidebar (Ctrl+\\)" aria-keyshortcuts="Control+\\"
                        aria-controls="sidebar" aria-expanded=move || (!app.sidebar_collapsed.get()).to_string()
                        on:click=move |_| app.toggle_sidebar()>"☰"</button>
                    <Tabs app=app/>
                    <For each=move || active.get().filter(|id| {
                        app.tabs.with(|tabs| tabs.iter().any(|tab| {
                            &tab.summary.id == id && tab.mode == Mode::Board
                        }))
                    }).into_iter() key=String::clone
                        children=move |id| view! {
                            <div class="board-actions"><MoreActions app=app id=id/></div>
                        }/>
                </header>
                <Show when=move || app.warning.with(Option::is_some)>
                    <div class="notice" role="status">{move || app.warning.get()}</div>
                </Show>
                <Show when=move || app.error.with(Option::is_some)>
                    <div class="notice" role="alert">
                        <span>{move || app.error.get()}</span>
                        <button aria-label="Dismiss error" on:click=move |_| app.error.set(None)>"×"</button>
                    </div>
                </Show>
                <Show when=move || app.exported_path.with(Option::is_some)>
                    <div class="notice export-notice" role="status">
                        <span>{move || app.exported_path.get().map(|path| format!("Exported to {path}"))}</span>
                        <button aria-label="Dismiss export status" on:click=move |_| app.exported_path.set(None)>"×"</button>
                    </div>
                </Show>
                <Show when=move || app.show_trash.get()><Trash app=app/></Show>
                <For each=move || active.get().into_iter() key=String::clone
                    children=move |id| view! { <ActivePanel app=app id=id/> }/>
                <Show when=move || !app.show_trash.get() && active.get().is_none()>
                    <Show when=move || app.ready.get()
                        fallback=|| view! { <p class="empty" role="status">"Opening vault…"</p> }>
                        <section class="editor-empty" aria-labelledby="editor-empty-title">
                            <img src="hamster.svg" alt="" width="78" height="92"/>
                            <h1 id="editor-empty-title">{move || if app.vault_location.with(Option::is_none) {
                                "No notes folder"
                            } else if app.listing.with(|listing| listing.notes.is_empty()) {
                                "Nothing stashed yet"
                            } else {
                                "No note open"
                            }}</h1>
                            <Show when=move || app.vault_location.with(Option::is_some)
                                fallback=|| view! { <p>"Choose your notes folder in Settings."</p> }>
                                <p>"Write something down. I’ll keep it safe."</p>
                                <button type="button" disabled=move || app.busy.get()
                                    on:click=move |_| new_note(app, app.selected_notebook())>"New Note"</button>
                            </Show>
                        </section>
                    </Show>
                </Show>
                <SyncBar app=app/>
                <NewBoardDialog app=app/>
                <QuickOpen app=app/>
                <PromptDialog app=app/>
            </main>
        </div>
    }
}

#[component]
fn ActivePanel(app: App, id: String) -> impl IntoView {
    match id.as_str() {
        CALENDAR_TAB => view! { <Calendar app=app/> }.into_any(),
        _ => {
            let id = StoredValue::new(id);
            let board = Memo::new(move |_| {
                app.tabs.with(|tabs| {
                    tabs.iter().any(|tab| {
                        id.with_value(|id| &tab.summary.id == id) && tab.mode == Mode::Board
                    })
                })
            });
            view! {
                <Show when=move || board.get()
                    fallback=move || view! { <Editor app=app id=id.get_value()/> }>
                    <Board app=app id=id.get_value()/>
                </Show>
            }
            .into_any()
        }
    }
}

#[component]
fn Tabs(app: App) -> impl IntoView {
    let ids = Memo::new(move |_| {
        app.tabs.with(|tabs| {
            tabs.iter()
                .map(|tab| tab.summary.id.clone())
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div class="tabs" role="tablist" aria-label="Open tabs" hidden=move || { ids.with(|ids| ids.len() < 2) }>
            <For each=move || ids.get() key=String::clone
                children=move |id| view! { <TabButton app=app id=id/> }/>
        </div>
    }
}

#[component]
fn TabButton(app: App, id: String) -> impl IntoView {
    let title_id = id.clone();
    let selected_id = id.clone();
    let click_id = id.clone();
    let close_id = id.clone();
    let drag_id = id.clone();
    let drop_id = id.clone();
    let key_id = id.clone();
    let title = Memo::new(move |_| {
        app.tabs.with(|tabs| {
            tabs.iter()
                .find(|tab| tab.summary.id == title_id)
                .map(|tab| {
                    let title = &tab.summary.title;
                    if tab.dirty() {
                        format!("{title} •")
                    } else {
                        title.clone()
                    }
                })
                .unwrap_or_default()
        })
    });
    let selected = move || {
        !app.show_trash.get()
            && app
                .active
                .with(|active| active.as_ref() == Some(&selected_id))
    };
    let aria_selected = selected.clone();
    view! {
        <div class="tab" role="presentation" class:selected=selected draggable="true"
            on:dragstart=move |event: web_sys::DragEvent| {
                if let Some(data) = event.data_transfer() {
                    let _ = data.set_data("application/x-notepad-tab", &drag_id);
                    data.set_effect_allowed("move");
                }
            }
            on:dragover=move |event: web_sys::DragEvent| event.prevent_default()
            on:drop=move |event: web_sys::DragEvent| {
                event.prevent_default();
                if let Some(data) = event.data_transfer() {
                    if let Ok(from) = data.get_data("application/x-notepad-tab") {
                        app.reorder(&from, &drop_id);
                    }
                }
            }>
            <button role="tab" id=format!("tab-{id}") aria-controls="note-panel"
                aria-selected=move || if aria_selected() { "true" } else { "false" }
                title=move || title.get()
                on:click=move |_| app.select(click_id.clone())
                on:keydown=move |event: web_sys::KeyboardEvent| {
                    let forward = match event.key().as_str() {
                        "ArrowLeft" => false,
                        "ArrowRight" => true,
                        _ => return,
                    };
                    let neighbor = app.tabs.with_untracked(|tabs| {
                        let index = tabs.iter().position(|tab| tab.summary.id == key_id)?;
                        let index = if forward { index + 1 } else { index.checked_sub(1)? };
                        tabs.get(index).map(|tab| tab.summary.id.clone())
                    });
                    if let Some(neighbor) = neighbor {
                        event.prevent_default();
                        if event.alt_key() {
                            app.reorder(&key_id, &neighbor);
                        } else {
                            app.select(neighbor.clone());
                            if let Some(button) = document().get_element_by_id(&format!("tab-{neighbor}")) {
                                let _ = button.unchecked_into::<web_sys::HtmlElement>().focus();
                            }
                        }
                    }
                }>
                {move || title.get()}
            </button>
            <button class="close-tab" type="button" aria-label=move || format!("Close {}", title.get())
                disabled=move || app.busy.get()
                on:click=move |_| app.close(close_id.clone())>"×"</button>
        </div>
    }
}
