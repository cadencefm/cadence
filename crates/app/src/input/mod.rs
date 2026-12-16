//! Keyboard input state and hierarchical responder routing.
use super::*;
use crate::state::WorkspaceMode;

mod alt;
mod decks;
mod jam;
mod keyboard;
mod manipulate;
mod mixer;
mod normal;
mod overlays;
mod parse;
mod prefixes;
pub(crate) mod responder;
mod route;
mod search;
pub(crate) use search::{MaterialQuery, SearchInput};

pub(crate) use keyboard::{midi_note, NOTE_KEYS};
pub use parse::{format_key_stroke, normalize_shifted_key, parse_key_stroke};

mod session;
pub(super) use session::Input;
