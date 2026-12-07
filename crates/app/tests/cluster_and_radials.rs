//! Integration tests for Cluster solver stability invariants, `{h, j, k, l}`-free
//! `RadialSession` mechanics, zero-exit parameter chains, `W` Parameter Bind Radial,
//! Macro live resolution, MIDI Learn, and folded `Group` proxying.

use cadence_app::{
    solve_starfield, Action, App, AudioTelemetry, CausalRank, KeySequence, MemoryHostIo,
    ParamValueInput, PetalRole, PetalTag, SheetKind,
};
use cadence_core::graph::{
    ClusterEndpoint, CombineMode, GroupScope, InPort, NodeBody, NodeId, NotesSpec, OutPort,
    ParamId, ParamTarget, Project, ScoreEdge, SectionSpec, WireCurve, WirePayload,
};
use cadence_core::rack::{FilterModule, LfoModule, SamplerModule, VcaModule, VcoModule};
use cadence_core::runtime::MidiMessage;
use std::sync::Arc;

struct RigIds {
    sec_a: NodeId,
    sec_b: NodeId,
    notes: NodeId,
    vco: NodeId,
    filter: NodeId,
    vca: NodeId,
    lfo: NodeId,
    master: NodeId,
}

fn build_synth_rig_app() -> (App, RigIds) {
    let io = Arc::new(MemoryHostIo::new("/virtual/project"));
    let mut proj = Project::new("Cluster Rig");
    let sec_a = proj.start_section;
    let master = proj.graph.master_bus_id().expect("default master bus");

    let sec_b = proj
        .graph
        .insert_node("Chorus", NodeBody::Section(SectionSpec::default()))
        .unwrap();
    proj.graph
        .connect_wire(
            (sec_a, OutPort::Out),
            (sec_b, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge::default()),
        )
        .unwrap();

    let notes = proj
        .graph
        .insert_node("Lead Notes", NodeBody::Notes(NotesSpec::default()))
        .unwrap();
    let vco = proj
        .graph
        .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let filter = proj
        .graph
        .insert_node("Lead Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let vca = proj
        .graph
        .insert_node("Lead VCA", NodeBody::Vca(VcaModule::default()))
        .unwrap();
    let lfo = proj
        .graph
        .insert_node("Wobble LFO", NodeBody::Lfo(LfoModule::default()))
        .unwrap();

    for sid in [sec_a, sec_b] {
        proj.graph
            .connect_wire(
                (sid, OutPort::Activate),
                (notes, InPort::ScoreActivate),
                WirePayload::activate_default(),
            )
            .unwrap();
    }
    proj.graph
        .connect_wire(
            (notes, OutPort::Out),
            (vco, InPort::PitchCv),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (filter, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (filter, OutPort::Out),
            (vca, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vca, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (lfo, OutPort::Out),
            (filter, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.25,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let mut app = App::from_project(proj, io);
    app.commit_center(filter);
    (
        app,
        RigIds {
            sec_a,
            sec_b,
            notes,
            vco,
            filter,
            vca,
            lfo,
            master,
        },
    )
}

fn press_steps(app: &mut App, strokes: &[&str]) {
    let seq = KeySequence::from_steps(strokes.iter().copied()).expect("valid key sequence");
    app.handle_key_sequence(&seq);
}

#[test]
fn cluster_roam_freezes_topology_until_explicit_commit() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.notes);
    assert_eq!(app.nav().center_id, ids.notes);
    assert_eq!(app.nav().active_section, ids.sec_a);

    let baseline = app.workspace_view(&AudioTelemetry::default()).starfield;
    let baseline_cards: Vec<_> = baseline
        .nodes
        .iter()
        .map(|c| (c.endpoint, c.world_x, c.world_y))
        .collect();

    // Roam freely with unshifted h/j/k/l across South (Sections) and East (VCO) and back.
    for stroke in ["j", "l", "h", "k", "l", "h"] {
        press_steps(&mut app, &[stroke]);
        assert_eq!(
            app.nav().center_id,
            ids.notes,
            "Unshifted '{stroke}' roam must NEVER mutate center_id"
        );
        assert_eq!(
            app.nav().active_section,
            ids.sec_a,
            "Unshifted '{stroke}' roam must NEVER mutate active_section"
        );
        let snap = app.workspace_view(&AudioTelemetry::default()).starfield;
        let cards_now: Vec<_> = snap
            .nodes
            .iter()
            .map(|c| (c.endpoint, c.world_x, c.world_y))
            .collect();
        assert_eq!(
            cards_now, baseline_cards,
            "Starfield world positions and ordering must stay 100% stationary while roaming"
        );
    }

    // Focus `sec_b` and press Enter to commit!
    app.set_focus(ClusterEndpoint::Node(ids.sec_b));
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.nav().center_id, ids.sec_b);
    assert_eq!(
        app.nav().active_section,
        ids.sec_b,
        "Committing onto a Section updates active_section"
    );

    // Backspace pops navigation history back to `notes`, while `active_section` remains `sec_b`.
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(app.nav().center_id, ids.notes);
    assert_eq!(app.nav().active_section, ids.sec_b);

    // Shifted `L` commits directly into East neighbor (`vco`).
    press_steps(&mut app, &["L"]);
    assert_eq!(app.nav().center_id, ids.vco);

    // `f -> f` expands Flash Jump to 2-hop outer neighborhood (reaching `vca` from `vco`)!
    press_steps(&mut app, &["f", "f"]);
    let rad = app.radial().expect("2-hop flash radial open");
    let vca_tag = rad
        .petals
        .iter()
        .find_map(|p| match p.role {
            PetalRole::Action(cadence_app::RadialEffect::CommitEndpoint(
                ClusterEndpoint::Node(nid),
            )) if nid == ids.vca => Some(p.tag.as_char().to_string()),
            _ => None,
        })
        .expect("2-hop flash includes VCA");
    press_steps(&mut app, &[vca_tag.as_str()]);
    assert_eq!(app.nav().center_id, ids.vca);
    assert!(app.radial().is_none());
}

#[test]
fn canonical_sector_ordering_ctx_badge_and_smart_wire_corridors() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.notes);

    let view_sec_a = app.workspace_view(&AudioTelemetry::default()).starfield;
    let score_nodes_a: Vec<_> = view_sec_a
        .nodes
        .iter()
        .filter(|n| n.rank == CausalRank::Score)
        .collect();
    assert_eq!(
        score_nodes_a.iter().map(|c| c.endpoint).collect::<Vec<_>>(),
        vec![
            ClusterEndpoint::Node(ids.sec_a),
            ClusterEndpoint::Node(ids.sec_b)
        ],
        "South Score subgraph follows canonical (ScoreOrder, Id) order"
    );
    assert!(score_nodes_a[0].is_active_context);
    assert!(!score_nodes_a[1].is_active_context);

    // Commit `sec_b` and return to `notes`: Score card order MUST NOT reshuffle on recency!
    app.commit_center(ids.sec_b);
    app.commit_center(ids.notes);
    let view_sec_b = app.workspace_view(&AudioTelemetry::default()).starfield;
    let score_nodes_b: Vec<_> = view_sec_b
        .nodes
        .iter()
        .filter(|n| n.rank == CausalRank::Score)
        .collect();
    assert_eq!(
        score_nodes_b.iter().map(|c| c.endpoint).collect::<Vec<_>>(),
        vec![
            ClusterEndpoint::Node(ids.sec_a),
            ClusterEndpoint::Node(ids.sec_b)
        ],
        "Canonical Score ordering never reshuffles on recency"
    );
    assert!(!score_nodes_b[0].is_active_context);
    assert!(score_nodes_b[1].is_active_context);

    // Every Starfield wire maintains finite positive Bezier corridor clearance.
    let filter_solved = solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(!filter_solved.wires.is_empty());
    for sw in &filter_solved.wires {
        assert!(
            sw.corridor_px > 0.0 && sw.corridor_px.is_finite(),
            "Starfield wire Bezier corridor must be finite and positive, got {}",
            sw.corridor_px
        );
    }
}

#[test]
fn folded_group_proxying_and_macro_pin_sculpting() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.filter);
    press_steps(&mut app, &["e", "c", "Esc"]);
    press_steps(&mut app, &["z", "p"]);
    assert_eq!(app.project().graph.groups().len(), 1);
    let gid = *app.project().graph.groups().keys().next().unwrap();
    assert!(matches!(
        app.project().graph.group(gid).unwrap().scope,
        GroupScope::Poly { voices: 8, .. }
    ));

    // Pin active Cutoff param onto Group macro ring (`z -> n`).
    press_steps(&mut app, &["z", "n"]);
    assert_eq!(app.project().graph.group(gid).unwrap().macro_pins.len(), 1);

    let cutoff_t = ParamTarget::node(ids.filter, ParamId(1));
    let cutoff_before = app.read_param_norm(cutoff_t).unwrap();

    // Fold group (`z -> z`): router steps `center_id` outside the group and focuses `FoldedGroup(gid)`!
    press_steps(&mut app, &["z", "z"]);
    assert!(app.project().graph.group(gid).unwrap().folded);
    assert_eq!(app.nav().focus, ClusterEndpoint::FoldedGroup(gid));

    // Starfield proxies internal group members to `ClusterEndpoint::FoldedGroup(gid)`!
    app.commit_center(ids.master);
    let master_starfield =
        solve_starfield(app.project(), app.nav().active_section, app.starfield());
    assert!(
        master_starfield
            .nodes
            .iter()
            .any(|c| c.endpoint == ClusterEndpoint::FoldedGroup(gid)),
        "Folded group must appear as a single FoldedGroup proxy card"
    );
    assert!(
        !master_starfield
            .nodes
            .iter()
            .any(|c| c.endpoint == ClusterEndpoint::Node(ids.vca)),
        "Internal folded member must not leak alongside FoldedGroup proxy"
    );

    // From `notes`, `f -> f` (2-hop Flash Jump) traverses across `FoldedGroup(gid)` to reach `master`!
    app.commit_center(ids.notes);
    press_steps(&mut app, &["f", "f"]);
    let has_master_two_hop = app.radial().unwrap().petals.iter().any(|p| {
        matches!(
            p.role,
            PetalRole::Action(cadence_app::RadialEffect::CommitEndpoint(
                ClusterEndpoint::Node(nid)
            )) if nid == ids.master
        )
    });
    assert!(
        has_master_two_hop,
        "2-hop Flash Jump must traverse external wires of FoldedGroup to reach Master"
    );
    press_steps(&mut app, &["Esc"]);

    // Focus the FoldedGroup card on `master` and press `e` -> `k` to sculpt its pinned Cutoff macro directly!
    app.commit_center(ids.master);
    app.set_focus(ClusterEndpoint::FoldedGroup(gid));
    press_steps(&mut app, &["e", "k", "k", "Esc"]);
    let cutoff_after = app.read_param_norm(cutoff_t).unwrap();
    assert!(
        cutoff_after > cutoff_before,
        "Sculpting folded group macro pin must adjust underlying member param ({cutoff_before} -> {cutoff_after})"
    );

    // Dive into group (`Enter` unfolds and centers primary member); parent group appears in North sector,
    // and focusing it + pressing `Enter` folds the group and steps back outside!
    press_steps(&mut app, &["Enter"]);
    assert!(!app.project().graph.group(gid).unwrap().folded);
    assert!(app
        .project()
        .graph
        .group(gid)
        .unwrap()
        .members
        .contains(&app.nav().center_id));
    app.set_focus(ClusterEndpoint::FoldedGroup(gid));
    app.sanitize_nav();
    assert_eq!(
        app.nav().focus,
        ClusterEndpoint::FoldedGroup(gid),
        "North parent group card must remain focusable while inside unfolded group"
    );
    press_steps(&mut app, &["Enter"]);
    assert!(
        app.project().graph.group(gid).unwrap().folded,
        "Committing North parent group card folds the group and steps outside"
    );
    assert!(!app
        .project()
        .graph
        .group(gid)
        .unwrap()
        .members
        .contains(&app.nav().center_id));

    // Unfold (`Enter`) and unwrap (`z -> u`).
    press_steps(&mut app, &["Enter"]);
    assert!(!app.project().graph.group(gid).unwrap().folded);
    press_steps(&mut app, &["z", "u"]);
    assert!(app.project().graph.groups().is_empty());
}

#[test]
fn all_radial_menus_enforce_hjkl_free_petal_tags() {
    let (mut app, ids) = build_synth_rig_app();
    let check_radial = |app: &App, context: &str| {
        let rad = app
            .radial()
            .unwrap_or_else(|| panic!("expected radial for {context}"));
        for p in &rad.petals {
            if let PetalTag::Safe(st) = p.tag {
                assert!(
                    !matches!(st.as_char(), 'h' | 'j' | 'k' | 'l'),
                    "SafeTag in {context} violated hjkl-free invariant: {}",
                    st.as_char()
                );
            }
            assert!(
                !matches!(p.tag.as_char(), 'h' | 'j' | 'k' | 'l'),
                "PetalTag in {context} collided with h/j/k/l: {}",
                p.tag.as_char()
            );
        }
    };

    for (ctx, keys) in [
        ("flash 1-hop", &["f"][..]),
        ("flash 2-hop", &["f", "f"][..]),
        ("node sculpt", &["e"][..]),
        ("param bind W", &["e", "W"][..]),
        ("hub wire picker", &["w"][..]),
        ("splice inline", &["i"][..]),
        ("attach east", &["a", "l"][..]),
        ("group menu", &["z"][..]),
        ("go menu", &["g"][..]),
        ("cue menu", &["c"][..]),
        ("transport menu", &["t"][..]),
    ] {
        app.close_modal();
        app.commit_center(ids.filter);
        press_steps(&mut app, keys);
        check_radial(&app, ctx);
    }

    // Also check neighbor wire sculptor (`w` while focused on West neighbor `vco`).
    app.close_modal();
    app.set_focus(ClusterEndpoint::Node(ids.vco));
    press_steps(&mut app, &["w"]);
    check_radial(&app, "neighbor wire sculpt");
}

#[test]
fn zero_exit_sculpt_chain_inline_unit_parse_coarse_and_reset() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.filter);
    let cutoff_t = ParamTarget::node(ids.filter, ParamId(1));
    let res_t = ParamTarget::node(ids.filter, ParamId(2));

    let c0 = app.read_param_norm(cutoff_t).unwrap();
    let r0 = app.read_param_norm(res_t).unwrap();

    // Single zero-exit radial session: `e -> c -> kkk -> r -> kk -> Esc`!
    press_steps(&mut app, &["e", "c", "k", "k", "k"]);
    assert!(
        app.radial().is_some(),
        "Sculpt petal nudging must NEVER exit radial"
    );
    press_steps(&mut app, &["r", "k", "k"]);
    assert!(
        app.radial().is_some(),
        "Switching Sculpt petals via SafeTag has zero exit"
    );
    press_steps(&mut app, &["Esc"]);
    assert!(app.radial().is_none());

    let c1 = app.read_param_norm(cutoff_t).unwrap();
    let r1 = app.read_param_norm(res_t).unwrap();
    assert!(c1 > c0, "Cutoff nudged up");
    assert!(r1 > r0, "Resonance nudged up in same radial session");

    // Coarse `K` (5x step), `=` inline `"440Hz"` parser via `ValueScale::parse`, and `Backspace` reset!
    press_steps(&mut app, &["e", "c", "="]);
    let entry_seq = KeySequence::from_steps([
        cadence_app::KeyStep::text("440Hz"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    app.handle_key_sequence(&entry_seq);
    assert!(
        app.radial().is_some(),
        "Committing inline '=' value returns to radial"
    );
    let spec = app
        .project()
        .graph
        .node(ids.filter)
        .unwrap()
        .body
        .param_spec(ParamId(1))
        .unwrap();
    let c_parsed = spec
        .scale
        .denormalize(app.read_param_norm(cutoff_t).unwrap());
    assert!(
        (c_parsed - 440.0).abs() < 2.0,
        "Inline '=' unit string parsed to ~440 Hz, got {c_parsed}"
    );

    press_steps(&mut app, &["K"]);
    let c_coarse = spec
        .scale
        .denormalize(app.read_param_norm(cutoff_t).unwrap());
    assert!(
        c_coarse > c_parsed + 10.0,
        "Coarse 'K' nudged significantly above 440 Hz"
    );

    press_steps(&mut app, &["Backspace", "Esc"]);
    let c_reset = app.read_param_norm(cutoff_t).unwrap();
    assert!(
        (c_reset - spec.default_norm).abs() < 1e-5,
        "Backspace resets active Sculpt petal to default_norm"
    );
}

#[test]
fn param_bind_radial_macro_fanout_curve_cord_midi_learn_and_sampler_browser() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.filter);
    let res_target = ParamTarget::node(ids.filter, ParamId(2));
    let base_res = app
        .project()
        .graph
        .resolve_param(res_target, None, None, None)
        .unwrap();

    // 1. `e -> r -> W -> m`: Bind Resonance to a newly created Macro!
    press_steps(&mut app, &["e", "r", "W", "m"]);
    let macro_id = app
        .project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&nid, n)| matches!(n.body, NodeBody::Macro(_)).then_some(nid))
        .expect("Macro node spawned and wired");
    app.apply(Action::SetParam {
        target: ParamTarget::node(macro_id, ParamId(0)),
        value: ParamValueInput::Norm(1.0),
    })
    .unwrap();
    let mod_res = app
        .project()
        .graph
        .resolve_param(res_target, None, None, None)
        .unwrap();
    assert!(
        mod_res > base_res,
        "Macro movement resolves live effective Resonance ({base_res} -> {mod_res})"
    );

    // 2. `e -> c -> W -> c`: Attach a new Curve modulator onto Cutoff!
    let curves_before = app
        .project()
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Curve(_)))
        .count();
    press_steps(&mut app, &["e", "c", "W", "c"]);
    let curves_after = app
        .project()
        .graph
        .nodes()
        .values()
        .filter(|n| matches!(n.body, NodeBody::Curve(_)))
        .count();
    assert_eq!(curves_after, curves_before + 1);

    // 3. Yank cord (`y` on LFO), focus VCO, `e -> W -> p` plugs held cord into VCO first param!
    app.set_focus(ClusterEndpoint::Node(ids.lfo));
    press_steps(&mut app, &["y"]);
    app.commit_center(ids.vco);
    let wires_before = app.project().graph.wires().len();
    press_steps(&mut app, &["e", "W", "p"]);
    assert_eq!(app.project().graph.wires().len(), wires_before + 1);

    // 4. `e -> W -> i`: Arm MIDI Learn on VCO param, then send hardware CC 74!
    press_steps(&mut app, &["e", "W", "i"]);
    assert!(app.midi().learning.is_some(), "W -> i arms MIDI Learn");
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 127,
    });
    assert!(
        app.midi().learning.is_none(),
        "First CC message binds and clears learn state"
    );
    assert_eq!(app.midi().bindings.len(), 1);
    let vco_p0 = ParamTarget::node(ids.vco, ParamId(0));
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 0,
    });
    assert!(app.read_param_norm(vco_p0).unwrap() < 0.02);
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 127,
    });
    assert!(app.read_param_norm(vco_p0).unwrap() > 0.98);

    // 5. `e -> b` on a `Sampler` opens the Sample Browser Sheet!
    let created = app
        .apply(Action::CreateNode {
            name: "Drum Sampler".into(),
            body: NodeBody::Sampler(SamplerModule::default()),
            group: None,
        })
        .unwrap()
        .created_node
        .unwrap();
    app.commit_center(created);
    press_steps(&mut app, &["e", "b"]);
    assert_eq!(
        app.sheet().map(|s| s.kind),
        Some(SheetKind::Browser {
            target_sampler: Some(created)
        })
    );
}

#[test]
fn score_walk_volta_loopback_pickup_mixed_meter_live_modulation_and_group_audition() {
    use cadence_core::graph::{CurvePoint, CurveSpec, ScoreTransition, SegmentShape};
    use cadence_core::music::TimeSignature;

    let io = Arc::new(MemoryHostIo::new("/virtual/eval"));
    let mut proj = Project::new("Eval Walk & Live");
    let verse = proj.start_section;
    if let Some(NodeBody::Section(sec)) = proj.graph.node_mut(verse).map(|n| &mut n.body) {
        sec.bars = 2;
        sec.time_signature = Some(TimeSignature::new(4, 4).unwrap());
    }
    let ending_1 = proj
        .graph
        .insert_node(
            "Ending 1",
            NodeBody::Section(SectionSpec {
                bars: 1,
                time_signature: Some(TimeSignature::new(3, 4).unwrap()),
                ..SectionSpec::default()
            }),
        )
        .unwrap();
    let ending_2 = proj
        .graph
        .insert_node(
            "Ending 2",
            NodeBody::Section(SectionSpec {
                bars: 1,
                time_signature: Some(TimeSignature::new(5, 4).unwrap()),
                ..SectionSpec::default()
            }),
        )
        .unwrap();

    // Verse pass 1 -> Ending 1 (pickup_steps = +2 anacrusis overlap) -> LoopBack(1) -> Verse pass 2 -> Ending 2!
    proj.graph
        .connect_wire(
            (verse, OutPort::Out),
            (ending_1, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::VoltaPass { pass: 1 },
                pickup_steps: 2,
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (ending_1, OutPort::Out),
            (verse, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::LoopBack { repeats: 1 },
                pickup_steps: 0,
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (verse, OutPort::Out),
            (ending_2, InPort::ScoreIn),
            WirePayload::Score(ScoreEdge {
                transition: ScoreTransition::VoltaPass { pass: 2 },
                pickup_steps: -2,
            }),
        )
        .unwrap();

    let master = proj.graph.master_bus_id().unwrap();
    let vco = proj
        .graph
        .insert_node("Poly VCO", NodeBody::Vco(VcoModule::default()))
        .unwrap();
    let filter = proj
        .graph
        .insert_node("Poly Filter", NodeBody::Filter(FilterModule::default()))
        .unwrap();
    let curve = proj
        .graph
        .insert_node(
            "Sweep Curve",
            NodeBody::Curve(CurveSpec {
                length_steps: 16,
                points: vec![
                    CurvePoint {
                        step_pos: 0.0,
                        value: 0.0,
                        shape: SegmentShape::Linear,
                    },
                    CurvePoint {
                        step_pos: 16.0,
                        value: 1.0,
                        shape: SegmentShape::Linear,
                    },
                ],
                ..CurveSpec::default()
            }),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (vco, OutPort::Out),
            (filter, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (filter, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )
        .unwrap();
    proj.graph
        .connect_wire(
            (curve, OutPort::Out),
            (filter, InPort::Param(ParamId(1))),
            WirePayload::Signal {
                mode: CombineMode::Add,
                amount: 0.5,
                range: None,
                curve: WireCurve::Linear,
            },
        )
        .unwrap();

    let core_tl = cadence_core::eval::walk_score(&proj).unwrap();
    let app_tl = cadence_app::walk_score(&proj);
    assert_eq!(app_tl.spans.len(), core_tl.spans.len());
    assert_eq!(app_tl.total_bars, core_tl.total_bars as u32);
    assert_eq!(app_tl.total_steps, core_tl.total_steps);
    for (asp, csp) in app_tl.spans.iter().zip(core_tl.spans.iter()) {
        assert_eq!(asp.section_id, csp.section_id);
        assert_eq!(u16::from(asp.pass), csp.pass_index);
        assert_eq!(u16::from(asp.total_passes), csp.pass_total);
        assert_eq!(asp.start_step, csp.start_step);
        assert_eq!(asp.active_start_step, csp.active_start_step);
        assert_eq!(asp.pickup_steps, csp.pickup_steps);
    }
    // Positive pickup (+2) shifts active_start_step 2 steps BEFORE structural start_step (32 -> 30).
    assert_eq!(app_tl.spans[1].start_step, 32);
    assert_eq!(app_tl.spans[1].active_start_step, 30);
    // Negative pickup (-2) delays active_start_step 2 steps AFTER structural start_step (76 -> 78).
    assert_eq!(app_tl.spans[3].start_step, 76);
    assert_eq!(app_tl.spans[3].active_start_step, 78);

    let mut app = App::from_project(proj, io);
    // Mixed-meter advance across 2 bars of 4/4 (32 steps) + 1 bar of 3/4 (12 steps) = 44 steps!
    assert_eq!(app.advance("3 bars").unwrap(), 44);

    // Live Curve modulation advances dynamically with transport step across StarfieldNodeView & RadialHaloView!
    app.commit_center(filter);
    app.sync_transport_clock(0, 0.0);
    let eff_at_0 = app
        .workspace_view(&AudioTelemetry::default())
        .starfield
        .nodes
        .iter()
        .find(|n| n.endpoint == ClusterEndpoint::Node(filter))
        .unwrap()
        .params
        .iter()
        .find(|p| p.param_id == ParamId(1))
        .unwrap()
        .effective_norm;
    app.sync_transport_clock(12, 0.0);
    let eff_at_12 = app
        .workspace_view(&AudioTelemetry::default())
        .starfield
        .nodes
        .iter()
        .find(|n| n.endpoint == ClusterEndpoint::Node(filter))
        .unwrap()
        .params
        .iter()
        .find(|p| p.param_id == ParamId(1))
        .unwrap()
        .effective_norm;
    assert!(
        eff_at_12 > eff_at_0 + 0.15,
        "Time-varying Curve modulator updates live effective_norm ({eff_at_0} -> {eff_at_12})"
    );

    // Wrap into folded Poly group and trigger `t -> u` Audition while focused on `FoldedGroup`!
    press_steps(&mut app, &["z", "p", "z", "z"]);
    let gid = *app.project().graph.groups().keys().next().unwrap();
    app.commit_center(master);
    app.set_focus(ClusterEndpoint::FoldedGroup(gid));
    press_steps(&mut app, &["t", "u"]);
    let aud_plan = app
        .compile_active_audition()
        .unwrap()
        .expect("FoldedGroup audition armed and compiled");
    assert!(
        app.project()
            .graph
            .group(gid)
            .unwrap()
            .members
            .contains(&aud_plan.target),
        "Audition on FoldedGroup targeted group member rather than Master hub"
    );
    assert!(app.compile_score().is_ok());
}
