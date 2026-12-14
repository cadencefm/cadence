//! What every lens provides, and what the workspace lends it.

use cadence_model::{ParamRef, PlacementId, RackId};
use cadence_session::capability::Read;
use cadence_view::layout::Node;

use crate::event::{Event, Response};
use crate::Status;

/// What the user is working on. One per workspace; tiles that follow read it,
/// and a lens changes it when the user selects something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Subject {
    pub placement: Option<PlacementId>,
    pub rack: Option<RackId>,
}

/// The parts of the workspace a responder may touch. Tiles, other lenses and
/// overlays are not among them.
pub struct Ui<'a> {
    pub subject: &'a mut Subject,
    pub status: &'a mut Status,
    holding: &'a mut bool,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(
        subject: &'a mut Subject,
        status: &'a mut Status,
        holding: &'a mut bool,
    ) -> Self {
        Self {
            subject,
            status,
            holding,
        }
    }

    /// Go to the head of the chain: see every event first until `release`.
    /// A drag, a preview and a dialog all hold.
    pub fn hold(&mut self) {
        *self.holding = true;
    }

    pub fn release(&mut self) {
        *self.holding = false;
    }
}

/// One link in the chain. It is offered each event with the authority it
/// named, and consumes it or passes it on.
pub trait Responder {
    /// Everything this responder may do to the session. Each names its own.
    type Session: ?Sized;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response;
}

pub trait Lens: Responder {
    /// What the lens shows and how it is arranged, composed from its widgets.
    fn view(&self, session: &dyn Read, subject: &Subject) -> Node;

    /// The controls a focus-following knob addresses, in order.
    fn controls(&self, subject: &Subject) -> Vec<ParamRef>;
}
