//! A rack's channel: its inserts, sends, output, ducks, fader and pan.
//!
//! A Mixer strip, a bus or return rack and a Sound Rack's panel show the same rows. Each
//! resolves its selected row to a [`ControlTarget`], and the verbs here act on that, so a row
//! answers a key the same way wherever it is shown.
use super::*;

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

    /// The object a channel row turns on and off: an insert, or the whole strip from its
    /// fader or pan. Sends, outputs and ducks have no switch.
    pub(crate) fn channel_switch(&self) -> Option<EntityRef> {
        match self {
            Self::RackOutput(_) => None,
            _ => self
                .channel_object()
                .filter(|object| matches!(object, EntityRef::Effect(_) | EntityRef::Rack(_))),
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

    /// The insert, send, duck or rack selected in the focused Mixer strip or rack channel.
    pub(crate) fn focused_channel_object(&self) -> Option<EntityRef> {
        self.focused_control()?.channel_object()
    }

    /// Bypasses a selected insert. Any other row of the channel mutes its strip.
    pub(crate) fn toggle_channel_switch(&mut self) -> Result<Outcome> {
        let object = self
            .focused_control()
            .and_then(|control| control.channel_switch())
            .unwrap_or(EntityRef::Rack(self.focused_channel()));
        self.toggle_entity_switch(object)
    }

    pub(crate) fn rename_channel_row(&mut self) -> Result<Outcome> {
        let object = self
            .focused_channel_object()
            .unwrap_or(EntityRef::Rack(self.focused_channel()));
        self.request_rename_entity(object)
    }

    /// Removes a selected insert, send or duck. The rack itself needs the container verb.
    pub(crate) fn remove_channel_row(&mut self) -> Result<Outcome> {
        match self.focused_channel_object() {
            Some(object @ (EntityRef::Effect(_) | EntityRef::Send { .. } | EntityRef::Duck(_))) => {
                self.request_delete_entity(object)
            }
            _ => {
                let select = "Select an insert, send or duck to remove it";
                self.set_status(match self.focused_channel() {
                    RackRef::Master => select.into(),
                    RackRef::Rack(_) => self.delete_container_status(select, "rack"),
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
        assert_eq!(app.focused_channel_object(), Some(row), "{shown:?}");
    }

    #[test]
    fn a_channel_row_answers_a_key_alike_wherever_it_is_shown() {
        for role in [RackRole::Voice, RackRole::Bus] {
            for shown in [Shown::Mixer, Shown::OwnChannel] {
                let at = format!("{role:?} in {shown:?}");
                let (mut app, rack, send) = channel(role);
                let voice = app.voice_patch(rack).cloned();

                select(&mut app, rack, shown, EntityRef::Effect(INSERT));
                app.press_keys(["w"]).unwrap();
                assert!(app.effect(INSERT).unwrap().1.bypassed, "{at}");
                assert!(!app.flags().rack_muted(RackRef::Rack(rack)), "{at}");
                app.press_keys(["0"]).unwrap();
                assert!(!app.effect(INSERT).unwrap().1.bypassed, "{at}");
                app.press_keys(["x"]).unwrap();
                assert!(app.effect(INSERT).is_none(), "{at}");
                assert!(app.effect(NEXT_INSERT).is_some(), "{at}");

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
