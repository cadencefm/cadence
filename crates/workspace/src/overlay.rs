//! What every overlay provides: a browser, a dialog, the palette, a text field.
//!
//! An overlay is a responder like a lens, with its own authority and its own state.
//! While it is open it is at the head of the chain.

use crate::event::{Event, Response};
use crate::responder::{Grant, Responder, Ui};
use cadence_session::Session;
use cadence_view::layout::Node;

/// Something shown over the tiles until it is done with.
pub trait Overlay: Responder {
    /// Its name in the control protocol.
    const NAME: &'static str;

    fn view(&self) -> Node;
}

/// An overlay as the workspace holds it: offered the whole session, of which it is
/// lent only the authority it named.
pub(crate) trait Open {
    fn respond(&mut self, event: &Event<'_>, session: &mut Session, ui: &mut Ui<'_>) -> Response;
    fn view(&self) -> Node;
    fn name(&self) -> &'static str;
}

impl<O> Open for O
where
    O: Overlay,
    Session: Grant<O::Session>,
{
    fn respond(&mut self, event: &Event<'_>, session: &mut Session, ui: &mut Ui<'_>) -> Response {
        Responder::respond(self, event, session.grant(), ui)
    }

    fn view(&self) -> Node {
        Overlay::view(self)
    }

    fn name(&self) -> &'static str {
        O::NAME
    }
}
