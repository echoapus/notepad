use std::collections::{BTreeMap, BTreeSet};

use js_sys::Date;
use leptos::html::Button;
use leptos::prelude::*;
use notepad_windows_api::{
    NoteSummary, NotebookInfo, SearchHit, SkipReason, TreeOrder, VaultListing,
};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::bridge::{delay, focus_note_title, invoke, load, purge_trashed_note, store};
use crate::calendar::creation_time;
use crate::kanban::new_board;
use crate::settings::SettingsButton;
use crate::state::{App, CALENDAR_TAB};

const LIST_MENU: &str = "note-list";
const COLLAPSED_KEY: &str = "notepad.sidebar.collapsedIDs";
const MORE_KEY: &str = "notepad.sidebar.moreExpanded";
const NOTE_DRAG_TYPE: &str = "application/x-notepad-note";

pub(crate) fn new_note(app: App, notebook: String) {
    app.run(move || async move {
        let note: NoteSummary = invoke(
            "create_note",
            json!({ "title": "Untitled Note", "notebook": notebook }),
        )
        .await?;
        app.open_note_in(note.id.clone(), crate::state::Mode::Edit)
            .await?;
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
        if query.trim().is_empty() || !app.ready.get() || app.vault_location.with(Option::is_none) {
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
    let kanban_only: RwSignal<bool> = RwSignal::new(false);
    let visible_ids = Memo::new(move |_| {
        app.listing.with(|listing| {
            let ids = listing
                .notes
                .iter()
                .map(|note| note.id.as_str())
                .collect::<BTreeSet<_>>();
            search_hits.with(|hits| {
                hits.iter()
                    .filter(|hit| ids.contains(hit.note.id.as_str()))
                    .map(|hit| hit.note.id.clone())
                    .collect::<Vec<_>>()
            })
        })
    });
    let groups = Memo::new(move |_| {
        let order = app.order.get();
        let kanban = kanban_only.get();
        app.listing
            .with(|listing| tree_groups(listing, order, kanban))
    });
    let collapsed: RwSignal<BTreeSet<String>> =
        RwSignal::new(load(COLLAPSED_KEY).unwrap_or_default());
    let nav = TreeNav::new(groups, collapsed);
    let skipped_count = Memo::new(move |_| app.listing.with(|listing| listing.skipped.len()));
    let skipped_message = move || match skipped_count.get() {
        0 => "No skipped files".to_owned(),
        1 => "1 file couldn’t be opened".to_owned(),
        count => format!("{count} files couldn’t be opened"),
    };

    view! {
        <div class="sidebar-skipped-status" role="status" aria-live="polite" aria-atomic="true">
            {skipped_message}
        </div>
        <aside id="sidebar" class="sidebar" aria-label="Notes">
            <header class="sidebar-header">
                <h2 class="sidebar-title">"Notes"</h2>
                <NoteOptions app=app context=context/>
                <button class="new-note" type="button" aria-label="New Note"
                    title="New Note (Ctrl+N)" aria-keyshortcuts="Control+N"
                    disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get()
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
                disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none)
                prop:value=move || filter.get()
                on:input=move |event| filter.set(event_target_value(&event))/>
            <div class="sidebar-quick-actions" role="group" aria-label="Shortcuts">
                {[
                    (CALENDAR_TAB, "Calendar", "M5 4h14a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z M7 2v4 M17 2v4 M3 9h18"),
                ].into_iter().map(|(id, title, icon)| view! {
                    <button type="button" aria-label=title title=title
                        aria-pressed=move || (!app.show_trash.get() && app.active.with(|active| active.as_deref() == Some(id))).to_string()
                        disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get()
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
                    aria-pressed=move || kanban_only.get().to_string()
                    on:click=move |_| {
                        context.set(None);
                        kanban_only.update(|value| *value = !*value);
                        filter.set(String::new());
                        app.show_trash.set(false);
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
                <Show when=move || searching.get() fallback=move || view! {
                    <div role="tree" aria-label="Notes" class="note-tree">
                        <For each=move || groups.with(|groups| groups.iter().map(|group| group.key.clone()).collect::<Vec<_>>())
                            key=String::clone
                            children=move |key| view! {
                                <NotebookRow app=app key=key groups=groups nav=nav context=context snippets=snippets searching=searching/>
                            }/>
                    </div>
                }>
                    <For each=move || visible_ids.get() key=String::clone
                        children=move |id| view! {
                            <NoteRow app=app id=id context=context snippets=snippets searching=searching/>
                        }/>
                    <Show when=move || app.ready.get() && visible_ids.with(Vec::is_empty) && searched.get()>
                        <p class="empty">"No matching notes."</p>
                    </Show>
                </Show>
            </nav>
            <Show when=move || skipped_count.get() != 0>
                <details class="sidebar-skipped">
                    <summary>
                        {skipped_message}
                    </summary>
                    <ul tabindex="0" aria-label="Skipped files">
                        {move || app.listing.with(|listing| listing.skipped.clone()).into_iter().map(|file| {
                            let reason = match file.reason {
                                SkipReason::NotUtf8 => "Not UTF-8",
                                SkipReason::Unreadable => "Could not read file",
                                SkipReason::Duplicate => "Duplicate note ID",
                            };
                            view! {
                                <li><span>{file.path}</span><small>{reason}</small></li>
                            }
                        }).collect_view()}
                    </ul>
                </details>
            </Show>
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
                        disabled=move || app.vault_location.with(Option::is_none) || app.busy.get()
                        on:click=move |_| {
                            context.set(None);
                            app.show_trash.set(true);
                            app.refresh();
                        }>"Trash"</button>
                    <SettingsButton app=app/>
                    <button type="button" aria-label="Show Notes Folder"
                        disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none)
                        on:click=move |_| {
                            spawn_local(async move {
                                if let Err(error) = invoke::<()>("show_notes_folder", json!({})).await {
                                    app.report(error);
                                }
                            });
                        }>"Show Notes Folder"</button>
                    <button type="button" title="Sync Now (Ctrl+Shift+S)" aria-keyshortcuts="Control+Shift+S"
                        disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get() || !app.sync.enabled()
                        on:click=move |_| app.sync.request(app)>"Sync Now"</button>
                </nav>
            </div>
        </aside>
    }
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
fn NoteOptions(app: App, context: RwSignal<Option<String>>) -> impl IntoView {
    let trigger = NodeRef::<Button>::new();
    let open = move || context.with(|value| value.as_deref() == Some(LIST_MENU));
    let close = move || close_menu(context, trigger);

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
                aria-label="Note Options" title="Note Options"
                aria-controls="sidebar-list-menu" aria-expanded=move || open().to_string()
                on:click=move |_| {
                    if open() {
                        close();
                    } else {
                        context.set(Some(LIST_MENU.into()));
                    }
                }>
                <span aria-hidden="true">"⇅"</span>
            </button>
            <div id="sidebar-list-menu" class="context list-menu" role="group" aria-label="Note list options"
                hidden=move || !open()>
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
                <button type="button" disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get()
                    on:click=move |_| {
                        close();
                        app.ask("New notebook name", "", "Create Notebook", move |title| {
                            app.mutate::<NotebookInfo>("create_notebook", json!({ "title": title }), vec![]);
                        });
                    }>"New Notebook…"</button>
                <button type="button" title="New Kanban Board (Ctrl+Shift+N)" aria-keyshortcuts="Control+Shift+N"
                    disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none) || app.busy.get()
                    on:click=move |_| {
                        close();
                        new_board(app, app.selected_notebook());
                    }>"New Kanban Board"</button>
                <button type="button" disabled=move || !app.ready.get() || app.vault_location.with(Option::is_none)
                    on:click=move |_| {
                        close();
                        spawn_local(async move {
                            if let Err(error) = invoke::<()>("show_notes_folder", json!({})).await {
                                app.report(error);
                            }
                        });
                    }>"Show Notes Folder"</button>
            </div>
        </div>
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeGroup {
    key: String,
    title: String,
    destination: Option<String>,
    notes: Vec<String>,
}

fn tree_groups(listing: &VaultListing, order: TreeOrder, kanban_only: bool) -> Vec<TreeGroup> {
    let mut notes = listing
        .notes
        .iter()
        .filter(|note| !kanban_only || note.is_kanban)
        .collect::<Vec<_>>();
    match order {
        TreeOrder::Title => {
            notes.sort_by(|a, b| a.title.cmp(&b.title).then(a.path.cmp(&b.path)));
        }
        TreeOrder::Created => {
            notes.sort_by_cached_key(|note| {
                let date = creation_time(note);
                let timestamp = if date.is_finite() {
                    date as i64
                } else {
                    i64::MIN
                };
                (timestamp, note.path.clone())
            });
        }
        TreeOrder::Modified => notes.sort_by(|a, b| {
            b.modified_unix
                .cmp(&a.modified_unix)
                .then(a.title.cmp(&b.title))
                .then(a.path.cmp(&b.path))
        }),
    }
    let mut pinned = Vec::new();
    let mut by_notebook = BTreeMap::<&str, Vec<String>>::new();
    for note in notes {
        if note.is_pinned {
            pinned.push(note.id.clone());
        }
        by_notebook
            .entry(&note.notebook)
            .or_default()
            .push(note.id.clone());
    }
    let mut groups = Vec::new();
    if !pinned.is_empty() {
        groups.push(TreeGroup {
            key: "pinned".into(),
            title: "Pinned".into(),
            destination: None,
            notes: pinned,
        });
    }
    let mut notebooks = listing.notebooks.iter().collect::<Vec<_>>();
    notebooks.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
    for notebook in notebooks {
        let notes = by_notebook.remove(notebook.id.as_str()).unwrap_or_default();
        if !kanban_only || !notes.is_empty() {
            groups.push(TreeGroup {
                key: format!("notebook:{}", notebook.id),
                title: notebook.title.clone(),
                destination: Some(notebook.id.clone()),
                notes,
            });
        }
    }
    groups.push(TreeGroup {
        key: "unfiled".into(),
        title: "Unfiled".into(),
        destination: Some(String::new()),
        notes: by_notebook.remove("").unwrap_or_default(),
    });
    groups
}

fn row_id(group: &str, note: &str) -> String {
    format!("sidebar:{group}:{note}")
}

#[derive(Clone, PartialEq, Eq)]
struct TreeItem {
    id: String,
    parent: Option<String>,
}

#[derive(Clone, Copy)]
struct TreeNav {
    collapsed: RwSignal<BTreeSet<String>>,
    items: Memo<Vec<TreeItem>>,
    focused: RwSignal<String>,
}

impl TreeNav {
    fn new(groups: Memo<Vec<TreeGroup>>, collapsed: RwSignal<BTreeSet<String>>) -> Self {
        let items = Memo::new(move |_| {
            let collapsed = collapsed.get();
            groups.with(|groups| {
                let mut items = Vec::new();
                for group in groups {
                    let parent = row_id(&group.key, "");
                    items.push(TreeItem {
                        id: parent.clone(),
                        parent: None,
                    });
                    if !collapsed.contains(&group.key) {
                        items.extend(group.notes.iter().map(|note| TreeItem {
                            id: row_id(&group.key, note),
                            parent: Some(parent.clone()),
                        }));
                    }
                }
                items
            })
        });
        Self {
            collapsed,
            items,
            focused: RwSignal::new(String::new()),
        }
    }

    fn tabindex(self, id: &str) -> i32 {
        let focused = self.focused.get();
        self.items.with(|items| {
            let current = items
                .iter()
                .find(|item| item.id == focused)
                .or_else(|| items.first());
            if current.is_some_and(|item| item.id == id) {
                0
            } else {
                -1
            }
        })
    }

    fn focus(self, id: &str) {
        self.focused.set(id.to_owned());
        if let Some(element) = document()
            .get_element_by_id(id)
            .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = element.focus();
        }
    }

    fn expanded(self, group: &str) -> bool {
        self.collapsed.with(|ids| !ids.contains(group))
    }

    fn toggle(self, app: App, group: &str) {
        let mut collapsed = self.collapsed.get_untracked();
        if !collapsed.remove(group) {
            collapsed.insert(group.to_owned());
        }
        self.collapsed.set(collapsed.clone());
        if let Err(error) = store(COLLAPSED_KEY, &collapsed) {
            app.report(error);
        }
    }

    fn key(self, app: App, event: &web_sys::KeyboardEvent, id: &str, group: Option<&str>) {
        let items = self.items.get_untracked();
        let Some(index) = items.iter().position(|item| item.id == id) else {
            return;
        };
        let target = match event.key().as_str() {
            "ArrowUp" => index.checked_sub(1).and_then(|index| items.get(index)),
            "ArrowDown" => items.get(index + 1),
            "ArrowLeft" => {
                if let Some(group) = group {
                    if self.expanded(group) {
                        self.toggle(app, group);
                    }
                    None
                } else {
                    items[index]
                        .parent
                        .as_ref()
                        .and_then(|parent| items.iter().find(|item| &item.id == parent))
                }
            }
            "ArrowRight" => {
                if let Some(group) = group {
                    if self.expanded(group) {
                        items
                            .get(index + 1)
                            .filter(|item| item.parent.as_deref() == Some(id))
                    } else {
                        self.toggle(app, group);
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if matches!(
            event.key().as_str(),
            "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight"
        ) {
            event.prevent_default();
            event.stop_propagation();
            if let Some(target) = target {
                self.focus(&target.id);
                // A group can be taller than the scroll viewport. Reveal its header
                // when moving up from a child to its parent.
                if let Some(header) = document()
                    .get_element_by_id(&target.id)
                    .filter(|_| event.key() == "ArrowLeft")
                    .and_then(|element| element.first_element_child())
                {
                    header.scroll_into_view_with_bool(true);
                }
            }
        }
    }
}

fn is_tree_target(event: &web_sys::KeyboardEvent, id: &str) -> bool {
    event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|target| target.id() == id)
}

#[component]
fn NotebookRow(
    app: App,
    key: String,
    groups: Memo<Vec<TreeGroup>>,
    nav: TreeNav,
    context: RwSignal<Option<String>>,
    snippets: Memo<BTreeMap<String, String>>,
    searching: Memo<bool>,
) -> impl IntoView {
    let key = StoredValue::new(key);
    let group = Memo::new(move |_| {
        groups.with(|groups| {
            key.with_value(|key| groups.iter().find(|group| &group.key == key).cloned())
        })
    });
    let id = StoredValue::new(key.with_value(|key| row_id(key, "")));
    let destination = StoredValue::new(
        group.with_untracked(|group| group.as_ref().and_then(|group| group.destination.clone())),
    );
    let is_notebook = destination.with_value(|id| id.as_ref().is_some_and(|id| !id.is_empty()));
    let can_drop = destination.with_value(Option::is_some);
    let icon = if is_notebook {
        "M3 6h7l2 2h9v12H3z"
    } else if can_drop {
        "M4 5h16l2 10v5H2v-5z M2 15h6l2 3h4l2-3h6"
    } else {
        "m15 3 6 6-3 1-3 3v4l-3-3-6 6-2-2 6-6-3-3h4l3-3z"
    };
    let title = move || {
        group.with(|group| {
            group
                .as_ref()
                .map(|group| group.title.clone())
                .unwrap_or_default()
        })
    };
    let expanded = move || key.with_value(|key| nav.expanded(key));
    let selected = move || {
        !app.show_trash.get()
            && destination.with_value(|destination| {
                destination.is_some()
                    && app
                        .selected_notebook_id
                        .with(|selected| selected == destination)
            })
    };
    let select = move || {
        if let Some(destination) = destination.get_value() {
            app.selected_notebook_id.set(Some(destination));
        }
    };
    let toggle = move || {
        select();
        key.with_value(|key| nav.toggle(app, key));
    };
    let trigger = NodeRef::<Button>::new();
    let menu_open =
        move || context.with(|context| id.with_value(|id| context.as_ref() == Some(id)));
    let close = move || {
        context.set(None);
        id.with_value(|id| nav.focus(id));
    };
    let open_menu = move || {
        if can_drop {
            nav.focused.set(id.get_value());
            if let Some(button) = trigger.get_untracked() {
                let _ = button.focus();
            }
            context.set(Some(id.get_value()));
        }
    };
    let drop_targeted: RwSignal<bool> = RwSignal::new(false);

    view! {
        <div role="treeitem" id=id.get_value()
            aria-expanded=move || expanded().to_string()
            aria-selected=move || selected().to_string()
            aria-label=move || format!("{}, {} notes", title(), group.with(|group| group.as_ref().map_or(0, |group| group.notes.len())))
            tabindex=move || id.with_value(|id| nav.tabindex(id))
            on:focus=move |_| {
                nav.focused.set(id.get_value());
                if !menu_open() {
                    context.set(None);
                }
            }
            on:focusout=move |event| {
                if menu_open() && focus_left(&event) {
                    context.set(None);
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && menu_open() {
                    event.stop_propagation();
                    event.prevent_default();
                    close();
                } else if id.with_value(|id| is_tree_target(&event, id)) {
                    match event.key().as_str() {
                        "Enter" | " " => {
                            event.prevent_default();
                            toggle();
                        }
                        "ContextMenu" => {
                            event.prevent_default();
                            open_menu();
                        }
                        "F10" if event.shift_key() => {
                            event.prevent_default();
                            open_menu();
                        }
                        _ => id.with_value(|id| key.with_value(|key| nav.key(app, &event, id, Some(key)))),
                    }
                }
            }>
            <div class="sidebar-row notebook-row" class:selected=selected class:drop-target=move || drop_targeted.get()
                on:click=move |_| {
                    context.set(None);
                    id.with_value(|id| nav.focus(id));
                    toggle();
                }
                on:contextmenu=move |event: web_sys::MouseEvent| {
                    if can_drop {
                        event.prevent_default();
                        id.with_value(|id| nav.focus(id));
                        open_menu();
                    }
                }
                on:dragover=move |event: web_sys::DragEvent| {
                    if can_drop && allow_note_drop(app, &event) {
                        drop_targeted.set(true);
                    }
                }
                on:dragleave=move |_| drop_targeted.set(false)
                on:drop=move |event: web_sys::DragEvent| {
                    drop_targeted.set(false);
                    let Some(destination) = destination.get_value().filter(|_| allow_note_drop(app, &event)) else { return };
                    let Some(note) = event.data_transfer().and_then(|data| data.get_data(NOTE_DRAG_TYPE).ok()).filter(|note| !note.is_empty()) else { return };
                    if !app.listing.with_untracked(|listing| {
                        listing.notes.iter().any(|entry| entry.id == note && entry.notebook == destination)
                    }) {
                        move_note(app, note, destination);
                    }
                }>
                <span class="tree-disclosure" aria-hidden="true">{move || if expanded() { "▾" } else { "▸" }}</span>
                <svg class="tree-icon" width="16" height="16" viewBox="0 0 24 24" fill="none"
                    stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d=icon/>
                </svg>
                <span class="tree-title">{title}</span>
                <span class="tree-count">{move || group.with(|group| format!("({})", group.as_ref().map_or(0, |group| group.notes.len())))}</span>
                {can_drop.then(|| view! {
                    <button type="button" class="menu-button" node_ref=trigger tabindex="-1"
                        aria-label=move || format!("Actions for {}", title())
                        aria-expanded=move || menu_open().to_string()
                        on:click=move |event| {
                            event.stop_propagation();
                            if menu_open() { close(); } else { open_menu(); }
                        }>"⋯"</button>
                })}
            </div>
            <div class="context note-context" hidden=move || !menu_open()>
                <button type="button" disabled=move || app.busy.get() || !app.ready.get()
                    on:click=move |_| {
                        close();
                        select();
                        new_note(app, destination.get_value().unwrap_or_default());
                    }>{if is_notebook { "New Note in Notebook" } else { "New Note in Unfiled" }}</button>
                {is_notebook.then(|| view! {
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| {
                            let id = destination.get_value().unwrap_or_default();
                            close();
                            app.ask("Notebook name", &title(), "Rename", move |title| {
                                app.mutate::<NotebookInfo>("rename_notebook", json!({ "id": id, "title": title }), vec![]);
                            });
                        }>"Rename Notebook…"</button>
                    <select aria-label="Merge notebook into"
                        disabled=move || app.busy.get() || app.listing.with(|listing| listing.notebooks.len() < 2)
                        on:change=move |event: web_sys::Event| {
                            let into = event_target_value(&event);
                            if let Some(select) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok()) {
                                select.set_value("");
                            }
                            if !into.is_empty() {
                                let from = destination.get_value().unwrap_or_default();
                                let target = app.listing.with_untracked(|listing| listing.notebooks.iter()
                                    .find(|book| book.id == into).map(|book| book.title.clone()).unwrap_or_default());
                                let message = format!("All notes in “{}” move to “{target}”.", title());
                                close();
                                app.confirm("Merge notebooks?", message, "Merge", move || {
                                    app.mutate::<NotebookInfo>("merge_notebook", json!({ "from": from, "into": into }), notebook_notes(app, &from));
                                });
                            }
                        }>
                        <option value="" disabled selected>"Merge Into…"</option>
                        {move || notebook_options(app, &destination.get_value().unwrap_or_default())}
                    </select>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| {
                            let id = destination.get_value().unwrap_or_default();
                            let notes = notebook_notes(app, &id);
                            let message = format!("Delete “{}” and move {} notes to Trash?", title(), notes.len());
                            close();
                            app.confirm("Delete notebook?", message, "Delete Notebook", move || {
                                app.mutate::<()>("delete_notebook", json!({ "id": id, "notes": notes }), notes.clone());
                            });
                        }>"Delete Notebook…"</button>
                })}
            </div>
            <div role="group" hidden=move || !expanded()>
                <For each=move || group.with(|group| group.as_ref().map(|group| group.notes.clone()).unwrap_or_default())
                    key=String::clone
                    children=move |id| view! {
                        <NoteRow app=app id=id context=context snippets=snippets searching=searching
                            tree=(nav, key.get_value())/>
                    }/>
            </div>
        </div>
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

fn short_date_label(unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let date = Date::new(&(unix as f64 * 1000.0).into());
    if !date.get_time().is_finite() {
        return String::new();
    }
    format!("{}/{}", date.get_month() + 1, date.get_date())
}

#[component]
fn NoteRow(
    app: App,
    id: String,
    context: RwSignal<Option<String>>,
    snippets: Memo<BTreeMap<String, String>>,
    searching: Memo<bool>,
    #[prop(optional)] tree: Option<(TreeNav, String)>,
) -> impl IntoView {
    let tree_row = tree.map(|(nav, group)| (nav, StoredValue::new(row_id(&group, &id))));
    let id = StoredValue::new(id);
    let context_id = tree_row.map_or(id, |(_, row)| row);
    let trigger = NodeRef::<Button>::new();
    let menu_open =
        move || context.with(|value| context_id.with_value(|id| value.as_ref() == Some(id)));
    let close = move || {
        if let Some((nav, row)) = tree_row {
            context.set(None);
            row.with_value(|row| nav.focus(row));
        } else {
            close_menu(context, trigger);
        }
    };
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
            if tree_row.is_some() {
                return short_date_label(note.modified_unix);
            }
            let snippet = snippets.with(|snippets| {
                snippets
                    .get(&note.id)
                    .filter(|text| !text.is_empty())
                    .cloned()
            });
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

    let open_note = move || {
        context.set(None);
        app.selected_notebook_id
            .set(Some(note.with_untracked(|note| note.notebook.clone())));
        app.open(id.get_value());
    };
    let open_menu = move || {
        if let Some((nav, row)) = tree_row {
            nav.focused.set(row.get_value());
        }
        if let Some(button) = trigger.get_untracked() {
            let _ = button.focus();
        }
        context.set(Some(context_id.get_value()));
    };

    view! {
        <div class:tree-note-item=tree_row.is_some()
            id=tree_row.map(|(_, row)| row.get_value())
            role=tree_row.map(|_| "treeitem")
            aria-selected=move || tree_row.map(|_| selected().to_string())
            aria-label=move || tree_row.map(|_| {
                let title = title();
                note.with(|note| {
                    let kind = if note.is_kanban { "Kanban board" } else { "Note" };
                    let pinned = if note.is_pinned { ", pinned" } else { "" };
                    format!("{title}, {kind}{pinned}, {}", modified_date_label(note.modified_unix))
                })
            })
            tabindex=move || tree_row.map(|(nav, row)| row.with_value(|row| nav.tabindex(row)))
            on:focusout=move |event| {
                if menu_open() && focus_left(&event) {
                    context.set(None);
                }
            }
            on:focus=move |_| {
                if let Some((nav, row)) = tree_row {
                    nav.focused.set(row.get_value());
                    if !menu_open() {
                        context.set(None);
                    }
                }
            }
            on:keydown=move |event: web_sys::KeyboardEvent| {
                if event.key() == "Escape" && menu_open() {
                    event.prevent_default();
                    event.stop_propagation();
                    close();
                } else if let Some((nav, row)) = tree_row {
                    row.with_value(|row| {
                        if is_tree_target(&event, row) {
                            match event.key().as_str() {
                                "Enter" | " " => {
                                    event.prevent_default();
                                    open_note();
                                }
                                "ContextMenu" => {
                                    event.prevent_default();
                                    open_menu();
                                }
                                "F10" if event.shift_key() => {
                                    event.prevent_default();
                                    open_menu();
                                }
                                _ => nav.key(app, &event, row, None),
                            }
                        }
                    });
                }
            }>
            <div class="sidebar-row note-row" class:tree-note=tree_row.is_some() class:selected=selected draggable="true"
                on:dragstart=move |event: web_sys::DragEvent| {
                    if let Some(data) = event.data_transfer() {
                        id.with_value(|id| {
                            let _ = data.set_data(NOTE_DRAG_TYPE, id);
                        });
                        data.set_effect_allowed("move");
                    }
                }
                on:contextmenu=move |event: web_sys::MouseEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    open_menu();
                }>
                <button class="row-title" type="button" title=title tabindex=tree_row.map(|_| "-1")
                    aria-current=move || selected().to_string()
                    aria-description=move || searching.get().then(notebook_name)
                    on:click=move |_| {
                        if let Some((nav, row)) = tree_row {
                            row.with_value(|row| nav.focus(row));
                        }
                        open_note();
                    }>
                    <span class="note-heading">
                        {tree_row.map(|_| view! {
                            <svg class="tree-icon" width="16" height="16" viewBox="0 0 24 24" fill="none"
                                stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                <path d=move || if note.with(|note| note.is_kanban) { "M3 4h18v16H3z M9 4v16 M15 4v16" } else { "M5 3h10l4 4v14H5z M15 3v5h4 M8 12h8 M8 16h8" }/>
                            </svg>
                        })}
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
                <button class="menu-button" type="button" node_ref=trigger tabindex=tree_row.map(|_| "-1")
                    aria-label=move || format!("Actions for {}", title())
                    aria-expanded=move || menu_open().to_string()
                    on:click=move |_| {
                        if menu_open() {
                            close();
                        } else {
                            open_menu();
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
    use super::{date_label, tree_groups};
    use notepad_windows_api::{NoteSummary, NotebookInfo, TreeOrder, VaultListing};

    #[test]
    fn tree_groups_sort_and_duplicate_pinned_notes() {
        let book = |id: &str, title: &str| NotebookInfo {
            id: id.into(),
            title: title.into(),
            created: String::new(),
            note_count: 0,
        };
        let listing = VaultListing {
            notebooks: vec![book("work", "Work"), book("life", "Life")],
            notes: vec![
                NoteSummary {
                    id: "pinned".into(),
                    title: "Zebra".into(),
                    notebook: "work".into(),
                    is_pinned: true,
                    is_kanban: true,
                    modified_unix: 2,
                    ..Default::default()
                },
                NoteSummary {
                    id: "first".into(),
                    title: "Alpha".into(),
                    notebook: "work".into(),
                    modified_unix: 1,
                    ..Default::default()
                },
                NoteSummary {
                    id: "loose".into(),
                    ..Default::default()
                },
            ],
            skipped: Vec::new(),
        };
        let groups = tree_groups(&listing, TreeOrder::Title, false);
        assert_eq!(
            groups
                .iter()
                .map(|group| group.key.as_str())
                .collect::<Vec<_>>(),
            ["pinned", "notebook:life", "notebook:work", "unfiled"]
        );
        assert_eq!(groups[0].notes, ["pinned"]);
        assert_eq!(groups[2].notes, ["first", "pinned"]);
        assert_eq!(groups[3].notes, ["loose"]);

        let modified = tree_groups(&listing, TreeOrder::Modified, false);
        assert_eq!(modified[2].notes, ["pinned", "first"]);

        let kanban = tree_groups(&listing, TreeOrder::Title, true);
        assert_eq!(
            kanban
                .iter()
                .map(|group| group.key.as_str())
                .collect::<Vec<_>>(),
            ["pinned", "notebook:work", "unfiled"]
        );
        assert_eq!(kanban[1].notes, ["pinned"]);
        assert!(kanban[2].notes.is_empty());
    }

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
