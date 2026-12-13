//! Integration tests for universal `&` / `gl` link menus, live driver pills, `Values` node
//! downstream consumer chips, per-note `TransformOp::Control` CRUD, and `WorkflowKind::Modulation` targeting.
use super::common::demo_app;
use cadence_app::drafts::{DraftField, WorkflowContext, WorkflowDraft, WorkflowKind};
use cadence_app::view::{ControlView, DeckView, OverlayView, PatternDeckView};
use cadence_app::StudioCommand;
use cadence_app::{App, ChainSite, ControlTarget, Detail, MixerSlot, RackTab};
use cadence_core::material::{NodeBody, NodeType, TransformOp, ValueUnit};
use cadence_core::mixer::{EffectKind, EffectParam, OutParam, RackRef};
use cadence_core::params::{ConductorSlotParam, NodeParam, ParamRef, VoiceSlotParam};
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::{ModuleParam, ZoneParam};
use cadence_core::runtime::AudioSnapshot;

fn deck_controls(app: &App) -> Vec<ControlView> {
    let fv = app.frame_view(&AudioSnapshot::default(), "test");
    fv.decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Rack(r) => Some(r.controls),
            DeckView::Effect(e) => Some(e.controls),
            _ => None,
        })
        .expect("controls deck view")
}

fn pattern_view(app: &App) -> PatternDeckView {
    let fv = app.frame_view(&AudioSnapshot::default(), "test");
    fv.decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Pattern(p) => Some(p),
            _ => None,
        })
        .expect("PatternDeckView")
}

#[test]
fn universal_links_menu_driver_pills_and_values_consumers_across_decks() {
    let mut app = demo_app();
    let saw_id = app.document().project().voice_racks().next().unwrap().id;
    let saw_ref = RackRef::Rack(saw_id);
    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert in demo")
        .id;

    // 1. Open Rack Panel on Saw, focus Filter Cutoff, press `G → f → d` -> bind to M2.
    app.press_keys(["3"]).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Rack(saw_ref));
    let cutoff_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Filter Cutoff control on Saw Panel");
    let ControlTarget::Param(cutoff_addr) = app.controls().rows()[cutoff_idx].target else {
        unreachable!();
    };
    app.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();

    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bind to Macro"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/M2"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .document()
        .project()
        .macro_control(1)
        .is_some_and(|m| m.bindings.iter().any(|b| b.target == cutoff_addr)));

    // Driver pill `M2` must appear on Cutoff row, and Rack LINKS must list the Macro binding with param name!
    let controls = deck_controls(&app);
    let cutoff_view = controls
        .iter()
        .find(|c| c.label == "Cutoff")
        .expect("Cutoff ControlView");
    assert!(
        cutoff_view.driver_pills.iter().any(|p| p == "M2"),
        "expected M2 driver pill on Cutoff, got {:?}",
        cutoff_view.driver_pills
    );
    assert!(cutoff_view.controlled);
    assert!(
        controls.iter().any(|c| {
            c.module == "LINKS" && c.label.contains("M2") && c.label.contains("Cutoff")
        }),
        "expected Rack LINKS row showing M2 + Cutoff"
    );

    // 2. Press `G → f → d` on Cutoff again -> attach song-clock Modulation!
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Attach song-clock Modulation"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.target.as_voice().is_some_and(|(rack, _)| rack == saw_id)));

    // 3. Press `G → f → d` on Cutoff -> Jump to driving Values node, inspect consumer chips, press `G → f → d` -> jump back!
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Jump to Mod node"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    let pv = pattern_view(&app);
    assert!(
        !pv.consumers.is_empty(),
        "Values node driving a modulation must show downstream consumer chips"
    );
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Saw"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Rack(saw_ref));
    assert!(matches!(
        app.controls().rows()
            .get(app.editor().workspace().control_cursor())
            .map(|c| c.target.clone()),
        Some(ControlTarget::Param(addr)) if addr == cutoff_addr
    ));

    // 4. Focus the M2 MacroBinding row inside `gi` LINKS and press `x` -> unbinds cleanly!
    let link_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 1, .. }))
        .expect("MacroBinding control in gi LINKS");
    app.view(cadence_app::Cursor::Control(link_idx)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(app
        .document()
        .project()
        .macro_control(1)
        .is_some_and(|m| m.bindings.is_empty()));

    // 5. Verify `G → f → d` works on Rack Patchbay cable and Rack Zones (`ZoneParam::Gain`).
    app.studio(StudioCommand::SetRackTab(RackTab::Patchbay))
        .unwrap();
    let first_cab = app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .first_zone()
        .cables()[0]
        .id;
    app.pointer_lens(
        crate::common::focused_source(&app)
            .sound(cadence_app::pointer::SoundOp::SelectRackCable(first_cab)),
    )
    .unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    let zone_gain_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Zone {
                    param: ZoneParam::Gain,
                    ..
                })
            )
        })
        .expect("Zone Gain control");
    app.view(cadence_app::Cursor::Control(zone_gain_idx))
        .unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // 6. Verify `G → f → d` from Mixer Fader/Pan -> binds Saw Out Gain to M3, and Detail::Rack shows `M3` pill!
    app.press_keys(["4"]).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(saw_ref))
        .unwrap();
    app.view(cadence_app::Cursor::Mixer(MixerSlot::Fader))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bind to Macro"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/M3"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let saw_out_gain = ParamRef::Out {
        rack: saw_ref,
        param: OutParam::Gain,
    };
    assert!(app
        .document()
        .project()
        .macro_control(2)
        .is_some_and(|m| m.bindings.iter().any(|b| b.target == saw_out_gain)));
    app.view(cadence_app::ViewOp::SelectRack { rack: saw_ref })
        .unwrap();
    let rack_controls = deck_controls(&app);
    let out_gain = rack_controls
        .iter()
        .find(|c| c.address == Some(saw_out_gain))
        .expect("Rack Out Gain ControlView");
    assert!(
        out_gain.driver_pills.iter().any(|p| p == "M3"),
        "Detail::Rack Out Gain must display M3 driver pill, got {:?}",
        out_gain.driver_pills
    );

    // 7. Verify `&` from Detail::Effect (Delay Mix) -> binds to M4 and shows `M4` pill!
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(delay_id));
    let mix_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Effect {
                    param: EffectParam::Mix,
                    ..
                })
            )
        })
        .expect("Delay Mix control");
    app.view(cadence_app::Cursor::Control(mix_idx)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bind to Macro"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/M4"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let fx_controls = deck_controls(&app);
    let mix_view = fx_controls
        .iter()
        .find(|c| c.label == "Mix")
        .expect("Delay Mix ControlView");
    assert!(
        mix_view.driver_pills.iter().any(|p| p == "M4"),
        "Detail::Effect Mix must display M4 driver pill, got {:?}",
        mix_view.driver_pills
    );

    // 8. Verify `G → f → d` on a Values node from Bank Material (`G → w`) opens downstream consumers menu!
    let val_node_id = app
        .document()
        .project()
        .modulations
        .iter()
        .find(|m| m.target.as_voice().is_some_and(|(rack, _)| rack == saw_id))
        .unwrap()
        .node;
    app.view(cadence_app::ViewOp::SelectNode { node: val_node_id })
        .unwrap();
    app.press_keys(["g", "w"]).unwrap();
    let index = app
        .editor()
        .visible_nodes(app.document().project())
        .position(|node| node.id == val_node_id)
        .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index,
        open: false,
    })
    .unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn per_note_control_transform_crud_driver_pills_and_undo() {
    let mut app = demo_app();
    let lead_lane_id = app.document().project().lanes[0].id;
    let saw_id = app.document().project().lane(lead_lane_id).unwrap().rack;
    let first_pl_id = app
        .document()
        .project()
        .lane(lead_lane_id)
        .unwrap()
        .placements[0]
        .id;
    let first_pl_orig_node = app
        .document()
        .project()
        .lane(lead_lane_id)
        .unwrap()
        .placements[0]
        .node;
    let nodes_before = app.document().project().nodes.len();

    // 1. Open Detail::Rack(Saw), focus Filter Cutoff, press `&` ->
    //    `+ Add per-note Control 'cutoff'…` -> choose `Lead · B1 Motif` -> `+ New inline Values curve`
    //    (atomic 1-transaction creation of inline curve + unnamed Control stage!).
    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(saw_id))
    );
    let cutoff_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Cutoff control on Saw");
    app.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();

    app.press_keys([
        cadence_app::KeyStep::text("gfd/Add per-note Control"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/Lead · B1"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/New inline Values"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().nodes.len(),
        nodes_before + 2,
        "creating inline per-note Control adds both curve and Control stage in one transaction"
    );
    let stage_id = app
        .document()
        .project()
        .lane(lead_lane_id)
        .unwrap()
        .placements
        .iter()
        .find(|p| p.id == first_pl_id)
        .unwrap()
        .node;
    assert_ne!(stage_id, first_pl_orig_node);
    let curve_id = match &app.document().project().node(stage_id).unwrap().body {
        NodeBody::Apply {
            op: TransformOp::Control { target },
            bypassed: false,
            main,
            side,
        } => {
            assert!(
                target.eq_ignore_ascii_case("cutoff"),
                "expected cutoff control target, got {target:?}"
            );
            assert_eq!(*main, first_pl_orig_node);
            assert_eq!(side.len(), 1);
            side[0]
        }
        other => panic!("expected active Control('cutoff') stage, got {other:?}"),
    };
    assert!(app.editor().workspace().pattern_canvas_focused());
    assert_eq!(app.editor().workspace().selection().node(), Some(curve_id));

    // Unified `param_is_controlled` + driver pills must mark Cutoff controlled by `Ctrl:Lead`!
    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    let saw_controls = deck_controls(&app);
    let cutoff = saw_controls
        .iter()
        .find(|c| c.label == "Cutoff")
        .expect("Cutoff control");
    assert!(cutoff.controlled);
    assert!(
        cutoff.driver_pills.iter().any(|p| p == "Ctrl:Lead"),
        "expected Ctrl:Lead driver pill on Controlled Cutoff, got {:?}",
        cutoff.driver_pills
    );

    // 2. Focus the ControlStage row inside Detail::Rack LINKS:
    //    `Enter` jumps to curve node, `&` toggles bypass (removing pill while bypassed),
    //    and `x` unwraps + collects inline nodes with single Undo!
    let ctrl_row = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::ControlStage { stage, curve }
                    if stage == stage_id && curve == curve_id
            )
        })
        .expect("ControlStage row in Detail::Rack LINKS");
    app.view(cadence_app::Cursor::Control(ctrl_row)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    assert_eq!(app.editor().workspace().selection().node(), Some(curve_id));

    // Re-open Detail::Rack, focus ControlStage, `G → f → d` -> Bypass Control cutoff.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    app.view(cadence_app::Cursor::Control(ctrl_row)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bypass Control"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app
        .document()
        .project()
        .node(stage_id)
        .unwrap()
        .body
        .is_bypassed());
    let bypassed_cutoff = deck_controls(&app)
        .into_iter()
        .find(|c| c.label == "Cutoff")
        .expect("Cutoff control while bypassed");
    assert!(
        !bypassed_cutoff
            .driver_pills
            .iter()
            .any(|p| p == "Ctrl:Lead"),
        "bypassed Control stage must not display Ctrl:Lead pill, got {:?}",
        bypassed_cutoff.driver_pills
    );

    // Re-enable via `G → f → d` -> Enable Control cutoff.
    app.view(cadence_app::Cursor::Control(ctrl_row)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Enable Control"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(!app
        .document()
        .project()
        .node(stage_id)
        .unwrap()
        .body
        .is_bypassed());

    // Direct `x` unwraps the Control stage and collects both unnamed nodes; `u` restores them!
    app.view(cadence_app::Cursor::Control(ctrl_row)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert_eq!(
        app.document()
            .project()
            .lane(lead_lane_id)
            .unwrap()
            .placements
            .iter()
            .find(|p| p.id == first_pl_id)
            .unwrap()
            .node,
        first_pl_orig_node
    );
    assert_eq!(
        app.document().project().nodes.len(),
        nodes_before,
        "unwrapping unnamed Control stage collects both stage and single-use inline curve"
    );

    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .lane(lead_lane_id)
            .unwrap()
            .placements
            .iter()
            .find(|p| p.id == first_pl_id)
            .unwrap()
            .node,
        stage_id
    );
    assert_eq!(app.document().project().nodes.len(), nodes_before + 2);
}

#[test]
fn modulation_workflow_targets_focused_mixer_channel_unconfigured_macros_and_automatable_zone_params(
) {
    let mut app = demo_app();
    let bass_rack = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Low voice")
        .expect("Low voice rack")
        .id;
    let music_rack = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Music")
        .expect("Music bus rack")
        .id;
    let echo_ret = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Echo")
        .expect("Echo return")
        .id;

    // 1. From Mixer (`4`) on Low voice Pan slot, `Ctrl+n → y` must pre-fill Low voice Out Pan (NOT background Saw!).
    app.press_keys(["4"]).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Rack(bass_rack),
    ))
    .unwrap();
    app.view(cadence_app::Cursor::Mixer(MixerSlot::Pan))
        .unwrap();
    let mods_before = app.document().project().modulations.len();
    app.press_keys(["Ctrl+n", "y", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(app.document().project().modulations.len(), mods_before + 1);
    assert_eq!(
        app.document().project().modulations.last().unwrap().target,
        ParamRef::Out {
            rack: RackRef::Rack(bass_rack),
            param: OutParam::Pan,
        }
    );

    // 2. From Mixer (`4`) on Music bus Send slot (Music -> Echo), `Ctrl+n → y` pre-fills Send target!
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Rack(music_rack),
    ))
    .unwrap();
    app.view(cadence_app::Cursor::Mixer(MixerSlot::Send(0)))
        .unwrap();
    app.press_keys(["Ctrl+n", "y", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(
        app.document().project().modulations.last().unwrap().target,
        ParamRef::Send {
            rack: RackRef::Rack(music_rack),
            target: echo_ret
        }
    );

    // 3. Targeting an unconfigured Macro slot (M8) via `Ctrl+n → y` atomically creates M8 + Modulation in one transaction!
    // Macro target skips ModParam: /M8<Enter> locks filter, <Enter> selects M8, <Enter> commits Name.
    assert!(app.document().project().macro_control(7).is_none());
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+n"),
        cadence_app::KeyStep::stroke("y"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/M8"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.document().project().macro_control(7).is_some());
    assert_eq!(
        app.document().project().modulations.last().unwrap().target,
        ParamRef::Macro { index: 7 }
    );
    // Single Undo removes BOTH the Modulation and the auto-created M8 slot!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().macro_control(7).is_none());
    assert!(app
        .document()
        .project()
        .modulations
        .iter()
        .all(|m| m.target != ParamRef::Macro { index: 7 }));

    // 4. Verify `WorkflowDraft` `DraftField::ModParam` derives ZoneParam choices from `ZoneParam::ALL.filter(is_automatable)`.
    let project = app.document().project();
    let presets = PresetCatalog::empty();
    let ctx = WorkflowContext {
        rack: Some(RackRef::Rack(project.racks[0].id)),
        ..WorkflowContext::default()
    };
    let mut draft = WorkflowDraft::new(WorkflowKind::Modulation, project, ctx, &presets);
    // Advance from ModNode -> ModTarget -> ModParam.
    let enter =
        cadence_app::KeyEvent::new(cadence_app::KeyCode::Enter, cadence_app::KeyModifiers::NONE);
    draft.handle_key(project, enter);
    draft.handle_key(project, enter);
    let view = draft.view(project);
    assert_eq!(view.field, DraftField::ModParam);
    let labels: Vec<String> = view.candidates.iter().map(|c| c.label.clone()).collect();
    for zp in ZoneParam::ALL {
        let expected = format!("Zone · {}", zp.label());
        assert_eq!(
            labels.iter().any(|l| l == &expected),
            zp.is_automatable(),
            "ZoneParam::{zp:?} presence in ModParam must match is_automatable()"
        );
    }
}

#[test]
fn effect_and_channel_links_rows_support_menu_unlink_gs_and_exact_macro_jump() {
    let mut app = demo_app();
    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert in demo")
        .id;
    let lead_rack = app.document().project().racks[0].id;
    let echo_ret = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Echo")
        .expect("Echo return")
        .id;
    let val_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| {
            app.document()
                .project()
                .node_type(n.id)
                .is_ok_and(|t| t == NodeType::Values(ValueUnit::Normalized))
        })
        .expect("normalized Values node")
        .id;

    // Bind Delay Mix to M2 (binding 0) and attach a song-clock Modulation to Delay Feedback.
    let delay_mix = ParamRef::Effect {
        device: delay_id,
        param: EffectParam::Mix,
    };
    app.author(cadence_app::ParamOp::BindMacro {
        index: 1,
        target: delay_mix,
        min: 0.1,
        max: 0.8,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "DelayFbAuto".into(),
        target: ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Feedback,
        },
        node: val_node,
    })
    .unwrap();

    // 1. Inspect Detail::Effect LINKS rows: must emit typed ModulationLink and MacroBinding targets.
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    assert_eq!(app.editor().workspace().detail(), Detail::Effect(delay_id));
    let mod_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::ModulationLink { node, .. } if node == val_node
            )
        })
        .expect("Detail::Effect ModulationLink row");
    let mac_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::MacroBinding {
                    index: 1,
                    binding: 0
                }
            )
        })
        .expect("Detail::Effect MacroBinding row");

    // `G → f → d` opens Links menu on both Effect LINKS rows.
    app.view(cadence_app::Cursor::Control(mod_idx)).unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.view(cadence_app::Cursor::Control(mac_idx)).unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // `Enter` on Effect MacroBinding jumps directly to Macros on exact slot & binding index!
    app.view(cadence_app::Cursor::Control(mac_idx)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(app.editor().macros_focused());
    assert_eq!(app.editor().workspace().macros().slot(), 1);
    assert_eq!(app.editor().workspace().macros().binding(), Some(0));

    // `G → e → s` and `Enter` on Effect ModulationLink jump cleanly to the driving Values node!
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    app.view(cadence_app::Cursor::Control(mod_idx)).unwrap();
    app.press_keys(["g", "e", "s"]).unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    assert_eq!(app.editor().workspace().selection().node(), Some(val_node));

    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    app.view(cadence_app::Cursor::Control(mod_idx)).unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    assert_eq!(app.editor().workspace().selection().node(), Some(val_node));

    // `x` unlinks both ModulationLink and MacroBinding cleanly on Detail::Effect.
    app.studio(StudioCommand::OpenEffect(delay_id)).unwrap();
    let mod_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::ModulationLink { .. }))
        .unwrap();
    app.view(cadence_app::Cursor::Control(mod_idx)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(!app
        .document()
        .project()
        .modulations
        .iter()
        .any(|m| m.name == "DelayFbAuto"));

    let mac_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 1, .. }))
        .unwrap();
    app.view(cadence_app::Cursor::Control(mac_idx)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(app
        .document()
        .project()
        .macro_control(1)
        .is_some_and(|m| m.bindings.is_empty()));

    // 2. Detail::Rack Macro LINKS rows for Out Gain, Out Pan, and Send + Enter jump + x unbind!
    for addr in [
        ParamRef::Out {
            rack: RackRef::Rack(lead_rack),
            param: OutParam::Gain,
        },
        ParamRef::Out {
            rack: RackRef::Rack(lead_rack),
            param: OutParam::Pan,
        },
        ParamRef::Send {
            rack: RackRef::Rack(lead_rack),
            target: echo_ret,
        },
    ] {
        app.author(cadence_app::ParamOp::BindMacro {
            index: 2,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }

    app.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(lead_rack),
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(lead_rack))
    );
    let rack_macro_rows: Vec<(usize, String)> = app
        .controls()
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.target, ControlTarget::MacroBinding { index: 2, .. }))
        .map(|(i, c)| (i, c.label.clone()))
        .collect();
    assert_eq!(
        rack_macro_rows.len(),
        3,
        "Detail::Rack must emit LINKS rows for Out Gain, Out Pan, and Send macro bindings: {rack_macro_rows:?}"
    );
    assert!(rack_macro_rows.iter().any(|(_, l)| l.contains("Gain")));
    assert!(rack_macro_rows.iter().any(|(_, l)| l.contains("Pan")));
    assert!(rack_macro_rows
        .iter()
        .any(|(_, l)| l.contains("Send → Echo")));

    // `G → f → d` opens links menu, `Enter` jumps to exact Macro binding, and `x` unbinds.
    app.view(cadence_app::Cursor::Control(rack_macro_rows[1].0))
        .unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.press_keys(["Enter"]).unwrap();
    assert!(app.editor().macros_focused());
    assert_eq!(app.editor().workspace().macros().slot(), 2);
    assert_eq!(app.editor().workspace().macros().binding(), Some(1));

    app.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(lead_rack),
    })
    .unwrap();
    app.view(cadence_app::Cursor::Control(rack_macro_rows[2].0))
        .unwrap();
    app.press_keys(["x"]).unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(2)
            .unwrap()
            .bindings
            .len(),
        2
    );
}

#[test]
fn macros_links_filter_env_links_multi_chain_control_and_values_consumers() {
    let mut app = demo_app();
    let saw_id = app.document().project().voice_racks().next().unwrap().id;
    let val_node = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| {
            app.document()
                .project()
                .node_type(n.id)
                .is_ok_and(|t| t == NodeType::Values(ValueUnit::Normalized))
        })
        .expect("Values node")
        .id;

    // 1. Macros `G → f → d` on M1 dial header opens driving Modulation menu -> attach song-clock mod to M1!
    app.press_keys(["g", "e", "1"]).unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacro { index: 0 })
        .unwrap();
    assert!(app.editor().macros_focused());
    assert_eq!(app.editor().workspace().macros().slot(), 0);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    let picker = app
        .projection(&Default::default())
        .picker()
        .expect("Macros links picker");
    assert!(
        picker
            .items
            .iter()
            .any(|(name, _, _)| name.contains("Attach")),
        "expected Attach song-clock Modulation option on unmodulated M1, got {:?}",
        picker.items
    );
    app.press_keys(["Esc"]).unwrap();

    app.author(cadence_app::ParamOp::SetMacro {
        index: 0,
        value: 0.5,
    })
    .unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "Macro1Mod".into(),
        target: ParamRef::Macro { index: 0 },
        node: val_node,
    })
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Jump to node"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.editor().workspace().pattern_canvas_focused());
    assert_eq!(app.editor().workspace().selection().node(), Some(val_node));

    // 2. FilterEnv `&` and `x`: add a Filter insert, bind custom env_node_id, test `&` menu & `x` unlink!
    app.author(cadence_app::RackOp::AddEffect {
        rack: RackRef::Master,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let filter_id = app
        .document()
        .project()
        .master
        .chain
        .last()
        .expect("Filter on master")
        .id;
    app.studio(StudioCommand::OpenEffect(filter_id)).unwrap();
    let env_src_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::FilterEnvSource(d) if d == filter_id))
        .expect("FilterEnvSource row");
    app.view(cadence_app::Cursor::Control(env_src_idx)).unwrap();
    // Bind custom Values node as Filter env source.
    app.author(cadence_app::RackOp::SetFilterEnvSource {
        device: filter_id,
        node: Some(val_node),
    })
    .unwrap();
    assert!(matches!(
        app.document().project().device(filter_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id == Some(val_node)
    ));
    // `G → f → d` opens FilterEnv links menu with Jump + Unlink options.
    app.view(cadence_app::Cursor::Control(env_src_idx)).unwrap();
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    let fp_picker = app.projection(&Default::default()).picker().unwrap();
    assert!(fp_picker
        .items
        .iter()
        .any(|(n, _, _)| n.contains("Jump to")));
    assert!(fp_picker.items.iter().any(|(n, _, _)| n.contains("Unlink")));
    app.press_keys(["Esc"]).unwrap();

    // Verify Values node consumers lists BOTH M1 Modulation AND Filter Env!
    app.view(cadence_app::ViewOp::SelectNode { node: val_node })
        .unwrap();
    let pv = pattern_view(&app);
    assert!(
        pv.consumers.iter().any(|c| c.label.contains("M1")),
        "expected M1 consumer chip, got {:?}",
        pv.consumers
    );
    assert!(
        pv.consumers.iter().any(|c| c.label.contains("Filter")),
        "expected Filter Env consumer chip, got {:?}",
        pv.consumers
    );

    // Direct `x` on FilterEnvSource unlinks cleanly back to Groove Bank!
    app.studio(StudioCommand::OpenEffect(filter_id)).unwrap();
    app.view(cadence_app::Cursor::Control(env_src_idx)).unwrap();
    app.press_keys(["x"]).unwrap();
    assert!(matches!(
        app.document().project().device(filter_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id.is_none()
    ));

    // 3. Multi-chain `PickSiteForControlTransform`: Lead has multiple chain sites targeting Saw
    //    (placements + launch slots); `&` -> Add per-note Control -> pick second placement -> pick curve!
    let lead_lane = app
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.rack == saw_id)
        .expect("Saw lane");
    assert!(lead_lane.placements.len() >= 2);
    let second_pl_id = lead_lane.placements[1].id;
    let second_pl_bar = lead_lane.placements[1].start_step / 16 + 1;

    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    let cutoff_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamRef::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Cutoff control");
    app.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Add per-note Control"),
        "Enter".into(),
        "Enter".into(),
        cadence_app::KeyStep::text(format!("/B{second_pl_bar}")),
        "Enter".into(),
        "Enter".into(),
        cadence_app::KeyStep::text("/New inline Values"),
        "Enter".into(),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let wrapped_node = app
        .document()
        .project()
        .placement(second_pl_id)
        .unwrap()
        .1
        .node;
    assert!(
        matches!(
            &app.document().project().node(wrapped_node).unwrap().body,
            NodeBody::Apply {
                op: TransformOp::Control { target },
                ..
            } if target.eq_ignore_ascii_case("cutoff")
        ),
        "PickSiteForControlTransform must wrap the chosen placement chain in Control('cutoff')"
    );
}

#[test]
fn rack_zones_x_unlinks_focused_link_row_without_deleting_active_zone() {
    let mut app = demo_app();
    let saw_id = app.document().project().voice_racks().next().unwrap().id;
    // Duplicate zone so Saw has 2 zones (making zone deletion otherwise possible via `x`).
    app.studio(StudioCommand::OpenRack(RackRef::Rack(saw_id)))
        .unwrap();
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    app.press_keys(["d"]).unwrap();
    let zones_before = app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .zones()
        .len();
    assert_eq!(zones_before, 2);

    // Bind active zone's Gain to M4 so a LINKS MacroBinding row appears inside RackTab::Zones!
    let zone0_id = app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .first_zone()
        .id();
    let zone_gain = ParamRef::Zone {
        rack: saw_id,
        zone: zone0_id,
        param: ZoneParam::Gain,
    };
    app.author(cadence_app::ParamOp::BindMacro {
        index: 3,
        target: zone_gain,
        min: 0.2,
        max: 0.9,
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(3)
            .unwrap()
            .bindings
            .len(),
        1
    );

    // Focus the MacroBinding LINKS row inside Zones tab and press `x`.
    app.studio(StudioCommand::SetRackTab(RackTab::Zones))
        .unwrap();
    let link_idx = app
        .controls()
        .rows()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 3, .. }))
        .expect("MacroBinding LINKS row inside RackTab::Zones");
    app.view(cadence_app::Cursor::Control(link_idx)).unwrap();
    app.press_keys(["x"]).unwrap();

    // Must unlink the Macro binding WITHOUT deleting the active Zone!
    assert_eq!(
        app.document()
            .project()
            .voice_patch(saw_id)
            .unwrap()
            .zones()
            .len(),
        zones_before,
        "x on a LINKS row in Rack Zones must NOT delete the active Zone"
    );
    assert!(
        app.document()
            .project()
            .macro_control(3)
            .unwrap()
            .bindings
            .is_empty(),
        "x on a LINKS row in Rack Zones must unbind the focused MacroBinding"
    );

    // Undo restores the binding cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .project()
            .macro_control(3)
            .unwrap()
            .bindings
            .len(),
        1
    );
}

#[test]
fn jump_to_param_address_covers_all_target_kinds_including_unpinned_rack() {
    let mut app = demo_app();
    let saw_id = app.document().project().voice_racks().next().unwrap().id;
    // Clear all panel_pins on Saw to verify Rack target still lands on Panel slot 0.
    let mut unpinned = app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .clone();
    unpinned.clear_panel_pins();
    app.author(cadence_app::RackOp::SetRackPatch {
        rack: saw_id,
        patch: unpinned,
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .panel_pins()
        .is_empty());

    let zone0 = app
        .document()
        .project()
        .voice_patch(saw_id)
        .unwrap()
        .first_zone();
    let z0_id = zone0.id();
    let mod_id = zone0
        .modules()
        .iter()
        .find(|m| m.kind.tag() == cadence_core::rack::ModuleKindTag::Filter)
        .expect("Filter module")
        .id;
    let cab_id = zone0.cables()[0].id;
    let lead_rack = saw_id;
    let echo_ret = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Echo")
        .expect("Echo return")
        .id;
    let delay_id = app
        .document()
        .project()
        .all_effects()
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert")
        .id;

    // Wrap Lead's first placement in a Transpose stage so we also have a ParamRef::Node target.
    let lead_lane_id = app.document().project().lanes[0].id;
    let first_pl_id = app.document().project().lanes[0].placements[0].id;
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(first_pl_id),
        transform: TransformOp::Transpose { semitones: 5 },
        side: Vec::new(),
        name: Some("LeadTranspose".into()),
    })
    .unwrap();
    let tr_node_id = app
        .document()
        .project()
        .placement(first_pl_id)
        .unwrap()
        .1
        .node;
    let first_section_id = app.document().project().sections[0].id;

    // 7 Sound targets bound on M5 (index 4).
    let sound_targets = vec![
        ParamRef::Rack {
            rack: saw_id,
            param: cadence_core::rack::RackParam::Gain,
        },
        ParamRef::Zone {
            rack: saw_id,
            zone: z0_id,
            param: ZoneParam::Gain,
        },
        ParamRef::Module {
            rack: saw_id,
            zone: z0_id,
            module: mod_id,
            param: ModuleParam::Cutoff,
        },
        ParamRef::Cable {
            rack: saw_id,
            zone: z0_id,
            cable: cab_id,
        },
        ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        ParamRef::Out {
            rack: RackRef::Rack(lead_rack),
            param: OutParam::Pan,
        },
        ParamRef::Send {
            rack: RackRef::Rack(lead_rack),
            target: echo_ret,
        },
    ];
    for &addr in &sound_targets {
        app.author(cadence_app::ParamOp::BindMacro {
            index: 4,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }

    // 5 Score targets bound on M6 (index 5).
    let score_targets = vec![
        ParamRef::Node {
            node: tr_node_id,
            param: NodeParam::Transpose,
        },
        ParamRef::Lane {
            lane: lead_lane_id,
            slot: VoiceSlotParam::Transpose,
        },
        ParamRef::Placement {
            placement: first_pl_id,
            slot: VoiceSlotParam::Dynamics,
        },
        ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        },
        ParamRef::Section {
            section: first_section_id,
            slot: ConductorSlotParam::Tempo,
        },
    ];
    for &addr in &score_targets {
        app.author(cadence_app::ParamOp::BindMacro {
            index: 5,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }

    for (macro_idx, targets) in [(4u8, sound_targets), (5u8, score_targets)] {
        for (b_idx, &addr) in targets.iter().enumerate() {
            app.press_keys(["g", "e", "1"]).unwrap();
            app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectMacroBinding {
                index: macro_idx,
                binding: b_idx,
            })
            .unwrap();
            app.press_keys(["Enter"]).unwrap();
            match addr {
                ParamRef::Rack { rack, .. } => {
                    let focused_target = app.controls().rows()
                        [app.editor().workspace().control_cursor()]
                    .target
                    .clone();
                    assert_eq!(
                        app.editor().workspace().detail(),
                        Detail::Rack(RackRef::Rack(rack))
                    );
                    assert_eq!(
                        app.editor().workspace().rack_ui().tab,
                        RackTab::Panel,
                        "Rack param must open Panel slot 0 even with zero panel_pins"
                    );
                    assert_eq!(app.editor().workspace().rack_ui().panel_slot, 0);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamRef::Zone { rack, .. } => {
                    let focused_target = app.controls().rows()
                        [app.editor().workspace().control_cursor()]
                    .target
                    .clone();
                    assert_eq!(
                        app.editor().workspace().detail(),
                        Detail::Rack(RackRef::Rack(rack))
                    );
                    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamRef::Module { rack, .. } => {
                    let focused_target = app.controls().rows()
                        [app.editor().workspace().control_cursor()]
                    .target
                    .clone();
                    assert_eq!(
                        app.editor().workspace().detail(),
                        Detail::Rack(RackRef::Rack(rack))
                    );
                    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamRef::Cable { rack, cable, .. } => {
                    assert_eq!(
                        app.editor().workspace().detail(),
                        Detail::Rack(RackRef::Rack(rack))
                    );
                    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
                    assert_eq!(
                        app.editor().workspace().rack_ui().patchbay_cable_id,
                        Some(cable)
                    );
                }
                ParamRef::Effect { device, .. } => {
                    let focused_target = app.controls().rows()
                        [app.editor().workspace().control_cursor()]
                    .target
                    .clone();
                    assert_eq!(app.editor().workspace().detail(), Detail::Effect(device));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamRef::Out { rack, .. }
                | ParamRef::Send { rack, .. }
                | ParamRef::RackMod { rack, .. }
                | ParamRef::RackModLink { rack, .. } => {
                    let focused_target = app.controls().rows()
                        [app.editor().workspace().control_cursor()]
                    .target
                    .clone();
                    assert_eq!(app.editor().workspace().detail(), Detail::Rack(rack));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamRef::Node { node, .. } => {
                    assert!(app.editor().workspace().pattern_canvas_focused());
                    assert_eq!(app.editor().workspace().selection().node(), Some(node));
                }
                ParamRef::Lane { lane, .. } => {
                    let lane_rack = app.document().project().lane(lane).unwrap().rack;
                    assert_eq!(app.editor().workspace().selection().lane(), Some(lane));
                    assert_eq!(
                        app.editor().workspace().detail(),
                        Detail::Rack(RackRef::Rack(lane_rack))
                    );
                }
                ParamRef::Placement { placement, .. } => {
                    assert_eq!(
                        app.editor().workspace().selection().placement(),
                        Some(placement)
                    );
                }
                ParamRef::Song { .. } => {
                    let fv = app.frame_view(&AudioSnapshot::default(), "test");
                    assert!(matches!(fv.overlay, Some(OverlayView::SongProperties(_))));
                    app.press_keys(["Esc"]).unwrap();
                }
                ParamRef::Section { .. } => {
                    assert!(matches!(
                        app.editor().workspace().detail(),
                        Detail::Orbit(_)
                    ));
                }
                ParamRef::Macro { .. } => unreachable!("macros are not bound to macros"),
            }
        }
    }
}

#[test]
fn sound_rack_inline_fx_and_rack_modulators_drive_views_radials_and_live_ghost_pan() {
    use cadence_app::view::{DeckView, RackLensVisualView};
    use cadence_app::{RackChainFocus, RadialTarget};
    use cadence_core::mixer::{OutParam, RackModKindTag, RackModTarget, RackRole};

    let mut app = demo_app();

    // Create a Bus Rack, inspect it inside the Sound Rack Lens.
    app.author(cadence_app::RackOp::CreateRack {
        name: "Mod Bus".into(),
        role: RackRole::Bus,
        sound: None,
    })
    .unwrap();
    let bus_id = app
        .document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == "Mod Bus")
        .expect("bus rack created")
        .id;
    let bus_ref = RackRef::Rack(bus_id);
    assert_eq!(app.editor().workspace().detail(), Detail::Rack(bus_ref));
    assert_eq!(
        app.editor().workspace().rack_chain_focus(bus_ref),
        RackChainFocus::Overview
    );

    // Adding an Effect while already viewing that Rack focuses it inline instead of leaving Rack.
    app.author(cadence_app::RackOp::AddEffect {
        rack: bus_ref,
        kind: cadence_core::mixer::EffectKindTag::Filter,
    })
    .unwrap();
    let fx_id = app.document().project().rack(bus_id).unwrap().chain[0].id;
    assert_eq!(app.editor().workspace().detail(), Detail::Rack(bus_ref));
    assert_eq!(
        app.editor().workspace().rack_chain_focus(bus_ref),
        RackChainFocus::Effect(fx_id)
    );

    // Add a rack-level LFO modulator via radial and verify inline focus switches to it.
    app.pointer_overlay(cadence_app::pointer::OverlayOp::OpenRadial {
        target: RadialTarget::AddRackModulator { rack: bus_ref },
        anchor_x: 320.0,
        anchor_y: 240.0,
    })
    .unwrap();
    app.press_keys(["1"]).unwrap(); // Add LFO
    let lfo_id = app.document().project().rack(bus_id).unwrap().modulators[0].id;
    assert_eq!(
        app.editor().workspace().rack_chain_focus(bus_ref),
        RackChainFocus::Modulator(lfo_id)
    );

    // Link LFO → Out Pan (+50%) and verify live LFO ghost projection in FrameView.
    app.author(cadence_app::RackOp::AddModLink {
        rack: bus_ref,
        from_mod: lfo_id,
        target: RackModTarget::Out {
            param: OutParam::Pan,
        },
        amount: 0.5,
    })
    .unwrap();
    // Set LFO rate to 2 Hz free-running (default Sine bipolar).
    app.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::RackMod {
            rack: bus_ref,
            modulator: lfo_id,
            param: cadence_core::rack::ModuleParam::LfoRate,
        },
        value: 2.0,
    })
    .unwrap();

    // Switch back to Overview and verify FrameView projects live FX visual card, LFO card, and
    // live modulated Out Pan (at step 1, 120 BPM = 0.125 s → 2 Hz sine peak = +1.0 * 0.5 → Pan ~ 1.0).
    app.pointer_chain(cadence_app::pointer::ChainOp::FocusRackChain {
        rack: bus_ref,
        focus: RackChainFocus::Overview,
    })
    .unwrap();
    let mut meter = cadence_core::runtime::RackMeter {
        rack: bus_ref,
        ..Default::default()
    };
    meter.modulators[0] = cadence_core::runtime::RackModOutput::new(lfo_id, 1.0);
    let snap = AudioSnapshot {
        rack_meters: vec![meter],
        playing: true,
        absolute_step: 1,
        step_fraction: 0.0,
        ..AudioSnapshot::default()
    };
    let fv = app.frame_view(&snap, "test");
    let rack_view = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Rack(r) if r.rack_ref == bus_ref => Some(r),
            _ => None,
        })
        .expect("Bus Sound Rack view present");
    assert_eq!(rack_view.chain_focus, RackChainFocus::Overview);
    assert_eq!(rack_view.chain_effects.len(), 1);
    assert!(!rack_view.chain_effects[0].hero_controls.is_empty());
    assert_eq!(rack_view.chain_modulators.len(), 1);
    assert_eq!(rack_view.chain_modulators[0].links.len(), 1);
    if let RackLensVisualView::Bus(bus_view) = &rack_view.visual {
        let pan_ctrl = bus_view
            .out_controls
            .iter()
            .find(|c| {
                c.address
                    == Some(ParamRef::Out {
                        rack: bus_ref,
                        param: OutParam::Pan,
                    })
            })
            .expect("Out Pan control");
        assert!(
            pan_ctrl.driver_pills.iter().any(|p| p == "LFO"),
            "Out Pan should display rack LFO driver pill, got {:?}",
            pan_ctrl.driver_pills
        );
        let live_pan = pan_ctrl.normalized.expect("normalized pan");
        assert!(
            (live_pan - 0.5).abs() > 0.15,
            "Live LFO should modulate Pan away from center 0.5, got {live_pan}"
        );
    } else {
        panic!("expected BusRackView");
    }

    // Add an Envelope modulator and verify AddRackModLink radial stays within <=8 petals.
    app.author(cadence_app::RackOp::AddModulator {
        rack: bus_ref,
        kind: RackModKindTag::Env,
        name: None,
    })
    .unwrap();
    let env_id = app.document().project().rack(bus_id).unwrap().modulators[1].id;
    app.pointer_overlay(cadence_app::pointer::OverlayOp::OpenRadial {
        target: RadialTarget::AddRackModLink {
            rack: bus_ref,
            modulator: env_id,
        },
        anchor_x: 320.0,
        anchor_y: 240.0,
    })
    .unwrap();
    let fv_rad = app.frame_view(&AudioSnapshot::default(), "test");
    if let Some(OverlayView::Radial(r)) = fv_rad.overlay {
        assert!(!r.petals.is_empty());
        assert!(r.petals.len() <= cadence_app::MAX_RADIAL_PETALS);
    } else {
        panic!("expected AddRackModLink radial overlay");
    }
    app.press_keys(["Esc"]).unwrap();

    // Bypass & remove modulator cleanly with undo.
    app.pointer_chain(cadence_app::pointer::ChainOp::ToggleRackModulatorBypass {
        rack: bus_ref,
        modulator: env_id,
    })
    .unwrap();
    assert!(
        app.document()
            .project()
            .rack(bus_id)
            .unwrap()
            .modulator(env_id)
            .unwrap()
            .bypassed
    );
    app.pointer_chain(cadence_app::pointer::ChainOp::RemoveRackModulator {
        rack: bus_ref,
        modulator: env_id,
    })
    .unwrap();
    assert!(app
        .document()
        .project()
        .rack(bus_id)
        .unwrap()
        .modulator(env_id)
        .is_none());
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app
        .document()
        .project()
        .rack(bus_id)
        .unwrap()
        .modulator(env_id)
        .is_some());
}
