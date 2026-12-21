use crate::{CoreError, NoteSummary, NotepadCore};

impl From<notepad_todo::Error> for CoreError {
    fn from(error: notepad_todo::Error) -> Self {
        Self::InvalidInput {
            message: error.to_string(),
        }
    }
}

#[uniffi::export]
impl NotepadCore {
    pub fn open_daily_note(
        &self,
        date: String,
        notebook: String,
    ) -> Result<NoteSummary, CoreError> {
        let template = notepad_todo::daily_template(&date)?;
        self.open_or_create_daily_note(&date, &notebook, &template)
    }
}
