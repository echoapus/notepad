use crate::{CoreError, NoteSummary, NotepadCore};

#[derive(uniffi::Record)]
pub struct TodoItem {
    pub text: String,
    pub done: bool,
    pub due: String,
}

impl From<notepad_todo::Error> for CoreError {
    fn from(error: notepad_todo::Error) -> Self {
        Self::InvalidInput {
            message: error.to_string(),
        }
    }
}

fn due_opt(due: &str) -> Option<&str> {
    (!due.is_empty()).then_some(due)
}

#[uniffi::export]
pub fn todo_parse(text: String) -> Option<Vec<TodoItem>> {
    let items = notepad_todo::parse(&text)?;
    Some(
        items
            .into_iter()
            .map(|item| TodoItem {
                text: item.text,
                done: item.done,
                due: item.due.unwrap_or_default(),
            })
            .collect(),
    )
}

#[uniffi::export]
pub fn todo_add(text: String, item_text: String, due: String) -> Result<String, CoreError> {
    Ok(notepad_todo::add(&text, &item_text, due_opt(&due))?)
}

#[uniffi::export]
pub fn todo_edit(text: String, index: u32, item_text: String) -> Result<String, CoreError> {
    Ok(notepad_todo::edit(&text, index as usize, &item_text)?)
}

#[uniffi::export]
pub fn todo_set_done(text: String, index: u32, done: bool) -> Result<String, CoreError> {
    Ok(notepad_todo::set_done(&text, index as usize, done)?)
}

#[uniffi::export]
pub fn todo_set_due(text: String, index: u32, due: String) -> Result<String, CoreError> {
    Ok(notepad_todo::set_due(&text, index as usize, due_opt(&due))?)
}

#[uniffi::export]
pub fn todo_delete(text: String, index: u32) -> Result<String, CoreError> {
    Ok(notepad_todo::delete(&text, index as usize)?)
}

#[uniffi::export]
impl NotepadCore {
    pub fn read_todos(&self) -> Result<String, CoreError> {
        let vault = self.vault()?;
        // 與同步及儲存互斥，避免讀到寫入途中的檔案。
        let _guard = vault.lock()?;
        Ok(vault.read_todos()?)
    }

    pub fn save_todos_if_unchanged(
        &self,
        text: String,
        expected: String,
    ) -> Result<String, CoreError> {
        let _sync_gate = self
            .sync_note_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let saved = self.vault()?.save_todos_if_unchanged(&text, &expected)?;
        self.notify_edited();
        Ok(saved)
    }

    pub fn create_todo_list(
        &self,
        title: String,
        notebook: String,
    ) -> Result<NoteSummary, CoreError> {
        self.create_note_with_text(title, notebook, notepad_todo::TEMPLATE)
    }

    pub fn open_daily_note(
        &self,
        date: String,
        notebook: String,
    ) -> Result<NoteSummary, CoreError> {
        let template = notepad_todo::daily_template(&date)?;
        self.open_or_create_daily_note(&date, &notebook, &template)
    }
}
