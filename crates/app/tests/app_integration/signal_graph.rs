//! Integration tests for the interactive Signal Graph and Composition Graph (`gG` / `v`),
//! including Effect/Rack/Lane/Node selection, direct cable authoring/unlinking,
//! Filter envelope trigger routing, and live sounding path projection.
use super::common::{demo_app, empty_app};
use cadence_app::view::{DeckView, GraphDeckView, GraphEdgeKind, GraphTarget};
use cadence_app::workflow::SoundChoice;
use cadence_app::{
    Action, App, ChainSite, ControlTarget, DeckKind, Detail, GraphMode, PlacedSound,
};
use cadence_core::material::{NodeBody, PhaseMode, TransformOp, ValuePoint, ValueUnit, VoiceSlots};
use cadence_core::mixer::{EffectKind, FilterPatch, OutParam, RackRef, RackRole, RackSend};
use cadence_core::music::NoteEvent;
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::rack::{ModuleKind, ModuleParam, RackTemplate};
use cadence_core::runtime::AudioSnapshot;

fn degree_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .filter_map(|(step, deg)| deg.map(|d| NoteEvent::degree(step as u32, d)))
        .collect()
}

fn graph_view(app: &App) -> GraphDeckView {
    let fv = app.frame_view(&AudioSnapshot::default(), "test");
    fv.decks
        .into_iter()
        .find_map(|d| match d.view {
            DeckView::Graph(g) => Some(g),
            _ => None,
        })
        .expect("GraphDeckView")
}

fn select_graph_target(app: &mut App, target: GraphTarget) {
    let g = graph_view(app);
    for (c, col) in g.columns.iter().enumerate() {
        for (r, node) in col.nodes.iter().enumerate() {
            if node.target == target {
                app.apply_pointer_op(crate::common::focused_source(app).graph(
                    cadence_app::pointer::GraphOp::SelectNode {
                        col: c,
                        row: r,
                        open: false,
                    },
                ))
                .unwrap();
                return;
            }
        }
    }
    panic!("GraphTarget {target:?} not found in Signal Graph");
}

#[test]
fn signal_graph_effect_and_rack_selection_and_direct_cable_workflows() {
    let mut app = demo_app();

    // Add a Bus rack, a Return rack, and an insert Effect on Saw rack so all node kinds exist.
    let saw_rack = app.project().racks[0].id;
    app.apply(Action::CreateRack {
        name: "MusicGrp".into(),
        role: RackRole::Bus,
        sound: None,
    })
    .unwrap();
    let grp_id = app
        .project()
        .racks
        .iter()
        .find(|r| r.name == "MusicGrp")
        .unwrap()
        .id;
    app.apply(Action::CreateRack {
        name: "VerbRet".into(),
        role: RackRole::Return,
        sound: None,
    })
    .unwrap();
    let ret_id = app
        .project()
        .racks
        .iter()
        .find(|r| r.name == "VerbRet")
        .unwrap()
        .id;
    app.apply(Action::AddEffect {
        rack: RackRef::Rack(saw_rack),
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.rack(saw_rack).unwrap().chain.last().unwrap().id;

    // Open Signal Graph (`g e 2`).
    app.press_keys(["g", "e", "2"]).unwrap();
    assert!(app.graph_focused());

    // 1. Verify GraphTarget::Effect(fx_id) exists and Enter opens Detail::Effect(fx_id).
    let g = graph_view(&app);
    let fx_node = g
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Effect(fx_id))
        .expect("Insert FX must appear as a first-class GraphTarget::Effect node");
    assert!(fx_node.is_effect);
    select_graph_target(&mut app, GraphTarget::Effect(fx_id));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));

    // Return to Signal Graph and verify GraphTarget::Rack(saw_rack) Enter opens Detail::Rack.
    app.press_keys(["g", "e", "2"]).unwrap();
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_rack)));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(saw_rack)));

    // Also Master rack opens Detail::Rack(Master).
    app.press_keys(["g", "e", "2"]).unwrap();
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Master));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Master));

    // 2. Route Rack output (`r`) from Signal Graph -> MusicGrp, then Undo restores original output.
    app.press_keys(["g", "e", "2"]).unwrap();
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_rack)));
    let orig_saw_output = app.rack(saw_rack).unwrap().out.output;
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys([
        cadence_app::KeyStep::text("/MusicGrp"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.rack(saw_rack).unwrap().out.output,
        RackRef::Rack(grp_id)
    );
    assert!(
        app.graph_focused(),
        "routing from Signal Graph stays in Graph"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.rack(saw_rack).unwrap().out.output, orig_saw_output);

    // 3. Re-route owning Rack output (`r`) from an Effect node in Signal Graph to MusicGrp, then Undo.
    select_graph_target(&mut app, GraphTarget::Effect(fx_id));
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys([
        cadence_app::KeyStep::text("/MusicGrp"),
        "Enter".into(),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(
        app.rack(saw_rack).unwrap().out.output,
        RackRef::Rack(grp_id)
    );
    assert!(
        app.graph_focused(),
        "routing from an Effect node in Signal Graph stays in Graph"
    );
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.rack(saw_rack).unwrap().out.output, orig_saw_output);

    // 4. Create a Return Send (`c -> 1`) directly from Signal Graph on Saw rack -> VerbRet.
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_rack)));
    app.press_keys(["c", "1"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Enter"]).unwrap(); // accept prefilled Saw source
    app.press_keys([
        cadence_app::KeyStep::text("/VerbRet"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap(); // lock filter -> accept VerbRet -> advance to Amount
    app.press_keys(["4", "5", "%", "Enter"]).unwrap(); // amount 45% -> commit
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(
        app.graph_focused(),
        "Send workflow from Signal Graph stays in Graph"
    );
    let send_amt = app
        .rack(saw_rack)
        .unwrap()
        .out
        .sends
        .iter()
        .find(|s| s.target == ret_id)
        .map(|s| s.amount)
        .unwrap_or(0.0);
    assert!((send_amt - 0.45).abs() < 0.01);

    // 5. Create a Modulation cable (`c -> 2`) targeting the Filter FX node (`GraphTarget::Effect(fx_id)`).
    let mods_before = app.project().modulations.len();
    select_graph_target(&mut app, GraphTarget::Effect(fx_id));
    app.press_keys(["c", "2"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    // 4 fields: ModNode -> ModTarget (prefilled Effect) -> ModParam -> Name -> commit
    app.press_keys(["Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(
        app.graph_focused(),
        "Modulation workflow from gG stays in gG"
    );
    assert_eq!(app.project().modulations.len(), mods_before + 1);
    let new_mod = app.project().modulations.last().unwrap();
    assert!(matches!(
        new_mod.target,
        ParamRef::Effect { device, .. } if device == fx_id
    ));
    let mod_id = new_mod.id;

    // Verify selected_cables pill shows on FX node, and `x` on FX unlinks only the FX modulation
    // without touching the parent rack's Return send.
    select_graph_target(&mut app, GraphTarget::Effect(fx_id));
    let g_fx = graph_view(&app);
    assert!(
        g_fx.selected_cables.contains("1 EDIT") && g_fx.selected_cables.contains("1 UNLINK"),
        "expected 1 EDIT / 1 UNLINK in selected_cables, got: {}",
        g_fx.selected_cables
    );
    assert!(g_fx.edges.iter().any(|e| {
        e.kind == GraphEdgeKind::Modulation
            && g_fx.columns[e.to_col].nodes[e.to_row].target == GraphTarget::Effect(fx_id)
    }));

    // Press `e` on FX node -> edits that modulation in-place.
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Esc"]).unwrap();

    // Press `x` on FX node -> unlinks the modulation; parent rack's VerbRet send stays untouched.
    app.press_keys(["x"]).unwrap();
    assert!(app.project().modulations.iter().all(|m| m.id != mod_id));
    assert!(
        app.rack(saw_rack)
            .unwrap()
            .out
            .sends
            .iter()
            .any(|s| s.target == ret_id && s.amount > 0.40),
        "Unlinking a cable on an Effect node must not remove parent rack sends"
    );
    app.apply(Action::Undo).unwrap();
    assert!(app.project().modulations.iter().any(|m| m.id == mod_id));

    // 6. Create a Sidechain Duck (`c -> 3`) targeting Saw rack from Signal Graph.
    let ducks_before = app.project().ducks.len();
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_rack)));
    app.press_keys(["c", "3"]).unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Enter", "Enter", "Enter", "Enter", "Enter"])
        .unwrap();
    assert_eq!(app.mode_name(), "STUDIO");
    assert!(app.graph_focused(), "Duck workflow from gG stays in gG");
    assert_eq!(app.project().ducks.len(), ducks_before + 1);
    let duck_id = app.project().ducks.last().unwrap().id;

    // Saw rack has BusRoute, Return send (VerbRet), and Duck cable.
    // Pressing `X` (unlink all) removes all removable cables on Saw rack in one atomic Undo step.
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_rack)));
    let g_rack = graph_view(&app);
    assert!(
        g_rack.selected_cables.contains("EDIT") && g_rack.selected_cables.contains("UNLINK"),
        "expected EDIT / UNLINK indicators on rack, got: {}",
        g_rack.selected_cables
    );
    app.press_keys(["X"]).unwrap();
    assert!(app.project().ducks.iter().all(|d| d.id != duck_id));
    assert!(app
        .rack(saw_rack)
        .unwrap()
        .out
        .sends
        .iter()
        .all(|s| s.target != ret_id));

    // Single Undo restores both the Duck and the Send.
    app.apply(Action::Undo).unwrap();
    assert!(app.project().ducks.iter().any(|d| d.id == duck_id));
    assert!(app
        .rack(saw_rack)
        .unwrap()
        .out
        .sends
        .iter()
        .any(|s| s.target == ret_id && (s.amount - 0.45).abs() < 0.01));
}

#[test]
fn filter_env_source_cycler_skips_degrees_and_renders_graph_cable() {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Melody".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: degree_events(&[Some(1), Some(3), Some(5), Some(8)]),
        },
    })
    .unwrap();
    app.apply(Action::CreateNode {
        name: Some("Harmony".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 8,
                    value: 2.0,
                },
            ],
        },
    })
    .unwrap();
    let harmony_id = app.selected_node().unwrap();
    app.apply(Action::CreateNode {
        name: Some("Pulse".into()),
        body: NodeBody::Rhythm {
            steps: (0..16).map(|i| i % 4 == 0).collect(),
        },
    })
    .unwrap();
    let pulse_id = app.selected_node().unwrap();

    // Add a Filter insert on Master and open its Effect deck.
    app.apply(Action::AddEffect {
        rack: RackRef::Master,
        kind: "filter".into(),
    })
    .unwrap();
    let fx_id = app.project().master.chain[0].id;
    app.open_rack(RackRef::Master).unwrap();
    let fx_row = app
        .control_descriptors()
        .iter()
        .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
        .expect("Filter insert row on Master rack");
    app.set_control_cursor(fx_row);
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));

    let src_row = app
        .control_descriptors()
        .iter()
        .position(|c| c.group == "ENVELOPE" && c.label == "Source")
        .expect("Filter env Source control");
    app.set_control_cursor(src_row);

    // Cycle through every candidate via cadence_app::pointer::DragOp::NudgeControlRow — never errors and skips Values(Degrees).
    let mut seen = Vec::new();
    for _ in 0..8 {
        app.apply_pointer_op(cadence_app::pointer::DragOp::NudgeControlRow {
            row: src_row,
            delta: 1,
        })
        .unwrap();
        let EffectKind::Filter(FilterPatch { env_node_id, .. }) = app.effect(fx_id).unwrap().1.kind
        else {
            panic!("expected Filter");
        };
        assert_ne!(
            env_node_id,
            Some(harmony_id),
            "FilterEnvSource cycler must skip Values(Degrees) nodes"
        );
        seen.push(env_node_id);
    }
    assert!(seen.contains(&Some(pulse_id)));

    // Set Filter env source to Pulse and verify Signal Graph renders a Modulation cable directly to the Filter FX node.
    app.apply(Action::SetFilterEnvSource {
        device: fx_id,
        node: Some(pulse_id),
    })
    .unwrap();
    app.open_deck(DeckKind::Graph).unwrap();
    let g = graph_view(&app);
    assert!(
        g.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Modulation
                && g.columns[e.from_col].nodes[e.from_row].target == GraphTarget::Node(pulse_id)
                && g.columns[e.to_col].nodes[e.to_row].target == GraphTarget::Effect(fx_id)
        }),
        "Signal Graph must render FilterPatch.env_node_id trigger cable to Effect node"
    );

    // Pressing `e` on Filter FX node edits the FilterEnv cable cleanly (opens Detail::Effect on FilterEnvSource).
    select_graph_target(&mut app, GraphTarget::Effect(fx_id));
    app.press_keys(["e"]).unwrap();
    assert_eq!(app.detail(), Detail::Effect(fx_id));
    assert!(matches!(
        app.control_descriptors()
            .get(app.control_cursor())
            .map(|c| c.target.clone()),
        Some(ControlTarget::FilterEnvSource(id)) if id == fx_id
    ));
}

#[test]
fn signal_graph_macro_cables_control_edges_bus_route_and_zeroed_sends() {
    use cadence_core::material::Edit;

    let mut app = demo_app();
    let saw_id = app.project().racks[0].id;
    let saw_patch = app.project().voice_patch(saw_id).unwrap();
    let saw_zone = saw_patch.zones[0].id;
    let saw_filter = saw_patch.zones[0]
        .modules
        .iter()
        .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
        .expect("Saw filter module")
        .id;
    let lead_lane = app.project().lanes[0].id;
    let echo_ret = app
        .project()
        .racks
        .iter()
        .find(|r| r.role() == RackRole::Return)
        .unwrap()
        .id;
    let control_stage = app
        .project()
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                NodeBody::Apply {
                    op: TransformOp::Control { .. },
                    ..
                }
            )
        })
        .expect("demo Control transform node");
    let control_stage_id = control_stage.id;
    let control_curve_id = control_stage.body.side_sources()[0];

    // 1. Bind M1 to Saw Filter Cutoff and Saw Pan; verify Macro cables in `e`/`x`/`X`.
    app.apply(Action::RenameMacro {
        index: 0,
        name: "GraphMacro".into(),
    })
    .unwrap();
    app.apply(Action::BindMacro {
        index: 0,
        target: ParamRef::Module {
            rack: saw_id,
            zone: saw_zone,
            module: saw_filter,
            param: ModuleParam::Cutoff,
        },
        min: 0.1,
        max: 0.9,
    })
    .unwrap();
    app.apply(Action::BindMacro {
        index: 0,
        target: ParamRef::Out {
            rack: RackRef::Rack(saw_id),
            param: OutParam::Pan,
        },
        min: 0.2,
        max: 0.8,
    })
    .unwrap();

    app.open_deck(DeckKind::Graph).unwrap();
    select_graph_target(&mut app, GraphTarget::Macro(0));
    let g_mac = graph_view(&app);
    assert!(
        g_mac.selected_cables.contains("2 EDIT") && g_mac.selected_cables.contains("2 UNLINK"),
        "expected 2 EDIT / 2 UNLINK on M1 with 2 bindings, got: {}",
        g_mac.selected_cables
    );

    // Press `e` on M1 -> picker lists both Macro bindings; choosing Saw Pan jumps straight to `gk` binding #1!
    app.press_keys([
        cadence_app::KeyStep::text("e/Pan"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert!(app.macros_focused());
    assert_eq!(app.macro_ui().slot(), 0);
    assert_eq!(app.macro_ui().binding(), Some(1));

    // Return to gG on M1 -> `x` unbinds one binding; `X` unlinks all remaining cables atomically.
    app.open_deck(DeckKind::Graph).unwrap();
    select_graph_target(&mut app, GraphTarget::Macro(0));
    app.press_keys([
        cadence_app::KeyStep::text("x/Pan"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.project().macro_control(0).unwrap().bindings.len(), 1);
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().macro_control(0).unwrap().bindings.len(), 2);

    select_graph_target(&mut app, GraphTarget::Macro(0));
    app.press_keys(["X"]).unwrap();
    assert!(app.project().macro_control(0).unwrap().bindings.is_empty());
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.project().macro_control(0).unwrap().bindings.len(), 2);

    // 2. Per-note `TransformOp::Control` curve renders a Modulation edge into the Control stage,
    //    and pressing `Enter` on a Lane node opens `Detail::Lane`.
    let g_ctrl = graph_view(&app);
    assert!(
        g_ctrl.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Modulation
                && g_ctrl.columns[e.from_col].nodes[e.from_row].target
                    == GraphTarget::Node(control_curve_id)
                && g_ctrl.columns[e.to_col].nodes[e.to_row].target
                    == GraphTarget::Node(control_stage_id)
        }),
        "Signal Graph must render TransformOp::Control side curve as a Modulation edge"
    );
    select_graph_target(&mut app, GraphTarget::Lane(lead_lane));
    let lead_rack = app.lane(lead_lane).unwrap().rack;
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(lead_rack)));
    assert_eq!(app.selected_lane(), Some(lead_lane));

    // 3. Non-Master `BusRoute` on Saw (-> Music) is editable via `e` -> opens bus route picker!
    app.open_deck(DeckKind::Graph).unwrap();
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_id)));
    // Saw has BusRoute (Saw -> Music) and MacroBindings (M1 -> Cutoff / Pan).
    app.press_keys([
        cadence_app::KeyStep::text("e/ROUTE"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "PICK");
    app.press_keys(["Esc"]).unwrap();

    // 4. Zeroed explicit Send (`amount == 0.0`) still appears in Graph edges, node detail, and `e`/`x` pickers!
    let mut sends = app.rack(saw_id).unwrap().out.sends.clone();
    sends.push(RackSend {
        target: echo_ret,
        amount: 0.0,
    });
    app.apply(Action::Edit {
        edit: Edit::UpdateRackMeta {
            id: saw_id,
            name: None,
            output: None,
            sends: Some(sends),
        },
    })
    .unwrap();
    let g_zero = graph_view(&app);
    let saw_node = g_zero
        .columns
        .iter()
        .flat_map(|c| c.nodes.iter())
        .find(|n| n.target == GraphTarget::Rack(RackRef::Rack(saw_id)))
        .expect("Saw node");
    assert!(
        saw_node.detail.contains("1s"),
        "zeroed explicit send must still count in rack node detail, got: {}",
        saw_node.detail
    );
    assert!(
        g_zero.edges.iter().any(|e| {
            e.kind == GraphEdgeKind::Routing
                && g_zero.columns[e.from_col].nodes[e.from_row].target
                    == GraphTarget::Rack(RackRef::Rack(saw_id))
                && g_zero.columns[e.to_col].nodes[e.to_row].target
                    == GraphTarget::Rack(RackRef::Rack(echo_ret))
        }),
        "zeroed explicit send must still render a Routing edge in Signal Graph"
    );
    select_graph_target(&mut app, GraphTarget::Rack(RackRef::Rack(saw_id)));
    app.press_keys([
        cadence_app::KeyStep::text("e/SEND"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.mode_name(), "WORKFLOW");
    app.press_keys(["Esc"]).unwrap();
}

// ---------------------------------------------------------------------------
// Composition Graph (`v` on the Graph deck)
// ---------------------------------------------------------------------------

fn composition_view(app: &mut App) -> cadence_app::view::CompositionDeckView {
    let frame = app.frame_view(&AudioSnapshot::default(), "ready");
    frame
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Composition(view) => Some(view.clone()),
            _ => None,
        })
        .expect("the Graph deck shows the Composition Graph")
}

/// Put the Composition Graph's cursor on the node called `name`.
fn select_composition_node(app: &mut App, name: &str) {
    let view = composition_view(app);
    for (col, column) in view.columns.iter().enumerate() {
        if let Some(row) = column.nodes.iter().position(|n| n.name == name) {
            app.apply_pointer_op(crate::common::focused_source(app).graph(
                cadence_app::pointer::GraphOp::SelectNode {
                    col,
                    row,
                    open: false,
                },
            ))
            .unwrap();
            return;
        }
    }
    panic!("no node named {name}");
}

fn composition_song() -> App {
    let mut app = empty_app();
    app.apply(Action::CreateNode {
        name: Some("Harmony".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 32,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.0,
                },
                ValuePoint {
                    step: 16,
                    value: 3.0,
                },
            ],
        },
    })
    .unwrap();
    let harmony = app.selected_node().unwrap();
    app.apply(Action::PlacedLane {
        name: "Lead".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 8,
        events: degree_events(&[Some(1), None, Some(3), None, Some(5), None, Some(3), None]),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let lead_pl = app
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "Lead")
        .unwrap()
        .placements[0]
        .id;
    let lead_motif = app.placement(lead_pl).unwrap().1.node;
    app.apply(Action::RenameNode {
        node: lead_motif,
        name: Some("Lead motif".into()),
    })
    .unwrap();

    app.apply(Action::PlacedLane {
        name: "Bass".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 8,
        events: degree_events(&[Some(1), None, None, None, Some(1), None, None, None]),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let bass_pl = app
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "Bass")
        .unwrap()
        .placements[0]
        .id;
    let bass_motif = app.placement(bass_pl).unwrap().1.node;
    app.apply(Action::RenameNode {
        node: bass_motif,
        name: Some("Bass motif".into()),
    })
    .unwrap();

    app.apply(Action::Wrap {
        site: ChainSite::Placement(lead_pl),
        transform: TransformOp::Follow,
        side: vec![harmony],
        name: Some("Lead motif follow".into()),
    })
    .unwrap();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(lead_pl),
        transform: TransformOp::Swing { amount: 0.18 },
        side: Vec::new(),
        name: Some("Lead motif swing".into()),
    })
    .unwrap();
    app.apply(Action::Wrap {
        site: ChainSite::Placement(bass_pl),
        transform: TransformOp::Follow,
        side: vec![harmony],
        name: Some("Bass motif follow".into()),
    })
    .unwrap();
    app.apply(Action::CreateNode {
        name: Some("Spare".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: degree_events(&[Some(1), None, None, None]),
        },
    })
    .unwrap();
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    app
}

#[test]
fn the_composition_graph_lays_music_out_from_sources_through_stages_to_lanes() {
    use cadence_app::view::CompositionEdgeKind;
    let mut app = composition_song();
    assert_eq!(app.graph_mode(), cadence_app::GraphMode::Composition);
    let view = composition_view(&mut app);
    let titles: Vec<_> = view.columns.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["SOURCES", "STAGE 1", "STAGE 2", "LANES", "RACKS"]);
    let names = |col: usize| -> Vec<&str> {
        view.columns[col]
            .nodes
            .iter()
            .map(|n| n.name.as_str())
            .collect()
    };
    // Rows follow lane order, each chain main input first; unused material comes last.
    assert_eq!(names(0), ["Lead motif", "Harmony", "Bass motif", "Spare"]);
    assert_eq!(names(1), ["Lead motif follow", "Bass motif follow"]);
    assert_eq!(names(2), ["Lead motif swing"]);
    assert_eq!(names(3), ["Lead", "Bass"]);

    let node = |name: &str| {
        view.columns
            .iter()
            .flat_map(|c| &c.nodes)
            .find(|n| n.name == name)
            .unwrap()
    };
    assert_eq!(node("Harmony").detail, "32 steps · 2 pointers");
    assert_eq!(node("Lead motif swing").badge, "SWING");
    assert_eq!(node("Lead motif swing").detail, "18%");
    assert!(node("Spare").unused && node("Spare").detail.ends_with("unused"));
    assert!(!node("Harmony").unused);

    // The harmony reaches both follows as a side input; the motif is the main input.
    let edge_kind = |from: &str, to: &str| {
        let find = |name: &str| {
            view.columns.iter().enumerate().find_map(|(col, c)| {
                c.nodes
                    .iter()
                    .position(|n| n.name == name)
                    .map(|row| (col, row))
            })
        };
        let (from, to) = (find(from).unwrap(), find(to).unwrap());
        view.edges
            .iter()
            .find(|e| (e.from_col, e.from_row) == from && (e.to_col, e.to_row) == to)
            .map(|e| e.kind)
    };
    assert_eq!(
        edge_kind("Harmony", "Lead motif follow"),
        Some(CompositionEdgeKind::Side)
    );
    assert_eq!(
        edge_kind("Harmony", "Bass motif follow"),
        Some(CompositionEdgeKind::Side)
    );
    assert_eq!(
        edge_kind("Lead motif", "Lead motif follow"),
        Some(CompositionEdgeKind::Main)
    );
    assert_eq!(
        edge_kind("Lead motif swing", "Lead"),
        Some(CompositionEdgeKind::Placed)
    );
}

#[test]
fn the_composition_graph_lights_the_selected_path_and_edits_transforms_in_place() {
    let mut app = composition_song();
    select_composition_node(&mut app, "Harmony");
    let view = composition_view(&mut app);
    let in_path = |name: &str| {
        view.columns
            .iter()
            .flat_map(|c| &c.nodes)
            .find(|n| n.name == name)
            .unwrap()
            .in_path
    };
    assert!(in_path("Lead motif swing") && in_path("Bass motif follow"));
    assert!(!in_path("Lead motif") && !in_path("Spare"));
    assert!(view.edges.iter().any(|e| e.highlighted));

    // `e` opens Draft::edit on the focused transform node to edit its Swing amount cleanly.
    select_composition_node(&mut app, "Lead motif swing");
    app.press_keys(["e", "Enter", "Enter", "Ctrl+u", "2", "0", "%", "Enter"])
        .unwrap();
    let swing = app
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Lead motif swing"))
        .unwrap();
    assert_eq!(swing.body.summary(), "Swing 20%");

    // `c` on a lane adds an inline unnamed transform on top of its chain; naming it promotes it
    // to a STAGE 2 card, and `x` on a transform card unwraps it from its chain.
    select_composition_node(&mut app, "Bass");
    app.press_keys(["c"]).unwrap();
    assert!(app
        .authoring_view()
        .is_some_and(|form| form.title.starts_with("ADD TRANSFORM · Bass")));
    app.press_keys([
        cadence_app::KeyStep::text("c40%"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let bass_pl = app.project().lanes[1].placements[0].id;
    let chance_id = app.placement(bass_pl).unwrap().1.node;
    assert_eq!(app.node(chance_id).unwrap().body.summary(), "Chance 40%");
    assert!(
        composition_view(&mut app)
            .columns
            .iter()
            .find(|c| c.title == "LANES")
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.name == "Bass")
            .unwrap()
            .inline_chain
            .iter()
            .any(|s| s.contains("Chance 40%")),
        "unnamed 1-pointer wrap must collapse inline onto Bass lane"
    );
    // Naming the wrap promotes it to a visible STAGE 2 card; `x` unwraps it cleanly.
    app.apply(Action::RenameNode {
        node: chance_id,
        name: Some("Bass motif chance".into()),
    })
    .unwrap();
    assert_eq!(composition_view(&mut app).columns[2].nodes.len(), 2);
    select_composition_node(&mut app, "Bass motif chance");
    app.press_keys(["x"]).unwrap();
    assert_ne!(app.placement(bass_pl).unwrap().1.node, chance_id);
    assert!(
        composition_view(&mut app)
            .columns
            .iter()
            .flat_map(|c| &c.nodes)
            .find(|n| n.name == "Bass motif chance")
            .unwrap()
            .unused,
        "unwrapped named transform stays visible as unused in Bank"
    );

    // A node read only as a side input has no single main chain site to add a transform.
    select_composition_node(&mut app, "Harmony");
    let before = app.project().clone();
    app.press_keys(["c"]).unwrap();
    assert!(app.authoring_view().is_none());
    assert!(
        app.status().contains("Harmony is only a side input"),
        "{}",
        app.status()
    );
    assert_eq!(app.project(), &before);

    // `Enter` opens the focused Lane deck, and `V -> w` returns to the Signal Graph.
    let lane_col = composition_view(&mut app)
        .columns
        .iter()
        .position(|c| c.title == "LANES")
        .unwrap();
    app.apply_pointer_op(crate::common::focused_source(&app).graph(
        cadence_app::pointer::GraphOp::SelectNode {
            col: lane_col,
            row: 1,
            open: false,
        },
    ))
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    let bass_lane = app.project().lanes[1].id;
    let bass_rack = app.project().lanes[1].rack;
    assert_eq!(app.detail(), Detail::Rack(RackRef::Rack(bass_rack)));
    assert_eq!(app.selected_lane(), Some(bass_lane));
    app.press_keys(["g", "e", "2", "v", "w"]).unwrap();
    assert_eq!(app.graph_mode(), cadence_app::GraphMode::Signal);
}

#[test]
fn the_composition_graph_marks_what_is_sounding_while_playing() {
    let mut app = composition_song();
    let sounding = |app: &mut App| -> Vec<String> {
        composition_view(app)
            .columns
            .iter()
            .flat_map(|c| c.nodes.clone())
            .filter(|n| n.sounding)
            .map(|n| n.name)
            .collect()
    };
    assert!(
        sounding(&mut app).is_empty(),
        "nothing sounds while stopped"
    );
    app.apply(Action::Play { playing: true }).unwrap();
    let playing = sounding(&mut app);
    for name in ["Harmony", "Lead motif", "Lead motif swing", "Lead", "Bass"] {
        assert!(
            playing.iter().any(|n| n == name),
            "{name} is sounding: {playing:?}"
        );
    }
    assert!(!playing.iter().any(|n| n == "Spare"));
}

/// Muting, soloing and bypassing follow the card selected in either graph.
#[test]
fn graph_keys_act_on_the_selected_card() {
    let mut app = demo_app();
    let lane = app.project().lanes[0].clone();
    let rack = RackRef::Rack(lane.rack);
    app.apply(Action::AddEffect {
        rack,
        kind: "drive".into(),
    })
    .unwrap();
    let insert = app.project().rack_ref(rack).unwrap().chain[0].id;
    app.open_deck(DeckKind::Graph).unwrap();
    for mode in [GraphMode::Composition, GraphMode::Signal] {
        app.set_graph_mode(mode);
        match mode {
            GraphMode::Composition => select_composition_node(&mut app, &lane.name),
            GraphMode::Signal => select_graph_target(&mut app, GraphTarget::Lane(lane.id)),
        }
        let before = app.flags().clone();
        app.press_keys(["w", "s"]).unwrap();
        assert!(app.flags().lane_muted(lane.id), "{mode:?}");
        assert!(app.flags().lane_solo(lane.id), "{mode:?}");
        assert!(!app.flags().rack_solo(rack), "{mode:?}");
        app.press_keys(["w", "s"]).unwrap();
        assert_eq!(app.flags(), &before);
    }
    let phrase = lane.placements[0].node;
    app.set_graph_mode(GraphMode::Composition);
    let name = app.project().node(phrase).unwrap().display_name();
    select_composition_node(&mut app, &name);
    app.press_keys(["a"]).unwrap();
    assert_eq!(app.audition_node(), Some(phrase));
    app.press_keys(["a"]).unwrap();
    assert!(!app.is_any_auditioning());
    app.set_graph_mode(GraphMode::Signal);
    select_graph_target(&mut app, GraphTarget::Effect(insert));
    app.press_keys(["w"]).unwrap();
    assert!(app.project().device(insert).unwrap().1.bypassed);
    assert!(!app.flags().rack_muted(rack));
}

/// A phrase card sounds on the instrument that plays it, whichever strip is selected, and a
/// phrase no lane plays has nothing to mute.
#[test]
fn a_phrase_card_reaches_only_the_rack_that_plays_it() {
    let mut app = demo_app();
    let project = app.project();
    let other = project.lanes[0].rack;
    let (phrase, rack) = project
        .lanes
        .iter()
        .find_map(|lane| {
            let node = lane.placements.first()?.node;
            let shared = project
                .lanes
                .iter()
                .any(|l| l.id != lane.id && project.lane_nodes(l).any(|n| n == node));
            (lane.rack != other && !shared).then_some((node, lane.rack))
        })
        .unwrap();
    app.apply(Action::CreateNode {
        name: Some("Spare riff".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: Vec::new(),
        },
    })
    .unwrap();
    app.apply(Action::SelectRack {
        rack: RackRef::Rack(other),
    })
    .unwrap();
    app.open_deck(DeckKind::Graph).unwrap();
    app.set_graph_mode(GraphMode::Composition);
    let name = app.project().node(phrase).unwrap().display_name();
    select_composition_node(&mut app, &name);
    app.press_keys(["a"]).unwrap();
    let heard = app.audition().unwrap();
    assert_eq!((heard.node, heard.rack), (phrase, rack));
    app.press_keys(["a"]).unwrap();

    select_composition_node(&mut app, "Spare riff");
    let before = app.flags().clone();
    app.press_keys(["w"]).unwrap();
    assert_eq!(app.flags(), &before);
    assert!(app.status().contains("Spare riff"), "{}", app.status());
}
