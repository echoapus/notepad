use std::collections::{BTreeMap, BTreeSet};

use js_sys::Date;
use leptos::html::Button;
use leptos::prelude::*;
use notepad_windows_api::{NoteSummary, NotebookInfo, SearchHit, TreeOrder};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::bridge::{delay, focus_note_title, invoke, load, purge_trashed_note, store};
use crate::kanban::new_board;
use crate::settings::SettingsButton;
use crate::state::{App, SidebarList, CALENDAR_TAB, TODO_TAB};

const LIST_MENU: &str = "note-list";
const MORE_KEY: &str = "notepad.sidebar.moreExpanded";
const NOTE_DRAG_TYPE: &str = "application/x-notepad-note";

pub(crate) fn new_note(app: App, notebook: String) {
    app.run(move || async move {
        let note: NoteSummary = invoke(
            "create_note",
            json!({ "title": "Untitled Note", "notebook": notebook }),
        )
        .await?;
        app.open_note(note.id.clone()).await?;
        focus_note_title(&note.id);
        Ok(())
    });
}

fn move_note(app: App, id: String, notebook: String) {
    app.mutate::<NoteSummary>(
        "move_note",
        json!({ "id": id, "notebook": notebook }),
        vec![id],
    );
}

#[component]
pub(crate) fn Sidebar(app: App) -> impl IntoView {
    let filter: RwSignal<String> = RwSignal::new(String::new());
    let searching = Memo::new(move |_| filter.with(|query| !query.trim().is_empty()));
    let search_hits: RwSignal<Vec<SearchHit>> = RwSignal::new(Vec::new());
    let searched: RwSignal<bool> = RwSignal::new(false);
    let search_revision: RwSignal<u64> = RwSignal::new(0);
    Effect::new(move |_| {
        let query = filter.get();
        app.listing.track();
        search_revision.update(|revision| *revision += 1);
        let revision = search_revision.get_untracked();
        searched.set(false);
        if query.trim().is_empty() || !app.ready.get() {
            search_hits.set(Vec::new());
            return;
        }
        spawn_local(async move {
            delay(200).await;
            if search_revision.get_untracked() != revision {
                return;
            }
            let result: Result<Vec<SearchHit>, _> =
                invoke("search_notes", json!({ "query": query, "limit": 200 })).await;
            if search_revision.get_untracked() == revision {
                match result {
                    Ok(hits) => search_hits.set(hits),
                    Err(error) => app.report(error),
                }
                searched.set(true);
            }
        });
    });
    let context: RwSignal<Option<String>> = RwSignal::new(None);
    let more: RwSignal<bool> = RwSignal::new(load(MORE_KEY).unwrap_or(false));
    let snippets = Memo::new(move |_| {
        search_hits.with(|hits| {
            hits.iter()
                .map(|hit| (hit.note.id.clone(), hit.snippet.clone()))
                .collect::<BTreeMap<_, _>>()
        })
    });
    let visible_ids = Memo::new(move |_| {
        let selection = app.sidebar_list.get();
        app.listing.with(|listing| {
            if searching.get() {
                let ids = listing
                    .notes
                    .iter()
                    .map(|note| note.id.as_str())
                    .collect::<BTreeSet<_>>();
                return search_hits.with(|hits| {
                    hits.iter()
                        .filter(|hit| ids.contains(hit.note.id.as_str()))
                        .map(|hit| hit.note.id.clone())
                        .collect::<Vec<_>>()
                });
            }

            // The vault listing already applies the chosen order with pinned notes first.
            listing
                .notes
                .iter()
                .filter(|note| match &selection {
                    SidebarList::AllNotes => true,
                    SidebarList::Notebook(id) => &note.notebook == id,
                    SidebarList::Unfiled => note.notebook.is_empty(),
                    SidebarList::Kanban => note.is_kanban,
                })
                .map(|note| note.id.clone())
                .collect()
        })
    });

    view! {
        <aside id="sidebar" class="sidebar" aria-label="Notes">
            <header class="sidebar-header">
                <ListSwitcher app=app filter=filter context=context/>
                <button class="new-note" type="button" aria-label="New Note"
                    title="New Note (Ctrl+N)" aria-keyshortcuts="Control+N"
                    disabled=move || !app.ready.get() || app.busy.get()
                    on:click=move |_| {
                        context.set(None);
                        new_note(app, app.selected_notebook());
                    }>
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="none"
                        stroke="currentColor" stroke-width="1.6" stroke-linecap="round"
                        stroke-linejoin="round" aria-hidden="true">
                        <path d="M13 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-7"/>
                        <path d="m10 14 1-4 8-8 3 3-8 8-4 1Z"/>
                    </svg>
                </button>
            </header>
            <input id="sidebar-search" type="search" aria-label="Search notes" placeholder="Search"
                disabled=move || !app.ready.get()
                prop:value=move || filter.get()
                on:input=move |event| filter.set(event_target_value(&event))/>
            <div class="sidebar-quick-actions" role="group" aria-label="Shortcuts">
                {[
                    (TODO_TAB, "Todo", "m3 5 2 2 4-4 M12 6h9 M3 12l2 2 4-4 M12 13h9 M3 19l2 2 4-4 M12 20h9"),
                    (CALENDAR_TAB, "Calendar", "M5 4h14a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z M7 2v4 M17 2v4 M3 9h18"),
                ].into_iter().map(|(id, title, icon)| view! {
                    <button type="button" aria-label=title title=title
                        aria-pressed=move || (!app.show_trash.get() && app.active.with(|active| active.as_deref() == Some(id))).to_string()
                        disabled=move || !app.ready.get() || app.busy.get()
                        on:click=move |_| {
                            context.set(None);
                            app.open_shortcut(id);
                        }>
                        <svg width="18" height="18" viewBox="0 0 24 24" fill="none"
                            stroke="currentColor" stroke-width="1.6" stroke-linecap="round"
                            stroke-linejoin="round" aria-hidden="true">
                            <path d=icon/>
                        </svg>
                        <span>{title}</span>
                    </button>
                }).collect_view()}
                <button type="button" aria-label="Kanban" title="Kanban"
                    aria-pressed=move || (app.sidebar_list.get() == SidebarList::Kanban && !app.show_trash.get()).to_string()
                    on:click=move |_| {
                        context.set(None);
                        select_list(app, filter, SidebarList::Kanban);
                    }>
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="none"
                        stroke="currentColor" stroke-width="1.6" stroke-linecap="round"
                        stroke-linejoin="round" aria-hidden="true">
                        <rect x="3" y="4" width="18" height="16" rx="2"/>
                        <path d="M9 4v16 M15 4v16"/>
                    </svg>
                    <span>"Kanban"</span>
                </button>
            </div>
            <nav class="note-list" aria-label="Vault notes">
                <For each=move || visible_ids.get() key=String::clone
                    children=move |id| view! {
                        <NoteRow app=app id=id context=context snippets=snippets searching=searching/>
                    }/>
                <Show when=move || app.ready.get() && visible_ids.with(Vec::is_empty)
                    && (!searching.get() || searched.get())>
                    <p class="empty">{move || {
                        if searching.get() {
                            "No matching notes."
                        } else if app.sidebar_list.get() == SidebarList::Kanban {
                            "No kanban boards."
                        } else {
                            "No notes."
                        }
                    }}</p>
                </Show>
            </nav>
            <div class="sidebar-more">
                <button type="button" aria-expanded=move || more.get().to_string()
                    aria-controls="sidebar-shortcuts"
                    on:click=move |_| {
                        context.set(None);
                        let expanded = !more.get_untracked();
                        more.set(expanded);
                        if let Err(error) = store(MORE_KEY, &expanded) {
                            app.report(error);
                        }
                    }>
                    <span aria-hidden="true">{move || if more.get() { "⌄" } else { "›" }}</span>
                    "More"
                </button>
                <nav id="sidebar-shortcuts" class="sidebar-shortcuts" aria-label="More"
                    hidden=move || !more.get()>
                    <button type="button" aria-pressed=move || app.show_trash.get().to_string()
                        on:click=move |_| {
                            context.set(None);
                            app.todo_undo.update(Vec::clear);
                            app.show_trash.set(true);
                            app.refresh();
                        }>"Trash"</button>
                    <SettingsButton app=app/>
                    <button type="button" aria-label="Show Notes Folder"
                        disabled=move || !app.ready.get()
                        on:click=move |_| {
                            spawn_local(async move {
                                if let Err(error) = invoke::<()>("show_notes_folder", json!({})).await {
                                    app.report(error);
                                }
                            });
                        }>"Show Notes Folder"</button>
                    <button type="button" title="Sync Now (Ctrl+Shift+S)" aria-keyshortcuts="Control+Shift+S"
                        disabled=move || !app.ready.get() || app.busy.get() || !app.sync.enabled()
                        on:click=move |_| app.sync.request(app)>"Sync Now"</button>
                </nav>
            </div>
        </aside>
    }
}

fn select_list(app: App, filter: RwSignal<String>, selection: SidebarList) {
    app.sidebar_list.set(selection);
    filter.set(String::new());
    app.show_trash.set(false);
}

fn close_menu(context: RwSignal<Option<String>>, trigger: NodeRef<Button>) {
    context.set(None);
    if let Some(button) = trigger.get_untracked() {
        let _ = button.focus();
    }
}

pub(crate) fn focus_left(event: &web_sys::FocusEvent) -> bool {
    let next = event
        .related_target()
        .and_then(|target| target.dyn_into::<web_sys::Node>().ok());
    event
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|element| !element.contains(next.as_ref()))
}

#[component]
fn ListSwitcher(
    app: App,
    filter: RwSignal<String>,
    context: RwSignal<Option<String>>,
) -> impl IntoView {
    let trigger = NodeRef::<Button>::new();
    let open = move || context.with(|value| value.as_deref() == Some(LIST_MENU));
    let close = move || close_menu(context, trigger);
    let title = Memo::new(move |_| {
        app.sidebar_list.with(|selection| match selection {
            SidebarList::AllNotes => "All Notes".into(),
            SidebarList::Notebook(id) => app.listing.with(|listing| {
                listing
                    .notebooks
                    .iter()
                    .find(|book| &book.id == id)
                    .map_or_else(|| "All Notes".into(), |book| book.title.clone())
            }),
            SidebarList::Unfiled => "Unfiled".into(),
            SidebarList::Kanban => "Kanban".into(),
        })
    });

    view! {
        <div class="list-switcher"
            on:focusout=move |event| {
                if open() && focus_left(&event) {
                    context.set(None);
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && open() {
                    event.prevent_default();
                    event.stop_propagation();
                    close();
                }
            }>
            <button class="list-trigger" type="button" node_ref=trigger
                aria-label=move || format!("Note List: {}", title.get())
                aria-controls="sidebar-list-menu" aria-expanded=move || open().to_string()
                on:click=move |_| {
                    if open() {
                        close();
                    } else {
                        context.set(Some(LIST_MENU.into()));
                    }
                }
                on:dragover=move |event| {
                    if allow_note_drop(app, &event) && !open() {
                        context.set(Some(LIST_MENU.into()));
                    }
                }>
                <span>{move || title.get()}</span><span aria-hidden="true">"⌄"</span>
            </button>
            <div id="sidebar-list-menu" class="context list-menu" role="group" aria-label="Note list options"
                hidden=move || !open()>
                <ListChoice app=app filter=filter trigger=trigger context=context
                    selection=SidebarList::AllNotes title="All Notes".to_owned()/>
                <For each=move || app.listing.with(|listing| {
                        listing.notebooks.iter().map(|book| (book.id.clone(), book.title.clone())).collect::<Vec<_>>()
                    })
                    key=|(id, title)| (id.clone(), title.clone())
                    children=move |(id, title)| view! {
                        <ListChoice app=app filter=filter trigger=trigger context=context
                            selection=SidebarList::Notebook(id) title=title/>
                    }/>
                <ListChoice app=app filter=filter trigger=trigger context=context
                    selection=SidebarList::Unfiled title="Unfiled".to_owned()/>
                <hr/>
                <button type="button" disabled=move || !app.ready.get() || app.busy.get()
                    on:click=move |_| {
                        close();
                        app.ask("New notebook name", "", "Create Notebook", move |title| {
                            app.mutate::<NotebookInfo>("create_notebook", json!({ "title": title }), vec![]);
                        });
                    }>"New Notebook…"</button>
                <Show when=move || app.sidebar_list.with(|selection| matches!(selection, SidebarList::Notebook(_)))>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| {
                            let id = app.selected_notebook();
                            close();
                            app.ask("Notebook name", &title.get_untracked(), "Rename", move |title| {
                                app.mutate::<NotebookInfo>("rename_notebook", json!({ "id": id, "title": title }), vec![]);
                            });
                        }>"Rename Notebook…"</button>
                    <select aria-label="Merge notebook into"
                        disabled=move || app.busy.get() || app.listing.with(|listing| listing.notebooks.len() < 2)
                        on:change=move |event: web_sys::Event| {
                            let into = event_target_value(&event);
                            if let Some(select) = event.target()
                                .and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok())
                            {
                                select.set_value("");
                            }
                            if !into.is_empty() {
                                let from = app.selected_notebook();
                                let target = app.listing.with_untracked(|listing| listing.notebooks.iter()
                                    .find(|book| book.id == into).map(|book| book.title.clone()).unwrap_or_default());
                                let message = format!("All notes in “{}” move to “{target}”.", title.get_untracked());
                                close();
                                app.confirm("Merge notebooks?", message, "Merge", move || {
                                    app.mutate::<NotebookInfo>(
                                        "merge_notebook",
                                        json!({ "from": from, "into": into }),
                                        notebook_notes(app, &from),
                                    );
                                });
                            }
                        }>
                        <option value="" disabled selected>"Merge Into…"</option>
                        {move || {
                            app.sidebar_list.track();
                            notebook_options(app, &app.selected_notebook())
                        }}
                    </select>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| {
                            let id = app.selected_notebook();
                            let notes = notebook_notes(app, &id);
                            let message = format!("Delete “{}” and move {} notes to Trash?", title.get_untracked(), notes.len());
                            close();
                            app.confirm("Delete notebook?", message, "Delete Notebook", move || {
                                app.mutate::<()>("delete_notebook", json!({ "id": id, "notes": notes }), notes.clone());
                            });
                        }>"Delete Notebook…"</button>
                </Show>
                <hr/>
                <div class="list-sort" role="group" aria-label="Sort notes">
                    {[
                        (TreeOrder::Title, "Title"),
                        (TreeOrder::Created, "Created"),
                        (TreeOrder::Modified, "Modified"),
                    ].into_iter().map(|(order, label)| view! {
                        <button type="button" aria-pressed=move || (app.order.get() == order).to_string()
                            on:click=move |_| {
                                close();
                                app.set_order(order);
                            }>{label}</button>
                    }).collect_view()}
                </div>
                <hr/>
                <button type="button" title="New Kanban Board (Ctrl+Shift+N)" aria-keyshortcuts="Control+Shift+N"
                    disabled=move || !app.ready.get() || app.busy.get()
                    on:click=move |_| {
                        close();
                        new_board(app, app.selected_notebook());
                    }>"New Kanban Board"</button>
            </div>
        </div>
    }
}

#[component]
fn ListChoice(
    app: App,
    filter: RwSignal<String>,
    trigger: NodeRef<Button>,
    context: RwSignal<Option<String>>,
    selection: SidebarList,
    title: String,
) -> impl IntoView {
    let destination = match &selection {
        SidebarList::Notebook(id) => Some(id.clone()),
        SidebarList::Unfiled => Some(String::new()),
        _ => None,
    };
    let drop_target = destination.is_some();
    let choice = StoredValue::new(selection);
    let current = move || {
        app.sidebar_list
            .with(|value| choice.with_value(|choice| value == choice))
    };

    view! {
        <button type="button" class="list-choice" aria-pressed=move || current().to_string()
            on:click=move |_| {
                close_menu(context, trigger);
                select_list(app, filter, choice.get_value());
            }
            on:dragover=move |event| {
                if drop_target {
                    allow_note_drop(app, &event);
                }
            }
            on:drop=move |event: web_sys::DragEvent| {
                let Some(destination) = destination.as_ref().filter(|_| allow_note_drop(app, &event)) else { return };
                let Some(note) = event.data_transfer()
                    .and_then(|data| data.get_data(NOTE_DRAG_TYPE).ok())
                    .filter(|note| !note.is_empty())
                else { return };
                context.set(None);
                move_note(app, note, destination.clone());
            }>
            <span aria-hidden="true">{move || if current() { "✓" } else { "" }}</span>
            <span>{title}</span>
        </button>
    }
}

fn allow_note_drop(app: App, event: &web_sys::DragEvent) -> bool {
    if app.busy.get_untracked() {
        return false;
    }
    let Some(data) = event
        .data_transfer()
        .filter(|data| data.types().includes(&NOTE_DRAG_TYPE.into(), 0))
    else {
        return false;
    };
    event.prevent_default();
    data.set_drop_effect("move");
    true
}

fn notebook_notes(app: App, notebook: &str) -> Vec<String> {
    app.listing.with_untracked(|listing| {
        listing
            .notes
            .iter()
            .filter(|note| note.notebook == notebook)
            .map(|note| note.id.clone())
            .collect()
    })
}

fn notebook_options(app: App, exclude: &str) -> impl IntoView {
    app.listing.with(|listing| {
        listing
            .notebooks
            .iter()
            .filter(|book| book.id != exclude)
            .map(|book| view! { <option value=book.id.clone()>{book.title.clone()}</option> })
            .collect_view()
    })
}

type LocalDay = (u32, u32, u32);

fn date_label(modified: LocalDay, today: LocalDay, yesterday: LocalDay) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    if modified == today {
        "Today".into()
    } else if modified == yesterday {
        "Yesterday".into()
    } else {
        let (year, month, day) = modified;
        let month = MONTHS[month as usize];
        if year == today.0 {
            format!("{month} {day}")
        } else {
            format!("{month} {day}, {year}")
        }
    }
}

fn modified_date_label(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let modified = Date::new(&(unix as f64 * 1000.0).into());
    if !modified.get_time().is_finite() {
        return String::new();
    }
    let local_day = |date: &Date| (date.get_full_year(), date.get_month(), date.get_date());
    let now = Date::new_0();
    let today = local_day(&now);
    // Change the local calendar date so daylight-saving transitions do not shift the day.
    now.set_date(today.2 - 1);
    date_label(local_day(&modified), today, local_day(&now))
}

#[component]
fn NoteRow(
    app: App,
    id: String,
    context: RwSignal<Option<String>>,
    snippets: Memo<BTreeMap<String, String>>,
    searching: Memo<bool>,
) -> impl IntoView {
    let id = StoredValue::new(id);
    let trigger = NodeRef::<Button>::new();
    let menu_open = move || context.with(|value| id.with_value(|id| value.as_ref() == Some(id)));
    let close = move || close_menu(context, trigger);
    let note = Memo::new(move |_| {
        app.listing.with(|listing| {
            id.with_value(|id| listing.notes.iter().find(|note| &note.id == id).cloned())
                .unwrap_or_default()
        })
    });
    let title = move || {
        note.with(|note| {
            if note.title.is_empty() {
                "Untitled Note".to_owned()
            } else {
                note.title.clone()
            }
        })
    };
    let selected = move || {
        !app.show_trash.get()
            && app
                .active
                .with(|value| id.with_value(|id| value.as_ref() == Some(id)))
    };
    let detail = Memo::new(move |_| {
        note.with(|note| {
            let snippet = if searching.get() {
                snippets.with(|snippets| {
                    snippets
                        .get(&note.id)
                        .filter(|text| !text.is_empty())
                        .cloned()
                })
            } else {
                None
            };
            let excerpt = if note.excerpt.is_empty() && note.is_kanban {
                "Kanban"
            } else {
                &note.excerpt
            };
            let excerpt = snippet.as_deref().unwrap_or(excerpt);
            let date = modified_date_label(note.modified_unix);
            if excerpt.is_empty() {
                date
            } else if date.is_empty() {
                excerpt.to_owned()
            } else {
                format!("{date}  {excerpt}")
            }
        })
    });
    let notebook_name = move || {
        note.with(|note| {
            app.listing.with(|listing| {
                listing
                    .notebooks
                    .iter()
                    .find(|book| book.id == note.notebook)
                    .map_or_else(|| "Unfiled".to_owned(), |book| book.title.clone())
            })
        })
    };

    view! {
        <div on:focusout=move |event| {
                if menu_open() && focus_left(&event) {
                    context.set(None);
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && menu_open() {
                    event.prevent_default();
                    event.stop_propagation();
                    close();
                }
            }>
            <div class="sidebar-row note-row" class:selected=selected draggable="true"
                on:dragstart=move |event: web_sys::DragEvent| {
                    if let Some(data) = event.data_transfer() {
                        id.with_value(|id| {
                            let _ = data.set_data(NOTE_DRAG_TYPE, id);
                        });
                        data.set_effect_allowed("move");
                    }
                }
                on:dragend=move |_| {
                    if context.with_untracked(|value| value.as_deref() == Some(LIST_MENU)) {
                        context.set(None);
                    }
                }
                on:contextmenu=move |event: web_sys::MouseEvent| {
                    event.prevent_default();
                    if let Some(button) = trigger.get_untracked() {
                        let _ = button.focus();
                    }
                    context.set(Some(id.get_value()));
                }>
                <button class="row-title" type="button" title=title
                    aria-current=move || selected().to_string()
                    aria-description=move || searching.get().then(notebook_name)
                    on:click=move |_| {
                        context.set(None);
                        app.open(id.get_value());
                    }>
                    <span class="note-heading">
                        <span>{title}</span>
                        <Show when=move || note.with(|note| note.is_pinned)>
                            <svg class="note-pin" width="12" height="12" viewBox="0 0 16 16"
                                fill="currentColor" role="img" aria-label="Pinned">
                                <path d="M10.5 1 15 5.5l-2.3.5-2 2-.2 3.5-2-2-4 4H3v-1.5l4-4-2-2 3.5-.2 2-2z"/>
                            </svg>
                        </Show>
                    </span>
                    <span class="note-detail">{move || detail.get()}</span>
                </button>
                <button class="menu-button" type="button" node_ref=trigger
                    aria-label=move || format!("Actions for {}", title())
                    aria-expanded=move || menu_open().to_string()
                    on:click=move |_| {
                        if menu_open() {
                            close();
                        } else {
                            context.set(Some(id.get_value()));
                        }
                    }>"⋯"</button>
            </div>
            <div class="context note-context" hidden=move || !menu_open()>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| {
                        let id = id.get_value();
                        close();
                        let current_title = note.with_untracked(|note| note.title.clone());
                        app.ask("Note title", &current_title, "Rename", move |title| {
                            app.mutate::<NoteSummary>("rename_note", json!({ "id": id, "title": title }), vec![id.clone()]);
                        });
                    }>"Rename Note"</button>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| {
                        let id = id.get_value();
                        close();
                        app.mutate::<NoteSummary>(
                            "set_note_pinned",
                            json!({ "id": id, "pinned": !note.with_untracked(|note| note.is_pinned) }),
                            vec![id.clone()],
                        );
                    }>{move || if note.with(|note| note.is_pinned) { "Unpin Note" } else { "Pin Note" }}</button>
                <select aria-label="Move note to notebook" disabled=move || app.busy.get()
                    on:change=move |event: web_sys::Event| {
                        let destination = event_target_value(&event);
                        if let Some(select) = event.target()
                            .and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok())
                        {
                            select.set_value("");
                        }
                        if !destination.is_empty() {
                            close();
                            let destination = if destination == "unfiled" { String::new() } else { destination };
                            move_note(app, id.get_value(), destination);
                        }
                    }>
                    <option value="" disabled selected>"Move to…"</option>
                    <Show when=move || note.with(|note| !note.notebook.is_empty())>
                        <option value="unfiled">"Unfiled"</option>
                    </Show>
                    {move || notebook_options(app, &note.with(|note| note.notebook.clone()))}
                </select>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| {
                        let id = id.get_value();
                        let message = format!("Move “{}” to Trash?", title());
                        close();
                        app.confirm("Move to Trash?", message, "Move to Trash", move || {
                            app.mutate::<()>("delete_note", json!({ "id": id }), vec![id.clone()]);
                        });
                    }>"Move to Trash"</button>
            </div>
        </div>
    }
}

#[component]
pub(crate) fn Trash(app: App) -> impl IntoView {
    view! {
        <section class="trash" aria-labelledby="trash-title">
            <header>
                <h1 id="trash-title">"Trash"</h1>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| app.confirm(
                        "Empty Trash?",
                        "Permanently delete all items in Trash? This can't be undone.",
                        "Empty Trash",
                        move || app.mutate::<u32>("empty_trash", json!({}), vec![]),
                    )>"Empty Trash"</button>
            </header>
            <Show when=move || app.trash.with(Vec::is_empty)>
                <p>"Trash is empty."</p>
            </Show>
            <ul>
                <For each=move || app.trash.get() key=|item| (item.id.clone(), item.deleted_unix, item.title.clone())
                    children=move |item| {
                        let id = item.id;
                        let purge_id = id.clone();
                        let deleted = js_sys::Date::new(&((item.deleted_unix as f64 * 1000.0).into()));
                        view! {
                            <li>
                                <div><strong>{item.title}</strong><small>{String::from(deleted.to_locale_date_string("en", &js_sys::Object::new().into()))}</small></div>
                                <div class="trash-actions">
                                    <button type="button" disabled=move || app.busy.get()
                                        on:click=move |_| {
                                            app.mutate::<NoteSummary>(
                                                "restore_note",
                                                json!({ "id": id }),
                                                vec![],
                                            );
                                        }>
                                        "Restore"
                                    </button>
                                    <button type="button" disabled=move || app.busy.get()
                                        on:click=move |_| {
                                            let id = purge_id.clone();
                                            app.confirm(
                                                "Delete permanently?",
                                                "This note will be deleted permanently. This can't be undone.",
                                                "Delete Permanently",
                                                move || {
                                                    let id = id.clone();
                                                    app.run(move || purge_trashed_note(id));
                                                },
                                            );
                                        }>
                                        "Delete permanently"
                                    </button>
                                </div>
                            </li>
                        }
                    }/>
            </ul>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::date_label;

    #[test]
    fn labels_local_dates_across_year_boundary() {
        let today = (2026, 0, 1);
        let yesterday = (2025, 11, 31);
        assert_eq!(date_label(today, today, yesterday), "Today");
        assert_eq!(date_label(yesterday, today, yesterday), "Yesterday");
        assert_eq!(date_label((2025, 11, 30), today, yesterday), "Dec 30, 2025");
        assert_eq!(date_label((2026, 0, 3), today, yesterday), "Jan 3");
    }
}
