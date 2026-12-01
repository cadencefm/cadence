//! Integration tests for Cluster solver stability invariants, `{h, j, k, l}`-free
//! `RadialSession` mechanics, zero-exit parameter chains, `W` Parameter Bind Radial,
//! Macro live resolution, MIDI Learn, and folded `Group` proxying.

use cadence_app::{
    Action, App, AudioTelemetry, ClusterSolver, KeySequence, MemoryHostIo, ParamValueInput,
    PetalRole, PetalTag, SheetKind,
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
                WirePayload::Activate,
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
    assert_eq!(app.nav.center_id, ids.notes);
    assert_eq!(app.nav.active_section, ids.sec_a);

    let baseline = app.workspace_view(&AudioTelemetry::default()).cluster;
    let baseline_cards: Vec<_> = baseline
        .north
        .iter()
        .chain(&baseline.west)
        .chain(&baseline.east)
        .chain(&baseline.south)
        .map(|c| (c.endpoint, c.rect))
        .collect();

    // Roam freely with unshifted h/j/k/l across North (Sections) and East (VCO) and back.
    for stroke in ["k", "l", "h", "j", "l", "h", "k"] {
        press_steps(&mut app, &[stroke]);
        assert_eq!(
            app.nav.center_id, ids.notes,
            "Unshifted '{stroke}' roam must NEVER mutate center_id"
        );
        assert_eq!(
            app.nav.active_section, ids.sec_a,
            "Unshifted '{stroke}' roam must NEVER mutate active_section"
        );
        let snap = app.workspace_view(&AudioTelemetry::default()).cluster;
        let cards_now: Vec<_> = snap
            .north
            .iter()
            .chain(&snap.west)
            .chain(&snap.east)
            .chain(&snap.south)
            .map(|c| (c.endpoint, c.rect))
            .collect();
        assert_eq!(
            cards_now, baseline_cards,
            "Card positions and ordering must stay 100% frozen while roaming"
        );
    }

    // Focus `sec_b` and press Enter to commit!
    app.nav.focus = ClusterEndpoint::Node(ids.sec_b);
    press_steps(&mut app, &["Enter"]);
    assert_eq!(app.nav.center_id, ids.sec_b);
    assert_eq!(
        app.nav.active_section, ids.sec_b,
        "Committing onto a Section updates active_section"
    );

    // Backspace pops navigation history back to `notes`, while `active_section` remains `sec_b`.
    press_steps(&mut app, &["Backspace"]);
    assert_eq!(app.nav.center_id, ids.notes);
    assert_eq!(app.nav.active_section, ids.sec_b);

    // Shifted `L` commits directly into East neighbor (`vco`).
    press_steps(&mut app, &["L"]);
    assert_eq!(app.nav.center_id, ids.vco);

    // `f -> f` expands Flash Jump to 2-hop outer neighborhood (reaching `vca` from `vco`)!
    press_steps(&mut app, &["f", "f"]);
    let rad = app.radial.as_ref().expect("2-hop flash radial open");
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
    assert_eq!(app.nav.center_id, ids.vca);
    assert!(app.radial.is_none());
}

#[test]
fn canonical_sector_ordering_ctx_badge_and_smart_wire_corridors() {
    let (mut app, ids) = build_synth_rig_app();
    app.commit_center(ids.notes);

    let view_sec_a = app.workspace_view(&AudioTelemetry::default()).cluster;
    assert_eq!(
        view_sec_a
            .north
            .iter()
            .map(|c| c.endpoint)
            .collect::<Vec<_>>(),
        vec![
            ClusterEndpoint::Node(ids.sec_a),
            ClusterEndpoint::Node(ids.sec_b)
        ],
        "North sector follows canonical (KindRank, ScoreOrder, Id) order"
    );
    assert!(view_sec_a.north[0].is_active_context);
    assert!(!view_sec_a.north[1].is_active_context);

    // Commit `sec_b` and return to `notes`: North card order MUST NOT reshuffle on recency!
    app.commit_center(ids.sec_b);
    app.commit_center(ids.notes);
    let view_sec_b = app.workspace_view(&AudioTelemetry::default()).cluster;
    assert_eq!(
        view_sec_b
            .north
            .iter()
            .map(|c| c.endpoint)
            .collect::<Vec<_>>(),
        vec![
            ClusterEndpoint::Node(ids.sec_a),
            ClusterEndpoint::Node(ids.sec_b)
        ],
        "Canonical North sector ordering never reshuffles on recency"
    );
    assert!(!view_sec_b.north[0].is_active_context);
    assert!(view_sec_b.north[1].is_active_context);

    // Every SmartWire maintains >= 100 px Bezier corridor clearance.
    let filter_solved = ClusterSolver::solve(app.project(), ids.filter, app.nav.active_section);
    assert!(!filter_solved.wires.is_empty());
    for sw in &filter_solved.wires {
        assert!(
            sw.corridor_px >= 100.0,
            "SmartWire Bezier corridor must be >= 100 px, got {}",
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
    assert_eq!(app.nav.focus, ClusterEndpoint::FoldedGroup(gid));

    // From `master`, West sector proxies internal group members to `ClusterEndpoint::FoldedGroup(gid)`!
    app.commit_center(ids.master);
    let master_cluster = ClusterSolver::solve(app.project(), ids.master, app.nav.active_section);
    assert!(
        master_cluster
            .west
            .iter()
            .any(|c| c.endpoint == ClusterEndpoint::FoldedGroup(gid)),
        "Folded group must appear as a single FoldedGroup proxy card"
    );
    assert!(
        !master_cluster
            .west
            .iter()
            .any(|c| c.endpoint == ClusterEndpoint::Node(ids.vca)),
        "Internal folded member must not leak alongside FoldedGroup proxy"
    );

    // From `notes`, `f -> f` (2-hop Flash Jump) traverses across `FoldedGroup(gid)` to reach `master`!
    app.commit_center(ids.notes);
    press_steps(&mut app, &["f", "f"]);
    let has_master_two_hop = app.radial.as_ref().unwrap().petals.iter().any(|p| {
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
    app.nav.focus = ClusterEndpoint::FoldedGroup(gid);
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
        .contains(&app.nav.center_id));
    app.nav.focus = ClusterEndpoint::FoldedGroup(gid);
    app.nav.sanitize(app.doc.project());
    assert_eq!(
        app.nav.focus,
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
        .contains(&app.nav.center_id));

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
            .radial
            .as_ref()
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
        app.radial = None;
        app.commit_center(ids.filter);
        press_steps(&mut app, keys);
        check_radial(&app, ctx);
    }

    // Also check neighbor wire sculptor (`w` while focused on West neighbor `vco`).
    app.radial = None;
    app.nav.focus = ClusterEndpoint::Node(ids.vco);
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
        app.radial.is_some(),
        "Sculpt petal nudging must NEVER exit radial"
    );
    press_steps(&mut app, &["r", "k", "k"]);
    assert!(
        app.radial.is_some(),
        "Switching Sculpt petals via SafeTag has zero exit"
    );
    press_steps(&mut app, &["Esc"]);
    assert!(app.radial.is_none());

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
        app.radial.is_some(),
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
    app.nav.focus = ClusterEndpoint::Node(ids.lfo);
    press_steps(&mut app, &["y"]);
    app.commit_center(ids.vco);
    let wires_before = app.project().graph.wires().len();
    press_steps(&mut app, &["e", "W", "p"]);
    assert_eq!(app.project().graph.wires().len(), wires_before + 1);

    // 4. `e -> W -> i`: Arm MIDI Learn on VCO param, then send hardware CC 74!
    press_steps(&mut app, &["e", "W", "i"]);
    assert!(app.midi.learning.is_some(), "W -> i arms MIDI Learn");
    app.handle_midi(MidiMessage::Control {
        channel: 0,
        controller: 74,
        value: 127,
    });
    assert!(
        app.midi.learning.is_none(),
        "First CC message binds and clears learn state"
    );
    assert_eq!(app.midi.bindings.len(), 1);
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
        app.sheet.as_ref().map(|s| s.kind),
        Some(SheetKind::Browser {
            target_sampler: Some(created)
        })
    );
}
