//! The item selected in a rack, and what each verb does to it.
//!
//! A Mixer strip, a bus or return rack and a Sound Rack each show part of one rack. They all
//! resolve their selection to a [`RackItem`], so an insert, module or zone answers a key the
//! same way wherever it is shown.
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

/// One object in a rack, addressed by the pointer or a selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackItem {
    rack: RackRef,
    object: EntityRef,
    /// What turning this item on or off acts on, or why nothing does.
    switch: Result<EntityRef, &'static str>,
}

impl RackItem {
    /// `object` in `rack`. An object that is no longer there addresses nothing.
    pub(crate) fn new(project: &Project, rack: RackRef, object: EntityRef) -> Option<Self> {
        let strip = EntityRef::Rack(rack);
        let zone_of = |rack, zone| project.voice_patch(rack)?.zone(zone);
        let switch = match object {
            EntityRef::Zone { rack, zone } => zone_of(rack, zone).map(|_| Ok(object))?,
            EntityRef::Module { rack, zone, module } => {
                let module = zone_of(rack, zone)?.module(module)?;
                Ok(if module.kind.tag().is_bypassable() {
                    object
                } else {
                    strip
                })
            }
            EntityRef::Cable { rack, zone, cable } => {
                zone_of(rack, zone)?.cable(cable)?;
                Err("A cable has no bypass")
            }
            EntityRef::Effect(id) => project.device(id).map(|_| Ok(object))?,
            EntityRef::RackMod { rack, modulator } => project
                .rack_ref(rack)?
                .modulator(modulator)
                .map(|_| Ok(object))?,
            EntityRef::Rack(_)
            | EntityRef::Send { .. }
            | EntityRef::Duck(_)
            | EntityRef::RackModLink { .. }
            | EntityRef::Modulation(_) => Ok(strip),
            EntityRef::Song
            | EntityRef::Section(_)
            | EntityRef::Instance(_)
            | EntityRef::Node(_)
            | EntityRef::Lane(_)
            | EntityRef::Placement(_)
            | EntityRef::Macro(_) => return None,
        };
        Some(Self {
            rack,
            object,
            switch,
        })
    }

    /// A row of a Mixer strip, which may belong to a tile that does not have focus. Without a
    /// slot it is the strip itself. A slot whose row is gone addresses nothing.
    pub(crate) fn in_mixer(
        project: &Project,
        rack: RackRef,
        slot: Option<MixerSlot>,
    ) -> Option<Self> {
        let object = match slot {
            Some(slot) => workspace::mixer::control(project, rack, slot)?.channel_object()?,
            None => EntityRef::Rack(rack),
        };
        Self::new(project, rack, object)
    }

    /// What a Sound Rack or bus rack tile showing `ui` has selected. `row` is its selected
    /// control. An insert or modulator opened in the chain covers the rest of the lens.
    /// Otherwise the tab decides, and a tab with nothing selected addresses the rack.
    pub(crate) fn selected(
        project: &Project,
        rack: RackRef,
        ui: &RackUiState,
        row: Option<&ControlTarget>,
    ) -> Option<Self> {
        let item = |object| Self::new(project, rack, object);
        let whole = EntityRef::Rack(rack);
        match ui.chain_focus() {
            RackChainFocus::Effect(id) => return item(EntityRef::Effect(id)),
            RackChainFocus::Modulator(modulator) => {
                return item(EntityRef::RackMod { rack, modulator });
            }
            RackChainFocus::Overview | RackChainFocus::Out => {}
        }
        let channel_row = row.and_then(ControlTarget::channel_object);
        let voice = rack.id().and_then(|id| {
            let patch = project.voice_patch(id)?;
            let zone = patch.zones.get(patch.clamp_zone_index(ui.zone_cursor))?;
            Some((id, zone))
        });
        let Some((id, zone)) = voice else {
            return item(channel_row.unwrap_or(whole));
        };
        let this_zone = EntityRef::Zone {
            rack: id,
            zone: zone.id,
        };
        let module = |module| EntityRef::Module {
            rack: id,
            zone: zone.id,
            module,
        };
        item(match ui.tab {
            RackTab::Zones => channel_row.unwrap_or(this_zone),
            RackTab::Patchbay => ui
                .patchbay_cable_id
                .filter(|&cable| zone.cable(cable).is_some())
                .map(|cable| EntityRef::Cable {
                    rack: id,
                    zone: zone.id,
                    cable,
                })
                .or_else(|| ui.patchbay_module(zone).map(module))
                .unwrap_or(whole),
            RackTab::Panel => channel_row.unwrap_or_else(|| {
                if ui.kit_grid {
                    return this_zone;
                }
                match (ui.focused_module(zone), row) {
                    (Some(_), Some(ControlTarget::Param(cable @ ParamRef::Cable { .. }))) => {
                        cable.entity()
                    }
                    (Some(id), _) => module(id),
                    (None, _) => whole,
                }
            }),
        })
    }

    pub(crate) fn rack(self) -> RackRef {
        self.rack
    }

    /// The module, zone, insert or other part addressed, otherwise the rack.
    pub(crate) fn object(self) -> EntityRef {
        self.object
    }

    /// What `verb` does here, or why it does nothing. An item belongs to its rack, so a verb it
    /// cannot answer itself goes to the rack. Removing is the exception.
    pub(crate) fn command(self, verb: ObjectVerb) -> Result<ObjectCommand, &'static str> {
        let Self { rack, object, .. } = self;
        let strip = EntityRef::Rack(rack);
        let master = rack == RackRef::Master;
        match verb {
            ObjectVerb::Switch => self.switch.map(|target| verb.on(target)),
            ObjectVerb::Solo if matches!(object, EntityRef::Zone { .. }) => Ok(verb.on(object)),
            ObjectVerb::Solo if master => Err("Master cannot be soloed"),
            ObjectVerb::Solo | ObjectVerb::Audition => Ok(verb.on(strip)),
            ObjectVerb::Rename if master && object == strip => Err("Master cannot be renamed"),
            ObjectVerb::Rename if matches!(object, EntityRef::Cable { .. }) => {
                Err("A cable is named by the modules it joins")
            }
            ObjectVerb::Rename => Ok(verb.on(object)),
            ObjectVerb::Delete if object == strip => Err("Select what to remove first"),
            ObjectVerb::Delete => Ok(verb.on(object)),
            ObjectVerb::DeleteContainer if master => Err("Master cannot be deleted"),
            ObjectVerb::DeleteContainer => Ok(verb.on(strip)),
        }
    }
}

impl App {
    /// The rack item under the pointer in any lens.
    pub(crate) fn hovered_rack_item(&self) -> Option<RackItem> {
        let object = self.hover_context().entity?;
        let rack = match object {
            EntityRef::Zone { rack, .. }
            | EntityRef::Module { rack, .. }
            | EntityRef::Cable { rack, .. } => RackRef::Rack(rack),
            EntityRef::Effect(id) => self.effect(id)?.0,
            EntityRef::RackMod { rack, .. } => rack,
            EntityRef::Song
            | EntityRef::Section(_)
            | EntityRef::Instance(_)
            | EntityRef::Node(_)
            | EntityRef::Lane(_)
            | EntityRef::Placement(_)
            | EntityRef::Rack(_)
            | EntityRef::RackModLink { .. }
            | EntityRef::Send { .. }
            | EntityRef::Duck(_)
            | EntityRef::Modulation(_)
            | EntityRef::Macro(_) => return None,
        };
        RackItem::new(self.project(), rack, object)
    }

    /// The item selected in the focused Mixer strip, bus rack or Sound Rack.
    pub(crate) fn focused_rack_item(&self) -> Option<RackItem> {
        if self.mixer_canvas_focused() {
            let slot = self.mixer_ui().slot();
            return RackItem::in_mixer(self.project(), self.selected_rack(), Some(slot));
        }
        match self.detail() {
            Detail::Rack(rack) if self.deck_focused() => {
                let ui = self.workspace().rack_ui_for_target(rack).copied();
                let row = self.selected_control().map(|control| control.target);
                RackItem::selected(self.project(), rack, &ui.unwrap_or_default(), row.as_ref())
            }
            _ => None,
        }
    }

    /// Runs `verb` on the rack item under the pointer, otherwise the selected one.
    pub(crate) fn run_rack_verb(&mut self, verb: ObjectVerb) -> Option<Result<Outcome>> {
        let item = self
            .hovered_rack_item()
            .or_else(|| self.focused_rack_item())?;
        Some(self.run_verb_on_rack_item(item, verb))
    }

    pub(crate) fn run_verb_on_rack_item(
        &mut self,
        item: RackItem,
        verb: ObjectVerb,
    ) -> Result<Outcome> {
        match item.command(verb) {
            Ok(command) => self.run_object_command(command),
            Err(reason) => {
                let offers_rack =
                    verb == ObjectVerb::Delete && item.command(ObjectVerb::DeleteContainer).is_ok();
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
        assert_eq!(app.focused_rack_item().unwrap().object(), row, "{shown:?}");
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

    /// Opens a voice rack on a panel whose selected module can be bypassed and has a cable.
    fn module_panel() -> (App, Id, u16, u16, u16) {
        let (mut app, rack, _) = channel(RackRole::Voice);
        app.open_rack(RackRef::Rack(rack)).unwrap();
        let zone = app.active_rack_zone(rack).unwrap().clone();
        let (slot, module, cable) = zone
            .modules
            .iter()
            .enumerate()
            .filter(|(_, module)| module.kind.tag().is_bypassable())
            .find_map(|(slot, module)| {
                let cable = *crate::rack::module_attached_cables(&zone, module.id).first()?;
                Some((slot, module.id, cable))
            })
            .unwrap();
        app.set_rack_panel_slot(slot + 1);
        (app, rack, zone.id, module, cable)
    }

    fn module(
        app: &App,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Option<&cadence_core::rack::RackModule> {
        app.voice_patch(rack)?.zone(zone)?.module(module)
    }

    #[test]
    fn an_insert_opened_in_a_sound_rack_takes_the_keys_from_the_module_behind_it() {
        let (mut app, rack, zone, behind, _) = module_panel();
        assert!(app.set_rack_chain_focus(RackRef::Rack(rack), RackChainFocus::Effect(INSERT)));
        assert_eq!(addressed(&app), EntityRef::Effect(INSERT));
        app.press_keys(["w"]).unwrap();
        assert!(app.effect(INSERT).unwrap().1.bypassed);
        assert!(!module(&app, rack, zone, behind).unwrap().bypassed);
        app.press_keys(["x"]).unwrap();
        assert!(app.effect(INSERT).is_none());
        assert!(module(&app, rack, zone, behind).is_some());
    }

    #[test]
    fn removing_a_cable_row_leaves_its_module() {
        let (mut app, rack, zone, owner, cable) = module_panel();
        let row = app
            .control_descriptors()
            .into_iter()
            .position(|control| {
                matches!(
                    control.target,
                    ControlTarget::Param(ParamRef::Cable { cable: id, .. }) if id == cable
                )
            })
            .unwrap();
        app.set_control_cursor(row);
        app.press_keys(["x"]).unwrap();
        assert!(module(&app, rack, zone, owner).is_some());
        assert!(app
            .voice_patch(rack)
            .unwrap()
            .zone(zone)
            .unwrap()
            .cable(cable)
            .is_none());
    }

    /// The object the keys act on, checked against the menu `Q` opens and the one a right-click
    /// on the same Sound Rack opens.
    fn addressed(app: &App) -> EntityRef {
        let item = app.focused_rack_item().unwrap();
        let (menu, _) = app.radial_target_from_hover_or_focus();
        assert_eq!(
            menu,
            crate::RadialTarget::in_sound_rack(app.project(), item)
        );
        let frame = app.frame_view(&Default::default(), "test");
        let pointed = frame.decks.into_iter().find_map(|deck| match deck.view {
            crate::view::DeckView::Rack(rack) => Some(rack.menu),
            _ => None,
        });
        assert_eq!(pointed, Some(menu));
        item.object()
    }

    #[test]
    fn the_quick_page_opens_the_menu_of_the_rack_its_keys_act_on() {
        let (mut app, rack, zone, behind, _) = module_panel();
        let owner = RackRef::Rack(rack);
        app.set_rack_panel_slot(0);
        assert_eq!(addressed(&app), EntityRef::Rack(owner));
        app.press_keys(["q", "w"]).unwrap();
        assert!(app.flags().rack_muted(owner));
        app.press_keys(["w"]).unwrap();
        assert!(!app.flags().rack_muted(owner));
        assert!(!module(&app, rack, zone, behind).unwrap().bypassed);
        app.press_keys(["q", "f", "e"]).unwrap();
        assert_eq!(app.mode_name(), "PRESETS");
    }

    #[test]
    fn each_sound_rack_tab_gives_its_selection_to_every_verb() {
        let (mut app, rack, zone, id, cable) = module_panel();
        let object = EntityRef::Module {
            rack,
            zone,
            module: id,
        };
        assert_eq!(addressed(&app), object);

        app.set_rack_tab(RackTab::Patchbay);
        let owners = app.owners();
        owners
            .workspace
            .reveal_patchbay_module(owners.doc.project(), rack, zone, id);
        assert_eq!(addressed(&app), object);
        app.press_keys(["w"]).unwrap();
        assert!(module(&app, rack, zone, id).unwrap().bypassed);

        let owners = app.owners();
        owners
            .workspace
            .select_patchbay_cable(owners.doc.project(), rack, zone, cable);
        assert_eq!(addressed(&app), EntityRef::Cable { rack, zone, cable });
        let revision = app.revision();
        app.press_keys(["w"]).unwrap();
        assert_eq!(app.revision(), revision);
        assert_eq!(app.status(), "A cable has no bypass");
        app.press_keys(["x"]).unwrap();
        let patch = app.voice_patch(rack).unwrap();
        assert!(patch.zone(zone).unwrap().cable(cable).is_none());
        assert!(module(&app, rack, zone, id).is_some());
    }

    #[test]
    fn a_kit_zone_answers_alike_in_the_grid_and_the_zones_tab() {
        for grid in [true, false] {
            let mut app = App::new_in_memory(Project::demo(), "kit.json".into()).unwrap();
            let rack = app.project().voice_racks().next().unwrap().id;
            app.apply(Action::SetRackPatch {
                rack,
                patch: RackPatch::from_template(RackTemplate::SynthKit),
            })
            .unwrap();
            let zones = app.voice_patch(rack).unwrap().zones.len();
            assert!(zones > 1);
            app.open_rack(RackRef::Rack(rack)).unwrap();
            app.select_zone_index(rack, 1, None);
            if grid {
                let owners = app.owners();
                owners.workspace.toggle_kit_grid(owners.doc.project());
            } else {
                app.set_rack_tab(RackTab::Zones);
            }
            let zone = app.active_rack_zone(rack).unwrap().id;
            assert_eq!(addressed(&app), EntityRef::Zone { rack, zone });
            app.press_keys(["w", "s"]).unwrap();
            let state = app.active_rack_zone(rack).unwrap();
            assert!(state.muted && state.solo, "grid {grid}");
            assert!(app.flags().is_empty(), "grid {grid}");
            app.press_keys(["r"]).unwrap();
            assert_eq!(app.value_input_view().unwrap().title, "RENAME · Zone");
            app.press_keys(["Esc", "x"]).unwrap();
            let patch = app.voice_patch(rack).unwrap();
            assert_eq!(patch.zones.len(), zones - 1, "grid {grid}");
            assert!(patch.zone(zone).is_none(), "grid {grid}");
        }
    }

    #[test]
    fn the_sound_rack_key_opens_the_strip_selected_in_the_mixer() {
        let mut app = App::new_in_memory(Project::demo(), "strip.json".into()).unwrap();
        let on_the_score = app.lane(app.selected_lane().unwrap()).unwrap().rack;
        let other = app
            .project()
            .voice_racks()
            .map(|rack| rack.id)
            .find(|&id| id != on_the_score)
            .unwrap();
        app.press_keys(["4"]).unwrap();
        app.apply_pointer_op(crate::pointer::MixerOp::SelectMixerRack(RackRef::Rack(
            other,
        )))
        .unwrap();
        app.press_keys(["3"]).unwrap();
        assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(other)));
    }

    #[test]
    fn removing_the_insert_under_the_pointer_leaves_the_open_one_and_its_link() {
        let (app, rack, _) = channel(RackRole::Bus);
        let mut project = app.project().clone();
        let bus = project.racks.iter_mut().find(|r| r.id == rack).unwrap();
        bus.chain[0] = EffectDevice::from_kind_name(INSERT, "filter").unwrap();
        let mut app = App::new_in_memory(project, "pointed.json".into()).unwrap();
        let owner = RackRef::Rack(rack);
        app.open_rack(owner).unwrap();
        app.set_rack_chain_focus(owner, RackChainFocus::Effect(INSERT));
        let source = app
            .control_descriptors()
            .iter()
            .position(|control| control.target == ControlTarget::FilterEnvSource(INSERT))
            .unwrap();
        app.set_control_cursor(source);
        app.set_hovered_context(Some(crate::pointer::HoveredContext {
            cursor_pos: [0.0; 2],
            tile: app.focus_context().tile,
            deck: Some(DeckKind::Rack),
            entity: Some(crate::pointer::HoveredEntity::Effect {
                rack: owner,
                device_id: NEXT_INSERT,
            }),
            param: None,
            radial_target: None,
        }));
        app.press_keys(["x"]).unwrap();
        assert!(app.effect(NEXT_INSERT).is_none());
        assert!(app.effect(INSERT).is_some());
    }
}
