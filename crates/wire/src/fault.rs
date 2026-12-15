//! Why a request was not done, as a client is told it: what was wrong and where.
//!
//! A fault names what was wrong in its `kind` and where in `at`: a field of the
//! request, and for a key in a sequence the field with the press counted from 0 in
//! brackets, as `keys[2]`. Text for a person is the client's to write.

use serde::{Deserialize, Serialize};

/// What was wrong with a line a client sent, or why what it asked could not be done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fault {
    /// The line is longer than a request may be, in bytes. Everything up to its end
    /// was read and set aside.
    LineTooLong { limit: usize },
    /// The line is not one JSON value in UTF-8. `column` is the byte of the line,
    /// counted from 1, where it stops being one.
    Syntax { column: usize },
    /// The line is JSON, but not an object.
    NotAnObject,
    /// The request needs this field.
    MissingField { at: String },
    /// No field of this name belongs to the request.
    UnknownField { at: String },
    /// The field is written more than once.
    RepeatedField { at: String },
    /// The field holds the wrong kind of value.
    WrongType { at: String, expected: Expected },
    /// The field names something the protocol does not have: a request, a phase, a
    /// message or a command.
    UnknownName { at: String },
    /// The number is not finite, or is outside what the field holds.
    OutOfRange { at: String },
    /// The text is longer than the field holds, in bytes.
    TooLong { at: String, limit: usize },
    /// The key sequence has more presses than one request may make.
    TooMany { at: String, limit: usize },
    /// The key sequence presses nothing.
    NoKeys { at: String },
    /// The press is not a character, a named key or a function key, after any
    /// modifiers.
    UnknownKey { at: String },
    /// The modifiers name one that is not `Cmd`, `Alt` or `Shift`.
    UnknownModifier { at: String },
    /// The same modifier is named twice.
    RepeatedModifier { at: String },
    /// Shift is named with a character and nothing but shift: the character shift
    /// types is written instead, `A` and not `Shift+a`.
    ShiftedCharacter { at: String },
    /// Nothing is attached that can draw, so there is no screenshot to take.
    Undrawn,
    /// What draws could not.
    Unpainted { reason: Unpainted },
    /// The picture drawn cannot be held by a PNG: it has no pixels, or not as many as
    /// its size says.
    Unencoded,
    /// The screenshot is larger than a reply may carry, in bytes of PNG.
    ScreenshotTooLarge { bytes: usize, limit: usize },
    /// The editor is answering as many clients as it takes at once.
    Full { clients: usize },
}

impl Fault {
    /// Whether a fault carries no fields beyond `kind`.
    pub(crate) const fn bare(&self) -> bool {
        match self {
            Self::NotAnObject | Self::Undrawn | Self::Unencoded => true,
            Self::LineTooLong { .. }
            | Self::Syntax { .. }
            | Self::MissingField { .. }
            | Self::UnknownField { .. }
            | Self::RepeatedField { .. }
            | Self::WrongType { .. }
            | Self::UnknownName { .. }
            | Self::OutOfRange { .. }
            | Self::TooLong { .. }
            | Self::TooMany { .. }
            | Self::NoKeys { .. }
            | Self::UnknownKey { .. }
            | Self::UnknownModifier { .. }
            | Self::RepeatedModifier { .. }
            | Self::ShiftedCharacter { .. }
            | Self::Unpainted { .. }
            | Self::ScreenshotTooLarge { .. }
            | Self::Full { .. } => false,
        }
    }
}

/// Why what draws could not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unpainted {
    /// There is no device to draw with, or it was lost and none could be had in its
    /// place.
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

/// A kind of JSON value a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expected {
    Object,
    String,
    /// A number written without a fraction or an exponent.
    Integer,
    Number,
    /// What a request's `id` is: an integer or a string.
    IntegerOrString,
}
