//! The preset browser: hear each preset on a rack before choosing one.

use crate::command::Command;
use crate::event::{Event, Response};
use crate::overlay::Overlay;
use crate::responder::{Responder, Ui};
use cadence_id::RackId;
use cadence_session::capability::{Audition, Author};
use cadence_session::song::document::{Rejected, Trial};
use cadence_view::input::Key;
use cadence_view::layout::{column, label, Node, Space};

crate::authority! {
    /// Browsing proposes presets and sounds them. It cannot move the transport, step
    /// through history or touch a file.
    pub BrowserSession: Author + Audition
}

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

    /// Proposes the preset under the cursor and sounds it.
    fn hear(&mut self, session: &mut dyn BrowserSession) -> Result<(), Rejected> {
        let Some(trial) = &self.trial else {
            return Err(Rejected::Stale);
        };
        let _ = (trial, self.rack, &session);
        todo!("the preset library: a preset as a change to a rack, proposed and sounded")
    }

    fn done(&mut self, session: &mut dyn BrowserSession, ui: &mut Ui<'_>) {
        session.silence();
        ui.release();
    }
}

impl Overlay for PresetBrowser {
    const NAME: &'static str = "presets";

    fn view(&self) -> Node {
        let lines = vec![label(format!("Preset {}", self.cursor))];
        column(Space::Xs, lines).padded(Space::Md).hug()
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
                Key::Char('j' | 'k') => {
                    self.cursor = match key.key {
                        Key::Char('j') => self.cursor.saturating_add(1),
                        _ => self.cursor.saturating_sub(1),
                    };
                    if let Err(why) = self.hear(session) {
                        ui.status.refuse(&why);
                    }
                }
                Key::Enter => {
                    if let Some(trial) = self.trial.take() {
                        match session.keep(trial) {
                            Ok(_) => ui.status.say("Loaded preset"),
                            Err(why) => ui.status.refuse(&why),
                        }
                    }
                    self.done(session, ui);
                }
                Key::Escape => {
                    if let Some(trial) = self.trial.take() {
                        session.cancel(trial);
                    }
                    self.done(session, ui);
                }
                _ => {}
            },
            // The transport, a controller and a client's changes carry on beneath
            // the preset being tried.
            Event::Command(Command::PlayOrStop) | Event::Controller(_) | Event::Change(_) => {
                return Response::Pass
            }
            // The browser owns every other command and the pointer while it is open.
            Event::Command(
                Command::Launch
                | Command::Mute
                | Command::BrowsePresets
                | Command::Undo
                | Command::Redo
                | Command::ZoomIn
                | Command::ZoomOut
                | Command::ZoomFit
                | Command::Save
                | Command::Quit,
            ) => ui.status.say("Keep or cancel the preset first"),
            Event::Pointer(..) | Event::Scroll(..) | Event::Pinch(..) => {}
        }
        Response::Consumed
    }
}
