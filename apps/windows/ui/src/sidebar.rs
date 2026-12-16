use leptos::prelude::*;
use notepad_windows_api::{NoteSummary, NotebookInfo, SearchHit, TreeOrder};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::bridge::{delay, focus_editor, invoke, purge_trashed_note};
use crate::kanban::new_board;
use crate::state::{App, CALENDAR_TAB, TODO_TAB};

pub(crate) fn new_note(app: App, notebook: String) {
    app.run(move || async move {
        let note: NoteSummary = invoke(
            "create_note",
            json!({ "title": "Untitled Note", "notebook": notebook }),
        )
        .await?;
        app.open_note(note.id).await?;
        focus_editor();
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

#[derive(Clone, Copy, Eq, PartialEq)]
enum FlatList {
    AllNotes,
    Kanban,
}

#[component]
pub(crate) fn Sidebar(app: App) -> impl IntoView {
    let filter = RwSignal::new(String::new());
    let searching = Memo::new(move |_| filter.with(|query| !query.trim().is_empty()));
    let search_hits = RwSignal::new(Vec::<SearchHit>::new());
    let searched = RwSignal::new(false);
    let search_revision = RwSignal::new(0_u64);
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
    let context = RwSignal::new(None::<String>);
    let notebook_ids = Memo::new(move |_| {
        app.listing.with(|listing| {
            std::iter::once(String::new())
                .chain(listing.notebooks.iter().map(|book| book.id.clone()))
                .collect::<Vec<_>>()
        })
    });
    let flat = RwSignal::new(None::<FlatList>);
    let flat_ids = Memo::new(move |_| {
        let mode = flat.get();
        app.listing.with(|listing| {
            let mut notes = listing
                .notes
                .iter()
                .filter(|note| mode != Some(FlatList::Kanban) || note.is_kanban)
                .collect::<Vec<_>>();
            notes.sort_by(|left, right| {
                right
                    .is_pinned
                    .cmp(&left.is_pinned)
                    .then_with(|| right.modified_unix.cmp(&left.modified_unix))
                    .then_with(|| left.title.cmp(&right.title))
                    .then_with(|| left.id.cmp(&right.id))
            });
            notes
                .into_iter()
                .map(|note| note.id.clone())
                .collect::<Vec<_>>()
        })
    });

    view! {
        <aside id="sidebar" class="sidebar" aria-label="Notebooks"
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" {
                    context.set(None);
                }
            }>
            <nav class="sidebar-shortcuts" aria-label="Shortcuts">
                {[(FlatList::AllNotes, "All Notes"), (FlatList::Kanban, "Kanban")].into_iter()
                    .map(|(mode, title)| view! {
                        <button type="button" aria-pressed=move || (flat.get() == Some(mode)).to_string()
                            on:click=move |_| {
                                context.set(None);
                                flat.update(|value| *value = (*value != Some(mode)).then_some(mode));
                                app.show_trash.set(false);
                            }>{title}</button>
                    }).collect_view()}
                {[(TODO_TAB, "Todo"), (CALENDAR_TAB, "Calendar")].into_iter()
                    .map(|(id, title)| view! {
                        <button type="button"
                            aria-pressed=move || (!app.show_trash.get() && app.active.with(|active| active.as_deref() == Some(id))).to_string()
                            disabled=move || !app.ready.get() || app.busy.get()
                            on:click=move |_| {
                                context.set(None);
                                app.open_shortcut(id);
                            }>{title}</button>
                    }).collect_view()}
            </nav>
            <header class="sidebar-header">
                <button type="button" title="Ctrl+N" aria-keyshortcuts="Control+N"
                    disabled=move || app.busy.get() || !app.ready.get()
                    on:click=move |_| new_note(app, app.selected_notebook())>"New Note"</button>
                <button type="button" disabled=move || app.busy.get() || !app.ready.get()
                    on:click=move |_| app.ask("New notebook name", "", "Create Notebook", move |title| {
                        app.mutate::<NotebookInfo>("create_notebook", json!({ "title": title }), vec![]);
                    })>"New Notebook"</button>
                <button class="sidebar-new-board" type="button" title="Ctrl+Shift+N" aria-keyshortcuts="Control+Shift+N"
                    disabled=move || app.busy.get() || !app.ready.get()
                    on:click=move |_| new_board(app, app.selected_notebook())>"New Kanban Board"</button>
                <input id="sidebar-search" type="search" aria-label="Search notes" placeholder="Search notes…"
                    disabled=move || !app.ready.get()
                    on:input=move |event| filter.set(event_target_value(&event))/>
                <select aria-label="Sort notes" disabled=move || flat.with(Option::is_some) prop:value=move || match app.order.get() {
                    TreeOrder::Title => "title", TreeOrder::Created => "created", TreeOrder::Modified => "modified"
                }
                    on:change=move |event| app.set_order(match event_target_value(&event).as_str() {
                        "created" => TreeOrder::Created, "modified" => TreeOrder::Modified, _ => TreeOrder::Title,
                    })>
                    <option value="title">"Title"</option>
                    <option value="created">"Created"</option>
                    <option value="modified">"Modified"</option>
                </select>
            </header>
            <nav class="notebook-list" aria-label="Vault notes">
                <Show when=move || searching.get()>
                    <div class="search-results">
                        <For each=move || search_hits.get() key=|hit| (hit.note.id.clone(), hit.note.notebook.clone(), hit.snippet.clone())
                            children=move |hit| {
                                let book_id = hit.note.notebook;
                                let notebook = move || app.listing.with(|listing| listing.notebooks.iter()
                                    .find(|book| book.id == book_id)
                                    .map_or_else(|| "Unfiled".to_owned(), |book| book.title.clone()));
                                view! {
                                    <NoteRow app=app id=hit.note.id context=context/>
                                    <p class="search-detail"><small>{notebook}</small><span>{hit.snippet}</span></p>
                                }
                            }/>
                        <Show when=move || searched.get() && search_hits.with(Vec::is_empty)>
                            <p class="empty">"No matching notes."</p>
                        </Show>
                    </div>
                </Show>
                <div hidden=move || flat.with(Option::is_some) || searching.get()>
                    <For each=move || notebook_ids.get() key=String::clone
                        children=move |id| view! { <Notebook app=app id=id context=context/> }/>
                </div>
                <Show when=move || flat.with(Option::is_some) && !searching.get()>
                    <div class="flat-notes">
                        <For each=move || flat_ids.get() key=String::clone
                            children=move |id| view! { <NoteRow app=app id=id context=context/> }/>
                        <Show when=move || flat_ids.with(Vec::is_empty)>
                            <p class="empty">{move || if flat.get() == Some(FlatList::Kanban) {
                                "No kanban boards."
                            } else {
                                "No notes."
                            }}</p>
                        </Show>
                    </div>
                </Show>
            </nav>
            <button class="trash-button" type="button"
                class:selected=move || app.show_trash.get()
                on:click=move |_| {
                    context.set(None);
                    flat.set(None);
                    app.todo_undo.update(Vec::clear);
                    app.show_trash.set(true);
                    app.refresh();
                }>"Trash"</button>
        </aside>
    }
}

#[component]
fn Notebook(app: App, id: String, context: RwSignal<Option<String>>) -> impl IntoView {
    let title_id = id.clone();
    let notes_id = id.clone();
    let drop_id = id.clone();
    let new_id = id.clone();
    let board_id = id.clone();
    let rename_id = id.clone();
    let delete_id = id.clone();
    let merge_id = id.clone();
    let menu_id = format!("book-{id}");
    let unfiled = id.is_empty();
    let expanded = RwSignal::new(true);
    let title = Memo::new(move |_| {
        app.listing.with(|listing| {
            listing
                .notebooks
                .iter()
                .find(|book| book.id == title_id)
                .map_or_else(|| "Unfiled".into(), |book| book.title.clone())
        })
    });
    let ids = Memo::new(move |_| {
        app.listing.with(|listing| {
            listing
                .notes
                .iter()
                .filter(|note| note.notebook == notes_id)
                .map(|note| note.id.clone())
                .collect::<Vec<_>>()
        })
    });
    let menu = menu_id.clone();
    let menu_open = move || context.with(|value| value.as_ref() == Some(&menu));
    let context_id = menu_id.clone();
    view! {
        <section class="notebook">
            <div class="sidebar-row notebook-header"
                on:contextmenu=move |event: web_sys::MouseEvent| {
                    event.prevent_default();
                    context.set(Some(context_id.clone()));
                }
                on:dragover=move |event: web_sys::DragEvent| {
                    if let Some(data) = event.data_transfer() {
                        if data.types().includes(&"application/x-notepad-note".into(), 0) {
                            event.prevent_default();
                            data.set_drop_effect("move");
                        }
                    }
                }
                on:drop=move |event: web_sys::DragEvent| {
                    event.prevent_default();
                    if let Some(data) = event.data_transfer() {
                        if let Ok(note) = data.get_data("application/x-notepad-note") {
                            if !note.is_empty() {
                                move_note(app, note, drop_id.clone());
                            }
                        }
                    }
                }>
                <button class="row-title" type="button"
                    aria-expanded=move || expanded.get().to_string()
                    on:click=move |_| expanded.update(|open| *open = !*open)>
                    <span aria-hidden="true">{move || if expanded.get() { "▾" } else { "▸" }}</span>
                    {move || title.get()}
                </button>
                <button class="menu-button" type="button" aria-label=move || format!("Actions for {}", title.get())
                    aria-expanded={let open = menu_open.clone(); move || open().to_string()}
                    on:click=move |_| context.update(|current| {
                        *current = (current.as_ref() != Some(&menu_id)).then(|| menu_id.clone());
                    })>"⋯"</button>
            </div>
            <div class="context" hidden=move || !menu_open()>
                    <button disabled=move || app.busy.get()
                        on:click={let id = new_id.clone(); move |_| {
                            context.set(None);
                            new_note(app, id.clone());
                        }}>"New Note Here"</button>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| {
                            context.set(None);
                            new_board(app, board_id.clone());
                        }>"New Kanban Board"</button>
                    <div class="context-actions" hidden=unfiled>
                        <button disabled=move || app.busy.get()
                            on:click={let id = rename_id.clone(); move |_| {
                                let id = id.clone();
                                app.ask("Notebook name", &title.get_untracked(), "Rename", move |title| {
                                    context.set(None);
                                    app.mutate::<NotebookInfo>("rename_notebook", json!({ "id": id, "title": title }), vec![]);
                                });
                            }}>"Rename Notebook"</button>
                        <select aria-label="Merge notebook into"
                            disabled=move || app.busy.get()
                            on:change=move |event: web_sys::Event| {
                                let into = event_target_value(&event);
                                if !into.is_empty() {
                                    let from = merge_id.clone();
                                    let target = app.listing.with_untracked(|listing| listing.notebooks.iter()
                                        .find(|book| book.id == into).map(|book| book.title.clone()).unwrap_or_default());
                                    let message = format!("All notes in “{}” move to “{target}”.", title.get_untracked());
                                    app.confirm("Merge notebooks?", message, "Merge", move || {
                                        context.set(None);
                                        app.mutate::<NotebookInfo>(
                                            "merge_notebook",
                                            json!({ "from": from, "into": into }),
                                            notebook_notes(app, &from),
                                        );
                                    });
                                }
                                if let Some(select) = event.target()
                                    .and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok())
                                {
                                    select.set_value("");
                                }
                            }>
                            <option value="">"Merge into…"</option>
                            {move || notebook_options(app, &id)}
                        </select>
                        <button disabled=move || app.busy.get()
                            on:click={let id = delete_id.clone(); move |_| {
                                let notes = notebook_notes(app, &id);
                                let id = id.clone();
                                let message = format!("Delete “{}” and move {} notes to Trash?", title.get_untracked(), notes.len());
                                app.confirm("Delete notebook?", message, "Delete Notebook", move || {
                                    context.set(None);
                                    app.mutate::<()>("delete_notebook", json!({ "id": id, "notes": notes }), notes.clone());
                                });
                            }}>"Delete Notebook"</button>
                    </div>
            </div>
            <Show when=move || expanded.get()>
                <For each=move || ids.get() key=String::clone
                    children=move |id| view! { <NoteRow app=app id=id context=context/> }/>
            </Show>
        </section>
    }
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

#[component]
fn NoteRow(app: App, id: String, context: RwSignal<Option<String>>) -> impl IntoView {
    let title_id = id.clone();
    let notebook_id = id.clone();
    let pinned_id = id.clone();
    let pin_id = id.clone();
    let active_id = id.clone();
    let open_id = id.clone();
    let drag_id = id.clone();
    let menu_id = id.clone();
    let context_id = id.clone();
    let rename_id = id.clone();
    let move_id = id.clone();
    let delete_id = id.clone();
    let menu_open = move || context.with(|value| value.as_ref() == Some(&id));
    let title = Memo::new(move |_| {
        app.listing.with(|listing| {
            listing
                .notes
                .iter()
                .find(|note| note.id == title_id)
                .map(|note| note.title.clone())
                .unwrap_or_default()
        })
    });
    let notebook = Memo::new(move |_| {
        app.listing.with(|listing| {
            listing
                .notes
                .iter()
                .find(|note| note.id == notebook_id)
                .map(|note| note.notebook.clone())
                .unwrap_or_default()
        })
    });
    let pinned = Memo::new(move |_| {
        app.listing.with(|listing| {
            listing
                .notes
                .iter()
                .any(|note| note.id == pinned_id && note.is_pinned)
        })
    });
    view! {
        <div class="sidebar-row note-row"
            class:selected=move || !app.show_trash.get() && app.active.with(|active| active.as_ref() == Some(&active_id))
            draggable="true"
            on:dragstart=move |event: web_sys::DragEvent| {
                if let Some(data) = event.data_transfer() {
                    let _ = data.set_data("application/x-notepad-note", &drag_id);
                    data.set_effect_allowed("move");
                }
            }
            on:contextmenu=move |event: web_sys::MouseEvent| {
                event.prevent_default();
                context.set(Some(context_id.clone()));
            }>
            <button class="row-title" type="button" title=move || title.get()
                on:click=move |_| {
                    context.set(None);
                    app.open(open_id.clone());
                }>
                <Show when=move || pinned.get()><span role="img" aria-label="Pinned">"📌 "</span></Show>
                {move || title.get()}
            </button>
            <button class="menu-button" type="button" aria-label=move || format!("Actions for {}", title.get())
                aria-expanded={let open = menu_open.clone(); move || open().to_string()}
                on:click=move |_| context.update(|current| {
                    *current = (current.as_ref() != Some(&menu_id)).then(|| menu_id.clone());
                })>"⋯"</button>
        </div>
        <div class="context" hidden=move || !menu_open()>
                <button disabled=move || app.busy.get()
                    on:click={let id = rename_id.clone(); move |_| {
                        let id = id.clone();
                        app.ask("Note title", &title.get_untracked(), "Rename", move |title| {
                            context.set(None);
                            app.mutate::<NoteSummary>("rename_note", json!({ "id": id, "title": title }), vec![id.clone()]);
                        });
                    }}>"Rename Note"</button>
                <button disabled=move || app.busy.get()
                    on:click=move |_| {
                        context.set(None);
                        app.mutate::<NoteSummary>(
                            "set_note_pinned",
                            json!({ "id": pin_id, "pinned": !pinned.get_untracked() }),
                            vec![pin_id.clone()],
                        );
                    }>{move || if pinned.get() { "Unpin Note" } else { "Pin Note" }}</button>
                <select aria-label="Move note to notebook" disabled=move || app.busy.get()
                    on:change={let id = move_id.clone(); move |event: web_sys::Event| {
                        let destination = event_target_value(&event);
                        if let Some(select) = event.target()
                            .and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok())
                        {
                            select.set_value("");
                        }
                        if !destination.is_empty() {
                            context.set(None);
                            move_note(app, id.clone(), if destination == "unfiled" { String::new() } else { destination });
                        }
                    }}>
                    <option value="" disabled selected>"Move to…"</option>
                    <Show when=move || !notebook.get().is_empty()><option value="unfiled">"Unfiled"</option></Show>
                    {move || notebook_options(app, &notebook.get())}
                </select>
                <button disabled=move || app.busy.get()
                    on:click={let id = delete_id.clone(); move |_| {
                        let id = id.clone();
                        let message = format!("Move “{}” to Trash?", title.get_untracked());
                        app.confirm("Move to Trash?", message, "Move to Trash", move || {
                            context.set(None);
                            app.mutate::<()>("delete_note", json!({ "id": id }), vec![id.clone()]);
                        });
                    }}>"Move to Trash"</button>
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
