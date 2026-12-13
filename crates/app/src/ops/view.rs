//! Workspace, viewport, selection, and navigation operations.
//!
//! `ViewOp` targets [`crate::Editor`] and read-only session projections.
//! It cannot mutate the authored document, suspend an active preview trial,
//! touch hardware devices, or perform host I/O.

use crate::pointer::{ViewportOp, WorkspaceOp};
use crate::{ArrangeView, Cursor, Id};
use cadence_core::arrangement_view::EventKey;
use cadence_core::mixer::RackRef;

#[derive(Clone, Debug, PartialEq)]
pub enum ViewOp {
    Workspace(WorkspaceOp),
    Viewport(ViewportOp),
    Cursor(Cursor),
    SetArrangeView { view: ArrangeView },
    SelectArrangementEvent { event: EventKey },
    InspectArrangementEvent { event: Option<EventKey> },
    SelectNode { node: Id },
    SelectLane { lane: Id },
    SelectPlacement { placement: Id },
    SelectRack { rack: RackRef },
    SelectEffect { device: Id },
    OpenLocalScope { placement: Option<Id> },
    ZoneSelect { rack: Option<Id>, zone: String },
    ZoneStep { rack: Option<Id>, delta: isize },
}

impl ViewOp {
    pub fn set_monitor(visible: bool) -> Self {
        Self::Workspace(WorkspaceOp::SetMonitor(visible))
    }

    pub fn set_deck(visible: bool) -> Self {
        Self::Workspace(WorkspaceOp::SetDeckVisible(visible))
    }

    pub fn pin_deck(pinned: bool) -> Self {
        Self::Workspace(WorkspaceOp::SetPinned(pinned))
    }
}

impl From<WorkspaceOp> for ViewOp {
    fn from(value: WorkspaceOp) -> Self {
        Self::Workspace(value)
    }
}

impl From<ViewportOp> for ViewOp {
    fn from(value: ViewportOp) -> Self {
        Self::Viewport(value)
    }
}

impl From<Cursor> for ViewOp {
    fn from(value: Cursor) -> Self {
        Self::Cursor(value)
    }
}
