//! Effective keyboard scope classification across workspace decks.
use super::*;
use crate::commands::NormalScope;

impl Editor {
    /// Classify the currently focused workspace deck context into one canonical [`NormalScope`].
    pub(crate) fn normal_scope(&self, project: &Project, tab: DevicesTab) -> NormalScope {
        if self.take_focused() {
            return NormalScope::Take;
        }
        if self.graph_focused() {
            return match self.workspace().graph().mode() {
                GraphMode::Signal => NormalScope::GraphSignal,
                GraphMode::Composition => NormalScope::GraphComposition,
            };
        }
        if self.devices_focused() {
            return match tab {
                DevicesTab::Audio => NormalScope::DevicesAudio,
                DevicesTab::Midi => NormalScope::DevicesMidi,
            };
        }
        if self.macros_focused() {
            return NormalScope::Macros;
        }
        if self.workspace().bank_focused() {
            return NormalScope::Bank;
        }
        if self.workspace().sample_deck_focused() {
            return NormalScope::Sample;
        }
        if self.deck_focused() {
            return match self.workspace().detail() {
                Detail::Orbit(_) => NormalScope::Orbit,
                Detail::Effect(_) if self.is_filter_effect_detail(project) => {
                    NormalScope::DetailFilterEffect
                }
                Detail::Effect(_) => NormalScope::DetailEffect,
                Detail::Rack(rack) => {
                    let is_voice =
                        matches!(rack, RackRef::Rack(id) if project.voice_patch(id).is_some());
                    if is_voice {
                        match self.workspace().rack_ui().tab {
                            RackTab::Panel => NormalScope::DetailRackPanel,
                            RackTab::Patchbay => NormalScope::DetailRackPatchbay,
                            RackTab::Zones => NormalScope::DetailRackZones,
                        }
                    } else {
                        NormalScope::DetailRackBus
                    }
                }
                Detail::None => NormalScope::Global,
            };
        }
        if self.workspace().arrange_canvas_focused() {
            return if self.workspace().arrange().view == ArrangeView::Placements {
                NormalScope::ArrangePlacements
            } else {
                NormalScope::ArrangeEvaluated
            };
        }
        if self.workspace().mixer_canvas_focused() {
            return NormalScope::Mixer;
        }
        if self.workspace().pattern_canvas_focused() {
            if self.workspace().value_cursor(project).is_some() {
                return NormalScope::PatternValues;
            }
            if self
                .workspace()
                .material_context(project)
                .can_edit_current_node_notes()
            {
                return NormalScope::PatternNotes;
            }
            if self.workspace().pattern_scope() == EditScope::Definition {
                if let Some(node) = self
                    .workspace()
                    .selection()
                    .node()
                    .and_then(|id| project.node(id))
                {
                    return match &node.body {
                        NodeBody::Rhythm { .. } => NormalScope::PatternRhythm,
                        body if !body.sources().is_empty() => NormalScope::PatternDerived,
                        _ => NormalScope::PatternGenerator,
                    };
                }
            }
            return NormalScope::PatternGenerator;
        }
        NormalScope::Global
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::mixer::{EffectKind, RackRef};
    use std::collections::HashSet;

    #[test]
    fn rename_prefers_the_hovered_lane_to_the_section_at_the_cursor() {
        let mut app = App::new_in_memory(Project::demo(), "rename.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        let lane_id = app.document().project().lanes[0].id;
        let sections = app.document().project().sections.clone();
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            crate::pointer::HoveredContext {
                cursor_pos: [0.0, 0.0],
                tile: app.layout().find_kind(DeckKind::Arrange),
                deck: Some(DeckKind::Arrange),
                entity: Some(crate::pointer::HoveredEntity::ArrangeLane { lane_id }),
                param: None,
                radial_target: None,
            },
        ));
        app.press_keys(["r"]).unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .title,
            "RENAME · Lane"
        );
        app.press_keys([KeyStep::text("Lead take"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document().project().lane(lane_id).unwrap().name,
            "Lead take"
        );
        assert_eq!(app.document().project().sections, sections);
    }

    #[test]
    fn learn_key_prefers_the_hovered_parameter_and_rejects_key_repeat() {
        let mut app = App::new_in_memory(Project::demo(), "learn.json".into()).unwrap();
        let hovered = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        app.observe_pointer(crate::pointer::PointerObservation::Contact(
            crate::pointer::HoveredContext {
                cursor_pos: [0.0, 0.0],
                tile: None,
                deck: None,
                entity: None,
                param: Some(hovered),
                radial_target: None,
            },
        ));
        app.press_keys(["m"]).unwrap();
        assert!(app.midi().is_param_learning(hovered));
        let mut repeat = KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE);
        repeat.kind = KeyEventKind::Repeat;
        app.key(repeat).unwrap();
        assert!(app.midi().is_param_learning(hovered));
        app.press_keys(["M"]).unwrap();
        assert!(app.midi().learn_target().is_none());

        app.observe_pointer(crate::pointer::PointerObservation::Leave);
        app.studio(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.press_keys(["m"]).unwrap();
        assert!(app.midi().is_macro_learning(0));
        app.press_keys(["Esc"]).unwrap();
        assert!(app.midi().learn_target().is_none());
    }

    #[test]
    fn midi_record_palette_action_is_independent_of_audio_and_take_recording() {
        let mut app = App::new_in_memory(Project::demo(), "midi-record.json".into()).unwrap();
        let armed = app.playback().takes().is_armed();
        for expected in [true, false] {
            app.studio(crate::StudioCommand::OpenPalette).unwrap();
            app.press_keys([crate::KeyStep::text("Toggle MIDI Note + CC Recording")])
                .unwrap();
            app.press_keys(["Enter"]).unwrap();
            assert_eq!(app.midi().recording(), expected);
            assert_eq!(app.playback().takes().is_armed(), armed);
            assert!(!app.recording().is_active());
        }
    }

    #[test]
    fn normal_scope_classifies_all_27_scopes_cleanly() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("scopes.json")).unwrap();

        app.author(crate::MaterialEdit::CreateNode {
            name: Some("ScopeVal".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.2,
                    },
                    ValuePoint {
                        step: 8,
                        value: 0.8,
                    },
                ],
            },
        })
        .unwrap();
        let scope_val = app.editor().workspace().selection().node().unwrap();
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("ScopeRhy".into()),
            body: NodeBody::Rhythm {
                steps: (0..16).map(|i| i % 2 == 0).collect(),
            },
        })
        .unwrap();
        let scope_rhy = app.editor().workspace().selection().node().unwrap();
        app.author(crate::MaterialEdit::CreateNode {
            name: Some("ScopeEuc".into()),
            body: NodeBody::Euclidean {
                pulses: 5,
                steps: 16,
                rotation: 0,
            },
        })
        .unwrap();
        let scope_euc = app.editor().workspace().selection().node().unwrap();
        app.author(crate::RackOp::CreateRack {
            name: "ScopeKit".into(),
            role: RackRole::Voice,
            sound: Some(workflow::SoundChoice::Template(RackTemplate::Kit)),
        })
        .unwrap();
        let scope_kit = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "ScopeKit")
            .unwrap()
            .id;
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Filter,
        })
        .unwrap();
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Delay,
        })
        .unwrap();
        let _section_instance_id = app.document().project().instances[0].id;

        let mut observed = HashSet::new();
        let mut record = |app: &App, expected: NormalScope| {
            let actual = app.bindings().scope;
            assert_eq!(
                actual, expected,
                "Expected scope {expected:?}, got {actual:?}"
            );
            observed.insert(actual);
        };

        // 1-2. ArrangePlacements & ArrangeEvaluated
        app.press_keys(["1"]).unwrap();
        app.view(crate::ViewOp::SetArrangeView {
            view: ArrangeView::Placements,
        })
        .unwrap();
        record(&app, NormalScope::ArrangePlacements);
        app.view(crate::ViewOp::SetArrangeView {
            view: ArrangeView::Overview,
        })
        .unwrap();
        record(&app, NormalScope::ArrangeEvaluated);
        app.view(crate::ViewOp::SetArrangeView {
            view: ArrangeView::Placements,
        })
        .unwrap();

        // 3-7. All 5 Pattern scopes
        let motif_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .expect("literal notes node")
            .id;
        app.view(crate::ViewOp::SelectNode { node: motif_id })
            .unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternNotes);

        app.view(crate::ViewOp::SelectNode { node: scope_val })
            .unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternValues);

        app.view(crate::ViewOp::SelectNode { node: scope_rhy })
            .unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternRhythm);

        let derived_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Apply { .. }))
            .expect("derived node")
            .id;
        app.view(crate::ViewOp::SelectNode { node: derived_id })
            .unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternDerived);

        app.view(crate::ViewOp::SelectNode { node: scope_euc })
            .unwrap();
        app.press_keys(["2"]).unwrap();
        record(&app, NormalScope::PatternGenerator);

        // 8. Mixer
        app.press_keys(["4"]).unwrap();
        record(&app, NormalScope::Mixer);

        // 9. Bank
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Bank))
            .unwrap();
        record(&app, NormalScope::Bank);

        // 11. Take
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Take))
            .unwrap();
        record(&app, NormalScope::Take);

        // 12-13. GraphSignal & GraphComposition
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Graph))
            .unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Signal))
            .unwrap();
        record(&app, NormalScope::GraphSignal);
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        record(&app, NormalScope::GraphComposition);

        // 14. Sample
        app.studio(StudioCommand::OpenRack(RackRef::Rack(scope_kit)))
            .unwrap();
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Sample))
            .unwrap();
        record(&app, NormalScope::Sample);

        // 15. Macros
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Macros))
            .unwrap();
        record(&app, NormalScope::Macros);

        // 16-17. DevicesAudio & DevicesMidi
        app.studio(StudioCommand::GoDevices(DevicesTab::Audio))
            .unwrap();
        record(&app, NormalScope::DevicesAudio);
        app.studio(StudioCommand::GoDevices(DevicesTab::Midi))
            .unwrap();
        record(&app, NormalScope::DevicesMidi);

        // 18. DetailRackBus
        app.studio(StudioCommand::OpenRack(RackRef::Master))
            .unwrap();
        record(&app, NormalScope::DetailRackBus);

        // 22-23. DetailEffect & DetailFilterEffect
        let filter_id = app
            .document()
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.document().project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Filter(_)))
            .expect("filter effect")
            .id;
        let delay_id = app
            .document()
            .project()
            .racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(app.document().project().master.chain.iter())
            .find(|d| matches!(d.kind, EffectKind::Delay(_)))
            .expect("delay effect")
            .id;
        app.studio(crate::StudioCommand::OpenEffect(delay_id))
            .unwrap();
        record(&app, NormalScope::DetailEffect);
        app.studio(crate::StudioCommand::OpenEffect(filter_id))
            .unwrap();
        record(&app, NormalScope::DetailFilterEffect);

        // 24-26. DetailRackPanel, DetailRackPatchbay, DetailRackZones
        let voice_rack_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.is_voice())
            .unwrap()
            .id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(voice_rack_id)))
            .unwrap();
        app.studio(StudioCommand::SetRackTab(RackTab::Panel))
            .unwrap();
        record(&app, NormalScope::DetailRackPanel);
        app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
            .unwrap();
        record(&app, NormalScope::DetailRackPatchbay);
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        record(&app, NormalScope::DetailRackZones);

        // Orbit Lens (opened by activating a section)
        let first_inst = app.document().project().instances[0].id;
        app.studio(crate::StudioCommand::OpenSection(first_inst))
            .unwrap();
        record(&app, NormalScope::Orbit);

        // Global (Output monitor)
        app.studio(crate::StudioCommand::GoDeck(layout::DeckKind::Output))
            .unwrap();
        let output = app.layout().find_kind(DeckKind::Output).unwrap();
        app.view(WorkspaceOp::FocusTile(output)).unwrap();
        record(&app, NormalScope::Global);

        assert_eq!(
            observed.len(),
            NormalScope::ALL.len(),
            "Every single NormalScope must be reachable; missing: {:?}",
            NormalScope::ALL
                .iter()
                .filter(|s| !observed.contains(s))
                .collect::<Vec<_>>()
        );
    }
}
