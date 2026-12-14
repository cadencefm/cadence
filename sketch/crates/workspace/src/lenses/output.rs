//! The Output monitor: meters for what is leaving the master.

use cadence_model::ParamRef;
use cadence_session::capability::Read;
use cadence_view::layout::{meter, Node};

use crate::event::{Event, Response};
use crate::lens::{Lens, Responder, Subject, Ui};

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
    fn view(&self, _session: &dyn Read, _subject: &Subject) -> Node {
        meter(0.0).fill(1)
    }

    fn controls(&self, _subject: &Subject) -> Vec<ParamRef> {
        Vec::new()
    }
}
