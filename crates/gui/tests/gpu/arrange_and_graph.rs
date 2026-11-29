use crate::common::{
    build_snapshot, load_demo_project, render_checked, with_gpu, DEFAULT_H, DEFAULT_W, STATUS,
};
use cadence_app::view::{DeckView, GraphTarget};
use cadence_app::{Action, App, ArrangeView};
use cadence_core::material::{Boundary, LanePart, Part, Pattern, PatternKind, Placement, Project};
use cadence_core::mixer::{ChannelKind, ChannelRef};
use cadence_core::runtime::AudioSnapshot;
use cadence_gui::theme::Theme;

#[test]
fn gpu_renders_arrange_overview_roll_scrolloff_and_signal_graph_cables() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let neon = Theme::midnight_neon();
        let light = Theme::studio_light();
        let (project, demo_path) = load_demo_project();
        let snap = build_snapshot(&project, 324);

        // 1. Zoomed-out Evaluated Overview (25% -> 50% + live override)
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&demo_path));
        let mut app = App::new_with_library(project.clone(), demo_path.clone(), lib)
            .expect("init Afterglow app");
        app.press_keys([cadence_app::KeyStep::text("vozz")])
            .unwrap();
        app.arrange_ui.zoom = 0.25;
        let px_over_25 = render_checked(
            gpu,
            "arrange-01-overview-25pct.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );

        app.arrange_ui.zoom = 0.5;
        app.observe_transport(128, 129, true, false);
        if let Some(lane0) = app.project().lanes.first().cloned() {
            if let Some(&lp) = lane0.parts.last() {
                let _ = app.apply(Action::Launch {
                    lane: lane0.id,
                    part: lp,
                    at: Some(Boundary::Now),
                });
                app.observe_transport(324, 325, true, false);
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

        // 2. Evaluated Lane Roll (`vr`) with fractional sub-step `:mini` + Swing + live override
        let mut roll_project = project.clone();
        let (base_pat, mini_pat, live_pat) = (950, 951, 952);
        roll_project.patterns.push(Pattern {
            id: base_pat,
            name: "Sparkle Mini".into(),
            kind: PatternKind::Mini {
                code: "c4 [e4 g4] [b4 d5 c5] g4 [a4 c5 e5 g5] f4 [e4 g4 b4] d4".into(),
                steps: 8,
            },
        });
        roll_project.patterns.push(Pattern {
            id: mini_pat,
            name: "Sparkle Swung".into(),
            kind: PatternKind::Swing {
                source: base_pat,
                amount: 0.30,
            },
        });
        roll_project.patterns.push(Pattern {
            id: live_pat,
            name: "Live Arp".into(),
            kind: PatternKind::Mini {
                code: "[c5 e5 g5] [b4 d5 f5] [a4 c5 e5] [g4 b4 d5]".into(),
                steps: 4,
            },
        });
        let inst_id = roll_project.instruments[0].id;
        roll_project
            .parts
            .push(Part::new(960, "Sparkle", mini_pat, inst_id));
        roll_project
            .parts
            .push(Part::new(961, "Live Arp", live_pat, inst_id));
        let lane_id = roll_project.lanes[0].id;
        roll_project.lanes[0].parts.push(LanePart::new(960));
        roll_project.lanes[0].parts.push(LanePart::new(961));
        roll_project.lanes[0].placements = vec![Placement::new(970, 960, 0, 128)];

        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&demo_path));
        let mut roll_app = App::new_with_library(roll_project, demo_path.clone(), lib).unwrap();
        roll_app.selected_lane = Some(lane_id);
        roll_app.arrange_ui.view = ArrangeView::Roll;
        roll_app.arrange_ui.zoom = 4.0;
        roll_app.press_keys(["z", "z"]).unwrap();
        roll_app.observe_transport(32, 33, true, false);
        roll_app
            .apply(Action::Launch {
                lane: lane_id,
                part: LanePart::new(961),
                at: Some(Boundary::Now),
            })
            .unwrap();
        roll_app.observe_transport(36, 37, true, false);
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

        // 3. Arrange user cursor scrolloff (split vs playhead overlap) across Dark, Neon, Light
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&demo_path));
        let mut cur_app = App::new_with_library(project.clone(), demo_path.clone(), lib).unwrap();
        cur_app.press_keys(["g", "a"]).unwrap();
        for _ in 0..14 {
            cur_app.press_keys(["l"]).unwrap();
        }
        let snap_split = AudioSnapshot {
            playing: true,
            absolute_step: 150,
            step_fraction: 0.35,
            ..AudioSnapshot::default()
        };
        cur_app.observe_transport(150, 151, true, false);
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
        cur_app.observe_transport(224, 225, true, false);
        let px_overlap = render_checked(
            gpu,
            "arrange-07-cursor-playhead-overlap.png",
            &cur_app.frame_view(&snap_overlap, STATUS),
            &dark,
            0.20,
        );
        assert_ne!(px_dark, px_overlap);

        // 4. Signal Graph: dual-edge offscreen back-panel wires (`▲`/`▼`)
        let mut graph_project = project;
        let base_src_id = graph_project
            .patterns
            .iter()
            .find(|p| matches!(p.kind, PatternKind::Notes { .. } | PatternKind::Mini { .. }))
            .expect("note pattern")
            .id;
        let inst0_id = graph_project.instruments[0].id;
        for i in 0..16u64 {
            let src_id = 800 + i * 2;
            let drv_id = 801 + i * 2;
            graph_project.patterns.push(Pattern {
                id: src_id,
                name: format!("Layer Src {:02}", i + 1),
                kind: PatternKind::Mini {
                    code: "c4 e4 g4 b4".into(),
                    steps: 4,
                },
            });
            graph_project.patterns.push(Pattern {
                id: drv_id,
                name: format!("Layer Drv {:02}", i + 1),
                kind: PatternKind::Transpose {
                    source: if i % 2 == 0 { base_src_id } else { src_id },
                    semitones: 12,
                },
            });
            graph_project.parts.push(Part::new(
                860 + i,
                format!("Layer Part {:02}", i + 1),
                drv_id,
                inst0_id,
            ));
        }
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&demo_path));
        let mut graph_app = App::new_with_library(graph_project, demo_path, lib).unwrap();
        graph_app
            .press_keys([cadence_app::KeyStep::text("gGzz")])
            .unwrap();
        let (inst_col, parts_col, parts_count) = {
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
                .position(|c| c.title == "INSTRUMENTS")
                .expect("INSTRUMENTS column");
            let parts_col = gv
                .columns
                .iter()
                .position(|c| c.title == "PARTS")
                .expect("PARTS column");
            (inst_col, parts_col, gv.columns[parts_col].nodes.len())
        };
        graph_app.view_state.graph_col = inst_col;
        graph_app.view_state.graph_row = 0;
        let px_graph_inst = render_checked(
            gpu,
            "graph-01-offscreen-wires.png",
            &graph_app.frame_view(&snap, STATUS),
            &dark,
            0.20,
        );
        graph_app.view_state.graph_col = parts_col;
        graph_app.view_state.graph_row = parts_count / 2;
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
        let lead_ch = fx_app.project().mixer.channels[0].id;
        fx_app
            .apply(Action::CreateChannel {
                name: "VerbRet".into(),
                kind: ChannelKind::Return,
            })
            .unwrap();
        let ret_id = fx_app
            .project()
            .mixer
            .channels
            .iter()
            .find(|c| c.name == "VerbRet")
            .unwrap()
            .id;
        fx_app
            .apply(Action::SetChannelSend {
                channel: lead_ch,
                target: ret_id,
                amount: Some(0.42),
            })
            .unwrap();
        fx_app
            .apply(Action::AddEffect {
                channel: ChannelRef::Channel(lead_ch),
                kind: "filter".into(),
            })
            .unwrap();
        fx_app
            .apply(Action::AddEffect {
                channel: ChannelRef::Channel(lead_ch),
                kind: "delay".into(),
            })
            .unwrap();
        let delay_id = fx_app.channel(lead_ch).unwrap().inserts.last().unwrap().id;
        fx_app
            .apply(Action::SetEffectBypass {
                device: delay_id,
                bypassed: true,
            })
            .unwrap();
        let src_part = fx_app.project().parts[0].name.clone();
        let dst_ch = fx_app.project().mixer.channels[0].name.clone();
        fx_app
            .execute_command(&format!("duck LeadPump {src_part} {dst_ch} 0.65 140"))
            .unwrap();
        fx_app.execute_command("macro 1 name Sweep").unwrap();
        fx_app
            .execute_command("macro 1 bind instrument Saw cutoff 0.15 0.90")
            .unwrap();
        fx_app
            .execute_command("macro 1 bind channel Lead pan 0.90 0.10")
            .unwrap();

        let fx_snap = build_snapshot(fx_app.project(), 8);
        fx_app
            .press_keys([cadence_app::KeyStep::text("gGzz")])
            .unwrap();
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
                    if node.target == GraphTarget::Channel(ChannelRef::Channel(lead_ch)) {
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
        fx_app.view_state.graph_col = ch_pos.0;
        fx_app.view_state.graph_row = ch_pos.1;
        let px_fx_cables = render_checked(
            gpu,
            "graph-03-fx-send-duck-cables.png",
            &fx_app.frame_view(&fx_snap, STATUS),
            &dark,
            0.20,
        );

        fx_app.view_state.graph_col = macro_col;
        fx_app.view_state.graph_row = 0;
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
fn gpu_renders_a_bracket_joining_lanes_that_share_an_instrument() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();
        let mut app =
            App::new_in_memory(Project::empty(), "shared_instrument.json".into()).unwrap();
        // Three lanes interleave through one synth; Bass has a sound of its own.
        app.execute_command("part new Acid synth 0 . . . 4 . . .")
            .unwrap();
        app.execute_command("part new Bass synth 0 . . 0 . . 4 .")
            .unwrap();
        app.execute_command("part new Answer \"@Acid sound\" . . 7 . . . 2 .")
            .unwrap();
        app.execute_command("part new Ghost \"@Acid sound\" . 9 . . . . . 9")
            .unwrap();
        let snap = build_snapshot(app.project(), 4);
        app.press_keys(["g", "a"]).unwrap();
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
            .map(|l| {
                (
                    l.name.as_str(),
                    l.shares_instrument_above,
                    l.shares_instrument_below,
                )
            })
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
fn gpu_renders_the_composition_graph_with_stages_and_a_lit_path() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let light = Theme::studio_light();

        // 1. A small song: one harmony followed by two lanes, a kit split over two lanes.
        let mut app = App::new_in_memory(Project::empty(), "composition.json".into()).unwrap();
        app.execute_command("pattern degrees Harmony 32 hold 0:0 16:3")
            .unwrap();
        app.execute_command("part new Lead synth 0 . 2 . 4 . 2 .")
            .unwrap();
        app.execute_command("part new Bass synth 0 . . . 0 . . .")
            .unwrap();
        app.execute_command("part new Acid synth 0 . . 0 . . 4 .")
            .unwrap();
        app.execute_command("part new Answer \"@Acid sound\" . . 7 . . . 2 .")
            .unwrap();
        app.execute_command("wrap Lead add Harmony").unwrap();
        app.execute_command("wrap Lead swing 18%").unwrap();
        app.execute_command("wrap Bass add Harmony").unwrap();
        app.execute_command("wrap Answer chance 60%").unwrap();
        let snap = build_snapshot(app.project(), 4);
        app.press_keys([cadence_app::KeyStep::text("gGvzz")])
            .unwrap();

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
        assert_eq!(
            titles,
            [
                "SOURCES",
                "STAGE 1",
                "STAGE 2",
                "PARTS",
                "LANES",
                "INSTRUMENTS"
            ]
        );
        let names = |col: usize| -> Vec<String> {
            graph.columns[col]
                .nodes
                .iter()
                .map(|n| n.name.clone())
                .collect()
        };
        assert_eq!(
            names(3),
            ["Lead", "Bass", "Acid", "Answer"],
            "parts follow lane order"
        );
        assert_eq!(
            names(2),
            ["Lead motif swing"],
            "the swing sits a stage after the follow"
        );
        assert_eq!(names(5), ["Lead sound", "Bass sound", "Acid sound"]);

        // Select the harmony: everything that follows it lights up, across both lanes.
        let harmony = graph.columns[0]
            .nodes
            .iter()
            .position(|n| n.name == "Harmony")
            .unwrap();
        app.view_state.composition_col = 0;
        app.view_state.composition_row = harmony;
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

        // Moving to a transform and nudging it changes its card in place.
        app.press_keys(["l", "l"]).unwrap();
        let before = view(&mut app);
        assert_eq!(before.columns[2].nodes[0].detail, "18%");
        app.press_keys(["."]).unwrap();
        assert_eq!(view(&mut app).columns[2].nodes[0].detail, "19%");
        let px_moved = render_checked(
            gpu,
            "graph-07-composition-transform-selected.png",
            &app.frame_view(&snap, STATUS),
            &dark,
            0.10,
        );
        assert!(crate::common::frame_diff_ratio(&px_lit, &px_moved) > 0.001);

        // 2. A full song.
        let (project, demo_path) = load_demo_project();
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&demo_path));
        let mut song = App::new_with_library(project.clone(), demo_path, lib).unwrap();
        song.press_keys([cadence_app::KeyStep::text("gGvzz")])
            .unwrap();
        let song_snap = build_snapshot(&project, 324);
        render_checked(
            gpu,
            "graph-08-composition-afterglow.png",
            &song.frame_view(&song_snap, STATUS),
            &dark,
            0.20,
        );
    });
}

#[test]
fn gpu_renders_a_section_placed_twice_as_two_bands_and_counts_it_in_the_bank() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let mut app = App::new_in_memory(Project::demo(), "instances.json".into()).unwrap();
        app.execute_command("section Motion length 4").unwrap();
        app.execute_command("section Seed place 9").unwrap();
        app.execute_command("section Motion place 13").unwrap();
        app.execute_command("section Motion key F4 major").unwrap();
        let snap = build_snapshot(app.project(), 9 * 16 + 2);
        app.press_keys(["g", "a"]).unwrap();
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

        // The sections take their bars, and the second Seed gets a lead of its own: the
        // section's blocks carry the section sign, the instance's own the double dagger.
        app.execute_command("section Seed capture 1").unwrap();
        app.execute_command("section Motion capture 5").unwrap();
        app.arrange_ui.step = 8 * 16;
        app.select_at_cursor();
        app.execute_command("section Seed own").unwrap();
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
fn gpu_renders_the_shared_ground_example_in_arrange_and_the_composition_graph() {
    with_gpu(DEFAULT_W, DEFAULT_H, |gpu| {
        let dark = Theme::cadence_dark();
        let path = crate::common::repo_root().join("examples/shared-ground/project.json");
        let project = cadence_app::load_project(&path).expect("load Shared Ground");
        let lib = cadence_core::sampler::SampleLibrary::from_roots(&[], Some(&path));
        let mut app = App::new_with_library(project.clone(), path, lib).unwrap();
        let snap = build_snapshot(&project, 8 * 16 + 4);

        // Arrange, zoomed out to the whole form: the kit's three lanes are bracketed, each
        // chorus band names its context, and the block under the cursor is selected whole
        // with its twin in the other verse linked to it.
        app.press_keys([cadence_app::KeyStep::text("gazz-")])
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
        let bracketed: Vec<_> = arrange
            .lanes
            .iter()
            .filter(|l| l.shares_instrument_above || l.shares_instrument_below)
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
            arrange
                .sections
                .iter()
                .map(|band| band.under_cursor)
                .collect::<Vec<_>>(),
            [true, false, false, false],
            "the band the cursor is in"
        );
        assert_eq!(
            arrange.sections[1].context.as_deref(),
            Some("F4 Major · follows Lift")
        );
        assert_eq!(
            frame.chrome.song_context.as_deref(),
            Some("follows Lift · swing 16%"),
            "the playhead is in the chorus"
        );
        assert_eq!(frame.chrome.root_note, "F4");
        render_checked(
            gpu,
            "example-01-shared-ground-arrange.png",
            &frame,
            &dark,
            0.10,
        );

        // Composition Graph: the progression reaches every pitched part, three lanes meet at
        // the kit.
        app.press_keys([cadence_app::KeyStep::text("zzgGvzz")])
            .unwrap();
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
        let followers = graph
            .edges
            .iter()
            .filter(|e| e.kind == cadence_app::view::CompositionEdgeKind::Side)
            .count();
        assert_eq!(
            followers, 4,
            "the progression reaches bass, pad and lead, and the lead reads its answer"
        );
        render_checked(
            gpu,
            "example-02-shared-ground-composition.png",
            &frame,
            &dark,
            0.10,
        );
    });
}
