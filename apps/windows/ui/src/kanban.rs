use leptos::html::Dialog;
use leptos::prelude::*;
use notepad_windows_api::{BoardEdit, KanbanCard, KanbanColumn, NoteSummary};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::DragEvent;

use crate::bridge::{invoke, io_error};
use crate::sidebar::{ask, confirm};
use crate::state::App;

const DEFAULT_COLUMNS: &str = "To Do\nIn Progress\nDone";

fn ask_single_line(message: &str, default: &str) -> Option<String> {
    ask(message, default).map(|text| text.replace("\r\n", " ").replace(['\r', '\n'], " "))
}

pub(crate) fn new_board(app: App, notebook: String) {
    if app.ready.get_untracked() && !app.busy.get_untracked() {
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
            on:cancel:undelegated=move |event: web_sys::Event| {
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
    hovered_slot: RwSignal<Option<(u32, u32)>>,
}

impl BoardActions {
    fn apply(self, edit: BoardEdit) {
        if self.disabled.get_untracked() {
            return;
        }
        let app = self.app;
        let id = self.id.get_value();
        let expected = self.expected.get_value();
        app.run(move || async move {
            if !app.flush(vec![id.clone()]).await {
                return Ok(());
            }
            invoke(
                "change_board",
                json!({ "id": id, "expected": expected, "edit": edit }),
            )
            .await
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
        self.hovered_slot.set(None);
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
            _ => false,
        };
        if self.disabled.get_untracked() || !accepts {
            return;
        }
        event.prevent_default();
        if let Some(data) = event.data_transfer() {
            data.set_drop_effect("move");
        }
        if self.hovered_slot.get_untracked() != card_slot {
            self.hovered_slot.set(card_slot);
        }
    }

    fn drop_at(self, event: DragEvent, column: u32, slot: Option<u32>) {
        let edit = match (self.drag.get_untracked(), slot) {
            (Some(Drag::Column(from)), None) => {
                (from != column).then_some(BoardEdit::MoveColumn { from, to: column })
            }
            (
                Some(Drag::Card {
                    column: from_column,
                    index: from_index,
                }),
                Some(slot),
            ) => card_insert_index(from_column, from_index, column, slot).map(|to_index| {
                BoardEdit::MoveCard {
                    from_column,
                    from_index,
                    to_column: column,
                    to_index,
                }
            }),
            _ => return,
        };
        event.prevent_default();
        event.stop_propagation();
        self.end_drag();
        if let Some(edit) = edit {
            self.apply(edit);
        }
    }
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
        <div class="kanban">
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
                                disabled=move || disabled.get() || index + 1 >= count
                                on:click=move |_| actions.apply(BoardEdit::MoveColumn { from: index, to: index + 1 })>"→"</button>
                            <button type="button" disabled=move || disabled.get()
                                on:click=move |_| {
                                    if let Some(title) = ask_single_line("Column title", &title.get_value()) {
                                        actions.apply(BoardEdit::RenameColumn { column: index, title });
                                    }
                                }>"Rename"</button>
                            <button type="button" disabled=move || disabled.get()
                                on:click=move |_| {
                                    if confirm(&format!("Delete “{}” and all its cards?", title.get_value())) {
                                        actions.apply(BoardEdit::DeleteColumn { column: index });
                                    }
                                }>"Delete"</button>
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
                        <button type="button" disabled=move || disabled.get()
                            on:click=move |_| {
                                if let Some(text) = ask_single_line("New card", "") {
                                    actions.apply(BoardEdit::AddCard { column: index, text });
                                }
                            }>"Add Card"</button>
                    </section>
                }
            }).collect_view()}
            <button class="add-column" type="button" disabled=move || disabled.get()
                on:click=move |_| {
                    if let Some(title) = ask_single_line("New column title", "") {
                        actions.apply(BoardEdit::AddColumn { title });
                    }
                }>"Add Column"</button>
        </div>
    }
}

fn card_drop_zone(actions: BoardActions, column: u32, slot: u32) -> impl IntoView {
    let target = Some((column, slot));
    view! {
        <li class="board-card-gap" aria-hidden="true"
            class:dragging=move || !actions.disabled.get() && matches!(
                actions.drag.get(),
                Some(Drag::Card { column: from_column, index: from_index })
                    if card_insert_index(from_column, from_index, column, slot).is_some()
            )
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
                    on:click=move |_| {
                        if let Some(text) = ask_single_line("Edit card", &text.get_value()) {
                            actions.apply(BoardEdit::EditCard { column, index, text });
                        }
                    }>"Edit"</button>
                <button type="button" disabled=move || disabled.get()
                    on:click=move |_| {
                        if confirm(&format!("Delete “{}”?", text.get_value())) {
                            actions.apply(BoardEdit::DeleteCard { column, index });
                        }
                    }>"Delete"</button>
                <button type="button" aria-label="Move card up"
                    disabled=move || disabled.get() || index == 0
                    on:click=move |_| move_card(column, index.saturating_sub(1))>"↑"</button>
                <button type="button" aria-label="Move card down"
                    disabled=move || disabled.get() || index + 1 >= card_count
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
