//! The Output lens: meters for what leaves the master.

use crate::event::{Event, Response};
use crate::lens::{Lens, Subject};
use crate::responder::{Responder, Ui};
use cadence_model::address::Address;
use cadence_session::capability::Read;
use cadence_view::layout::Node;

#[derive(Default)]
pub struct OutputLens;

impl Responder for OutputLens {
    /// It watches. It can change nothing.
    type Session = dyn Read;

    fn respond(
        &mut self,
        _event: &Event<'_>,
        _session: &mut Self::Session,
        _ui: &mut Ui<'_>,
    ) -> Response {
        Response::Pass
    }
}

impl Lens for OutputLens {
    fn view(&self, session: &dyn Read, _subject: &Subject) -> Node {
        let _ = session.telemetry();
        todo!("the master's levels, once telemetry carries them")
    }

    fn controls(&self, _subject: &Subject) -> Vec<Address> {
        Vec::new()
    }
}
