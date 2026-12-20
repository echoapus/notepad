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
    let vault = state.vault.clone()?;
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

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn change_board(
    state: State<'_, AppState>,
    id: String,
    expected: String,
    edit: api::BoardEdit,
) -> Result<()> {
    write(state, move |core| {
        use api::BoardEdit::*;

        let text = expected.clone();
        let updated = match edit {
            AddColumn { title } => ffi::kanban_add_column(text, title),
            RenameColumn { column, title } => ffi::kanban_rename_column(text, column, title),
            DeleteColumn { column } => ffi::kanban_delete_column(text, column),
            MoveColumn { from, to } => ffi::kanban_move_column(text, from, to),
            AddCard { column, text: card } => ffi::kanban_add_card(text, column, card),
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
            } => ffi::kanban_move_card(text, from_column, from_index, to_column, to_index, true),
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
pub(crate) async fn resolve_board_link(
    state: State<'_, AppState>,
    href: String,
) -> Result<Option<api::NoteSummary>> {
    let vault = state.vault.clone()?;
    background(move || Ok(vault.core.resolve_note_link(href).map(Convert::convert))).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn load_todos(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<Vec<api::TodoSource>> {
    let vault = state.vault.clone()?;
    background(move || {
        let mut sources = Vec::new();
        for id in ids {
            let document = match vault.core.read_note(id) {
                Ok(document) => document,
                Err(ffi::CoreError::NotFound { .. }) => continue,
                Err(error) => return Err(core_error(error)),
            };
            if let Some(items) = ffi::todo_parse(document.text.clone()) {
                sources.push(api::TodoSource {
                    document: document.convert(),
                    items: items.into_iter().map(Convert::convert).collect(),
                });
            }
        }
        Ok(sources)
    })
    .await
}

fn todo_target(core: &ffi::NotepadCore) -> Result<String> {
    let listing = core
        .list_vault(ffi::TreeOrder::Created)
        .map_err(core_error)?;
    if let Some(note) = listing.notes.into_iter().find(|note| note.is_todo) {
        return Ok(note.id);
    }
    let note = core
        .create_todo_list("Todo".into(), String::new())
        .map_err(core_error)?;
    core.notify_edited();
    Ok(note.id)
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn prepare_todo(state: State<'_, AppState>) -> Result<()> {
    write(state, |core| todo_target(core).map(drop)).await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn add_todo(
    state: State<'_, AppState>,
    text: String,
    due: String,
    note_id: Option<String>,
) -> Result<()> {
    write(state, move |core| {
        let id = match note_id.filter(|id| {
            core.read_note(id.clone())
                .is_ok_and(|note| note.summary.is_todo)
        }) {
            Some(id) => id,
            None => todo_target(core)?,
        };
        save_todo(core, id, |current| {
            ffi::todo_add(current.into(), text.clone(), due.clone()).map_err(core_error)
        })
        .map(drop)
    })
    .await
}

fn save_todo(
    core: &ffi::NotepadCore,
    id: String,
    transform: impl Fn(&str) -> Result<String>,
) -> Result<api::TodoUndo> {
    for attempt in 0..3 {
        let before = core.read_note(id.clone()).map_err(core_error)?.text;
        let text = transform(&before)?;
        if text == before {
            return Ok(api::TodoUndo {
                id,
                after: text,
                before,
            });
        }
        match core
            .save_note_if_unchanged(id.clone(), text, before.clone())
            .map_err(core_error)
        {
            Ok(note) => {
                return Ok(api::TodoUndo {
                    id,
                    before,
                    after: note.text,
                })
            }
            Err(error) if error.kind == api::ErrorKind::Conflict && attempt < 2 => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("The final attempt returns its result")
}

fn todo_index(expected: &str, current: &str, index: u32) -> Result<u32> {
    if current == expected {
        return Ok(index);
    }
    let stale = || api::Error {
        kind: api::ErrorKind::Conflict,
        message: "This todo changed. Select it again.".into(),
    };
    let original = ffi::todo_parse(expected.into()).ok_or_else(stale)?;
    let item = original.get(index as usize).ok_or_else(stale)?;
    let matches = |candidate: &ffi::TodoItem| {
        candidate.text == item.text && candidate.done == item.done && candidate.due == item.due
    };
    if original
        .iter()
        .filter(|candidate| matches(candidate))
        .count()
        != 1
    {
        return Err(stale());
    }
    let updated = ffi::todo_parse(current.into()).ok_or_else(stale)?;
    let mut indices = updated
        .iter()
        .enumerate()
        .filter(|(_, candidate)| matches(candidate));
    let (index, _) = indices.next().ok_or_else(stale)?;
    if indices.next().is_some() {
        return Err(stale());
    }
    u32::try_from(index).map_err(|_| stale())
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn change_todo(
    state: State<'_, AppState>,
    id: String,
    expected: String,
    index: u32,
    edit: api::TodoEdit,
) -> Result<Option<api::TodoUndo>> {
    write(state, move |core| {
        let deleted = matches!(edit, api::TodoEdit::Delete);
        let saved = save_todo(core, id, |current| {
            let index = todo_index(&expected, current, index)?;
            let text = current.to_owned();
            match &edit {
                api::TodoEdit::Text { text: updated } => {
                    ffi::todo_edit(text, index, updated.clone())
                }
                api::TodoEdit::Done { done } => ffi::todo_set_done(text, index, *done),
                api::TodoEdit::Due { due } => ffi::todo_set_due(text, index, due.clone()),
                api::TodoEdit::Delete => ffi::todo_delete(text, index),
            }
            .map_err(core_error)
        })?;
        Ok(deleted.then_some(saved))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub(crate) async fn undo_todo(state: State<'_, AppState>, change: api::TodoUndo) -> Result<()> {
    write(state, move |core| {
        core.save_note_if_unchanged(change.id, change.before, change.after)
            .map(drop)
            .map_err(|error| {
                let mut error = core_error(error);
                if error.kind == api::ErrorKind::Conflict {
                    error.message =
                        "Couldn’t undo the deletion because the todo note changed.".into();
                }
                error
            })
    })
    .await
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

#[cfg(test)]
mod tests {
    use super::todo_index;

    #[test]
    fn todo_index_follows_unique_items_and_rejects_ambiguous_edits() {
        let before = "---\ntodo: true\n---\n- [ ] A\n- [ ] B\n";
        let moved = "---\ntodo: true\n---\n- [ ] B\n- [ ] A\n";
        let duplicates = "---\ntodo: true\n---\n- [ ] B\n- [ ] B\n";
        assert_eq!(todo_index(before, moved, 1).unwrap(), 0);
        assert!(todo_index(before, duplicates, 1).is_err());
    }
}
