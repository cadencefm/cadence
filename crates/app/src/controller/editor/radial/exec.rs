//! Input and selection lifetime for the active radial menu.
use super::{
    RadialLeader, RadialMenuState, RadialOrigin, RadialPetal, RadialPetalKind, RadialRing,
    RadialTarget,
};
use crate::commands::performance::LiveVerb;
use crate::document::CoalesceKey;
use crate::{
    Action, App, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, Outcome, Request, StageChoice,
};
use anyhow::Result;

enum SculptEdit {
    Reset,
    Exact,
    Nudge { direction: i8, coarse: bool },
    Position(f32),
}

impl App {
    /// Inspect the active Capsule Radial state when `ActiveOverlay::Radial` is open
    /// (including when `ActiveOverlay::ValueInput` is stacked directly on top of it via `=`).
    pub fn radial(&self) -> Option<&RadialMenuState> {
        self.overlays().radial()
    }

    fn radial_mut(&mut self) -> Option<&mut RadialMenuState> {
        self.editor.overlays.radial_mut()
    }

    /// Summon the Target/Context Pie (`Q`), targeting whatever entity or parameter knob/bar
    /// is hovered under the cursor and falling back cleanly to the active deck's selection.
    pub fn open_radial_from_focus(&mut self) -> Result<Outcome> {
        let (target, origin) = self.radial_target_from_hover_or_focus();
        if self.sync_hovered_selection_for_action().is_none() {
            return Ok(Outcome::default());
        }
        self.open_radial(target, origin);
        Ok(Outcome::default())
    }

    /// Summon a global Cursor Pie (`G` Go, `T` Transport, `Z` Layout/Zoom, `V` Lens, `Alt+Enter` Stage)
    /// anchored at the current mouse cursor when present (falling back to focused deck/window center).
    pub fn open_leader_radial(&mut self, leader: RadialLeader) {
        let origin =
            self.hovered_context()
                .map_or(RadialOrigin::Keyboard, |h| RadialOrigin::Pointer {
                    x: h.cursor_pos[0],
                    y: h.cursor_pos[1],
                });
        self.open_radial(RadialTarget::Leader(leader), origin);
    }

    /// Open a Capsule Radial for an explicit [`RadialTarget`] and [`RadialOrigin`].
    pub fn open_radial(&mut self, target: RadialTarget, origin: RadialOrigin) {
        if target == RadialTarget::Leader(RadialLeader::Lens) {
            if let Some(tile_id) = self.hovered_context().and_then(|h| h.tile) {
                self.focus_tile(tile_id);
            }
        }
        let mut ring = self.build_radial_ring(target);
        ring.hover_active = matches!(origin, RadialOrigin::Keyboard);
        // If opened on a deck with an active focused parameter control row, pre-focus its petal!
        if !matches!(
            target,
            RadialTarget::Leader(_) | RadialTarget::FocusedParam { .. }
        ) {
            if let Some(focused_addr) = self.focused_automatable_control_param() {
                if let Some(idx) = ring.petals.iter().position(
                    |p| matches!(p.kind, RadialPetalKind::Sculpt { address, .. } if address == focused_addr),
                ) {
                    ring.cursor = idx;
                }
            }
        }
        let prompt = match target {
            RadialTarget::Leader(RadialLeader::Stage) => {
                "Stage · review changes before firing".into()
            }
            RadialTarget::Leader(_) => ring.title.clone(),
            _ if ring.has_sculpt_petals() => format!("{} · Drag to adjust", ring.title),
            _ => ring.title.clone(),
        };
        let state = RadialMenuState::new(target, origin, ring);
        self.editor.overlays.open_radial(state);
        self.feedback.show_radial(prompt);
    }

    pub fn close_radial(&mut self) {
        self.editor.overlays.close_radial();
        self.feedback.close_radial();
    }

    pub(in crate::controller) fn dismiss_transport_menu(&mut self) {
        use RadialLeader::*;
        if matches!(
            self.radial().and_then(RadialMenuState::leader),
            Some(Go | Transport | Window | Stage)
        ) {
            self.close_radial();
        }
    }

    pub(in crate::controller) fn close_stage_review(&mut self) {
        if self.radial().is_some_and(RadialMenuState::reviewing_stage) {
            self.close_radial();
        }
    }

    /// Pop one sub-ring up when nested (`Backspace`), or close the radial if at the root ring.
    pub fn radial_pop_or_close(&mut self) -> bool {
        let Some(menu) = self.radial_mut() else {
            return false;
        };
        if !menu.pop() {
            self.close_radial();
        }
        true
    }

    fn ring_mut(&mut self) -> Option<&mut RadialRing> {
        self.radial_mut()?.active_ring_mut()
    }

    fn radial_step_cursor(&mut self, delta: isize) {
        if let Some(ring) = self.ring_mut() {
            ring.step(delta);
        }
    }

    pub(crate) fn radial_hover_petal(&mut self, index: usize) {
        if let Some(ring) = self.ring_mut() {
            ring.select(index);
        }
    }

    pub(crate) fn radial_clear_hover(&mut self) {
        if let Some(ring) = self.ring_mut() {
            ring.hover_active = false;
        }
    }

    pub(crate) fn radial_open_petal_bind(&mut self, index: usize) -> Result<Outcome> {
        let Some((address, label)) = self
            .radial()
            .and_then(RadialMenuState::active_ring)
            .and_then(|ring| ring.petals.get(index))
            .and_then(super::RadialPetal::binding_target)
        else {
            return Ok(Outcome::default());
        };
        let child = self.build_param_bind_ring(address, label);
        let prompt = child.title.clone();
        self.radial_hover_petal(index);
        if let Some(state) = self.radial_mut() {
            state.push(child);
            self.feedback.show_radial(prompt);
        }
        Ok(Outcome::default())
    }

    pub(crate) fn radial_reset_petal_param(&mut self, index: usize) -> Result<Outcome> {
        self.edit_sculpt(Some(index), SculptEdit::Reset)
    }

    /// Unified keyboard handler for `ResponderId::Radial` across ALL Pies (`Q`, `G`, `T`, `Z`, `V`,
    /// `Right-Click`, `Stage`, and nested sub-rings) with zero forked `root_leader` tables.
    pub(crate) fn handle_radial_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }

        let in_stage = self.radial().is_some_and(RadialMenuState::reviewing_stage);
        if key.modifiers.contains(KeyModifiers::ALT) {
            if key.kind == KeyEventKind::Press
                && in_stage
                && LiveVerb::resolve(key.code) == Some(LiveVerb::Stage)
            {
                return self.apply(Action::FinishStaging {
                    choice: StageChoice::Fire,
                });
            }
            return Ok(Outcome::default());
        }

        let repeat = key.kind == KeyEventKind::Repeat;

        if key.code == crate::commands::dialog::CANCEL {
            if !repeat {
                self.close_radial();
                if in_stage {
                    self.set_status("Still staging · finish or discard the staged changes");
                }
            }
            return Ok(Outcome::default());
        }

        // Single-tap left-hand `[tag]` resolution directly against the active `RadialRing`.
        if let KeyCode::Char(c) = key.code {
            if c != ' ' {
                let matched = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .and_then(|ring| ring.match_char(c));
                if let Some(idx) = matched {
                    if repeat {
                        return Ok(Outcome::default());
                    }
                    let Some(ring) = self.ring_mut() else {
                        return Ok(Outcome::default());
                    };
                    let was_focused = ring.clamped_cursor() == idx;
                    if ring.select(idx).is_some_and(RadialPetal::is_sculpt) {
                        if was_focused {
                            return self.radial_open_petal_bind(idx);
                        }
                        return Ok(Outcome::default());
                    }
                    return self.activate_radial_petal(idx);
                }
            }
        }

        match key.code {
            crate::commands::dialog::NEXT | crate::commands::dialog::ADVANCE => {
                self.radial_step_cursor(1);
                Ok(Outcome::default())
            }
            crate::commands::dialog::PREVIOUS | crate::commands::dialog::BACK => {
                self.radial_step_cursor(-1);
                Ok(Outcome::default())
            }
            KeyCode::Right | KeyCode::Left => self.edit_sculpt(
                None,
                SculptEdit::Nudge {
                    direction: if key.code == KeyCode::Right { 1 } else { -1 },
                    coarse: key.modifiers.contains(KeyModifiers::SHIFT),
                },
            ),
            _ if repeat => Ok(Outcome::default()),
            crate::commands::dialog::RESET => self.edit_sculpt(None, SculptEdit::Reset),
            crate::commands::dialog::EXACT => self.edit_sculpt(None, SculptEdit::Exact),
            crate::commands::dialog::ACCEPT | KeyCode::Char(' ') => {
                let cursor = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .map_or(0, RadialRing::clamped_cursor);
                self.activate_radial_petal(cursor)
            }
            KeyCode::Backspace => {
                self.radial_pop_or_close();
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn scrub_radial_petal_norm(&mut self, index: usize, norm: f32) -> Result<Outcome> {
        self.edit_sculpt(Some(index), SculptEdit::Position(norm))
    }

    fn edit_sculpt(&mut self, index: Option<usize>, edit: SculptEdit) -> Result<Outcome> {
        let Some(ring) = self.ring_mut() else {
            return Ok(Outcome::default());
        };
        let petal = match index {
            Some(index) => ring.select(index),
            None => ring.focused_petal(),
        };
        let Some(petal) = petal else {
            return Ok(Outcome::default());
        };
        match petal.kind {
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled || self.param_is_disabled_in_ui(address) {
                    self.set_status("Load a sample first before adjusting sample frame bounds");
                    return Ok(Outcome::default());
                }
                match edit {
                    SculptEdit::Reset => self.reset_param_default(address),
                    SculptEdit::Exact => self.begin_param_value_input(address, String::new()),
                    SculptEdit::Nudge { direction, coarse } => {
                        self.nudge_param(address, direction, coarse, true)
                    }
                    SculptEdit::Position(norm) => {
                        let key = self.pointer_drag_session().param_key(address);
                        self.set_param_normalized_with_key(address, norm, Some(key))
                    }
                }
            }
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => match edit {
                SculptEdit::Reset => self.reset_note_sculpt_field(step, field),
                SculptEdit::Exact => self.begin_note_sculpt_value_input(node_id, step, field),
                SculptEdit::Nudge { direction, coarse } => {
                    self.nudge_note_sculpt_field(node_id, step, field, direction, coarse)
                }
                SculptEdit::Position(norm) => {
                    let key = self.pointer_drag_session().key(CoalesceKey::NoteSculpt {
                        node: node_id,
                        scope: self.scope(),
                        step,
                        field,
                    });
                    self.set_note_sculpt_field_norm(step, field, norm, key)
                }
            },
            _ => Ok(Outcome::default()),
        }
    }

    pub(crate) fn activate_radial_petal(&mut self, index: usize) -> Result<Outcome> {
        let Some(petal) = self.ring_mut().and_then(|ring| ring.select(index)) else {
            return Ok(Outcome::default());
        };
        match petal.kind.clone() {
            RadialPetalKind::SubRing { title, petals } => {
                if let Some(state) = self.radial_mut() {
                    state.push(RadialRing::new(title, None, petals));
                }
                Ok(Outcome::default())
            }
            RadialPetalKind::Sculpt { .. } | RadialPetalKind::NoteSculpt { .. } => {
                self.edit_sculpt(None, SculptEdit::Exact)
            }
            RadialPetalKind::Action { command, .. } => self.apply(Request::Radial(command)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::responder::ResponderId;
    use crate::layout::DeckKind;
    use crate::radial::{MAX_RADIAL_PETALS, RESERVED_RADIAL_TAGS};
    use crate::view::OverlayView;
    use crate::StudioCommand;
    use crate::{ChainSite, KeyStep, ParamRef, RackRef, RadialCommand};
    use cadence_core::material::Project;
    use cadence_core::mixer::OutParam;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn macro_and_take_menus_only_offer_valid_destinations() {
        let app = App::new_in_memory(Project::demo(), "destinations.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        let ring = app.build_param_bind_ring(target, "Master tone");
        assert!(ring.petals.iter().any(|petal| matches!(
            petal.kind,
            RadialPetalKind::Action {
                command: RadialCommand::MidiLearnParam { .. },
                ..
            }
        )));
        assert!(!ring.petals.iter().any(|petal|
            matches!(&petal.kind, RadialPetalKind::SubRing { petals, .. } if petals.iter().any(|child|
                matches!(child.kind,RadialPetalKind::Action {command:RadialCommand::BindParamToMacro{..},..})))));
        let take = app.build_radial_ring(RadialTarget::DeckGeneric {
            deck: DeckKind::Take,
        });
        assert!(!take.petals.iter().any(|petal| matches!(
            petal.kind,
            RadialPetalKind::Action {
                command: RadialCommand::KeepTakeSelection
                    | RadialCommand::Studio(StudioCommand::DiscardTake),
                ..
            }
        )));
    }

    fn verify_ring_invariants(ring: &RadialRing, enforce_safe_tags: bool) {
        assert!(
            ring.petals.len() <= MAX_RADIAL_PETALS,
            "ring '{}' has {} petals (> {MAX_RADIAL_PETALS})",
            ring.title,
            ring.petals.len()
        );
        let mut seen_tags = std::collections::HashSet::new();
        for p in &ring.petals {
            if let Some(tag) = p.tag {
                if enforce_safe_tags {
                    assert!(
                        !RESERVED_RADIAL_TAGS.contains(&tag),
                        "ring '{}' petal '{}' uses reserved radial tag '{tag}'",
                        ring.title,
                        p.label
                    );
                }
                assert!(
                    seen_tags.insert(tag),
                    "ring '{}' has duplicate tag '{tag}' on '{}'",
                    ring.title,
                    p.label
                );
            }
            if let RadialPetalKind::SubRing { petals, title } = &p.kind {
                let child = RadialRing::new(title.clone(), None, petals.clone());
                verify_ring_invariants(&child, enforce_safe_tags);
            }
        }
    }

    #[test]
    fn responder_stack_overlay_nesting_and_capsule_radial_grammar_invariants() {
        let mut app = App::new_in_memory(
            Project::demo(),
            PathBuf::from("/tmp/radial-invariants.json"),
        )
        .expect("init app");
        assert_eq!(app.active_responder(), ResponderId::ActiveDeck);

        // 1. Every element & leader radial ring + sub-ring respects `<= 8` petals and unique SafeTags.
        let lane_id = app.project().lanes[0].id;
        let pl_id = app.project().lanes[0].placements[0].id;
        let voice_rack = app.project().racks.iter().find(|r| r.is_voice()).unwrap();
        let rack_id = voice_rack.id;
        let zone_id = voice_rack.voice_patch().unwrap().zones[0].id;
        let mod_id = voice_rack.voice_patch().unwrap().zones[0].modules[0].id;
        let node_id = app.project().nodes[0].id;
        let rack = RackRef::Rack(app.project().racks[0].id);
        for target in [
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id: pl_id,
                start_step: 0,
            },
            RadialTarget::ArrangeLane { lane_id },
            RadialTarget::PatternStep { node_id, step: 0 },
            RadialTarget::RackModule {
                rack_id,
                zone_id,
                module_id: mod_id,
            },
            RadialTarget::RackZone { rack_id, zone_id },
            RadialTarget::MixerRack { rack },
            RadialTarget::MacroSlot { index: 0 },
            RadialTarget::Bank {
                lane_idx: 0,
                slot_idx: Some(0),
            },
            RadialTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
            RadialTarget::DeckGeneric {
                deck: DeckKind::Midi,
            },
        ] {
            let ring = app.build_radial_ring(target);
            verify_ring_invariants(&ring, true);
        }
        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
            RadialLeader::Lens,
            RadialLeader::Stage,
            RadialLeader::Interpolation,
        ] {
            let ring = app.build_radial_ring(RadialTarget::Leader(leader));
            verify_ring_invariants(&ring, false);
        }

        // 2. `Q` opens element Capsule Radial; `Left/Right` fine & `Shift+Left/Right` coarse scrub
        //    parameters without pushing/popping sub-rings; `0` resets default; `=` opens inline
        //    crown ValueInput and `Esc` returns to the radial; `Q` on a Sculpt petal opens `BIND ·`
        //    sub-ring; `Backspace` pops one ring; `Esc` cancels the whole radial.
        app.apply(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ActiveDeck);

        // `?` Help opens cleanly and returns to modeless `STUDIO` on `Esc`.
        app.press_keys(["?"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ModalSheet);
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");

        // Summon radial on Mixer strip.
        app.open_radial(RadialTarget::MixerRack { rack }, RadialOrigin::Keyboard);
        assert_eq!(app.active_responder(), ResponderId::Radial);

        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        let before_gain = app.read_param_normalized(gain_addr).unwrap();
        app.press_keys(["Left"]).unwrap();
        let fine_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(
            fine_gain < before_gain,
            "Left must fine-scrub parameter down"
        );
        app.press_keys(["Shift+Left"]).unwrap();
        let coarse_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(
            coarse_gain < fine_gain,
            "Shift+Left must coarse-scrub parameter down"
        );
        assert_eq!(
            app.radial().unwrap().depth(),
            1,
            "Left/Shift+Left must never pop or push rings"
        );

        // `0` resets to unity default (`0.0 dB`).
        app.press_keys(["0"]).unwrap();
        let reset_gain = app.read_param_native(gain_addr).unwrap();
        assert!(
            (reset_gain - 1.0).abs() < 1e-4,
            "0 must reset fader to unity"
        );

        // `=` stacks ValueInput inline on the radial crown. `Esc` returns to Radial.
        app.press_keys(["="]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ValueEntry);
        app.press_keys([KeyStep::text("-6")]).unwrap();
        let fv = app.frame_view(&AudioSnapshot::default(), "ok");
        match fv.overlay {
            Some(OverlayView::Radial(rv)) => {
                assert_eq!(rv.value_input_text.as_deref(), Some("-6"));
            }
            other => panic!("expected inline Radial crown value input, got {other:?}"),
        }
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::Radial);

        // The parameter remains editable inside its binding menu.
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 2);
        app.press_keys(["1", "e"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ValueEntry);
        app.press_keys(["Esc", "r"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 2);
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 1);

        // `Esc` cancels the entire radial and returns to modeless `STUDIO`.
        app.press_keys(["Esc"]).unwrap();
        assert!(app.radial().is_none());
        assert_eq!(app.mode_name(), "STUDIO");

        // 3. `SongProperties -> PickCycleBoundary` (`Esc` returns to `SongProperties`, not `STUDIO`!).
        app.press_keys(["Ctrl+Shift+i"]).unwrap();
        assert_eq!(app.mode_name(), "SONG PROPS");
        app.open_cycle_boundary_picker().unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.mode_name(),
            "SONG PROPS",
            "closing Picker stacked over SongProperties must return to SongProperties"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
    }

    #[test]
    fn chain_binding_menu_keeps_its_parameter_without_recursive_binding() {
        use crate::pointer::{RingOp, SheetOp};
        let mut app = App::new_in_memory(Project::demo(), "chain.json".into()).unwrap();
        let node_id = app
            .project()
            .nodes
            .iter()
            .find(|node| node.body.primary_node_param().is_some())
            .unwrap()
            .id;
        let target = RadialTarget::ChainStage {
            site: ChainSite::Node(node_id),
            node_id,
            curve_id: None,
        };
        let bindable = |app: &App| {
            app.build_radial_halo_view(&AudioSnapshot::default())
                .unwrap()
                .petals[0]
                .bindable
        };
        app.open_radial(target, RadialOrigin::Keyboard);
        assert!(bindable(&app));
        app.press_keys(["t"]).unwrap();
        assert!(!bindable(&app));
        let stamp = app.overlay_stamp().unwrap();
        app.apply_pointer_op(stamp.respond(SheetOp::Ring(RingOp::Bind { index: 0 })))
            .unwrap();
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 2);
        app.press_keys(["Backspace"]).unwrap();
        assert!(bindable(&app));
    }

    #[test]
    fn radial_focus_isolation_compose_tab_persistence_and_subring_hints() {
        use crate::layout::DeckKind;
        use crate::pointer::{HoveredContext, HoveredEntity};
        use cadence_core::material::{NodeBody, Project};
        use cadence_core::mixer::OutParam;
        use cadence_core::music::{NoteEvent, Pitch};

        let mut app =
            App::new_in_memory(Project::demo(), std::path::PathBuf::from("focus.json")).unwrap();
        let notes_id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: notes_id }).unwrap();

        // 1. Compose preset (`Arrange + Pattern + Rack`): focus Pattern while Rack
        //    is visible in its adjacent tile. Toggling `c` Phrase Bloom on Pattern and pressing `q`
        //    must open `PatternStep`, never the unfocused Instrument's `FocusedParam`.
        app.press_keys(["z", "d", "1", "2", "c"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
        assert_eq!(app.mode_name(), "COMPOSE");
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::PatternStep { node_id, .. }) if node_id == notes_id
        ));
        app.press_keys(["Esc"]).unwrap();

        // 2. Persistent `Phrase Bloom` Compose Halo across keyboard `Tab` deck switches:
        //    write a note with `w` (Step ↑), `Tab` away and back to Pattern, and verify `COMPOSE`
        //    resumes so `w` writes another continuation step instead of Mute.
        app.press_keys(["w"]).unwrap();
        let rev_after_first_note = app.revision();
        app.press_keys(["Tab", "Shift+Tab"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
        assert_eq!(app.mode_name(), "COMPOSE");
        app.press_keys(["w"]).unwrap();
        assert!(app.revision() > rev_after_first_note);

        // 3. Hovering a Mixer strip fader and pressing `q` opens `FocusedParam` (Bind Pie) for Gain.
        app.press_keys(["Esc", "4"]).unwrap();
        let rack = app.selected_rack();
        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [320.0, 260.0],
            tile: None,
            deck: Some(DeckKind::Mixer),
            entity: Some(HoveredEntity::MixerRack {
                rack,
                slot: Some(crate::MixerSlot::Fader),
            }),
            param: Some(gain_addr),
            radial_target: Some(RadialTarget::FocusedParam { address: gain_addr }),
        }));
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    param: OutParam::Gain,
                    ..
                }
            })
        ));
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 1);
        app.set_hovered_context(None);
        app.press_keys(["Esc"]).unwrap();

        // 4. Nested sub-ring inside `Go` Pie (`g -> e` More Decks) displays `← Center / R-Click` sub-ring navigation hints.
        app.press_keys(["g", "e"]).unwrap();
        assert!(app.radial().unwrap().depth() > 1);
        let hints = app.hints();
        assert!(
            hints.iter().any(|(k, _)| k == "← Center / R-Click"),
            "leader sub-ring hints must advertise ← Center / R-Click back, got {hints:?}"
        );
        app.press_keys(["Esc"]).unwrap();

        // 5. Creating a new note node and toggling `c` activates `pattern_compose`.
        app.apply(Action::CreateNode {
            name: Some("Fresh".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::note(0, Pitch::degree(1))],
            },
        })
        .unwrap();
        app.press_keys(["2", "c"]).unwrap();
        assert!(app.lenses().bloom().active());
        app.apply(Action::New { title: None }).unwrap();
        assert!(!app.lenses().bloom().active());
    }
}
