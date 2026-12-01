//! End-to-end `App` radial-chord workflow integration tests:
//! `f` / `ff` Flash Jump, Frozen Topology roam, `e` + `SafeTag` + `W` Parameter Bind,
//! `w` Wire Sculptor, `i` Splice Inline, `a` + `h/j/k/l` Sector Attach, `z` Group
//! (`Poly`/`Kit`/`Visual`, fold/unfold, pin, unwrap), `y/p` Share Cord vs `Y/P` Clone,
//! `x` / `X` Dissolve, `c` Section Cue, and `t -> u` Audition.

use cadence_app::{
    parse_key_stroke, Action, App, AppOutcome, ClusterSolver, KeySequence, PetalTag,
};
use cadence_core::graph::{
    ClusterEndpoint, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamId, ParamTarget,
    WirePayload, WIRE_PARAM_AMOUNT,
};

fn send_strokes(app: &mut App, strokes: &[&str]) -> AppOutcome {
    let seq = KeySequence::from_steps(strokes.iter().copied()).expect("valid key sequence");
    app.handle_key_sequence(&seq)
}

fn find_node_by_kind<F>(app: &App, pred: F) -> NodeId
where
    F: Fn(&NodeBody) -> bool,
{
    app.project()
        .graph
        .nodes()
        .iter()
        .find_map(|(&id, n)| pred(&n.body).then_some(id))
        .expect("expected matching node in graph")
}

#[test]
fn attach_flash_jump_splice_wire_sculpt_and_dissolve_chords() {
    let mut app = App::new();
    let sec1 = app.project().start_section;
    let master = app.project().graph.master_bus_id().unwrap();
    assert_eq!(app.nav.center_id, sec1);

    // 1. Sector Attach (`a -> l -> n` attaches `Notes` East of `Section 1`;
    //    `L` commits East onto `Notes`; `a -> l -> v` attaches `VCO` East of `Notes`;
    //    `L` commits onto `VCO`; `a -> l -> v` attaches `VCA` East of `VCO`).
    send_strokes(&mut app, &["a", "l", "n"]);
    let notes_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Notes(_)));

    // Frozen Topology Invariant: roaming East with `l` moves `focus` to `Notes` WITHOUT changing `center_id`!
    send_strokes(&mut app, &["l"]);
    assert_eq!(
        app.nav.center_id, sec1,
        "`l` roam must never mutate center_id"
    );
    assert_eq!(app.nav.focus, ClusterEndpoint::Node(notes_id));

    // `Enter` commits `notes_id` as the new Hub.
    send_strokes(&mut app, &["Enter"]);
    assert_eq!(app.nav.center_id, notes_id);

    send_strokes(&mut app, &["a", "l", "v"]);
    let vco_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Vco(_)));
    app.commit_center(vco_id);

    send_strokes(&mut app, &["a", "l", "v"]);
    let vca_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Vca(_)));
    app.apply(Action::ConnectWire {
        from: (vca_id, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    // 2. Wire Sculptor (`w` on East neighbor `VCA` nudges `VCO -> VCA` wire amount via `[a]` + `j`!).
    app.commit_center(vco_id);
    send_strokes(&mut app, &["l", "w"]);
    assert_eq!(app.mode_name(), "RADIAL");
    send_strokes(&mut app, &["a", "j", "j", "Esc"]);
    assert_eq!(app.mode_name(), "CLUSTER");
    let vco_vca_wire = app
        .project()
        .graph
        .wires()
        .iter()
        .find_map(|(&wid, w)| (w.from.0 == vco_id && w.to.0 == vca_id).then_some(wid))
        .unwrap();
    let sculpted_amt = app
        .read_param_norm(ParamTarget::wire(vco_vca_wire, WIRE_PARAM_AMOUNT))
        .unwrap();
    assert!(
        (sculpted_amt - 0.75).abs() > 1e-4,
        "w -> a -> j -> j must nudge wire amount away from default norm"
    );

    // 3. Splice Inline (`i -> f` on neighbor `VCA` splits `VCO -> VCA` into `VCO -> Filter -> VCA`,
    //    centers `Filter`, and opens its `e` Sculpt radial!).
    send_strokes(&mut app, &["i", "f"]);
    let filter_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Filter(_)));
    assert_eq!(
        app.nav.center_id, filter_id,
        "splice must center new Filter"
    );
    assert_eq!(
        app.mode_name(),
        "RADIAL",
        "splice must bloom Filter Sculpt radial"
    );

    // 4. Inside `e` Sculpt radial on `Filter`: select Cutoff (`c`), nudge up (`k k k` coalesced!),
    //    then press `W` (`Shift+W`) -> `m` to bind Cutoff to a new `Macro`!
    let cutoff_before = app
        .read_param_norm(ParamTarget::node(filter_id, ParamId(1)))
        .unwrap();
    send_strokes(&mut app, &["c", "k", "k", "k"]);
    let cutoff_after = app
        .read_param_norm(ParamTarget::node(filter_id, ParamId(1)))
        .unwrap();
    assert!(
        cutoff_after > cutoff_before,
        "e -> c -> kkk must raise Filter Cutoff"
    );

    send_strokes(&mut app, &["W", "m"]);
    assert_eq!(app.mode_name(), "CLUSTER");
    let macro_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Macro(_)));
    assert!(
        app.project().graph.wires().values().any(|w| {
            w.from == (macro_id, OutPort::Out) && w.to == (filter_id, InPort::Param(ParamId(1)))
        }),
        "`e -> W -> m` must create a Macro wired to Filter Cutoff"
    );

    // Undo (`u`) unwinds the Macro bind cleanly, and a second `u` unwinds ALL THREE `k k k` nudges in one coalesced step!
    send_strokes(&mut app, &["u"]);
    assert!(app.project().graph.node(macro_id).is_none());
    send_strokes(&mut app, &["u"]);
    let cutoff_undone = app
        .read_param_norm(ParamTarget::node(filter_id, ParamId(1)))
        .unwrap();
    assert!(
        (cutoff_undone - cutoff_before).abs() < 1e-5,
        "coalesced `k k k` gesture must undo completely in a single `u` step ({cutoff_undone} vs {cutoff_before})"
    );
    send_strokes(&mut app, &["U", "U"]); // Redo both!

    // 5. Flash Jump (`f` 1-hop and `f -> f` 2-hop outer ring!).
    send_strokes(&mut app, &["f"]);
    let flash_1 = app.radial.as_ref().expect("1-hop flash radial");
    let one_hop_count = flash_1.petals.len();
    assert!(one_hop_count >= 2);
    send_strokes(&mut app, &["f"]);
    let flash_2 = app.radial.as_ref().expect("2-hop flash radial");
    assert!(
        flash_2.petals.len() >= one_hop_count,
        "2-hop `ff` flash must include outer-ring cards"
    );
    let jump_tag = match flash_2.petals[0].tag {
        PetalTag::Safe(t) => t.as_char().to_string(),
        PetalTag::Comma => ",".to_string(),
    };
    send_strokes(&mut app, &[&jump_tag]);
    assert_eq!(app.mode_name(), "CLUSTER");

    // 6. Dissolve (`X` on `Filter` removes `Filter` and heals `VCO -> VCA` directly!).
    app.commit_center(filter_id);
    send_strokes(&mut app, &["X"]);
    assert!(app.project().graph.node(filter_id).is_none());
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (vco_id, OutPort::Out) && w.to == (vca_id, InPort::AudioIn)),
        "`X` Dissolve must heal VCO -> VCA wire directly"
    );

    // `x` on focused neighbor unplugs wire cleanly.
    app.commit_center(vco_id);
    let solved = ClusterSolver::solve(app.project(), app.nav.center_id, app.nav.active_section);
    if !solved.east.is_empty() {
        send_strokes(&mut app, &["l", "x"]);
        assert!(
            !app.project()
                .graph
                .wires()
                .values()
                .any(|w| w.from.0 == vco_id && w.to.0 == vca_id),
            "`x` must unplug VCO -> VCA wire"
        );
        send_strokes(&mut app, &["u"]); // Undo unplug
    }
    app.project().validate().unwrap();
}

#[test]
fn group_wrap_fold_pin_unwrap_share_cord_clone_cue_and_audition_chords() {
    let mut app = App::new();
    let sec1 = app.project().start_section;
    let master = app.project().graph.master_bus_id().unwrap();

    // Add a second Section (`a -> l -> s` from `Section 1`) so `c` Cue radial has 2 sections!
    send_strokes(&mut app, &["a", "l", "s"]);
    let sec2 = *app
        .project()
        .graph
        .nodes()
        .keys()
        .find(|&&id| {
            id != sec1
                && matches!(
                    app.project().graph.node(id).unwrap().body,
                    NodeBody::Section(_)
                )
        })
        .unwrap();

    // Attach `Notes` (`a -> l -> n`) and two `VCO`s (`VCO A` and `VCO B`).
    send_strokes(&mut app, &["a", "l", "n"]);
    let notes_id = find_node_by_kind(&app, |b| matches!(b, NodeBody::Notes(_)));
    app.commit_center(notes_id);
    send_strokes(&mut app, &["a", "l", "v"]);
    let vco_a = find_node_by_kind(&app, |b| matches!(b, NodeBody::Vco(_)));
    app.apply(Action::ConnectWire {
        from: (vco_a, OutPort::Out),
        to: (master, InPort::AudioIn),
        payload: WirePayload::signal_default(),
    })
    .unwrap();

    // 1. `z` Group Radial:
    //    - `z -> p`: Wrap `VCO A` into `GroupScope::Poly`
    //    - `z -> n`: Pin active parameter onto group ring
    //    - `z -> z`: Toggle Group fold
    //    - `z -> u`: Unwrap Group
    //    - Also verify `z -> t` (`Kit`) and `z -> g` (`Visual`)!
    app.commit_center(vco_a);
    send_strokes(&mut app, &["z", "p"]);
    let gid_poly = *app
        .project()
        .graph
        .groups()
        .keys()
        .next()
        .expect("Poly group");
    assert!(matches!(
        app.project().graph.group(gid_poly).unwrap().scope,
        GroupScope::Poly { .. }
    ));

    send_strokes(&mut app, &["z", "n"]);
    assert!(
        !app.project()
            .graph
            .group(gid_poly)
            .unwrap()
            .macro_pins
            .is_empty(),
        "`z -> n` must pin parameter onto Group macro_pins"
    );

    let folded_before = app.project().graph.group(gid_poly).unwrap().folded;
    send_strokes(&mut app, &["z", "z"]);
    assert_eq!(
        app.project().graph.group(gid_poly).unwrap().folded,
        !folded_before,
        "`z -> z` must toggle Group folded state"
    );

    send_strokes(&mut app, &["z", "u"]);
    assert!(
        app.project().graph.groups().is_empty(),
        "`z -> u` must unwrap Group while preserving member nodes"
    );
    assert!(app.project().graph.node(vco_a).is_some());

    // `z -> t` wraps `Kit` and `z -> u` unwraps; `z -> g` wraps `Visual`.
    app.commit_center(vco_a);
    send_strokes(&mut app, &["z", "t"]);
    let gid_kit = *app.project().graph.groups().keys().next().unwrap();
    assert!(matches!(
        app.project().graph.group(gid_kit).unwrap().scope,
        GroupScope::Kit { .. }
    ));
    send_strokes(&mut app, &["z", "u"]);

    app.commit_center(vco_a);
    send_strokes(&mut app, &["z", "g"]);
    let gid_vis = *app.project().graph.groups().keys().next().unwrap();
    assert_eq!(
        app.project().graph.group(gid_vis).unwrap().scope,
        GroupScope::Visual
    );
    send_strokes(&mut app, &["z", "u"]);

    // 2. `Y` / `P` Clone & Attach vs `y` / `p` Share Cord:
    //    - Focus `VCO A`, press `Y` (yank blueprint), focus `Master`, press `P` -> duplicates an INDEPENDENT `VCO` wired to `Master`!
    app.commit_center(vco_a);
    app.handle_key(parse_key_stroke("Y").unwrap());
    app.commit_center(master);
    app.handle_key(parse_key_stroke("P").unwrap());
    let vco_ids: Vec<NodeId> = app
        .project()
        .graph
        .nodes()
        .iter()
        .filter_map(|(&id, n)| matches!(n.body, NodeBody::Vco(_)).then_some(id))
        .collect();
    assert_eq!(
        vco_ids.len(),
        2,
        "`Y -> P` must clone an independent second VCO"
    );
    let vco_b = *vco_ids.iter().find(|&&id| id != vco_a).unwrap();

    //    - Focus `Notes`, press `y` (grab live output cord), focus `VCO B`, press `p` -> wires the SAME `Notes` node to `VCO B`!
    let node_count_before_share = app.project().graph.nodes().len();
    app.commit_center(notes_id);
    app.handle_key(parse_key_stroke("y").unwrap());
    app.commit_center(vco_b);
    app.handle_key(parse_key_stroke("p").unwrap());
    assert_eq!(
        app.project().graph.nodes().len(),
        node_count_before_share,
        "`y -> p` Share Cord must NOT duplicate nodes"
    );
    assert!(
        app.project()
            .graph
            .wires()
            .values()
            .any(|w| w.from == (notes_id, OutPort::Out) && w.to.0 == vco_b),
        "`y -> p` must connect shared Notes output cord into VCO B"
    );

    // 3. `c` Section Cue radial: select second section petal -> sets `transport.cued_section`, then `c -> x` clears cue!
    send_strokes(&mut app, &["c"]);
    let cue_radial = app.radial.as_ref().expect("Cue radial open");
    let sec2_tag = cue_radial
        .petals
        .iter()
        .find_map(|p| match (&p.role, p.tag) {
            (
                cadence_app::PetalRole::Action(cadence_app::RadialEffect::CueSection {
                    section: Some(sid),
                    ..
                }),
                PetalTag::Safe(t),
            ) if *sid == sec2 => Some(t.as_char().to_string()),
            _ => None,
        })
        .expect("Section 2 petal in Cue radial");
    send_strokes(&mut app, &[&sec2_tag]);
    assert_eq!(app.transport.cued_section.map(|(s, _)| s), Some(sec2));
    send_strokes(&mut app, &["c", "x"]);
    assert_eq!(app.transport.cued_section, None);

    // 4. `t -> u` Audition chord on `VCO A`: arms `transport.audition_node` and compiles `AuditionPlan`!
    app.commit_center(vco_a);
    send_strokes(&mut app, &["t", "u"]);
    assert_eq!(app.transport.audition_node, Some(vco_a));
    let aud_plan = app
        .compile_active_audition()
        .expect("compile active audition")
        .expect("AuditionPlan present");
    assert_eq!(aud_plan.target, vco_a);
    assert!(aud_plan.score.arrangement_steps() > 0);

    // Pressing `t -> u` again toggles audition off cleanly.
    send_strokes(&mut app, &["t", "u"]);
    assert_eq!(app.transport.audition_node, None);
}
