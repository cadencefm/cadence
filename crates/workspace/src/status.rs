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

    /// Says that the screen could not be drawn, and why.
    pub fn unpainted(&mut self, why: Unpainted) {
        let why = match why {
            Unpainted::Unavailable => "the graphics device was lost and no other could be opened",
            Unpainted::OutOfMemory => "the graphics device ran out of memory",
            Unpainted::Refused => "the graphics device refused it",
            Unpainted::TimedOut => "the graphics device did not finish it in time",
            Unpainted::TooLarge => "the window is larger than the graphics device draws",
        };
        self.say(format!("The screen could not be drawn: {why}"));
    }

    pub fn line(&self) -> Option<&str> {
        self.line.as_deref()
    }
}

/// Why a frame was not painted, as whatever draws reports it: the fact a client or the
/// screen is told. What the device said of it in its own words stays with whatever
/// draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unpainted {
    /// There is no device to draw with, or the device or its surface was lost and none
    /// could be had in its place.
    Unavailable,
    /// The device ran out of memory.
    OutOfMemory,
    /// The device refused the frame's work.
    Refused,
    /// The device did not finish drawing in time.
    TimedOut,
    /// The frame is larger than the device draws.
    TooLarge,
}

impl Unpainted {
    /// Every reason a frame may fail to paint, in the order defined.
    pub const ALL: [Self; 5] = [
        Self::Unavailable,
        Self::OutOfMemory,
        Self::Refused,
        Self::TimedOut,
        Self::TooLarge,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_that_was_not_painted_is_said_with_its_reason() {
        let mut status = Status::default();
        let cases = [
            (
                Unpainted::Unavailable,
                "The screen could not be drawn: the graphics device was lost and no other could be opened",
            ),
            (
                Unpainted::OutOfMemory,
                "The screen could not be drawn: the graphics device ran out of memory",
            ),
            (
                Unpainted::Refused,
                "The screen could not be drawn: the graphics device refused it",
            ),
            (
                Unpainted::TimedOut,
                "The screen could not be drawn: the graphics device did not finish it in time",
            ),
            (
                Unpainted::TooLarge,
                "The screen could not be drawn: the window is larger than the graphics device draws",
            ),
        ];
        for (why, said) in cases {
            status.unpainted(why);
            assert_eq!(status.line(), Some(said), "{why:?}");
        }
    }
}
