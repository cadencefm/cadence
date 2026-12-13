//! Integration tests for `ContextMode` (`Follow`/`Own`/`Instance`), section conductor
//! overrides (`tempo`, `feel`, `values`, instance overrides), `from-here` across Song + Section +
//! Instance sheets, and live values riding on Sound & Score `ParamRef`es with `KeepLiveValue`
//! (`flatten: false` vs `flatten: true`) and `KeepAllLiveValues`.
use super::common::{demo_app, empty_app, snap_view};
use cadence_app::workflow::SoundChoice;
use cadence_app::ChainSite;
use cadence_app::StudioCommand;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material::{
    ConductorSlots, ContextMode, Edit, Item, Key, NodeBody, PhaseMode, Placement, TransformOp,
    ValuePoint, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::{OutParam, RackRef, RackRole};
use cadence_core::music::{pitch_midi, NoteEvent};
use cadence_core::params::{
    ConductorSlotParam, InstrumentParam, NodeParam, ParamRef, ValueMode, VoiceSlotParam,
};
use cadence_core::rack::RackTemplate;

#[test]
fn context_modes_follow_own_and_instance_plus_section_tempo_feel_and_values() {
    let mut app = empty_app();
    // Song defaults: BPM 120, key C major (root 60).
    let major = vec![0, 2, 4, 5, 7, 9, 11];
    app.author(cadence_app::ScoreEdit::SetTempo { bpm: 120.0 })
        .unwrap();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 60,
        scale: major.clone(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 12 })
        .unwrap();

    // Three lanes playing a degree-1 note on every bar (step 0 of a 16-step Notes node).
    app.author(cadence_app::RackOp::CreateRack {
        name: "Keys".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;

    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "FollowLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let follow_lane = app.document().project().lanes[0].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "OwnLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let own_lane = app.document().project().lanes[1].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "AnchorLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let anchor_lane = app.document().project().lanes[2].id;

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("RootHit".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(1, 1)],
        },
    })
    .unwrap();
    let root_node = app.editor().workspace().selection().node().unwrap();

    // Section A: 4 bars (64 steps), placed at bar 1 (step 0) and bar 9 (step 128).
    // Key = E major (root 64), tempo = 148 BPM, feel = 0.25.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "SecA".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    let sec_a = app.document().project().sections[0].id;
    let inst_a1 = app.document().project().instances[0].id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: sec_a,
        start_step: 128,
    })
    .unwrap();
    let inst_a2 = app.document().project().instances[1].id;

    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: sec_a,
        key: Some(Key {
            root_midi: 64,
            scale: major.clone(),
        }),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetSectionTempo {
        section: sec_a,
        bpm: Some(148.0),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetSectionFeel {
        section: sec_a,
        amount: Some(0.25),
    })
    .unwrap();

    // Section B: 4 bars (64 steps) at bar 5 (step 64), key = G major (root 67).
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "SecB".into(),
        start_step: 64,
        length_steps: 64,
    })
    .unwrap();
    let sec_b = app.document().project().sections[1].id;
    let inst_b = app.document().project().instances[2].id;
    app.author(cadence_app::ScoreEdit::SetSectionKey {
        section: sec_b,
        key: Some(Key {
            root_midi: 67,
            scale: major.clone(),
        }),
    })
    .unwrap();

    // 1. `ContextMode::Follow` spans bars 1..9 (steps 0..128) across SecA -> SecB.
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: follow_lane,
        node: root_node,
        start_step: 0,
        length_steps: 128,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();

    // 2. `ContextMode::Own` inside SecA with a tail extending into SecB (steps 0..80 relative to SecA).
    let mut sec_a_updated = app.document().project().section(sec_a).unwrap().clone();
    let mut own_pl = Placement::new(9001, root_node, 0, 80);
    own_pl.context = ContextMode::Own;
    sec_a_updated.items.push(Item::Play {
        lane: own_lane,
        placement: own_pl,
    });
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutSection {
            section: sec_a_updated,
        },
    })
    .unwrap();

    // 3. `ContextMode::Instance(inst_b)` placed at step 0 (inside SecA) yet anchored to inst_b (G major)!
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: anchor_lane,
        node: root_node,
        start_step: 0,
        length_steps: 16,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Instance(inst_b),
        voice: VoiceSlots::default(),
    })
    .unwrap();

    // 4. `SetSectionValue` pins rack output gain across all instances of SecA,
    //    while `SetInstanceValue` overrides ONLY inst_a2.
    let gain_addr = ParamRef::Out {
        rack: RackRef::Rack(rack_id),
        param: OutParam::Gain,
    };
    app.author(cadence_app::ScoreEdit::SetSectionValue {
        section: sec_a,
        address: gain_addr,
        value: Some(0.40),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetInstanceValue {
        instance: inst_a2,
        address: gain_addr,
        value: Some(0.90),
    })
    .unwrap();
    // Instance conductor override on inst_a2 changes its tempo to 160 BPM while inst_a1 stays 148 BPM.
    app.author(cadence_app::ScoreEdit::SetInstanceConductor {
        instance: inst_a2,
        conductor: ConductorSlots {
            tempo: Some(160.0),
            ..ConductorSlots::default()
        },
    })
    .unwrap();

    let compiled = app.document().compiled();
    let lane_event_midi = |lane: u64, step: u64| {
        compiled
            .step_events(step)
            .iter()
            .find(|ev| ev.lane_id == Some(lane))
            .unwrap_or_else(|| panic!("expected event on lane {lane} at step {step}"))
            .midi
    };
    let lane_event_offset = |lane: u64, step: u64| {
        compiled
            .step_events(step)
            .iter()
            .find(|ev| ev.lane_id == Some(lane))
            .unwrap_or_else(|| panic!("expected event on lane {lane} at step {step}"))
            .offset
    };

    // ContextMode::Follow tracks SecA (E=64) at step 0, then SecB (G=67) at step 64.
    assert_eq!(lane_event_midi(follow_lane, 0), 64);
    assert_eq!(lane_event_midi(follow_lane, 64), 67);
    // Odd step 1 in SecA carries SecA's 25% swing feel, while odd step 65 in SecB is straight.
    assert!(
        (lane_event_offset(follow_lane, 1) - 0.25).abs() < 1e-4,
        "SecA feel 0.25 must swing odd step 1"
    );
    assert!(lane_event_offset(follow_lane, 65).abs() < 1e-4);

    // ContextMode::Own keeps SecA's key (E=64) even on its tail at step 64 inside SecB!
    assert_eq!(lane_event_midi(own_lane, 0), 64);
    assert_eq!(
        lane_event_midi(own_lane, 64),
        64,
        "ContextMode::Own tail inside SecB must keep SecA's key"
    );

    // ContextMode::Instance(inst_b) resolves G=67 even at step 0 inside SecA!
    assert_eq!(
        lane_event_midi(anchor_lane, 0),
        67,
        "ContextMode::Instance(inst_b) must resolve inst_b's key at step 0"
    );

    // Tempo across instances: SecA inst_a1 -> 148, SecB -> song 120, SecA inst_a2 -> 160.
    assert!((compiled.bpm_at(0) - 148.0).abs() < 1e-6);
    assert!((compiled.bpm_at(64) - 120.0).abs() < 1e-6);
    assert!((compiled.bpm_at(128) - 160.0).abs() < 1e-6);

    // Section values vs instance values on Rack Output Gain lane:
    let gain_lane = compiled
        .mixer
        .automations
        .iter()
        .find(|l| {
            l.target
                == cadence_core::mixer::MixerParamTarget::Out {
                    rack: RackRef::Rack(rack_id),
                    param: OutParam::Gain,
                }
        })
        .expect("compiled rack gain automation lane from section/instance values");
    let norm_40 = OutParam::Gain.normalize(0.40);
    let norm_90 = OutParam::Gain.normalize(0.90);
    let norm_song =
        OutParam::Gain.normalize(app.document().project().rack(rack_id).unwrap().out().gain());
    let gain_at = |auto: &cadence_core::mixer::MixerAutomation, step: u32| {
        auto.points
            .iter()
            .find(|p| p.step == step)
            .unwrap_or_else(|| panic!("missing breakpoint at step {step}"))
            .value
    };
    assert!((gain_at(gain_lane, 0) - norm_40).abs() < 1e-3);
    assert!((gain_at(gain_lane, 64) - norm_song).abs() < 1e-3);
    assert!((gain_at(gain_lane, 128) - norm_90).abs() < 1e-3);

    // Clearing instance value reverts inst_a2 back to SecA's pinned 0.40.
    app.author(cadence_app::ScoreEdit::SetInstanceValue {
        instance: inst_a2,
        address: gain_addr,
        value: None,
    })
    .unwrap();
    let gain_lane_after = app
        .document()
        .compiled()
        .mixer
        .automations
        .iter()
        .find(|l| {
            l.target
                == cadence_core::mixer::MixerParamTarget::Out {
                    rack: RackRef::Rack(rack_id),
                    param: OutParam::Gain,
                }
        })
        .unwrap();
    assert!((gain_at(gain_lane_after, 128) - norm_40).abs() < 1e-3);
    assert!(app.document().project().instance(inst_a1).is_some());
}

#[test]
fn from_here_rewrites_song_section_and_instance_sheets_and_undoes_atomically() {
    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 12 })
        .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "Synth".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "SongLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let song_lane = app.document().project().lanes[0].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "SecLane".into(),
        rack: rack_id,
    })
    .unwrap();
    let sec_lane = app.document().project().lanes[1].id;

    // Shared motif playing degree 1 on step 0 of every bar.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("SharedMotif".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let motif_id = app.editor().workspace().selection().node().unwrap();

    // 1. Song-sheet placement on SongLane straddling bar 3 (bars 1..5 -> steps 0..64).
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: song_lane,
        node: motif_id,
        start_step: 0,
        length_steps: 64,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();

    // 2. Section "Hook" (2 bars = 32 steps) placed BOTH before bar 3 (step 0) AND after bar 3 (step 96).
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Hook".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let hook_sec = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: hook_sec,
        start_step: 96,
    })
    .unwrap();
    let hook_inst_late = app.document().project().instances[1].id;

    // Put SharedMotif inside Hook on SecLane.
    let mut hook = app.document().project().section(hook_sec).unwrap().clone();
    hook.items.push(Item::Play {
        lane: sec_lane,
        placement: Placement::new(9101, motif_id, 0, 32),
    });
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutSection { section: hook },
    })
    .unwrap();

    // 3. Section "Outro" (2 bars = 32 steps) placed ONLY after bar 3 (step 128), playing SharedMotif.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Outro".into(),
        start_step: 128,
        length_steps: 32,
    })
    .unwrap();
    let outro_sec = app.document().project().sections[1].id;
    let mut outro = app.document().project().section(outro_sec).unwrap().clone();
    outro.items.push(Item::Play {
        lane: sec_lane,
        placement: Placement::new(9102, motif_id, 0, 32),
    });
    app.author(cadence_app::MaterialEdit::Edit {
        edit: Edit::PutSection { section: outro },
    })
    .unwrap();

    let snapshot_before = app.document().project().clone();
    let orig_midi = pitch_midi(
        app.document().project().root_midi,
        &app.document().project().scale,
        1,
        0,
        0,
    );
    let edited_midi = pitch_midi(
        app.document().project().root_midi,
        &app.document().project().scale,
        5,
        0,
        0,
    );

    // Position Arrange cursor at bar 3 (step 32), arm `from_here`, and edit SharedMotif step 0 -> degree 5.
    app.view(cadence_app::Cursor::Score(None, 32)).unwrap();
    app.live(cadence_app::LiveOp::ArmFromHere).unwrap();
    app.author(cadence_app::MaterialEdit::SetNote {
        node: motif_id,
        step: 0,
        events: vec![NoteEvent::degree(0, 5)],
    })
    .unwrap();

    assert!(
        !app.playback().is_from_here_armed(),
        "from_here must disarm after commit"
    );
    let forked_id = app.editor().workspace().selection().node().unwrap();
    assert_ne!(forked_id, motif_id);

    // Original node is untouched; forked node carries degree 5.
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(motif_id), cadence_app::EditScope::Definition, 0)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(1)
    );
    assert_eq!(
        app.editor()
            .workspace()
            .material_context(app.document().project())
            .value_of(Some(forked_id), cadence_app::EditScope::Definition, 0)
            .unwrap()
            .notes()
            .unwrap()[0]
            .pitch,
        cadence_core::music::Pitch::degree(5)
    );

    // SongLane straddling placement was split at step 32: head keeps motif_id, tail plays forked_id.
    let song_placements = &app.document().project().lane(song_lane).unwrap().placements;
    assert_eq!(song_placements.len(), 2);
    assert_eq!(song_placements[0].start_step, 0);
    assert_eq!(song_placements[0].length_steps, 32);
    assert_eq!(song_placements[0].node, motif_id);
    assert_eq!(song_placements[1].start_step, 32);
    assert_eq!(song_placements[1].length_steps, 32);
    assert_eq!(song_placements[1].node, forked_id);

    // Outro (placed solely after bar 3) updated its Section.items directly to forked_id.
    assert_eq!(
        app.document().project().section(outro_sec).unwrap().items[0]
            .as_play()
            .unwrap()
            .node,
        forked_id
    );
    // Hook (which has an instance BEFORE bar 3) kept its Section.items on motif_id and created an
    // Instance override on hook_inst_late!
    assert_eq!(
        app.document().project().section(hook_sec).unwrap().items[0]
            .as_play()
            .unwrap()
            .node,
        motif_id
    );
    assert!(app
        .document()
        .project()
        .instance(hook_inst_late)
        .unwrap()
        .overrides
        .iter()
        .any(|item| item.as_play().is_some_and(|p| p.node == forked_id)));

    // Verify compiled MIDI pitches before vs from bar 3 onward across ALL sheets!
    let compiled = app.document().compiled();
    let midi_at = |lane: u64, step: u64| {
        compiled
            .step_events(step)
            .iter()
            .find(|ev| ev.lane_id == Some(lane))
            .unwrap()
            .midi
    };
    assert_eq!(midi_at(song_lane, 0), orig_midi);
    assert_eq!(midi_at(song_lane, 32), edited_midi);
    assert_eq!(midi_at(sec_lane, 0), orig_midi);
    assert_eq!(midi_at(sec_lane, 96), edited_midi);
    assert_eq!(midi_at(sec_lane, 128), edited_midi);

    // Single atomic Undo restores all sheets and removes the forked node.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &snapshot_before);
}

#[test]
fn live_values_on_sound_and_score_addresses_keep_breakpoint_flatten_and_keep_all() {
    let mut app = demo_app();

    // Prepare a Sound address (Synth Cutoff) + Score addresses (Node Transpose, Lane Dynamics, Song Tempo).
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    let cutoff_param = InstrumentParam::parse_for_rack(
        "cutoff",
        app.document().project().voice_patch(rack_id).unwrap(),
        true,
    )
    .unwrap();
    let cutoff_addr = ParamRef::from_voice(rack_id, cutoff_param);

    // Add a Transpose stage onto lane 0's first placement so we have a `ParamRef::Node`.
    let pl0_id = app.document().project().lanes[0].placements[0].id;
    let lane0_id = app.document().project().lanes[0].id;
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(pl0_id),
        transform: TransformOp::Transpose { semitones: 0 },
        side: Vec::new(),
        name: Some("LeadTranspose".into()),
    })
    .unwrap();
    let transpose_node = app.document().project().placement(pl0_id).unwrap().1.node;
    let node_tr_addr = ParamRef::Node {
        node: transpose_node,
        param: NodeParam::Transpose,
    };
    let lane_dyn_addr = ParamRef::Lane {
        lane: lane0_id,
        slot: VoiceSlotParam::Dynamics,
    };
    let tempo_addr = ParamRef::Song {
        slot: ConductorSlotParam::Tempo,
    };

    // Drive `cutoff_addr` with a literal 16-step Values curve.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("CutLfo".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![
                ValuePoint {
                    step: 0,
                    value: 0.20,
                },
                ValuePoint {
                    step: 8,
                    value: 0.40,
                },
            ],
        },
    })
    .unwrap();
    let cut_curve_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "CutMod".into(),
        target: cutoff_addr,
        node: cut_curve_id,
    })
    .unwrap();

    // Drive `node_tr_addr` with a literal 16-step Values curve too.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("TrCurve".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: vec![ValuePoint {
                step: 0,
                value: 0.50,
            }],
        },
    })
    .unwrap();
    let tr_curve_id = app.editor().workspace().selection().node().unwrap();
    app.author(cadence_app::ParamOp::AddModulation {
        name: "TrMod".into(),
        target: node_tr_addr,
        node: tr_curve_id,
    })
    .unwrap();

    // 1. Live values riding on Sound & Score addresses stay ephemeral (revision & Project untouched).
    let rev_before = app.document().revision();
    let proj_before = app.document().project().clone();
    let tempo_norm_150 = ConductorSlotParam::Tempo.normalize(150.0);

    app.live(cadence_app::LiveOp::LiveValue {
        target: cutoff_addr,
        value: Some(0.85),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: tempo_addr,
        value: Some(tempo_norm_150),
    })
    .unwrap();
    assert_eq!(
        app.document().revision(),
        rev_before,
        "LiveValue must not bump revision"
    );
    assert_eq!(
        app.document().project(),
        &proj_before,
        "LiveValue must not mutate Project"
    );
    assert_eq!(
        app.playback().performance().live_value(cutoff_addr),
        Some(0.85)
    );
    assert_eq!(
        app.playback().performance().live_value(tempo_addr),
        Some(tempo_norm_150)
    );
    assert_eq!(snap_view(&app).chrome.live_values, 2);
    assert!(
        (app.document()
            .project()
            .tempo_at(0, app.playback().performance().live_values())
            - 150.0)
            .abs()
            < 0.05,
        "live tempo must be reflected immediately"
    );

    // ReleaseLiveValues restores everything cleanly with zero revision change.
    app.live(cadence_app::LiveOp::ReleaseLiveValues).unwrap();
    assert!(app.playback().performance().live_values().is_empty());
    assert_eq!(app.document().revision(), rev_before);
    assert_eq!(snap_view(&app).chrome.live_values, 0);

    // 2. `KeepLiveValue { flatten: false }` on a driven curve inserts/updates a breakpoint at the
    //    current song step non-destructively (modulation stays intact) and releases the live value.
    app.view(cadence_app::Cursor::Score(None, 4)).unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: cutoff_addr,
        value: Some(0.77),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::KeepLiveValue {
        target: cutoff_addr,
        flatten: false,
    })
    .unwrap();
    assert_eq!(app.playback().performance().live_value(cutoff_addr), None);
    assert!(
        app.document().project().driver(cutoff_addr).is_some(),
        "flatten: false must keep the driving Modulation intact"
    );
    match &app.document().project().node(cut_curve_id).unwrap().body {
        NodeBody::Values { points, .. } => {
            let pt = points
                .iter()
                .find(|p| p.step == 4)
                .expect("breakpoint inserted at step 4");
            assert!((pt.value - 0.77).abs() < 1e-5);
        }
        other => panic!("expected Values curve, got {other:?}"),
    }
    // Single Undo removes the inserted breakpoint cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    match &app.document().project().node(cut_curve_id).unwrap().body {
        NodeBody::Values { points, .. } => {
            assert!(!points.iter().any(|p| p.step == 4));
        }
        other => panic!("expected Values curve, got {other:?}"),
    }

    // 3. `KeepLiveValue { flatten: true }` removes the driving Modulation and writes the constant.
    app.live(cadence_app::LiveOp::LiveValue {
        target: cutoff_addr,
        value: Some(0.60),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::KeepLiveValue {
        target: cutoff_addr,
        flatten: true,
    })
    .unwrap();
    assert_eq!(app.playback().performance().live_value(cutoff_addr), None);
    assert!(
        app.document().project().driver(cutoff_addr).is_none(),
        "flatten: true must remove the driving Modulation"
    );
    let written_cutoff_norm = app
        .document()
        .project()
        .voice_patch(rack_id)
        .unwrap()
        .read_param_normalized(cutoff_param, 0)
        .unwrap();
    assert!((written_cutoff_norm - 0.60).abs() < 1e-3);

    // Single Undo restores both the Modulation and original base cutoff!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().driver(cutoff_addr).is_some());

    // 4. `KeepAllLiveValues { flatten: false }` commits mixed Sound (driven) + Score (undriven
    //    Lane Dynamics & Song Tempo) live values in ONE atomic undoable transaction.
    let pre_keep_all = app.document().project().clone();
    let dyn_norm = VoiceSlotParam::Dynamics.normalize(0.50);
    app.view(cadence_app::Cursor::Score(None, 12)).unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: cutoff_addr,
        value: Some(0.91),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: lane_dyn_addr,
        value: Some(dyn_norm),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: tempo_addr,
        value: Some(tempo_norm_150),
    })
    .unwrap();
    assert_eq!(app.playback().performance().live_values().len(), 3);

    app.author(cadence_app::ParamOp::KeepAllLiveValues { flatten: false })
        .unwrap();
    assert!(app.playback().performance().live_values().is_empty());
    assert!(app.document().project().driver(cutoff_addr).is_some());
    assert!((app.document().project().bpm.as_f64() - 150.0).abs() < 0.05);
    assert!(
        (app.document()
            .project()
            .lane(lane0_id)
            .unwrap()
            .voice
            .dynamics
            .unwrap()
            - 0.50)
            .abs()
            < 0.02
    );
    match &app.document().project().node(cut_curve_id).unwrap().body {
        NodeBody::Values { points, .. } => {
            let pt = points
                .iter()
                .find(|p| p.step == 12)
                .expect("step 12 breakpoint");
            assert!((pt.value - 0.91).abs() < 1e-5);
        }
        other => panic!("expected Values curve, got {other:?}"),
    }

    // Single Undo reverts all 3 kept live values together!
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert_eq!(app.document().project(), &pre_keep_all);

    // 5. `KeepAllLiveValues { flatten: true }` flattens BOTH driven Sound (cutoff) AND driven
    //    Score (NodeParam::Transpose) in ONE transaction.
    let tr_norm_plus12 = NodeParam::Transpose.normalize(12.0);
    app.live(cadence_app::LiveOp::LiveValue {
        target: cutoff_addr,
        value: Some(0.35),
    })
    .unwrap();
    app.live(cadence_app::LiveOp::LiveValue {
        target: node_tr_addr,
        value: Some(tr_norm_plus12),
    })
    .unwrap();
    app.author(cadence_app::ParamOp::KeepAllLiveValues { flatten: true })
        .unwrap();
    assert!(app.playback().performance().live_values().is_empty());
    assert!(app.document().project().driver(cutoff_addr).is_none());
    assert!(app.document().project().driver(node_tr_addr).is_none());
    assert_eq!(
        app.document()
            .project()
            .node(transpose_node)
            .unwrap()
            .body
            .read_param(NodeParam::Transpose),
        Some(12.0)
    );
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    assert!(app.document().project().driver(cutoff_addr).is_some());
    assert!(app.document().project().driver(node_tr_addr).is_some());
}

#[test]
fn section_jump_preserves_focused_pattern_deck_node_and_chain_rows_show_side_inputs() {
    let mut app = empty_app();
    app.author(cadence_app::RackOp::CreateRack {
        name: "LeadSynth".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.document().project().voice_racks().next().unwrap().id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Lead".into(),
        rack: rack_id,
    })
    .unwrap();
    let lane_id = app.document().project().lanes[0].id;

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Motif".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 1)],
        },
    })
    .unwrap();
    let motif = app.editor().workspace().selection().node().unwrap();

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("Answer".into()),
        body: NodeBody::Notes {
            length_steps: 16,
            events: vec![NoteEvent::degree(0, 5)],
        },
    })
    .unwrap();
    let answer = app.editor().workspace().selection().node().unwrap();

    app.author(cadence_app::MaterialEdit::VaryNode {
        base: motif,
        name: Some("ChorusHook".into()),
    })
    .unwrap();
    let hook = app.editor().workspace().selection().node().unwrap();

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("FilterContour".into()),
        body: NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: vec![ValuePoint {
                step: 0,
                value: 0.5,
            }],
        },
    })
    .unwrap();
    let curve = app.editor().workspace().selection().node().unwrap();

    // Place Motif in bar 1..5 wrapped in Every(4, Answer) -> Control(Cutoff, FilterContour),
    // and ChorusHook in bar 5..9 wrapped in Control(Cutoff, FilterContour).
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_id,
        node: motif,
        start_step: 0,
        length_steps: 64,
        offset_steps: 0,
        phase: PhaseMode::Song,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let p1 = app.editor().workspace().selection().placement().unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(p1),
        transform: TransformOp::Every { interval: 4 },
        side: vec![answer],
        name: None,
    })
    .unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(p1),
        transform: TransformOp::Control {
            target: "Cutoff".into(),
        },
        side: vec![curve],
        name: None,
    })
    .unwrap();

    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_id,
        node: hook,
        start_step: 64,
        length_steps: 64,
        offset_steps: 0,
        phase: PhaseMode::Song,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    let p2 = app.editor().workspace().selection().placement().unwrap();
    app.author(cadence_app::MaterialEdit::Wrap {
        site: ChainSite::Placement(p2),
        transform: TransformOp::Control {
            target: "Cutoff".into(),
        },
        side: vec![curve],
        name: None,
    })
    .unwrap();

    // Verify Material Rack stage chips and side-input pills surface side-input names cleanly.
    app.studio(StudioCommand::OpenPlacement(p1)).unwrap();
    let view = snap_view(&app);
    let mr = view
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Pattern(p) => p.material_rack.as_ref(),
            _ => None,
        })
        .expect("Material Rack view for placement p1");
    assert!(
        mr.stages.iter().any(|s| s.name.contains("Control Cutoff")),
        "Control Cutoff stage missing: {:?}",
        mr.stages.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    assert!(
        mr.stages.iter().any(|s| s.name.contains("Every 4")),
        "Every 4 stage missing: {:?}",
        mr.stages.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    assert!(
        mr.side_inputs.iter().any(|s| s.name == "FilterContour"),
        "FilterContour side input missing on Control stage: {:?}",
        mr.side_inputs
    );
    let every_stage_id = mr
        .stages
        .iter()
        .find(|s| s.name.contains("Every 4"))
        .expect("Every 4 stage")
        .id;
    let pat_tile = view
        .decks
        .iter()
        .find(|d| d.kind == cadence_app::DeckKind::Pattern)
        .expect("Material Rack tile")
        .id;
    app.pointer_material(cadence_app::pointer::MaterialOp::SelectMaterialStage {
        tile: pat_tile,
        node_id: every_stage_id,
        step: None,
    })
    .unwrap();
    let view2 = snap_view(&app);
    let mr2 = view2
        .decks
        .iter()
        .find_map(|d| match &d.view {
            cadence_app::view::DeckView::Pattern(p) => p.material_rack.as_ref(),
            _ => None,
        })
        .expect("Material Rack view after selecting Every 4");
    assert!(
        mr2.side_inputs.iter().any(|s| s.name == "Answer"),
        "Answer side input missing on Every 4 stage: {:?}",
        mr2.side_inputs
    );

    // Create two sections spanning p1 and p2.
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Verse".into(),
        start_step: 0,
        length_steps: 64,
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Chorus".into(),
        start_step: 64,
        length_steps: 64,
    })
    .unwrap();

    // Open ChorusHook in the Pattern deck and jump to Section 2 (`Alt+2`) while stopped.
    app.view(cadence_app::ViewOp::SelectNode { node: hook })
        .unwrap();
    assert_eq!(
        app.editor().workspace().focused_deck_kind(),
        Some(cadence_app::DeckKind::Pattern)
    );
    assert_eq!(app.editor().workspace().selection().node(), Some(hook));
    let _ = app
        .key(cadence_app::KeyEvent::new(
            cadence_app::KeyCode::Char('2'),
            cadence_app::KeyModifiers::ALT,
        ))
        .unwrap();
    assert_eq!(
        app.editor().workspace().selection().node(),
        Some(hook),
        "jumping sections while focused on Pattern deck must not overwrite selected_node with outer wrapper"
    );
    assert_eq!(app.editor().workspace().arrange().step, 64);

    // Inspecting a lane updates the status line cleanly.
    app.set_status("Stale status");
    app.studio(StudioCommand::InspectLane(lane_id)).unwrap();
    let lane_name = app.document().project().lane(lane_id).unwrap().name.clone();
    let rack_name = app.document().project().rack(rack_id).unwrap().name.clone();
    assert!(
        app.status().contains(&lane_name) && app.status().contains(&rack_name),
        "open_lane must report lane and rack in status, got: {}",
        app.status()
    );
}

#[test]
fn section_and_instance_node_overrides_apply_trace_and_undo_atomically() {
    use cadence_core::material::{NodeOverrideScope, StepResolution};

    let mut app = empty_app();
    app.author(cadence_app::ScoreEdit::SetKey {
        root_midi: 60,
        scale: vec![0, 2, 4, 5, 7, 9, 11],
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::SetBars { bars: 4 })
        .unwrap();
    app.author(cadence_app::RackOp::CreateRack {
        name: "Pad".into(),
        role: RackRole::Voice,
        sound: Some(SoundChoice::Template(RackTemplate::Synth)),
    })
    .unwrap();
    let rack_id = app.document().project().racks[0].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Pad".into(),
        rack: rack_id,
    })
    .unwrap();
    let lane_pad = app.document().project().lanes[0].id;
    app.author(cadence_app::ScoreEdit::CreateLane {
        name: "Arp".into(),
        rack: rack_id,
    })
    .unwrap();
    let lane_arp = app.document().project().lanes[1].id;

    // Shared Chord Cell (degree 1) and alternative (degree 5), plus Transpose(+0) wrapper for Arp.
    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("ChordCell".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 1)
                .with_velocity(Velocity::new(0.8).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())],
        },
    })
    .unwrap();
    let chord_id = app.document().project().nodes.last().unwrap().id;

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("ChordAlt".into()),
        body: NodeBody::Notes {
            length_steps: 4,
            events: vec![NoteEvent::degree(0, 5)
                .with_velocity(Velocity::new(0.8).unwrap())
                .with_gate(NoteGate::new(1.0).unwrap())],
        },
    })
    .unwrap();
    let chord_alt_id = app.document().project().nodes.last().unwrap().id;

    app.author(cadence_app::MaterialEdit::CreateNode {
        name: Some("ChordOct".into()),
        body: NodeBody::Apply {
            op: TransformOp::Transpose { semitones: 12 },
            bypassed: false,
            main: chord_id,
            side: Vec::new(),
        },
    })
    .unwrap();
    let arp_id = app.document().project().nodes.last().unwrap().id;

    app.author(cadence_app::ScoreEdit::CreateSection {
        name: "Build".into(),
        start_step: 0,
        length_steps: 32,
    })
    .unwrap();
    let sec_id = app.document().project().sections[0].id;
    app.author(cadence_app::ScoreEdit::PlaceSection {
        section: sec_id,
        start_step: 32,
    })
    .unwrap();
    let inst_2 = app.document().project().instances[1].id;

    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_pad,
        node: chord_id,
        start_step: 0,
        length_steps: 64,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();
    app.author(cadence_app::ScoreEdit::PlaceNode {
        lane: lane_arp,
        node: arp_id,
        start_step: 0,
        length_steps: 64,
        phase: PhaseMode::Song,
        offset_steps: 0,
        context: ContextMode::Follow,
        voice: VoiceSlots::default(),
    })
    .unwrap();

    // Override ChordCell -> ChordAlt only in Build II (`inst_2`).
    app.author(cadence_app::ScoreEdit::SetInstanceNodeOverride {
        instance: inst_2,
        target: chord_id,
        replacement: Some(chord_alt_id),
    })
    .unwrap();

    let pad_b1 = app
        .document()
        .project()
        .trace_step(lane_pad, 0, &[])
        .unwrap();
    let pad_b2 = app
        .document()
        .project()
        .trace_step(lane_pad, 32, &[])
        .unwrap();
    let arp_b2 = app
        .document()
        .project()
        .trace_step(lane_arp, 32, &[])
        .unwrap();
    assert_eq!(pad_b1.resolution, StepResolution::Sounded);
    assert_eq!(pad_b2.resolution, StepResolution::Sounded);
    assert_eq!(arp_b2.resolution, StepResolution::Sounded);
    assert_eq!(pad_b1.sounding_notes[0].midi, 60); // C4
    assert_eq!(pad_b2.sounding_notes[0].midi, 67); // G4
    assert_eq!(arp_b2.sounding_notes[0].midi, 79); // G5 (+12st on overridden ChordCell)
    assert_eq!(
        arp_b2.stages[0].override_scope,
        Some(NodeOverrideScope::Instance(inst_2))
    );

    // Undo restores Build II back to shared ChordCell cleanly.
    app.author(cadence_app::HistoryStep::Undo).unwrap();
    let pad_b2_undone = app
        .document()
        .project()
        .trace_step(lane_pad, 32, &[])
        .unwrap();
    assert_eq!(pad_b2_undone.sounding_notes[0].midi, 60);
    assert_eq!(pad_b2_undone.stages[0].override_scope, None);

    // Section-wide override applies to BOTH Build I and Build II.
    app.author(cadence_app::ScoreEdit::SetSectionNodeOverride {
        section: sec_id,
        target: chord_id,
        replacement: Some(chord_alt_id),
    })
    .unwrap();
    assert_eq!(
        app.document()
            .project()
            .trace_step(lane_pad, 0, &[])
            .unwrap()
            .sounding_notes[0]
            .midi,
        67
    );
    assert_eq!(
        app.document()
            .project()
            .trace_step(lane_arp, 32, &[])
            .unwrap()
            .sounding_notes[0]
            .midi,
        79
    );
}
