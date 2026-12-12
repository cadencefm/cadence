//! Immutable musical coordinates and control values used by direct manipulation.
//! Only displayed controllers contribute parameters to a frame.
use super::{ControlView, DeckSlot, DeckView, FrameView, RackLensVisualView};
use crate::{App, Id, ParamRef, RadialTarget};
use cadence_core::material::BarMap;
use cadence_core::mixer::{OutParam, RackRef};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct InteractionView {
    pub hover_suppressed: bool,
    pub blocking_overlay: bool,
    pub focus: RadialTarget,
    pub selected_node: Option<Id>,
    pub lanes: Vec<Id>,
    pub selected_placements: Vec<(Id, usize, u32)>,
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

impl App {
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
        let project = self.project();
        // Gesture starts are authored values. Live controls and pinned monitors
        // may display a different effective value at this point in playback.
        let mut expose = |address: ParamRef, authored: Option<f32>| {
            if let std::collections::hash_map::Entry::Vacant(e) = controls.entry(address) {
                if let Some(normalized) = authored.or_else(|| self.read_param_normalized(address)) {
                    e.insert(ControlValue {
                        normalized,
                        binding: self.binding_target(address),
                        // The short dial label is ambiguous across racks and zones.
                        label: self.param_label(address),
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
        let selected_placements = self
            .workspace
            .view()
            .arrange_selection
            .selected_placements
            .iter()
            .filter_map(|&id| {
                let block = self.block(id)?;
                let index = lanes.iter().position(|&lane| lane == block.lane)?;
                Some((id, index, block.start_step().max(0) as u32))
            })
            .collect();
        let effect_ids = project
            .all_effects_with_owner()
            .map(|(rack, fx)| (rack, fx.id))
            .collect();
        InteractionView {
            hover_suppressed: self.is_hover_suppressed_until_move(),
            blocking_overlay: self.has_blocking_overlay(),
            focus: self.radial_target_from_focus(),
            selected_node: self.selected_node(),
            lanes,
            selected_placements,
            bar_map: project.bar_map(),
            effect_ids,
            controls,
        }
    }
}

impl FrameView {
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
    use crate::{
        layout::{Deck, SplitAxis, Target, WorkspacePreset},
        Action, DeckKind,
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
        app.apply_workspace_preset(WorkspacePreset::Compose);
        for deck in targets {
            let tile = app
                .workspace
                .split_deck(app.layout().focus(), SplitAxis::Horizontal, deck)
                .unwrap();
            app.toggle_tile_pin(tile).unwrap();
        }
        app.apply(Action::Play { playing: true }).unwrap();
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
        let original = app.project().clone();
        let revision = app.revision();
        let hovered = ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Pan,
        };
        let written = app.read_param_normalized(hovered).unwrap();
        let live = if written > 0.5 { 0.1 } else { 0.9 };
        app.apply(Action::LiveValue {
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
        app.set_hovered_context(Some(crate::pointer::HoveredContext {
            cursor_pos: [0., 0.],
            tile: Some(mixer.id),
            deck: Some(DeckKind::Mixer),
            entity: None,
            param: Some(hovered),
            radial_target: None,
        }));
        let after = app.frame_view(&snapshot, "48 kHz");
        assert_eq!(
            before.interaction.controls.len(),
            after.interaction.controls.len()
        );
        assert_eq!(after.control_norm(hovered), Some(written));
        for (&address, control) in &after.interaction.controls {
            assert_eq!(
                app.read_param_normalized(address),
                Some(control.normalized),
                "{address:?}"
            );
            assert_eq!(app.param_label(address), control.label);
            assert_eq!(app.binding_target(address), control.binding);
        }
        assert_eq!(app.revision(), revision);
        assert_eq!(app.project(), &original);
        assert!(!app.dirty());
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
            interaction_ns.push(sample(120, || app.interaction_view(&frame.decks)));
        }
        frame_ns.sort_unstable();
        interaction_ns.sort_unstable();
        eprintln!("tiles={} pinned={} controls={} frame_ns={} interaction_ns={} frames={frame_ns:?} interactions={interaction_ns:?}",frame.decks.len(),frame.decks.iter().filter(|d| d.pinned).count(),frame.interaction.controls.len(),frame_ns[5],interaction_ns[5]);
    }
}
