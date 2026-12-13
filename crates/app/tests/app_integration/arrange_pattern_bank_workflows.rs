//! End-to-end integration tests for Bank row-oriented Launchpad CRUD, Node/Lane/Arrange
//! editing & deletion workflows, Follow suspension on Edit-mode sculpting, Live transport controls,
//! Take deck file flows, and File Hub project/import/export semantics.
use super::common::{hermetic_app, snap_view};
use cadence_app::view::{DeckView, OverlayView};
use cadence_app::{EditScope, FileDialogKind, FileHubTab, KeyCode, KeyEvent, KeyModifiers};
use cadence_core::follow::FollowMode;
use cadence_core::material::{NodeBody, PhaseMode, Project};
use cadence_core::music::StepCondition;
use cadence_core::params::ValueMode;

#[test]
fn bank_launchpad_crud_adds_edits_phase_drops_and_immediate_launches() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("bank_crud.json"));

    // Focus Bank Launchpad (`G → w`).
    app.press_keys(["g", "w"]).unwrap();
    let lane0_id = app.document().project().lanes[0].id;
    let initial_launch = app.document().project().lanes[0].launch.len();
    assert!(initial_launch >= 1);

    // `c` opens the Bank Add-Launchable Picker listing `+ New Pattern Slot` + existing Notes nodes.
    app.press_keys(["c"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    let picker = match snap_view(&app).overlay {
        Some(OverlayView::Picker(p)) => p,
        other => panic!("expected Picker overlay on Bank Launchpad `c`, got {other:?}"),
    };
    assert!(
        picker
            .items
            .iter()
            .any(|(name, _, _)| name.contains("New Notes Pattern")),
        "picker must offer an instant New Notes Pattern entry"
    );
    // Select first existing Notes node with Enter -> added to lane 0!
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().lanes[0].launch.len(),
        initial_launch + 1,
        "selecting an existing node in Bank picker appends it to lane.launch"
    );

    // `r` edits the focused Launchable's `phase` and `offset_steps` via modal workflow.
    app.press_keys(["r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    // Toggle Phase from Song -> Restart (`Down<Enter>`), then enter offset `4<Enter>`.
    app.press_keys(["Down", "Enter", "4", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let edited_slot = app.editor().workspace().bank().slot_index();
    let entry = app.document().project().lanes[0].launch[edited_slot];
    assert_eq!(entry.phase, PhaseMode::Restart);
    assert_eq!(entry.offset_steps, 4);

    // BankDeckView exposes `phase` & `offset_steps` on `BankLaunchEntry` for GPU card badges.
    let fv = snap_view(&app);
    let bank_view = fv
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(b) => Some(b),
            _ => None,
        })
        .expect("Bank deck view");
    let rendered_entry = bank_view.lanes[0]
        .launches
        .iter()
        .find(|p| p.node_id == entry.node)
        .expect("added launchable rendered on lane 0");
    assert_eq!(rendered_entry.phase, PhaseMode::Restart);
    assert_eq!(rendered_entry.offset_steps, 4);

    // `Shift+Enter` while playing launches the focused slot immediately (`Boundary::Now`, at current step 0).
    app.press_keys([cadence_app::KeyStep::text(" ")]).unwrap();
    assert!(app.playback().playing());
    app.press_keys(["Shift+Enter"]).unwrap();
    let queued_state = app.playback().live_state();
    assert!(
        queued_state.pending.iter().any(|p| p.at == 0),
        "Shift+Enter must schedule at step 0 (Boundary::Now): {queued_state:?}"
    );
    app.live(cadence_app::LiveOp::Advance { steps: 1 }).unwrap();
    let live_state = app.playback().live_state();
    assert!(
        live_state
            .active
            .iter()
            .any(|o| o.lane == lane0_id && o.entry.node == entry.node),
        "Shift+Enter must land an immediate live override: {live_state:?}"
    );
    app.press_keys(["Home"]).unwrap();

    // `X` drops the focused slot from `lane.launch` while keeping the `Node` definition intact.
    let node_count_before = app.document().project().nodes.len();
    app.press_keys(["X"]).unwrap();
    assert_eq!(
        app.document().project().lanes[0].launch.len(),
        initial_launch
    );
    assert_eq!(
        app.document().project().nodes.len(),
        node_count_before,
        "Bank X drops from lane.launch without deleting the underlying Node"
    );

    // An empty Launchpad adds a playable lane and its rack in one transaction.
    let mut empty = hermetic_app(Project::empty(), dir.path().join("empty_bank.json"));
    empty.press_keys(["g", "w"]).unwrap();
    empty.press_keys(["X"]).unwrap();
    assert_eq!(empty.bindings().mode_name(), "STUDIO");
    empty.press_keys(["c"]).unwrap();
    assert_eq!(empty.bindings().mode_name(), "STUDIO");
    assert_eq!(empty.document().project().lanes.len(), 1);
    assert_eq!(empty.document().project().voice_rack_count(), 1);
    empty.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(empty.document().project().lanes.is_empty());
    assert_eq!(empty.document().project().voice_rack_count(), 0);
}

#[test]
fn node_step_conditions_and_placement_reinherit_and_clear_all_exceptions() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("node_cond_exc.json"));

    // 1. `Q → s → c` / `Q → s → w` on literal Notes steps cycle `StepCondition` forward & backward.
    let motif_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.press_keys(["2"]).unwrap();
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    let step0_before = match &app.document().project().node(motif_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).cloned().unwrap(),
        _ => unreachable!(),
    };
    assert_eq!(step0_before.condition, StepCondition::ALWAYS);

    app.press_keys(["q", "s", "c"]).unwrap();
    let step0_fwd = match &app.document().project().node(motif_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).unwrap().condition,
        _ => unreachable!(),
    };
    assert_eq!(step0_fwd, StepCondition::ALWAYS.cycle(1));

    app.press_keys(["q", "s", "w"]).unwrap();
    let step0_back = match &app.document().project().node(motif_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).unwrap().condition,
        _ => unreachable!(),
    };
    assert_eq!(step0_back, StepCondition::ALWAYS);

    // 2. `0` (ResetDefault) in `EditScope::Placement` re-inherits the focused step cleanly.
    let pl_id = app.document().project().lanes[0].placements[0].id;
    app.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(pl_id),
    })
    .unwrap();
    assert_eq!(
        app.editor().workspace().pattern_scope(),
        EditScope::Placement(pl_id)
    );
    // Create two local exceptions at steps 0 and 1 via always-live note toggle.
    app.pointer_material(cadence_app::pointer::MaterialOp::TogglePatternNote { step: 0, midi: 67 })
        .unwrap();
    app.pointer_material(cadence_app::pointer::MaterialOp::TogglePatternNote { step: 1, midi: 69 })
        .unwrap();
    assert_eq!(
        app.document()
            .project()
            .placement(pl_id)
            .unwrap()
            .1
            .exceptions
            .len(),
        2
    );

    // `0` on step 1 removes only step 1's exception while staying in Placement scope.
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 1 })
        .unwrap();
    app.press_keys(["0"]).unwrap();
    assert_eq!(
        app.editor().workspace().pattern_scope(),
        EditScope::Placement(pl_id)
    );
    let remaining = &app
        .document()
        .project()
        .placement(pl_id)
        .unwrap()
        .1
        .exceptions;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].step, 0);

    // Pressing `0` again on an already-inherited step keeps scope cleanly.
    app.press_keys(["0"]).unwrap();
    assert_eq!(
        app.editor().workspace().pattern_scope(),
        EditScope::Placement(pl_id)
    );

    // 3. `Q → f → x` ("Clear Exceptions") on Score clears all remaining local exceptions (undoable with `Ctrl+z`).
    app.press_keys(["1"]).unwrap();
    app.view(cadence_app::ViewOp::SelectPlacement { placement: pl_id })
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().placement(),
        Some(pl_id)
    );
    app.press_keys(["1", "q", "f", "x"]).unwrap();
    assert!(app
        .document()
        .project()
        .placement(pl_id)
        .unwrap()
        .1
        .exceptions
        .is_empty());
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document()
            .project()
            .placement(pl_id)
            .unwrap()
            .1
            .exceptions
            .len(),
        1
    );
}

#[test]
fn literal_node_metadata_form_rename_commands_freeze_fork_and_inspect() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("node_meta.json"));

    // 1. `r` on literal Notes edits Name & Length while preserving active note steps.
    let motif_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    let first_degree = match &app.document().project().node(motif_id).unwrap().body {
        NodeBody::Notes { events, .. } => events.iter().find(|e| e.step == 0).unwrap().pitch,
        _ => unreachable!(),
    };
    app.view(cadence_app::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.press_keys(["2", "r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    app.press_keys([
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::text("LeadMotif"),
        cadence_app::KeyStep::stroke("Enter"),
        cadence_app::KeyStep::stroke("Ctrl+u"),
        cadence_app::KeyStep::stroke("8"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    let updated = app.document().project().node(motif_id).unwrap();
    assert_eq!(updated.name_str(), Some("LeadMotif"));
    match &updated.body {
        NodeBody::Notes {
            length_steps,
            events,
        } => {
            assert_eq!(*length_steps, 8);
            assert_eq!(
                events.iter().find(|e| e.step == 0).unwrap().pitch,
                first_degree
            );
        }
        other => panic!("expected literal Notes, got {other:?}"),
    }

    // 2. `r` on normalized Values edits Name, Period, and ValueMode (`Hold`/`Ramp`) while preserving points.
    let energy_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Energy"))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: energy_id })
        .unwrap();
    app.press_keys(["2", "r"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "AUTHORING");
    // Keep name (`<Enter>`), set period 32 (`Ctrl+u`, `32<Enter>`), switch ValueMode to Hold (`h`).
    app.press_keys(["Enter", "Ctrl+u", "3", "2", "Enter", "h"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    match &app.document().project().node(energy_id).unwrap().body {
        NodeBody::Values {
            period,
            mode,
            points,
            ..
        } => {
            assert_eq!(*period, 32);
            assert_eq!(*mode, ValueMode::Hold);
            assert!(!points.is_empty());
        }
        other => panic!("expected literal Values, got {other:?}"),
    }

    // 3. Typed rename Actions update node and lane names cleanly.
    let lane0_id = app.document().project().lanes[0].id;
    app.author(cadence_app::MaterialEdit::RenameNode {
        node: motif_id,
        name: Some("RenamedMotif".into()),
    })
    .unwrap();
    assert_eq!(
        app.document().project().node(motif_id).unwrap().name_str(),
        Some("RenamedMotif")
    );
    app.author(cadence_app::ScoreEdit::RenameLane {
        lane: lane0_id,
        name: "LeadRow".into(),
    })
    .unwrap();
    assert_eq!(
        app.document().project().lane(lane0_id).unwrap().name,
        "LeadRow"
    );

    // 4. `d` standalone Fork and `Q → f → g` (or Palette) Inspect overlay from `Pattern`.
    let node_count = app.document().project().nodes.len();
    app.view(cadence_app::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.press_keys(["2", "d"]).unwrap();
    assert_eq!(app.document().project().nodes.len(), node_count + 1);
    app.studio(cadence_app::StudioCommand::OpenPalette).unwrap();
    app.press_keys([cadence_app::KeyStep::text("Inspect Node Dependencies")])
        .unwrap();
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "INSPECT");
    assert!(matches!(
        snap_view(&app).overlay,
        Some(OverlayView::Inspect { .. })
    ));
    app.press_keys(["Esc"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 5. `Q → f → e` freezes a derived node via modal workflow into literal steps.
    let derived_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| !n.body.sources().is_empty())
        .unwrap()
        .id;
    let count_before_freeze = app.document().project().nodes.len();
    app.view(cadence_app::ViewOp::SelectNode { node: derived_id })
        .unwrap();
    app.press_keys(["2", "q", "f", "e"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "WORKFLOW");
    // Accept prefilled Name, Start (`0`), Length (`Ctrl+u`, `16<Enter>`).
    app.press_keys(["Enter", "Enter", "Ctrl+u", "1", "6", "Enter"])
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.document().project().nodes.len(),
        count_before_freeze + 1
    );
    let frozen_id = app.editor().workspace().selection().node().unwrap();
    assert!(
        matches!(
            app.document().project().node(frozen_id).unwrap().body,
            NodeBody::Notes {
                length_steps: 16,
                ..
            }
        ),
        "frozen derived Notes node must become a 16-step literal Notes node"
    );
}

#[test]
fn confirm_delete_for_node_and_lane_cascades_and_undoes_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("confirm_delete.json"));

    // 1. Delete Node with dependencies from Bank Material (`G → w` -> `X` -> `y`), undo restores all.
    let before_proj = app.document().project().clone();
    let motif_id = before_proj
        .nodes
        .iter()
        .find(|n| n.name_str() == Some("Motif"))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.press_keys(["g", "w"]).unwrap();
    let index = app
        .editor()
        .visible_nodes(app.document().project())
        .position(|node| node.id == motif_id)
        .unwrap();
    app.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index,
        open: false,
    })
    .unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    let confirm_msg = match snap_view(&app).overlay {
        Some(OverlayView::Confirm {
            title,
            message,
            buttons,
        }) => {
            assert_eq!(title, "DELETE NODE");
            let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
            assert_eq!(labels, vec!["Delete", "Cancel"]);
            message
        }
        other => panic!("expected Confirm overlay on Material X, got {other:?}"),
    };
    assert!(confirm_msg.contains("Motif"));
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.document().project().node(motif_id).is_none());
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(
        app.document().project().nodes.len(),
        before_proj.nodes.len()
    );
    assert_eq!(
        app.document().project().lanes[0].placements.len(),
        before_proj.lanes[0].placements.len()
    );

    // 2. Delete Lane (`Action::DeleteLane`) removes its placements & launch slots cleanly, undo restores.
    let lane0_id = app.document().project().lanes[0].id;
    let placements_before: usize = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.placements.len())
        .sum();
    app.author(cadence_app::ScoreEdit::DeleteLane { lane: lane0_id })
        .unwrap();
    assert!(app.document().project().lane(lane0_id).is_none());
    let placements_after: usize = app
        .document()
        .project()
        .lanes
        .iter()
        .map(|l| l.placements.len())
        .sum();
    assert!(placements_after < placements_before);
    app.press_keys(["Ctrl+z"]).unwrap();
    assert!(app.document().project().lane(lane0_id).is_some());

    // 3. Delete Lane from Arrange (`1`) when NO section is under cursor (`X` -> `y`).
    app.author(cadence_app::ScoreEdit::SetBars { bars: 24 })
        .unwrap();
    app.press_keys(["1"]).unwrap();
    app.view(cadence_app::Cursor::Score(None, 20 * 16)).unwrap(); // Past both Seed (bars 1-4) and Motion (bars 5-16) sections.
    let lane_count = app.document().project().lanes.len();
    let del_lane_id = app.editor().workspace().selection().lane().unwrap();
    app.press_keys(["X"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "CONFIRM");
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.document().project().lanes.len(), lane_count - 1);
    assert!(app.document().project().lane(del_lane_id).is_none());
    app.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(app.document().project().lanes.len(), lane_count);
}

#[test]
fn score_inline_lane_and_placement_rebind_rename_transpose_and_lane_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("lane_and_placement.json"));

    // 1. Rebind a placement's Node and a lane's Voice Rack directly via Score inline bar pickers!
    let lane0 = app.document().project().lanes[0].id;
    let pl0 = app.document().project().lanes[0].placements[0].id;
    let orig_node = app.document().project().lanes[0].placements[0].node;
    let orig_rack = app.document().project().lane(lane0).unwrap().rack;
    app.view(cadence_app::ViewOp::SelectPlacement { placement: pl0 })
        .unwrap();
    assert_eq!(app.editor().workspace().selection().placement(), Some(pl0));

    app.pointer_score(cadence_app::pointer::ScoreOp::OpenPlacementReplacePicker {
        placement_id: pl0,
    })
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Down", "Enter"]).unwrap();
    assert_ne!(
        app.document().project().placement(pl0).unwrap().1.node,
        orig_node
    );

    app.pointer_score(cadence_app::pointer::ScoreOp::OpenLaneReplaceRack { lane_id: lane0 })
        .unwrap();
    assert_eq!(app.bindings().mode_name(), "PICK");
    app.press_keys(["Down", "Enter"]).unwrap();
    assert_ne!(
        app.document().project().lane(lane0).unwrap().rack,
        orig_rack
    );

    // Nudge lane transpose via Score inline bar op and set dynamics via canonical ParamRef::Lane.
    app.pointer_score(cadence_app::pointer::ScoreOp::NudgeLaneTranspose {
        lane_id: lane0,
        delta: 12,
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .lane(lane0)
            .unwrap()
            .voice
            .transpose,
        Some(12)
    );
    app.author(cadence_app::ParamOp::SetParam {
        address: cadence_core::params::ParamRef::Lane {
            lane: lane0,
            slot: cadence_core::params::VoiceSlotParam::Dynamics,
        },
        value: 0.75,
    })
    .unwrap();
    let dyn_val = app
        .document()
        .project()
        .lane(lane0)
        .unwrap()
        .voice
        .dynamics
        .expect("lane dynamics set");
    assert!((dyn_val - 0.75).abs() < 1e-4);

    // 2. Arrange `r` when no section is under cursor renames focused Lane; `Edit::ReorderLane` reorders lanes cleanly!
    app.author(cadence_app::ScoreEdit::SetBars { bars: 24 })
        .unwrap();
    app.press_keys(["1"]).unwrap();
    let lane0_id = app.document().project().lanes[0].id;
    let lane1_id = app.document().project().lanes[1].id;
    app.view(cadence_app::Cursor::Score(Some(lane0_id), 20 * 16))
        .unwrap();
    app.press_keys([
        cadence_app::KeyStep::text("rSynthLead"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    assert_eq!(
        app.document().project().lane(lane0_id).unwrap().name,
        "SynthLead"
    );

    app.author(cadence_app::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::ReorderLane {
            lane: lane0_id,
            target_index: 1,
        },
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].id, lane1_id);
    assert_eq!(app.document().project().lanes[1].id, lane0_id);

    app.author(cadence_app::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::ReorderLane {
            lane: lane0_id,
            target_index: 0,
        },
    })
    .unwrap();
    assert_eq!(app.document().project().lanes[0].id, lane0_id);
}

#[test]
fn follow_suspends_on_canvas_sculpting_and_live_transport_cue_and_cancel_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = hermetic_app(Project::demo(), dir.path().join("follow_and_live.json"));

    // 1. Follow suspends cleanly on direct pointer velocity and pitch sculpting on Pattern canvas.
    let motif_id = app
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Notes { .. }))
        .unwrap()
        .id;
    app.view(cadence_app::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.press_keys(["2"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    app.live(cadence_app::LiveOp::set_follow(true)).unwrap();
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);
    app.pointer_drag(cadence_app::pointer::DragOp::SetPatternNoteVelocity {
        step: 0,
        voice: 0,
        velocity: 0.9,
    })
    .unwrap();
    assert_eq!(
        app.playback().follow_mode(),
        FollowMode::Suspended,
        "Pointer velocity sculpt on Pattern must suspend Follow"
    );

    app.live(cadence_app::LiveOp::set_follow(true)).unwrap();
    assert_eq!(app.playback().follow_mode(), FollowMode::Active);
    let midi0 = match &app.document().project().node(motif_id).unwrap().body {
        NodeBody::Notes { events, .. } => app
            .document()
            .project()
            .midi_of(events.iter().find(|e| e.step == 0).unwrap().pitch),
        _ => unreachable!(),
    };
    app.pointer_drag(cadence_app::pointer::DragOp::MovePatternNote {
        from: cadence_app::pointer::PatternNoteSource::Hit {
            step: 0,
            midi: midi0,
            voice: 0,
        },
        to_step: 0,
        to_midi: midi0 + 2,
    })
    .unwrap();
    assert_eq!(
        app.playback().follow_mode(),
        FollowMode::Suspended,
        "Pointer note move on Pattern must suspend Follow"
    );
    assert_eq!(app.bindings().mode_name(), "STUDIO");

    // 2. `Backspace` cancels a queued lane launch AND `T → s → x` cancels all pending live changes.
    app.live(cadence_app::LiveOp::Play { playing: true })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 4 }).unwrap();
    let pending_base = app.playback().live_state().pending.len();
    let lane0_id = app.document().project().lanes[0].id;
    let lane1_id = app.document().project().lanes[1].id;
    let entry0 = app.document().project().lanes[0].launch[0];
    let entry1 = app.document().project().lanes[1].launch[0];
    app.live(cadence_app::LiveOp::Launch {
        lane: lane0_id,
        entry: entry0,
        at: None,
    })
    .unwrap();
    assert_eq!(app.playback().live_state().pending.len(), pending_base + 1);
    app.press_keys(["Backspace"]).unwrap();
    assert_eq!(
        app.playback().live_state().pending.len(),
        pending_base,
        "Backspace must cancel queued lane launches"
    );

    // Queue two lane launches, then cancel all at once via `T → s → x`.
    app.live(cadence_app::LiveOp::Launch {
        lane: lane0_id,
        entry: entry0,
        at: None,
    })
    .unwrap();
    app.live(cadence_app::LiveOp::Launch {
        lane: lane1_id,
        entry: entry1,
        at: None,
    })
    .unwrap();
    assert_eq!(app.playback().live_state().pending.len(), pending_base + 2);
    app.press_keys(["t", "s", "x"]).unwrap();
    assert_eq!(
        app.playback().live_state().pending.len(),
        pending_base,
        "T → s → x must cancel all pending live changes"
    );

    // 3. `T → g` opens Cue-to-Bar ValueInput and executes Action::CueBar cleanly.
    app.press_keys(["Home"]).unwrap();
    app.press_keys(["t", "g"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
    app.press_keys(["5", "Enter"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert_eq!(
        app.playback().song_step_heard(),
        64,
        "tg 5<Enter> must cue song position to bar 5 (step 64)"
    );
}

#[test]
fn take_deck_save_load_shortcuts_and_file_hub_new_project_and_export_copy() {
    let dir = tempfile::tempdir().unwrap();
    let takes_dir = dir.path().join("takes");
    let mut app = hermetic_app(Project::demo(), dir.path().join("take_hub.json"));
    app.attach_session(takes_dir, None).unwrap();

    // Record a short take so Save Take has data (`T → r → t` arms take).
    app.press_keys([cadence_app::KeyStep::text("trt ")])
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 140.0 })
        .unwrap();
    app.live(cadence_app::LiveOp::Advance { steps: 16 })
        .unwrap();
    app.press_keys(["t", "r", "t", "Home", "g", "e", "3"])
        .unwrap();
    assert!(app.editor().take_focused());

    // Bare `s` on Take deck must NOT save the take (Ctrl+s is Save Take).
    let saved_dir = dir.path().join("takes");
    let count_takes = || -> usize {
        std::fs::read_dir(&saved_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".take.jsonl"))
            .count()
    };
    let takes_before = count_takes();
    app.press_keys(["s"]).unwrap();
    assert_eq!(
        count_takes(),
        takes_before,
        "bare `s` in Take deck must not trigger SaveTake"
    );

    // `Ctrl+s` saves the take directly into `takes/`.
    app.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        .unwrap();
    assert!(
        app.status().starts_with("Saved take:"),
        "Ctrl+s in Take deck must save the active take: {}",
        app.status()
    );
    assert_eq!(
        count_takes(),
        takes_before + 1,
        "Ctrl+s must write a new .take.jsonl file"
    );

    // `Ctrl+Shift+s` on Take deck opens File Hub Save tab pre-positioned on row 5 (`Save Active Live Take`).
    app.key(KeyEvent::new(
        KeyCode::Char('S'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    ))
    .unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    match snap_view(&app).overlay {
        Some(OverlayView::FileHub(hub)) => {
            assert_eq!(hub.active_tab, FileHubTab::Save);
            assert_eq!(
                hub.cursor, 5,
                "Take Ctrl+Shift+s must focus Save Active Live Take row"
            );
        }
        other => panic!("expected FileHub Save overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();

    // `Ctrl+o` on Take deck opens File Hub Quick Open tab focused on Takes.
    app.press_keys(["Ctrl+o"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "FILES");
    match snap_view(&app).overlay {
        Some(OverlayView::FileHub(hub)) => {
            assert_eq!(hub.active_tab, FileHubTab::Quick);
        }
        other => panic!("expected FileHub Quick overlay on Take `Ctrl+o`, got {other:?}"),
    }

    // `"New Blank Project"` row sits at the top of File Hub Quick Open tab and respects `dirty()` Confirm guard!
    app.press_keys(["Esc", "Ctrl+f"]).unwrap();
    let fh = match snap_view(&app).overlay {
        Some(OverlayView::FileHub(hub)) => hub,
        other => panic!("expected FileHub Quick overlay, got {other:?}"),
    };
    assert_eq!(fh.rows[0].label, "New Blank Project");
    assert_eq!(fh.rows[0].badge, "NEW");
    assert!(app.document().dirty());
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.bindings().mode_name(),
        "CONFIRM",
        "New Blank Project while dirty must trigger Confirm guard"
    );
    app.press_keys(["y"]).unwrap();
    assert_eq!(app.bindings().mode_name(), "STUDIO");
    assert!(app.document().project().nodes.is_empty());

    // File Hub Import tab `F` always emits unified `FileDialogKind::ImportAsset`.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Import),
    ))
    .unwrap();
    let dlg = app
        .key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT))
        .unwrap();
    assert_eq!(
        dlg.file_dialog.unwrap().description(),
        &FileDialogKind::ImportAsset
    );
    app.press_keys(["Esc"]).unwrap();

    // Export Palette entry advertises 16-bit PCM WAV (never 24-bit or 32-bit float WAV output).
    app.press_keys([cadence_app::KeyStep::text("`Export WAV")])
        .unwrap();
    let pal = match snap_view(&app).overlay {
        Some(OverlayView::Palette(p)) => p,
        other => panic!("expected Palette overlay, got {other:?}"),
    };
    let export_item = pal
        .items
        .iter()
        .find(|it| it.label == "Export WAV / Stems")
        .expect("Export WAV / Stems palette item");
    assert!(
        export_item.detail.contains("16-bit PCM"),
        "Export palette detail must advertise 16-bit PCM, got: {}",
        export_item.detail
    );
    assert!(
        !export_item.detail.contains("24-bit") && !export_item.detail.contains("32-bit"),
        "Export palette detail must not claim 24-bit or 32-bit WAV output: {}",
        export_item.detail
    );
}

#[test]
fn dirty_confirm_save_and_continue_supports_named_save_and_untitled_save_as() {
    let dir = tempfile::tempdir().unwrap();
    let named_path = dir.path().join("song.json");
    let mut app = hermetic_app(Project::demo(), named_path.clone());
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 132.0 })
        .unwrap();
    assert!(app.document().dirty());

    // 1. Trigger dirty New from FileHub Quick tab: Cancel restores FileHub underneath.
    app.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    app.press_keys(["Enter"]).unwrap();
    match snap_view(&app).overlay {
        Some(OverlayView::Confirm { title, buttons, .. }) => {
            assert_eq!(title, "UNSAVED MATERIAL");
            let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
            assert_eq!(labels, vec!["Save & New", "Discard & New", "Cancel"]);
            assert!(app
                .commands()
                .hints()
                .iter()
                .any(|(_, label)| label == "save & new"));
        }
        other => panic!("expected 3-button Confirm overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();
    assert!(
        matches!(snap_view(&app).overlay, Some(OverlayView::FileHub(_))),
        "cancelling Confirm opened from FileHub must restore FileHub"
    );

    // 2. Pressing `s` on dirty New saves named file first, then starts a fresh blank (untitled) project.
    app.press_keys(["Enter"]).unwrap();
    app.press_keys(["s"]).unwrap();
    let saved_json = std::fs::read_to_string(&named_path)
        .expect("Save & New must write existing project to disk");
    assert!(
        saved_json.contains("132"),
        "saved project must include updated 132 BPM"
    );
    assert!(snap_view(&app).overlay.is_none());
    assert!(app.document().project().nodes.is_empty());

    // 3. Now we are on an untitled project: dirty it, trigger Quit -> `s` opens FileHub Save tab;
    //    saving auto-completes the pending Quit!
    let untitled_target = dir.path().join("saved_untitled.json");
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 124.0 })
        .unwrap();
    assert!(app.document().dirty());
    let _ = app.studio(cadence_app::StudioCommand::Quit).unwrap();
    match snap_view(&app).overlay {
        Some(OverlayView::Confirm { buttons, .. }) => {
            let labels: Vec<&str> = buttons.iter().map(|b| b.label.as_str()).collect();
            assert_eq!(labels, vec!["Save As…", "Discard & Quit", "Cancel"]);
        }
        other => panic!("expected untitled Save As Confirm, got {other:?}"),
    }
    app.press_keys(["s"]).unwrap();
    assert!(
        matches!(snap_view(&app).overlay, Some(OverlayView::FileHub(_))),
        "Save As… on untitled dirty Confirm must open FileHub Save"
    );
    let request = app.press_key("F").unwrap().file_dialog.unwrap();
    let outcome = app
        .session(request.complete(Some(untitled_target.clone())))
        .unwrap();
    assert!(untitled_target.exists());
    assert!(
        outcome.quit,
        "saving untitled project after Save As… must automatically complete the pending Quit"
    );

    // 4. Esc out of FileHub Save clears pending confirm action so a later Save does not Quit.
    let mut app2 = hermetic_app(Project::demo(), dir.path().join("song2.json"));
    app2.studio(cadence_app::StudioCommand::FileHub(
        cadence_app::FileHubTarget::Tab(FileHubTab::Quick),
    ))
    .unwrap();
    app2.press_keys(["Enter"]).unwrap(); // fresh untitled blank project (not dirty, starts immediately)
    app2.author(cadence_app::ScoreEdit::SetTempo { bpm: 125.0 })
        .unwrap();
    let _ = app2.studio(cadence_app::StudioCommand::Quit).unwrap();
    app2.press_keys(["s"]).unwrap();
    app2.press_keys(["Esc"]).unwrap();
    let later_save = dir.path().join("later_save.json");
    let later_out = app2
        .session(cadence_app::SessionOp::Save { path: later_save })
        .unwrap();
    assert!(
        !later_out.quit,
        "cancelling FileHub Save must clear pending confirm action"
    );
}
