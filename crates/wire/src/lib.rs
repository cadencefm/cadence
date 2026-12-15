//! The control protocol: what a client may ask and what it is told.
//!
//! `--script`, `--stdio`, `--ctl` and MCP all speak this one vocabulary. A request that
//! does something is input: it enters the chain a key from the window enters, so
//! whatever holds the head of the chain answers a client exactly as it answers the
//! user. What a client is told is one projection of the session and the workspace, the
//! same two the window draws from.
//!
//! The text of the protocol is decided here and nowhere else: `serde` appears in this
//! crate and in the file formats.

use cadence_playback::link::ControllerEvent;
use cadence_session::capability::Read;
use cadence_session::song::document::{Change, Revision, VersionId};
use cadence_session::Session;
use cadence_view::frame::TileId;
use cadence_view::input::{KeyPress, Pinch, PointerEvent, Scroll};
use cadence_workspace::command::Command;
use cadence_workspace::lens::{LensKind, Subject};
use cadence_workspace::Workspace;
use std::path::PathBuf;

/// One thing a client asks.
pub enum Request {
    State,
    Keys(Vec<KeyPress>),
    Pointer(PointerEvent),
    Scroll(Scroll),
    Pinch(Pinch),
    Controller(ControllerEvent),
    Run(Command),
    /// A change to the song. It is refused unless the client names the recorded version
    /// of the song it was made against; a drag in flight does not make it stale.
    Change {
        expecting: VersionId,
        change: Change,
    },
    Screenshot,
}

/// The session and the workspace as a client sees them.
pub struct State {
    /// Where the song is kept, which is where a save would go.
    pub path: Option<PathBuf>,
    pub revision: Revision,
    pub version: VersionId,
    pub dirty: bool,
    pub undo_depth: usize,
    pub redo_depth: usize,
    pub trials_open: usize,
    /// Whether a gesture or an overlay is at the head of the chain.
    pub held: bool,
    pub playing: bool,
    pub subject: Subject,
    pub tiles: Vec<(TileId, LensKind)>,
    pub status: Option<String>,
}

/// What a client is told of the session and the workspace as they stand.
pub fn state(session: &Session, workspace: &Workspace) -> State {
    let document = session.document();
    State {
        path: session.path().map(Into::into),
        revision: document.revision(),
        version: document.version(),
        dirty: session.dirty(),
        undo_depth: document.undo_depth(),
        redo_depth: document.redo_depth(),
        trials_open: document.trials_open(),
        held: workspace.held(),
        playing: session.telemetry().transport.playing,
        subject: *workspace.subject(),
        tiles: workspace.tiles().collect(),
        status: workspace.status().map(Into::into),
    }
}

/// Why a line a client sent is not a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Not the protocol's syntax.
    Syntax,
    /// A request the protocol does not have.
    Unknown(String),
}

/// The request one line of the protocol asks.
pub fn decode(line: &str) -> Result<Request, Fault> {
    let _ = line;
    todo!("the protocol's text for each request")
}

/// The line of the protocol that tells a client a state.
pub fn encode(state: &State) -> String {
    let _ = state;
    todo!("the protocol's text for a state")
}
