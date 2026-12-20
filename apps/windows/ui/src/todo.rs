use std::cmp::Ordering;
use std::sync::Arc;

use js_sys::Date;
use leptos::prelude::*;
use notepad_windows_api::{
    ErrorKind, NoteDocument, NoteSummary, TodoEdit, TodoItem, TodoSource, TodoUndo,
};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::bridge::{invoke, load, store};
use crate::calendar::day_key;
use crate::state::{App, TODO_TAB};

const HIDE_COMPLETED_KEY: &str = "notepad.todo.hide_completed";

#[derive(Clone)]
pub(crate) struct TodoEntry {
    pub document: Arc<NoteDocument>,
    pub index: u32,
    pub item: TodoItem,
}

impl TodoEntry {
    fn matches(&self, other: &Self) -> bool {
        self.document.summary.id == other.document.summary.id
            && self.index == other.index
            && self.item == other.item
    }
}

pub(crate) fn creation_time(note: &NoteSummary) -> f64 {
    let time = Date::parse(&note.created);
    if time.is_finite() {
        time
    } else {
        f64::INFINITY
    }
}

pub(crate) fn creation_order(left: &NoteSummary, right: &NoteSummary) -> Ordering {
    creation_time(left)
        .total_cmp(&creation_time(right))
        .then_with(|| left.id.cmp(&right.id))
}

fn sorted_entries(mut sources: Vec<TodoSource>) -> Vec<TodoEntry> {
    sources.sort_by(|left, right| creation_order(&left.document.summary, &right.document.summary));
    let mut entries: Vec<_> = sources
        .into_iter()
        .flat_map(|source| {
            let document = Arc::new(source.document);
            source
                .items
                .into_iter()
                .enumerate()
                .map_while(move |(index, item)| {
                    Some(TodoEntry {
                        document: Arc::clone(&document),
                        index: u32::try_from(index).ok()?,
                        item,
                    })
                })
        })
        .collect();
    entries.sort_by(|left, right| {
        let priority = |item: &TodoItem| (item.done, item.done || item.due.is_empty());
        priority(&left.item)
            .cmp(&priority(&right.item))
            .then_with(|| {
                if left.item.done {
                    Ordering::Equal
                } else {
                    left.item.due.cmp(&right.item.due)
                }
            })
    });
    entries
}

pub(crate) fn use_todos(app: App) -> (RwSignal<Vec<TodoEntry>>, Signal<bool>) {
    let entries = RwSignal::new(Vec::<TodoEntry>::new());
    let loaded = RwSignal::new(None);
    let disabled = Signal::derive(move || {
        app.busy.get()
            || app.refreshing.get()
            || !app.ready.get()
            || loaded.get() != Some(app.listing_revision.get())
    });
    Effect::new(move |_| {
        let revision = app.listing_revision.get();
        let ids = app.listing.with_untracked(|listing| {
            listing
                .notes
                .iter()
                .filter(|note| note.is_todo)
                .map(|note| note.id.clone())
                .collect::<Vec<_>>()
        });
        spawn_local(async move {
            let result = if ids.is_empty() {
                Ok(Vec::new())
            } else {
                invoke("load_todos", json!({ "ids": ids })).await
            };
            if app.listing_revision.get_untracked() != revision
                || loaded.try_get_untracked().is_none()
            {
                return;
            }
            match result {
                Ok(sources) => {
                    let refreshed = sorted_entries(sources);
                    let unchanged = entries.with_untracked(|current| {
                        current.len() == refreshed.len()
                            && current.iter().zip(&refreshed).all(|(left, right)| {
                                left.index == right.index
                                    && left.item == right.item
                                    && left.document.summary == right.document.summary
                                    && left.document.text == right.document.text
                            })
                    });
                    if !unchanged {
                        entries.set(refreshed);
                    }
                    loaded.set(Some(revision));
                }
                Err(error) => app.report(error),
            }
        });
    });
    (entries, disabled)
}

fn change(
    app: App,
    disabled: Signal<bool>,
    entry: TodoEntry,
    edit: TodoEdit,
    on_saved: impl FnOnce() + 'static,
) {
    if disabled.get_untracked() {
        return;
    }
    let id = entry.document.summary.id.clone();
    app.run(move || async move {
        if app.flush(vec![id.clone()]).await {
            let change: Option<TodoUndo> = invoke(
                "change_todo",
                json!({
                    "id": id, "expected": entry.document.text, "index": entry.index, "edit": edit,
                }),
            )
            .await?;
            if let Some(change) = change {
                if todo_active(app) {
                    app.todo_undo.update(|undo| undo.push(change));
                }
            }
            on_saved();
        }
        Ok(())
    });
}

fn todo_active(app: App) -> bool {
    !app.show_trash.get_untracked() && app.active.get_untracked().as_deref() == Some(TODO_TAB)
}

pub(crate) fn undo(app: App) -> bool {
    if !todo_active(app) || app.busy.get_untracked() || app.refreshing.get_untracked() {
        return false;
    }
    let Some(change) = app.todo_undo.with_untracked(|undo| undo.last().cloned()) else {
        return false;
    };
    app.run(move || async move {
        if app.flush(vec![change.id.clone()]).await {
            let result = invoke::<()>("undo_todo", json!({ "change": change })).await;
            if result
                .as_ref()
                .err()
                .is_none_or(|error| matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound))
            {
                app.todo_undo.update(|undo| {
                    undo.pop();
                });
            }
            result?;
        }
        Ok(())
    });
    true
}

pub(crate) fn todo_checkbox(app: App, disabled: Signal<bool>, entry: TodoEntry) -> impl IntoView {
    let done = entry.item.done;
    let label = if done {
        "Mark incomplete"
    } else {
        "Mark complete"
    };
    view! {
        <input type="checkbox" aria-label=format!("{label}: {}", entry.item.text)
            prop:checked=done disabled=move || disabled.get()
            on:change=move |event: web_sys::Event| {
                let checked = event_target_checked(&event);
                if let Some(input) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                    input.set_checked(done);
                }
                change(app, disabled, entry.clone(), TodoEdit::Done { done: checked }, || {});
            }/>
    }
}

#[component]
pub(crate) fn Todo(app: App) -> impl IntoView {
    let (entries, disabled) = use_todos(app);
    let text = RwSignal::new(String::new());
    let due = RwSignal::new(String::new());
    let editing = RwSignal::new(None::<TodoEntry>);
    let draft = RwSignal::new(String::new());
    let hide_completed = RwSignal::new(load(HIDE_COMPLETED_KEY).unwrap_or(false));
    let has_source = Memo::new(move |_| {
        app.listing
            .with(|listing| listing.notes.iter().any(|note| note.is_todo))
    });
    let multiple_sources = Memo::new(move |_| {
        app.listing
            .with(|listing| listing.notes.iter().filter(|note| note.is_todo).count() > 1)
    });
    let can_create = Memo::new(move |_| app.sync.can_prepare_todo());
    let should_prepare =
        Memo::new(move |_| app.ready.get() && can_create.get() && !has_source.get());
    Effect::new(move |_| {
        let still_present = entries.with(|entries| {
            editing.with_untracked(|editing| {
                editing
                    .as_ref()
                    .is_none_or(|entry| entries.iter().any(|current| entry.matches(current)))
            })
        });
        if !still_present {
            editing.set(None);
        }
    });
    Effect::new(move |_| {
        if should_prepare.get() {
            spawn_local(async move {
                while app.busy.get_untracked() && should_prepare.try_get_untracked() == Some(true) {
                    crate::bridge::delay(25).await;
                }
                if should_prepare.try_get_untracked() == Some(true) && todo_active(app) {
                    app.mutate::<()>("prepare_todo", json!({}), vec![]);
                }
            });
        }
    });

    view! {
        <section class="note-panel shortcut-panel" id="note-panel" role="tabpanel"
            aria-labelledby=format!("tab-{TODO_TAB}")>
            <form class="feature-actions" on:submit=move |event| {
                event.prevent_default();
                let input = text.get_untracked().trim().to_owned();
                if input.is_empty() { return; }
                let date = due.get_untracked();
                app.run(move || async move {
                    if app.flush_tabs().await {
                        let note_id = app.listing.with_untracked(|listing| {
                            listing.notes.iter()
                                .filter(|note| note.is_todo)
                                .min_by(|left, right| creation_order(left, right))
                                .map(|note| note.id.clone())
                        });
                        invoke::<()>("add_todo", json!({
                            "text": input, "due": date, "note_id": note_id,
                        })).await?;
                        let _ = text.try_set(String::new());
                        let _ = due.try_set(String::new());
                    }
                    Ok(())
                });
            }>
                <input class="new-todo" type="text" aria-label="New todo" placeholder="New todo"
                    prop:value=move || text.get() disabled=move || app.busy.get()
                    on:input=move |event| text.set(event_target_value(&event))/>
                <label>"Due date "
                    <input type="date" aria-label="New todo due date" prop:value=move || due.get()
                        disabled=move || app.busy.get()
                        on:input=move |event| due.set(event_target_value(&event))/>
                </label>
                <button type="submit" disabled=move || app.busy.get()
                    || text.with(|text| text.trim().is_empty())>"Add"</button>
                <label>
                    <input type="checkbox" prop:checked=move || hide_completed.get()
                        on:change=move |event| {
                            let hidden = event_target_checked(&event);
                            hide_completed.set(hidden);
                            if let Err(error) = store(HIDE_COMPLETED_KEY, &hidden) { app.report(error); }
                        }/>
                    "Hide Completed"
                </label>
            </form>
            <Show when=move || app.todo_undo.with(|undo| !undo.is_empty())>
                <div class="notice" role="status">
                    <span>"Todo deleted."</span>
                    <button type="button" aria-keyshortcuts="Control+Z"
                        disabled=move || app.busy.get() || app.refreshing.get()
                        on:click=move |_| { undo(app); }>"Undo"</button>
                    <button type="button" aria-label="Dismiss undo" disabled=move || app.busy.get()
                        on:click=move |_| app.todo_undo.update(Vec::clear)>"×"</button>
                </div>
            </Show>
            {move || {
                let hidden = hide_completed.get();
                let shown = entries.get().into_iter().filter(|entry| !hidden || !entry.item.done).collect::<Vec<_>>();
                if shown.is_empty() {
                    view! { <p class="empty">"No todos."</p> }.into_any()
                } else {
                    let today = day_key(&Date::new_0());
                    view! {
                        <ul class="todo-list">
                            {shown.into_iter().map(|entry| view! {
                                <TodoRow app=app disabled=disabled entry=entry today=today.clone()
                                    multiple_sources=multiple_sources editing=editing draft=draft/>
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }
            }}
        </section>
    }
}

#[component]
fn TodoRow(
    app: App,
    disabled: Signal<bool>,
    entry: TodoEntry,
    today: String,
    multiple_sources: Memo<bool>,
    editing: RwSignal<Option<TodoEntry>>,
    draft: RwSignal<String>,
) -> impl IntoView {
    let overdue = !entry.item.done && !entry.item.due.is_empty() && entry.item.due < today;
    let entry = StoredValue::new(entry);
    let is_editing = move || {
        editing.with(|editing| {
            editing
                .as_ref()
                .is_some_and(|selected| entry.with_value(|entry| selected.matches(entry)))
        })
    };
    let due = entry.with_value(|entry| entry.item.due.clone());
    let due_label = if overdue {
        "Overdue todo due date"
    } else {
        "Todo due date"
    };
    view! {
        <li class="todo-row" class:completed=entry.with_value(|entry| entry.item.done)>
            {todo_checkbox(app, disabled, entry.get_value())}
            <button type="button" class="todo-text" hidden=is_editing
                disabled=move || disabled.get() title="Edit todo text"
                on:click=move |_| {
                    draft.set(entry.with_value(|entry| entry.item.text.clone()));
                    editing.set(Some(entry.get_value()));
                }>{entry.with_value(|entry| entry.item.text.clone())}</button>
            <Show when=is_editing>
                <form class="feature-actions todo-editor" on:submit=move |event| {
                    event.prevent_default();
                    let text = draft.get_untracked().trim().to_owned();
                    if !text.is_empty() {
                        change(app, disabled, entry.get_value(), TodoEdit::Text { text }, move || { let _ = editing.try_set(None); });
                    }
                } on:keydown=move |event: web_sys::KeyboardEvent| {
                    if event.key() == "Escape" { editing.set(None); }
                }>
                    <input type="text" aria-label="Todo text" autofocus prop:value=move || draft.get()
                        on:input=move |event| draft.set(event_target_value(&event))/>
                    <button type="submit" disabled=move || disabled.get() || draft.with(|value| value.trim().is_empty())>"Save"</button>
                    <button type="button" on:click=move |_| editing.set(None)>"Cancel"</button>
                </form>
            </Show>
            <Show when=move || multiple_sources.get()>
                <small>{entry.with_value(|entry| entry.document.summary.title.clone())}</small>
            </Show>
            <input type="date" aria-label=due_label class:overdue=overdue prop:value=due
                disabled=move || disabled.get()
                on:change=move |event: web_sys::Event| {
                    let Some(input) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
                    let due = input.value();
                    entry.with_value(|entry| input.set_value(&entry.item.due));
                    change(app, disabled, entry.get_value(), TodoEdit::Due { due }, || {});
                }/>
            <button type="button" disabled=move || disabled.get() || entry.with_value(|entry| entry.item.due.is_empty())
                on:click=move |_| change(app, disabled, entry.get_value(), TodoEdit::Due { due: String::new() }, || {})>
                "Clear Date"
            </button>
            <button type="button" disabled=move || disabled.get()
                on:click=move |_| change(app, disabled, entry.get_value(), TodoEdit::Delete, || {})>"Delete"</button>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, NoteDocument, NoteSummary, TodoEntry, TodoItem};

    #[test]
    fn inline_edit_survives_document_changes_if_its_item_still_matches() {
        let entry = TodoEntry {
            document: Arc::new(NoteDocument {
                summary: NoteSummary {
                    id: "todo".into(),
                    ..NoteSummary::default()
                },
                text: "- [ ] Draft\n".into(),
            }),
            index: 0,
            item: TodoItem {
                text: "Draft".into(),
                done: false,
                due: String::new(),
            },
        };
        let mut refreshed = entry.clone();
        Arc::make_mut(&mut refreshed.document)
            .text
            .push_str("- [ ] New\n");
        assert!(entry.matches(&refreshed));

        refreshed.item.done = true;
        assert!(!entry.matches(&refreshed));
        refreshed.item.done = false;
        refreshed.index += 1;
        assert!(!entry.matches(&refreshed));
    }
}
