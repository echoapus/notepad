use leptos::html::Dialog;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Event, KeyboardEvent};

use crate::bridge::{restore_quick_open_focus, reveal_quick_open_selection};
use crate::quick_open::ranked_notes;
use crate::state::App;

#[component]
pub(crate) fn QuickOpen(app: App) -> impl IntoView {
    let dialog = NodeRef::<Dialog>::new();
    let query = RwSignal::new(String::new());
    let selected = RwSignal::new(0_usize);
    let restore_focus = RwSignal::new(false);
    let matches = Memo::new(move |_| {
        app.listing
            .with(|listing| ranked_notes(&listing.notes, &query.get()))
    });
    Effect::new(move |_| {
        let count = matches.get().len();
        if selected.get_untracked() >= count {
            selected.set(0);
        }
    });

    Effect::new(move |_| {
        let open = app.quick_open.get();
        if let Some(element) = dialog.get() {
            if open && !element.open() {
                query.set(String::new());
                selected.set(0);
                restore_focus.set(true);
                let _ = element.show_modal();
            } else if !open && element.open() {
                element.close();
            }
        }
    });

    view! {
        <dialog node_ref=dialog class="sync-dialog quick-open" aria-labelledby="quick-open-title"
            on:cancel=move |event: Event| {
                event.prevent_default();
                app.quick_open.set(false);
            }
            on:close=move |_| {
                app.quick_open.set(false);
                restore_quick_open_focus(restore_focus.get_untracked());
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.is_composing() || event.key_code() == 229 { return; }
                let notes = matches.get_untracked();
                let target_is_button = event.target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|element| element.tag_name() == "BUTTON");
                match event.key().as_str() {
                    "ArrowDown" if !notes.is_empty() => {
                        event.prevent_default();
                        selected.set((selected.get_untracked() + 1).min(notes.len() - 1));
                        reveal_quick_open_selection();
                    }
                    "ArrowUp" if !notes.is_empty() => {
                        event.prevent_default();
                        selected.set(selected.get_untracked().saturating_sub(1));
                        reveal_quick_open_selection();
                    }
                    "Enter" if !app.busy.get_untracked() && !target_is_button => {
                        event.prevent_default();
                        if let Some(note) = notes.get(selected.get_untracked()) {
                            restore_focus.set(false);
                            app.quick_open.set(false);
                            app.open(note.id.clone());
                        }
                    }
                    _ => {}
                }
            }>
            <h2 id="quick-open-title">"Quick Open"</h2>
            <input type="search" autofocus aria-label="Search note titles" placeholder="Search note titles"
                prop:value=move || query.get()
                on:input=move |event| {
                    query.set(event_target_value(&event));
                    selected.set(0);
                }/>
            <ul class="quick-open-results" aria-label="Matching notes">
                {move || {
                    let notebooks = app.listing.with(|listing| listing.notebooks.clone());
                    matches.get().into_iter().enumerate().map(|(index, note)| {
                        let id = note.id;
                        let label = if note.title.is_empty() { "Untitled Note".to_owned() } else { note.title };
                        let notebook = notebooks.iter().find(|book| book.id == note.notebook)
                            .map_or_else(|| "Unfiled".to_owned(), |book| book.title.clone());
                        view! {
                            <li>
                                <button type="button" class:selected=move || selected.get() == index
                                    aria-label=format!("Open {label}, {notebook}")
                                    disabled=move || app.busy.get()
                                    on:click=move |_| {
                                        restore_focus.set(false);
                                        app.quick_open.set(false);
                                        app.open(id.clone());
                                    }>
                                    <span>{label.clone()}</span><small>{notebook.clone()}</small>
                                </button>
                            </li>
                        }
                    }).collect_view()
                }}
            </ul>
            <button type="button" aria-label="Close Quick Open"
                on:click=move |_| app.quick_open.set(false)>"Close"</button>
        </dialog>
    }
}
