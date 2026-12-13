use super::*;
use cadence_app::workflow::SoundChoice;
use cadence_app::{AudioInputDeviceChoice, ChainSite, KeyEventKind, PlacedSound};
use cadence_core::material::{Boundary, ConductorSlots, EditTiming, TransformOp, VoiceSlots};
use cadence_core::midi_map::MidiPadMode;
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::params::{ConductorSlotParam, ParamRef, ValueMode};
use cadence_core::runtime::{AudioInputMode, InputMonitorMode};
use std::path::PathBuf;

#[test]
fn typed_actions_round_trip_through_wire_json_without_loss() {
    use cadence_core::mixer::{EffectDevice, EffectKindTag};
    let error =
        parse_action_json(r#"{"op":"add_effect","rack":{"kind":"master"},"kind":"unknown-fx"}"#)
            .unwrap_err();
    assert!(format!("{error:#}").contains(EffectDevice::kind_names_hint()));
    let actions: Vec<HostOp> = vec![
        HostOp::GetState,
        HostOp::Inspect { node: None },
        HostOp::Inspect { node: Some(5) },
        HostOp::InspectAssets,
        RackOp::AddEffect {
            rack: RackRef::Master,
            kind: EffectKindTag::Drive,
        }
        .into(),
        ViewOp::SelectEffect { device: 42 }.into(),
        ViewOp::SelectLane { lane: 7 }.into(),
        ViewOp::SelectNode { node: 3 }.into(),
        ParamOp::KeepOverride { lane: None }.into(),
        ParamOp::KeepOverride { lane: Some(3) }.into(),
        ParamOp::KeepLiveValue {
            target: ParamRef::Macro { index: 0 },
            flatten: false,
        }
        .into(),
        ParamOp::KeepLiveValue {
            target: ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            },
            flatten: true,
        }
        .into(),
        ParamOp::KeepAllLiveValues { flatten: false }.into(),
        ParamOp::KeepAllLiveValues { flatten: true }.into(),
        LiveOp::JumpSection {
            section: 11,
            at: None,
        }
        .into(),
        LiveOp::JumpSection {
            section: 11,
            at: Some(Boundary::Bar),
        }
        .into(),
        RackOp::SetFilterEnvSource {
            device: 9,
            node: Some(3),
        }
        .into(),
        RackOp::SetFilterEnvSource {
            device: 9,
            node: None,
        }
        .into(),
        MaterialEdit::DeleteNode { node: 2 }.into(),
        ScoreEdit::DeleteLane { lane: 4 }.into(),
        ScoreEdit::DeletePlacement { placement: 5 }.into(),
        ScoreEdit::DeleteSection { section: 6 }.into(),
        ParamOp::DeleteModulation { modulation: 7 }.into(),
        RackOp::DeleteDuck { duck: 8 }.into(),
        ScoreEdit::UpdateLane {
            lane: 1,
            rack: Some(3),
            voice: Some(VoiceSlots {
                transpose: Some(-12),
                dynamics: Some(0.85),
                feel: Some(0.15),
            }),
        }
        .into(),
        RackOp::UpdateDuck {
            duck: 4,
            name: Some("Pump".into()),
            source_lane: Some(2),
            target: Some(RackRef::Rack(1)),
            depth: Some(0.7),
            recovery_ms: Some(180.0),
        }
        .into(),
        ScoreEdit::SetTempo { bpm: 124.5 }.into(),
        ScoreEdit::SetBars { bars: 32 }.into(),
        ScoreEdit::SetKey {
            root_midi: 60,
            scale: vec![0, 2, 4, 5, 7, 9, 11],
        }
        .into(),
        ScoreEdit::SetTitle {
            title: "Night Drive".into(),
        }
        .into(),
        ScoreEdit::SetTiming {
            launch: Some(Boundary::Bars { count: 2 }),
            edits: Some(EditTiming::Launch),
            late_tolerance_steps: Some(3),
        }
        .into(),
        MaterialEdit::SetValueMode {
            node: 7,
            mode: ValueMode::Hold,
        }
        .into(),
        MaterialEdit::ResizeNode { node: 1, length: 8 }.into(),
        MaterialEdit::SetNodeBypass {
            node: 5,
            bypassed: true,
        }
        .into(),
        MaterialEdit::Wrap {
            site: ChainSite::Placement(10),
            transform: TransformOp::Transpose { semitones: 5 },
            side: Vec::new(),
            name: None,
        }
        .into(),
        MaterialEdit::Unwrap {
            site: ChainSite::Placement(10),
            stage: 12,
        }
        .into(),
        MaterialEdit::ReorderChain {
            site: ChainSite::Placement(10),
            stage: 12,
            direction: -1,
        }
        .into(),
        ScoreEdit::SetSectionTempo {
            section: 11,
            bpm: Some(132.0),
        }
        .into(),
        ScoreEdit::SetTimeSignature {
            time_signature: cadence_core::music::TimeSignature::new(7, 8).unwrap(),
        }
        .into(),
        ScoreEdit::SetSectionTimeSignature {
            section: 11,
            time_signature: Some(cadence_core::music::TimeSignature::new(6, 8).unwrap()),
        }
        .into(),
        ScoreEdit::SetSectionFeel {
            section: 11,
            amount: Some(0.0),
        }
        .into(),
        ScoreEdit::SetSectionValue {
            section: 11,
            address: ParamRef::Macro { index: 1 },
            value: Some(0.75),
        }
        .into(),
        ScoreEdit::SetInstanceConductor {
            instance: 20,
            conductor: ConductorSlots {
                tempo: Some(128.0),
                key: None,
                harmony: None,
                feel: Some(0.25),
                time_signature: None,
            },
        }
        .into(),
        ScoreEdit::SetInstanceValue {
            instance: 20,
            address: ParamRef::Macro { index: 2 },
            value: None,
        }
        .into(),
        ScoreEdit::SetSectionNodeOverride {
            section: 11,
            target: 1,
            replacement: Some(2),
        }
        .into(),
        ScoreEdit::SetInstanceNodeOverride {
            instance: 20,
            target: 1,
            replacement: None,
        }
        .into(),
        HardwareOp::SetMidiProfile {
            profile: "minilab3_daw".into(),
        }
        .into(),
        HardwareOp::SetMidiPadMode {
            mode: MidiPadMode::Sections,
        }
        .into(),
        HardwareOp::SetMidiPickup { enabled: false }.into(),
        HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Unchanged,
            mode: Some(AudioInputMode::MonoLeft),
            latency_ms: Some(-4.5),
            monitor: Some(InputMonitorMode::Auto),
        }
        .into(),
        HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Disabled,
            mode: None,
            latency_ms: None,
            monitor: None,
        }
        .into(),
        HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Named("USB Audio".into()),
            mode: Some(AudioInputMode::Stereo),
            latency_ms: Some(0.0),
            monitor: Some(InputMonitorMode::On),
        }
        .into(),
        RackOp::CreateRack {
            name: "PresetKit".into(),
            role: RackRole::Voice,
            sound: Some(SoundChoice::Preset("tr-808".into())),
        }
        .into(),
        SessionOp::ReloadPresets.into(),
        SessionOp::LoadGrooveBank {
            path: PathBuf::from("presets/filter_grooves.json"),
        }
        .into(),
        SessionOp::ReloadGrooveBank.into(),
        SessionOp::SaveBundle {
            dir: PathBuf::from("out/bundle"),
        }
        .into(),
        SessionOp::SavePreset {
            rack: 1,
            path: PathBuf::from("presets/lead.json"),
        }
        .into(),
    ];

    for action in actions {
        let json = serde_json::to_string(&ActionDto::try_from(&action).unwrap()).unwrap();
        let round_trip = parse_action_json(&json).unwrap();
        assert_eq!(
            serialize_action_json(&action).unwrap(),
            serialize_action_json(&round_trip).unwrap(),
            "JSON round-trip mismatch for {json}"
        );
    }

    // Verify read-only query ops decode & serialize directly through wire JSON.
    assert!(matches!(
        parse_action_json(r#"{"op":"get_state"}"#).unwrap(),
        HostOp::GetState
    ));
    assert_eq!(
        serialize_action_json(&HostOp::GetState).unwrap(),
        r#"{"op":"get_state"}"#
    );
    assert!(matches!(
        parse_action_json(r#"{"op":"inspect"}"#).unwrap(),
        HostOp::Inspect { node: None }
    ));
    assert!(matches!(
        parse_action_json(r#"{"op":"inspect","node":7}"#).unwrap(),
        HostOp::Inspect { node: Some(7) }
    ));
    assert_eq!(
        serialize_action_json(&HostOp::Inspect { node: Some(7) }).unwrap(),
        r#"{"op":"inspect","node":7}"#
    );
    assert!(matches!(
        parse_action_json(r#"{"op":"inspect_assets"}"#).unwrap(),
        HostOp::InspectAssets
    ));
    assert_eq!(
        serialize_action_json(&HostOp::InspectAssets).unwrap(),
        r#"{"op":"inspect_assets"}"#
    );

    // Verify tri-state JSON semantics for `ConfigureAudioInput::device`.
    let omitted = parse_action_json(r#"{"op":"configure_audio_input"}"#).unwrap();
    assert!(matches!(
        omitted,
        HostOp::Hardware(HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Unchanged,
            ..
        })
    ));
    let explicit_null =
        parse_action_json(r#"{"op":"configure_audio_input","device":null}"#).unwrap();
    assert!(matches!(
        explicit_null,
        HostOp::Hardware(HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Disabled,
            ..
        })
    ));
    let explicit_name =
        parse_action_json(r#"{"op":"configure_audio_input","device":"Mic 1"}"#).unwrap();
    assert!(matches!(
        explicit_name,
        HostOp::Hardware(HardwareOp::ConfigureAudioInput {
            device: AudioInputDeviceChoice::Named(ref s),
            ..
        }) if s == "Mic 1"
    ));
}

#[test]
fn wire_request_parses_placed_lane_wrap_and_omitted_voice_defaults() {
    use crate::host::protocol::HostRequest;

    let omitted = parse_action_json(
        r#"{
            "op": "placed_lane",
            "name": "DefaultPlaced",
            "sound": { "template": "synth" },
            "length_steps": 1,
            "events": [{
                "step": 0,
                "degree": 1,
                "velocity": 0.8,
                "gate": 1.0,
                "condition": { "turn": 1, "every": 1 }
            }],
            "start_step": 0,
            "duration_steps": 16
        }"#,
    )
    .unwrap();
    assert!(matches!(
        omitted,
        HostOp::Song(SongOp::Score(ScoreEdit::PlacedLane {
            sound: PlacedSound::New(_),
            voice,
            ..
        })) if voice == VoiceSlots::default()
    ));

    let req_rack: HostRequest = serde_json::from_str(
        r#"{"id":"p","action":{"op":"placed_lane","name":"Clap",
            "sound":{"rack":5},
            "length_steps":1,
            "events":[{"step":0,"degree":1,"accidental":0,"velocity":0.8,"gate":0.75,
                        "condition":{"turn":1,"every":1}}]}}"#,
    )
    .unwrap();
    assert!(matches!(
        req_rack.action,
        Some(HostOp::Song(SongOp::Score(ScoreEdit::PlacedLane {
            sound: PlacedSound::Rack(5),
            ..
        })))
    ));

    let req_wrap: HostRequest = serde_json::from_str(
        r#"{"id":"w","action":{"op":"wrap","site":{"node":12},
            "transform":{"op":"chance","probability":0.5,"seed":7}}}"#,
    )
    .unwrap();
    assert!(matches!(
        req_wrap.action,
        Some(HostOp::Song(SongOp::Material(MaterialEdit::Wrap {
            site: ChainSite::Node(12),
            transform: TransformOp::Chance { seed: 7, .. },
            ..
        })))
    ));
}

#[test]
fn wire_key_sequence_rejects_bad_entries_and_round_trips() {
    assert!(parse_key_sequence_json(r#"["Entr"]"#).is_err());
    assert!(parse_key_sequence_json(r#"[{"text":"hi","extra":1}]"#).is_err());
    assert!(parse_key_sequence_json(r#"[{"key":"z","bad":1}]"#).is_err());
    assert!(parse_key_sequence_json(r#"[{"text":"a\nb"}]"#).is_err());

    let json = r#"["g","a","<","(",{"text":"Hi!"},"Enter",{"key":"z","kind":"press"},{"key":"z","kind":"release"}]"#;
    let seq = parse_key_sequence_json(json).unwrap();
    assert_eq!(seq.len(), 10);
    assert!(!seq.decoded()[0].sustain);
    assert!(seq.decoded()[8].sustain);
    assert_eq!(seq.decoded()[8].event.kind, KeyEventKind::Press);
    assert!(seq.decoded()[9].sustain);
    assert_eq!(seq.decoded()[9].event.kind, KeyEventKind::Release);

    let serialized = serde_json::to_string(&KeySequenceDto(seq.clone())).unwrap();
    let reparsed = parse_key_sequence_json(&serialized).unwrap();
    assert_eq!(reparsed, seq);
}

#[test]
fn wire_json_golden_schema_and_non_wire_rejection() {
    use cadence_app::{
        BypassTarget, Cursor, HandGesture, LiveMixTarget, LoopChange, MixFlag, RecordingMode,
        ScoreGesture, StartRecordingOpts, SwitchIntent, WorkspaceOp,
    };
    use cadence_core::rack::ModuleKindTag;
    use cadence_core::runtime::{MidiInputEvent, MidiMessage};

    let cases: &[(HostOp, &str)] = &[
        (HostOp::GetState, r#"{"op":"get_state"}"#),
        (
            HostOp::Inspect { node: Some(17) },
            r#"{"op":"inspect","node":17}"#,
        ),
        (
            LiveOp::Mix {
                target: LiveMixTarget::Lane(3),
                flag: MixFlag::Mute,
                intent: SwitchIntent::Set(true),
            }
            .into(),
            r#"{"op":"set_lane_muted","lane":3,"muted":true}"#,
        ),
        (
            LiveOp::Loop(LoopChange::Span {
                start: 16,
                length: 32,
            })
            .into(),
            r#"{"op":"set_loop_region","start_step":16,"length_steps":32}"#,
        ),
        (
            SessionOp::Open {
                path: PathBuf::from("songs/demo.json"),
            }
            .into(),
            r#"{"op":"load","path":"songs/demo.json"}"#,
        ),
        (
            HardwareOp::StartAudioRecord(StartRecordingOpts {
                mode: Some(RecordingMode::CountIn),
                target: None,
                place_in_arrange: Some(true),
                bars: Some(4),
                name: Some("vox".into()),
            })
            .into(),
            r#"{"op":"start_audio_record","mode":"count_in","target":null,"place_in_arrange":true,"bars":4,"name":"vox"}"#,
        ),
        (
            HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Disabled,
                mode: Some(AudioInputMode::Stereo),
                latency_ms: None,
                monitor: Some(InputMonitorMode::Auto),
            }
            .into(),
            r#"{"op":"configure_audio_input","device":null,"mode":"stereo","latency_ms":null,"monitor":"auto"}"#,
        ),
        (
            HardwareOp::ConfigureAudioInput {
                device: AudioInputDeviceChoice::Unchanged,
                mode: None,
                latency_ms: None,
                monitor: Some(InputMonitorMode::Off),
            }
            .into(),
            r#"{"op":"configure_audio_input","mode":null,"latency_ms":null,"monitor":"off"}"#,
        ),
        (
            RackOp::AddModule {
                rack: 4,
                zone: 1,
                kind: ModuleKindTag::Filter,
                name: None,
            }
            .into(),
            r#"{"op":"rack_add_module","rack":4,"zone":1,"kind":"filter","name":null}"#,
        ),
        (
            RackOp::SetZoneSwitch {
                rack: 4,
                zone: 1,
                flag: MixFlag::Mute,
                intent: SwitchIntent::Set(true),
            }
            .into(),
            r#"{"op":"rack_set_zone_muted","rack":4,"zone":1,"muted":true}"#,
        ),
        (
            ViewOp::set_monitor(true).into(),
            r#"{"op":"set_monitor","visible":true}"#,
        ),
        (
            SongOp::History(HistoryStep::Undo).into(),
            r#"{"op":"undo"}"#,
        ),
    ];

    for (op, expected_json) in cases {
        let encoded = serde_json::to_string(&ActionDto::try_from(op).unwrap()).unwrap();
        assert_eq!(encoded, *expected_json, "golden wire JSON drift for {op:?}");
        let decoded = parse_action_json(expected_json).unwrap();
        let reencoded = serde_json::to_string(&ActionDto::try_from(&decoded).unwrap()).unwrap();
        assert_eq!(reencoded, *expected_json, "round-trip drift for {op:?}");
    }

    // Every non-wire op category fails explicitly at encode time without wildcards.
    let non_wire: Vec<HostOp> = vec![
        ViewOp::Workspace(WorkspaceOp::ToggleForm).into(),
        ViewOp::Cursor(Cursor::Panel(0)).into(),
        LiveOp::ArmFromHere.into(),
        LiveOp::Mix {
            target: LiveMixTarget::Rack(RackRef::Master),
            flag: MixFlag::Mute,
            intent: SwitchIntent::Toggle,
        }
        .into(),
        ScoreEdit::Gesture(ScoreGesture::AppendSection).into(),
        RackOp::Bypass(BypassTarget::Node(1), SwitchIntent::Toggle).into(),
        ParamOp::Hand(HandGesture::Reset(ParamRef::Macro { index: 0 })).into(),
        HardwareOp::Midi(MidiInputEvent::from(MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 100,
        }))
        .into(),
        SessionOp::Quit.into(),
    ];
    for op in &non_wire {
        assert!(
            ActionDto::try_from(op).is_err(),
            "non-wire op unexpectedly serialized: {op:?}"
        );
    }
}
