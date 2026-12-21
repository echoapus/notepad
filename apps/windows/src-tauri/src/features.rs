use notepad_ffi as ffi;
use notepad_windows_api as api;
use tauri::State;

use crate::commands::{background, Result};
use crate::convert::{core_error, Convert};
use crate::{io_error, AppState};

async fn write<T: Send + 'static>(
    state: State<'_, AppState>,
    operation: impl FnOnce(&ffi::NotepadCore) -> Result<T> + Send + 'static,
) -> Result<T> {
    let vault = state.vault()?;
    background(move || {
        let syncing = vault
            .feature_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *syncing != 0 {
            return Err(io_error("Sync is in progress. Try again when it finishes."));
        }
        operation(&vault.core)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn create_board(
    state: State<'_, AppState>,
    title: String,
    notebook: String,
    columns: Vec<String>,
) -> Result<api::NoteSummary> {
    write(state, move |core| {
        let note = core
            .create_board(title, notebook, columns)
            .map_err(core_error)?;
        core.notify_edited();
        Ok(note.convert())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn board_columns(text: String) -> Result<Option<Vec<api::KanbanColumn>>> {
    background(move || {
        Ok(ffi::kanban_parse(text)
            .map(|board| board.columns.into_iter().map(Convert::convert).collect()))
    })
    .await
}

fn add_card(
    text: String,
    column: u32,
    card: String,
    auto_done: bool,
) -> std::result::Result<String, ffi::CoreError> {
    let added = ffi::kanban_add_card(text, column, card)?;
    if !auto_done {
        return Ok(added);
    }
    match ffi::kanban_parse(added.clone()) {
        Some(board) if board.columns.len() > 1 && column as usize == board.columns.len() - 1 => {
            let index = board.columns[column as usize].cards.len().saturating_sub(1);
            ffi::kanban_set_card_done(added, column, index as u32, true)
        }
        _ => Ok(added),
    }
}

fn insert_card(
    text: String,
    column: u32,
    slot: Option<u32>,
    card: String,
    auto_done: bool,
) -> std::result::Result<String, ffi::CoreError> {
    let added = add_card(text, column, card, auto_done)?;
    let Some(slot) = slot else {
        return Ok(added);
    };
    let Some(board) = ffi::kanban_parse(added.clone()) else {
        return Ok(added);
    };
    let Some(col) = board.columns.get(column as usize) else {
        return Ok(added);
    };
    let last_index = col.cards.len().saturating_sub(1) as u32;
    let target = slot.min(last_index);
    if target < last_index {
        ffi::kanban_move_card(added, column, last_index, column, target, false)
    } else {
        Ok(added)
    }
}

fn sanitize_single_line(text: &str) -> String {
    text.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_owned()
}

fn append_card_link(existing: &str, link: &str) -> String {
    if existing.is_empty() {
        link.to_owned()
    } else {
        format!("{existing} {link}")
    }
}

#[cfg(test)]
#[test]
fn new_card_completion_follows_last_column_setting() {
    let board = "---\nkanban: true\n---\n## To Do\n\n## Done\n";
    for (column, setting, expected) in [(0, true, false), (1, true, true), (1, false, false)] {
        let text = add_card(board.into(), column, "Card".into(), setting).unwrap();
        let parsed = ffi::kanban_parse(text).unwrap();
        assert_eq!(parsed.columns[column as usize].cards[0].done, expected);
    }
    let single = "---\nkanban: true\n---\n## To Do\n";
    let text = add_card(single.into(), 0, "Card".into(), true).unwrap();
    assert!(!ffi::kanban_parse(text).unwrap().columns[0].cards[0].done);
}

#[cfg(test)]
#[test]
fn insert_card_places_card_at_requested_slot() {
    let board = "---\nkanban: true\n---\n## To Do\n\n## Done\n";
    let board = add_card(board.into(), 0, "First".into(), false).unwrap();
    let board = add_card(board, 0, "Second".into(), false).unwrap();

    let at_start = insert_card(board.clone(), 0, Some(0), "Zero".into(), false).unwrap();
    let parsed = ffi::kanban_parse(at_start).unwrap();
    let texts: Vec<_> = parsed.columns[0]
        .cards
        .iter()
        .map(|card| card.text.as_str())
        .collect();
    assert_eq!(texts, ["Zero", "First", "Second"]);

    let in_middle = insert_card(board.clone(), 0, Some(1), "Middle".into(), false).unwrap();
    let parsed = ffi::kanban_parse(in_middle).unwrap();
    let texts: Vec<_> = parsed.columns[0]
        .cards
        .iter()
        .map(|card| card.text.as_str())
        .collect();
    assert_eq!(texts, ["First", "Middle", "Second"]);

    let at_end = insert_card(board.clone(), 0, None, "End".into(), false).unwrap();
    let parsed = ffi::kanban_parse(at_end).unwrap();
    let texts: Vec<_> = parsed.columns[0]
        .cards
        .iter()
        .map(|card| card.text.as_str())
        .collect();
    assert_eq!(texts, ["First", "Second", "End"]);

    let done_board = add_card(board, 1, "Finished".into(), true).unwrap();
    let top_done = insert_card(done_board, 1, Some(0), "Top Done".into(), true).unwrap();
    let parsed = ffi::kanban_parse(top_done).unwrap();
    assert_eq!(parsed.columns[1].cards[0].text, "Top Done");
    assert!(parsed.columns[1].cards[0].done);
    assert_eq!(parsed.columns[1].cards[1].text, "Finished");
}

#[cfg(test)]
#[test]
fn sanitize_single_line_collapses_newlines_and_trims() {
    assert_eq!(sanitize_single_line("  Hello\r\nWorld\n "), "Hello World");
    assert_eq!(sanitize_single_line("  \r\n\t "), "");
}

#[cfg(test)]
#[test]
fn append_card_link_preserves_done_and_continuation_lines() {
    assert_eq!(append_card_link("", "[Spec](spec.md)"), "[Spec](spec.md)");

    let board = "---\nkanban: true\n---\n## To Do\n- [x] Ship release\n  continuation line\n";
    let parsed = ffi::kanban_parse(board.into()).unwrap();
    let updated_text = append_card_link(&parsed.columns[0].cards[0].text, "[Spec](spec.md)");
    let updated = ffi::kanban_edit_card(board.into(), 0, 0, updated_text).unwrap();
    let reparsed = ffi::kanban_parse(updated.clone()).unwrap();
    assert!(reparsed.columns[0].cards[0].done);
    assert_eq!(
        reparsed.columns[0].cards[0].text,
        "Ship release [Spec](spec.md)"
    );
    assert!(updated.contains("  continuation line"));
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn change_board(
    state: State<'_, AppState>,
    id: String,
    expected: String,
    edit: api::BoardEdit,
    auto_done: bool,
) -> Result<()> {
    write(state, move |core| {
        use api::BoardEdit::*;

        let text = expected.clone();
        let updated = match edit {
            AddColumn { title } => ffi::kanban_add_column(text, title),
            RenameColumn { column, title } => ffi::kanban_rename_column(text, column, title),
            DeleteColumn { column } => ffi::kanban_delete_column(text, column),
            MoveColumn { from, to } => ffi::kanban_move_column(text, from, to),
            AddCard { column, text: card } => add_card(text, column, card, auto_done),
            EditCard {
                column,
                index,
                text: card,
            } => ffi::kanban_edit_card(text, column, index, card),
            DeleteCard { column, index } => ffi::kanban_delete_card(text, column, index),
            SetCardDone {
                column,
                index,
                done,
            } => ffi::kanban_set_card_done(text, column, index, done),
            MoveCard {
                from_column,
                from_index,
                to_column,
                to_index,
            } => ffi::kanban_move_card(
                text,
                from_column,
                from_index,
                to_column,
                to_index,
                auto_done,
            ),
        }
        .map_err(core_error)?;
        if updated != expected {
            core.save_note_if_unchanged(id, updated, expected)
                .map_err(core_error)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn add_note_card(
    state: State<'_, AppState>,
    id: String,
    expected: String,
    note_id: String,
    column: u32,
    slot: Option<u32>,
    auto_done: bool,
) -> Result<()> {
    if id == note_id {
        return Ok(());
    }
    write(state, move |core| {
        let link = core.note_link(note_id).map_err(core_error)?;
        let updated =
            insert_card(expected.clone(), column, slot, link, auto_done).map_err(core_error)?;
        if updated != expected {
            core.save_note_if_unchanged(id, updated, expected)
                .map_err(core_error)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn create_linked_note_card(
    state: State<'_, AppState>,
    id: String,
    expected: String,
    column: u32,
    index: u32,
    title: String,
) -> Result<()> {
    let title = sanitize_single_line(&title);
    if title.is_empty() {
        return Ok(());
    }
    write(state, move |core| {
        let board_note = core.read_note(id.clone()).map_err(core_error)?;
        if board_note.text != expected {
            return Err(io_error("This board has changed. Try again."));
        }
        let card_text = ffi::kanban_parse(board_note.text)
            .and_then(|board| {
                board
                    .columns
                    .get(column as usize)
                    .and_then(|col| col.cards.get(index as usize))
                    .map(|card| card.text.clone())
            })
            .ok_or_else(|| io_error("This board has changed. Try again."))?;
        let note = core
            .create_note(title, board_note.summary.notebook)
            .map_err(core_error)?;
        core.notify_edited();
        let note_title = note.title;
        let attach_failed = || {
            io_error(format!(
                "Created note “{note_title}”, but could not attach it to the card."
            ))
        };
        let link = core.note_link(note.id).map_err(|_| attach_failed())?;
        let updated_card = append_card_link(&card_text, &link);
        let updated = ffi::kanban_edit_card(expected.clone(), column, index, updated_card)
            .map_err(|_| attach_failed())?;
        if updated != expected {
            core.save_note_if_unchanged(id, updated, expected)
                .map_err(|_| attach_failed())?;
        }
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn resolve_board_link(
    state: State<'_, AppState>,
    href: String,
) -> Result<Option<api::NoteSummary>> {
    let vault = state.vault()?;
    background(move || Ok(vault.core.resolve_note_link(href).map(Convert::convert))).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn daily_note(
    state: State<'_, AppState>,
    date: String,
) -> Result<api::NoteSummary> {
    write(state, move |core| {
        let existed = core
            .list_vault(ffi::TreeOrder::Created)
            .map_err(core_error)?
            .notes
            .iter()
            .any(|note| note.daily == date);
        let note = core
            .open_daily_note(date, String::new())
            .map_err(core_error)?;
        if !existed {
            core.notify_edited();
        }
        Ok(note.convert())
    })
    .await
}
