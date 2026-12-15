//! A control: one parameter under the hand.
//!
//! Every fader, knob and slider in every lens is this widget. A lens that shows forty
//! controls owns one of these: what is drawn comes from the song, and only the hand is
//! state.

use crate::event::{Event, Response};
use crate::responder::{Responder, Ui};
use cadence_model::address::Address;
use cadence_session::capability::{Adjust, Hand, Read};
use cadence_view::hit::Target;
use cadence_view::input::{Key, Phase};
use cadence_view::layout::{control, Node};
use cadence_view::leaf::ControlView;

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
    pub fn view(&self, address: Address, session: &dyn Read) -> Node {
        let holds = |held: &Held| held.hand.address() == address;
        let normalized = session.value(address);
        let spec = session.spec(address);
        let text = spec.as_ref().map_or_else(String::new, |spec| {
            spec.write_short(spec.denormalize(normalized))
        });
        control(ControlView {
            address,
            normalized,
            text,
            bipolar: spec.is_some_and(|spec| spec.is_bipolar()),
            held: self.held.as_ref().is_some_and(holds),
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
                    hand: session.grab(hit.address),
                    origin: hit.normalized,
                    pressed_y: pointer.at.y,
                    travel_points: hit.travel_points,
                });
                ui.hold();
            }
            (None, _) => return Response::Pass,
            (Some(held), Event::Pointer(pointer, _)) => match pointer.phase {
                Phase::Move => {
                    let travelled = (pointer.at.y - held.pressed_y) / held.travel_points;
                    let normalized = (held.origin - travelled).clamp(0.0, 1.0);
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
            (Some(held), Event::Key(key)) if key.key == Key::Escape => {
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
