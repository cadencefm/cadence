//! Integration tests for universal `&` / `gl` link menus, live driver pills, `Values` node
//! downstream consumer chips, per-note `TransformOp::Control` CRUD, and `WorkflowKind::Modulation` targeting.
use super::common::demo_app;
use cadence_app::drafts::{DraftField, WorkflowContext, WorkflowDraft, WorkflowKind};
use cadence_app::view::{ControlView, DeckView, OverlayView, PatternDeckView};
use cadence_app::{Action, App, ChainSite, ControlTarget, Detail, MixerSlot, PointerOp, RackTab};
use cadence_core::material::{NodeBody, NodeType, TransformOp, ValueUnit};
use cadence_core::mixer::{ChannelParam, ChannelRef, EffectKind, EffectParam};
use cadence_core::params::{ConductorSlotParam, NodeParam, ParamAddress, VoiceSlotParam};
use cadence_core::presets::PresetCatalog;
use cadence_core::rack::{ModuleParam, ZoneParam};
use cadence_core::runtime::AudioSnapshot;

fn deck_controls(app: &App) -> Vec<ControlView> {
    let fv = app.frame_view(&AudioSnapshot::default(), "test");
    fv.decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Instrument(i) => Some(i.controls),
            DeckView::Object(o) => Some(o.controls),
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
    let saw_id = app.project().instruments[0].id;
    let lead_ch = app.project().mixer.channels[0].id;
    let delay_id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert in demo")
        .id;

    // 1. Open Rack Panel on Saw, focus Filter Cutoff, press `G → f → d` -> bind to M2.
    app.press_keys(["3"]).unwrap();
    assert_eq!(app.detail(), Detail::Instrument(saw_id));
    let cutoff_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Filter Cutoff control on Saw Panel");
    let ControlTarget::Param(cutoff_addr) = app.control_descriptors()[cutoff_idx].target else {
        unreachable!();
    };
    app.set_control_cursor(cutoff_idx);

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
    assert!(app.project().modulations.iter().any(|m| {
        m.target
            .as_instrument()
            .is_some_and(|(instrument, _)| instrument == saw_id)
    }));

    // 3. Press `G → f → d` on Cutoff -> Jump to driving Values node, inspect consumer chips, press `G → f → d` -> jump back!
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Jump to Mod node"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.pattern_canvas_focused());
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
    assert_eq!(app.detail(), Detail::Instrument(saw_id));
    assert!(matches!(
        app.control_descriptors()
            .get(app.control_cursor())
            .map(|c| c.target.clone()),
        Some(ControlTarget::Param(addr)) if addr == cutoff_addr
    ));

    // 4. Focus the M2 MacroBinding row inside `gi` LINKS and press `x` -> unbinds cleanly!
    let link_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 1, .. }))
        .expect("MacroBinding control in gi LINKS");
    app.set_control_cursor(link_idx);
    app.press_keys(["x"]).unwrap();
    assert!(app
        .project()
        .macro_control(1)
        .is_some_and(|m| m.bindings.is_empty()));

    // 5. Verify `G → f → d` works on Rack Patchbay cable and Rack Zones (`ZoneParam::Gain`).
    app.rack_ui_mut().tab = RackTab::Patchbay;
    let first_cab = app.instrument(saw_id).unwrap().rack.zones[0].cables[0].id;
    app.rack_ui_mut().patchbay_cable_id = Some(first_cab);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.rack_ui_mut().tab = RackTab::Zones;
    let zone_gain_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Zone {
                    param: ZoneParam::Gain,
                    ..
                })
            )
        })
        .expect("Zone Gain control");
    app.set_control_cursor(zone_gain_idx);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // 6. Verify `G → f → d` from Mixer Fader/Pan -> binds Lead Gain to M3, and Detail::Channel shows `M3` pill!
    app.press_keys(["4"]).unwrap();
    app.set_selected_channel(ChannelRef::Channel(lead_ch));
    app.view_state_mut().mixer_slot = MixerSlot::Fader;
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bind to Macro"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::text("/M3"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.project().macro_control(2).is_some_and(|m| {
        m.bindings.iter().any(|b| {
            b.target
                == ParamAddress::Channel {
                    channel: ChannelRef::Channel(lead_ch),
                    param: ChannelParam::Gain,
                }
        })
    }));
    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(lead_ch),
    })
    .unwrap();
    let ch_controls = deck_controls(&app);
    let ch_gain = ch_controls
        .iter()
        .find(|c| c.label == "Trim")
        .expect("Channel Gain (Trim) ControlView");
    assert!(
        ch_gain.driver_pills.iter().any(|p| p == "M3"),
        "Detail::Channel Gain must display M3 driver pill, got {:?}",
        ch_gain.driver_pills
    );

    // 7. Verify `&` from Detail::Effect (Delay Mix) -> binds to M4 and shows `M4` pill!
    app.open_effect(delay_id).unwrap();
    assert_eq!(app.detail(), Detail::Effect(delay_id));
    let mix_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Effect {
                    param: EffectParam::Mix,
                    ..
                })
            )
        })
        .expect("Delay Mix control");
    app.set_control_cursor(mix_idx);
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
        .project()
        .modulations
        .iter()
        .find(|m| {
            m.target
                .as_instrument()
                .is_some_and(|(instrument, _)| instrument == saw_id)
        })
        .unwrap()
        .node;
    app.press_keys(["g", "w"]).unwrap();
    app.view_state_mut().bank_mode = cadence_app::BankMode::Material;
    app.set_selected_node(Some(val_node_id));
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();
}

#[test]
fn per_note_control_transform_crud_driver_pills_and_undo() {
    let mut app = demo_app();
    let lead_lane_id = app.project().lanes[0].id;
    let saw_id = app.lane(lead_lane_id).unwrap().instrument;
    let first_pl_id = app.lane(lead_lane_id).unwrap().placements[0].id;
    let first_pl_orig_node = app.lane(lead_lane_id).unwrap().placements[0].node;
    let nodes_before = app.project().nodes.len();

    // 1. Open Detail::Instrument(Saw), focus Filter Cutoff, press `&` ->
    //    `+ Add per-note Control 'cutoff'…` -> choose `Lead · B1 Motif` -> `+ New inline Values curve`
    //    (atomic 1-transaction creation of inline curve + unnamed Control stage!).
    app.open_instrument(saw_id).unwrap();
    assert_eq!(app.detail(), Detail::Instrument(saw_id));
    let cutoff_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Cutoff control on Saw");
    app.set_control_cursor(cutoff_idx);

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
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(
        app.project().nodes.len(),
        nodes_before + 2,
        "creating inline per-note Control adds both curve and Control stage in one transaction"
    );
    let stage_id = app
        .lane(lead_lane_id)
        .unwrap()
        .placements
        .iter()
        .find(|p| p.id == first_pl_id)
        .unwrap()
        .node;
    assert_ne!(stage_id, first_pl_orig_node);
    let curve_id = match &app.node(stage_id).unwrap().body {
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
    assert!(app.pattern_canvas_focused());
    assert_eq!(app.selected_node(), Some(curve_id));

    // Unified `param_is_controlled` + driver pills must mark Cutoff controlled by `Ctrl:Lead`!
    app.open_instrument(saw_id).unwrap();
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

    // 2. Focus the ControlStage row inside Detail::Instrument LINKS:
    //    `Enter` jumps to curve node, `&` toggles bypass (removing pill while bypassed),
    //    and `x` unwraps + collects inline nodes with single Undo!
    let ctrl_row = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::ControlStage { stage, curve }
                    if stage == stage_id && curve == curve_id
            )
        })
        .expect("ControlStage row in Detail::Instrument LINKS");
    app.set_control_cursor(ctrl_row);
    app.press_keys(["Enter"]).unwrap();
    assert!(app.pattern_canvas_focused());
    assert_eq!(app.selected_node(), Some(curve_id));

    // Re-open Detail::Instrument, focus ControlStage, `G → f → d` -> Bypass Control cutoff.
    app.open_instrument(saw_id).unwrap();
    app.set_control_cursor(ctrl_row);
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Bypass Control"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.node(stage_id).unwrap().body.is_bypassed());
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
    app.set_control_cursor(ctrl_row);
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Enable Control"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(!app.node(stage_id).unwrap().body.is_bypassed());

    // Direct `x` unwraps the Control stage and collects both unnamed nodes; `u` restores them!
    app.set_control_cursor(ctrl_row);
    app.press_keys(["x"]).unwrap();
    assert_eq!(
        app.lane(lead_lane_id)
            .unwrap()
            .placements
            .iter()
            .find(|p| p.id == first_pl_id)
            .unwrap()
            .node,
        first_pl_orig_node
    );
    assert_eq!(
        app.project().nodes.len(),
        nodes_before,
        "unwrapping unnamed Control stage collects both stage and single-use inline curve"
    );

    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.lane(lead_lane_id)
            .unwrap()
            .placements
            .iter()
            .find(|p| p.id == first_pl_id)
            .unwrap()
            .node,
        stage_id
    );
    assert_eq!(app.project().nodes.len(), nodes_before + 2);
}

#[test]
fn modulation_workflow_targets_focused_mixer_channel_unconfigured_macros_and_automatable_zone_params(
) {
    let mut app = demo_app();
    let bass_ch = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Bass")
        .expect("Bass channel")
        .id;
    let music_ch = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Music")
        .expect("Music group channel")
        .id;
    let echo_ret = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Echo")
        .expect("Echo return")
        .id;

    // 1. From Mixer (`4`) on Bass channel Pan slot, `Ctrl+n → y` must pre-fill Bass Pan (NOT background Saw instrument!).
    app.press_keys(["4"]).unwrap();
    app.set_selected_channel(ChannelRef::Channel(bass_ch));
    app.view_state_mut().mixer_slot = MixerSlot::Pan;
    let mods_before = app.project().modulations.len();
    app.press_keys(["Ctrl+n", "y", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert_eq!(app.project().modulations.len(), mods_before + 1);
    assert_eq!(
        app.project().modulations.last().unwrap().target,
        ParamAddress::Channel {
            channel: ChannelRef::Channel(bass_ch),
            param: ChannelParam::Pan,
        }
    );

    // 2. From Mixer (`4`) on Music channel Send slot (Music -> Echo), `Ctrl+n → y` pre-fills Send target!
    app.set_selected_channel(ChannelRef::Channel(music_ch));
    app.view_state_mut().mixer_slot = MixerSlot::Send(0);
    app.press_keys(["Ctrl+n", "y", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(
        app.project().modulations.last().unwrap().target,
        ParamAddress::Send {
            channel: ChannelRef::Channel(music_ch),
            target: echo_ret
        }
    );

    // 3. Targeting an unconfigured Macro slot (M8) via `Ctrl+n → y` atomically creates M8 + Modulation in one transaction!
    // Macro target skips ModParam: /M8<Enter> locks filter, <Enter> selects M8, <Enter> commits Name.
    assert!(app.project().macro_control(7).is_none());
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
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.project().macro_control(7).is_some());
    assert_eq!(
        app.project().modulations.last().unwrap().target,
        ParamAddress::Macro { index: 7 }
    );
    // Single Undo removes BOTH the Modulation and the auto-created M8 slot!
    app.apply(Action::Undo).unwrap();
    assert!(app.project().macro_control(7).is_none());
    assert!(app
        .project()
        .modulations
        .iter()
        .all(|m| m.target != ParamAddress::Macro { index: 7 }));

    // 4. Verify `WorkflowDraft` `DraftField::ModParam` derives ZoneParam choices from `ZoneParam::ALL.filter(is_automatable)`.
    let project = app.project();
    let presets = PresetCatalog::empty();
    let ctx = WorkflowContext {
        instrument: Some(project.instruments[0].id),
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
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert in demo")
        .id;
    let lead_ch = app.project().mixer.channels[0].id;
    let echo_ret = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Echo")
        .expect("Echo return")
        .id;
    let val_node = app
        .project()
        .nodes
        .iter()
        .find(|n| {
            app.project()
                .node_type(n.id)
                .is_ok_and(|t| t == NodeType::Values(ValueUnit::Normalized))
        })
        .expect("normalized Values node")
        .id;

    // Bind Delay Mix to M2 (binding 0) and attach a song-clock Modulation to Delay Feedback.
    let delay_mix = ParamAddress::Effect {
        device: delay_id,
        param: EffectParam::Mix,
    };
    app.apply(Action::BindMacro {
        index: 1,
        target: delay_mix,
        min: 0.1,
        max: 0.8,
    })
    .unwrap();
    app.apply(Action::AddModulation {
        name: "DelayFbAuto".into(),
        target: ParamAddress::Effect {
            device: delay_id,
            param: EffectParam::Feedback,
        },
        node: val_node,
    })
    .unwrap();

    // 1. Inspect Detail::Effect LINKS rows: must emit typed ModulationLink and MacroBinding targets.
    app.open_effect(delay_id).unwrap();
    assert_eq!(app.detail(), Detail::Effect(delay_id));
    let mod_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::ModulationLink { node, .. } if node == val_node
            )
        })
        .expect("Detail::Effect ModulationLink row");
    let mac_idx = app
        .control_descriptors()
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
    app.set_control_cursor(mod_idx);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.set_control_cursor(mac_idx);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // `Enter` on Effect MacroBinding jumps directly to Macros on exact slot & binding index!
    app.set_control_cursor(mac_idx);
    app.press_keys(["Enter"]).unwrap();
    assert!(app.macros_focused());
    assert_eq!(app.view_state().macro_cursor, 1);
    assert_eq!(app.view_state().macro_binding_cursor, Some(0));

    // `G → e → s` and `Enter` on Effect ModulationLink jump cleanly to the driving Values node!
    app.open_effect(delay_id).unwrap();
    app.set_control_cursor(mod_idx);
    app.press_keys(["g", "e", "s"]).unwrap();
    assert!(app.pattern_canvas_focused());
    assert_eq!(app.selected_node(), Some(val_node));

    app.open_effect(delay_id).unwrap();
    app.set_control_cursor(mod_idx);
    app.press_keys(["Enter"]).unwrap();
    assert!(app.pattern_canvas_focused());
    assert_eq!(app.selected_node(), Some(val_node));

    // `x` unlinks both ModulationLink and MacroBinding cleanly on Detail::Effect.
    app.open_effect(delay_id).unwrap();
    let mod_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::ModulationLink { .. }))
        .unwrap();
    app.set_control_cursor(mod_idx);
    app.press_keys(["x"]).unwrap();
    assert!(!app
        .project()
        .modulations
        .iter()
        .any(|m| m.name == "DelayFbAuto"));

    let mac_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 1, .. }))
        .unwrap();
    app.set_control_cursor(mac_idx);
    app.press_keys(["x"]).unwrap();
    assert!(app
        .project()
        .macro_control(1)
        .is_some_and(|m| m.bindings.is_empty()));

    // 2. Detail::Channel Macro LINKS rows for Gain, Pan, and Send + Enter jump + x unbind!
    for addr in [
        ParamAddress::Channel {
            channel: ChannelRef::Channel(lead_ch),
            param: ChannelParam::Gain,
        },
        ParamAddress::Channel {
            channel: ChannelRef::Channel(lead_ch),
            param: ChannelParam::Pan,
        },
        ParamAddress::Send {
            channel: ChannelRef::Channel(lead_ch),
            target: echo_ret,
        },
    ] {
        app.apply(Action::BindMacro {
            index: 2,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }

    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(lead_ch),
    })
    .unwrap();
    assert_eq!(app.detail(), Detail::Channel(ChannelRef::Channel(lead_ch)));
    let ch_macro_rows: Vec<(usize, String)> = app
        .control_descriptors()
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.target, ControlTarget::MacroBinding { index: 2, .. }))
        .map(|(i, c)| (i, c.label.clone()))
        .collect();
    assert_eq!(
        ch_macro_rows.len(),
        3,
        "Detail::Channel must emit LINKS rows for Channel Gain, Pan, and Send macro bindings: {ch_macro_rows:?}"
    );
    assert!(ch_macro_rows.iter().any(|(_, l)| l.contains("Gain")));
    assert!(ch_macro_rows.iter().any(|(_, l)| l.contains("Pan")));
    assert!(ch_macro_rows.iter().any(|(_, l)| l.contains("Send → Echo")));

    // `G → f → d` opens links menu, `Enter` jumps to exact Macro binding, and `x` unbinds.
    app.set_control_cursor(ch_macro_rows[1].0);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    app.press_keys(["Enter"]).unwrap();
    assert!(app.macros_focused());
    assert_eq!(app.view_state().macro_cursor, 2);
    assert_eq!(app.view_state().macro_binding_cursor, Some(1));

    app.apply(Action::SelectChannel {
        channel: ChannelRef::Channel(lead_ch),
    })
    .unwrap();
    app.set_control_cursor(ch_macro_rows[2].0);
    app.press_keys(["x"]).unwrap();
    assert_eq!(app.project().macro_control(2).unwrap().bindings.len(), 2);
}

#[test]
fn macros_links_filter_env_links_multi_chain_control_and_values_consumers() {
    let mut app = demo_app();
    let saw_id = app.project().instruments[0].id;
    let val_node = app
        .project()
        .nodes
        .iter()
        .find(|n| {
            app.project()
                .node_type(n.id)
                .is_ok_and(|t| t == NodeType::Values(ValueUnit::Normalized))
        })
        .expect("Values node")
        .id;

    // 1. Macros `G → f → d` on M1 dial header opens driving Modulation menu -> attach song-clock mod to M1!
    app.press_keys(["g", "e", "1"]).unwrap();
    app.apply_pointer_op(PointerOp::SelectMacro { index: 0 })
        .unwrap();
    assert!(app.macros_focused());
    assert_eq!(app.view_state().macro_cursor, 0);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let picker = app.picker_view().expect("Macros links picker");
    assert!(
        picker
            .items
            .iter()
            .any(|(name, _, _)| name.contains("Attach")),
        "expected Attach song-clock Modulation option on unmodulated M1, got {:?}",
        picker.items
    );
    app.press_keys(["Esc"]).unwrap();

    app.apply(Action::SetMacro {
        index: 0,
        value: 0.5,
    })
    .unwrap();
    app.apply(Action::AddModulation {
        name: "Macro1Mod".into(),
        target: ParamAddress::Macro { index: 0 },
        node: val_node,
    })
    .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("gfd/Jump to node"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.pattern_canvas_focused());
    assert_eq!(app.selected_node(), Some(val_node));

    // 2. FilterEnv `&` and `x`: add a Filter insert, bind custom env_node_id, test `&` menu & `x` unlink!
    app.apply(Action::AddEffect {
        channel: ChannelRef::Master,
        kind: "filter".into(),
    })
    .unwrap();
    let filter_id = app
        .project()
        .mixer
        .master
        .inserts
        .last()
        .expect("Filter on master")
        .id;
    app.open_effect(filter_id).unwrap();
    let env_src_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::FilterEnvSource(d) if d == filter_id))
        .expect("FilterEnvSource row");
    app.set_control_cursor(env_src_idx);
    // Bind custom Values node as Filter env source.
    app.apply(Action::SetFilterEnvSource {
        device: filter_id,
        node: Some(val_node),
    })
    .unwrap();
    assert!(matches!(
        app.effect(filter_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id == Some(val_node)
    ));
    // `G → f → d` opens FilterEnv links menu with Jump + Unlink options.
    app.set_control_cursor(env_src_idx);
    app.press_keys(["g", "f", "d"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    let fp_picker = app.picker_view().unwrap();
    assert!(fp_picker
        .items
        .iter()
        .any(|(n, _, _)| n.contains("Jump to")));
    assert!(fp_picker.items.iter().any(|(n, _, _)| n.contains("Unlink")));
    app.press_keys(["Esc"]).unwrap();

    // Verify Values node consumers lists BOTH M1 Modulation AND Filter Env!
    app.apply(Action::SelectNode { node: val_node }).unwrap();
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
    app.open_effect(filter_id).unwrap();
    app.set_control_cursor(env_src_idx);
    app.press_keys(["x"]).unwrap();
    assert!(matches!(
        app.effect(filter_id).unwrap().1.kind,
        EffectKind::Filter(fp) if fp.env_node_id.is_none()
    ));

    // 3. Multi-chain `PickSiteForControlTransform`: Lead has multiple chain sites targeting Saw
    //    (placements + launch slots); `&` -> Add per-note Control -> pick second placement -> pick curve!
    let lead_lane = app
        .project()
        .lanes
        .iter()
        .find(|l| l.instrument == saw_id)
        .expect("Saw lane");
    assert!(lead_lane.placements.len() >= 2);
    let second_pl_id = lead_lane.placements[1].id;
    let second_pl_bar = lead_lane.placements[1].start_step / 16 + 1;

    app.open_instrument(saw_id).unwrap();
    let cutoff_idx = app
        .control_descriptors()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(ParamAddress::Module {
                    param: ModuleParam::Cutoff,
                    ..
                })
            )
        })
        .expect("Cutoff control");
    app.set_control_cursor(cutoff_idx);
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
    assert_eq!(app.mode_name(), "STUDIO");
    let wrapped_node = app.placement(second_pl_id).unwrap().1.node;
    assert!(
        matches!(
            &app.node(wrapped_node).unwrap().body,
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
    let saw_id = app.project().instruments[0].id;
    // Duplicate zone so Saw has 2 zones (making zone deletion otherwise possible via `x`).
    app.open_instrument(saw_id).unwrap();
    app.rack_ui_mut().tab = RackTab::Zones;
    app.press_keys(["d"]).unwrap();
    let zones_before = app.instrument(saw_id).unwrap().rack.zones.len();
    assert_eq!(zones_before, 2);

    // Bind active zone's Gain to M4 so a LINKS MacroBinding row appears inside RackTab::Zones!
    let zone0_id = app.instrument(saw_id).unwrap().rack.zones[0].id;
    let zone_gain = ParamAddress::Zone {
        instrument: saw_id,
        zone: zone0_id,
        param: ZoneParam::Gain,
    };
    app.apply(Action::BindMacro {
        index: 3,
        target: zone_gain,
        min: 0.2,
        max: 0.9,
    })
    .unwrap();
    assert_eq!(app.project().macro_control(3).unwrap().bindings.len(), 1);

    // Focus the MacroBinding LINKS row inside Zones tab and press `x`.
    app.rack_ui_mut().tab = RackTab::Zones;
    let link_idx = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::MacroBinding { index: 3, .. }))
        .expect("MacroBinding LINKS row inside RackTab::Zones");
    app.set_control_cursor(link_idx);
    app.press_keys(["x"]).unwrap();

    // Must unlink the Macro binding WITHOUT deleting the active Zone!
    assert_eq!(
        app.instrument(saw_id).unwrap().rack.zones.len(),
        zones_before,
        "x on a LINKS row in Rack Zones must NOT delete the active Zone"
    );
    assert!(
        app.project().macro_control(3).unwrap().bindings.is_empty(),
        "x on a LINKS row in Rack Zones must unbind the focused MacroBinding"
    );

    // Undo restores the binding cleanly.
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().macro_control(3).unwrap().bindings.len(), 1);
}

#[test]
fn jump_to_param_address_covers_all_target_kinds_including_unpinned_rack() {
    let mut app = demo_app();
    let saw_id = app.project().instruments[0].id;
    // Clear all panel_pins on Saw to verify Rack target still lands on Panel slot 0.
    let mut unpinned = app.instrument(saw_id).unwrap().rack.clone();
    unpinned.panel_pins.clear();
    app.apply(Action::SetRack {
        instrument: saw_id,
        rack: unpinned,
    })
    .unwrap();
    assert!(app.instrument(saw_id).unwrap().rack.panel_pins.is_empty());

    let zone0 = &app.instrument(saw_id).unwrap().rack.zones[0];
    let z0_id = zone0.id;
    let mod_id = zone0
        .modules
        .iter()
        .find(|m| m.kind.tag() == cadence_core::rack::ModuleKindTag::Filter)
        .expect("Filter module")
        .id;
    let cab_id = zone0.cables[0].id;
    let lead_ch = app.project().mixer.channels[0].id;
    let echo_ret = app
        .project()
        .mixer
        .channels
        .iter()
        .find(|c| c.name == "Echo")
        .expect("Echo return")
        .id;
    let delay_id = app
        .project()
        .mixer
        .channels
        .iter()
        .flat_map(|c| c.inserts.iter())
        .find(|d| matches!(d.kind, EffectKind::Delay(_)))
        .expect("Delay insert")
        .id;

    // Wrap Lead's first placement in a Transpose stage so we also have a ParamAddress::Node target.
    let lead_lane_id = app.project().lanes[0].id;
    let first_pl_id = app.project().lanes[0].placements[0].id;
    app.apply(Action::Wrap {
        site: ChainSite::Placement(first_pl_id),
        transform: TransformOp::Transpose { semitones: 5 },
        side: Vec::new(),
        name: Some("LeadTranspose".into()),
    })
    .unwrap();
    let tr_node_id = app.placement(first_pl_id).unwrap().1.node;
    let first_section_id = app.project().sections[0].id;

    // 7 Sound targets bound on M5 (index 4).
    let sound_targets = vec![
        ParamAddress::Rack {
            instrument: saw_id,
            param: cadence_core::rack::RackParam::Gain,
        },
        ParamAddress::Zone {
            instrument: saw_id,
            zone: z0_id,
            param: ZoneParam::Gain,
        },
        ParamAddress::Module {
            instrument: saw_id,
            zone: z0_id,
            module: mod_id,
            param: ModuleParam::Cutoff,
        },
        ParamAddress::Cable {
            instrument: saw_id,
            zone: z0_id,
            cable: cab_id,
        },
        ParamAddress::Effect {
            device: delay_id,
            param: EffectParam::Mix,
        },
        ParamAddress::Channel {
            channel: ChannelRef::Channel(lead_ch),
            param: ChannelParam::Pan,
        },
        ParamAddress::Send {
            channel: ChannelRef::Channel(lead_ch),
            target: echo_ret,
        },
    ];
    for &addr in &sound_targets {
        app.apply(Action::BindMacro {
            index: 4,
            target: addr,
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
    }

    // 5 Score targets bound on M6 (index 5).
    let score_targets = vec![
        ParamAddress::Node {
            node: tr_node_id,
            param: NodeParam::Transpose,
        },
        ParamAddress::Lane {
            lane: lead_lane_id,
            slot: VoiceSlotParam::Transpose,
        },
        ParamAddress::Placement {
            placement: first_pl_id,
            slot: VoiceSlotParam::Dynamics,
        },
        ParamAddress::Song {
            slot: ConductorSlotParam::Tempo,
        },
        ParamAddress::Section {
            section: first_section_id,
            slot: ConductorSlotParam::Tempo,
        },
    ];
    for &addr in &score_targets {
        app.apply(Action::BindMacro {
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
            app.apply_pointer_op(PointerOp::SelectMacroBinding {
                index: macro_idx,
                binding: b_idx,
            })
            .unwrap();
            app.press_keys(["Enter"]).unwrap();
            match addr {
                ParamAddress::Rack { instrument, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Instrument(instrument));
                    assert_eq!(
                        app.rack_ui().tab,
                        RackTab::Panel,
                        "Rack param must open Panel slot 0 even with zero panel_pins"
                    );
                    assert_eq!(app.rack_ui().panel_slot, 0);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Zone { instrument, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Instrument(instrument));
                    assert_eq!(app.rack_ui().tab, RackTab::Zones);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Module { instrument, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Instrument(instrument));
                    assert_eq!(app.rack_ui().tab, RackTab::Panel);
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Cable {
                    instrument, cable, ..
                } => {
                    assert_eq!(app.detail(), Detail::Instrument(instrument));
                    assert_eq!(app.rack_ui().tab, RackTab::Patchbay);
                    assert_eq!(app.rack_ui().patchbay_cable_id, Some(cable));
                }
                ParamAddress::Effect { device, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Effect(device));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Channel { channel, .. } | ParamAddress::Send { channel, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Channel(channel));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Node { node, .. } => {
                    assert!(app.pattern_canvas_focused());
                    assert_eq!(app.selected_node(), Some(node));
                }
                ParamAddress::Lane { lane, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Lane(lane));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Placement { placement, .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert_eq!(app.detail(), Detail::Placement(placement));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Song { .. } => {
                    let fv = app.frame_view(&AudioSnapshot::default(), "test");
                    assert!(matches!(fv.overlay, Some(OverlayView::SongProperties(_))));
                    app.press_keys(["Esc"]).unwrap();
                }
                ParamAddress::Section { .. } => {
                    let focused_target = app.control_descriptors()[app.control_cursor()]
                        .target
                        .clone();
                    assert!(matches!(app.detail(), Detail::Section(_)));
                    assert!(matches!(focused_target, ControlTarget::Param(a) if a == addr));
                }
                ParamAddress::Macro { .. } => unreachable!("macros are not bound to macros"),
            }
        }
    }
}
