//! A rack's channel: its inserts, sends, output, ducks, fader and pan.
//!
//! A Mixer strip, a bus or return rack and a Sound Rack's panel show the same rows. Each
//! resolves its selected row to a [`ControlTarget`], and the verbs here act on that, so a row
//! answers a key the same way wherever it is shown.
use super::*;
use crate::verbs::{ObjectCommand, ObjectVerb};

impl ControlTarget {
    /// The insert, send, duck or rack this control belongs to in a rack's channel.
    pub(crate) fn channel_object(&self) -> Option<EntityRef> {
        Some(match *self {
            Self::Param(address @ (ParamRef::Out { .. } | ParamRef::Send { .. })) => {
                address.entity()
            }
            Self::Effect(id) | Self::Bypass(id) => EntityRef::Effect(id),
            Self::Duck(id) | Self::DuckDepth(id) | Self::DuckRecovery(id) => EntityRef::Duck(id),
            Self::RackOutput(id) => EntityRef::Rack(RackRef::Rack(id)),
            Self::Rack(rack) | Self::Mute(rack) | Self::Solo(rack) => EntityRef::Rack(rack),
            _ => return None,
        })
    }
}

/// The row a gesture addresses in a rack's channel. Without a control it is the whole strip.
#[derive(Clone, Debug)]
pub(crate) struct ChannelRow {
    rack: RackRef,
    control: Option<ControlTarget>,
}

impl ChannelRow {
    /// A row of a Mixer strip, which may belong to a tile that does not have focus. Without a
    /// slot it is the strip itself. A slot whose row is gone addresses nothing.
    pub(crate) fn in_mixer(
        project: &Project,
        rack: RackRef,
        slot: Option<MixerSlot>,
    ) -> Option<Self> {
        let control = match slot {
            Some(slot) => Some(workspace::mixer::control(project, rack, slot)?),
            None => None,
        };
        Some(Self { rack, control })
    }

    pub(crate) fn rack(&self) -> RackRef {
        self.rack
    }

    /// The insert, send or duck on this row, otherwise the strip.
    pub(crate) fn object(&self) -> EntityRef {
        self.control
            .as_ref()
            .and_then(ControlTarget::channel_object)
            .unwrap_or(EntityRef::Rack(self.rack))
    }

    /// What `verb` does here, or why it does nothing. A row belongs to its strip, so a verb
    /// it cannot answer itself goes to the strip. Removing is the exception.
    pub(crate) fn command(&self, verb: ObjectVerb) -> Result<ObjectCommand, &'static str> {
        let strip = EntityRef::Rack(self.rack);
        let master = self.rack == RackRef::Master;
        let object = self.object();
        match verb {
            ObjectVerb::Switch if matches!(object, EntityRef::Effect(_)) => Ok(verb.on(object)),
            ObjectVerb::Switch => Ok(verb.on(strip)),
            ObjectVerb::Solo if master => Err("Master cannot be soloed"),
            ObjectVerb::Solo => Ok(verb.on(strip)),
            ObjectVerb::Rename if master && object == strip => Err("Master cannot be renamed"),
            ObjectVerb::Rename => Ok(verb.on(object)),
            ObjectVerb::Delete if object == strip => {
                Err("Select an insert, send or duck to remove it")
            }
            ObjectVerb::Delete => Ok(verb.on(object)),
            ObjectVerb::DeleteContainer if master => Err("Master cannot be deleted"),
            ObjectVerb::DeleteContainer => Ok(verb.on(strip)),
        }
    }
}

impl App {
    /// The rack whose channel the focused lens shows.
    pub(crate) fn focused_channel(&self) -> RackRef {
        match self.detail() {
            Detail::Rack(rack) if self.deck_focused() => rack,
            _ => self.selected_rack(),
        }
    }

    /// The row selected in the focused Mixer strip or rack channel.
    fn focused_channel_row(&self) -> ChannelRow {
        ChannelRow {
            rack: self.focused_channel(),
            control: self.focused_control(),
        }
    }

    /// True when the focused control is one of its rack's channel rows, not a module's.
    pub(crate) fn channel_row_focused(&self) -> bool {
        self.focused_control()
            .is_some_and(|control| control.channel_object().is_some())
    }

    pub(crate) fn run_channel_verb(&mut self, verb: ObjectVerb) -> Result<Outcome> {
        let row = self.focused_channel_row();
        self.run_verb_on_channel_row(&row, verb)
    }

    pub(crate) fn run_verb_on_channel_row(
        &mut self,
        row: &ChannelRow,
        verb: ObjectVerb,
    ) -> Result<Outcome> {
        match row.command(verb) {
            Ok(command) => self.run_object_command(command),
            Err(reason) => {
                let offers_rack =
                    verb == ObjectVerb::Delete && row.command(ObjectVerb::DeleteContainer).is_ok();
                self.set_status(if offers_rack {
                    self.delete_container_status(reason, "rack")
                } else {
                    reason.into()
                });
                Ok(Outcome::default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::mixer::{Duck, RackSend};

    const INSERT: Id = 9_001;
    const NEXT_INSERT: Id = 9_002;
    const DUCK: Id = 9_003;

    #[derive(Clone, Copy, Debug)]
    enum Shown {
        Mixer,
        OwnChannel,
    }

    /// A voice or bus rack with two inserts, one send and one duck.
    fn channel(role: RackRole) -> (App, Id, EntityRef) {
        let mut project = Project::demo();
        let echo = project
            .racks
            .iter()
            .find(|rack| rack.role() == RackRole::Return)
            .unwrap()
            .id;
        let source_lane = project.lanes[0].id;
        let rack = project
            .racks
            .iter_mut()
            .find(|rack| rack.role() == role)
            .unwrap();
        rack.chain = vec![
            EffectDevice::from_kind_name(INSERT, "drive").unwrap(),
            EffectDevice::from_kind_name(NEXT_INSERT, "delay").unwrap(),
        ];
        rack.out.sends = vec![RackSend {
            target: echo,
            amount: 0.4,
        }];
        let id = rack.id;
        project.ducks = vec![Duck {
            id: DUCK,
            name: "Pump".into(),
            source_lane,
            target: RackRef::Rack(id),
            depth: 0.5,
            recovery_ms: 120.0,
        }];
        let app = App::new_in_memory(project, "channel.json".into()).unwrap();
        let send = EntityRef::Send {
            rack: RackRef::Rack(id),
            target: echo,
        };
        (app, id, send)
    }

    fn select(app: &mut App, rack: Id, shown: Shown, row: EntityRef) {
        let rack = RackRef::Rack(rack);
        app.apply(Action::SelectRack { rack }).unwrap();
        let shows = |target: ControlTarget| target.channel_object() == Some(row);
        match shown {
            Shown::Mixer => {
                app.open_deck(DeckKind::Mixer).unwrap();
                let slot = app
                    .mixer_slots_for(rack)
                    .into_iter()
                    .find(|&slot| {
                        workspace::mixer::control(app.project(), rack, slot).is_some_and(shows)
                    })
                    .unwrap();
                app.set_mixer_slot(slot);
            }
            Shown::OwnChannel => {
                app.open_rack(rack).unwrap();
                let cursor = app
                    .control_descriptors()
                    .into_iter()
                    .position(|control| shows(control.target))
                    .unwrap();
                app.set_control_cursor(cursor);
            }
        }
        assert_eq!(app.focused_channel_row().object(), row, "{shown:?}");
    }

    #[test]
    fn a_channel_row_answers_a_key_alike_wherever_it_is_shown() {
        for role in [RackRole::Voice, RackRole::Bus] {
            for shown in [Shown::Mixer, Shown::OwnChannel] {
                let at = format!("{role:?} in {shown:?}");
                let (mut app, rack, send) = channel(role);
                let voice = app.voice_patch(rack).cloned();

                select(&mut app, rack, shown, EntityRef::Effect(INSERT));
                app.press_keys(["q", "w"]).unwrap();
                assert!(app.effect(INSERT).unwrap().1.bypassed, "{at} menu");
                app.press_keys(["w"]).unwrap();
                assert!(!app.effect(INSERT).unwrap().1.bypassed, "{at}");
                app.press_keys(["w"]).unwrap();
                assert!(app.effect(INSERT).unwrap().1.bypassed, "{at}");
                assert!(!app.flags().rack_muted(RackRef::Rack(rack)), "{at}");
                app.press_keys(["0"]).unwrap();
                assert!(!app.effect(INSERT).unwrap().1.bypassed, "{at}");
                app.press_keys(["x"]).unwrap();
                assert!(app.effect(INSERT).is_none(), "{at}");
                assert!(app.effect(NEXT_INSERT).is_some(), "{at}");
                select(&mut app, rack, shown, EntityRef::Effect(NEXT_INSERT));
                app.press_keys(["q", "x"]).unwrap();
                assert!(app.effect(NEXT_INSERT).is_none(), "{at} menu");

                select(&mut app, rack, shown, send);
                app.press_keys(["w"]).unwrap();
                assert!(app.flags().rack_muted(RackRef::Rack(rack)), "{at}");
                app.press_keys(["r"]).unwrap();
                assert_eq!(app.value_input_view().unwrap().title, "RENAME · Rack");
                app.press_keys(["Esc", "x"]).unwrap();
                assert!(app.rack(rack).unwrap().out.sends.is_empty(), "{at}");

                select(&mut app, rack, shown, EntityRef::Duck(DUCK));
                app.press_keys(["x"]).unwrap();
                assert!(app.project().ducks.is_empty(), "{at}");

                select(&mut app, rack, shown, EntityRef::Rack(RackRef::Rack(rack)));
                let revision = app.revision();
                app.press_keys(["x"]).unwrap();
                assert_eq!(app.revision(), revision, "{at}");
                assert!(app.status().contains("deletes the rack"), "{at}");
                assert_eq!(app.voice_patch(rack), voice.as_ref(), "{at}");
            }
        }
    }

    #[test]
    fn removing_an_insert_asks_only_when_a_macro_goes_with_it() {
        for shown in [Shown::Mixer, Shown::OwnChannel] {
            let (mut app, rack, _) = channel(RackRole::Bus);
            app.apply(Action::BindMacro {
                index: 0,
                target: ParamRef::Effect {
                    device: INSERT,
                    param: EffectParam::Mix,
                },
                min: 0.0,
                max: 1.0,
            })
            .unwrap();
            select(&mut app, rack, shown, EntityRef::Effect(INSERT));
            app.press_keys(["x"]).unwrap();
            assert!(app.effect(INSERT).is_some());
            let (_, question) = app.confirm_prompt().unwrap();
            assert!(question.contains("removes 1 macro binding"), "{question}");
            app.press_keys(["Enter"]).unwrap();
            assert!(app.effect(INSERT).is_none());

            select(&mut app, rack, shown, EntityRef::Effect(NEXT_INSERT));
            app.press_keys(["x"]).unwrap();
            assert!(app.effect(NEXT_INSERT).is_none());
            assert!(app.confirm_prompt().is_none());
        }
    }
}
