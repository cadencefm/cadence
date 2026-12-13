//! Ring navigation and musical gestures for the active menu.
use super::*;
use crate::commands::performance::LiveVerb;
use crate::controller::dispatch::SelectionEdit;
use crate::editing::{NoteEdit, StepEdit, VoiceEdit};
use crate::pointer::RingOp;
use crate::{HandGesture, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, OverlayStack};

/// Narrow outcome of keyboard, ring, or scrub interaction inside a radial menu.
pub(in crate::controller) enum RadialOutcome {
    Done,
    Message(String),
    Dismiss,
    FireStage,
    BindRing(ParamRef, String),
    Petal(RadialCommand),
    OpenParameter(ParamRef),
    NoteEntry(Id, usize, NoteSculptField),
    Hand(HandGesture),
    Select(SelectionEdit),
}

impl Menu<'_> {
    pub(in crate::controller) fn start(
        &self,
        target: RadialTarget,
        origin: RadialOrigin,
    ) -> (RadialMenuState, String) {
        let mut ring = self.build_radial_ring(target);
        ring.hover_active = matches!(origin, RadialOrigin::Keyboard);
        // If opened on a deck with an active focused parameter control row, pre-focus its petal!
        if !matches!(
            target,
            RadialTarget::Leader(_) | RadialTarget::FocusedParam { .. }
        ) {
            if let Some(focused_addr) = self.controls().focused_automatable_control_param() {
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

        (state, prompt)
    }
}

#[derive(Clone, Copy)]
enum Sculpt {
    Exact,
    Reset,
    Position(f32),
    Nudge { direction: i8, coarse: bool },
}

impl OverlayStack {
    pub(in crate::controller::editor) fn radial_key(&mut self, key: KeyEvent) -> RadialOutcome {
        use crate::commands::dialog;
        let Some(menu) = self.radial() else {
            return RadialOutcome::Done;
        };
        let stage = menu.reviewing_stage();
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return RadialOutcome::Done;
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return if key.kind == KeyEventKind::Press
                && stage
                && LiveVerb::resolve(key.code) == Some(LiveVerb::Stage)
            {
                RadialOutcome::FireStage
            } else {
                RadialOutcome::Done
            };
        }
        let Some(ring) = menu.active_ring() else {
            return RadialOutcome::Done;
        };
        let repeat = key.kind == KeyEventKind::Repeat;
        let cursor = ring.clamped_cursor();
        if let KeyCode::Char(c) = key.code {
            if let Some(index) = ring.match_char(c).filter(|_| c != ' ') {
                if repeat {
                    return RadialOutcome::Done;
                }
                let op = if ring.petals.get(index).is_some_and(RadialPetal::is_sculpt) {
                    if cursor == index {
                        RingOp::Bind { index }
                    } else {
                        RingOp::Hover { index }
                    }
                } else {
                    RingOp::Activate { index }
                };
                return self.ring_gesture(op);
            }
        }
        let choice = match key.code {
            dialog::NEXT | dialog::ADVANCE => {
                if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
                    ring.step(1)
                }
                return RadialOutcome::Done;
            }
            dialog::PREVIOUS | dialog::BACK => {
                if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
                    ring.step(-1)
                }
                return RadialOutcome::Done;
            }
            KeyCode::Right | KeyCode::Left => {
                return self.sculpt(
                    None,
                    Sculpt::Nudge {
                        direction: if key.code == KeyCode::Right { 1 } else { -1 },
                        coarse: key.modifiers.contains(KeyModifiers::SHIFT),
                    },
                )
            }
            _ if repeat => return RadialOutcome::Done,
            dialog::CANCEL => RingOp::Close,
            dialog::RESET => return self.sculpt(None, Sculpt::Reset),
            dialog::EXACT => return self.sculpt(None, Sculpt::Exact),
            dialog::ACCEPT | KeyCode::Char(' ') => RingOp::Activate { index: cursor },
            KeyCode::Backspace => RingOp::Back,
            _ => return RadialOutcome::Done,
        };
        self.ring_gesture(choice)
    }

    pub(in crate::controller) fn ring_gesture(&mut self, gesture: RingOp) -> RadialOutcome {
        let Some(menu) = self.radial_mut() else {
            return RadialOutcome::Done;
        };
        if gesture == RingOp::Back && menu.pop() {
            return RadialOutcome::Done;
        }
        let Some(ring) = menu.active_ring_mut() else {
            return RadialOutcome::Done;
        };
        match gesture {
            RingOp::Hover { index } => {
                ring.select(index);
                RadialOutcome::Done
            }
            RingOp::ClearHover => {
                ring.hover_active = false;
                RadialOutcome::Done
            }
            RingOp::Back | RingOp::Close => RadialOutcome::Dismiss,
            RingOp::Reset { index } => self.sculpt(Some(index), Sculpt::Reset),
            RingOp::Bind { index } => ring
                .select(index)
                .and_then(RadialPetal::binding_target)
                .map_or(RadialOutcome::Done, |(address, label)| {
                    RadialOutcome::BindRing(address, label.to_owned())
                }),
            RingOp::Activate { index } => {
                let Some(petal) = ring.select(index) else {
                    return RadialOutcome::Done;
                };
                match &petal.kind {
                    RadialPetalKind::SubRing { title, petals } => {
                        let child = RadialRing::new(title.clone(), None, petals.clone());
                        menu.push(child);
                        RadialOutcome::Done
                    }
                    RadialPetalKind::Sculpt { .. } | RadialPetalKind::NoteSculpt { .. } => {
                        self.sculpt(None, Sculpt::Exact)
                    }
                    RadialPetalKind::Action { command, .. } => {
                        RadialOutcome::Petal(command.clone())
                    }
                }
            }
        }
    }
    pub(in crate::controller::editor) fn scrub(
        &mut self,
        index: usize,
        norm: f32,
    ) -> RadialOutcome {
        self.sculpt(Some(index), Sculpt::Position(norm))
    }
    fn sculpt(&mut self, index: Option<usize>, edit: Sculpt) -> RadialOutcome {
        let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
            return RadialOutcome::Done;
        };
        let Some(petal) = (match index {
            Some(i) => ring.select(i),
            None => ring.focused_petal(),
        }) else {
            return RadialOutcome::Done;
        };
        match petal.kind {
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled {
                    return RadialOutcome::Message(
                        "Load a sample first before adjusting sample frame bounds".into(),
                    );
                }
                match edit {
                    Sculpt::Reset => RadialOutcome::Hand(HandGesture::Reset(address)),
                    Sculpt::Exact => RadialOutcome::OpenParameter(address),
                    Sculpt::Position(norm) => {
                        RadialOutcome::Hand(HandGesture::Position(address, norm))
                    }
                    Sculpt::Nudge { direction, coarse } => {
                        RadialOutcome::Hand(HandGesture::Nudge {
                            address,
                            direction,
                            coarse,
                            repeat: true,
                        })
                    }
                }
            }
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => {
                let edit = match edit {
                    Sculpt::Exact => return RadialOutcome::NoteEntry(node_id, step, field),
                    Sculpt::Reset => NoteEdit::Reset,
                    Sculpt::Nudge { direction, coarse } => NoteEdit::Nudge { direction, coarse },
                    Sculpt::Position(value) => NoteEdit::Position(value),
                };
                RadialOutcome::Select(SelectionEdit::Step {
                    node: node_id,
                    step,
                    change: StepEdit::Voice(VoiceEdit::Sculpt(field, edit)),
                })
            }
            _ => RadialOutcome::Done,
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
    use crate::App;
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
        let ring = app
            .commands()
            .menu()
            .build_param_bind_ring(target, "Master tone");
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
        let take = app
            .commands()
            .menu()
            .build_radial_ring(RadialTarget::DeckGeneric {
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
        assert_eq!(app.bindings().responder(), ResponderId::ActiveDeck);

        // 1. Every element & leader radial ring + sub-ring respects `<= 8` petals and unique SafeTags.
        let lane_id = app.document().project().lanes[0].id;
        let pl_id = app.document().project().lanes[0].placements[0].id;
        let voice_rack = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.is_voice())
            .unwrap();
        let rack_id = voice_rack.id;
        let zone_id = voice_rack.voice_patch().unwrap().first_zone().id();
        let mod_id = voice_rack.voice_patch().unwrap().first_zone().modules()[0].id;
        let node_id = app.document().project().nodes[0].id;
        let rack = RackRef::Rack(app.document().project().racks[0].id);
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
            let ring = app.commands().menu().build_radial_ring(target);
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
            let ring = app
                .commands()
                .menu()
                .build_radial_ring(RadialTarget::Leader(leader));
            verify_ring_invariants(&ring, false);
        }

        // 2. `Q` opens element Capsule Radial; `Left/Right` fine & `Shift+Left/Right` coarse scrub
        //    parameters without pushing/popping sub-rings; `0` resets default; `=` opens inline
        //    crown ValueInput and `Esc` returns to the radial; `Q` on a Sculpt petal opens `BIND ·`
        //    sub-ring; `Backspace` pops one ring; `Esc` cancels the whole radial.
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::ActiveDeck);

        // `?` Help opens cleanly and returns to modeless `STUDIO` on `Esc`.
        app.press_keys(["?"]).unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::ModalSheet);
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");

        // Summon radial on Mixer strip.
        app.open_menu(RadialTarget::MixerRack { rack }, RadialOrigin::Keyboard)
            .unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::Radial);

        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        let before_gain = app.parameters().read_param_normalized(gain_addr).unwrap();
        app.press_keys(["Left"]).unwrap();
        let fine_gain = app.parameters().read_param_normalized(gain_addr).unwrap();
        assert!(
            fine_gain < before_gain,
            "Left must fine-scrub parameter down"
        );
        app.press_keys(["Shift+Left"]).unwrap();
        let coarse_gain = app.parameters().read_param_normalized(gain_addr).unwrap();
        assert!(
            coarse_gain < fine_gain,
            "Shift+Left must coarse-scrub parameter down"
        );
        assert_eq!(
            app.editor().overlays().radial().unwrap().depth(),
            1,
            "Left/Shift+Left must never pop or push rings"
        );

        // `0` resets to unity default (`0.0 dB`).
        app.press_keys(["0"]).unwrap();
        let reset_gain = app.parameters().read_param_native(gain_addr).unwrap();
        assert!(
            (reset_gain - 1.0).abs() < 1e-4,
            "0 must reset fader to unity"
        );

        // `=` stacks ValueInput inline on the radial crown. `Esc` returns to Radial.
        app.press_keys(["="]).unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::ValueEntry);
        app.press_keys([KeyStep::text("-6")]).unwrap();
        let fv = app.frame_view(&AudioSnapshot::default(), "ok");
        match fv.overlay {
            Some(OverlayView::Radial(rv)) => {
                assert_eq!(rv.value_input_text.as_deref(), Some("-6"));
            }
            other => panic!("expected inline Radial crown value input, got {other:?}"),
        }
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::Radial);

        // The parameter remains editable inside its binding menu.
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
        app.press_keys(["1", "e"]).unwrap();
        assert_eq!(app.bindings().responder(), ResponderId::ValueEntry);
        app.press_keys(["Esc", "r"]).unwrap();
        assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);

        // `Esc` cancels the entire radial and returns to modeless `STUDIO`.
        app.press_keys(["Esc"]).unwrap();
        assert!(app.editor().overlays().radial().is_none());
        assert_eq!(app.bindings().mode_name(), "STUDIO");

        // 3. `SongProperties -> PickCycleBoundary` (`Esc` returns to `SongProperties`, not `STUDIO`!).
        app.press_keys(["Ctrl+Shift+i"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "SONG PROPS");
        let launch = crate::SongPropRow::ALL
            .iter()
            .position(|row| *row == crate::SongPropRow::LaunchQuantize)
            .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::SelectRow(launch)),
        )
        .unwrap();
        app.press_key("c").unwrap();
        assert_eq!(app.bindings().mode_name(), "PICK");
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.bindings().mode_name(),
            "SONG PROPS",
            "closing Picker stacked over SongProperties must return to SongProperties"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
    }

    #[test]
    fn chain_binding_menu_keeps_its_parameter_without_recursive_binding() {
        use crate::pointer::{RingOp, SheetOp};
        let mut app = App::new_in_memory(Project::demo(), "chain.json".into()).unwrap();
        let node_id = app
            .document()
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
            app.projection(&Default::default())
                .build_radial_halo_view(&AudioSnapshot::default())
                .unwrap()
                .petals[0]
                .bindable
        };
        app.open_menu(target, RadialOrigin::Keyboard).unwrap();
        assert!(bindable(&app));
        app.press_keys(["t"]).unwrap();
        assert!(!bindable(&app));
        let stamp = app.overlay_stamp().unwrap();
        app.pointer_overlay(stamp.respond(SheetOp::Ring(RingOp::Bind { index: 0 })))
            .unwrap();
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.editor().overlays().radial().unwrap().depth(), 2);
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
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.view(crate::ViewOp::SelectNode { node: notes_id })
            .unwrap();

        // 1. Compose preset (`Arrange + Pattern + Rack`): focus Pattern while Rack
        //    is visible in its adjacent tile. Toggling `c` Phrase Bloom on Pattern and pressing `q`
        //    must open `PatternStep`, never the unfocused Instrument's `FocusedParam`.
        app.press_keys(["z", "d", "1", "2", "c"]).unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Pattern)
        );
        assert_eq!(app.bindings().mode_name(), "COMPOSE");
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.editor().overlays().radial().map(|r| r.target),
            Some(RadialTarget::PatternStep { node_id, .. }) if node_id == notes_id
        ));
        app.press_keys(["Esc"]).unwrap();

        // 2. Persistent `Phrase Bloom` Compose Halo across keyboard `Tab` deck switches:
        //    write a note with `w` (Step ↑), `Tab` away and back to Pattern, and verify `COMPOSE`
        //    resumes so `w` writes another continuation step instead of Mute.
        app.press_keys(["w"]).unwrap();
        let rev_after_first_note = app.document().revision();
        app.press_keys(["Tab", "Shift+Tab"]).unwrap();
        assert_eq!(
            app.editor().workspace().focused_deck_kind(),
            Some(DeckKind::Pattern)
        );
        assert_eq!(app.bindings().mode_name(), "COMPOSE");
        app.press_keys(["w"]).unwrap();
        assert!(app.document().revision() > rev_after_first_note);

        // 3. Hovering a Mixer strip fader and pressing `q` opens `FocusedParam` (Bind Pie) for Gain.
        app.press_keys(["Esc", "4"]).unwrap();
        let rack = app.editor().workspace().selection().rack();
        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            HoveredContext {
                cursor_pos: [320.0, 260.0],
                tile: None,
                deck: Some(DeckKind::Mixer),
                entity: Some(HoveredEntity::MixerRack {
                    rack,
                    slot: Some(crate::MixerSlot::Fader),
                }),
                param: Some(gain_addr),
                radial_target: Some(RadialTarget::FocusedParam { address: gain_addr }),
            },
        ));
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.editor().overlays().radial().map(|r| r.target),
            Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    param: OutParam::Gain,
                    ..
                }
            })
        ));
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.editor().overlays().radial().unwrap().depth(), 1);
        app.observe_pointer(crate::pointer::PointerObservation::Leave);
        app.press_keys(["Esc"]).unwrap();

        // 4. Nested sub-ring inside `Go` Pie (`g -> e` More Decks) displays `← Center / R-Click` sub-ring navigation hints.
        app.press_keys(["g", "e"]).unwrap();
        assert!(app.editor().overlays().radial().unwrap().depth() > 1);
        let hints = app.commands().hints();
        assert!(
            hints.iter().any(|(k, _)| k == "← Center / R-Click"),
            "leader sub-ring hints must advertise ← Center / R-Click back, got {hints:?}"
        );
        app.press_keys(["Esc"]).unwrap();

        // 5. Creating a new note node and toggling `c` activates `pattern_compose`.
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("Fresh".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::note(0, Pitch::degree(1))],
            },
        })
        .unwrap();
        app.press_keys(["2", "c"]).unwrap();
        assert!(app.editor().workspace().bloom().active());
        app.session(crate::SessionOp::New { title: None }).unwrap();
        assert!(!app.editor().workspace().bloom().active());
    }
}
