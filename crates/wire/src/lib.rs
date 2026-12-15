//! The control protocol: what a client may ask and what it is told.
//!
//! A script, another program or an agent drives the editor the user is watching
//! through it: over standard input and output (`--stdio`), over a socket in the
//! session's folder (`--ctl`, and `cadence ctl` for a shell), or as the tools of a
//! Model Context Protocol server ([`mcp`]). A request that does something is input:
//! it enters the chain a key from the window enters, so whatever holds the head of
//! the chain answers a client exactly as it answers the user. What a client is told
//! is one projection of the session and the workspace ([`reply::state`]), the same
//! two the window draws from.
//!
//! The text of the protocol is decided here and nowhere else, and this crate takes
//! values and returns values: the connection that carries the text is the program's.
//!
//! # The text
//!
//! One JSON object on each line, each way, in UTF-8. The editor speaks first:
//!
//! ```text
//! {"protocol":"cadence","version":1}
//! ```
//!
//! A request names what it asks in `request` and may carry an `id` of the client's
//! own, an integer or a string, which the reply to it carries back as JSON-RPC's do.
//! Every non-blank line is answered, in the order the client sent them; blank lines
//! are ignored. A field the request does not have is refused, and so is a field
//! written twice.
//!
//! ```text
//! {"id":1,"request":"state"}
//! {"id":2,"request":"keys","keys":"g f f Cmd+Shift+z"}
//! {"id":3,"request":"pointer","phase":"press","x":120.0,"y":340.0,"modifiers":"Shift"}
//! {"id":4,"request":"scroll","x":120.0,"y":340.0,"dx":0.0,"dy":-40.0}
//! {"id":5,"request":"pinch","x":120.0,"y":340.0,"by":1.25}
//! {"id":6,"request":"controller","message":"note_on","note":60,"velocity":100}
//! {"id":7,"request":"run","command":"undo"}
//! {"id":8,"request":"screenshot"}
//! ```
//!
//! - **pointer**: `phase` is `press`, `move`, `release` or `cancel`; a click is a press
//!   and a release, a drag a press, moves and a release.
//! - **pointer**, **scroll**, **pinch**: `x` and `y` are in points from the top left
//!   corner of the editor, `x` to the right and `y` down, as [`reply::State::viewport`]
//!   measures it. A scroll moves what is under the point by `dx` and `dy` points; a
//!   pinch grows it by the ratio `by`, above 1 as fingers spread. `modifiers` is
//!   optional: the modifiers held, as [`keys`] writes them, `Cmd+Shift`.
//! - **keys**: the text [`keys`] describes.
//! - **controller**: `message` is `note_on` with `note` and `velocity`, `note_off`
//!   with `note`, or `control` with `number` and `value`, each a MIDI data byte.
//! - **run**: `command` is a command's name in the catalog,
//!   [`cadence_workspace::command::Spec::name`].
//! - **change**: a change to the song against the version it was made from. Its text
//!   is not written yet.
//!
//! The reply to each holds one of `state`, `stale`, `screenshot` or `fault`:
//!
//! ```text
//! {"id":1,"state":{"song":{"path":null,"revision":0,"version":1,"dirty":false,"undo":0,"redo":0,"trials":0},"transport":{"playing":false,"playhead":null},"viewport":{"width":1728.0,"height":1052.0},"tiles":[{"tile":1,"lens":"score","focused":true}],"subject":{"item":null,"rack":null},"overlays":[],"held":false,"status":null}}
//! {"id":8,"screenshot":{"width":1728,"height":1052,"points":{"width":1728.0,"height":1052.0},"png":"iVBORw0KGgo..."}}
//! {"id":9,"fault":{"kind":"unknown_field","at":"velocity"}}
//! {"fault":{"kind":"syntax","column":12}}
//! ```
//!
//! A request that was done is answered with the state after it ([`reply::State`]);
//! read it to see what the request did. A fault ([`fault::Fault`]) says what was
//! wrong and where, by name; a line whose id could not be read is answered without
//! one.
//!
//! # Bounds
//!
//! A request's line is at most [`MAX_REQUEST_LINE`] bytes, its id at most [`MAX_ID`],
//! its keys at most [`MAX_KEY_TEXT`] bytes and [`MAX_KEYS`] presses. A reply's line
//! is at most [`MAX_REPLY_LINE`] bytes, because a screenshot's PNG is at most
//! [`MAX_SCREENSHOT_BYTES`]. A number is refused unless it is finite.

mod base64;
pub mod fault;
mod json;
pub mod keys;
pub mod mcp;
pub mod reply;
pub mod request;

pub use fault::Fault;
pub use reply::{Reply, State};
pub use request::Request;

use serde::{Deserialize, Serialize};

/// The longest line a request may be, in bytes: 64 KiB. The longest request there is,
/// a sequence of [`MAX_KEYS`] presses each with every modifier, is under a fifth of
/// it.
pub const MAX_REQUEST_LINE: usize = 64 * 1024;

/// The longest text a request's id may be, in bytes.
pub const MAX_ID: usize = 128;

/// The most presses one request may make: enough for any phrase typed at once, few
/// enough that answering them is one short turn of the loop.
pub const MAX_KEYS: usize = 256;

/// The longest text of keys, in bytes: room for [`MAX_KEYS`] presses of the longest
/// name with every modifier, `Cmd+Alt+Shift+Backspace`, and the spaces between.
pub const MAX_KEY_TEXT: usize = 8 * 1024;

/// The largest screenshot a reply carries, in bytes of PNG: 32 MiB, more than a
/// screen of 3840 by 2160 pixels takes with no compression at all.
pub const MAX_SCREENSHOT_BYTES: usize = 32 << 20;

/// The longest line a reply may be, in bytes: a screenshot of
/// [`MAX_SCREENSHOT_BYTES`] written in Base64 and what is around it.
pub const MAX_REPLY_LINE: usize = MAX_SCREENSHOT_BYTES.div_ceil(3) * 4 + 1024 * 1024;

/// A client's name for one of its requests, carried back in the reply.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    Text(String),
}

/// A value as one line of JSON, without its newline.
fn line(value: &impl Serialize) -> String {
    // JSON written to memory fails only for a map whose keys are not text, or a value
    // that refuses itself; nothing this crate writes is either.
    serde_json::to_string(value).expect("every value of the protocol is JSON")
}
