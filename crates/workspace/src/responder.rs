//! The chain of responders.
//!
//! A responder is offered each event with the authority it named, and consumes it or
//! passes it on. Lenses, overlays and widgets are all responders. The workspace offers
//! an event to the innermost overlay, then to a tile in the middle of a gesture, then
//! to the tile the event is aimed at, and keeps what none of them took.
//!
//! What a drag, a preview or a dialog lets through while it holds the head of the
//! chain is a visible match in its own `respond`.

use crate::event::{Event, Response};
use crate::lens::Subject;
use crate::status::Status;
use cadence_session::capability::{Adjust, Read};
use cadence_session::Session;

/// One link in the chain.
pub trait Responder {
    /// Everything this responder may do to the session: a `dyn` of one capability, or
    /// of several joined by [`authority!`](crate::authority).
    type Session: ?Sized;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response;
}

/// The parts of the workspace a responder may touch. Tiles, other lenses and overlays
/// are not among them.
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

    /// Goes to the head of the chain, to see every event first until
    /// [`Ui::release`]. A drag, a preview and a dialog all hold.
    pub fn hold(&mut self) {
        *self.holding = true;
    }

    pub fn release(&mut self) {
        *self.holding = false;
    }
}

/// Lends the whole of something as one authority over it and no more.
pub trait Grant<A: ?Sized> {
    fn grant(&mut self) -> &mut A;
}

/// Names an authority over the session made of several capabilities.
///
/// ```
/// use cadence_session::capability::{Adjust, Audition};
///
/// cadence_workspace::authority! {
///     /// Turns a control and sounds the result.
///     pub TweakSession: Adjust + Audition
/// }
/// ```
#[macro_export]
macro_rules! authority {
    ($(#[$doc:meta])* $visibility:vis $name:ident: $first:ident $(+ $more:ident)*) => {
        $(#[$doc])*
        $visibility trait $name: $first $(+ $more)* {}

        impl<T: $first $(+ $more)* + ?Sized> $name for T {}

        impl $crate::responder::Grant<dyn $name> for ::cadence_session::Session {
            fn grant(&mut self) -> &mut (dyn $name + 'static) {
                self
            }
        }
    };
}

impl Grant<dyn Read> for Session {
    fn grant(&mut self) -> &mut (dyn Read + 'static) {
        self
    }
}

impl Grant<dyn Adjust> for Session {
    fn grant(&mut self) -> &mut (dyn Adjust + 'static) {
        self
    }
}
