use std::path::{Component, Path, PathBuf};

use notepad_kanban::Board;
use notepad_vault::{is_markdown, note_id, portable_path};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use crate::{CoreError, NoteSummary, NotepadCore};

// The input is a filesystem path. Literal percent signs and URL delimiters must round-trip.
const NOTE_LINK_PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

#[derive(uniffi::Record)]
pub struct KanbanBoard {
    pub columns: Vec<KanbanColumn>,
}

#[derive(uniffi::Record)]
pub struct KanbanColumn {
    pub title: String,
    pub cards: Vec<KanbanCard>,
}

#[derive(uniffi::Record)]
pub struct KanbanCard {
    pub text: String,
    pub done: bool,
    pub links: Vec<String>,
    pub has_details: bool,
}

impl From<notepad_kanban::Error> for CoreError {
    fn from(error: notepad_kanban::Error) -> Self {
        Self::InvalidInput {
            message: error.to_string(),
        }
    }
}

#[uniffi::export]
pub fn kanban_parse(text: String) -> Option<KanbanBoard> {
    let board = Board::parse(&text)?;
    Some(KanbanBoard {
        columns: board
            .columns
            .into_iter()
            .map(|column| KanbanColumn {
                title: column.title().to_owned(),
                cards: column
                    .cards
                    .into_iter()
                    .map(|card| KanbanCard {
                        text: card.text().to_owned(),
                        done: card.done(),
                        links: card.links(),
                        has_details: card.has_details(),
                    })
                    .collect(),
            })
            .collect(),
    })
}

fn edit_board(
    text: &str,
    edit: impl FnOnce(&mut Board<'_>) -> Result<(), notepad_kanban::Error>,
) -> Result<String, CoreError> {
    let mut board = Board::parse(text).ok_or(notepad_kanban::Error::NotBoard)?;
    edit(&mut board)?;
    Ok(board.into_text()?)
}

#[uniffi::export]
pub fn kanban_add_card(text: String, column: u32, card_text: String) -> Result<String, CoreError> {
    edit_board(&text, |board| board.add_card(column as usize, &card_text))
}

#[uniffi::export]
pub fn kanban_edit_card(
    text: String,
    column: u32,
    index: u32,
    card_text: String,
) -> Result<String, CoreError> {
    edit_board(&text, |board| {
        board.edit_card(column as usize, index as usize, &card_text)
    })
}

#[uniffi::export]
pub fn kanban_delete_card(text: String, column: u32, index: u32) -> Result<String, CoreError> {
    edit_board(&text, |board| {
        board.delete_card(column as usize, index as usize)
    })
}

#[uniffi::export]
pub fn kanban_set_card_done(
    text: String,
    column: u32,
    index: u32,
    done: bool,
) -> Result<String, CoreError> {
    edit_board(&text, |board| {
        board.set_card_done(column as usize, index as usize, done)
    })
}

#[uniffi::export]
pub fn kanban_move_card(
    text: String,
    from_column: u32,
    from_index: u32,
    to_column: u32,
    to_index: u32,
    auto_done: bool,
) -> Result<String, CoreError> {
    edit_board(&text, |board| {
        board.move_card(
            from_column as usize,
            from_index as usize,
            to_column as usize,
            to_index as usize,
            auto_done,
        )
    })
}

#[uniffi::export]
pub fn kanban_add_column(text: String, title: String) -> Result<String, CoreError> {
    let board = Board::parse(&text).ok_or(notepad_kanban::Error::NotBoard)?;
    Ok(board.add_column(&title)?)
}

#[uniffi::export]
pub fn kanban_rename_column(text: String, column: u32, title: String) -> Result<String, CoreError> {
    edit_board(&text, |board| board.rename_column(column as usize, &title))
}

#[uniffi::export]
pub fn kanban_delete_column(text: String, column: u32) -> Result<String, CoreError> {
    edit_board(&text, |board| board.delete_column(column as usize))
}

#[uniffi::export]
pub fn kanban_move_column(text: String, from: u32, to: u32) -> Result<String, CoreError> {
    edit_board(&text, |board| board.move_column(from as usize, to as usize))
}

#[uniffi::export]
impl NotepadCore {
    pub fn create_board(
        &self,
        title: String,
        notebook: String,
        columns: Vec<String>,
    ) -> Result<NoteSummary, CoreError> {
        let columns: Vec<_> = columns.iter().map(String::as_str).collect();
        let text = notepad_kanban::template(&columns)?;
        self.create_note_with_text(title, notebook, &text)
    }

    pub fn resolve_note_link(&self, href: String) -> Option<NoteSummary> {
        let href = href.strip_prefix("vault://").unwrap_or(&href);
        let href = href.split(['#', '?']).next()?;
        let decoded = percent_decode_str(href).decode_utf8().ok()?;
        if decoded.contains(['\\', ':'])
            || decoded.ends_with('/')
            || decoded.chars().any(char::is_control)
        {
            return None;
        }

        let mut path = PathBuf::new();
        for component in Path::new(decoded.as_ref()).components() {
            match component {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                _ => return None,
            }
        }
        if !is_markdown(&path) {
            return None;
        }
        let summary = self.read_note(note_id(&path).to_string()).ok()?.summary;
        (summary.path == portable_path(&path)).then_some(summary)
    }

    pub fn note_link(&self, note_id: String) -> Result<String, CoreError> {
        let summary = self.read_note(note_id)?.summary;
        let mut title = String::new();
        for ch in summary.title.chars() {
            if matches!(ch, '[' | ']' | '\\') {
                title.push('\\');
            }
            title.push(ch);
        }
        let path = utf8_percent_encode(&summary.path, NOTE_LINK_PATH);
        Ok(format!("[{title}]({path})"))
    }
}
