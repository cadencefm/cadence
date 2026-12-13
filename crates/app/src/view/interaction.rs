//! Immutable musical coordinates and control values used by direct manipulation.
//! Only displayed controllers contribute parameters to a frame.
use super::{ControlView, DeckSlot, DeckView, FrameView, RackLensVisualView};
use crate::{Id, ParamRef, RadialTarget};
use cadence_core::material::BarMap;
use cadence_core::mixer::{OutParam, RackRef};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct InteractionView {
    pub(crate) timeline: TimelineStamp,
    pub(crate) drag: crate::PointerDragSession,
    pub hover_suppressed: bool,
    pub blocking_overlay: bool,
    pub focus: RadialTarget,
    pub selected_node: Option<Id>,
    pub lanes: Vec<Id>,
    pub bar_map: BarMap,
    pub effect_ids: Vec<(RackRef, Id)>,
    pub controls: HashMap<ParamRef, ControlValue>,
}

#[derive(Clone, Debug)]
pub struct ControlValue {
    pub normalized: f32,
    pub binding: crate::pointer::BindingTarget,
    pub label: String,
}

impl crate::view::FrameProjection<'_> {
    pub(super) fn interaction_view(&self, decks: &[DeckSlot]) -> InteractionView {
        // Primary rows are a cheap capacity estimate. Secondary cards and pins
        // often repeat those addresses and share one interaction entry.
        let capacity = decks
            .iter()
            .map(|tile| match &tile.view {
                DeckView::Rack(rack) => rack.controls.len(),
                DeckView::Effect(fx) => fx.controls.len(),
                DeckView::Pattern(p) => p.transform_stage.as_ref().map_or(0, |t| t.controls.len()),
                DeckView::Mixer(mixer) => mixer
                    .racks
                    .iter()
                    .map(|strip| 2 + strip.send_addresses.len())
                    .sum(),
                DeckView::Macros(m) => m.slots.len(),
                _ => 0,
            })
            .sum();
        let mut controls = HashMap::with_capacity(capacity);
        let project = self.playback.document().project();
        // Gesture starts are authored values. Live controls and pinned monitors
        // may display a different effective value at this point in playback.
        let mut expose = |address: ParamRef, authored: Option<f32>| {
            if let std::collections::hash_map::Entry::Vacant(e) = controls.entry(address) {
                if let Some(normalized) =
                    authored.or_else(|| self.parameters.read_param_normalized(address))
                {
                    e.insert(ControlValue {
                        normalized,
                        binding: self.parameters.binding_target(address),
                        // The short dial label is ambiguous across racks and zones.
                        label: self.parameters.param_label(address),
                    });
                }
            }
        };
        fn expose_controls(controls: &[ControlView], add: &mut impl FnMut(ParamRef, Option<f32>)) {
            for control in controls {
                if let Some(address) = control.address {
                    add(address, control.base_normalized);
                }
            }
        }
        for tile in decks {
            match &tile.view {
                DeckView::Rack(rack) => {
                    expose_controls(&rack.controls, &mut expose);
                    if let Some(effect) = rack.focused_effect.as_ref() {
                        expose_controls(&effect.controls, &mut expose);
                    }
                    for effect in &rack.chain_effects {
                        expose_controls(&effect.hero_controls, &mut expose);
                    }
                    for card in &rack.chain_modulators {
                        expose_controls(&card.hero_controls, &mut expose);
                        for pod in &card.pods {
                            expose_controls(&pod.controls, &mut expose);
                        }
                        for link in &card.links {
                            expose_controls(
                                std::slice::from_ref(&link.amount_control),
                                &mut expose,
                            );
                        }
                    }
                    if let RackLensVisualView::Voice(v) = &rack.visual {
                        for c in &v.quick_cards {
                            expose_controls(&c.controls, &mut expose);
                        }
                        for pod in &v.core_pods {
                            expose_controls(&pod.controls, &mut expose);
                        }
                        expose_controls(&v.quick_out_controls, &mut expose);
                    }
                }
                DeckView::Effect(fx) => expose_controls(&fx.controls, &mut expose),
                DeckView::Pattern(p) => {
                    if let Some(t) = &p.transform_stage {
                        for ctrl in &t.controls {
                            expose(ctrl.address, Some(ctrl.base_norm));
                        }
                    }
                }
                DeckView::Mixer(mixer) => {
                    for strip in &mixer.racks {
                        for (param, value) in
                            [(OutParam::Gain, strip.gain), (OutParam::Pan, strip.pan)]
                        {
                            expose(
                                ParamRef::Out {
                                    rack: strip.rack,
                                    param,
                                },
                                Some(param.normalize(value)),
                            );
                        }
                        // Send rows expose the live amount, not the written trim.
                        for &a in &strip.send_addresses {
                            expose(a, None);
                        }
                    }
                }
                DeckView::Macros(m) => {
                    for slot in &m.slots {
                        expose(
                            ParamRef::Macro { index: slot.index },
                            slot.configured.then_some(slot.value),
                        );
                    }
                }
                _ => {}
            }
        }
        let lanes: Vec<_> = project.lanes.iter().map(|l| l.id).collect();
        let effect_ids = project
            .all_effects_with_owner()
            .map(|(rack, fx)| (rack, fx.id))
            .collect();
        InteractionView {
            timeline: TimelineStamp {
                document: self.playback.document().generation(),
                revision: self.playback.document().revision(),
            },
            drag: self.input.drag(),
            hover_suppressed: self.workspace.hover_suppressed(),
            blocking_overlay: !self.overlays.is_empty(),
            focus: self.menu.radial_target_from_focus(),
            selected_node: self.workspace.selection().node(),
            lanes,
            bar_map: project.bar_map(),
            effect_ids,
            controls,
        }
    }
}

/// Beginning of a time-domain gesture. Only edits from this continuous
/// gesture may advance its document revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineStamp {
    document: crate::generation::Generation,
    revision: u64,
}

impl FrameView {
    pub fn timeline_stamp(&self) -> TimelineStamp {
        self.interaction.timeline.clone()
    }

    pub fn continues_timeline(&self, stamp: &TimelineStamp, tile: crate::layout::TileId) -> bool {
        let drag = self.interaction.drag;
        !self.interaction.blocking_overlay
            && (!drag.is_active() || self.focused == tile)
            && stamp.document == self.interaction.timeline.document
            && drag.accepts_revision(stamp.revision, self.interaction.timeline.revision)
    }

    pub fn control_norm(&self, addr: ParamRef) -> Option<f32> {
        self.interaction.controls.get(&addr).map(|c| c.normalized)
    }

    pub fn effect_owner(&self, id: Id) -> Option<RackRef> {
        self.interaction
            .effect_ids
            .iter()
            .find(|(_, fx)| *fx == id)
            .map(|&(rack, _)| rack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::StudioCommand;
    use crate::{
        layout::{Deck, SplitAxis, Target, WorkspacePreset},
        DeckKind,
    };
    use cadence_core::runtime::AudioSnapshot;
    use std::path::Path;

    fn playing_multi_lens_session() -> (App, AudioSnapshot) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo/project.json");
        let project = cadence_formats::project::load_project(&path).unwrap();
        let mut targets = vec![Deck::song(DeckKind::Mixer), Deck::song(DeckKind::Macros)];
        targets.extend(
            project
                .voice_racks()
                .take(4)
                .map(|r| Deck::new(DeckKind::Rack, Target::Rack(RackRef::Rack(r.id)))),
        );
        targets.extend(
            project
                .all_effects_with_owner()
                .take(2)
                .map(|(_, fx)| Deck::new(DeckKind::Effect, Target::Effect(fx.id))),
        );
        let mut app = App::new_in_memory(project, "afterglow.json".into()).unwrap();
        app.view(crate::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::Compose,
        ))
        .unwrap();
        for deck in targets {
            app.view(crate::WorkspaceOp::SplitTile {
                tile: app.layout().focus(),
                axis: SplitAxis::Horizontal,
                kind: Some(deck.kind),
            })
            .unwrap();
            match deck.target {
                Target::Rack(rack) => {
                    app.studio(StudioCommand::OpenRack(rack)).unwrap();
                }
                Target::Effect(device) => {
                    app.studio(StudioCommand::OpenEffect(device)).unwrap();
                }
                _ => {}
            }
            app.view(crate::WorkspaceOp::ToggleTilePin(app.layout().focus()))
                .unwrap();
        }
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        (
            app,
            AudioSnapshot {
                playing: true,
                absolute_step: 385,
                next_step: 386,
                step_fraction: 0.25,
                sample_rate: 48_000,
                ..Default::default()
            },
        )
    }

    #[test]
    fn hover_and_projection_preserve_the_document_and_expose_authored_gesture_values() {
        let (mut app, snapshot) = playing_multi_lens_session();
        let original = app.document().project().clone();
        let revision = app.document().revision();
        let hovered = ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Pan,
        };
        let written = app.parameters().read_param_normalized(hovered).unwrap();
        let live = if written > 0.5 { 0.1 } else { 0.9 };
        app.live(crate::LiveOp::LiveValue {
            target: hovered,
            value: Some(live),
        })
        .unwrap();
        let before = app.frame_view(&snapshot, "48 kHz");
        let mixer = before
            .decks
            .iter()
            .find(|deck| deck.kind == DeckKind::Mixer)
            .unwrap();
        assert_eq!(before.control_norm(hovered), Some(written));
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            crate::pointer::HoveredContext {
                cursor_pos: [0., 0.],
                tile: Some(mixer.id),
                deck: Some(DeckKind::Mixer),
                entity: None,
                param: Some(hovered),
                radial_target: None,
            },
        ));
        let after = app.frame_view(&snapshot, "48 kHz");
        assert_eq!(
            before.interaction.controls.len(),
            after.interaction.controls.len()
        );
        assert_eq!(after.control_norm(hovered), Some(written));
        for (&address, control) in &after.interaction.controls {
            assert_eq!(
                app.parameters().read_param_normalized(address),
                Some(control.normalized),
                "{address:?}"
            );
            assert_eq!(app.parameters().param_label(address), control.label);
            assert_eq!(app.parameters().binding_target(address), control.binding);
        }
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.document().project(), &original);
        assert!(!app.document().dirty());
    }

    fn playing_patchbay_twins() -> (App, AudioSnapshot) {
        use crate::{layout::MaterialRackTab, pointer::MaterialOp};
        use cadence_core::material::{
            Lane, Node, NodeBody, Placement, Project, TransformOp, MAX_COMBINE_INPUTS,
        };
        use cadence_core::mixer::Rack;
        use cadence_core::music::NoteEvent;
        use cadence_core::rack::RackPatch;

        const MOTIF: Id = 1;
        const OUTPUT: Id = 2;
        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(4).unwrap();
        project.nodes.push(Node::named(
            MOTIF,
            "Motif",
            NodeBody::Notes {
                length_steps: 32,
                events: vec![NoteEvent::degree(1, 1).with_offset(0.375).unwrap()],
            },
        ));
        let mut branches = Vec::new();
        for offset in 0..MAX_COMBINE_INPUTS {
            let shift = 10 + offset as Id * 3;
            let gate = shift + 1;
            let mask = shift + 2;
            project.nodes.push(Node::named(
                shift,
                format!("Shift {offset}"),
                NodeBody::Apply {
                    op: TransformOp::Shift {
                        steps: offset as i32,
                    },
                    main: MOTIF,
                    side: Vec::new(),
                    bypassed: false,
                },
            ));
            project.nodes.push(Node::named(
                gate,
                format!("Gate {offset}"),
                NodeBody::Rhythm {
                    steps: vec![offset != 1; 32],
                },
            ));
            project.nodes.push(Node::named(
                mask,
                format!("Answer {offset}"),
                NodeBody::Apply {
                    op: TransformOp::Mask,
                    main: shift,
                    side: vec![gate],
                    bypassed: false,
                },
            ));
            branches.push(mask);
        }
        project.nodes.push(Node::named(
            OUTPUT,
            "Stack",
            NodeBody::Apply {
                op: TransformOp::Stack,
                main: branches[0],
                side: branches[1..].to_vec(),
                bypassed: false,
            },
        ));
        let mut lane = Lane::new(4, "Ensemble", 3);
        let mut placement = Placement::new(5, OUTPUT, 0, 64);
        placement.offset_steps = 3;
        lane.placements.push(placement);
        project.lanes.push(lane);
        project
            .racks
            .push(Rack::voice(3, "Voice", RackPatch::default_synth()));
        let mut app = App::new_in_memory(project, "shared-branches.json".into()).unwrap();
        let first = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.view(crate::WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let second = app.layout().focus();
        for tile in [first, second] {
            app.pointer_material(MaterialOp::SelectMaterialStage {
                tile,
                node_id: OUTPUT,
                step: None,
            })
            .unwrap();
            app.pointer_material(MaterialOp::SetMaterialRackTab {
                tile,
                tab: MaterialRackTab::Patchbay,
            })
            .unwrap();
            app.view(crate::WorkspaceOp::ToggleTilePin(tile)).unwrap();
        }
        app.live(crate::LiveOp::Play { playing: true }).unwrap();
        (
            app,
            AudioSnapshot {
                playing: true,
                absolute_step: 3,
                next_step: 4,
                step_fraction: 0.5,
                sample_rate: 48_000,
                ..Default::default()
            },
        )
    }

    fn pinned_patchbays(
        frame: &FrameView,
    ) -> impl Iterator<Item = &crate::view::MaterialPatchbayView> {
        frame
            .decks
            .iter()
            .filter(|deck| deck.pinned)
            .filter_map(|deck| {
                let DeckView::Pattern(pattern) = &deck.view else {
                    return None;
                };
                pattern.material_rack.as_ref()?.patchbay.as_ref()
            })
    }

    #[test]
    fn playing_patchbay_twins_read_each_shifted_branch_without_changing_the_song() {
        use cadence_core::material::MAX_COMBINE_INPUTS;

        let (app, mut snapshot) = playing_patchbay_twins();
        let original = app.document().project().clone();
        let revision = app.document().revision();
        let focus = app.layout().focus();
        for observed in [3_u64, 0, 14, 31, 35, 63] {
            snapshot.absolute_step = observed;
            snapshot.next_step = observed + 1;
            let frame = app.frame_view(&snapshot, "48 kHz");
            let graphs: Vec<_> = pinned_patchbays(&frame).collect();
            assert_eq!(graphs.len(), 2);
            assert_eq!(graphs[0], graphs[1]);
            let graph = graphs[0];
            assert_eq!(graph.nodes.len(), 2 + 3 * MAX_COMBINE_INPUTS);
            let activity = |id| {
                graph
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .unwrap()
                    .activity
                    .unwrap()
            };
            let step = (observed as usize + 3) % 32;
            let mut any_hit = false;
            for offset in 0..MAX_COMBINE_INPUTS {
                let shift = 10 + offset as Id * 3;
                let gate = shift + 1;
                let mask = shift + 2;
                let onset = step == 1 + offset;
                let open = offset != 1;
                assert_eq!(activity(shift) > 0.0, onset);
                assert_eq!(activity(gate) > 0.0, open);
                assert_eq!(activity(mask) > 0.0, onset && open);
                any_hit |= onset;
            }
            assert_eq!(activity(1) > 0.0, any_hit);
            let output = app
                .document()
                .project()
                .evaluate_node(graph.output_node_id, (observed + 3) as i64)
                .unwrap();
            assert_eq!(activity(graph.output_node_id) > 0.0, output.active());
        }
        assert_eq!(app.layout().focus(), focus);
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.document().project(), &original);
        assert!(!app.document().dirty());
    }

    #[test]
    #[ignore = "Manual timing sample, no performance threshold"]
    fn time_multi_lens_projection() {
        use std::{hint::black_box, time::Instant};
        fn sample<F: FnMut() -> T, T>(iterations: usize, mut build: F) -> u128 {
            let start = Instant::now();
            for _ in 0..iterations {
                black_box(build());
            }
            start.elapsed().as_nanos() / iterations as u128
        }
        let (app, snapshot) = playing_multi_lens_session();
        let frame = app.frame_view(&snapshot, "48 kHz");
        let mut frame_ns = Vec::new();
        let mut interaction_ns = Vec::new();
        for _ in 0..11 {
            frame_ns.push(sample(12, || app.frame_view(&snapshot, "48 kHz")));
            interaction_ns.push(sample(120, || {
                app.projection(&snapshot).interaction_view(&frame.decks)
            }));
        }
        frame_ns.sort_unstable();
        interaction_ns.sort_unstable();
        eprintln!("tiles={} pinned={} controls={} frame_ns={} interaction_ns={} frames={frame_ns:?} interactions={interaction_ns:?}",frame.decks.len(),frame.decks.iter().filter(|d| d.pinned).count(),frame.interaction.controls.len(),frame_ns[5],interaction_ns[5]);
        let (app, mut snapshot) = playing_patchbay_twins();
        let revision = app.document().revision();
        let first = app.frame_view(&snapshot, "48 kHz");
        let nodes: Vec<_> = pinned_patchbays(&first)
            .map(|graph| graph.nodes.len())
            .collect();
        assert_eq!(nodes.len(), 2);
        let mut times = [0_u128; 11];
        for elapsed in &mut times {
            *elapsed = sample(12, || {
                snapshot.absolute_step = (snapshot.absolute_step + 1) % 64;
                snapshot.next_step = snapshot.absolute_step + 1;
                app.frame_view(&snapshot, "48 kHz")
            });
        }
        times.sort_unstable();
        eprintln!(
            "pinned_patchbays={} nodes={nodes:?} frame_ns={} frames={times:?}",
            nodes.len(),
            times[5]
        );
        assert_eq!(app.document().revision(), revision);
    }
}
