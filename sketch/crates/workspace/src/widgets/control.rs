//! A control: one parameter under the hand. Every fader, knob and slider in
//! every lens is this widget. It says what a control shows and answers the
//! pointer on one. A lens that shows forty controls owns one of these: what
//! is drawn comes from the song, and only the hand is state.

use cadence_model::ParamRef;
use cadence_session::capability::{Adjust, Hand, Read};
use cadence_view::frame::ControlView;
use cadence_view::hit::Target;
use cadence_view::input::{Phase, ESCAPE};
use cadence_view::layout::{control, Node};

use crate::event::{Event, Response};
use crate::lens::{Responder, Ui};

#[derive(Default)]
pub struct Control {
    held: Option<Held>,
}

struct Held {
    hand: Hand,
    origin: f32,
    pressed_y: f32,
    travel_points: f32,
}

impl Control {
    pub fn view(&self, param: ParamRef, session: &dyn Read) -> Node {
        control(ControlView {
            param,
            normalized: session.value(param),
            held: self
                .held
                .as_ref()
                .is_some_and(|held| held.hand.param() == param),
        })
    }
}

impl Responder for Control {
    /// A control can put a hand on a parameter and nothing else.
    type Session = dyn Adjust;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        match (self.held.take(), *event) {
            (None, Event::Pointer(pointer, hits)) if pointer.phase == Phase::Press => {
                let Some(Target::Control(_, hit)) = hits.at(pointer.at).map(|entry| entry.target)
                else {
                    return Response::Pass;
                };
                self.held = Some(Held {
                    hand: session.grab(hit.param),
                    origin: hit.normalized,
                    pressed_y: pointer.at.y,
                    travel_points: hit.travel_points,
                });
                ui.hold();
            }
            (None, _) => return Response::Pass,
            (Some(held), Event::Pointer(pointer, _)) => match pointer.phase {
                Phase::Move => {
                    let normalized = (held.origin
                        - (pointer.at.y - held.pressed_y) / held.travel_points)
                        .clamp(0.0, 1.0);
                    match session.turn(&held.hand, normalized) {
                        Ok(()) => self.held = Some(held),
                        Err(why) => {
                            ui.status.refuse(&why);
                            session.withdraw(held.hand);
                            ui.release();
                        }
                    }
                }
                Phase::Release => {
                    if let Err(why) = session.let_go(held.hand) {
                        ui.status.refuse(&why);
                    }
                    ui.release();
                }
                Phase::Cancel => {
                    session.withdraw(held.hand);
                    ui.release();
                }
                Phase::Press => self.held = Some(held),
            },
            (Some(held), Event::Key(key)) if key.key == ESCAPE => {
                session.withdraw(held.hand);
                ui.release();
            }
            // Everything else carries on beneath the hand.
            (Some(held), _) => {
                self.held = Some(held);
                return Response::Pass;
            }
        }
        Response::Consumed
    }
}
