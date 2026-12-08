use cadence_app::keys::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cadence_app::{
    authoring::{DraftField, DraftInput},
    workflow::{
        ChannelChoice, InstrumentChoice, LaneChoice, NodeChoice, SoundChoice, WorkflowContext,
        WorkflowDraft, WorkflowKind, WorkflowOutcome, WorkflowPlan,
    },
};
use cadence_core::material::{Lane, PhaseMode, Project};
use cadence_core::presets::PresetCatalog;

fn repo_presets() -> PresetCatalog {
    PresetCatalog::from_roots(&[crate::common::repo_root().join("presets")])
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
fn instrument_uses_registry_presets_and_stages_audio_destination_without_mutation() {
    let p = Project::empty();
    let before = p.clone();
    let presets = repo_presets();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &presets,
    );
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
    assert_eq!(d.view(&p).field, DraftField::Channel);
    accept(&mut d, &p);
    assert_eq!(d.view(&p).field, DraftField::ChannelName);
    let WorkflowPlan::Instrument(i) = submitted(accept(&mut d, &p)) else {
        panic!()
    };
    assert_eq!(i.name, "Lead");
    assert_eq!(i.sound, SoundChoice::Preset("pulse-lead".into()));
    assert_eq!(
        i.channel,
        ChannelChoice::New {
            name: "Lead".into()
        }
    );
    assert_eq!(p, before);
    assert!(p.instruments.is_empty());
}

#[test]
fn tab_keeps_the_filtered_preset_ready_to_audition_before_accepting() {
    let p = Project::empty();
    let presets = repo_presets();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &presets,
    );
    text(&mut d, &p, "Lead\ns/pulse");
    assert!(d.view(&p).searching);
    assert!(d.view(&p).hints.iter().any(|(key, _)| *key == "Tab"));
    let candidates = d.view(&p).candidates;
    key(&mut d, &p, KeyCode::Tab);
    assert!(!d.view(&p).searching);
    assert_eq!(d.view(&p).candidates, candidates);
    assert_eq!(
        key(&mut d, &p, KeyCode::Char('A')),
        WorkflowOutcome::AuditionPreset(Some("pulse-lead".into()))
    );
    assert_eq!(d.view(&p).field, DraftField::Preset);
    assert!(p.instruments.is_empty());
    let plan = finish(&mut d, &p);
    let WorkflowPlan::Instrument(instrument) = plan else {
        panic!()
    };
    assert_eq!(instrument.sound, SoundChoice::Preset("pulse-lead".into()));
    assert_eq!(instrument.name, "Lead");
}

#[test]
fn sample_handoff_keeps_exact_path_and_does_not_publish_or_decode_it() {
    let p = Project::empty();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &presets,
    );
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
    assert_eq!(d.view(&p).field, DraftField::Channel);
    let plan = finish(&mut d, &p);
    let WorkflowPlan::Instrument(i) = &plan else {
        panic!()
    };
    assert_eq!(i.name, "Kit");
    assert_eq!(
        i.sound,
        SoundChoice::Sampler {
            path: Some("/virtual/library/tone.wav".into()),
            label: Some("tone".into()),
        }
    );
    assert_eq!(plan.new_object_count(), 2);
    assert!(p.instruments.is_empty());
    let mut pref = WorkflowDraft::instrument_with_sample(
        &p,
        WorkflowContext::default(),
        "/virtual/other.wav".into(),
        "Other".into(),
        &presets,
    );
    assert_eq!(pref.view(&p).field, DraftField::Name);
    assert_eq!(pref.view(&p).text, "Other");
    assert!(matches!(finish(&mut pref, &p), WorkflowPlan::Instrument(_)));
}

#[test]
fn lane_and_place_pickers_reuse_derived_notes_and_existing_instrument_by_stable_id() {
    let p = Project::demo();
    let before = p.clone();
    let presets = PresetCatalog::empty();

    // 1. `WorkflowKind::Lane` reuses an existing instrument by ID with voice controls.
    let mut lane_draft = WorkflowDraft::new(
        WorkflowKind::Lane,
        &p,
        WorkflowContext {
            node: Some(4),
            instrument: Some(1),
            ..Default::default()
        },
        &presets,
    );
    text(&mut lane_draft, &p, "NewLane\n");
    assert_eq!(lane_draft.view(&p).field, DraftField::Instrument);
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
    assert_eq!(lane_spec.instrument, InstrumentChoice::Existing(1));
    assert_eq!(lane_plan.new_object_count(), 1);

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
    assert_eq!(place_plan.new_object_count(), 1);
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
    assert_eq!(plan.new_object_count(), 5);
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
    let InstrumentChoice::New(i) = lane_spec.instrument else {
        panic!()
    };
    assert_eq!(i.name, "Neon");
    assert_eq!(
        i.channel,
        ChannelChoice::New {
            name: "Neon".into()
        }
    );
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
            instrument: Some(1),
            ..Default::default()
        },
        &presets,
    );
    text(&mut d, &p, "Nested\n");
    assert_eq!(d.view(&p).field, DraftField::Instrument);
    text(&mut d, &p, "n\nm");
    assert_eq!(d.view(&p).field, DraftField::Sample);
    d.set_sample(&p, "/virtual/file.wav".into(), "File".into());
    assert_eq!(d.view(&p).field, DraftField::Channel);
    key(&mut d, &p, KeyCode::BackTab);
    key(&mut d, &p, KeyCode::BackTab);
    assert_eq!(d.view(&p).field, DraftField::InstrumentKind);
    key(&mut d, &p, KeyCode::Char('s'));
    assert_eq!(d.view(&p).field, DraftField::Preset);
    assert_eq!(key(&mut d, &p, KeyCode::Esc), WorkflowOutcome::Cancel);
    assert_eq!(p, before);
}

#[test]
fn filtered_audio_choices_never_accept_a_hidden_or_wrong_role_destination() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext {
            channel: Some(1),
            ..Default::default()
        },
        &presets,
    );
    text(&mut d, &p, "Other\ns");
    accept(&mut d, &p);
    let view = d.view(&p);
    assert_eq!(view.field, DraftField::Channel);
    assert!(view.candidates.iter().any(|c| c.id == Some(1)));
    assert!(!view
        .candidates
        .iter()
        .any(|c| c.id == Some(4) || c.id == Some(5)));
    text(&mut d, &p, "/Music");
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
        WorkflowPlan::Instrument(_)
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
fn same_lane_overlap_is_rejected_while_shared_instrument_across_lanes_is_allowed() {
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

    // Cross-lane overlap sharing instrument 1 on a second lane (empty at bar 1) succeeds.
    p.lanes.push(Lane::new(4, "Lead layer", 1));
    let mut shared_inst = WorkflowDraft::new(
        WorkflowKind::Place,
        &p,
        WorkflowContext {
            node: Some(1),
            lane: Some(4),
            ..Default::default()
        },
        &presets,
    );
    accept(&mut shared_inst, &p);
    accept(&mut shared_inst, &p);
    text(&mut shared_inst, &p, "1\n1\ns");
    let plan = submitted(accept(&mut shared_inst, &p));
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
fn accepting_a_default_instrument_name_is_not_undone_by_sample_selection() {
    let project = Project::empty();
    let presets = PresetCatalog::empty();
    let mut draft = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &project,
        WorkflowContext::default(),
        &presets,
    );
    let name = draft.view(&project).text;
    accept(&mut draft, &project);
    key(&mut draft, &project, KeyCode::Char('m'));
    draft.set_sample(&project, "/virtual/other.wav".into(), "Other sample".into());
    let WorkflowPlan::Instrument(instrument) = finish(&mut draft, &project) else {
        panic!()
    };
    assert_eq!(instrument.name, name);
}

#[test]
fn unified_sound_choice_and_rack_template_creation() {
    use crate::common::write_synthetic_wav;
    use cadence_app::{Action, App, PlacedSound};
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
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "EmptySamp\nm");
    assert_eq!(d.view(&p).field, DraftField::Sample);
    text(&mut d, &p, "s");
    assert_eq!(d.view(&p).field, DraftField::Channel);
    let WorkflowPlan::Instrument(plan) = finish(&mut d, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Sampler));

    // 2. Blank Kit ('d' -> 'b') & Blank Modular ('u' -> Enter).
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "BlankKit\nd");
    assert_eq!(d.view(&p).field, DraftField::KitSource);
    text(&mut d, &p, "b");
    let WorkflowPlan::Instrument(plan) = finish(&mut d, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Kit));

    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "BlankMod\nu");
    assert_eq!(d.view(&p).field, DraftField::Preset);
    let WorkflowPlan::Instrument(plan) = finish(&mut d, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(plan.sound, SoundChoice::Template(RackTemplate::Modular));

    // 3. External Preset Kit ('d' lists only Kit / multi-zone presets; '/tr-808\n' selects `tr-808` ahead of `tr-808-synth`).
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &presets,
    );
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
    let WorkflowPlan::Instrument(plan) = finish(&mut d, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(plan.sound, SoundChoice::Preset("tr-808".into()));

    // Single-zone Drum presets remain selectable via Synth -> Preset ('s').
    let mut d_cl = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &presets,
    );
    text(&mut d_cl, &p, "Claves\ns/tr-808-cl\n");
    let WorkflowPlan::Instrument(plan_cl) = finish(&mut d_cl, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(plan_cl.sound, SoundChoice::Preset("tr-808-cl".into()));

    // 4. Folder Kit ('d' -> 'f' -> path).
    let mut d = WorkflowDraft::new(
        WorkflowKind::Instrument,
        &p,
        WorkflowContext::default(),
        &empty_presets,
    );
    text(&mut d, &p, "StrFolder\ndf");
    assert_eq!(d.view(&p).field, DraftField::SampleFolder);
    text(&mut d, &p, "./strings\n");
    let WorkflowPlan::Instrument(plan) = finish(&mut d, &p) else {
        panic!("expected instrument plan");
    };
    assert_eq!(
        plan.sound,
        SoundChoice::Folder {
            path: "./strings".into(),
            label: "strings".into(),
        }
    );

    // 5. Typed `Action::CreateInstrument` & `Action::PlacedLane` cover all Rack templates, presets,
    //    folder kits, and JSON serde round-tripping.
    let save_path = dir.path().join("project.json");
    let lib = SampleLibrary::from_roots_only(&[], Some(&save_path));
    let mut app = App::new_with_library(Project::empty(), save_path, lib).unwrap();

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
        app.apply(Action::CreateInstrument {
            name: name.into(),
            sound,
            channel: None,
        })
        .unwrap();
    }
    app.apply(Action::PlacedLane {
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
    app.apply(Action::PlacedLane {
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
        app.project()
            .instruments
            .iter()
            .find(|i| i.name == name)
            .unwrap()
            .rack
            .clone()
    };
    assert_eq!(by_name("Lead").zones.len(), 1);
    assert!(!by_name("Lead").has_samplers());
    assert!(by_name("BlankSamp")
        .sampler_modules()
        .any(|(_, _, _, s)| s.path.is_none()));
    assert_eq!(by_name("BlankKitInst").zones.len(), 1);
    assert!(by_name("BlankKitInst").has_samplers());
    assert_eq!(by_name("BlankMod").zones[0].modules.len(), 1);
    assert_eq!(by_name("Kit909").zones.len(), 11);
    assert!(by_name("Kit909").has_samplers());
    assert_eq!(by_name("StrKit").zones.len(), 2);

    // Serde roundtrip of unified SoundChoice inside Action::CreateInstrument.
    let action = Action::CreateInstrument {
        name: "SerdeKit".into(),
        sound: SoundChoice::Preset("tr-808".into()),
        channel: None,
    };
    let json = serde_json::to_string(&action).unwrap();
    let roundtrip: Action = serde_json::from_str(&json).unwrap();
    app.apply(roundtrip).unwrap();
    assert!(app
        .project()
        .instruments
        .iter()
        .any(|i| i.name == "SerdeKit" && i.rack.zones.len() == 16));
}

#[test]
fn mixer_fader_exact_entry_parses_bare_numbers_as_db_and_percent() {
    use cadence_app::{App, KeyStep};
    use cadence_core::dsp::db_to_lin;
    use cadence_core::mixer::ChannelRef;

    let mut app = App::new_in_memory(Project::demo(), "fader-db.json".into()).unwrap();
    app.press_keys([KeyStep::text("gm")]).unwrap();
    app.set_selected_channel(ChannelRef::Master);

    let enter_fader = |app: &mut App, raw: &str| {
        app.press_keys([
            KeyStep::stroke("Enter"),
            KeyStep::text(raw),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
    };

    enter_fader(&mut app, "0");
    assert_eq!(app.project().mixer.master.strip.gain, 1.0);

    enter_fader(&mut app, "-3");
    assert!((app.project().mixer.master.strip.gain - db_to_lin(-3.0)).abs() < 1e-5);

    enter_fader(&mut app, "-inf");
    assert_eq!(app.project().mixer.master.strip.gain, 0.0);

    enter_fader(&mut app, "50%");
    assert!((app.project().mixer.master.strip.gain - 0.5).abs() < 1e-6);

    enter_fader(&mut app, "0%");
    assert_eq!(app.project().mixer.master.strip.gain, 0.0);
}

#[test]
fn mixer_shortcut_follows_active_lane_channel_and_cursor_syncs_section_blocks() {
    use cadence_app::{Action, App, KeyStep};
    use cadence_core::mixer::ChannelRef;

    let mut app = App::new_in_memory(Project::demo(), "gm-channel.json".into()).unwrap();
    // Demo lanes: lane 1 -> Lead (ch 1), lane 2 -> Bass (ch 2), lane 3 -> Drums (ch 3).
    app.press_keys([KeyStep::text("ga")]).unwrap();
    app.set_arrange_cursor(Some(2), 0); // Lane 2 (Bass -> ch 2)
    app.press_keys([KeyStep::text("gm")]).unwrap();
    assert_eq!(app.selected_channel(), ChannelRef::Channel(2));

    // Pressing `g m` while already in Mixer preserves the current channel (including Master).
    app.set_selected_channel(ChannelRef::Master);
    app.press_keys([KeyStep::text("gm")]).unwrap();
    assert_eq!(app.selected_channel(), ChannelRef::Master);

    // Back to Arrange on Lane 3 (Drums -> ch 3): `g m` focuses channel 3.
    app.press_keys([KeyStep::text("ga")]).unwrap();
    app.set_arrange_cursor(Some(3), 0);
    app.press_keys([KeyStep::text("gm")]).unwrap();
    assert_eq!(app.selected_channel(), ChannelRef::Channel(3));

    // Capturing Section 2 (`Motion`, steps 64..256) turns Bass into a `§` section block;
    // landing the Arrange cursor on that `§` block syncs lane, node, and instrument.
    app.press_keys([KeyStep::text("ga")]).unwrap();
    app.apply(Action::CaptureSection {
        section: 2,
        at_step: Some(64),
    })
    .unwrap();
    app.set_selected_lane(None);
    app.set_selected_node(None);
    app.set_selected_instrument(None);
    app.set_arrange_cursor(Some(2), 64);
    let bass_lane = app.project().lane(2).unwrap();
    assert_eq!(app.selected_lane(), Some(bass_lane.id));
    assert_eq!(app.selected_node(), Some(5)); // Bass notes
    assert_eq!(app.selected_instrument(), Some(bass_lane.instrument));
    // And `g m` from a `§` section block also focuses the section block's channel.
    app.set_selected_channel(ChannelRef::Master);
    app.press_keys([KeyStep::text("gm")]).unwrap();
    assert_eq!(app.selected_channel(), ChannelRef::Channel(2));
}

#[test]
fn mixer_add_picker_reports_exact_choice_count_and_clears_status_on_workflow_launch() {
    use cadence_app::{App, KeyStep};
    use cadence_core::mixer::ChannelRef;

    let mut app = App::new_in_memory(Project::demo(), "mixer-add.json".into()).unwrap();
    app.press_keys([KeyStep::text("gm")]).unwrap();

    // Audio channel (`Lead`, ch 1) has 4 choices (`1–4`).
    app.set_selected_channel(ChannelRef::Channel(1));
    app.press_keys(["a"]).unwrap();
    assert!(
        app.status().contains("1–4"),
        "Audio channel Add-to-mixer picker should advertise 1–4, got: {}",
        app.status()
    );
    app.press_keys(["Esc"]).unwrap();

    // Master has no Send option -> 3 choices (`1–3`).
    app.set_selected_channel(ChannelRef::Master);
    app.press_keys(["a"]).unwrap();
    assert!(
        app.status().contains("1–3") && !app.status().contains("1–4"),
        "Master Add-to-mixer picker should advertise 1–3, got: {}",
        app.status()
    );

    // Launching `ADD EFFECT` (`1`) clears the stale picker prompt from `app.status()`.
    app.press_keys(["1"]).unwrap();
    let draft = app.authoring_view().expect("ADD EFFECT workflow active");
    assert_eq!(draft.title, "ADD EFFECT");
    assert!(
        !app.status().contains("Add to mixer"),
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
fn new_duck_avoids_self_ducking_and_placed_lane_defaults_to_new_audio_channel() {
    use cadence_core::mixer::ChannelRef;

    let p = Project::demo();
    let presets = PresetCatalog::empty();

    // 1. Opening `New Duck` targeting Lead (ch 1) while focused on Lead lane (routes to ch 1)
    //    must pick a non-Lead sidechain lane instead of self-ducking Lead -> Lead.
    let duck_lead = WorkflowDraft::new(
        WorkflowKind::Duck,
        &p,
        WorkflowContext {
            lane: Some(1), // Lead -> Saw -> ch 1 (Lead)
            mixer_channel: Some(ChannelRef::Channel(1)),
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

    // Targeting the Music group bus (ch 4, fed by Lead + Bass) defaults to Drums (ch 3 -> Master).
    let duck_music = WorkflowDraft::new(
        WorkflowKind::Duck,
        &p,
        WorkflowContext {
            lane: Some(1),
            mixer_channel: Some(ChannelRef::Channel(4)),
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

    // When only one lane exists and it routes to the target channel, fall back cleanly to it.
    let mut single = Project::demo();
    single.lanes.retain(|lane| lane.id == 1);
    let duck_fallback = WorkflowDraft::new(
        WorkflowKind::Duck,
        &single,
        WorkflowContext {
            lane: Some(1),
            mixer_channel: Some(ChannelRef::Channel(1)),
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

    // 2. `PlacedLane` with an active existing Audio channel in context still defaults a new
    //    instrument's Audio destination to `+ New Audio channel`.
    let mut placed = WorkflowDraft::new(
        WorkflowKind::PlacedLane,
        &p,
        WorkflowContext {
            channel: Some(1),
            mixer_channel: Some(ChannelRef::Channel(1)),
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
    let InstrumentChoice::New(inst_spec) = lane_spec.instrument else {
        panic!("expected new InstrumentSpec");
    };
    assert_eq!(
        inst_spec.channel,
        ChannelChoice::New {
            name: "SynthPad".into()
        }
    );
}

#[test]
fn non_material_workflows_omit_material_footer_while_material_workflows_keep_it() {
    let p = Project::demo();
    let presets = PresetCatalog::empty();
    let ctx = WorkflowContext {
        node: Some(1), // Motif (Notes)
        lane: Some(1),
        instrument: Some(1),
        channel: Some(1),
        ..Default::default()
    };

    for kind in [
        WorkflowKind::Effect,
        WorkflowKind::Duck,
        WorkflowKind::Section,
        WorkflowKind::Channel,
        WorkflowKind::Send,
        WorkflowKind::Instrument,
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
fn place_form_permits_overlapping_shared_instrument_lanes() {
    let mut p = Project::demo();
    let presets = PresetCatalog::empty();

    // Add a second lane sharing instrument 1 (`Saw`): placing node 9 (`Moving`) on Lane 4 at
    // bar 1 overlaps Lane 1 (also instrument 1) across bars 1..3 — cross-lane shared instrument is valid.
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
