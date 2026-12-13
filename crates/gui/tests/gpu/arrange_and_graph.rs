use crate::common::{
    build_showcase_project, build_snapshot, degree_events, lane_id_named, node_id_named,
    rack_id_named, render_checked, section_id_named, voice_param_addr, with_gpu, DEFAULT_H,
    DEFAULT_W, STATUS,
};
use cadence_app::view::{CompositionEdgeKind, DeckView, GraphTarget};
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{App, ArrangeView, ChainSite, DeckKind, GraphMode, PlacedSound};
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    Boundary, ConductorSlots, Edit, Item, Key, Lane, Launchable, Node, NodeBody, PhaseMode,
    Placement, Project, Section, SectionInstance, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::{OutParam, Rack, RackRef, RackRole};
use cadence_core::music::{named_scale, parse_root_midi, NoteEvent};
use cadence_core::params::{ParamRef, ValueMode};
use cadence_core::rack::{RackPatch, RackTemplate};
use cadence_core::runtime::AudioSnapshot;
use cadence_gui::theme::Theme;

#[test]
fn gpu_renders_arrange_overview_roll_scrolloff_and_signal_graph_cables() {
    use cadence_app::pointer::{ViewportOp, ViewportTarget};

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let neon = Theme::midnight_neon();
        let light = Theme::studio_light();
        let (project, demo_path) = build_showcase_project();
        let snap = build_snapshot(&project, 324);

        // 1. Zoomed-out Evaluated Overview (25% -> 50% + live override)
        let mut app =
            App::new_in_memory(project.clone(), demo_path.clone()).expect("init showcase app");
        app.view(cadence_app::ViewOp::SetArrangeView {
            view: ArrangeView::Overview,
        })
        .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let set_score_zoom = |app: &mut App, zoom: f32| {
            app.view(ViewportOp::ZoomDeckHorizontal {
                target: ViewportTarget::active(DeckKind::Arrange),
                factor: zoom / app.editor().workspace().score_state().zoom,
                anchor: None,
            })
            .unwrap();
        };
        set_score_zoom(&mut app, 0.25);
        let px_over_25 = render_checked(
            gpu,
            "arrange-01-overview-25pct.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        set_score_zoom(&mut app, 0.5);
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 128,
            next_step: 129,
            playing: true,
            pending: false,
            ..Default::default()
        });
        if let Some(lane0) = app.document().project().lanes.first().cloned() {
            if let Some(&entry) = lane0.launch.last() {
                let _ = app.live(cadence_app::LiveOp::Launch {
                    lane: lane0.id,
                    entry,
                    at: Some(Boundary::Now),
                });
                app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
                    absolute_step: 324,
                    next_step: 325,
                    playing: true,
                    pending: false,
                    ..Default::default()
                });
            }
        }
        let px_over_50 = render_checked(
            gpu,
            "arrange-02-overview-50pct-live.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_over_25, px_over_50);

        // 2. Evaluated Lane Roll (`vr`) with fractional sub-step sparse notes + Swing + live override
        let mut roll_project = project.clone();
        let base_id = roll_project.max_id() + 1;
        let (base_node, swung_node, live_node, place_id) =
            (base_id, base_id + 1, base_id + 2, base_id + 3);
        roll_project.nodes.push(Node::named(
            base_node,
            "Sparkle Sparse",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![
                    NoteEvent::midi(0, 60)
                        .with_velocity(Velocity::new(0.90).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(1, 64)
                        .with_velocity(Velocity::new(0.82).unwrap())
                        .with_gate(NoteGate::new(0.45).unwrap()),
                    NoteEvent::midi(1, 67)
                        .with_offset(0.5)
                        .unwrap()
                        .with_velocity(Velocity::new(0.78).unwrap())
                        .with_gate(NoteGate::new(0.45).unwrap()),
                    NoteEvent::midi(2, 71)
                        .with_velocity(Velocity::new(0.88).unwrap())
                        .with_gate(NoteGate::new(0.9).unwrap())
                        .with_retrigger(3)
                        .unwrap(),
                    NoteEvent::midi(3, 67)
                        .with_velocity(Velocity::new(0.80).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(4, 69)
                        .with_velocity(Velocity::new(0.85).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(4, 72)
                        .with_offset(0.33)
                        .unwrap()
                        .with_velocity(Velocity::new(0.82).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(4, 76)
                        .with_offset(0.66)
                        .unwrap()
                        .with_velocity(Velocity::new(0.86).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(6, 64)
                        .with_velocity(Velocity::new(0.78).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                ],
            },
        ));
        roll_project.nodes.push(Node::named(
            swung_node,
            "Sparkle Swung",
            NodeBody::Apply {
                op: TransformOp::Swing { amount: 0.30 },
                bypassed: false,
                main: base_node,
                side: Vec::new(),
            },
        ));
        roll_project.nodes.push(Node::named(
            live_node,
            "Live Arp",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::midi(0, 72)
                        .with_velocity(Velocity::new(0.9).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(0, 76)
                        .with_offset(0.33)
                        .unwrap()
                        .with_velocity(Velocity::new(0.85).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(0, 79)
                        .with_offset(0.66)
                        .unwrap()
                        .with_velocity(Velocity::new(0.88).unwrap())
                        .with_gate(NoteGate::new(0.4).unwrap()),
                    NoteEvent::midi(1, 71)
                        .with_velocity(Velocity::new(0.84).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    NoteEvent::midi(2, 69)
                        .with_velocity(Velocity::new(0.86).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    NoteEvent::midi(3, 67)
                        .with_velocity(Velocity::new(0.82).unwrap())
                        .with_gate(NoteGate::new(0.5).unwrap()),
                ],
            },
        ));
        let lane_id = roll_project.lanes[0].id;
        roll_project.lanes[0]
            .launch
            .push(Launchable::new(swung_node));
        roll_project.lanes[0]
            .launch
            .push(Launchable::new(live_node));
        roll_project.lanes[0].placements = vec![Placement::new(place_id, swung_node, 0, 128)];

        let mut roll_app = App::new_in_memory(roll_project, demo_path.clone()).unwrap();
        roll_app
            .view(cadence_app::Cursor::Score(Some(lane_id), 0))
            .unwrap();
        roll_app
            .view(cadence_app::ViewOp::SetArrangeView {
                view: ArrangeView::Roll,
            })
            .unwrap();
        set_score_zoom(&mut roll_app, 4.0);
        if !roll_app.layout().zoomed() {
            roll_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        roll_app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 32,
            next_step: 33,
            playing: true,
            pending: false,
            ..Default::default()
        });
        roll_app
            .live(cadence_app::LiveOp::Launch {
                lane: lane_id,
                entry: Launchable::new(live_node),
                at: Some(Boundary::Now),
            })
            .unwrap();
        roll_app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 36,
            next_step: 37,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let roll_snap = AudioSnapshot {
            playing: true,
            absolute_step: 36,
            step_fraction: 0.25,
            ..snap.clone()
        };
        render_checked(
            gpu,
            "arrange-03-lane-roll-substep-live.png",
            &roll_app.frame_view(&roll_snap, STATUS),
            &dark,
            0.20,
        );

        // 3. Arrange user cursor scrolloff + Section Conductor badges + lane voice hints across Dark, Neon, Light
        let mut cur_app = App::new_in_memory(project.clone(), demo_path.clone()).unwrap();
        cur_app
            .studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        cur_app
            .view(cadence_app::Cursor::Score(None, 14 * 16))
            .unwrap();
        let snap_split = AudioSnapshot {
            playing: true,
            absolute_step: 150,
            step_fraction: 0.35,
            ..AudioSnapshot::default()
        };
        cur_app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 150,
            next_step: 151,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let fv_split = cur_app.frame_view(&snap_split, STATUS);
        let arr_split = fv_split
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(a) => Some(a),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(arr_split.cursor_step, 14 * 16);
        assert_eq!(arr_split.page_start_step, 3 * 16);
        assert!(
            arr_split
                .sections
                .iter()
                .any(|s| s.context.as_deref().is_some_and(|c| c.contains("128 BPM"))),
            "Chorus band must carry Conductor tempo/key/feel/harmony/values badges"
        );
        assert!(
            arr_split.lanes.iter().any(|l| l.voice_hint.is_some()),
            "Arrange lanes with non-default VoiceSlots must expose voice_hint"
        );

        let px_dark = render_checked(
            gpu,
            "arrange-04-cursor-scrolloff-dark.png",
            &fv_split,
            &dark,
            0.20,
        );
        render_checked(
            gpu,
            "arrange-05-cursor-scrolloff-neon.png",
            &fv_split,
            &neon,
            0.20,
        );
        render_checked(
            gpu,
            "arrange-06-cursor-scrolloff-light.png",
            &fv_split,
            &light,
            0.20,
        );

        let snap_overlap = AudioSnapshot {
            playing: true,
            absolute_step: 224,
            step_fraction: 0.0,
            ..AudioSnapshot::default()
        };
        cur_app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 224,
            next_step: 225,
            playing: true,
            pending: false,
            ..Default::default()
        });
        let px_overlap = render_checked(
            gpu,
            "arrange-07-cursor-playhead-overlap.png",
            &cur_app.frame_view(&snap_overlap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_dark, px_overlap);

        // 4. Signal Graph: dual-edge offscreen back-panel wires (`▲`/`▼`) across LANES column
        let mut graph_project = project;
        let base_src_id = graph_project
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .expect("notes node")
            .id;
        let rack0_id = graph_project.voice_racks().next().unwrap().id;
        let mut next = graph_project.max_id() + 1;
        for i in 0..16u64 {
            let src_id = next;
            let drv_id = next + 1;
            let lane_id = next + 2;
            let pl_id = next + 3;
            next += 4;
            graph_project.nodes.push(Node::named(
                src_id,
                format!("Layer Src {:02}", i + 1),
                NodeBody::Notes {
                    length_steps: 4,
                    events: degree_events(&[Some(0), Some(2), Some(4), Some(6)]),
                },
            ));
            graph_project.nodes.push(Node::named(
                drv_id,
                format!("Layer Drv {:02}", i + 1),
                NodeBody::Apply {
                    op: TransformOp::Transpose { semitones: 12 },
                    bypassed: i == 2,
                    main: if i % 2 == 0 { base_src_id } else { src_id },
                    side: Vec::new(),
                },
            ));
            let mut lane = Lane::new(lane_id, format!("Layer {:02}", i + 1), rack0_id);
            lane.placements.push(Placement::new(pl_id, drv_id, 0, 64));
            graph_project.lanes.push(lane);
        }
        let mut graph_app = App::new_in_memory(graph_project, demo_path).unwrap();
        graph_app
            .studio(StudioCommand::GoDeck(DeckKind::Graph))
            .unwrap();
        if !graph_app.layout().zoomed() {
            graph_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        let (inst_col, lanes_col, lanes_count) = {
            let fv_init = graph_app.frame_view(&snap, STATUS);
            let gv = fv_init
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    DeckView::Graph(g) => Some(g),
                    _ => None,
                })
                .expect("GraphDeckView");
            let inst_col = gv
                .columns
                .iter()
                .position(|c| c.title == "VOICE RACKS")
                .expect("VOICE RACKS column");
            let lanes_col = gv
                .columns
                .iter()
                .position(|c| c.title == "LANES")
                .expect("LANES column");
            (inst_col, lanes_col, gv.columns[lanes_col].nodes.len())
        };
        graph_app
            .pointer_lens(crate::common::focused_source(&graph_app).graph(
                cadence_app::pointer::GraphOp::SelectNode {
                    col: inst_col,
                    row: 0,
                    open: false,
                },
            ))
            .unwrap();
        let px_graph_inst = render_checked(
            gpu,
            "graph-01-offscreen-wires.png",
            &graph_app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        graph_app
            .pointer_lens(crate::common::focused_source(&graph_app).graph(
                cadence_app::pointer::GraphOp::SelectNode {
                    col: lanes_col,
                    row: lanes_count / 2,
                    open: false,
                },
            ))
            .unwrap();
        let px_graph_mid = render_checked(
            gpu,
            "graph-02-mid-scroll-both-edges.png",
            &graph_app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_graph_inst, px_graph_mid);

        // 5. Signal Graph: indented FX inserts (active + bypassed), Send, Duck, Macro fan-out cables
        let mut fx_app = App::new_in_memory(Project::demo(), "graph-fx.json".into()).unwrap();
        let lead_rack = fx_app.document().project().racks[0].id;
        fx_app
            .author(cadence_app::RackOp::CreateRack {
                name: "VerbRet".into(),
                role: RackRole::Return,
                sound: None,
            })
            .unwrap();
        let ret_id = fx_app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "VerbRet")
            .unwrap()
            .id;
        fx_app
            .author(cadence_app::RackOp::SetRackSend {
                rack: lead_rack,
                target: ret_id,
                amount: Some(0.42),
            })
            .unwrap();
        fx_app
            .author(cadence_app::RackOp::AddEffect {
                rack: RackRef::Rack(lead_rack),
                kind: cadence_core::mixer::EffectKindTag::Filter,
            })
            .unwrap();
        fx_app
            .author(cadence_app::RackOp::AddEffect {
                rack: RackRef::Rack(lead_rack),
                kind: cadence_core::mixer::EffectKindTag::Delay,
            })
            .unwrap();
        let delay_id = fx_app
            .document()
            .project()
            .rack(lead_rack)
            .unwrap()
            .chain
            .last()
            .unwrap()
            .id;
        fx_app
            .author(cadence_app::RackOp::SetEffectBypass {
                device: delay_id,
                bypassed: true,
            })
            .unwrap();
        let src_lane = fx_app.document().project().lanes[0].id;
        fx_app
            .author(cadence_app::RackOp::AddDuck {
                name: "LeadPump".into(),
                source_lane: src_lane,
                target: RackRef::Rack(lead_rack),
                depth: 0.65,
                recovery_ms: 140.0,
            })
            .unwrap();
        fx_app
            .author(cadence_app::ParamOp::RenameMacro {
                index: 0,
                name: "Sweep".into(),
            })
            .unwrap();
        let saw_cutoff = voice_param_addr(&fx_app, "Saw", "cutoff");
        fx_app
            .author(cadence_app::ParamOp::BindMacro {
                index: 0,
                target: saw_cutoff,
                min: 0.15,
                max: 0.90,
            })
            .unwrap();
        let lead_pan = ParamRef::Out {
            rack: RackRef::Rack(rack_id_named(&fx_app, "Saw")),
            param: OutParam::Pan,
        };
        fx_app
            .author(cadence_app::ParamOp::BindMacro {
                index: 0,
                target: lead_pan,
                min: 0.90,
                max: 0.10,
            })
            .unwrap();

        let fx_snap = build_snapshot(fx_app.document().project(), 8);
        fx_app
            .studio(StudioCommand::GoDeck(DeckKind::Graph))
            .unwrap();
        if !fx_app.layout().zoomed() {
            fx_app
                .studio(cadence_app::StudioCommand::ToggleZoom)
                .unwrap();
        }
        let (ch_pos, macro_col) = {
            let probe = fx_app.frame_view(&fx_snap, STATUS);
            let g = probe
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    DeckView::Graph(g) => Some(g),
                    _ => None,
                })
                .expect("GraphDeckView");
            let mut ch_pos = (0, 0);
            for (c, col) in g.columns.iter().enumerate() {
                for (r, node) in col.nodes.iter().enumerate() {
                    if node.target == GraphTarget::Rack(RackRef::Rack(lead_rack)) {
                        ch_pos = (c, r);
                    }
                }
            }
            let macro_col = g
                .columns
                .iter()
                .position(|c| c.title == "MACROS")
                .expect("MACROS column");
            (ch_pos, macro_col)
        };
        fx_app
            .pointer_lens(crate::common::focused_source(&fx_app).graph(
                cadence_app::pointer::GraphOp::SelectNode {
                    col: ch_pos.0,
                    row: ch_pos.1,
                    open: false,
                },
            ))
            .unwrap();
        let px_fx_cables = render_checked(
            gpu,
            "graph-03-fx-send-duck-cables.png",
            &fx_app.frame_view(&fx_snap, STATUS),
            &dark,
            0.20,
        );

        fx_app
            .pointer_lens(crate::common::focused_source(&fx_app).graph(
                cadence_app::pointer::GraphOp::SelectNode {
                    col: macro_col,
                    row: 0,
                    open: false,
                },
            ))
            .unwrap();
        let px_macro_cables = render_checked(
            gpu,
            "graph-04-macros-fanout.png",
            &fx_app.frame_view(&fx_snap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_fx_cables, px_macro_cables);
    });
}

#[test]
fn gpu_renders_a_bracket_joining_lanes_that_share_a_rack() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let mut app = App::new_in_memory(Project::empty(), "shared_rack.json".into()).unwrap();
        // Three lanes interleave through one synth; Bass has a sound of its own.
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Acid".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(0), None, None, None, Some(4), None, None, None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Bass".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(0), None, None, Some(0), None, None, Some(4), None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots {
                transpose: Some(-12),
                dynamics: Some(0.9),
                feel: None,
            },
        })
        .unwrap();
        let acid_sound = rack_id_named(&app, "Acid");
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Answer".into(),
            sound: PlacedSound::Rack(acid_sound),
            length_steps: 8,
            events: degree_events(&[None, None, Some(7), None, None, None, Some(2), None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Ghost".into(),
            sound: PlacedSound::Rack(acid_sound),
            length_steps: 8,
            events: degree_events(&[None, Some(9), None, None, None, None, None, Some(9)]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        let snap = build_snapshot(app.document().project(), 4);
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let lanes: Vec<_> = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(view) => Some(view),
                _ => None,
            })
            .expect("Arrange deck")
            .lanes
            .iter()
            .map(|l| (l.name.as_str(), l.shares_rack_above, l.shares_rack_below))
            .collect();
        assert_eq!(
            lanes,
            [
                ("Acid", false, true),
                ("Answer", true, true),
                ("Ghost", true, false),
                ("Bass", false, false),
            ],
            "the lanes on one synth sit together and Bass stays outside the bracket"
        );
        render_checked(
            gpu,
            "arrange-08-shared-instrument-dark.png",
            &frame,
            &dark,
            0.10,
        );
        render_checked(
            gpu,
            "arrange-09-shared-instrument-light.png",
            &frame,
            &light,
            0.10,
        );
    });
}

#[test]
fn gpu_renders_the_composition_graph_with_inline_chains_bypassed_stages_and_lit_path() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        // 1. Composition Graph: named transforms on stages, a bypassed named stage, folded
        //    unnamed 1-pointer inline chain pills on Answer lane, and dashed side/control wires.
        let mut app = App::new_in_memory(Project::empty(), "composition.json".into()).unwrap();
        app.author(cadence_app::MaterialEdit::CreateNode {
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
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some("FilterLfo".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.25,
                    },
                    ValuePoint {
                        step: 8,
                        value: 0.85,
                    },
                ],
            },
        })
        .unwrap();
        let harmony_id = node_id_named(&app, "Harmony");
        let lfo_id = node_id_named(&app, "FilterLfo");

        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Lead".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(0), None, Some(2), None, Some(4), None, Some(2), None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Bass".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(0), None, None, None, Some(0), None, None, None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Acid".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(0), None, None, Some(0), None, None, Some(4), None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        let acid_sound = rack_id_named(&app, "Acid");
        app.author(cadence_app::ScoreEdit::PlacedLane {
            name: "Answer".into(),
            sound: PlacedSound::Rack(acid_sound),
            length_steps: 8,
            events: degree_events(&[None, None, Some(7), None, None, None, Some(2), None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();

        let lead_pl = app
            .document()
            .project()
            .lane(lane_id_named(&app, "Lead"))
            .unwrap()
            .placements[0]
            .id;
        let bass_pl = app
            .document()
            .project()
            .lane(lane_id_named(&app, "Bass"))
            .unwrap()
            .placements[0]
            .id;
        let answer_pl = app
            .document()
            .project()
            .lane(lane_id_named(&app, "Answer"))
            .unwrap()
            .placements[0]
            .id;

        // Named multi-stage Lead chain: Follow -> Swing (occupying STAGE 1 & STAGE 2).
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(lead_pl),
            transform: TransformOp::Follow,
            side: vec![harmony_id],
            name: Some("Lead Follow".into()),
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(lead_pl),
            transform: TransformOp::Swing { amount: 0.18 },
            side: Vec::new(),
            name: Some("Lead Swing".into()),
        })
        .unwrap();
        // Named Bass Follow + named bypassed Transpose stage on Bass (STAGE 1 -> STAGE 2).
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(bass_pl),
            transform: TransformOp::Follow,
            side: vec![harmony_id],
            name: Some("Bass Follow".into()),
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(bass_pl),
            transform: TransformOp::Transpose { semitones: -12 },
            side: Vec::new(),
            name: Some("Bass Sub".into()),
        })
        .unwrap();
        let bass_sub_id = node_id_named(&app, "Bass Sub");
        app.author(cadence_app::MaterialEdit::SetNodeBypass {
            node: bass_sub_id,
            bypassed: true,
        })
        .unwrap();
        // Unnamed 1-pointer inline chain on Answer lane: Chance 60% |> Control cutoff
        // (folds into inline_chain pills on Answer's lane card while preserving dashed Control wire).
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(answer_pl),
            transform: TransformOp::Chance {
                probability: 0.60,
                seed: 1,
            },
            side: Vec::new(),
            name: None,
        })
        .unwrap();
        app.author(cadence_app::MaterialEdit::Wrap {
            site: ChainSite::Placement(answer_pl),
            transform: TransformOp::Control {
                target: "cutoff".into(),
            },
            side: vec![lfo_id],
            name: None,
        })
        .unwrap();

        let snap = build_snapshot(app.document().project(), 4);
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        let view = |app: &mut App| {
            let frame = app.frame_view(&snap, STATUS);
            frame
                .decks
                .iter()
                .find_map(|d| match &d.view {
                    DeckView::Composition(view) => Some(view.clone()),
                    _ => None,
                })
                .expect("the Graph deck shows the Composition Graph")
        };
        let graph = view(&mut app);
        let titles: Vec<_> = graph.columns.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["SOURCES", "STAGE 1", "STAGE 2", "LANES", "RACKS"]);
        let names = |col: usize| -> Vec<String> {
            graph.columns[col]
                .nodes
                .iter()
                .map(|n| n.name.clone())
                .collect()
        };
        assert_eq!(names(3), ["Lead", "Bass", "Acid", "Answer"]);
        assert_eq!(names(4), ["Lead", "Bass", "Acid"]);
        let answer_card = graph.columns[3]
            .nodes
            .iter()
            .find(|n| n.name == "Answer")
            .expect("Answer lane card");
        assert!(
            answer_card
                .inline_chain
                .iter()
                .any(|s| s.contains("Chance") && s.contains("Control cutoff")),
            "unnamed 1-pointer transforms must fold inline onto Answer lane: {:?}",
            answer_card.inline_chain
        );
        let bass_sub_card = graph.columns[2]
            .nodes
            .iter()
            .find(|n| n.name == "Bass Sub")
            .expect("Bass Sub bypassed card");
        assert!(bass_sub_card.bypassed);
        assert!(
            graph
                .edges
                .iter()
                .any(|e| e.kind == CompositionEdgeKind::Control),
            "inline Control transform must preserve dashed Control edge"
        );

        // Select Harmony: Lead & Bass paths light up, Acid & Answer stay dim.
        let harmony = graph.columns[0]
            .nodes
            .iter()
            .position(|n| n.name == "Harmony")
            .unwrap();
        app.pointer_lens(crate::common::focused_source(&app).graph(
            cadence_app::pointer::GraphOp::SelectNode {
                col: 0,
                row: harmony,
                open: false,
            },
        ))
        .unwrap();
        let lit = view(&mut app);
        let in_path = |col: usize, name: &str| {
            lit.columns[col]
                .nodes
                .iter()
                .find(|n| n.name == name)
                .is_some_and(|n| n.in_path)
        };
        assert!(in_path(3, "Lead") && in_path(3, "Bass"));
        assert!(!in_path(3, "Acid") && !in_path(3, "Answer"));
        assert!(lit.selected_summary.starts_with("Harmony"));
        let px_lit = render_checked(
            gpu,
            "graph-05-composition-harmony-path.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.10,
        );
        render_checked(
            gpu,
            "graph-06-composition-light.png",
            &app.frame_view(&snap, STATUS),
            &light,
            0.10,
        );

        // Selecting Lead Swing and updating its parameter changes its card in place.
        let swing_row = lit.columns[2]
            .nodes
            .iter()
            .position(|n| n.name == "Lead Swing")
            .expect("Lead Swing in STAGE 2");
        app.pointer_lens(crate::common::focused_source(&app).graph(
            cadence_app::pointer::GraphOp::SelectNode {
                col: 2,
                row: swing_row,
                open: false,
            },
        ))
        .unwrap();
        let before = view(&mut app);
        assert!(before.columns[2].nodes[swing_row].detail.contains("18%"));
        let swing_id = node_id_named(&app, "Lead Swing");
        let mut swing_node = app.document().project().node(swing_id).unwrap().clone();
        if let NodeBody::Apply {
            op: TransformOp::Swing { ref mut amount },
            ..
        } = swing_node.body
        {
            *amount = 0.19;
        }
        app.author(cadence_app::MaterialEdit::Edit {
            edit: Edit::PutNode { node: swing_node },
        })
        .unwrap();
        assert!(view(&mut app).columns[2].nodes[swing_row]
            .detail
            .contains("19%"));
        let px_moved = render_checked(
            gpu,
            "graph-07-composition-transform-selected.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.10,
        );
        assert!(crate::common::frame_diff_ratio(&px_lit, &px_moved) > 0.001);

        // 2. Full synthetic showcase song in Composition Graph.
        let (project, demo_path) = build_showcase_project();
        let mut song = App::new_in_memory(project.clone(), demo_path).unwrap();
        song.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        song.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        if !song.layout().zoomed() {
            song.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let song_snap = build_snapshot(&project, 324);
        render_checked(
            gpu,
            "graph-08-composition-showcase.png",
            &song.frame_view(&song_snap, STATUS),
            &dark,
            0.20,
        );
    });
}

#[test]
fn gpu_renders_a_section_placed_twice_as_two_bands_with_conductor_badges() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let mut app = App::new_in_memory(Project::demo(), "instances.json".into()).unwrap();
        let seed_id = section_id_named(&app, "Seed");
        let motion_id = section_id_named(&app, "Motion");
        app.author(cadence_app::ScoreEdit::ResizeSection {
            section: motion_id,
            length_steps: 4 * 16,
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlaceSection {
            section: seed_id,
            start_step: 8 * 16,
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::PlaceSection {
            section: motion_id,
            start_step: 12 * 16,
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::SetSectionKey {
            section: motion_id,
            key: Some(
                Key::new(
                    parse_root_midi("F4").unwrap(),
                    named_scale("major").unwrap(),
                )
                .unwrap(),
            ),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::SetSectionTempo {
            section: motion_id,
            bpm: Some(144.0),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::SetSectionFeel {
            section: motion_id,
            amount: Some(0.0),
        })
        .unwrap();
        let saw_cutoff = voice_param_addr(&app, "Saw", "cutoff");
        app.author(cadence_app::ScoreEdit::SetSectionValue {
            section: motion_id,
            address: saw_cutoff,
            value: Some(3600.0),
        })
        .unwrap();

        let snap = build_snapshot(app.document().project(), 9 * 16 + 2);
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let arrange = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(view) => Some(view),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(
            arrange
                .sections
                .iter()
                .map(|band| (band.name.as_str(), band.start_step / 16 + 1))
                .collect::<Vec<_>>(),
            [("Seed", 1), ("Motion", 5), ("Seed", 9), ("Motion", 13)]
        );
        let motion_ctx = arrange.sections[1]
            .context
            .as_deref()
            .expect("Motion conductor context");
        assert!(motion_ctx.contains("F4 Major"));
        assert!(motion_ctx.contains("144 BPM"));
        assert!(motion_ctx.contains("straight"));
        assert!(motion_ctx.contains("1 value"));

        app.studio(StudioCommand::GoDeck(DeckKind::Bank)).unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let bank = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Bank(view) => Some(view),
                _ => None,
            })
            .expect("Bank deck");
        assert_eq!(
            bank.sections
                .iter()
                .map(|section| (section.name.as_str(), section.placed))
                .collect::<Vec<_>>(),
            [("Seed", 2), ("Motion", 2)]
        );
        render_checked(gpu, "arrange-09-section-instances.png", &frame, &dark, 0.10);

        // Capture sections and override one block on the second Seed (`§` vs `‡`).
        app.author(cadence_app::ScoreEdit::CaptureSection {
            section: seed_id,
            at_step: Some(0),
        })
        .unwrap();
        app.author(cadence_app::ScoreEdit::CaptureSection {
            section: motion_id,
            at_step: Some(4 * 16),
        })
        .unwrap();
        app.view(cadence_app::Cursor::Score(None, 8 * 16)).unwrap();
        app.author(cadence_app::ScoreEdit::OwnSectionBlock { placement: None })
            .unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let arrange = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(view) => Some(view),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(
            arrange.lanes[0]
                .placements
                .iter()
                .map(|block| (
                    block.start_step / 16 + 1,
                    block.section.is_some(),
                    block.own
                ))
                .collect::<Vec<_>>(),
            [
                (1, true, false),
                (5, true, false),
                (9, true, true),
                (13, true, false)
            ]
        );
        render_checked(
            gpu,
            "arrange-10-instance-own-block.png",
            &frame,
            &dark,
            0.10,
        );
    });
}

#[test]
fn gpu_renders_shared_ground_form_in_arrange_and_the_composition_graph() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let mut project = Project::empty();
        project.title = cadence_core::domain::SongName::parse("Shared Ground").unwrap();
        project.bars = cadence_core::domain::BarCount::new(32).unwrap();
        project.bpm = cadence_core::domain::Bpm::new(124.0).unwrap();
        project.feel = Some(0.16);
        project.root_midi = parse_root_midi("D4").unwrap();
        project.scale = named_scale("minor").unwrap();

        let mut next = 1u64;
        let mut alloc = || {
            let id = next;
            next += 1;
            id
        };

        // Sound Racks: 1 shared Kit (for Kick/Hats/Clap) + Bass, Pad, Lead.
        let kit_inst = alloc();
        let bass_inst = alloc();
        let pad_inst = alloc();
        let lead_inst = alloc();
        let mut kit_rack = RackPatch::default_synth();
        kit_rack.set_kit_name("909 Kit").unwrap();
        project
            .racks
            .push(Rack::voice(kit_inst, "909 Kit", kit_rack));
        project.racks.push(Rack::voice(
            bass_inst,
            "Sub Bass",
            RackPatch::default_synth(),
        ));
        project.racks.push(Rack::voice(
            pad_inst,
            "Warm Pad",
            RackPatch::default_synth(),
        ));
        project.racks.push(Rack::voice(
            lead_inst,
            "Pulse Lead",
            RackPatch::default_synth(),
        ));

        // Harmonies (song `Ground` + Chorus `Lift`) and musical source nodes.
        let ground_harm = alloc();
        let lift_harm = alloc();
        let kick_node = alloc();
        let hats_node = alloc();
        let clap_node = alloc();
        let bass_node = alloc();
        let pad_node = alloc();
        let lead_node = alloc();
        let answer_node = alloc();
        let lead_alt = alloc();

        project.nodes.extend([
            Node::named(
                ground_harm,
                "Ground",
                NodeBody::Values {
                    unit: ValueUnit::Degrees,
                    period: 64,
                    mode: ValueMode::Hold,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.0,
                        },
                        ValuePoint {
                            step: 32,
                            value: -2.0,
                        },
                    ],
                },
            ),
            Node::named(
                lift_harm,
                "Lift",
                NodeBody::Values {
                    unit: ValueUnit::Degrees,
                    period: 64,
                    mode: ValueMode::Hold,
                    points: vec![
                        ValuePoint {
                            step: 0,
                            value: 0.0,
                        },
                        ValuePoint {
                            step: 32,
                            value: 3.0,
                        },
                    ],
                },
            ),
            Node::named(
                kick_node,
                "Kick 4x4",
                NodeBody::Notes {
                    length_steps: 16,
                    events: (0..16)
                        .step_by(4)
                        .map(|s| NoteEvent::midi(s, 36).with_velocity(Velocity::new(0.95).unwrap()))
                        .collect(),
                },
            ),
            Node::named(
                hats_node,
                "Hats 8th",
                NodeBody::Notes {
                    length_steps: 16,
                    events: (0..16)
                        .step_by(2)
                        .map(|s| NoteEvent::midi(s, 42).with_velocity(Velocity::new(0.65).unwrap()))
                        .collect(),
                },
            ),
            Node::named(
                clap_node,
                "Clap Backbeat",
                NodeBody::Notes {
                    length_steps: 16,
                    events: vec![
                        NoteEvent::midi(4, 39).with_velocity(Velocity::new(0.88).unwrap()),
                        NoteEvent::midi(12, 39).with_velocity(Velocity::new(0.88).unwrap()),
                    ],
                },
            ),
            Node::named(
                bass_node,
                "Bass Root",
                NodeBody::Notes {
                    length_steps: 16,
                    events: degree_events(&[
                        Some(0),
                        None,
                        None,
                        None,
                        Some(0),
                        None,
                        Some(4),
                        None,
                    ]),
                },
            ),
            Node::named(
                pad_node,
                "Pad Chords",
                NodeBody::Notes {
                    length_steps: 16,
                    events: degree_events(&[Some(0), None, None, None, None, None, None, None]),
                },
            ),
            Node::named(
                lead_node,
                "Motif",
                NodeBody::Notes {
                    length_steps: 16,
                    events: degree_events(&[
                        Some(0),
                        None,
                        Some(2),
                        None,
                        Some(4),
                        None,
                        Some(7),
                        None,
                    ]),
                },
            ),
            Node::named(
                answer_node,
                "Answer",
                NodeBody::Notes {
                    length_steps: 16,
                    events: degree_events(&[
                        Some(4),
                        None,
                        Some(2),
                        None,
                        Some(1),
                        None,
                        Some(0),
                        None,
                    ]),
                },
            ),
            Node::named(
                lead_alt,
                "Motif Answer",
                NodeBody::Apply {
                    op: TransformOp::Every { interval: 4 },
                    bypassed: false,
                    main: lead_node,
                    side: vec![answer_node],
                },
            ),
        ]);
        project.harmony = Some(ground_harm);

        // Lanes: Kick, Hats, Clap share kit_inst (with Kick carrying a local feel override).
        let kick_lane = alloc();
        let hats_lane = alloc();
        let clap_lane = alloc();
        let bass_lane = alloc();
        let pad_lane = alloc();
        let lead_lane = alloc();
        let mut l_kick = Lane::new(kick_lane, "Kick", kit_inst);
        l_kick.voice.feel = Some(0.18);
        let l_hats = Lane::new(hats_lane, "Hats", kit_inst);
        let l_clap = Lane::new(clap_lane, "Clap", kit_inst);
        let mut l_bass = Lane::new(bass_lane, "Bass", bass_inst);
        l_bass
            .placements
            .push(Placement::new(alloc(), bass_node, 0, 32 * 16));
        let mut l_pad = Lane::new(pad_lane, "Pad", pad_inst);
        l_pad.voice.dynamics = Some(0.80);
        l_pad
            .placements
            .push(Placement::new(alloc(), pad_node, 0, 32 * 16));
        let mut l_lead = Lane::new(lead_lane, "Lead", lead_inst);
        l_lead
            .placements
            .push(Placement::new(alloc(), lead_alt, 0, 32 * 16));
        project.lanes = vec![l_kick, l_hats, l_clap, l_bass, l_pad, l_lead];

        // Sections: Verse (bars 1 & 17) and Chorus (bars 9 & 25, Conductor key/harmony/tempo/feel).
        let verse_id = alloc();
        let chorus_id = alloc();
        let mut verse = Section::new(verse_id, "Verse", 8 * 16);
        verse.items.push(Item::Play {
            lane: kick_lane,
            placement: Placement::new(alloc(), kick_node, 0, 8 * 16),
        });
        verse.items.push(Item::Play {
            lane: hats_lane,
            placement: Placement::new(alloc(), hats_node, 0, 8 * 16),
        });
        let mut chorus = Section::new(chorus_id, "Chorus", 8 * 16);
        chorus.conductor = ConductorSlots {
            key: Some(
                Key::new(
                    parse_root_midi("F4").unwrap(),
                    named_scale("major").unwrap(),
                )
                .unwrap(),
            ),
            harmony: Some(lift_harm),
            tempo: Some(128.0),
            feel: Some(0.0),
            time_signature: None,
        };
        chorus.items.push(Item::Play {
            lane: kick_lane,
            placement: Placement::new(alloc(), kick_node, 0, 8 * 16),
        });
        chorus.items.push(Item::Play {
            lane: clap_lane,
            placement: Placement::new(alloc(), clap_node, 0, 8 * 16),
        });
        project.sections = vec![verse, chorus];
        project.instances = vec![
            SectionInstance::new(alloc(), verse_id, 0),
            SectionInstance::new(alloc(), chorus_id, 8 * 16),
            SectionInstance::new(alloc(), verse_id, 16 * 16),
            SectionInstance::new(alloc(), chorus_id, 24 * 16),
        ];
        project
            .validate()
            .expect("synthetic Shared Ground validates");

        let mut app = App::new_in_memory(project.clone(), "shared_ground.json".into()).unwrap();
        let snap = build_snapshot(&project, 8 * 16 + 4);
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 8 * 16 + 4,
            next_step: 8 * 16 + 5,
            playing: true,
            pending: false,
            ..Default::default()
        });

        // Arrange: bracketed kit lanes, Chorus Conductor badges, linked Verse blocks, voice hints.
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(cadence_app::StudioCommand::ZoomViewOut).unwrap();
        let frame = app.frame_view(&snap, STATUS);
        let arrange = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(view) => Some(view),
                _ => None,
            })
            .expect("Arrange deck");
        let bracketed: Vec<_> = arrange
            .lanes
            .iter()
            .filter(|l| l.shares_rack_above || l.shares_rack_below)
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(bracketed, ["Kick", "Hats", "Clap"]);
        assert_eq!(
            arrange.lanes[0]
                .placements
                .iter()
                .map(|block| (block.start_step / 16 + 1, block.selected, block.linked))
                .collect::<Vec<_>>(),
            [
                (1, true, false),
                (9, false, false),
                (17, false, true),
                (25, false, false)
            ]
        );
        assert_eq!(
            arrange.sections[1].context.as_deref(),
            Some("F4 Major · follows Lift · 128 BPM · straight")
        );
        assert_eq!(arrange.lanes[0].voice_hint.as_deref(), Some("swing 18%"));
        assert_eq!(frame.chrome.root_note, "F4");
        render_checked(
            gpu,
            "arrange-11-shared-ground-conductor.png",
            &frame,
            &dark,
            0.10,
        );

        // Composition Graph: song & chorus harmonies reach pitched lanes, 3 lanes meet at the Kit.
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.studio(StudioCommand::GoDeck(DeckKind::Graph)).unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let frame = app.frame_view(&snap, STATUS);
        let graph = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Composition(view) => Some(view),
                _ => None,
            })
            .expect("Composition Graph");
        let kit = graph
            .columns
            .last()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.badge == "KIT")
            .expect("the kit");
        assert_eq!(kit.detail, "3 lanes");
        let side_edges = graph
            .edges
            .iter()
            .filter(|e| e.kind == CompositionEdgeKind::Side)
            .count();
        assert!(
            side_edges >= 7,
            "song & chorus harmonies + Answer side wire should emit >= 7 Side edges, got {side_edges}"
        );
        render_checked(
            gpu,
            "graph-09-shared-ground-composition.png",
            &frame,
            &dark,
            0.10,
        );
    });
}

#[test]
fn gpu_renders_arrange_vertical_scroll_cue_and_single_line_trail() {
    with_gpu(1024, 580, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let mut app =
            App::new_in_memory(Project::empty(), std::path::PathBuf::from("scroll.json")).unwrap();
        app.author(cadence_app::ScoreEdit::SetKey {
            root_midi: parse_root_midi("D4").unwrap(),
            scale: named_scale("harmonic_minor").unwrap(),
        })
        .unwrap();
        for name in [
            "Kick Groove",
            "Hats Shuffle",
            "Clap Accent",
            "Sub Bassline",
            "Warm Pad",
            "Arp Lead",
        ] {
            app.author(cadence_app::ScoreEdit::PlacedLane {
                name: name.into(),
                sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
                length_steps: 8,
                events: degree_events(&[
                    Some(0),
                    None,
                    Some(2),
                    None,
                    Some(4),
                    None,
                    Some(7),
                    None,
                ]),
                start_step: 0,
                duration_steps: Some(64),
                phase: PhaseMode::Song,
                voice: VoiceSlots::default(),
            })
            .unwrap();
        }
        // Build a 4+ crumb trail across distinct named nodes while Arrange stays tiled above.
        for (idx, label) in ["Kick Motif", "Hats Groove", "Clap Fill", "Arp Lead"]
            .into_iter()
            .enumerate()
        {
            let node_id = app.document().project().nodes[idx].id;
            app.author(cadence_app::MaterialEdit::RenameNode {
                node: node_id,
                name: Some(label.into()),
            })
            .unwrap();
            app.view(cadence_app::ViewOp::SelectNode { node: node_id })
                .unwrap();
        }

        let snap = build_snapshot(app.document().project(), 8);
        let frame = app.frame_view(&snap, STATUS);
        assert!(
            frame.chrome.trail.len() >= 4,
            "expected multi-crumb trail, got {:?}",
            frame.chrome.trail
        );
        let px_dark = render_checked(gpu, "arrange-scroll-trail-dark.png", &frame, &dark, 0.15);
        let px_light = render_checked(gpu, "arrange-scroll-trail-light.png", &frame, &light, 0.15);
        assert_ne!(px_dark, px_light);
    });
}

#[test]
fn gpu_renders_mixed_meter_arrange_and_sub_step_pattern_focus() {
    use cadence_app::view::{OverlayView, PatternContentView, UiModeKind};
    use cadence_app::SongPropRow;
    use cadence_core::music::TimeSignature;

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let neon = Theme::midnight_neon();
        let light = Theme::studio_light();
        let meter_4_4 = TimeSignature::new(4, 4).unwrap();
        let meter_7_8 = TimeSignature::new(7, 8).unwrap();
        let meter_6_8 = TimeSignature::new(6, 8).unwrap();

        let mut project = Project::empty();
        project.title = cadence_core::domain::SongName::parse("Mixed Meter Showcase").unwrap();
        project.bpm = cadence_core::domain::Bpm::new(124.0).unwrap();
        project.time_signature = meter_4_4;
        project.bars = cadence_core::domain::BarCount::new(6).unwrap();
        project.root_midi = 60;
        project.racks.push(Rack::voice(
            1,
            "Lead",
            RackPatch::from_template(RackTemplate::Synth),
        ));
        project.racks.push(Rack::voice(
            2,
            "Bass",
            RackPatch::from_template(RackTemplate::Synth),
        ));
        project.nodes.push(Node::named(
            1,
            "IntroLead",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![
                    NoteEvent::midi(0, 60)
                        .with_velocity(Velocity::new(0.9).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(4, 64)
                        .with_velocity(Velocity::new(0.84).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(8, 67)
                        .with_velocity(Velocity::new(0.88).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(12, 72)
                        .with_velocity(Velocity::new(0.86).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                ],
            },
        ));
        // 7/8 pattern (14 steps/bar, 2-step beats) with fractional triplet & half-step sub-steps.
        project.nodes.push(Node::named(
            2,
            "Bridge7",
            NodeBody::Notes {
                length_steps: 14,
                events: vec![
                    NoteEvent::midi(0, 60)
                        .with_velocity(Velocity::new(0.92).unwrap())
                        .with_gate(NoteGate::new(0.32).unwrap()),
                    NoteEvent::midi(0, 64)
                        .with_offset(1.0 / 3.0)
                        .unwrap()
                        .with_velocity(Velocity::new(0.74).unwrap())
                        .with_gate(NoteGate::new(0.32).unwrap()),
                    NoteEvent::midi(0, 67)
                        .with_offset(2.0 / 3.0)
                        .unwrap()
                        .with_velocity(Velocity::new(0.84).unwrap())
                        .with_gate(NoteGate::new(0.32).unwrap()),
                    NoteEvent::midi(2, 65)
                        .with_velocity(Velocity::new(0.80).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(4, 69)
                        .with_velocity(Velocity::new(0.88).unwrap())
                        .with_gate(NoteGate::new(0.45).unwrap()),
                    NoteEvent::midi(4, 72)
                        .with_offset(0.5)
                        .unwrap()
                        .with_velocity(Velocity::new(0.76).unwrap())
                        .with_gate(NoteGate::new(0.45).unwrap()),
                    NoteEvent::midi(6, 71)
                        .with_velocity(Velocity::new(0.82).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(8, 67)
                        .with_velocity(Velocity::new(0.86).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(10, 64)
                        .with_velocity(Velocity::new(0.78).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                    NoteEvent::midi(12, 74)
                        .with_velocity(Velocity::new(0.90).unwrap())
                        .with_gate(NoteGate::new(0.75).unwrap()),
                ],
            },
        ));
        // 6/8 compound pattern (12 steps/bar, 6-step dotted-quarter beats).
        project.nodes.push(Node::named(
            3,
            "Waltz6",
            NodeBody::Notes {
                length_steps: 12,
                events: vec![
                    NoteEvent::midi(0, 60)
                        .with_velocity(Velocity::new(0.92).unwrap())
                        .with_gate(NoteGate::new(0.85).unwrap()),
                    NoteEvent::midi(2, 64)
                        .with_velocity(Velocity::new(0.74).unwrap())
                        .with_gate(NoteGate::new(0.60).unwrap()),
                    NoteEvent::midi(4, 67)
                        .with_velocity(Velocity::new(0.78).unwrap())
                        .with_gate(NoteGate::new(0.60).unwrap()),
                    NoteEvent::midi(6, 72)
                        .with_velocity(Velocity::new(0.90).unwrap())
                        .with_gate(NoteGate::new(0.85).unwrap()),
                    NoteEvent::midi(8, 67)
                        .with_velocity(Velocity::new(0.76).unwrap())
                        .with_gate(NoteGate::new(0.60).unwrap()),
                    NoteEvent::midi(10, 64)
                        .with_velocity(Velocity::new(0.74).unwrap())
                        .with_gate(NoteGate::new(0.60).unwrap()),
                ],
            },
        ));
        project.nodes.push(Node::named(
            4,
            "RootBass",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![
                    NoteEvent::midi(0, 48)
                        .with_velocity(Velocity::new(0.9).unwrap())
                        .with_gate(NoteGate::new(1.5).unwrap()),
                    NoteEvent::midi(4, 53)
                        .with_velocity(Velocity::new(0.85).unwrap())
                        .with_gate(NoteGate::new(1.5).unwrap()),
                ],
            },
        ));
        project.lanes = vec![Lane::new(1, "Lead", 1), Lane::new(2, "Bass", 2)];
        let mut sec_intro = Section::new(100, "Intro", 32);
        sec_intro.items.push(Item::Play {
            lane: 1,
            placement: Placement::new(101, 1, 0, 32),
        });
        sec_intro.items.push(Item::Play {
            lane: 2,
            placement: Placement::new(102, 4, 0, 32),
        });
        let mut sec_bridge = Section::new(200, "Bridge", 28);
        sec_bridge.conductor = ConductorSlots {
            time_signature: Some(meter_7_8),
            ..ConductorSlots::default()
        };
        sec_bridge.items.push(Item::Play {
            lane: 1,
            placement: Placement::new(201, 2, 0, 28),
        });
        sec_bridge.items.push(Item::Play {
            lane: 2,
            placement: Placement::new(202, 4, 0, 28),
        });
        let mut sec_waltz = Section::new(300, "Waltz", 24);
        sec_waltz.conductor = ConductorSlots {
            time_signature: Some(meter_6_8),
            ..ConductorSlots::default()
        };
        sec_waltz.items.push(Item::Play {
            lane: 1,
            placement: Placement::new(301, 3, 0, 24),
        });
        sec_waltz.items.push(Item::Play {
            lane: 2,
            placement: Placement::new(302, 4, 0, 24),
        });
        project.sections = vec![sec_intro, sec_bridge, sec_waltz];
        project.instances = vec![
            SectionInstance::new(1000, 100, 0),
            SectionInstance::new(2000, 200, 32),
            SectionInstance::new(3000, 300, 60),
        ];

        let mut app = App::new_in_memory(
            project.clone(),
            std::path::PathBuf::from("mixed_meter.json"),
        )
        .expect("mixed meter app");
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }

        // Playhead inside 7/8 Bridge section (step 34 -> bar 3, beat 2, step 1 -> "7/8").
        let snap_bridge = build_snapshot(app.document().project(), 34);
        let fv_arr = app.frame_view(&snap_bridge, STATUS);
        assert_eq!(fv_arr.chrome.time_signature, "7/8");
        let arrange = fv_arr
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Arrange(v) => Some(v),
                _ => None,
            })
            .expect("Arrange deck");
        assert_eq!(
            arrange
                .bars
                .iter()
                .map(|b| b.length_steps)
                .collect::<Vec<_>>(),
            vec![16, 16, 14, 14, 12, 12]
        );
        assert_eq!(
            arrange
                .bars
                .iter()
                .map(|b| b.meter_change.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("4/4"), None, Some("7/8"), None, Some("6/8"), None]
        );
        let px_arr_neon =
            render_checked(gpu, "mixed-meter-01-arrange-neon.png", &fv_arr, &neon, 0.15);
        let px_arr_light = render_checked(
            gpu,
            "mixed-meter-02-arrange-light.png",
            &fv_arr,
            &light,
            0.15,
        );
        assert_ne!(px_arr_neon, px_arr_light);

        // Open Bridge7 pattern focused on the 2nd sub-step triplet pill (offset 1/3).
        app.view(cadence_app::ViewOp::SelectNode { node: 2 })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Pattern))
            .unwrap();
        app.view(cadence_app::Cursor::Voice(1)).unwrap();
        let fv_pat = app.frame_view(&snap_bridge, STATUS);
        assert_eq!(fv_pat.chrome.mode_kind, UiModeKind::Normal);
        let pat_ok = fv_pat.decks.iter().any(|d| match &d.view {
            DeckView::Pattern(pv) => {
                pv.steps_per_bar == 14
                    && pv.steps_per_beat == 2
                    && matches!(
                        &pv.content,
                        PatternContentView::Notes { sub_notes, .. }
                            if sub_notes.iter().filter(|n| n.focused_voice).count() == 1
                    )
            }
            _ => false,
        });
        assert!(pat_ok, "7/8 Pattern deck must project 14-step bar, 2-step beats, and one focused sub-step pill");
        let px_pat_neon = render_checked(
            gpu,
            "mixed-meter-03-pattern-substep-7-8-neon.png",
            &fv_pat,
            &neon,
            0.15,
        );
        let px_pat_light = render_checked(
            gpu,
            "mixed-meter-04-pattern-substep-7-8-light.png",
            &fv_pat,
            &light,
            0.15,
        );
        assert_ne!(px_pat_neon, px_pat_light);

        // Also render Song Properties overlay highlighting the Time Signature row.
        app.studio(StudioCommand::SongProperties {
            row: SongPropRow::TimeSignature,
            edit: false,
        })
        .unwrap();
        let fv_props = app.frame_view(&snap_bridge, STATUS);
        assert!(matches!(
            fv_props.overlay,
            Some(OverlayView::SongProperties(_))
        ));
        render_checked(
            gpu,
            "mixed-meter-05-song-props-meter-neon.png",
            &fv_props,
            &neon,
            0.15,
        );
    });
}

#[test]
fn gpu_renders_bsp_workspace_presets_and_tile_snap_overlay() {
    use cadence_app::layout::WorkspacePreset;
    use cadence_gui::decks::build_display_list;
    use cadence_gui::hit::{ChromeHit, HitTarget};
    use cadence_gui::pointer::{PointerButtonKind, PointerController, PointerEvent, PointerMods};

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (project, path) = build_showcase_project();
        let mut app = App::new_in_memory(project, path).unwrap();
        let snap = build_snapshot(app.document().project(), 24);

        let f_compose = app.frame_view(&snap, STATUS);
        assert_eq!(f_compose.active_preset, Some(WorkspacePreset::Compose));
        let px_dark = render_checked(gpu, "bsp-01-compose-dark.png", &f_compose, &dark, 0.12);
        let px_light = render_checked(gpu, "bsp-05-compose-light.png", &f_compose, &light, 0.12);
        assert_ne!(px_dark, px_light);

        // Multi-scale verification (`85%` compact and `150%` high-visibility UI scale).
        let mut f_compose_85 = f_compose.clone();
        f_compose_85.chrome.ui_scale = 0.85;
        let mut f_compose_150 = f_compose.clone();
        f_compose_150.chrome.ui_scale = 1.50;
        let px_85 = render_checked(
            gpu,
            "bsp-07-compose-85pct-dark.png",
            &f_compose_85,
            &dark,
            0.12,
        );
        let px_150 = render_checked(
            gpu,
            "bsp-08-compose-150pct-dark.png",
            &f_compose_150,
            &dark,
            0.12,
        );
        assert_ne!(px_85, px_dark);
        assert_ne!(px_150, px_dark);

        app.view(cadence_app::pointer::WorkspaceOp::SplitTile {
            tile: app.layout().find_kind(DeckKind::Pattern).unwrap(),
            axis: cadence_app::layout::SplitAxis::Horizontal,
            kind: Some(DeckKind::Rack),
        })
        .unwrap();
        let f_compose = app.frame_view(&snap, STATUS);
        // Render live SNAP RIGHT preview overlay while dragging Rack header over Arrange right edge.
        let mut ctrl = PointerController::new();
        let dl_base =
            build_display_list(&f_compose, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        let rack_tile = f_compose
            .decks
            .iter()
            .find(|d| d.kind == DeckKind::Rack)
            .expect("Split Rack tile")
            .id;
        let rack_hdr = dl_base
            .hits()
            .find_target(HitTarget::Chrome(ChromeHit::TileHeader(rack_tile)))
            .expect("Rack tile header")
            .bounds;
        let arrange_body = dl_base
            .hits()
            .entries()
            .iter()
            .find(|e| {
                matches!(
                    e.target,
                    HitTarget::Chrome(ChromeHit::DeckBody {
                        kind: DeckKind::Arrange,
                        ..
                    })
                )
            })
            .expect("Arrange tile body")
            .bounds;
        let start = [rack_hdr.x + 28.0, rack_hdr.center()[1]];
        let over_right = [arrange_body.right() - 24.0, arrange_body.center()[1]];
        ctrl.handle_event(
            PointerEvent::ButtonDown {
                x: start[0],
                y: start[1],
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_compose,
            dl_base.hits(),
        );
        ctrl.handle_event(
            PointerEvent::Move {
                x: over_right[0],
                y: over_right[1],
                mods: PointerMods::default(),
            },
            &mut app,
            &f_compose,
            dl_base.hits(),
        );
        let mut dl_snap =
            build_display_list(&f_compose, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        ctrl.draw_pointer_overlays(&mut dl_snap, &dark);
        let snap_rgba = gpu
            .render_display_list_rgba8(&dl_snap, &dark)
            .expect("snap preview GPU render");
        assert_ne!(snap_rgba, px_dark, "snap preview overlay must be visible");
        crate::common::maybe_save_png(
            "bsp-06-tile-snap-preview-dark.png",
            DEFAULT_W,
            DEFAULT_H,
            &snap_rgba,
        );
        ctrl.cancel_active_drag(&mut app);

        for (preset, file) in [
            (WorkspacePreset::SoundDesign, "bsp-02-sound-design-dark.png"),
            (WorkspacePreset::Mix, "bsp-03-mix-dark.png"),
            (WorkspacePreset::SongMap, "bsp-04-song-map-dark.png"),
        ] {
            app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
                preset,
            ))
            .unwrap();
            let fv = app.frame_view(&snap, STATUS);
            assert_eq!(fv.active_preset, Some(preset));
            render_checked(gpu, file, &fv, &dark, 0.12);
        }
    });
}

#[test]
fn gpu_renders_pattern_material_tree_transform_split_and_pinned_parent_child() {
    use cadence_app::layout::SplitAxis;
    use cadence_app::BranchPatternPreset;

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (project, path) = build_showcase_project();
        let mut app = App::new_in_memory(project, path).unwrap();
        let snap = build_snapshot(app.document().project(), 24);

        // 1. Default Compose workspace showing Motif's live Material Tree (downstream branches + fan-out).
        let f_compose = app.frame_view(&snap, STATUS);
        render_checked(
            gpu,
            "pattern-lens-01-compose-tree-dark.png",
            &f_compose,
            &dark,
            0.12,
        );

        let motif_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| n.display_name() == "Motif")
            .expect("Motif node")
            .id;
        let pat_tile = f_compose
            .decks
            .iter()
            .find(|d| d.kind == DeckKind::Pattern)
            .expect("Compose Pattern tile")
            .id;

        // 2. Branch an Arp child from Motif and render the full Transform Split View (Dark & Light).
        app.pointer_material(cadence_app::pointer::MaterialOp::BranchPatternNode {
            tile: Some(pat_tile),
            node_id: motif_id,
            preset: BranchPatternPreset::Arp,
        })
        .unwrap();
        let arp_id = app
            .editor()
            .workspace()
            .selection()
            .node()
            .expect("branched Arp node");
        if !app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        let f_xform = app.frame_view(&snap, STATUS);
        let px_dark = render_checked(
            gpu,
            "pattern-lens-02-transform-split-dark.png",
            &f_xform,
            &dark,
            0.12,
        );
        let px_light = render_checked(
            gpu,
            "pattern-lens-04-transform-split-light.png",
            &f_xform,
            &light,
            0.12,
        );
        assert_ne!(px_dark, px_light);

        // 3. Side-by-side Parent (Pinned, Tree visible) + Branched Child (Pinned, Tree collapsed, Transform Split).
        if app.layout().zoomed() {
            app.studio(cadence_app::StudioCommand::ToggleZoom).unwrap();
        }
        app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternNodeInTile {
            tile: pat_tile,
            node_id: motif_id,
        })
        .unwrap();
        app.view(cadence_app::pointer::WorkspaceOp::ToggleTilePin(pat_tile))
            .unwrap();
        if let Some(rack_tile) = app
            .layout()
            .tiles()
            .into_iter()
            .find(|t| t.deck.kind == DeckKind::Rack)
            .map(|t| t.id)
        {
            app.view(cadence_app::pointer::WorkspaceOp::CloseTile(rack_tile))
                .unwrap();
        }
        app.view(cadence_app::pointer::WorkspaceOp::SplitTile {
            tile: pat_tile,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Pattern),
        })
        .unwrap();
        let child_tile = app.layout().focus();
        app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternNodeInTile {
            tile: child_tile,
            node_id: arp_id,
        })
        .unwrap();
        app.view(cadence_app::pointer::WorkspaceOp::ToggleTilePin(child_tile))
            .unwrap();
        let f_dual = app.frame_view(&snap, STATUS);
        render_checked(
            gpu,
            "pattern-lens-03-parent-child-split-dark.png",
            &f_dual,
            &dark,
            0.12,
        );
    });
}

#[test]
fn gpu_renders_arrange_form_rail_and_return_arcs_dark_and_light() {
    use cadence_core::material::{Item, Placement, Section, SectionInstance};

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (mut project, path) = build_showcase_project();
        project.bars = project.bars.get().max(24).try_into().unwrap();
        let lane_id = project.lanes[0].id;
        let node_id = project.nodes[0].id;
        let base_id = project.max_id() + 1;
        let s_verse = base_id;
        let s_chorus = base_id + 1;
        let s_break = base_id + 2;
        let mut chorus = Section::new(s_chorus, "Chorus", 64);
        chorus.conductor.tempo = Some(132.0);
        chorus.items.push(Item::Play {
            lane: lane_id,
            placement: Placement::new(base_id + 3, node_id, 0, 64),
        });
        let mut brk = Section::new(s_break, "Break", 64);
        brk.conductor.feel = Some(0.18);
        project.sections = vec![Section::new(s_verse, "Verse", 64), chorus, brk];
        let mut chorus_pass2 = SectionInstance::new(base_id + 13, s_chorus, 192);
        chorus_pass2.overrides.push(Item::Play {
            lane: lane_id,
            placement: Placement::new(base_id + 14, node_id, 0, 64),
        });
        project.instances = vec![
            SectionInstance::new(base_id + 10, s_verse, 0),
            SectionInstance::new(base_id + 11, s_chorus, 64),
            SectionInstance::new(base_id + 12, s_break, 128),
            chorus_pass2,
        ];

        let mut app = App::new_in_memory(project, path).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.pointer_score(cadence_app::pointer::ScoreOp::SelectFormSection {
            section_id: s_chorus,
        })
        .unwrap();
        let snap = build_snapshot(app.document().project(), 72);
        let fv = app.frame_view(&snap, STATUS);
        let px_dark = render_checked(gpu, "arrange-form-rail-dark.png", &fv, &dark, 0.12);
        let px_light = render_checked(gpu, "arrange-form-rail-light.png", &fv, &light, 0.12);
        assert_ne!(px_dark, px_light);
    });
}

#[test]
fn gpu_renders_song_map_follow_sync_and_cross_tile_macro_assign_wire() {
    use cadence_app::layout::{SplitAxis, WorkspacePreset};
    use cadence_app::GraphMode;
    use cadence_gui::decks::build_display_list;
    use cadence_gui::hit::{HitTarget, MacroHit, RackHit};
    use cadence_gui::pointer::{PointerButtonKind, PointerController, PointerEvent, PointerMods};

    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let (project, path) = build_showcase_project();
        let mut app = App::new_in_memory(project, path).unwrap();
        let snap = build_snapshot(app.document().project(), 24);

        // 1. Song Map with `[Signal | Composition]` pills + synchronized Follow optical highlight.
        app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::SongMap,
        ))
        .unwrap();
        let f_sig = app.frame_view(&snap, STATUS);
        render_checked(gpu, "song-map-follow-signal-dark.png", &f_sig, &dark, 0.12);

        app.pointer_lens(crate::common::focused_source(&app).graph(
            cadence_app::pointer::GraphOp::SetGraphMode(GraphMode::Composition),
        ))
        .unwrap();
        let f_comp = app.frame_view(&snap, STATUS);
        render_checked(
            gpu,
            "song-map-follow-composition-dark.png",
            &f_comp,
            &dark,
            0.12,
        );

        // 2. Cross-tile Macro `⊕` drag-to-bind wire locked onto a sibling Rack dial (Dark & Light).
        app.view(cadence_app::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::SoundDesign,
        ))
        .unwrap();
        let rack_tile = app
            .layout()
            .tiles()
            .into_iter()
            .find(|t| t.deck.kind == DeckKind::Rack)
            .expect("Rack tile")
            .id;
        app.view(cadence_app::pointer::WorkspaceOp::SplitTile {
            tile: rack_tile,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Macros),
        })
        .unwrap();
        let f_mac = app.frame_view(&snap, STATUS);
        let dl_base = build_display_list(&f_mac, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        let assign_rect = dl_base
            .hits()
            .find_target(HitTarget::Macros(MacroHit::AssignHandle(0)))
            .expect("M1 ⊕ handle")
            .bounds;
        let dial_rect = dl_base
            .hits()
            .entries()
            .iter()
            .find(|e| matches!(e.target, HitTarget::Rack(RackHit::ControlRow(_))))
            .expect("Rack dial in sibling tile")
            .bounds;

        let mut ctrl = PointerController::new();
        ctrl.handle_event(
            PointerEvent::ButtonDown {
                x: assign_rect.center()[0],
                y: assign_rect.center()[1],
                button: PointerButtonKind::Left,
                mods: PointerMods::default(),
            },
            &mut app,
            &f_mac,
            dl_base.hits(),
        );
        ctrl.handle_event(
            PointerEvent::Move {
                x: dial_rect.center()[0],
                y: dial_rect.center()[1],
                mods: PointerMods::default(),
            },
            &mut app,
            &f_mac,
            dl_base.hits(),
        );

        let mut dl_wire_dark =
            build_display_list(&f_mac, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &dark);
        ctrl.draw_pointer_overlays(&mut dl_wire_dark, &dark);
        let wire_dark_rgba = gpu
            .render_display_list_rgba8(&dl_wire_dark, &dark)
            .expect("macro assign wire GPU render dark");
        crate::common::maybe_save_png(
            "macro-assign-cross-tile-wire-dark.png",
            DEFAULT_W,
            DEFAULT_H,
            &wire_dark_rgba,
        );

        let mut dl_wire_light =
            build_display_list(&f_mac, DEFAULT_W as f32, DEFAULT_H as f32, 1.0, &light);
        ctrl.draw_pointer_overlays(&mut dl_wire_light, &light);
        let wire_light_rgba = gpu
            .render_display_list_rgba8(&dl_wire_light, &light)
            .expect("macro assign wire GPU render light");
        assert_ne!(wire_dark_rgba, wire_light_rgba);
        crate::common::maybe_save_png(
            "macro-assign-cross-tile-wire-light.png",
            DEFAULT_W,
            DEFAULT_H,
            &wire_light_rgba,
        );
        ctrl.cancel_active_drag(&mut app);
    });
}
