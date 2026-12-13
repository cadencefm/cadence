//! Keyboard input state and hierarchical responder routing.
use super::*;
use crate::state::WorkspaceMode;

pub(in crate::controller) mod alt;
pub(in crate::controller) mod decks;
pub(in crate::controller) mod jam;
mod keyboard;
pub(in crate::controller) mod manipulate;
mod normal;
pub(in crate::controller) mod overlays;
mod parse;
pub(in crate::controller) mod prefixes;
pub(crate) mod responder;
pub(in crate::controller) mod route;
pub(in crate::controller) use route::KeyOrigin;
mod search;
pub use search::MaterialQuery;
pub(crate) use search::SearchInput;

pub(crate) use keyboard::{midi_note, NOTE_KEYS};
pub use parse::{format_key_stroke, normalize_shifted_key, parse_key_stroke};

mod session;
pub use session::Input;
