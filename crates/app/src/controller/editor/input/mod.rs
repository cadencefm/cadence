//! Keyboard input state and hierarchical responder routing.
use super::*;
use crate::state::WorkspaceMode;

mod alt;
mod decks;
mod jam;
mod keyboard;
mod manipulate;
mod normal;
mod overlays;
mod parse;
mod prefixes;
pub(crate) mod responder;
mod route;
pub(in crate::controller) use route::KeyOrigin;
mod search;
pub use search::MaterialQuery;
pub(crate) use search::SearchInput;

pub(crate) use keyboard::{midi_note, NOTE_KEYS};
pub use parse::{format_key_stroke, normalize_shifted_key, parse_key_stroke};

mod session;
pub use session::Input;
