use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::{
    authoring::{DraftField, DraftInput},
    workflow::{
        LaneChoice, NodeChoice, RackChoice, SoundChoice, WorkflowContext, WorkflowDraft,
        WorkflowKind, WorkflowOutcome, WorkflowPlan,
    },
};
use cadence_core::material::{Lane, PhaseMode, Project};
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::presets::PresetCatalog;

fn repo_presets() -> PresetCatalog {
    cadence_formats::presets::discover_from_roots(&[crate::common::repo_root().join("presets")])
}
fn key(d: &mut WorkflowDraft, p: &Project, code: KeyCode) -> WorkflowOutcome {
    d.handle_key(p, KeyEvent::new(code, KeyModifiers::NONE))
}
fn text(d: &mut WorkflowDraft, p: &Project, value: &str) -> WorkflowOutcome {
    let mut out = WorkflowOutcome::Continue;
    for c in value.chars() {
        out = key(
            d,
            p,
            if c == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(c)
            },
        );
    }
    out
}
fn accept(d: &mut WorkflowDraft, p: &Project) -> WorkflowOutcome {
    key(d, p, KeyCode::Enter)
}
fn finish(d: &mut WorkflowDraft, p: &Project) -> WorkflowPlan {
    for _ in 0..32 {
        match accept(d, p) {
            WorkflowOutcome::Submit(plan) => return *plan,
            WorkflowOutcome::Continue => assert!(d.view(p).error.is_none(), "{:?}", d.view(p)),
            other => panic!("unexpected {other:?}"),
        }
    }
    panic!("workflow did not finish")
}
fn submitted(out: WorkflowOutcome) -> WorkflowPlan {
    let WorkflowOutcome::Submit(plan) = out else {
        panic!("not submitted: {out:?}")
    };
    *plan
}

#[test]
fn rack_uses_registry_presets_and_stages_output_bus_without_mutation() {
    let p = Project::empty();
    let before = p.clone();
    let presets = repo_presets();
    let mut d = WorkflowDraft::new(WorkflowKind::Rack, &p, WorkflowContext::default(), &presets);
    text(&mut d, &p, "Lead\ns");
    assert_eq!(d.view(&p).field, DraftField::Preset);
    assert_eq!(
        key(&mut d, &p, KeyCode::Char('A')),
        WorkflowOutcome::AuditionPreset(None)
    );
    text(&mut d, &p, "/pulse\n");
    assert!(!d.view(&p).searching);
    assert_eq!(d.view(&p).field, DraftField::Preset);
    accept(&mut d, &p);
    assert_eq!(d.view(&p).field, DraftField::RackOutput);
    let WorkflowPlan::Rack(r) = submitted(accept(&mut d, &p)) else {
        panic!()
    };
    assert_eq!(r.name, "Lead");
    assert_eq!(r.sound, SoundChoice::Preset("pulse-lead".into()));
    assert_eq!(r.output, RackRef::Master);
    assert_eq!(p, before);
    assert!(p.racks.is_empty());
}

#[test]
fn tab_keeps_the_filtered_preset_ready_to_audition_before_accepting() {
    let p = Project::empty();
    let presets = repo_presets();
    let mut d = WorkflowDraft::new(WorkflowKind::Rack, &p, WorkflowContext::default(), &presets);
    text(&mut d, &p, "Lead\ns/pulse");
    assert!(d.view(&p).searching);
    assert_eq!(d.view(&p).query, "pulse");
    let candidates = d.view(&p).candidates;
    key(&mut d, &p, KeyCode::Tab);
    assert!(!d.view(&p).searching);
    assert_eq!(d.view(&p).candidates, candidates);
    assert_eq!(
        key(&mut d, &p, KeyCode::Char('A')),
        WorkflowOutcome::AuditionPreset(Some("pulse-lead".into()))
    );
    assert_eq!(d.view(&p).field, DraftField::Preset);
    assert!(p.racks.is_empty());
    let plan = finish(&mut d, &p);
    let WorkflowPlan::Rack(rack) = plan else {
        panic!()
    };
    assert_eq!(rack.sound, SoundChoice::Preset("pulse-lead".into()));
    assert_eq!(rack.name, "Lead");
}

#[test]
fn sample_handoff_keeps_exact_path_and_does_not_publish_or_decode_it() {
    let p = Project::empty();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(WorkflowKind::Rack, &p, WorkflowContext::default(), &presets);
    text(&mut d, &p, "Kit\nm");
    assert_eq!(d.view(&p).field, DraftField::Sample);
    assert_eq!(
        key(&mut d, &p, KeyCode::Char('b')),
        WorkflowOutcome::ChooseSample
    );
    assert!(d.sample_target_label(&p).contains("Kit"));
    assert_eq!(
        d.set_sample(&p, "/virtual/library/tone.wav".into(), "tone".into()),
        WorkflowOutcome::Continue
    );
    assert_eq!(d.view(&p).field, DraftField::RackOutput);
    let plan = finish(&mut d, &p);
    let WorkflowPlan::Rack(r) = &plan else {
        panic!()
    };
    assert_eq!(r.name, "Kit");
    assert_eq!(
        r.sound,
        SoundChoice::Sampler {
            path: Some("/virtual/library/tone.wav".into()),
            label: Some("tone".into()),
        }
    );
    plan.validate(&p).unwrap();
    assert!(p.racks.is_empty());
    let mut pref = WorkflowDraft::rack_with_sample(
        &p,
        WorkflowContext::default(),
        "/virtual/other.wav".into(),
        "Other".into(),
        &presets,
    );
    assert_eq!(pref.view(&p).field, DraftField::Name);
    assert_eq!(pref.view(&p).text, "Other");
    assert!(matches!(finish(&mut pref, &p), WorkflowPlan::Rack(_)));
}

#[test]
fn lane_and_place_pickers_reuse_derived_notes_and_existing_rack_by_stable_id() {
    let p = Project::demo();
    let before = p.clone();
    let presets = PresetCatalog::empty();

    // 1. `WorkflowKind::Lane` reuses an existing Voice Rack by ID with voice controls.
    let mut lane_draft = WorkflowDraft::new(
        WorkflowKind::Lane,
        &p,
        WorkflowContext {
            node: Some(4),
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    text(&mut lane_draft, &p, "NewLane\n");
    assert_eq!(lane_draft.view(&p).field, DraftField::Rack);
    assert_eq!(lane_draft.view(&p).input, DraftInput::Reference);
    accept(&mut lane_draft, &p);
    assert_eq!(lane_draft.view(&p).field, DraftField::VoiceTranspose);
    accept(&mut lane_draft, &p);
    assert_eq!(lane_draft.view(&p).field, DraftField::VoiceDynamics);
    let lane_plan = submitted(accept(&mut lane_draft, &p));
    let WorkflowPlan::Lane(lane_spec) = &lane_plan else {
        panic!("expected Lane plan, got {lane_plan:?}");
    };
    assert_eq!(lane_spec.name, "NewLane");
    assert_eq!(lane_spec.rack, RackChoice::Existing(1));
    lane_plan.validate(&p).unwrap();

    // 2. `WorkflowKind::Place` filters `DraftField::Node` to Notes-producing nodes (including
    //    derived `Moving lead` #4 while excluding Degree curve `Harmony` #2).
    let mut place_draft = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(4),
            lane: Some(3),
            ..Default::default()
        },
        &presets,
    );
    let view = place_draft.view(&p);
    assert_eq!(view.field, DraftField::Node);
    assert_eq!(view.input, DraftInput::Reference);
    assert!(view.candidates.iter().any(|c| c.id == Some(4)));
    assert!(!view.candidates.iter().any(|c| c.id == Some(2)));
    let place_plan = finish(&mut place_draft, &p);
    let WorkflowPlan::Place(spec) = &place_plan else {
        panic!("expected Place plan, got {place_plan:?}");
    };
    assert_eq!(spec.node, NodeChoice::Existing(4));
    assert_eq!(spec.lane, LaneChoice::Existing(3));
    place_plan.validate(&p).unwrap();
    assert_eq!(p, before);
}

#[test]
fn playable_empty_workspace_stages_the_whole_graph_as_one_plan() {
    let p = Project::empty();
    let before = p.clone();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::PlacedLane,
        &p,
        WorkflowContext::default(),
        &presets,
    );
    text(&mut d, &p, "Neon\n");
    let plan = finish(&mut d, &p);
    plan.validate(&p).unwrap();
    let WorkflowPlan::PlacedLane(place) = plan else {
        panic!()
    };
    assert_eq!(place.start_step, 0);
    assert_eq!(place.length_steps, p.arrangement_steps() as u32);
    assert_eq!(place.phase, PhaseMode::Song);
    assert_eq!(
        place.node,
        NodeChoice::NewNotes {
            name: None,
            length: 16,
        }
    );
    let LaneChoice::New(lane_spec) = place.lane else {
        panic!()
    };
    assert_eq!(lane_spec.name, "Neon");
    let RackChoice::New(r) = lane_spec.rack else {
        panic!()
    };
    assert_eq!(r.name, "Neon");
    assert_eq!(r.output, RackRef::Master);
    assert_eq!(p, before);
}

#[test]
fn placement_supports_exact_step_lengths_restart_and_negative_offset() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(6),
            lane: Some(3),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut d, &p);
    accept(&mut d, &p);
    assert_eq!(d.view(&p).field, DraftField::Start);
    text(&mut d, &p, "2\n5s\nr");
    let WorkflowPlan::Place(place) = submitted(text(&mut d, &p, "-3\n")) else {
        panic!()
    };
    assert_eq!(place.node, NodeChoice::Existing(6));
    assert_eq!(place.lane, LaneChoice::Existing(3));
    assert_eq!(place.start_step, 16);
    assert_eq!(place.length_steps, 5);
    assert_eq!(place.offset_steps, -3);
    assert_eq!(place.phase, PhaseMode::Restart);
}

#[test]
fn nested_new_objects_cancel_and_backtrack_without_reinterpreting_existing_refs() {
    let p = Project::demo();
    let before = p.clone();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Lane,
        &p,
        WorkflowContext {
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    text(&mut d, &p, "Nested\n");
    assert_eq!(d.view(&p).field, DraftField::Rack);
    text(&mut d, &p, "n\nm");
    assert_eq!(d.view(&p).field, DraftField::Sample);
    d.set_sample(&p, "/virtual/file.wav".into(), "File".into());
    assert_eq!(d.view(&p).field, DraftField::VoiceTranspose);
    key(&mut d, &p, KeyCode::BackTab);
    key(&mut d, &p, KeyCode::BackTab);
    assert_eq!(d.view(&p).field, DraftField::RackTemplate);
    key(&mut d, &p, KeyCode::Char('s'));
    assert_eq!(d.view(&p).field, DraftField::Preset);
    assert_eq!(key(&mut d, &p, KeyCode::Esc), WorkflowOutcome::Cancel);
    assert_eq!(p, before);
}

#[test]
fn filtered_output_bus_choices_never_accept_a_hidden_or_wrong_role_destination() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext {
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    text(&mut d, &p, "Other\ns");
    accept(&mut d, &p);
    let view = d.view(&p);
    assert_eq!(view.field, DraftField::RackOutput);
    // Master + Bus racks (`Music` #4) are eligible; Voice (`Saw` #1) and Return (`Echo` #5) are excluded.
    assert!(view.candidates.iter().any(|c| c.id == Some(4)));
    assert!(!view
        .candidates
        .iter()
        .any(|c| c.id == Some(1) || c.id == Some(5)));
    text(&mut d, &p, "/Echo");
    assert!(d.view(&p).candidates.is_empty());
    // First Enter locks filter; second Enter attempts accept and reports missing match.
    assert_eq!(accept(&mut d, &p), WorkflowOutcome::Continue);
    assert!(!d.view(&p).searching);
    assert_eq!(accept(&mut d, &p), WorkflowOutcome::Continue);
    assert!(d.view(&p).error.is_some());
    // Esc clears the locked filter without closing the draft.
    key(&mut d, &p, KeyCode::Esc);
    assert!(!d.view(&p).searching);
    assert!(d.view(&p).query.is_empty());
    assert!(matches!(
        submitted(accept(&mut d, &p)),
        WorkflowPlan::Rack(_)
    ));
}

#[test]
fn invalid_fields_and_stale_references_remain_editable_and_do_not_guess() {
    let mut p = Project::demo();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(6),
            lane: Some(3),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut d, &p);
    accept(&mut d, &p);
    text(&mut d, &p, "0\n");
    assert_eq!(d.view(&p).field, DraftField::Start);
    assert_eq!(d.view(&p).text, "0");
    assert!(d.view(&p).error.is_some());
    d.handle_key(&p, KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    text(&mut d, &p, "1\n1\ns");
    assert_eq!(d.view(&p).field, DraftField::Offset);
    p.nodes.retain(|n| n.id != 6);
    assert_eq!(accept(&mut d, &p), WorkflowOutcome::Continue);
    assert!(d.view(&p).error.is_some());
    assert_eq!(d.view(&p).field, DraftField::Offset);
    assert!(!d
        .view(&p)
        .fields
        .iter()
        .find(|f| f.label == "Note material")
        .unwrap()
        .value
        .starts_with("+ New"));
}

#[test]
fn same_lane_overlap_is_rejected_while_shared_rack_across_lanes_is_allowed() {
    let mut p = Project::demo();
    let presets = PresetCatalog::empty();

    // Same-lane overlap on lane 1 (already occupied at bars 1..=4) is rejected.
    let mut same_lane = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(1),
            lane: Some(1),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut same_lane, &p);
    accept(&mut same_lane, &p);
    text(&mut same_lane, &p, "1\n1\ns");
    assert_eq!(accept(&mut same_lane, &p), WorkflowOutcome::Continue);
    assert!(same_lane
        .view(&p)
        .error
        .as_deref()
        .unwrap()
        .contains("overlaps existing material in this lane"));

    // Cross-lane overlap sharing Voice Rack 1 on a second lane (empty at bar 1) succeeds.
    p.lanes.push(Lane::new(4, "Lead layer", 1));
    let mut shared_rack = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(1),
            lane: Some(4),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut shared_rack, &p);
    accept(&mut shared_rack, &p);
    text(&mut shared_rack, &p, "1\n1\ns");
    let plan = submitted(accept(&mut shared_rack, &p));
    plan.validate(&p).unwrap();
}

#[test]
fn repeated_accept_and_numeric_boundaries_do_not_skip_validation() {
    let p = Project::empty();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(WorkflowKind::Lane, &p, WorkflowContext::default(), &presets);
    let out = d.handle_key(
        &p,
        KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Repeat),
    );
    assert_eq!(out, WorkflowOutcome::Continue);
    assert_eq!(d.view(&p).field, DraftField::Name);
    text(&mut d, &p, "Road\n");
    let bar_map = p.bar_map();
    let meter = p.time_signature;
    assert!(cadence_app::workflow::parse_position_in("0", &bar_map).is_err());
    assert!(cadence_core::music::parse_duration_in_meter(
        "1.5",
        meter,
        cadence_core::music::DefaultUnit::Bars
    )
    .is_err());
    assert!(cadence_core::music::parse_duration_in_meter(
        "18446744073709551615b",
        meter,
        cadence_core::music::DefaultUnit::Bars
    )
    .is_err());
    assert_eq!(
        cadence_app::workflow::parse_position_in("17s", &bar_map).unwrap(),
        16
    );
    assert_eq!(
        cadence_core::music::parse_duration_in_meter(
            "5s",
            meter,
            cadence_core::music::DefaultUnit::Bars
        )
        .unwrap(),
        5
    );
}

#[test]
fn accepting_a_default_rack_name_is_not_undone_by_sample_selection() {
    let project = Project::empty();
    let presets = PresetCatalog::empty();
    let mut draft = WorkflowDraft::new(
        WorkflowKind::Rack,
        &project,
        WorkflowContext::default(),
        &presets,
    );
    let name = draft.view(&project).text;
    accept(&mut draft, &project);
    key(&mut draft, &project, KeyCode::Char('m'));
    draft.set_sample(&project, "/virtual/other.wav".into(), "Other sample".into());
    let WorkflowPlan::Rack(rack) = finish(&mut draft, &project) else {
        panic!()
    };
    assert_eq!(rack.name, name);
}

#[test]
fn unified_sound_choice_and_rack_template_creation() {
    use crate::common::write_synthetic_wav;
    use cadence_app::{App, PlacedSound};
    use cadence_core::material::VoiceSlots;
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::RackTemplate;
    use cadence_core::sampler::SampleLibrary;

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("strings");
    std::fs::create_dir_all(&folder).unwrap();
    write_synthetic_wav(&folder.join("Strings_C3.wav"), 44_100, 800, 130.8);
    write_synthetic_wav(&folder.join("Strings_C4.wav"), 44_100, 800, 261.6);

    let p = Project::empty();
    let empty_presets = PresetCatalog::empty();
    let presets = repo_presets();

    // 1. Blank Sampler via 's' shortcut on DraftField::Sample.
    let mut d = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "EmptySamp\nm");
    assert_eq!(d.view(&p).field, DraftField::Sample);
    text(&mut d, &p, "s");
    assert_eq!(d.view(&p).field, DraftField::RackOutput);
    let WorkflowPlan::Rack(plan) = finish(&mut d, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Sampler));

    // 2. Blank Kit ('d' -> 'b') & Blank Modular ('u' -> Enter).
    let mut d = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "BlankKit\nd");
    assert_eq!(d.view(&p).field, DraftField::KitSource);
    text(&mut d, &p, "b");
    let WorkflowPlan::Rack(plan) = finish(&mut d, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Kit));

    let mut d = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "BlankMod\nu");
    assert_eq!(d.view(&p).field, DraftField::Preset);
    let WorkflowPlan::Rack(plan) = finish(&mut d, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Modular));

    // 3. External Preset Kit ('d' lists only Kit / multi-zone presets; '/tr-808\n' selects `tr-808` ahead of `tr-808-synth`).
    let mut d = WorkflowDraft::new(WorkflowKind::Rack, &p, WorkflowContext::default(), &presets);
    text(&mut d, &p, "Kit808\nd");
    assert_eq!(d.view(&p).field, DraftField::KitSource);
    let kit_candidates: Vec<_> = d
        .view(&p)
        .candidates
        .iter()
        .skip(2)
        .map(|c| c.label.clone())
        .collect();
    assert!(
        kit_candidates.iter().any(|l| l == "TR-808")
            && kit_candidates.iter().any(|l| l == "TR-808 Synth")
            && kit_candidates.iter().any(|l| l == "TR-909")
            && kit_candidates.iter().any(|l| l == "TR-909 Synth"),
        "KitSource must list Kit presets; got {kit_candidates:?}"
    );
    assert!(
        !kit_candidates
            .iter()
            .any(|l| l == "Acid 303" || l == "TR-808 CL"),
        "KitSource must exclude single-zone non-Kit presets; got {kit_candidates:?}"
    );
    text(&mut d, &p, "/tr-808\n");
    let WorkflowPlan::Rack(plan) = finish(&mut d, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(plan.sound, SoundChoice::Preset("tr-808".into()));

    // Single-zone Drum presets remain selectable via Synth -> Preset ('s').
    let mut d_cl = WorkflowDraft::new(WorkflowKind::Rack, &p, WorkflowContext::default(), &presets);
    text(&mut d_cl, &p, "Claves\ns/tr-808-cl\n");
    let WorkflowPlan::Rack(plan_cl) = finish(&mut d_cl, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(plan_cl.sound, SoundChoice::Preset("tr-808-cl".into()));

    // 4. Folder Kit ('d' -> 'f' -> path).
    let mut d = WorkflowDraft::new(
        WorkflowKind::Rack,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "StrFolder\ndf");
    assert_eq!(d.view(&p).field, DraftField::SampleFolder);
    text(&mut d, &p, "./strings\n");
    let WorkflowPlan::Rack(plan) = finish(&mut d, &p) else {
        panic!("expected rack plan");
    };
    assert_eq!(
        plan.sound,
        SoundChoice::Folder {
            path: "./strings".into(),
            label: "strings".into(),
        }
    );

    // 5. Typed `Action::CreateRack` & `Action::PlacedLane` cover all Rack templates, presets,
    //    folder kits, and JSON serde round-tripping.
    let save_path = dir.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&save_path));
    let mut app = App::with_host_io(
        Project::empty(),
        cadence_core::mixer::LiveFlags::default(),
        cadence_app::DocumentPath::Opened(save_path),
        lib,
        crate::common::test_os_host_io(),
    )
    .unwrap();

    for (name, sound) in [
        ("Lead", SoundChoice::Preset("pulse-lead".into())),
        ("BlankSamp", SoundChoice::Template(RackTemplate::Sampler)),
        ("BlankKitInst", SoundChoice::Template(RackTemplate::Kit)),
        ("BlankMod", SoundChoice::Template(RackTemplate::Modular)),
        ("Kit909", SoundChoice::Preset("tr-909".into())),
        (
            "StrKit",
            SoundChoice::Folder {
                path: "./strings".into(),
                label: "strings".into(),
            },
        ),
    ] {
        app.author(cadence_app::RackOp::CreateRack {
            name: name.into(),
            role: RackRole::Voice,
            sound: Some(sound),
        })
        .unwrap();
    }
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "DrumLane".into(),
        sound: PlacedSound::New(SoundChoice::Preset("edm-kit".into())),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(2, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlacedLane {
        name: "SampLane".into(),
        sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Sampler)),
        length_steps: 4,
        events: vec![NoteEvent::degree(0, 1)],
        start_step: 0,
        duration_steps: None,
        phase: PhaseMode::Song,
        voice: VoiceSlots::default(),
    })
    .unwrap();

    let by_name = |name: &str| {
        app.document()
            .project()
            .voice_racks()
            .find(|r| r.name == name)
            .unwrap()
            .voice_patch()
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("Lead").zones().len(), 1);
    assert!(!by_name("Lead").has_samplers());
    assert!(by_name("BlankSamp")
        .sampler_modules()
        .any(|(_, _, _, s)| s.path.is_none()));
    assert_eq!(by_name("BlankKitInst").zones().len(), 1);
    assert!(by_name("BlankKitInst").has_samplers());
    assert_eq!(by_name("BlankMod").first_zone().modules().len(), 1);
    assert_eq!(by_name("Kit909").zones().len(), 11);
    assert!(by_name("Kit909").has_samplers());
    assert_eq!(by_name("StrKit").zones().len(), 2);

    // Unified SoundChoice inside RackOp::CreateRack loads preset cleanly.
    let op = cadence_app::RackOp::CreateRack {
        name: "PresetKit".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Preset("tr-808".into())),
    };
    app.author(op).unwrap();
    assert!(app.document().project().voice_racks().any(|r| {
        r.name == "PresetKit" && r.voice_patch().is_some_and(|p| p.zones().len() == 16)
    }));
}

#[test]
fn mixer_fader_exact_entry_parses_bare_numbers_as_db_and_percent() {
    use cadence_app::{App, KeyStep};
    use cadence_core::dsp::db_to_lin;

    let mut app = App::new_in_memory(Project::demo(), "fader-db.json".into()).unwrap();
    app.press_keys(["4"]).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();

    let enter_fader = |app: &mut App, raw: &str| {
        app.press_keys([
            KeyStep::stroke("e"),
            KeyStep::text(raw),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
    };

    enter_fader(&mut app, "0");
    assert_eq!(app.document().project().master.out().gain(), 1.0);

    enter_fader(&mut app, "-3");
    assert!((app.document().project().master.out().gain() - db_to_lin(-3.0)).abs() < 1e-5);

    enter_fader(&mut app, "-inf");
    assert_eq!(app.document().project().master.out().gain(), 0.0);

    enter_fader(&mut app, "50%");
    assert!((app.document().project().master.out().gain() - 0.5).abs() < 1e-6);

    enter_fader(&mut app, "0%");
    assert_eq!(app.document().project().master.out().gain(), 0.0);
}

#[test]
fn mixer_shortcut_follows_active_lane_rack_and_cursor_syncs_section_blocks() {
    use cadence_app::App;

    let mut app = App::new_in_memory(Project::demo(), "gm-rack.json".into()).unwrap();
    // Demo lanes: lane 1 -> Lead (rack 1), lane 2 -> Bass (rack 2), lane 3 -> Drums (rack 3).
    app.press_keys(["1"]).unwrap();
    app.view(cadence_app::Cursor::Score(Some(2), 0)).unwrap(); // Lane 2 (Bass -> rack 2)
    app.press_keys(["4"]).unwrap();
    assert_eq!(
        app.editor().workspace().selection().rack(),
        RackRef::Rack(2)
    );

    // Pressing `4` while already in Mixer preserves the current rack (including Master).
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    app.press_keys(["4"]).unwrap();
    assert_eq!(app.editor().workspace().selection().rack(), RackRef::Master);

    // Back to Arrange on Lane 3 (Drums -> rack 3): `4` focuses rack 3.
    app.press_keys(["1"]).unwrap();
    app.view(cadence_app::Cursor::Score(Some(3), 0)).unwrap();
    app.press_keys(["4"]).unwrap();
    assert_eq!(
        app.editor().workspace().selection().rack(),
        RackRef::Rack(3)
    );

    // Capturing Section 2 (`Motion`, steps 64..256) turns Bass into a `§` section block;
    // landing the Arrange cursor on that `§` block syncs lane, node, and rack.
    app.press_keys(["1"]).unwrap();
    app.author(cadence_app::ScoreEdit::CaptureSection {
        section: 2,
        at_step: Some(64),
    })
    .unwrap();
    app.view(cadence_app::Cursor::Score(Some(3), 64)).unwrap();
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    app.view(cadence_app::Cursor::Score(Some(2), 64)).unwrap();
    let bass_lane = app.document().project().lane(2).unwrap();
    assert_eq!(
        app.editor().workspace().selection().lane(),
        Some(bass_lane.id)
    );
    assert_eq!(app.editor().workspace().selection().node(), Some(5)); // Bass notes
    assert_eq!(
        app.editor().workspace().selection().rack(),
        RackRef::Rack(bass_lane.rack)
    );
    // And `4` from a `§` section block also focuses the section block's rack.
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    app.press_keys(["4"]).unwrap();
    assert_eq!(
        app.editor().workspace().selection().rack(),
        RackRef::Rack(2)
    );
}

#[test]
fn mixer_add_picker_reports_exact_choice_count_and_clears_status_on_workflow_launch() {
    use cadence_app::App;

    let mut app = App::new_in_memory(Project::demo(), "mixer-add.json".into()).unwrap();
    app.press_keys(["4"]).unwrap();

    // Voice Rack (`Saw`, rack 1) has 4 choices (`1–4`).
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Rack(1),
    ))
    .unwrap();
    app.press_keys(["c"]).unwrap();
    assert!(
        app.status().contains("1–4"),
        "Voice Rack Add-to-mixer picker should advertise 1–4, got: {}",
        app.status()
    );
    app.press_keys(["/", "s", "e", "n", "d"]).unwrap();
    assert!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .searching
    );
    assert!(!app.status().contains("1–4"));
    app.press_keys(["Enter"]).unwrap();
    assert_eq!(
        app.projection(&Default::default())
            .picker()
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(app.status().contains("1 / Enter"));
    app.press_keys(["Esc"]).unwrap();
    assert!(app.status().contains("1–4"));
    app.press_keys(["Esc"]).unwrap();

    // Master has no Send option -> 3 choices (`1–3`).
    app.pointer_mixer(cadence_app::pointer::MixerOp::SelectMixerRack(
        RackRef::Master,
    ))
    .unwrap();
    app.press_keys(["c"]).unwrap();
    assert!(
        app.status().contains("1–3") && !app.status().contains("1–4"),
        "Master Add-to-mixer picker should advertise 1–3, got: {}",
        app.status()
    );

    // Launching `ADD EFFECT` (`1`) clears the stale picker prompt from `app.status()`.
    app.press_keys(["1"]).unwrap();
    let draft = app
        .projection(&Default::default())
        .authoring()
        .expect("ADD EFFECT workflow active");
    assert_eq!(draft.title, "ADD EFFECT");
    assert!(
        !app.status().contains("ADD TO MIXER"),
        "stale picker status leaked into workflow draft: {}",
        app.status()
    );
    assert!(
        app.status().contains("ADD EFFECT"),
        "expected workflow title in status, got: {}",
        app.status()
    );
}

#[test]
fn new_duck_avoids_self_ducking_and_placed_lane_defaults_to_new_voice_rack() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();

    // 1. Opening `New Duck` targeting Saw (rack 1) while focused on Lead lane (targets rack 1)
    //    must pick a non-Lead sidechain lane instead of self-ducking Lead -> Saw.
    let duck_lead = WorkflowDraft::new(
        WorkflowKind::Duck,
        &p,
        WorkflowContext {
            lane: Some(1), // Lead -> Saw (rack 1)
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    let source_val = duck_lead
        .view(&p)
        .fields
        .iter()
        .find(|f| f.label == "Sidechain lane")
        .unwrap()
        .value
        .clone();
    assert_ne!(source_val, "Lead");

    // Targeting the Music Bus Rack (rack 4, fed by Saw + Low voice) defaults to Drums (rack 3 -> Master).
    let duck_music = WorkflowDraft::new(
        WorkflowKind::Duck,
        &p,
        WorkflowContext {
            lane: Some(1),
            rack: Some(RackRef::Rack(4)),
            ..Default::default()
        },
        &presets,
    );
    let music_source = duck_music
        .view(&p)
        .fields
        .iter()
        .find(|f| f.label == "Sidechain lane")
        .unwrap()
        .value
        .clone();
    assert_eq!(music_source, "Drums");

    // When only one lane exists and it routes to the target rack, fall back cleanly to it.
    let mut single = Project::demo();
    single.lanes.retain(|lane| lane.id == 1);
    let duck_fallback = WorkflowDraft::new(
        WorkflowKind::Duck,
        &single,
        WorkflowContext {
            lane: Some(1),
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    let fallback_source = duck_fallback
        .view(&single)
        .fields
        .iter()
        .find(|f| f.label == "Sidechain lane")
        .unwrap()
        .value
        .clone();
    assert_eq!(fallback_source, "Lead");

    // 2. `PlacedLane` with an active existing Voice Rack in context still creates a new Voice Rack
    //    routed cleanly to Master.
    let mut placed = WorkflowDraft::new(
        WorkflowKind::PlacedLane,
        &p,
        WorkflowContext {
            rack: Some(RackRef::Rack(1)),
            ..Default::default()
        },
        &presets,
    );
    text(&mut placed, &p, "SynthPad\n");
    let WorkflowPlan::PlacedLane(spec) = finish(&mut placed, &p) else {
        panic!("expected PlacedLane plan");
    };
    let LaneChoice::New(lane_spec) = spec.lane else {
        panic!("expected new LaneSpec");
    };
    let RackChoice::New(rack_spec) = lane_spec.rack else {
        panic!("expected new RackSpec");
    };
    assert_eq!(rack_spec.name, "SynthPad");
    assert_eq!(rack_spec.output, RackRef::Master);
}

#[test]
fn non_material_workflows_omit_material_footer_while_material_workflows_keep_it() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();
    let ctx = WorkflowContext {
        node: Some(1), // Motif (Notes)
        lane: Some(1),
        rack: Some(RackRef::Rack(1)),
        ..Default::default()
    };

    for kind in [
        WorkflowKind::Effect,
        WorkflowKind::Duck,
        WorkflowKind::Section,
        WorkflowKind::BusRack,
        WorkflowKind::Send,
        WorkflowKind::Rack,
        WorkflowKind::Lane,
    ] {
        let draft = WorkflowDraft::new(kind, &p, ctx, &presets);
        let view = draft.view(&p);
        assert!(
            !view
                .preview
                .iter()
                .any(|line| line.starts_with("Material:")),
            "{kind:?} must omit unrelated Material footer, got: {:?}",
            view.preview
        );
    }

    // Material-consuming workflows (`Place` reusing an existing node and `FreezeNode`)
    // keep their `Material:` footer.
    let place_view = WorkflowDraft::new(WorkflowKind::Place, &p, ctx, &presets).view(&p);
    assert!(
        place_view
            .preview
            .iter()
            .any(|line| line.contains("Material: Motif")),
        "Place workflow should display selected node material, got: {:?}",
        place_view.preview
    );
    let freeze_view = WorkflowDraft::new(WorkflowKind::FreezeNode(4), &p, ctx, &presets).view(&p);
    assert!(
        freeze_view
            .preview
            .iter()
            .any(|line| line.contains("Material: Moving lead")),
        "FreezeNode workflow should display target node material, got: {:?}",
        freeze_view.preview
    );
}

#[test]
fn place_form_permits_overlapping_shared_rack_lanes() {
    let mut p = Project::demo();
    let presets = PresetCatalog::empty();

    // Add a second lane sharing Voice Rack 1 (`Saw`): placing node 9 (`Moving`) on Lane 4 at
    // bar 1 overlaps Lane 1 (also rack 1) across bars 1..3 — cross-lane shared rack is valid.
    p.lanes.push(Lane::new(4, "Lead alt", 1));
    let mut draft = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(9),
            lane: Some(4),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut draft, &p); // Node 9
    accept(&mut draft, &p); // Lane 4
    text(&mut draft, &p, "1\n2\ns");
    let plan = submitted(accept(&mut draft, &p));
    plan.validate(&p).unwrap();
}
