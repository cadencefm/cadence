//! Material submissions enter through the session's authoring decision.
use super::App;
use crate::controller::dispatch::authoring::Submission;
use cadence_core::material::Project;

#[test]
fn visit_stage_and_new_inline_inputs_get_distinct_ids_in_one_transaction() {
    use crate::drafts::DraftSubmission;
    use crate::{DeckKind, MaterialEditScope, NodeBody, TransformOp};

    let original = Project::demo();
    let visit = original.instances[0].id;
    let source = original.lanes[0].placements[0].node;
    let mut app = App::new_in_memory(original.clone(), "inline.json".into()).unwrap();
    app.view(crate::ViewOp::SelectNode { node: source })
        .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.pointer_material(crate::pointer::MaterialOp::SetMaterialEditScope {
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
    app.submit_sheet(Submission::Material(submission)).unwrap();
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
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &original);
}

#[test]
fn commit_authoring_wraps_control_with_inline_side_curve_and_variation_atomically() {
    use crate::drafts::{Draft, DraftOutcome};
    use crate::{ChainSite, KeyCode, KeyEvent, KeyModifiers, NodeBody, TransformOp};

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
    app.submit_sheet(Submission::Material(sub)).unwrap();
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
    app.author(crate::HistoryStep::Undo).unwrap();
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
    app.submit_sheet(Submission::Material(var_sub)).unwrap();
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

#[test]
fn non_mutating_and_live_operations_preserve_active_preset_preview_and_write_and_cue_keeps_status()
{
    use crate::controller::dispatch::SelectionEdit;
    use crate::{
        BypassTarget, HandGesture, HistoryStep, ParamOp, RackOp, RackRef, StudioCommand,
        SwitchIntent,
    };
    use cadence_core::mixer::EffectKindTag;
    use cadence_core::params::{ConductorSlotParam, ParamRef};

    let mut project = Project::demo();
    // Drive Song::Tempo with an existing normalized Values node so HandGesture::Position
    // on Song::Tempo resolves to Change::Live.
    let curve_id = project
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                cadence_core::material::NodeBody::Values {
                    unit: cadence_core::material::ValueUnit::Normalized,
                    ..
                }
            )
        })
        .expect("demo has normalized Values curve")
        .id;
    let tempo_target = ParamRef::Song {
        slot: ConductorSlotParam::Tempo,
    };
    let next_id = project.max_id() + 1;
    project
        .modulations
        .push(cadence_core::material::Modulation {
            id: next_id,
            name: "Tempo Drive".into(),
            target: tempo_target,
            node: curve_id,
        });
    let mut app = App::new_in_memory(project, "preview-preserve.json".into()).unwrap();
    // Add a Master Filter so StudioCommand::SaveFilterGroove has a valid target.
    app.author(RackOp::AddEffect {
        rack: RackRef::Master,
        kind: EffectKindTag::Filter,
    })
    .unwrap();
    let filter_id = app
        .document()
        .authored_project()
        .master
        .chain
        .last()
        .unwrap()
        .id;
    // Bind the Filter's envelope to `curve_id` so SaveFilterGroove has an exportable curve source.
    let cadence_core::mixer::EffectKind::Filter(mut fp) = app
        .document()
        .authored_project()
        .device(filter_id)
        .unwrap()
        .1
        .kind
    else {
        panic!("expected Filter");
    };
    fp.env_node_id = Some(curve_id);
    app.author(crate::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::UpdateEffect {
            device: filter_id,
            name: None,
            bypassed: None,
            kind: Some(cadence_core::mixer::EffectKind::Filter(fp)),
        },
    })
    .unwrap();
    let rack_id = app.document().authored_project().lanes[0].rack;
    let non_bypassable = app
        .document()
        .authored_project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .modules()
        .iter()
        .find(|m| !m.kind.tag().is_bypassable())
        .expect("voice patch has a non-bypassable module")
        .id;
    let zone_id = app
        .document()
        .authored_project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .id();

    // 1. Open PresetBrowser and preview an alternate preset.
    app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
        .unwrap();
    app.studio(StudioCommand::BrowsePresets(Some(rack_id)))
        .unwrap();
    app.press_key("Down").unwrap();
    assert!(app.document().preview_active());
    assert!(app.editor().overlays().is_preview_browser());

    // Copy must preserve active preview.
    let _ = app.studio(StudioCommand::Copy);
    assert!(
        app.document().preview_active(),
        "Copy must preserve active preview"
    );

    // HandGesture on a driven parameter resolves to Change::Live and preserves active preview.
    app.author(ParamOp::Hand(HandGesture::Position(tempo_target, 0.5)))
        .unwrap();
    assert!(
        app.document().preview_active(),
        "Change::Live ride must preserve active preview"
    );

    // Non-bypassable module RackOp::Bypass falls back to live MuteRack and preserves preview.
    app.author(RackOp::Bypass(
        BypassTarget::Module {
            rack: rack_id,
            zone: zone_id,
            module: non_bypassable,
        },
        SwitchIntent::Toggle,
    ))
    .unwrap();
    assert!(
        app.document().preview_active(),
        "non-bypassable RackOp::Bypass -> MuteRack must preserve active preview"
    );

    // Opening SaveFilterGroove prompt outside GrooveBrowser must preserve PresetBrowser preview.
    app.save_groove(Some(filter_id)).unwrap();
    assert!(
        app.document().preview_active(),
        "opening SaveFilterGroove prompt must preserve active PresetBrowser preview"
    );
    app.press_key("Esc").unwrap(); // close ValueInput
    assert!(app.document().preview_active());

    // Redo on an empty redo stack preserves active preview.
    app.author(HistoryStep::Redo).unwrap();
    assert!(
        app.document().preview_active(),
        "empty Redo must preserve active preview"
    );
    app.press_key("Esc").unwrap(); // close PresetBrowser
    assert!(!app.document().preview_active());

    // 2. WriteAndCue (CreatePlacement) preserves the creation status message instead of "Cued ...".
    app.apply_selection_edit(SelectionEdit::AddLane).unwrap();
    let lane_id = app.document().authored_project().lanes.last().unwrap().id;
    app.apply_selection_edit(SelectionEdit::CreatePlacement {
        lane: lane_id,
        step: 16,
    })
    .unwrap();
    assert!(
        app.status().starts_with("Created '"),
        "WriteAndCue must preserve creation status, got: {}",
        app.status()
    );
}

#[test]
fn from_here_forks_multi_edit_material_batches_and_stays_armed_across_non_material_edits() {
    use crate::controller::dispatch::SelectionEdit;
    use crate::{HandGesture, LiveOp, ParamOp};
    use cadence_core::material::{Node, NodeBody, Placement, TransformOp};
    use cadence_core::music::NoteEvent;
    use cadence_core::params::{NodeParam, ParamRef};
    use cadence_core::rack::ModuleParam;

    let mut project = Project::demo();
    let lane_id = project.lanes[0].id;
    let rack_id = project.lanes[0].rack;
    let motif_id = project.max_id() + 1;
    let fold_id = motif_id + 1;
    let place_id = fold_id + 1;
    project.nodes.push(Node::named(
        motif_id,
        "FromHereMotif",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                NoteEvent::midi(0, 60),
                NoteEvent::midi(4, 64),
                NoteEvent::midi(8, 67),
            ],
        },
    ));
    project.nodes.push(Node::named(
        fold_id,
        "FromHereFold",
        NodeBody::Apply {
            op: TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 84,
            },
            main: motif_id,
            side: Vec::new(),
            bypassed: false,
        },
    ));
    project.lanes[0].placements = vec![Placement::new(place_id, fold_id, 0, 32)];
    project.sections.clear();
    project.instances.clear();

    let mut app = App::new_in_memory(project, "from-here-multi.json".into()).unwrap();
    app.view(crate::Cursor::Score(Some(lane_id), 16)).unwrap();
    app.view(crate::ViewOp::SelectNode { node: fold_id })
        .unwrap();

    // 1. Non-material edit while from_here is armed must NOT silently disarm from_here.
    app.live(LiveOp::ArmFromHere).unwrap();
    assert!(app.playback().is_from_here_armed());
    let zone_id = app
        .document()
        .authored_project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .id();
    let vco_id = app
        .document()
        .authored_project()
        .voice_patch(rack_id)
        .unwrap()
        .first_zone()
        .modules()[0]
        .id;
    app.author(ParamOp::SetParam {
        address: ParamRef::Module {
            rack: rack_id,
            zone: zone_id,
            module: vco_id,
            param: ModuleParam::Level,
        },
        value: 0.65,
    })
    .unwrap();
    assert!(
        app.playback().is_from_here_armed(),
        "non-material edit must not silently disarm from_here"
    );

    // 2. Multi-edit HandGesture::Pair on two ParamRef::Node parameters forks cleanly from bar 2.
    app.author(ParamOp::Hand(HandGesture::Pair(
        (
            ParamRef::Node {
                node: fold_id,
                param: NodeParam::RangeLow,
            },
            0.35,
        ),
        (
            ParamRef::Node {
                node: fold_id,
                param: NodeParam::RangeHigh,
            },
            0.75,
        ),
    )))
    .unwrap();
    assert!(
        !app.playback().is_from_here_armed(),
        "multi-edit material Pair must consume from_here"
    );
    let placements = &app
        .document()
        .authored_project()
        .lane(lane_id)
        .unwrap()
        .placements;
    assert_eq!(
        placements.len(),
        2,
        "straddling placement must split at bar 2"
    );
    assert_eq!(
        placements[0].node, fold_id,
        "bar 1 must stay on original fold"
    );
    let forked_pair = placements[1].node;
    assert_ne!(forked_pair, fold_id, "bar 2 must play forked fold");
    let NodeBody::Apply {
        op:
            TransformOp::RangeFold {
                low_midi: orig_lo,
                high_midi: orig_hi,
            },
        ..
    } = app
        .document()
        .authored_project()
        .node(fold_id)
        .unwrap()
        .body
    else {
        panic!("expected RangeFold");
    };
    let NodeBody::Apply {
        op:
            TransformOp::RangeFold {
                low_midi: fork_lo,
                high_midi: fork_hi,
            },
        ..
    } = app
        .document()
        .authored_project()
        .node(forked_pair)
        .unwrap()
        .body
    else {
        panic!("expected RangeFold");
    };
    assert_eq!(
        (orig_lo, orig_hi),
        (36, 84),
        "bar 1 fold must stay untouched"
    );
    assert_ne!(
        (fork_lo, fork_hi),
        (36, 84),
        "bar 2 fork must carry paired edits"
    );

    // 3. Multi-note delete across 2 steps with from_here armed forks cleanly instead of mutating earlier bars.
    app.author(crate::HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document()
            .authored_project()
            .lane(lane_id)
            .unwrap()
            .placements
            .len(),
        1
    );
    app.view(crate::Cursor::Score(Some(lane_id), 16)).unwrap();
    app.view(crate::ViewOp::SelectNode { node: motif_id })
        .unwrap();
    app.pointer_material(crate::pointer::MaterialOp::MarqueeSelectPatternNotes {
        start_step: 0,
        end_step: 4,
        min_midi: 58,
        max_midi: 66,
    })
    .unwrap();
    app.live(LiveOp::ArmFromHere).unwrap();
    app.apply_selection_edit(SelectionEdit::DeleteMaterial)
        .unwrap();
    assert!(
        !app.playback().is_from_here_armed(),
        "multi-note DeleteMaterial must consume from_here"
    );
    let placements = &app
        .document()
        .authored_project()
        .lane(lane_id)
        .unwrap()
        .placements;
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0].node, fold_id);
    let forked_head = placements[1].node;
    assert_ne!(forked_head, fold_id);
    let forked_del = app
        .document()
        .authored_project()
        .node(forked_head)
        .unwrap()
        .body
        .main_source()
        .expect("forked fold points to forked motif");
    assert_ne!(forked_del, motif_id);
    let NodeBody::Notes {
        events: orig_after, ..
    } = &app
        .document()
        .authored_project()
        .node(motif_id)
        .unwrap()
        .body
    else {
        panic!("expected Notes");
    };
    let NodeBody::Notes {
        events: fork_after, ..
    } = &app
        .document()
        .authored_project()
        .node(forked_del)
        .unwrap()
        .body
    else {
        panic!("expected Notes");
    };
    assert_eq!(orig_after.len(), 3, "bar 1 notes must stay untouched");
    assert_eq!(
        fork_after.len(),
        1,
        "bar 2 fork must have both selected notes deleted"
    );
}

#[test]
fn paired_node_drags_coalesce_across_localization_and_midi_cc_rec_matches_ui_companions() {
    use crate::{
        DeckKind, HandGesture, HardwareOp, HistoryStep, LiveOp, MaterialEditScope, ParamOp, RackOp,
        RackRef,
    };
    use cadence_core::material::Modulation;
    use cadence_core::midi_map::{MidiMapping, MidiSource, MidiTarget, MidiValueMode};
    use cadence_core::mixer::{EffectKind, EffectKindTag, EffectParam};
    use cadence_core::params::{ConductorSlotParam, NodeParam, ParamRef};
    use cadence_core::rack::{ModuleKind, ModuleParam, RackPatch, SampleLoopMode};
    use cadence_core::runtime::{MidiInputEvent, MidiMessage};

    // 1. Paired node drag coalesces across visit localization into 1 undo step.
    let mut original = Project::demo();
    let visit = original.instances[0].id;
    let base_source = original.lanes[0].placements[0].node;
    let fold_stage = original.max_id() + 1;
    original.nodes.push(cadence_core::material::Node::named(
        fold_stage,
        "VisitFold",
        cadence_core::material::NodeBody::Apply {
            op: cadence_core::material::TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 84,
            },
            main: base_source,
            side: Vec::new(),
            bypassed: false,
        },
    ));
    original.lanes[0].placements[0].node = fold_stage;
    let mut app = App::new_in_memory(original.clone(), "pair-coalesce.json".into()).unwrap();
    app.view(crate::ViewOp::SelectNode { node: fold_stage })
        .unwrap();
    let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
    app.pointer_material(crate::pointer::MaterialOp::SetMaterialEditScope {
        tile,
        scope: MaterialEditScope::ThisVisit(visit),
    })
    .unwrap();
    let before = app.document().authored_project().clone();
    app.begin_drag();
    app.author(ParamOp::Hand(HandGesture::Pair(
        (
            ParamRef::Node {
                node: fold_stage,
                param: NodeParam::RangeLow,
            },
            0.3,
        ),
        (
            ParamRef::Node {
                node: fold_stage,
                param: NodeParam::RangeHigh,
            },
            0.7,
        ),
    )))
    .unwrap();
    let localized = app.document().authored_project().instances[0].node_overrides[0].1;
    // Second drag frame targets the localized fork — must coalesce with frame 1 into 1 undo step.
    app.author(ParamOp::Hand(HandGesture::Pair(
        (
            ParamRef::Node {
                node: localized,
                param: NodeParam::RangeLow,
            },
            0.35,
        ),
        (
            ParamRef::Node {
                node: localized,
                param: NodeParam::RangeHigh,
            },
            0.8,
        ),
    )))
    .unwrap();
    app.end_drag();
    app.author(HistoryStep::Undo).unwrap();
    assert_eq!(
        app.document().authored_project(),
        &before,
        "paired node drag across visit localization must collapse into 1 undo step"
    );

    // 2. Parameters::pair enforces param_is_disabled_in_ui on unloaded sampler and keeps
    //    LoopMode companion LoopEnd when LoopEnd is driven (Ride).
    let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
    let samples = vec![0.25_f32; 4096];
    let wav = cadence_core::sampler::encode_wav_with_metadata_bytes(
        &samples,
        None,
        48_000,
        &cadence_core::sampler::SampleMetadata::default(),
    )
    .unwrap();
    io.insert_file("/virtual/tone.wav", wav);

    let mut proj = Project::demo();
    let unloaded_rack = proj.max_id() + 1;
    proj.racks.push(cadence_core::mixer::Rack::voice(
        unloaded_rack,
        "EmptySampler",
        RackPatch::default_sampler(),
    ));
    let loaded_rack = unloaded_rack + 1;
    let mut loaded_patch = RackPatch::default_sampler();
    loaded_patch
        .try_edit_zone_at(0, |z| {
            z.update_first_sampler(|smp| {
                smp.path = Some("tone.wav".into());
                smp.sample_start = 0;
                smp.sample_end = 4096;
                smp.loop_mode = SampleLoopMode::Off;
                smp.loop_start = 0;
                smp.loop_end = 0;
            })
        })
        .unwrap();
    proj.racks.push(cadence_core::mixer::Rack::voice(
        loaded_rack,
        "LoadedSampler",
        loaded_patch,
    ));
    let curve_id = proj
        .nodes
        .iter()
        .find(|n| {
            matches!(
                n.body,
                cadence_core::material::NodeBody::Values {
                    unit: cadence_core::material::ValueUnit::Normalized,
                    ..
                }
            )
        })
        .unwrap()
        .id;
    let loaded_zone = proj.voice_patch(loaded_rack).unwrap().first_zone().id();
    let loaded_mod = proj
        .voice_patch(loaded_rack)
        .unwrap()
        .first_zone()
        .modules()[0]
        .id;
    let loop_end_addr = ParamRef::Module {
        rack: loaded_rack,
        zone: loaded_zone,
        module: loaded_mod,
        param: ModuleParam::LoopEnd,
    };
    let loop_mode_addr = ParamRef::Module {
        rack: loaded_rack,
        zone: loaded_zone,
        module: loaded_mod,
        param: ModuleParam::LoopMode,
    };
    let mod_id = proj.max_id() + 1;
    proj.modulations.push(Modulation {
        id: mod_id,
        name: "LoopEnd Drive".into(),
        target: loop_end_addr,
        node: curve_id,
    });
    let mut app = App::new_with_host_io(proj, "/virtual/song.json".into(), io).unwrap();

    // Unloaded sampler pair -> Notice (not Err).
    let empty_zone = app
        .document()
        .authored_project()
        .voice_patch(unloaded_rack)
        .unwrap()
        .first_zone()
        .id();
    let empty_mod = app
        .document()
        .authored_project()
        .voice_patch(unloaded_rack)
        .unwrap()
        .first_zone()
        .modules()[0]
        .id;
    app.author(ParamOp::Hand(HandGesture::Pair(
        (
            ParamRef::Module {
                rack: unloaded_rack,
                zone: empty_zone,
                module: empty_mod,
                param: ModuleParam::LoopStart,
            },
            0.2,
        ),
        (
            ParamRef::Module {
                rack: unloaded_rack,
                zone: empty_zone,
                module: empty_mod,
                param: ModuleParam::LoopEnd,
            },
            0.8,
        ),
    )))
    .unwrap();
    assert!(
        app.status().contains("No sample loaded"),
        "pair on unloaded sampler must emit disabled notice, got: {}",
        app.status()
    );

    // Written LoopMode=Forward paired with driven (Ride) LoopEnd must preserve LoopMode's
    // inferred companion LoopEnd (> 0) instead of dropping it!
    app.author(ParamOp::Hand(HandGesture::Pair(
        (loop_mode_addr, 0.5),
        (loop_end_addr, 0.75),
    )))
    .unwrap();
    let ModuleKind::Sampler(smp) = &app
        .document()
        .authored_project()
        .voice_patch(loaded_rack)
        .unwrap()
        .first_zone()
        .modules()[0]
        .kind
    else {
        panic!("expected Sampler");
    };
    assert_eq!(smp.loop_mode, SampleLoopMode::Forward);
    assert!(
        smp.loop_end > smp.loop_start,
        "LoopMode companion LoopEnd must be preserved when LoopEnd axis is a live Ride"
    );

    // 3. MIDI CC recording of LoopMode, EnvPattern, and Song::Feel applies identical companion edits as UI.
    app.author(RackOp::AddEffect {
        rack: RackRef::Master,
        kind: EffectKindTag::Filter,
    })
    .unwrap();
    let filter_id = app
        .document()
        .authored_project()
        .master
        .chain
        .last()
        .unwrap()
        .id;
    // Bind Filter to a node env_node_id first so EnvPattern CC recording proves it clears env_node_id.
    let EffectKind::Filter(mut fp) = app
        .document()
        .authored_project()
        .device(filter_id)
        .unwrap()
        .1
        .kind
    else {
        panic!("expected Filter");
    };
    fp.env_node_id = Some(curve_id);
    app.author(crate::MaterialEdit::Edit {
        edit: cadence_core::material::Edit::UpdateEffect {
            device: filter_id,
            name: None,
            bypassed: None,
            kind: Some(EffectKind::Filter(fp)),
        },
    })
    .unwrap();
    // Reset Song::Feel to non-zero and LoopMode back to Off/0/0.
    let feel_addr = ParamRef::Song {
        slot: ConductorSlotParam::Feel,
    };
    app.author(ParamOp::SetParam {
        address: feel_addr,
        value: 0.4,
    })
    .unwrap();
    app.author(ParamOp::SetParam {
        address: loop_mode_addr,
        value: 0.0,
    })
    .unwrap();
    let env_pattern_addr = ParamRef::Effect {
        device: filter_id,
        param: EffectParam::EnvPattern,
    };
    // Configure custom MIDI mappings for CC 20 (LoopMode), CC 21 (EnvPattern), CC 22 (Song::Feel).
    let mut cfg = app.config().clone();
    cfg.midi_pickup = false;
    cfg.midi_mappings.push(MidiMapping::new(
        901,
        MidiSource::Cc {
            channel: Some(0),
            cc: 20,
        },
        MidiValueMode::Absolute,
        MidiTarget::Param {
            address: loop_mode_addr,
        },
    ));
    cfg.midi_mappings.push(MidiMapping::new(
        902,
        MidiSource::Cc {
            channel: Some(0),
            cc: 21,
        },
        MidiValueMode::Absolute,
        MidiTarget::Param {
            address: env_pattern_addr,
        },
    ));
    cfg.midi_mappings.push(MidiMapping::new(
        903,
        MidiSource::Cc {
            channel: Some(0),
            cc: 22,
        },
        MidiValueMode::Absolute,
        MidiTarget::Param { address: feel_addr },
    ));
    app.apply_config(cfg).unwrap();
    app.live(LiveOp::Play { playing: true }).unwrap();
    app.toggle_midi_record().unwrap();
    assert!(app.midi().recording());

    let cc_event = |controller: u8, value: u8| {
        HardwareOp::Midi(MidiInputEvent::Message(MidiMessage::Control {
            channel: 0,
            controller,
            value,
        }))
    };

    // Record CC 20 -> LoopMode = Forward must also initialize loop_end > loop_start via param_edits!
    // Reset loop_start/loop_end to 0 first so companion edit is observable.
    let loop_start_addr = ParamRef::Module {
        rack: loaded_rack,
        zone: loaded_zone,
        module: loaded_mod,
        param: ModuleParam::LoopStart,
    };
    app.author(ParamOp::SetParam {
        address: loop_start_addr,
        value: 0.0,
    })
    .unwrap();
    app.author(ParamOp::SetParam {
        address: loop_end_addr,
        value: 0.0,
    })
    .unwrap();
    app.hardware(cc_event(20, 64)).unwrap();
    let ModuleKind::Sampler(after_smp) = &app
        .document()
        .authored_project()
        .voice_patch(loaded_rack)
        .unwrap()
        .first_zone()
        .modules()[0]
        .kind
    else {
        panic!("expected Sampler");
    };
    assert_eq!(after_smp.loop_mode, SampleLoopMode::Forward);
    assert!(
        after_smp.loop_end > after_smp.loop_start,
        "MIDI CC recording of LoopMode must apply companion LoopEnd edit via param_edits"
    );

    // Record CC 21 -> EnvPattern must clear env_node_id!
    app.hardware(cc_event(21, 20)).unwrap();
    let EffectKind::Filter(after_fp) = app
        .document()
        .authored_project()
        .device(filter_id)
        .unwrap()
        .1
        .kind
    else {
        panic!("expected Filter");
    };
    assert_eq!(
        after_fp.env_node_id, None,
        "MIDI CC recording of EnvPattern must clear env_node_id via param_edits"
    );

    // Record CC 22 = 0 -> Song::Feel must become None (straight) via param_edits!
    app.hardware(cc_event(22, 0)).unwrap();
    assert_eq!(
        app.document().authored_project().feel,
        None,
        "MIDI CC recording of Song::Feel = 0 must clear feel to None via param_edits"
    );
}

#[test]
fn failed_duplicate_and_macro_drag_preserve_selection_and_submit_sheet_stops_audition_cleanly() {
    use crate::{RadialCommand, ScoreEdit, StudioCommand, WorkflowKind};
    use cadence_core::material::Item;

    // 1. Failed DuplicatePlacement (targeting a silence block) must leave selection unchanged.
    let mut app = App::new_in_memory(Project::demo(), "rollback-hygiene.json".into()).unwrap();
    let lane_id = app.document().authored_project().lanes[0].id;
    let sec_id = app.document().authored_project().sections[0].id;
    let inst_start = app.document().authored_project().instances[0].start_step;
    app.author(ScoreEdit::SilenceLane {
        lane: lane_id,
        start_step: inst_start,
        length_steps: 16,
        section: Some(sec_id),
        instance: None,
    })
    .unwrap();
    let silence_id = app
        .document()
        .authored_project()
        .section(sec_id)
        .unwrap()
        .items
        .iter()
        .find_map(|item| match item {
            Item::Silence { id, .. } => Some(*id),
            _ => None,
        })
        .expect("section has silence block");
    let before_selection = app.editor().workspace().selection();
    let err = app.execute_radial(RadialCommand::DuplicatePlacement {
        lane_id,
        placement_id: silence_id,
        start_step: inst_start,
    });
    assert!(err.is_err(), "duplicating a silence block must fail");
    assert_eq!(
        app.editor().workspace().selection(),
        before_selection,
        "failed DuplicatePlacement must leave selection unchanged"
    );

    // 2. Failed DragOutcome::MacroPosition (NaN) must leave cursor unchanged.
    let before_macro = app.editor().workspace().macros().slot();
    let drag_err = app.pointer_drag(crate::pointer::DragOp::SetMacroValue {
        index: (before_macro + 1) % 8,
        value: f32::NAN,
    });
    assert!(drag_err.is_err(), "NaN macro drag must fail");
    assert_eq!(
        app.editor().workspace().macros().slot(),
        before_macro,
        "failed MacroPosition drag must leave macro cursor unchanged"
    );

    // 3. submit_sheet while auditioning closes the sheet, commits, stops audition non-fallibly,
    //    and preserves the committed creation status message.
    let rack_id = app.document().authored_project().lanes[0].rack;
    app.studio(StudioCommand::OpenRack(crate::RackRef::Rack(rack_id)))
        .unwrap();
    app.press_key("a").unwrap();
    assert!(app.playback().is_any_auditioning());
    app.studio(StudioCommand::Workflow(WorkflowKind::Lane))
        .unwrap();
    let lanes_before = app.document().authored_project().lanes.len();
    app.press_key("Ctrl+Enter").unwrap();
    assert_eq!(
        app.document().authored_project().lanes.len(),
        lanes_before + 1
    );
    assert!(app.editor().overlays().properties().is_none());
    assert!(!app.playback().is_any_auditioning());
    assert!(
        app.status().contains("Created lane"),
        "submit_sheet must preserve commit status instead of clobbering with Stopped audition, got: {}",
        app.status()
    );
}
