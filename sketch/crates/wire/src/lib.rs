//! The control protocol's vocabulary: what a client may ask and what it is
//! told. Serde derives belong on these types and nowhere deeper. `--script`,
//! `--stdio`, `--ctl` and MCP all speak this one set.
//!
//! A request that does something is input. It enters the same chain as a
//! key from the window, so whatever holds the head of the chain answers a
//! client exactly as it answers the user.

use std::path::PathBuf;

use cadence_playback::MidiEvent;
use cadence_session::capability::Read;
use cadence_session::song::document::{Change, Revision, VersionId};
use cadence_session::Session;
use cadence_view::input::{KeyPress, PointerEvent};
use cadence_workspace::command::Command;
use cadence_workspace::lens::Subject;
use cadence_workspace::Workspace;

pub enum Request {
    State,
    Keys(Vec<KeyPress>),
    Pointer(PointerEvent),
    Midi(MidiEvent),
    Run(Command),
    /// A change to the song, built by the same model function the editor
    /// calls. Refused unless the client names the recorded version of the song
    /// it was made against. A drag in flight does not make it stale.
    Change {
        expecting: VersionId,
        change: Change,
    },
    Screenshot,
}

/// One projection of the session and workspace, typed. The window draws from
/// the same two sources; there is no second assembly of state for clients.
pub struct State {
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
    pub status: Option<String>,
}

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
        playing: session.transport().playing,
        subject: *workspace.subject(),
        status: workspace.status().map(Into::into),
    }
}
