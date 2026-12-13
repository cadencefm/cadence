use super::common::{demo_app, empty_app};
use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::pointer::{HoveredContext, HoveredEntity};
use cadence_app::workflow::SoundChoice;
use cadence_app::StudioCommand;
use cadence_app::{App, ControlTarget, Detail, EditScope, Focus, PlacedSound, RackTab, Workspace};
use cadence_core::{
    material::{
        Edit, Launchable, Node, NodeBody, PhaseMode, Project, TransformOp, ValuePoint, ValueUnit,
        VoiceSlots,
    },
    mixer::{EffectDevice, RackRef, RackRole},
    music::NoteEvent,
    params::{InstrumentParam, ParamRef, ValueMode},
    rack::RackTemplate,
    runtime::TransportIntent,
};

fn note_events(degrees: &[i16]) -> Vec<NoteEvent> {
    degrees
        .iter()
        .enumerate()
        .map(|(step, &d)| NoteEvent::degree(step as u32, d))
        .collect()
}

fn app() -> App {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "One".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 5,
        events: note_events(&[1, 3, 5, 7, 8]),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let one_node = app.document().project().lanes[0].placements[0].node;
    app.author(cadence_app::MaterialEdit::RenameNode {
        node: one_node,
        name: Some("One motif".into()),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "Two".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
        length_steps: 7,
        events: note_events(&[1, 2, 3, 4, 5, 6, 7]),
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let two_node = app.document().project().lanes[1].placements[0].node;
    app.author(cadence_app::MaterialEdit::RenameNode {
        node: two_node,
        name: Some("Two motif".into()),
    })
    .unwrap();
    let one_motif = node_id(&app, "One motif");
    app.view(cadence_app::ViewOp::SelectNode { node: one_motif })
        .unwrap();
    app
}
fn node_id(app: &App, name: &str) -> u64 {
    app.document()
        .project()
        .nodes
        .iter()
        .find(|n| n.name_str() == Some(name))
        .unwrap()
        .id
}
fn rack(app: &App, name: &str) -> u64 {
    app.document()
        .project()
        .racks
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .id
}

#[test]
fn home_stops_globally_and_preserves_entry_cursor_and_score() {
    for token in ["Home", "Ctrl+Home"] {
        let mut a = app();
        let before = a.document().project().clone();
        let revision = a.document().revision();
        a.view(cadence_app::Cursor::Score(None, 64)).unwrap();
        a.view(cadence_app::Cursor::Step(3)).unwrap();
        a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 51,
            next_step: 51 + 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        a.press_keys([cadence_app::KeyStep::text("`title unfinished")])
            .unwrap();
        let out = a.press_key(token).unwrap();
        assert_eq!(
            out.transport,
            vec![
                TransportIntent::Play { playing: false },
                TransportIntent::Seek { step: 0 }
            ]
        );
        assert_eq!(
            a.projection(&Default::default())
                .palette()
                .map(|p| p.query)
                .as_deref(),
            Some("title unfinished")
        );
        assert_eq!(
            (
                a.editor().workspace().material_position().step(),
                a.editor().workspace().arrange().step
            ),
            (3, 64)
        );
        assert_eq!(a.playback().playing_loop(), None);
        assert!(!a.playback().playing());
        assert_eq!(a.document().project(), &before);
        assert_eq!(a.document().revision(), revision);
        let repeated = a
            .key(KeyEvent::new_with_kind(
                KeyCode::Home,
                KeyModifiers::NONE,
                KeyEventKind::Repeat,
            ))
            .unwrap();
        assert!(repeated.transport.is_empty());
    }
}

#[test]
fn end_and_start_navigation_follow_focus_without_seeking_transport() {
    let mut a = app();
    a.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
        absolute_step: 33,
        next_step: 33 + 1,
        playing: true,
        pending: false,
        ..Default::default()
    });
    let before = a.document().project().clone();
    let revision = a.document().revision();
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 4 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 4);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 0);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 4 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 4);
    a.press_keys(["1"]).unwrap();
    let end_step = (a.document().project().bars.get() as u32 - 1) * 16;
    a.view(cadence_app::Cursor::Score(None, end_step)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, end_step);
    a.view(cadence_app::Cursor::Score(None, 0)).unwrap();
    assert_eq!(a.editor().workspace().arrange().step, 0);
    a.press_keys([
        cadence_app::KeyStep::text("/"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let last_node_idx = a.document().project().nodes.len() - 1;
    a.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index: last_node_idx,
        open: false,
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().selection().node(),
        a.document().project().nodes.last().map(|n| n.id)
    );
    a.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index: 0,
        open: false,
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().selection().node(),
        a.document().project().nodes.first().map(|n| n.id)
    );
    a.press_keys(["4"]).unwrap();
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    assert_eq!(a.editor().workspace().selection().rack(), RackRef::Master);
    let first_rack = a.controls().mixer_racks().next().unwrap();
    a.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(first_rack))
        .unwrap();
    assert_eq!(a.editor().workspace().selection().rack(), first_rack);
    let one = rack(&a, "One");
    a.studio(StudioCommand::OpenRack(RackRef::Rack(one)))
        .unwrap();
    let last_ctrl = a.controls().rows().len() - 1;
    a.pointer_control(cadence_app::pointer::ControlOp::SelectControlRow(last_ctrl))
        .unwrap();
    assert_eq!(a.editor().workspace().control_cursor(), last_ctrl);
    a.pointer_control(cadence_app::pointer::ControlOp::SelectControlRow(0))
        .unwrap();
    assert_eq!(a.editor().workspace().control_cursor(), 0);
    assert_eq!(a.playback().transport_step(), 33);
    assert!(a.playback().playing());
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn window_prefix_pins_zooms_closes_and_cycles_decks_without_touching_the_project() {
    let mut a = app();
    let before = a.document().project().clone();
    let revision = a.document().revision();
    let one = rack(&a, "One");
    a.studio(StudioCommand::OpenRack(RackRef::Rack(one)))
        .unwrap();
    let target = a.editor().workspace().detail();
    assert!(matches!(target, Detail::Rack(_)));
    assert_eq!(a.editor().workspace().focus(), Focus::Inspector);
    a.press_keys(["z"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "LAYOUT");
    a.press_keys(["w"]).unwrap();
    assert!(
        a.editor().workspace().deck_pinned(),
        "the rack deck is pinned to its sound"
    );
    a.press_keys(["2"]).unwrap();
    assert_eq!(
        (
            a.editor().workspace().workspace(),
            a.editor().workspace().focus()
        ),
        (Workspace::Pattern, Focus::Canvas)
    );
    assert_eq!(
        a.editor().workspace().detail(),
        target,
        "the pinned deck keeps its sound"
    );
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 1 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 1);
    // Tab visits every deck on screen and comes back.
    let mut seen = Vec::new();
    for _ in 0..4 {
        a.press_keys(["Tab"]).unwrap();
        seen.push(a.editor().workspace().focus());
    }
    for focus in [Focus::Canvas, Focus::Inspector] {
        assert!(seen.contains(&focus), "{focus:?} in {seen:?}");
    }
    let one = rack(&a, "One");
    a.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(one),
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().focus(),
        Focus::Inspector,
        "showing its sound focuses the pin"
    );
    assert!(
        a.layout().is_pinned(a.layout().focus())
            && a.layout().focused().unwrap().target
                == cadence_app::layout::Target::Rack(RackRef::Rack(one))
    );
    a.press_keys(["z", "z"]).unwrap();
    assert!(a.editor().workspace().deck_zoomed() && !a.editor().workspace().workspace_zoomed());
    a.press_keys(["Esc"]).unwrap();
    assert!(!a.editor().workspace().deck_zoomed() && a.editor().deck_active());
    a.press_keys(["z", "x"]).unwrap();
    assert!(!a.editor().workspace().deck_visible());
    assert!(
        !a.editor().deck_active() && !a.editor().deck_focused(),
        "closing the deck detaches inspector focus"
    );
    a.view(cadence_app::ViewOp::set_deck(true)).unwrap();
    assert!(a.editor().deck_active());
    assert_eq!(a.editor().workspace().detail(), target);
    a.press_keys(["z", "Esc"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    a.press_keys([
        cadence_app::KeyStep::text("`title draft"),
        cadence_app::KeyStep::stroke("z"),
    ])
    .unwrap();
    assert_eq!(
        a.projection(&Default::default())
            .palette()
            .map(|p| p.query)
            .as_deref(),
        Some("title draftz")
    );
    assert_ne!(a.bindings().mode_name(), "LAYOUT");
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.document().project(), &before);
    assert_eq!(a.document().revision(), revision);
}

#[test]
fn pinned_sound_controls_and_jam_keep_their_identity_when_canvas_changes() {
    let mut a = app();
    let one = rack(&a, "One");
    let two = rack(&a, "Two");
    let two_lane = a
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "Two")
        .unwrap()
        .id;
    a.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(one),
    })
    .unwrap();
    a.view(cadence_app::ViewOp::pin_deck(true)).unwrap();
    a.view(cadence_app::ViewOp::SelectLane { lane: two_lane })
        .unwrap();
    a.press_keys(["2"]).unwrap();
    assert_eq!(
        a.editor()
            .workspace()
            .selection()
            .voice_rack(a.document().project()),
        Some(two)
    );
    assert_eq!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(one))
    );
    let frame = a.frame_view(&Default::default(), "");
    assert!(frame.decks.iter().any(|deck| matches!(&deck.view, cadence_app::view::DeckView::Rack(rack) if rack.rack_ref == RackRef::Rack(one))));
    assert!(frame.chrome.trail.last().unwrap().contains("Two motif"));
    assert!(a
        .controls()
        .rows()
        .iter()
        .filter_map(|c| match c.target {
            ControlTarget::Param(
                cadence_core::params::ParamRef::Module { rack: id, .. }
                | cadence_core::params::ParamRef::Rack { rack: id, .. }
                | cadence_core::params::ParamRef::Zone { rack: id, .. }
                | cadence_core::params::ParamRef::Cable { rack: id, .. },
            ) => Some(id),
            _ => None,
        })
        .all(|id| id == one));
    a.view(cadence_app::ViewOp::set_deck(true)).unwrap();
    let cutoff_idx = a
        .controls()
        .rows()
        .iter()
        .position(|c| c.label.eq_ignore_ascii_case("Cutoff"))
        .expect("Cutoff control on pinned rack deck");
    a.view(cadence_app::Cursor::Control(cutoff_idx)).unwrap();
    a.press_keys([
        cadence_app::KeyStep::stroke("e"),
        cadence_app::KeyStep::text("2.4khz"),
        cadence_app::KeyStep::stroke("Enter"),
    ])
    .unwrap();
    let patch = a.document().project().voice_patch(one).unwrap();
    let cutoff_param = InstrumentParam::parse_for_rack("cutoff", patch, false).unwrap();
    assert!((patch.read_param_native(cutoff_param).unwrap() - 2400.0).abs() < 0.1);
    assert_eq!(
        a.editor()
            .workspace()
            .selection()
            .voice_rack(a.document().project()),
        Some(two)
    );
    a.press_keys(["Ctrl+j"]).unwrap();
    let out = a
        .key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE))
        .unwrap();
    let [cadence_app::LiveNoteEvent::On(note)] = out.live_notes.as_slice() else {
        panic!("expected a single note attack");
    };
    assert_eq!(note.rack_id, one);
    assert_eq!(
        note.lane_id, None,
        "the other lane must not drive this audition"
    );
    a.window_lost_focus(false);
    a.press_keys(["Ctrl+Shift+J"]).unwrap();
    assert!(a
        .frame_view(&Default::default(), "")
        .chrome
        .trail
        .last()
        .unwrap()
        .contains("One"));
}

#[test]
fn nested_back_restores_complete_canvas_and_control_context() {
    let mut a = app();
    let one = rack(&a, "One");
    let fx_id = a.document().project().max_id() + 1;
    a.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::AddEffect {
            rack: RackRef::Rack(one),
            device: EffectDevice::delay(fx_id),
            index: None,
        },
    })
    .unwrap();
    a.view(cadence_app::Cursor::Score(None, 48)).unwrap();
    a.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Both motifs".into()),
        body: NodeBody::Apply {
            op: TransformOp::Stack,
            bypassed: false,
            main: node_id(&a, "One motif"),
            side: vec![node_id(&a, "Two motif")],
        },
    })
    .unwrap();
    a.press_keys(["/", "m", "o", "t", "i", "f", "Enter", "2"])
        .unwrap();
    a.view(cadence_app::Cursor::Step(3)).unwrap();
    a.view(cadence_app::Cursor::Source(1)).unwrap();
    assert_eq!(a.editor().workspace().material_position().source(), 1);
    a.press_keys(["z", "z"]).unwrap();
    assert!(a.editor().workspace().workspace_zoomed());
    let initial = (
        a.editor().workspace().workspace(),
        a.editor().workspace().focus(),
        a.editor().workspace().pattern_scope(),
        a.editor().workspace().selection().node(),
        a.editor().workspace().selection().lane(),
        a.editor().workspace().selection().placement(),
        a.editor()
            .workspace()
            .selection()
            .voice_rack(a.document().project()),
        a.editor().workspace().selection().rack(),
        a.editor().workspace().material_position().step(),
        a.editor().workspace().arrange().step,
        a.editor().workspace().bank().query().as_str().to_string(),
    );
    a.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(one),
    })
    .unwrap();
    assert!(
        !a.editor().workspace().workspace_zoomed() && !a.editor().workspace().deck_zoomed(),
        "opening from a zoomed deck shows the new deck unzoomed"
    );
    a.press_keys([cadence_app::KeyStep::text("zzzz")]).unwrap();
    assert!(!a.editor().workspace().deck_zoomed());
    a.studio(StudioCommand::SetRackTab(RackTab::Panel)).unwrap();
    a.pointer_lens(
        crate::common::focused_source(&a).sound(cadence_app::pointer::SoundOp::SelectRackModule(1)),
    )
    .unwrap(); // focus VCO 1 module pill
    a.view(cadence_app::ViewOp::pin_deck(true)).unwrap();
    a.press_keys(["z", "z"]).unwrap();
    assert!(a.editor().workspace().deck_zoomed());
    a.view(cadence_app::Cursor::Control(
        a.controls()
            .rows()
            .iter()
            .position(|c| matches!(c.target, ControlTarget::Effect(id) if id == fx_id))
            .unwrap(),
    ))
    .unwrap();
    let control = a.editor().workspace().control_cursor();
    a.press_keys(["Enter"]).unwrap();
    assert_eq!(a.editor().workspace().detail(), Detail::Effect(fx_id));
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(one))
    );
    assert_eq!(a.editor().workspace().control_cursor(), control);
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Panel);
    assert!(a.editor().workspace().deck_pinned() && a.editor().workspace().deck_zoomed());
    a.press_keys(["Esc"]).unwrap();
    assert!(!a.editor().workspace().deck_zoomed());
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(
        (
            a.editor().workspace().workspace(),
            a.editor().workspace().focus(),
            a.editor().workspace().pattern_scope(),
            a.editor().workspace().selection().node(),
            a.editor().workspace().selection().lane(),
            a.editor().workspace().selection().placement(),
            a.editor()
                .workspace()
                .selection()
                .voice_rack(a.document().project()),
            a.editor().workspace().selection().rack(),
            a.editor().workspace().material_position().step(),
            a.editor().workspace().arrange().step,
            a.editor().workspace().bank().query().as_str().to_string()
        ),
        initial
    );
    assert!(a.editor().workspace().workspace_zoomed());
    assert!(
        !a.editor().workspace().deck_pinned(),
        "the pin came after this point in the trail"
    );
    assert_eq!(a.editor().workspace().material_position().source(), 1);
}

#[test]
fn local_source_navigation_keeps_pinned_deck_and_deletion_sanitizes_return_state() {
    use cadence_app::layout::Target;
    let mut a = app();
    let one = rack(&a, "One");
    let placement = a.document().project().lanes[0].placements[0].id;
    a.view(cadence_app::ViewOp::SelectRack {
        rack: RackRef::Rack(one),
    })
    .unwrap();
    a.view(cadence_app::ViewOp::pin_deck(true)).unwrap();
    a.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(placement)
    );
    assert_eq!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(one))
    );
    assert!(a.editor().deck_active());
    a.press_keys(["g", "e", "s"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Definition
    );
    assert_eq!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(one))
    );
    a.author(cadence_app::RackOp::CreateRack {
        name: "Unused".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let unused = rack(&a, "Unused");
    a.view(cadence_app::ViewOp::pin_deck(true)).unwrap();
    let one_motif = node_id(&a, "One motif");
    a.view(cadence_app::ViewOp::SelectNode { node: one_motif })
        .unwrap();
    a.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::RemoveRack { id: unused },
    })
    .unwrap();
    let shows_unused = |a: &App| {
        a.layout()
            .tiles()
            .into_iter()
            .any(|t| t.deck.target == Target::Rack(RackRef::Rack(unused)))
    };
    assert!(!shows_unused(&a), "the deleted sound's deck is gone");
    assert_eq!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(one)),
        "the other pin remains"
    );
    a.press_keys(["Esc"]).unwrap();
    assert!(!shows_unused(&a), "back never returns to a deleted object");
}

#[test]
fn normal_uppercase_u_redoes_the_same_musical_transaction() {
    let mut a = app();
    let before = a.document().project().clone();
    a.press_keys(["x"]).unwrap();
    let edited = a.document().project().clone();
    assert_ne!(before, edited);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &before);
    a.press_keys(["Ctrl+Shift+Z"]).unwrap();
    assert_eq!(a.document().project(), &edited);
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(a.document().project(), &before);
    a.press_keys(["Ctrl+y"]).unwrap();
    assert_eq!(a.document().project(), &edited);
}

#[test]
fn library_browse_search_and_edges_leave_local_scope_when_material_changes() {
    use cadence_core::material::NodeValue;
    for use_search in [false, true] {
        let mut a = app();
        let placement = a.document().project().lanes[0].placements[0].id;
        a.view(cadence_app::ViewOp::OpenLocalScope {
            placement: Some(placement),
        })
        .unwrap();
        a.view(cadence_app::Cursor::Step(37)).unwrap();
        let before = a.document().project().clone();
        let revision = a.document().revision();
        if use_search {
            a.press_keys([cadence_app::KeyStep::text("/Two")]).unwrap();
        } else {
            a.press_keys(["Tab"]).unwrap();
            a.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
                index: 1,
                open: false,
            })
            .unwrap();
        }
        assert_eq!(
            a.editor().workspace().pattern_scope(),
            EditScope::Definition,
            "use_search={use_search}"
        );
        assert_eq!(
            a.editor()
                .workspace()
                .selection()
                .node()
                .and_then(|id| a.document().project().node(id))
                .unwrap()
                .name_str(),
            Some("Two motif")
        );
        assert_eq!(
            a.editor()
                .workspace()
                .material_context(a.document().project())
                .length(),
            7
        );
        let NodeValue::Notes(events) = a
            .editor()
            .workspace()
            .material_context(a.document().project())
            .value_at(1)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            events[0].pitch,
            cadence_core::music::Pitch::degree(2),
            "new header/selection must read the new definition"
        );
        a.press_keys(["Esc"]).unwrap();
        assert_eq!(
            a.editor().workspace().pattern_scope(),
            EditScope::Placement(placement)
        );
        assert_eq!(
            a.editor()
                .workspace()
                .selection()
                .node()
                .and_then(|id| a.document().project().node(id))
                .unwrap()
                .name_str(),
            Some("One motif")
        );
        assert_eq!(a.editor().workspace().material_position().step(), 37);
        assert_eq!(
            a.editor()
                .workspace()
                .material_context(a.document().project())
                .length(),
            a.document().project().bars.get() * 16
        );
        assert_eq!(a.document().project(), &before);
        assert_eq!(a.document().revision(), revision);
    }
    let mut a = app();
    let placement = a.document().project().lanes[1].placements[0].id;
    a.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    a.press_keys(["Tab"]).unwrap();
    a.pointer_performance(cadence_app::pointer::PerformanceOp::SelectBankMaterial {
        index: 0,
        open: false,
    })
    .unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Definition
    );
    assert_eq!(
        a.editor()
            .workspace()
            .selection()
            .node()
            .and_then(|id| a.document().project().node(id))
            .unwrap()
            .name_str(),
        Some("One motif")
    );
    a.view(cadence_app::ViewOp::OpenLocalScope {
        placement: Some(placement),
    })
    .unwrap();
    a.press_keys([cadence_app::KeyStep::text("/no matches anywhere")])
        .unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Definition
    );
    assert!(a.editor().workspace().selection().node().is_none());
    assert!(a
        .editor()
        .workspace()
        .material_context(a.document().project())
        .value_at(0)
        .is_err());
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(
        a.editor().workspace().pattern_scope(),
        EditScope::Placement(placement)
    );
}

#[test]
fn derived_source_navigation_uses_hl_chips_braces_bars_and_wb_evaluated_events() {
    let mut a = app();
    let one_motif = node_id(&a, "One motif");
    a.author(cadence_app::MaterialEdit::CreateNode {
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
                    step: 8,
                    value: 2.0,
                },
                ValuePoint {
                    step: 20,
                    value: -1.0,
                },
            ],
        },
    })
    .unwrap();
    let harmony = a.editor().workspace().selection().node().unwrap();
    a.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Moving".into()),
        body: NodeBody::Apply {
            op: TransformOp::Follow,
            bypassed: false,
            main: one_motif,
            side: vec![harmony],
        },
    })
    .unwrap();
    let moving = a.editor().workspace().selection().node().unwrap();
    let revision = a.document().revision();
    assert_eq!(a.editor().workspace().material_position().source(), 0);
    // Clicking a source chip (or hovering + Enter) opens the selected source with back-trail return.
    a.observe_pointer(cadence_app::pointer::PointerObservation::Contact(
        HoveredContext {
            cursor_pos: [120.0, 24.0],
            tile: None,
            deck: Some(cadence_app::layout::DeckKind::Pattern),
            entity: Some(HoveredEntity::PatternSource { node_id: harmony }),
            param: None,
            radial_target: None,
        },
    ));
    a.pointer_material(cadence_app::pointer::MaterialOp::OpenSourceNode { node_id: harmony })
        .unwrap();
    a.observe_pointer(cadence_app::pointer::PointerObservation::Leave);
    assert_eq!(a.editor().workspace().selection().node(), Some(harmony));
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.editor().workspace().selection().node(), Some(moving));
    // Direct step selection via pointer updates cursor without mutating project revision.
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 16 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 16);
    a.pointer_material(cadence_app::pointer::MaterialOp::SelectPatternStep { step: 0 })
        .unwrap();
    assert_eq!(a.editor().workspace().material_position().step(), 0);
    assert_eq!(a.document().revision(), revision);
    // Tab cycles directly out to the next deck instead of trapping inside a hidden source bar.
    a.press_keys(["Tab"]).unwrap();
    assert_ne!(
        a.editor().workspace().focused_deck_kind(),
        Some(cadence_app::layout::DeckKind::Pattern)
    );
}

#[test]
fn a_pinned_pattern_keeps_its_target_while_its_source_opens_below_with_a_trail() {
    use cadence_app::layout::{DeckKind, Target};
    let mut a = demo_app();
    let moving = node_id(&a, "Moving lead");
    assert_eq!(a.layout().tile_count(), 2);
    a.view(cadence_app::ViewOp::SelectNode { node: moving })
        .unwrap();
    a.press_keys(["z", "w"]).unwrap();
    assert!(a.layout().tiles().into_iter().any(|t| t.pinned
        && t.deck.kind == DeckKind::Pattern
        && t.deck.target == Target::Node(moving)));
    a.press_keys(["g", "e", "s"]).unwrap();
    let source = a.layout().focused().unwrap().target;
    assert_eq!(
        source,
        Target::Node(node_id(&a, "Motif")),
        "gs opens the first source"
    );
    assert!(
        a.layout()
            .tiles()
            .into_iter()
            .any(|t| t.pinned && t.deck.target == Target::Node(moving)),
        "the pinned tile keeps its node"
    );
    assert!(a
        .frame_view(&Default::default(), "")
        .chrome
        .trail
        .last()
        .unwrap()
        .contains("Motif"));
    a.press_keys(["Esc"]).unwrap();
    assert!(a.layout().focused().is_none_or(|d| d.target != source));
    assert_eq!(a.document().revision(), 0);
}

#[test]
fn a_placement_lens_replaces_forks_reshapes_and_deletes_only_that_placement() {
    let mut a = demo_app();
    a.press_keys(["1"]).unwrap();
    // Bass lane: one placement from bar 5 (step 64).
    let bass_lane = a.document().project().lanes[1].id;
    a.view(cadence_app::Cursor::Score(Some(bass_lane), 64))
        .unwrap();
    a.press_keys(["Enter"]).unwrap();
    let id = a
        .editor()
        .workspace()
        .selection()
        .placement()
        .expect("Enter selects the placement and focuses its Material Rack");
    assert!(a.editor().workspace().pattern_canvas_focused());
    let node_of = |a: &App| a.document().project().placement(id).unwrap().1.node;
    let original = node_of(&a);
    let others: Vec<_> = a
        .document()
        .project()
        .lanes
        .iter()
        .flat_map(|l| &l.placements)
        .filter(|p| p.id != id)
        .cloned()
        .collect();

    // Open the placement replace picker from Score's inline contextual bar op.
    a.pointer_score(cadence_app::pointer::ScoreOp::OpenPlacementReplacePicker { placement_id: id })
        .unwrap();
    assert_eq!(a.bindings().mode_name(), "PICK");
    let view = a.projection(&Default::default()).picker().unwrap();
    assert!(
        view.items.iter().any(|(_, _, current)| *current),
        "the current node is marked"
    );
    assert!(
        view.items.first().is_some_and(|(_, _, current)| *current),
        "the current node is listed first, ahead of its relatives"
    );
    let (motif, motif_name) = {
        let first = &a.document().project().nodes[0];
        (first.id, first.display_name())
    };
    a.press_keys([
        cadence_app::KeyStep::text(format!("/{motif_name}")),
        "Enter".into(),
        "Enter".into(),
    ])
    .unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    assert_eq!(node_of(&a), motif);
    let after: Vec<_> = a
        .document()
        .project()
        .lanes
        .iter()
        .flat_map(|l| &l.placements)
        .filter(|p| p.id != id)
        .cloned()
        .collect();
    assert_eq!(after, others, "other placements are untouched");
    a.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(node_of(&a), original);

    // Forking the placement on Score produces a unique fork node without touching siblings.
    a.press_keys(["1"]).unwrap();
    a.view(cadence_app::Cursor::Score(Some(bass_lane), 64))
        .unwrap();
    a.press_keys(["q", "f", "f"]).unwrap();
    let forked = node_of(&a);
    assert_ne!(forked, original);
    assert!(a
        .document()
        .project()
        .node(forked)
        .unwrap()
        .name_str()
        .unwrap()
        .ends_with("fork"));
    a.press_keys(["Ctrl+z"]).unwrap();

    let (start, length) = {
        let p = a.document().project().placement(id).unwrap().1;
        (p.start_step, p.length_steps)
    };
    // Reshape Placement Start and Length directly via pointer drag ops (-16 steps), then delete & undo.
    a.pointer_drag(cadence_app::pointer::DragOp::MoveArrangePlacement {
        placement_id: id,
        lane_id: bass_lane,
        new_start_step: (start - 16) as u32,
    })
    .unwrap();
    a.pointer_drag(cadence_app::pointer::DragOp::ResizeArrangePlacement {
        lane_id: bass_lane,
        placement_id: id,
        new_length_steps: length - 16,
    })
    .unwrap();
    let p = a.document().project().placement(id).unwrap().1;
    assert_eq!((p.start_step, p.length_steps), (start - 16, length - 16));
    a.author(cadence_app::ScoreEdit::DeletePlacement { placement: id })
        .unwrap();
    assert!(a.document().project().placement(id).is_none());
    a.press_keys(["Ctrl+z", "Ctrl+z", "Ctrl+z"]).unwrap();
    let p = a.document().project().placement(id).unwrap().1;
    assert_eq!((p.start_step, p.length_steps), (start, length));
}

#[test]
fn instrument_controls_use_hl_wb_edit_and_even_fine_steps() {
    use cadence_core::rack::ModuleParam;

    let mut a = demo_app();
    a.press_keys(["3"]).unwrap();
    assert!(a.editor().deck_focused());
    assert!(matches!(
        a.editor().workspace().detail(),
        Detail::Rack(RackRef::Rack(_))
    ));
    let Detail::Rack(RackRef::Rack(rack_id)) = a.editor().workspace().detail() else {
        unreachable!()
    };

    // Switch Rack tabs with `V` Lens Pie (`v` -> `e` Patchbay -> `r` Zones -> `w` Panel).
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Panel);
    a.press_keys(["v", "e"]).unwrap();
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    a.press_keys(["v", "r"]).unwrap();
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Zones);
    a.press_keys(["v", "e"]).unwrap();
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    a.press_keys(["v", "w"]).unwrap();
    assert_eq!(a.editor().workspace().rack_ui().tab, RackTab::Panel);

    // Select Sub module pill (slot 3) directly on Rack Panel.
    a.pointer_lens(
        crate::common::focused_source(&a).sound(cadence_app::pointer::SoundOp::SelectRackModule(3)),
    )
    .unwrap();
    let sub_level_idx = a
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(cadence_core::params::ParamRef::Module {
                    module: 3,
                    param: ModuleParam::Level,
                    ..
                })
            )
        })
        .expect("Sub module Level control visible");
    a.view(cadence_app::Cursor::Control(sub_level_idx)).unwrap();

    // Set Sub Level to 0% and verify modeless nudges step 1% (delta=1) and 5% (delta=5) in STUDIO mode.
    let sub_param = InstrumentParam::Module {
        zone: 1,
        module: 3,
        param: ModuleParam::Level,
    };
    a.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::from_voice(rack_id, sub_param),
        value: 0.0,
    })
    .unwrap();
    let read_sub = |app: &App| {
        app.document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .read_param_native(sub_param)
            .unwrap()
    };
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: sub_level_idx,
        delta: 1,
    })
    .unwrap();
    assert!((read_sub(&a) - 0.01).abs() < 1e-5, "got {}", read_sub(&a));
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: sub_level_idx,
        delta: 1,
    })
    .unwrap();
    assert!((read_sub(&a) - 0.02).abs() < 1e-5, "got {}", read_sub(&a));
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: sub_level_idx,
        delta: -1,
    })
    .unwrap();
    assert!(a.editor().deck_focused());
    assert!((read_sub(&a) - 0.01).abs() < 1e-5, "got {}", read_sub(&a));
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: sub_level_idx,
        delta: 5,
    })
    .unwrap();
    assert!((read_sub(&a) - 0.06).abs() < 1e-5, "got {}", read_sub(&a));
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: sub_level_idx,
        delta: -5,
    })
    .unwrap();
    assert!((read_sub(&a) - 0.01).abs() < 1e-5, "got {}", read_sub(&a));

    // Select VCO A (pill 1) and verify cents snapping from -1.5 ct via modeless nudges.
    a.pointer_lens(
        crate::common::focused_source(&a).sound(cadence_app::pointer::SoundOp::SelectRackModule(1)),
    )
    .unwrap();
    let fine_idx = a
        .controls()
        .rows()
        .iter()
        .position(|c| {
            matches!(
                c.target,
                ControlTarget::Param(cadence_core::params::ParamRef::Module {
                    module: 1,
                    param: ModuleParam::Fine,
                    ..
                })
            )
        })
        .expect("VCO A Fine control visible");
    a.view(cadence_app::Cursor::Control(fine_idx)).unwrap();
    let fine_param = InstrumentParam::Module {
        zone: 1,
        module: 1,
        param: ModuleParam::Fine,
    };
    a.author(cadence_app::ParamOp::SetParam {
        address: ParamRef::from_voice(rack_id, fine_param),
        value: -1.5,
    })
    .unwrap();
    let read_fine = |app: &App| {
        app.document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .read_param_native(fine_param)
            .unwrap()
    };
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: fine_idx,
        delta: 1,
    })
    .unwrap();
    assert!((read_fine(&a) - (-1.0)).abs() < 1e-5);
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: fine_idx,
        delta: 1,
    })
    .unwrap();
    assert!((read_fine(&a) - 0.0).abs() < 1e-5);
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: fine_idx,
        delta: 1,
    })
    .unwrap();
    assert!((read_fine(&a) - 1.0).abs() < 1e-5);
    a.pointer_drag(cadence_app::pointer::DragOp::NudgeControlRow {
        row: fine_idx,
        delta: 10,
    })
    .unwrap();
    assert!((read_fine(&a) - 11.0).abs() < 1e-5);

    // `=` / `E` opens unified ValueInput exact entry directly from STUDIO, and Esc returns directly to STUDIO.
    a.press_keys(["="]).unwrap();
    assert_eq!(a.bindings().mode_name(), "VALUE ENTRY");
    let vi = a
        .projection(&Default::default())
        .value_entry()
        .expect("ValueInput view");
    assert!(vi.title.to_ascii_lowercase().contains("fine"));
    assert_eq!(vi.input, "");
    a.press_keys(["Esc"]).unwrap();
    assert_eq!(a.bindings().mode_name(), "STUDIO");
    assert!(a.editor().deck_focused());
}

#[test]
fn take_deck_bank_launchpad_from_here_and_layout_presets_work_end_to_end() {
    use cadence_app::layout::DeckKind;

    let mut a = demo_app();

    // 1. Dual-live Bank (`G -> W`): Launch & Material are simultaneously live!
    let lead_lane = a
        .document()
        .project()
        .lanes
        .iter()
        .find(|l| l.name == "Lead")
        .unwrap()
        .id;
    let motif = node_id(&a, "Motif");
    a.author(cadence_app::ScoreEdit::AddLaunchable {
        lane: lead_lane,
        entry: Launchable::new(motif),
    })
    .unwrap();
    a.press_keys(["g", "w"]).unwrap();
    a.view(cadence_app::Cursor::BankSlot { lane: 0, slot: 0 })
        .unwrap();
    a.press_keys(["Enter"]).unwrap();
    assert!(
        a.playback().performance().overriding(),
        "Enter in Bank launchpad launches the selected slot"
    );
    a.press_keys(["x"]).unwrap();
    assert!(
        !a.playback().performance().overriding(),
        "x in Bank launchpad releases the lane's override"
    );

    // 2. Layout presets (`Z -> D -> 1..4`) switch BSP tiled layouts cleanly.
    a.press_keys(["z", "d", "1"]).unwrap();
    assert!(a.editor().workspace().deck_visible_kind(DeckKind::Arrange));
    assert!(a.editor().workspace().deck_visible_kind(DeckKind::Pattern));
    a.press_keys(["z", "d", "3"]).unwrap();
    assert!(a.editor().workspace().deck_visible_kind(DeckKind::Mixer));
    a.press_keys(["z", "d", "4"]).unwrap();
    assert!(a.editor().workspace().deck_visible_kind(DeckKind::Graph));
    a.press_keys(["z", "d", "2"]).unwrap();
    assert!(a.editor().workspace().deck_visible_kind(DeckKind::Rack));

    // 3. `from_here` forks edited node & splits straddling placements from cursor bar in 1 undo!
    let mut b = demo_app();
    let baseline = b.document().project().clone();
    let harmony_id = b
        .document()
        .project()
        .nodes
        .iter()
        .find(|n| matches!(n.body, NodeBody::Values { .. }))
        .unwrap()
        .id;
    // Place cursor at bar 9 (inside Motion bars 5..16, steps 64..256).
    b.view(cadence_app::Cursor::Score(None, 8 * 16)).unwrap();
    b.view(cadence_app::ViewOp::SelectNode { node: harmony_id })
        .unwrap();
    b.live(cadence_app::LiveOp::ArmFromHere).unwrap();
    assert!(b.playback().is_from_here_armed());
    b.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::SetValue {
            node: harmony_id,
            step: 0,
            value: Some(4.0),
        },
    })
    .unwrap();
    assert!(
        !b.playback().is_from_here_armed(),
        "from_here disarms automatically after edit"
    );
    assert!(
        b.document().project().nodes.len() > baseline.nodes.len(),
        "from_here forked Harmony and its dependent derived nodes"
    );
    // Original Harmony stays completely untouched!
    assert_eq!(
        b.document().project().node(harmony_id),
        baseline.node(harmony_id)
    );
    // One single undo restores everything cleanly!
    b.press_keys(["Ctrl+z"]).unwrap();
    assert_eq!(b.document().project(), &baseline);

    // 4. Take deck (`G -> E -> 3`): arm take, launch slot 1 on lane 0, click/extend bar range, keep range with Enter!
    let mut c = demo_app();
    c.live(cadence_app::LiveOp::set_take_armed(true)).unwrap();
    c.live(cadence_app::LiveOp::Play { playing: true }).unwrap();
    c.live(cadence_app::LiveOp::Advance { steps: 16 }).unwrap();
    c.pointer_performance(cadence_app::pointer::PerformanceOp::LaunchBankSlot {
        lane_idx: 0,
        slot_idx: 1,
    })
    .unwrap();
    c.live(cadence_app::LiveOp::Advance { steps: 48 }).unwrap();
    c.press_keys(["g", "e", "3"]).unwrap();
    assert!(c.editor().take_focused());
    c.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 1,
        modifiers: cadence_app::KeyModifiers::NONE,
    })
    .unwrap();
    c.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 1,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    c.pointer_performance(cadence_app::pointer::PerformanceOp::SelectTakeBar {
        bar_index: 2,
        modifiers: cadence_app::KeyModifiers::SHIFT,
    })
    .unwrap();
    assert_eq!(c.playback().takes().mark_range(), Some((1, 2)));
    let rev_before = c.document().revision();
    c.press_keys(["Enter"]).unwrap();
    assert!(
        c.document().revision() > rev_before,
        "Enter in Take deck keeps marked range"
    );
}

#[test]
fn rack_tab_hints_and_replace_node_picker_filtering() {
    use cadence_app::view::OverlayView;
    use cadence_core::runtime::AudioSnapshot;

    let mut app = demo_app();

    // 1. Replace node picker (`r` on a Placement) filters strictly to NodeType::Notes.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("NonNotesVal".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.1,
                },
                ValuePoint {
                    step: 8,
                    value: 0.9,
                },
            ],
        },
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("NonNotesRhy".into()),
        body: NodeBody::Rhythm {
            steps: vec![true, false, false, false],
        },
    })
    .unwrap();
    let pl_id = app.document().project().lanes[0].placements[0].id;
    app.pointer_score(cadence_app::pointer::ScoreOp::OpenPlacementReplacePicker {
        placement_id: pl_id,
    })
    .unwrap();
    let fv_pick = app.frame_view(&AudioSnapshot::default(), "silent");
    match fv_pick.overlay {
        Some(OverlayView::Picker(p)) => {
            assert!(
                !p.items
                    .iter()
                    .any(|i| i.0 == "NonNotesVal" || i.0 == "NonNotesRhy"),
                "Replace node picker must filter strictly to NodeType::Notes, got {:?}",
                p.items.iter().map(|i| &i.0).collect::<Vec<_>>()
            );
        }
        other => panic!("expected Picker overlay, got {other:?}"),
    }
    app.press_keys(["Esc"]).unwrap();

    // 2. Tab-aware Detail::Rack hints across Panel, Patchbay, and Zones.
    app.author(cadence_app::RackOp::CreateRack {
        name: "HintSynth".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Panel);
    let panel_hints = app.commands().hints();
    assert!(panel_hints
        .iter()
        .any(|(k, v)| *k == "Drag" && *v == "knobs / 2D plot"));
    assert!(panel_hints
        .iter()
        .any(|(k, v)| *k == "V / Q" && *v == "tab / bind pie"));

    app.press_keys(["v", "e"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Patchbay);
    let pb_hints = app.commands().hints();
    assert!(pb_hints
        .iter()
        .any(|(k, v)| *k == "Drag port" && *v == "patch cable"));
    assert!(pb_hints
        .iter()
        .any(|(k, v)| *k == "Drag knob" && *v == "cable amount"));

    app.press_keys(["v", "r"]).unwrap();
    assert_eq!(app.editor().workspace().rack_ui().tab, RackTab::Zones);
    let zone_hints = app.commands().hints();
    assert!(zone_hints
        .iter()
        .any(|(k, v)| *k == "Drag" && *v == "knobs / 2D zones"));
    assert!(zone_hints
        .iter()
        .any(|(k, v)| *k == "C / D / X" && *v == "add / dup / del zone"));
}

#[test]
fn bank_32_slot_scroll_window_tracks_cursor_and_centers_unselected_lane_override() {
    use cadence_app::view::DeckView;
    use cadence_core::material::Boundary;
    use cadence_core::runtime::AudioSnapshot;

    let mut proj = Project::demo();
    let lane0_id = proj.lanes[0].id;
    let next_start = proj.max_id() + 10;
    proj.lanes[0].launch.clear();
    for i in 0..22u64 {
        let nid = next_start + i;
        proj.nodes.push(Node::named(
            nid,
            format!("Slot {:02}", i + 1),
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        proj.lanes[0].launch.push(Launchable::new(nid));
    }
    proj.validate().unwrap();

    let mut app = App::new_in_memory(proj, "bank_scroll.json".into()).unwrap();
    app.press_keys(["g", "w"]).unwrap();
    let snap = AudioSnapshot::default();
    let bank_lane0 = |app: &App| {
        let fv = app.frame_view(&snap, "ok");
        fv.decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Bank(b) => b.lanes.into_iter().find(|l| l.lane_id == lane0_id),
                _ => None,
            })
            .expect("Bank deck with lane 0")
    };

    // Selected lane cursor tracking across 22 slots (9 visible rows).
    let lg0 = bank_lane0(&app);
    assert_eq!(lg0.total_launches, 22);
    assert_eq!(lg0.launch_window_start, 0);
    assert_eq!(lg0.launches.len(), 9);
    assert_eq!(lg0.launches[0].slot_num, 1);

    app.view(cadence_app::Cursor::BankSlot { lane: 0, slot: 14 })
        .unwrap();
    let lg14 = bank_lane0(&app);
    assert_eq!(lg14.total_launches, 22);
    assert_eq!(lg14.launches.len(), 9);
    assert!(lg14.launch_window_start > 0);
    assert!(
        lg14.launches.iter().any(|p| p.slot_num == 15),
        "slot 15 must be visible in centered window (start={})",
        lg14.launch_window_start
    );

    app.view(cadence_app::Cursor::BankSlot { lane: 0, slot: 21 })
        .unwrap();
    let lg21 = bank_lane0(&app);
    assert_eq!(lg21.launch_window_start, 13);
    assert_eq!(lg21.launches.len(), 9);
    assert_eq!(lg21.launches.last().unwrap().slot_num, 22);

    // Unselected lane with >9 launch slots centers its window on the active override slot.
    let lane1_id = app.document().project().lanes[1].id;
    let mut extra_nodes = Vec::new();
    for i in 0..12 {
        let nname = format!("ExtraBank{i}");
        app.author(cadence_app::MaterialEdit::CreateNode {
            name: Some(nname.clone()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)],
            },
        })
        .unwrap();
        let nid = node_id(&app, &nname);
        extra_nodes.push(nid);
    }
    let mut lane1 = app.document().project().lane(lane1_id).unwrap().clone();
    for &nid in &extra_nodes {
        lane1.launch.push(Launchable {
            node: nid,
            phase: PhaseMode::Song,
            offset_steps: 0,
        });
    }
    let target_node = *extra_nodes.last().unwrap();
    let target_slot_idx = lane1.launch.len() - 1;
    assert!(target_slot_idx >= 12);
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutLane { lane: lane1 },
    })
    .unwrap();

    app.live(cadence_app::LiveOp::Launch {
        lane: lane1_id,
        entry: Launchable {
            node: target_node,
            phase: PhaseMode::Song,
            offset_steps: 0,
        },
        at: Some(Boundary::Now),
    })
    .unwrap();
    app.press_keys(["g", "w"]).unwrap();
    app.view(cadence_app::Cursor::BankSlot { lane: 0, slot: 0 })
        .unwrap(); // Keep lane 1 unselected.
    let fv_bank = app.frame_view(&snap, "ok");
    let bank = fv_bank
        .decks
        .iter()
        .find_map(|d| match &d.view {
            DeckView::Bank(b) => Some(b),
            _ => None,
        })
        .expect("BankDeckView");
    let lane1_view = &bank.lanes[1];
    assert!(
        lane1_view.launch_window_start > 0,
        "Unselected lane >9 slots window must scroll to center active override, got start=0"
    );
    assert!(
        lane1_view.launches.iter().any(|p| p.node_id == target_node),
        "Active override slot {target_slot_idx} must be visible in unselected lane's window"
    );
}
