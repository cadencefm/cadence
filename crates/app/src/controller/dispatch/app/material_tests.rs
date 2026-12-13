//! Material submissions enter through the session's authoring decision.
use super::{App, Reply};
use crate::controller::dispatch::authoring::Submission;
use cadence_core::material::Project;

#[test]
fn visit_stage_and_new_inline_inputs_get_distinct_ids_in_one_transaction() {
    use crate::drafts::DraftSubmission;
    use crate::{Action, DeckKind, MaterialEditScope, NodeBody, TransformOp};

    let original = Project::demo();
    let visit = original.instances[0].id;
    let source = original.lanes[0].placements[0].node;
    let mut app = App::new_in_memory(original.clone(), "inline.json".into()).unwrap();
    app.apply(Action::SelectNode { node: source }).unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.apply(crate::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(visit),
    })
    .unwrap();
    let main = original.lanes[2].placements[0].node;
    let submission = DraftSubmission {
        target: Some(source),
        wrap: None,
        name: original.node(source).unwrap().name.clone(),
        body: NodeBody::Apply {
            op: TransformOp::Mask,
            main,
            side: vec![crate::drafts::form::INLINE_SIDE_PLACEHOLDER_ID],
            bypassed: false,
        },
        inline_sides: vec![(
            0,
            NodeBody::Rhythm {
                steps: vec![true, false],
            },
        )],
    };
    app.respond(Reply::SubmitSheet(Box::new(Submission::Material(
        submission,
    ))))
    .unwrap();
    let project = app.document().project();
    assert_eq!(project.nodes.len(), original.nodes.len() + 2);
    let [(authored, replacement)] = project.instances[0].node_overrides.as_slice() else {
        panic!("expected a visit stage override")
    };
    assert_eq!(*authored, source);
    let stage = project.node(*replacement).unwrap();
    assert!(stage.name.is_none());
    let NodeBody::Apply { side, .. } = &stage.body else {
        panic!("missing mask")
    };
    assert!(matches!(
        project.node(side[0]).unwrap().body,
        NodeBody::Rhythm { .. }
    ));
    assert_eq!(project.node(source), original.node(source));
    app.apply(Action::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
}

#[test]
fn commit_authoring_wraps_control_with_inline_side_curve_and_variation_atomically() {
    use crate::drafts::{Draft, DraftOutcome};
    use crate::{Action, ChainSite, KeyCode, KeyEvent, KeyModifiers, NodeBody, TransformOp};

    let mut app = App::new_in_memory(Project::demo(), "author-commit.json".into()).unwrap();
    let placement_id = app.document().project().lanes[0].placements[0].id;
    let orig_node = app.document().project().lanes[0].placements[0].node;
    let site = ChainSite::Placement(placement_id);

    // 1. Wrap Placement with Control + newly allocated inline Values curve in one transaction.
    let mut draft = Draft::wrap_control(
        app.document().project(),
        site,
        orig_node,
        "Placement".into(),
        Some("cutoff".into()),
    );
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    // Move to "+ New inline control curve" (last reference candidate) and submit.
    let count = draft.view(app.document().project()).candidates.len();
    for _ in 0..count {
        draft.handle_key(app.document().project(), key(KeyCode::Down));
    }
    let DraftOutcome::Submit(sub) = draft.handle_key(
        app.document().project(),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
    ) else {
        panic!(
            "Control wrap submission failed: {:?}",
            draft.view(app.document().project()).error
        );
    };
    assert_eq!(sub.name, None);
    assert_eq!(sub.inline_sides.len(), 1);

    let before_nodes = app.document().project().nodes.len();
    app.respond(Reply::SubmitSheet(Box::new(Submission::Material(sub))))
        .unwrap();
    // Both unnamed Control stage AND unnamed side Values curve survive GC at 1 pointer each.
    assert_eq!(app.document().project().nodes.len(), before_nodes + 2);
    let new_head = app.document().project().lanes[0].placements[0].node;
    assert_ne!(new_head, orig_node);
    let head_node = app
        .document()
        .project()
        .node(new_head)
        .expect("new Control node exists");
    assert!(head_node.name.is_none());
    let NodeBody::Apply {
        op: TransformOp::Control { ref target },
        main,
        ref side,
        ..
    } = head_node.body
    else {
        panic!("expected Apply(Control), got {:?}", head_node.body);
    };
    assert_eq!(target, "cutoff");
    assert_eq!(main, orig_node);
    assert_eq!(side.len(), 1);
    let side_node = app
        .document()
        .project()
        .node(side[0])
        .expect("inline side curve survived GC");
    assert!(side_node.name.is_none());
    assert!(matches!(side_node.body, NodeBody::Values { .. }));

    // Single Undo removes both unnamed nodes and restores the original placement head.
    app.apply(Action::Undo).unwrap();
    assert_eq!(
        app.document().project().lanes[0].placements[0].node,
        orig_node
    );
    assert_eq!(app.document().project().nodes.len(), before_nodes);

    // 2. Wrap Placement with an unnamed inline Variation node.
    let mut var_draft = Draft::wrap(
        app.document().project(),
        site,
        orig_node,
        "Placement".into(),
    );
    var_draft.handle_key(app.document().project(), key(KeyCode::Char('a')));
    let DraftOutcome::Submit(var_sub) = var_draft.handle_key(
        app.document().project(),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
    ) else {
        panic!(
            "Variation wrap submission failed: {:?}",
            var_draft.view(app.document().project()).error
        );
    };
    assert_eq!(var_sub.name, None);
    app.respond(Reply::SubmitSheet(Box::new(Submission::Material(var_sub))))
        .unwrap();
    let var_head = app.document().project().lanes[0].placements[0].node;
    let var_node = app
        .document()
        .project()
        .node(var_head)
        .expect("Variation node survived GC");
    assert!(var_node.name.is_none());
    assert!(matches!(
        var_node.body,
        NodeBody::Variation { base, ref changes } if base == orig_node && changes.is_empty()
    ));
}
