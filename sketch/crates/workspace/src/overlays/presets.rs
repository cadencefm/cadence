//! The preset browser: hear each preset on a rack before choosing one.
//! While it is open it is the head of the chain.

use cadence_model::{Edit, RackId, Scope};
use cadence_session::capability::{Audition, Author};
use cadence_session::song::document::{Change, Rejected, Trial};
use cadence_view::input::{ENTER, ESCAPE};
use cadence_view::layout::{column, label, Node, Space};

use crate::command::Command;
use crate::event::{Event, Response};
use crate::lens::{Responder, Ui};

/// Browsing proposes presets and sounds them. It cannot move the transport,
/// step through history or touch a file.
pub trait BrowserSession: Author + Audition {}
impl<T: Author + Audition + ?Sized> BrowserSession for T {}

pub struct PresetBrowser {
    rack: RackId,
    cursor: u32,
    /// The song is as it was until a preset is kept.
    trial: Option<Trial>,
}

impl PresetBrowser {
    pub fn open(rack: RackId, session: &mut dyn BrowserSession) -> Result<Self, Rejected> {
        let mut browser = Self {
            rack,
            cursor: 0,
            trial: Some(session.open_trial()),
        };
        browser.hear(session)?;
        Ok(browser)
    }

    pub fn view(&self) -> Node {
        column(Space::Xs, vec![label(format!("Preset {}", self.cursor))])
            .padded(Space::Md)
            .hug()
    }

    fn hear(&mut self, session: &mut dyn BrowserSession) -> Result<(), Rejected> {
        let Some(trial) = &self.trial else {
            return Err(Rejected::Stale);
        };
        let preset = Change {
            edits: vec![Edit::LoadPreset {
                rack: self.rack,
                preset: self.cursor,
            }],
            scope: Scope::Source,
        };
        session.propose(trial, preset)?;
        session.audition(self.rack, 60);
        Ok(())
    }
}

impl Responder for PresetBrowser {
    type Session = dyn BrowserSession;

    fn respond(
        &mut self,
        event: &Event<'_>,
        session: &mut Self::Session,
        ui: &mut Ui<'_>,
    ) -> Response {
        match *event {
            Event::Key(key) => match key.key {
                'j' | 'k' => {
                    self.cursor = match key.key {
                        'j' => self.cursor + 1,
                        _ => self.cursor.saturating_sub(1),
                    };
                    if let Err(why) = self.hear(session) {
                        ui.status.refuse(&why);
                    }
                }
                ENTER => {
                    if let Some(trial) = self.trial.take() {
                        match session.keep(trial) {
                            Ok(_) => ui.status.say("Loaded preset"),
                            Err(why) => ui.status.refuse(&why),
                        }
                    }
                    session.silence();
                    ui.release();
                }
                ESCAPE => {
                    if let Some(trial) = self.trial.take() {
                        session.cancel(trial);
                    }
                    session.silence();
                    ui.release();
                }
                _ => {}
            },
            // The transport, the controller and a client's changes carry on
            // beneath the preset being tried.
            Event::Command(Command::PlayOrStop) | Event::Midi(_) | Event::Change(_) => {
                return Response::Pass
            }
            // The browser owns the keyboard and the pointer while it is open.
            Event::Command(_) => ui.status.say("Keep or cancel the preset first"),
            Event::Pointer(..) => {}
        }
        Response::Consumed
    }
}
