//! The one line of feedback, and the one place a refusal is put into words.

use cadence_session::capability::FileError;
use cadence_session::song::document::Rejected;

#[derive(Default)]
pub struct Status {
    line: Option<String>,
}

impl Status {
    pub fn say(&mut self, text: impl Into<String>) {
        self.line = Some(text.into());
    }

    /// Says why a change to the song was not made.
    pub fn refuse(&mut self, why: &Rejected) {
        match why {
            Rejected::Stale => self.say("The song changed underneath this edit"),
            Rejected::Refused(_) => todo!("word each refusal of the model"),
        }
    }

    /// Says why a song was not opened or not saved.
    pub fn failed(&mut self, why: &FileError) {
        match why {
            FileError::Untitled => self.say("The song has no file yet"),
            FileError::Store(_) => todo!("word each fault of the store"),
        }
    }

    pub fn line(&self) -> Option<&str> {
        self.line.as_deref()
    }
}
