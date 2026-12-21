use leptos::html::Dialog;
use leptos::prelude::*;
use notepad_windows_api::{BoardEdit, KanbanCard, KanbanColumn, NoteSummary};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::DragEvent;

use crate::bridge::{add_note_card, create_linked_note_card, invoke, io_error};
use crate::state::App;

const DEFAULT_COLUMNS: &str = "To Do\nIn Progress\nDone";
const NOTE_DRAG_TYPE: &str = "application/x-notepad-note";

pub(crate) fn new_board(app: App, notebook: String) {
    if app.ready.get_untracked()
        && app.vault_location.with_untracked(Option::is_some)
        && !app.busy.get_untracked()
    {
        app.new_board_notebook.set(Some(notebook));
    }
}

#[component]
pub(crate) fn NewBoardDialog(app: App) -> impl IntoView {
    let dialog = NodeRef::<Dialog>::new();
    let title = RwSignal::new(String::new());
    let columns = RwSignal::new(String::new());
    Effect::new(move |_| {
        let open = app.new_board_notebook.with(Option::is_some);
        if let Some(element) = dialog.get() {
            if open && !element.open() {
                title.set("Untitled Kanban Board".into());
                columns.set(DEFAULT_COLUMNS.into());
                app.error.set(None);
                let _ = element.show_modal();
            } else if !open && element.open() {
                element.close();
            }
        }
    });

    view! {
        <dialog node_ref=dialog class="sync-dialog" aria-labelledby="new-board-title"
            on:cancel=move |event: web_sys::Event| {
                event.prevent_default();
                if !app.busy.get_untracked() {
                    app.new_board_notebook.set(None);
                }
            }>
            <h2 id="new-board-title">"New Kanban Board"</h2>
            <form on:submit=move |event| {
                event.prevent_default();
                let Some(notebook) = app.new_board_notebook.get_untracked() else { return };
                let title = title.get_untracked().trim().to_owned();
                let columns: Vec<_> = columns.get_untracked().split([',', '，', '\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}'])
                    .map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
                app.run(move || async move {
                    let note: NoteSummary = invoke("create_board", json!({
                        "title": title, "notebook": notebook, "columns": columns,
                    })).await?;
                    app.new_board_notebook.set(None);
                    app.open_note(note.id).await
                });
            }>
                <label>"Board title"
                    <input autofocus required prop:value=move || title.get()
                        on:input=move |event| title.set(event_target_value(&event))/>
                </label>
                <label>"Columns, separated by commas or new lines"
                    <textarea rows="4" prop:value=move || columns.get()
                        on:input=move |event| columns.set(event_target_value(&event))/>
                </label>
                <Show when=move || app.error.with(Option::is_some)>
                    <p role="alert">{move || app.error.get()}</p>
                </Show>
                <div class="dialog-actions">
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| app.new_board_notebook.set(None)>"Cancel"</button>
                    <button type="submit" disabled=move || app.busy.get() || title.with(|value| value.trim().is_empty())>
                        "Create Board"
                    </button>
                </div>
            </form>
        </dialog>
    }
}

#[component]
pub(crate) fn Board(app: App, id: String) -> impl IntoView {
    let id = StoredValue::new(id);
    let text = Memo::new(move |_| {
        app.tabs.with(|tabs| {
            tabs.iter()
                .find(|tab| id.with_value(|id| &tab.summary.id == id))
                .map(|tab| tab.text.clone())
        })
    });
    let parsed = RwSignal::new(None::<(String, Option<Vec<KanbanColumn>>)>);
    Effect::new(move |_| {
        if let Some(expected) = text.get() {
            spawn_local(async move {
                let result = invoke("board_columns", json!({ "text": &expected })).await;
                if text.try_get_untracked().flatten().as_deref() != Some(expected.as_str()) {
                    return;
                }
                match result {
                    Ok(columns) => {
                        let _ = parsed.try_set(Some((expected, columns)));
                    }
                    Err(error) => app.report(error),
                }
            });
        }
    });

    view! {
        <section class="note-panel" id="note-panel" role="tabpanel"
            aria-labelledby=id.with_value(|id| format!("tab-{id}"))>
            <header class="editor-tools">
                <button type="button" aria-keyshortcuts="Control+P" disabled=move || app.busy.get()
                    on:click=move |_| { id.with_value(|id| app.toggle_preview(id)); }>"Edit Markdown"</button>
            </header>
            {move || parsed.get().map(|(expected, columns)| match columns {
                Some(columns) => view! {
                    <BoardContents app=app id=id.get_value() expected=expected text=text columns=columns/>
                }.into_any(),
                None => view! { <p class="empty">"This note isn’t a kanban board."</p> }.into_any(),
            })}
        </section>
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Column(u32),
    Card { column: u32, index: u32 },
}

#[derive(Clone, Copy)]
struct BoardActions {
    app: App,
    id: StoredValue<String>,
    expected: StoredValue<String>,
    disabled: Signal<bool>,
    drag: RwSignal<Option<Drag>>,
    note_drag: RwSignal<bool>,
    note_drag_depth: RwSignal<u32>,
    hovered_slot: RwSignal<Option<(u32, u32)>>,
}

impl BoardActions {
    fn apply(self, edit: BoardEdit) {
        let app = self.app;
        // 對話框開著時看板可能已經重新產生，舊的欄位與卡片編號不能再用
        let (Some(id), Some(expected), Some(disabled)) = (
            self.id.try_get_value(),
            self.expected.try_get_value(),
            self.disabled.try_get_untracked(),
        ) else {
            app.error
                .set(Some("This board has changed. Try again.".into()));
            return;
        };
        if disabled {
            return;
        }
        app.run(move || async move {
            if !app.flush(vec![id.clone()]).await {
                return Ok(());
            }
            invoke(
                "change_board",
                json!({
                    "id": id,
                    "expected": expected,
                    "edit": edit,
                    "auto_done": app.editor_prefs.with_untracked(|prefs| prefs.kanban_auto_done),
                }),
            )
            .await
        });
    }

    fn add_note_card(self, note_id: String, column: u32, slot: Option<u32>) {
        let app = self.app;
        let (Some(id), Some(expected), Some(disabled)) = (
            self.id.try_get_value(),
            self.expected.try_get_value(),
            self.disabled.try_get_untracked(),
        ) else {
            app.error
                .set(Some("This board has changed. Try again.".into()));
            return;
        };
        if disabled || note_id.is_empty() || id == note_id {
            return;
        }
        app.run(move || async move {
            if !app.flush(vec![id.clone()]).await {
                return Ok(());
            }
            add_note_card(
                id,
                expected,
                note_id,
                column,
                slot,
                app.editor_prefs
                    .with_untracked(|prefs| prefs.kanban_auto_done),
            )
            .await
        });
    }

    fn create_linked_note(self, column: u32, index: u32, title: String) {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return;
        }
        let app = self.app;
        let (Some(id), Some(expected), Some(disabled)) = (
            self.id.try_get_value(),
            self.expected.try_get_value(),
            self.disabled.try_get_untracked(),
        ) else {
            app.error
                .set(Some("This board has changed. Try again.".into()));
            return;
        };
        if disabled {
            return;
        }
        app.run(move || async move {
            if !app.flush(vec![id.clone()]).await {
                return Ok(());
            }
            create_linked_note_card(id, expected, column, index, title).await
        });
    }

    fn start_drag(self, event: DragEvent, item: Drag) {
        if self.disabled.get_untracked() {
            event.prevent_default();
        } else if let Some(data) = event.data_transfer() {
            let _ = data.set_data("application/x-notepad-board", "");
            data.set_effect_allowed("move");
            self.drag.set(Some(item));
        }
    }

    fn end_drag(self) {
        self.drag.set(None);
        self.note_drag_depth.set(0);
        if self.note_drag.get_untracked() {
            self.note_drag.set(false);
        }
        self.hovered_slot.set(None);
    }

    fn enter_note_drag(self, event: DragEvent) {
        if self.disabled.get_untracked()
            || self.drag.get_untracked().is_some()
            || !has_note_drag(&event)
        {
            return;
        }
        let depth = self.note_drag_depth.get_untracked().saturating_add(1);
        self.note_drag_depth.set(depth);
        if !self.note_drag.get_untracked() {
            self.note_drag.set(true);
        }
    }

    fn leave_note_drag(self) {
        let depth = self.note_drag_depth.get_untracked();
        if depth == 0 {
            return;
        }
        let next = depth - 1;
        self.note_drag_depth.set(next);
        if next == 0 {
            self.note_drag.set(false);
            self.hovered_slot.set(None);
        }
    }

    fn allow_drop(self, event: DragEvent, card_slot: Option<(u32, u32)>) {
        let accepts = match (self.drag.get_untracked(), card_slot) {
            (
                Some(Drag::Card {
                    column: from_column,
                    index: from_index,
                }),
                Some((column, slot)),
            ) => card_insert_index(from_column, from_index, column, slot).is_some(),
            (Some(Drag::Column(_)), None) => true,
            (None, _) => has_note_drag(&event),
            _ => false,
        };
        if self.disabled.get_untracked() || !accepts {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        if let Some(data) = event.data_transfer() {
            data.set_drop_effect("move");
        }
        if self.drag.get_untracked().is_none() {
            if self.note_drag_depth.get_untracked() == 0 {
                self.note_drag_depth.set(1);
            }
            if !self.note_drag.get_untracked() {
                self.note_drag.set(true);
            }
        }
        if self.hovered_slot.get_untracked() != card_slot {
            self.hovered_slot.set(card_slot);
        }
    }

    fn drop_at(self, event: DragEvent, column: u32, slot: Option<u32>) {
        match (self.drag.get_untracked(), slot) {
            (Some(Drag::Column(from)), None) => {
                event.prevent_default();
                event.stop_propagation();
                self.end_drag();
                if from != column {
                    self.apply(BoardEdit::MoveColumn { from, to: column });
                }
            }
            (
                Some(Drag::Card {
                    column: from_column,
                    index: from_index,
                }),
                Some(slot),
            ) => {
                let edit =
                    card_insert_index(from_column, from_index, column, slot).map(|to_index| {
                        BoardEdit::MoveCard {
                            from_column,
                            from_index,
                            to_column: column,
                            to_index,
                        }
                    });
                event.prevent_default();
                event.stop_propagation();
                self.end_drag();
                if let Some(edit) = edit {
                    self.apply(edit);
                }
            }
            (None, slot) if has_note_drag(&event) => {
                event.prevent_default();
                event.stop_propagation();
                self.end_drag();
                let Some(note_id) = event
                    .data_transfer()
                    .and_then(|data| data.get_data(NOTE_DRAG_TYPE).ok())
                else {
                    return;
                };
                self.add_note_card(note_id, column, slot);
            }
            _ => {}
        }
    }
}

fn has_note_drag(event: &DragEvent) -> bool {
    event.data_transfer().is_some_and(|data| {
        data.types()
            .iter()
            .any(|kind| kind.as_string().as_deref() == Some(NOTE_DRAG_TYPE))
    })
}

fn card_insert_index(from_column: u32, from_index: u32, to_column: u32, slot: u32) -> Option<u32> {
    if from_column != to_column || slot < from_index {
        Some(slot)
    } else if slot.saturating_sub(from_index) > 1 {
        Some(slot - 1)
    } else {
        None
    }
}

#[component]
fn BoardContents(
    app: App,
    id: String,
    expected: String,
    text: Memo<Option<String>>,
    columns: Vec<KanbanColumn>,
) -> impl IntoView {
    let expected = StoredValue::new(expected);
    let disabled = Signal::derive(move || {
        app.busy.get()
            || app.refreshing.get()
            || !app.ready.get()
            || text.with(|text| expected.with_value(|expected| text.as_ref() != Some(expected)))
    });
    let actions = BoardActions {
        app,
        id: StoredValue::new(id),
        expected,
        disabled,
        drag: RwSignal::new(None),
        note_drag: RwSignal::new(false),
        note_drag_depth: RwSignal::new(0),
        hovered_slot: RwSignal::new(None),
    };
    let destinations = StoredValue::new(
        columns
            .iter()
            .map(|column| (column.title.clone(), column.cards.len() as u32))
            .collect::<Vec<_>>(),
    );
    let count = columns.len() as u32;
    view! {
        <div class="kanban"
            on:dragenter=move |event| actions.enter_note_drag(event)
            on:dragleave=move |_| actions.leave_note_drag()
            on:drop=move |_| actions.end_drag()>
            {columns.into_iter().enumerate().map(|(index, column)| {
                let index = index as u32;
                let card_count = column.cards.len() as u32;
                let title = StoredValue::new(column.title);
                view! {
                    <section class="board-column" aria-label=title.get_value()
                        on:dragover=move |event| actions.allow_drop(event, None)
                        on:drop=move |event| actions.drop_at(event, index, None)>
                        <header draggable="true"
                            on:dragstart=move |event| actions.start_drag(event, Drag::Column(index))
                            on:dragend=move |_| actions.end_drag()>
                            <h2>{title.get_value()}</h2>
                        </header>
                        <div class="feature-actions">
                            <button type="button" aria-label="Move column left"
                                disabled=move || disabled.get() || index == 0
                                on:click=move |_| actions.apply(BoardEdit::MoveColumn { from: index, to: index.saturating_sub(1) })>"←"</button>
                            <button type="button" aria-label="Move column right"
                                disabled=move || { disabled.get() || index + 1 >= count }
                                on:click=move |_| actions.apply(BoardEdit::MoveColumn { from: index, to: index + 1 })>"→"</button>
                            <button type="button" disabled=move || disabled.get()
                                on:click=move |_| app.ask("Column title", &title.get_value(), "Rename", move |title| {
                                    actions.apply(BoardEdit::RenameColumn { column: index, title });
                                })>"Rename"</button>
                            <button type="button" disabled=move || disabled.get()
                                on:click=move |_| app.confirm(
                                    "Delete column?",
                                    format!("Delete “{}” and all its cards?", title.get_value()),
                                    "Delete Column",
                                    move || actions.apply(BoardEdit::DeleteColumn { column: index }),
                                )>"Delete"</button>
                        </div>
                        <ol class="board-cards">
                            {column.cards.into_iter().enumerate().map(|(card_index, card)| {
                                let card_index = card_index as u32;
                                (
                                    card_drop_zone(actions, index, card_index),
                                    board_card(actions, destinations, index, card_index, card_count, card),
                                )
                            }).collect_view()}
                            {card_drop_zone(actions, index, card_count)}
                        </ol>
                        <div class="feature-actions">
                            <button type="button" disabled=move || disabled.get()
                                on:click=move |_| app.ask("New card", "", "Add Card", move |text| {
                                    actions.apply(BoardEdit::AddCard { column: index, text });
                                })>"Add Card"</button>
                        </div>
                    </section>
                }
            }).collect_view()}
            <button class="add-column" type="button" disabled=move || disabled.get()
                on:click=move |_| app.ask("New column title", "", "Add Column", move |title| {
                    actions.apply(BoardEdit::AddColumn { title });
                })>"Add Column"</button>
        </div>
    }
}

fn card_drop_zone(actions: BoardActions, column: u32, slot: u32) -> impl IntoView {
    let target = Some((column, slot));
    view! {
        <li class="board-card-gap" aria-hidden="true"
            class:dragging=move || !actions.disabled.get() && (actions.note_drag.get() || matches!(
                actions.drag.get(),
                Some(Drag::Card { column: from_column, index: from_index })
                    if card_insert_index(from_column, from_index, column, slot).is_some()
            ))
            class:drop-target=move || actions.hovered_slot.get() == target
            on:dragover=move |event| actions.allow_drop(event, target)
            on:dragleave=move |_| {
                if actions.hovered_slot.get_untracked() == target {
                    actions.hovered_slot.set(None);
                }
            }
            on:drop=move |event| actions.drop_at(event, column, Some(slot))></li>
    }
}

fn board_card(
    actions: BoardActions,
    destinations: StoredValue<Vec<(String, u32)>>,
    column: u32,
    index: u32,
    card_count: u32,
    card: KanbanCard,
) -> impl IntoView {
    let app = actions.app;
    let disabled = actions.disabled;
    let text = StoredValue::new(card.text);
    let done = card.done;
    let check_label = if done {
        "Mark incomplete"
    } else {
        "Mark complete"
    };
    let move_card = move |to_column, to_index| {
        actions.apply(BoardEdit::MoveCard {
            from_column: column,
            from_index: index,
            to_column,
            to_index,
        });
    };
    view! {
        <li class="board-card" draggable="true" class:completed=done
            on:dragstart=move |event| actions.start_drag(event, Drag::Card { column, index })
            on:dragend=move |_| actions.end_drag()>
            <label class="feature-actions">
                <input type="checkbox" aria-label=format!("{check_label}: {}", text.get_value())
                    prop:checked=done disabled=move || disabled.get()
                    on:change=move |event: web_sys::Event| {
                        let checked = event_target_checked(&event);
                        if let Some(input) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok()) {
                            input.set_checked(done);
                        }
                        actions.apply(BoardEdit::SetCardDone { column, index, done: checked });
                    }/>
                <span>{text.get_value()}</span>
            </label>
            {card.links.into_iter().map(|href| {
                let label = href.clone();
                view! {
                    <button type="button" class="note-link" disabled=move || disabled.get()
                        on:click=move |_| {
                            let href = href.clone();
                            app.run(move || async move {
                                let note: Option<NoteSummary> = invoke("resolve_board_link", json!({ "href": href })).await?;
                                let note = note.ok_or_else(|| io_error("Could not find the linked note."))?;
                                app.open_note(note.id).await
                            });
                        }>{label}</button>
                }
            }).collect_view()}
            <div class="feature-actions">
                <button type="button" disabled=move || disabled.get()
                    on:click=move |_| app.ask("Edit card", &text.get_value(), "Save", move |text| {
                        actions.apply(BoardEdit::EditCard { column, index, text });
                    })>"Edit"</button>
                <button type="button" disabled=move || disabled.get()
                    on:click=move |_| app.ask("New linked note", "", "Add Note", move |title| {
                        actions.create_linked_note(column, index, title);
                    })>"Add Linked Note…"</button>
                <button type="button" disabled=move || disabled.get()
                    on:click=move |_| app.confirm(
                        "Delete card?",
                        format!("Delete “{}”?", text.get_value()),
                        "Delete Card",
                        move || actions.apply(BoardEdit::DeleteCard { column, index }),
                    )>"Delete"</button>
                <button type="button" aria-label="Move card up"
                    disabled=move || disabled.get() || index == 0
                    on:click=move |_| move_card(column, index.saturating_sub(1))>"↑"</button>
                <button type="button" aria-label="Move card down"
                    disabled=move || { disabled.get() || index + 1 >= card_count }
                    on:click=move |_| move_card(column, index + 1)>"↓"</button>
                <select aria-label="Move card to column" disabled=move || disabled.get()
                    on:change=move |event: web_sys::Event| {
                        let Some(select) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok()) else { return };
                        if let Ok(target) = select.value().parse::<u32>() {
                            if let Some(length) = destinations.with_value(|columns| columns.get(target as usize).map(|(_, length)| *length)) {
                                move_card(target, length);
                            }
                        }
                        select.set_value("");
                    }>
                    <option value="" selected disabled>"Move to…"</option>
                    {destinations.with_value(|columns| columns.iter().enumerate().filter(|(target, _)| *target as u32 != column)
                        .map(|(target, (title, _))| view! { <option value=target.to_string()>{title.clone()}</option> }).collect_view())}
                </select>
            </div>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::card_insert_index;

    #[test]
    fn card_drop_compensates_for_removing_the_source() {
        assert_eq!(card_insert_index(0, 0, 0, 2), Some(1));
        assert_eq!(card_insert_index(0, 1, 0, 1), None);
        assert_eq!(card_insert_index(0, 1, 0, 2), None);
        assert_eq!(card_insert_index(0, 1, 0, 3), Some(2));
        assert_eq!(card_insert_index(0, 1, 0, 0), Some(0));
        assert_eq!(card_insert_index(0, 1, 1, 0), Some(0));
        assert_eq!(card_insert_index(0, 1, 1, 3), Some(3));
    }
}
