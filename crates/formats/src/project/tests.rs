use super::*;
use cadence_id::{
    id, EffectId, Identity, InstanceId, ItemId, LaneId, LinkId, ModulatorId, ModuleId, NodeId,
    RackId, SectionId, ZoneId,
};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::context::{ConductorParam, VoiceContext, VoiceParam};
use cadence_model::arrangement::item::{ContextMode, Item, Phase, Play, What};
use cadence_model::arrangement::lane::{Lane, Launch};
use cadence_model::arrangement::param::ContextParam;
use cadence_model::arrangement::section::{self, Setting, SettingsRef};
use cadence_model::arrangement::{self, SheetRef};
use cadence_model::groove_bank::GrooveBankRef;
use cadence_model::macros::{self, Binding, Macro, MacroSlot};
use cadence_model::material::node::{Body, Node};
use cadence_model::material::nodes;
use cadence_model::material::transform::{NodeParam, Transform};
use cadence_model::modulation::{self, Modulation};
use cadence_model::project::{Edit, Refused};
use cadence_model::song;
use cadence_model::store::{Kind, Place, Unparsed, Why};
use cadence_model::timing::{Boundary, EditTiming, LiveTiming};
use cadence_music::key::Key;
use cadence_music::note::{
    Note, NoteGate, Offset, Probability, Retrigger, StepCondition, Tone, Tones, Velocity, Written,
};
use cadence_music::pitch::{Degree, Pitch};
use cadence_music::scale::Scale;
use cadence_notation::name;
use cadence_notation::name::NameError;
use cadence_notation::note::MidiNote;
use cadence_notation::spec::Refusal;
use cadence_notation::unit::Kept;
use cadence_sound::control::{Control, InstrumentParam, MarkerRef};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::instrument::{
    ChokeGroup, Graph, Instrument, KeyRange, ModuleKind, ModuleParam, PanelPin, Playing, RackParam,
    SampleMarker, VelocityRange, Zone, ZoneParam,
};
use cadence_sound::mixer::{
    self, EffectDevice, EffectKind, EffectKindTag, EffectParam, MixerParam, ModKindTag, ModLink,
    ModTarget, Modulator, Rack, RackSend, Strip, StripParam, StripRef,
};
use cadence_sound::param::ParamError;
use cadence_sound::sample::SampleSlice;
use serde_json::{json, Value};

// What the built-in sketch calls its own.
const MOTIF: NodeId = id!(NodeId(1));
const HARMONY: NodeId = id!(NodeId(2));
const OFFBEATS: NodeId = id!(NodeId(3));
const PULSE: NodeId = id!(NodeId(6));
const PAN_VARIATION: NodeId = id!(NodeId(8));
const SAW: RackId = id!(RackId(1));
const MUSIC: RackId = id!(RackId(4));
const ECHO: RackId = id!(RackId(5));
const DELAY: EffectId = id!(EffectId(1));
const DRUMS: LaneId = id!(LaneId(3));
const SEED: SectionId = id!(SectionId(1));
const MOTION: SectionId = id!(SectionId(2));
const SECOND: InstanceId = id!(InstanceId(2));

// What the song that uses everything adds.
const TURNED: NodeId = id!(NodeId(10));
const EUCLID: NodeId = id!(NodeId(11));
const LIFTED: NodeId = id!(NodeId(12));
const PADS: RackId = id!(RackId(6));
const PAD_LANE: LaneId = id!(LaneId(4));
const SWEEP: EffectId = id!(EffectId(2));
const WOBBLE: ModulatorId = id!(ModulatorId(1));
const KNOB: MacroSlot = MacroSlot::ALL[1];
const START: MarkerRef = MarkerRef {
    zone: ZoneId::FIRST,
    module: Graph::SAMPLER,
    marker: SampleMarker::Start,
};
const DELAY_MODE: Address = Address::Mixer(MixerParam::Effect {
    device: DELAY,
    param: EffectParam::DelayMode,
});
const WAVEFORM: Address = Address::Instrument {
    rack: SAW,
    param: InstrumentParam::Module {
        zone: ZoneId::FIRST,
        module: ModuleId::FIRST,
        param: ModuleParam::Waveform,
    },
};

/// A sampler whose every setting is somewhere other than where a new one has it.
fn sampler() -> Instrument {
    let player = Graph::sample_player();
    let mut modules = player.modules().to_vec();
    for module in &mut modules {
        if let ModuleKind::Sampler(sampler) = &mut module.kind {
            sampler.path = Some("samples/pad.wav".into());
            sampler.params.sample_start = 128;
            sampler.params.sample_end = 48_000;
            sampler.params.loop_start = 1_000;
            sampler.params.loop_end = 40_000;
            let attack = SampleSlice {
                frame: 0,
                label: Some(name!("Attack")),
            };
            let tail = SampleSlice {
                frame: 24_000,
                label: None,
            };
            sampler.slices = [attack, tail].into_iter().collect();
        }
    }
    let graph = Graph::new(modules, player.cables().to_vec()).unwrap();
    let playing = Playing::with(|param| match param {
        ZoneParam::RootMidi => 48.0,
        ZoneParam::Glide => 30.0,
        ZoneParam::Legato => 1.0,
        _ => Playing::default().param(param),
    });
    let mut zone = Zone::played(name!("Pad"), graph, playing.unwrap());
    zone.set_keys(KeyRange::new(36, 59).unwrap());
    zone.set_velocities(VelocityRange::new(0.2, 0.9).unwrap());
    zone.set_choke_group(ChokeGroup::new(2));
    zone.set_muted(true);
    let mut instrument = Instrument::new(None, vec![(ZoneId::FIRST, zone)]).unwrap();
    let cutoff = InstrumentParam::Rack {
        param: RackParam::Cutoff,
    };
    instrument.set_param(cutoff, 8_000.0).unwrap();
    let start = PanelPin {
        target: Control::Marker(START),
        label: Some(name!("Start")),
    };
    instrument.pin(start, None).unwrap();
    instrument
}

/// A rack whose strip has a filter that follows a rhythm, a modulator a lane starts
/// over, and links from it to the strip, to the filter and to a send.
fn pads() -> Rack {
    let mut filter = EffectKindTag::Filter.default_kind();
    filter.set_param(EffectParam::FilterMode, 1.0).unwrap();
    if let EffectKind::Filter(filter) = &mut filter {
        filter.env_node_id = Some(OFFBEATS);
    }
    let filter = EffectDevice::new(SWEEP, name!("Sweep"), true, filter).unwrap();
    let wobble = ModKindTag::Lfo.default_kind();
    let wobble = Modulator::new(WOBBLE, name!("Wobble"), wobble, false, Some(DRUMS)).unwrap();
    let to =
        |link, target, amount| ModLink::new(LinkId::new(link).unwrap(), WOBBLE, target, amount);
    let pan = ModTarget::Strip {
        param: StripParam::Pan,
    };
    let cutoff = ModTarget::Effect {
        device: SWEEP,
        param: EffectParam::Cutoff,
    };
    let send = ModTarget::Send { target: ECHO };
    let links = [to(1, pan, 0.4), to(2, cutoff, -0.3), to(3, send, 0.2)];
    let links = links.into_iter().collect::<Result<Vec<_>, _>>().unwrap();
    let strip = Strip::new(name!("Pads"), vec![filter], vec![wobble], links, 0.7, 0.25);
    let sends = vec![RackSend::new(ECHO, 0.5).unwrap()];
    Rack::new(
        PADS,
        strip.unwrap(),
        Some(sampler()),
        StripRef::Rack(MUSIC),
        sends,
    )
    .unwrap()
}

/// Three nodes: one that changes another's steps, with a rest, a chord of a key and a
/// lowered degree, and a note that is late, conditional, uncertain and struck thrice;
/// a rhythm turned back a step; and notes lifted a fifth.
fn nodes() -> [Edit; 3] {
    let chord = [
        Tone {
            pitch: Pitch::Midi(MidiNote::new(60).unwrap()),
            velocity: Velocity::new(0.5).unwrap(),
            gate: NoteGate::new(2.0).unwrap(),
        },
        Tone {
            pitch: Pitch::Degree(Degree::new(3, -1).unwrap()),
            ..Tone::default()
        },
    ];
    let late = Note {
        offset: Offset::new(0.25).unwrap(),
        tones: Tones::new(&chord).unwrap(),
        condition: StepCondition::new(2, 4).unwrap(),
        probability: Probability::new(0.5).unwrap(),
        retrigger: Retrigger::new(3).unwrap(),
    };
    let changes: [(u32, &[Note]); 2] = [(1, &[]), (2, &[late, Note::degree(5)])];
    let turned = Body::Variation {
        base: MOTIF,
        changes: changes.into_iter().collect(),
    };
    let euclid = Body::Euclidean {
        pulses: 5,
        steps: 16,
        rotation: -1,
    };
    let lifted = Body::Apply {
        transform: Transform::Transpose { semitones: 7 },
        bypassed: true,
        main: MOTIF,
        sides: Vec::new(),
    };
    let add = |id, name, body| nodes::Edit::Add(Node::new(id, Some(name), body).unwrap()).into();
    [
        add(TURNED, name!("Motif turned"), turned),
        add(EUCLID, name!("Five in sixteen"), euclid),
        add(LIFTED, name!("Lifted"), lifted),
    ]
}

/// A lane that sets what its notes play with and has a launch slot read its own way,
/// an item on each kind of sheet, and a silence.
fn arranged() -> [Edit; 4] {
    let voice = VoiceContext::default();
    let voice = voice.with(VoiceParam::Transpose, Some(-12.0)).unwrap();
    let mut lane = Lane::new(PAD_LANE, name!("Pads"), PADS);
    lane.voice = voice.with(VoiceParam::Dynamics, Some(0.8)).unwrap();
    lane.launch = vec![Launch {
        node: TURNED,
        phase: Phase::Restart,
        offset: 2,
    }];

    let exceptions: [(u32, &[Note]); 2] = [(3, &[Note::degree(2)]), (4, &[])];
    let mut in_section = Play::in_section(TURNED);
    in_section.offset = -1;
    in_section.voice = VoiceContext::default()
        .with(VoiceParam::Feel, Some(0.3))
        .unwrap();
    in_section.exceptions = exceptions.into_iter().collect::<Written>();
    let elsewhere = Play {
        context: ContextMode::Instance(id!(InstanceId(1))),
        ..Play::of(MOTIF)
    };
    let item = |id, start, length, what| {
        Item::new(ItemId::new(id).unwrap(), PAD_LANE, start, length, what)
    };
    let write = |at, item: Result<Item, _>| {
        let item = item.unwrap();
        arrangement::Edit::AddItem { at, item }.into()
    };
    [
        arrangement::Edit::AddLane(lane).into(),
        write(
            SheetRef::Section(SEED),
            item(5, 0, 16, What::Play(in_section)),
        ),
        write(SheetRef::Song, item(6, 200, 8, What::Play(elsewhere))),
        write(SheetRef::Instance(SECOND), item(7, 16, 16, What::Silence)),
    ]
}

/// A section and an instance that each set all they can: a key, a harmony, a meter, a
/// tempo, a feel, a node read for another, and parameters held as a number and as a
/// choice's name.
fn settings() -> [Edit; 9] {
    let seed = SettingsRef::Section(SEED);
    let second = SettingsRef::Instance(SECOND);
    let set = |at, setting| arrangement::Edit::Setting { at, setting }.into();
    let pin = |address, value| Setting::Pin {
        address,
        value: Some(value),
    };
    let conductor = |at, param, value| {
        let param = ContextParam::Conductor { at, param };
        Edit::set(Address::Arrangement(param), value)
    };
    let pentatonic = Scale::new(&[0, 2, 4, 7, 9]).unwrap();
    let echo_pan = MixerParam::Strip {
        strip: StripRef::Rack(ECHO),
        param: StripParam::Pan,
    };
    let stand_in = Setting::StandIn {
        node: MOTIF,
        stand_in: Some(PULSE),
    };
    [
        set(
            seed,
            Setting::Key(Some(Key::new(MidiNote::new(57).unwrap(), pentatonic))),
        ),
        set(seed, Setting::Harmony(Some(HARMONY))),
        set(seed, Setting::TimeSignature(Some("4/4".parse().unwrap()))),
        set(seed, stand_in),
        set(seed, pin(DELAY_MODE, 1.0)),
        set(seed, pin(Address::Mixer(echo_pan), -0.5)),
        conductor(seed, ConductorParam::Tempo, 96.0),
        set(second, pin(WAVEFORM, 2.0)),
        conductor(second, ConductorParam::Feel, 0.2),
    ]
}

/// A macro that turns a parameter of an instrument, a setting of a node and a marker
/// of a sampler, a second modulation, a section that holds the macro, and every
/// setting of the song itself somewhere other than where a new song has it.
fn drivers_and_song() -> Vec<Edit> {
    let cutoff = Address::Instrument {
        rack: SAW,
        param: InstrumentParam::Rack {
            param: RackParam::Cutoff,
        },
    };
    let semitones = Address::Node {
        node: LIFTED,
        param: NodeParam::Transpose,
    };
    let marker = Target::Marker {
        rack: PADS,
        at: START,
    };
    let bind = |target, from, to| {
        let binding = Binding::new(target, from, to).unwrap();
        let slot = KNOB;
        macros::Edit::Bind { slot, binding }.into()
    };
    let wander = Modulation {
        id: id!(ModulationId(2)),
        name: name!("Send wander"),
        target: Address::Mixer(MixerParam::Send {
            rack: MUSIC,
            target: ECHO,
        })
        .into(),
        node: PAN_VARIATION,
    };
    let held = Setting::Pin {
        address: Address::Macro(KNOB),
        value: Some(0.75),
    };
    let timing = LiveTiming {
        launch: Boundary::Cycle { node: MOTIF },
        edits: EditTiming::Launch,
        late_tolerance_steps: 2,
    };
    let bank = GrooveBankRef::new("grooves/house.json", GrooveBank::empty().fingerprint());
    vec![
        macros::Edit::Add {
            slot: KNOB,
            held: Macro::new(name!("Sweep")).turned(0.25).unwrap(),
        }
        .into(),
        bind(Target::Param(cutoff), 0.2, 0.9),
        bind(Target::Param(semitones), 0.0, 1.0),
        bind(marker, 1.0, 0.5),
        modulation::Edit::Add(wander).into(),
        arrangement::Edit::Setting {
            at: SettingsRef::Section(MOTION),
            setting: held,
        }
        .into(),
        song::Edit::Harmony(Some(HARMONY)).into(),
        song::Edit::Feel(Some(0.25)).into(),
        song::Edit::Timing(timing).into(),
        song::Edit::GrooveBank(Some(bank.unwrap())).into(),
    ]
}

/// The built-in sketch with one of everything it lacks.
fn everything() -> Project {
    let racks = [mixer::Edit::AddRack(pads()).into()];
    let edits = nodes().into_iter().chain(racks).chain(arranged());
    let edits = edits.chain(settings()).chain(drivers_and_song());
    Project::sketch().edited(edits).unwrap()
}

/// The built-in sketch as a file, with one thing in the file changed.
fn sketch_with(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut file: Value = serde_json::from_slice(&encode(&Project::sketch())).unwrap();
    change(&mut file);
    serde_json::to_vec(&file).unwrap()
}

/// Where the built-in sketch with one thing changed is at fault, and why.
fn fault(change: impl FnOnce(&mut Value)) -> (String, Why) {
    let Fault { at, why } = decode(&sketch_with(change)).unwrap_err();
    (crate::place::dotted(&at), why)
}

/// Where the bytes are at fault, and why.
fn fault_in(bytes: &[u8]) -> (String, Why) {
    let Fault { at, why } = decode(bytes).unwrap_err();
    (crate::place::dotted(&at), why)
}

/// Where the song that uses everything, with one thing in its file changed, is at
/// fault, and why.
fn fault_in_everything(change: impl FnOnce(&mut Value)) -> (String, Why) {
    let mut file: Value = serde_json::from_slice(&encode(&everything())).unwrap();
    change(&mut file);
    fault_in(&serde_json::to_vec(&file).unwrap())
}

/// Where the rack the song that uses everything adds is in its file's list of racks.
fn pads_at(file: &Value) -> usize {
    let racks = file["mixer"]["racks"].as_array().unwrap();
    let pads = json!(PADS.number());
    racks.iter().position(|rack| rack["id"] == pads).unwrap()
}

#[test]
fn the_built_in_sketch_reads_back_as_it_was_written() {
    let sketch = Project::sketch();
    assert_eq!(decode(&encode(&sketch)), Ok(sketch));
}

#[test]
fn a_song_that_uses_everything_reads_back_as_it_was_written() {
    let song = everything();
    let bytes = encode(&song);
    let read = decode(&bytes).unwrap();
    assert_eq!(read.song(), song.song());
    assert_eq!(read.nodes(), song.nodes());
    assert_eq!(read.mixer(), song.mixer());
    assert_eq!(read.arrangement(), song.arrangement());
    assert_eq!(read.modulations(), song.modulations());
    assert_eq!(read.macros(), song.macros());
    assert_eq!(read, song);
    // What is written is what writing it again gives.
    assert_eq!(encode(&read), bytes);
}

#[test]
fn a_parameter_is_written_under_its_name_in_the_form_it_is_kept() {
    let file: Value = serde_json::from_slice(&encode(&everything())).unwrap();
    let saw = &file["mixer"]["racks"][0];
    assert_eq!(saw["strip"]["params"], json!({"gain": 1.0, "pan": 0.0}));
    let zone = &saw["instrument"]["zones"][0];
    assert_eq!(zone["params"]["voice_mode"], json!("mono"));
    assert_eq!(zone["params"]["legato"], json!(true));
    assert_eq!(zone["modules"][0]["params"]["waveform"], json!("pulse"));

    // A parameter held by a section is kept the way the parameter itself is.
    let pins = &file["arrangement"]["sections"][0]["settings"]["pins"];
    let mode = json!({"mixer": {"effect": {"device": 1, "param": "delay_mode"}}});
    let Kept::Name(held) = EffectParam::DelayMode.spec().keep(1.0) else {
        panic!("a delay's mode is kept by name");
    };
    assert_eq!(pins[0]["value"], json!(-0.5));
    assert_eq!(pins[1], json!({"address": mode, "value": held}));

    // What is left unset is left out.
    let lanes = &file["arrangement"]["lanes"];
    assert_eq!(lanes[0].get("params"), None);
    assert_eq!(
        lanes[3]["params"],
        json!({"transpose": -12.0, "dynamics": 0.8})
    );
}

#[test]
fn only_a_file_in_this_format_is_read() {
    assert_eq!(
        fault(|file| file["format"] = json!(3)),
        ("format".into(), Why::Version(3))
    );
    assert_eq!(fault_in(b"{}"), ("format".into(), Why::Missing));
}

/// Where the JSON reader stopped, as the line and the column of the whole file.
fn stopped(bytes: &[u8]) -> (usize, usize) {
    match fault_in(bytes) {
        (at, Why::NotJson { line, column, .. }) if at.is_empty() => (line, column),
        fault => panic!("what the JSON reader refuses is found where it stopped, not {fault:?}"),
    }
}

#[test]
fn text_that_is_not_json_is_found_by_its_line_and_column() {
    assert_eq!(stopped(b"{\"format\": 4,\n  \"song\": [1 2]}"), (2, 14));
    let why = |bytes: &[u8]| match fault_in(bytes) {
        (_, Why::NotJson { stopped, .. }) => stopped,
        fault => panic!("text that is not JSON is said to be, not {fault:?}"),
    };
    assert_eq!(
        why(b"{\"format\": 4,\n  \"song\": [1 2]}"),
        Unparsed::Invalid
    );
    assert_eq!(stopped(b"{\"format\": 4,"), (1, 13));
    assert_eq!(why(b"{\"format\": 4,"), Unparsed::Ended);
    assert_eq!(why(b"{\"format\": 1e400}"), Unparsed::Invalid);
    // A file ends with a break, and what follows it is refused where it starts.
    let more = [encode(&Project::sketch()), b"{}".to_vec()].concat();
    let last = more.split(|&byte| byte == b'\n').count();
    assert_eq!(stopped(&more), (last, 1));

    // Columns count from one, and text that ends where a line starts ends at its first.
    assert_eq!(stopped(b""), (1, 1));
    assert_eq!(stopped(b"{\n"), (2, 1));
}

#[test]
fn json_no_value_holds_is_found_where_the_json_reader_stopped() {
    let song = |song: &str| format!("{{\"format\": 4,\n  \"song\": {song}}}");
    let tempo = song("{\"tempo\": 1e400}");
    assert_eq!(stopped(tempo.as_bytes()), (2, 25));
    let title = song("{\"title\": \"\\ud800\"}");
    assert_eq!(stopped(title.as_bytes()), (2, 28));
}

#[test]
fn what_the_shape_of_a_file_has_no_place_for_or_needs_is_found_by_its_path() {
    let colour = fault(|file| file["song"]["colour"] = json!("red"));
    assert_eq!(colour, ("song.colour".into(), Why::Unknown));
    let untitled = fault(|file| drop(file["song"].as_object_mut().unwrap().remove("title")));
    assert_eq!(untitled, ("song.title".into(), Why::Missing));
    let twice = br#"{"format": 4, "song": {"title": "A", "title": "B"}}"#;
    assert_eq!(fault_in(twice), ("song.title".into(), Why::Twice));

    let at_the_root = fault_in(br#"{"format": 4, "format": 4}"#);
    assert_eq!(at_the_root, ("format".into(), Why::Twice));
    let rack = "mixer.racks[0]";
    let follows = fault(|file| {
        let saw = &mut file["mixer"]["racks"][0]["strip"]["chain"];
        *saw = json!([{"id": 1, "name": "Drive", "kind": "drive", "params": {}, "follows": 1}]);
    });
    assert_eq!(
        follows,
        (format!("{rack}.strip.chain[0].follows"), Why::Unknown)
    );
}

#[test]
fn a_value_of_another_kind_than_its_place_holds_is_found_where_it_is() {
    let not = |change: fn(&mut Value)| fault(change);
    assert_eq!(
        not(|file| file["song"]["bars"] = json!("sixteen")),
        ("song.bars".into(), Why::Not(Kind::Number))
    );
    assert_eq!(
        not(|file| file["song"]["bars"] = json!(-1)),
        ("song.bars".into(), Why::Not(Kind::Number))
    );
    assert_eq!(
        not(|file| file["song"]["title"] = json!(7)),
        ("song.title".into(), Why::Not(Kind::Text))
    );
    assert_eq!(
        not(|file| file["song"]["title"] = json!(null)),
        ("song.title".into(), Why::Not(Kind::Text))
    );
    assert_eq!(
        not(|file| file["nodes"] = json!({})),
        ("nodes".into(), Why::Not(Kind::List))
    );
    assert_eq!(
        not(|file| file["song"]["timing"] = json!("bar")),
        ("song.timing".into(), Why::Not(Kind::Structure))
    );
    assert_eq!(
        not(|file| file["mixer"]["racks"][0]["instrument"]["zones"][0]["muted"] = json!(1)),
        (
            "mixer.racks[0].instrument.zones[0].muted".into(),
            Why::Not(Kind::Switch)
        )
    );
    // A number is read as the nearest value its place holds, and one past the range of
    // its place is refused.
    assert_eq!(
        not(|file| file["mixer"]["racks"][0]["sends"] = json!([{"target": 2, "amount": 1e39}])),
        (
            "mixer.racks[0].sends[0].amount".into(),
            Why::Not(Kind::Number)
        )
    );
    assert_eq!(
        not(|file| file["song"]["timing"]["late_tolerance_steps"] = json!(4_294_967_296_u64)),
        (
            "song.timing.late_tolerance_steps".into(),
            Why::Not(Kind::Number)
        )
    );
}

#[test]
fn a_value_nested_however_deep_is_read_without_running_out_of_room() {
    let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let in_params = |depth: usize| {
        let mut file = sketch_with(|_| {});
        let at = b"\"params\":{";
        let place = file
            .windows(at.len())
            .position(|bytes| bytes == at)
            .unwrap()
            + at.len();
        let unknown = format!("\"p\": {}, ", nested(depth));
        file.splice(place..place, unknown.bytes());
        decode(&file).unwrap_err().why
    };
    for depth in [100, 1_000_000] {
        assert_eq!(in_params(depth), Why::Param(ParamError::Absent));
    }
    let song = fault_in(format!("{{\"format\": 4, \"song\": {}}}", nested(1_000_000)).as_bytes());
    assert_eq!(song, ("song".into(), Why::Not(Kind::Structure)));
}

#[test]
fn a_structure_is_written_as_one_and_never_as_a_list() {
    let timing = fault(|file| file["song"]["timing"] = json!([{"bar": null}, "now", 1]));
    assert_eq!(timing, ("song.timing".into(), Why::Not(Kind::Structure)));
    let key = fault(|file| file["song"]["key"] = json!([62, [0, 2, 3, 5, 7, 8, 10]]));
    assert_eq!(key, ("song.key".into(), Why::Not(Kind::Structure)));
    let whole = fault_in(b"[4]");
    assert_eq!(whole, (String::new(), Why::Not(Kind::Structure)));
}

#[test]
fn a_choice_is_its_name_or_a_structure_under_its_name() {
    let launch = "song.timing.launch";
    let chosen = |value: Value| fault(move |file| file["song"]["timing"]["launch"] = value);
    assert_eq!(
        chosen(json!("barr")),
        (launch.into(), Why::Not(Kind::Choice))
    );
    assert_eq!(chosen(json!(3)), (launch.into(), Why::Not(Kind::Choice)));
    assert_eq!(chosen(json!({})), (launch.into(), Why::Not(Kind::Choice)));
    assert_eq!(
        chosen(json!({"bar": null})),
        (launch.into(), Why::Not(Kind::Choice))
    );
    assert_eq!(
        chosen(json!("cycle")),
        (launch.into(), Why::Not(Kind::Choice))
    );
    assert_eq!(
        chosen(json!({"bars": {"count": 2}, "beat": null})),
        (format!("{launch}.beat"), Why::Unknown)
    );
    assert_eq!(
        chosen(json!({"bars": {}})),
        (format!("{launch}.bars.count"), Why::Missing)
    );
    assert_eq!(
        chosen(json!({"cycle": {"node": 0}})),
        (format!("{launch}.cycle.node"), Why::Not(Kind::Identity))
    );
}

#[test]
fn a_value_wrong_on_its_own_is_found_where_it_is() {
    assert_eq!(
        fault(|file| file["nodes"][0]["id"] = json!(0)),
        ("nodes[0].id".into(), Why::Not(Kind::Identity))
    );
    assert_eq!(
        fault(|file| file["nodes"][0]["name"] = json!("  ")),
        ("nodes[0].name".into(), Why::Name(NameError::Empty))
    );
    assert_eq!(
        fault(|file| file["song"]["end"] = json!("Loop")),
        ("song.end".into(), Why::Not(Kind::Choice))
    );
    assert_eq!(
        fault(|file| file["song"]["meter"] = json!("4 over 4")),
        ("song.meter".into(), Why::Not(Kind::Meter))
    );
    let module = "mixer.racks[0].instrument.zones[0].modules[0]";
    assert_eq!(
        fault(|file| {
            file["mixer"]["racks"][0]["instrument"]["zones"][0]["modules"][0]["id"] = json!(65_537);
        }),
        (format!("{module}.id"), Why::Not(Kind::Identity))
    );
}

#[test]
fn a_parameter_at_fault_is_found_by_its_name() {
    let params = |file: &mut Value| file["mixer"]["racks"][0]["strip"]["params"].take();
    let at = |name: &str| format!("mixer.racks[0].strip.params.{name}");

    let unknown = fault(|file| file["mixer"]["racks"][0]["strip"]["params"]["width"] = json!(1.0));
    assert_eq!(unknown, (at("width"), Why::Param(ParamError::Absent)));

    let (found, why) =
        fault(|file| file["mixer"]["racks"][0]["strip"]["params"]["gain"] = json!(99.0));
    assert_eq!(found, at("gain"));
    assert!(
        matches!(why, Why::Param(ParamError::Refused(Refusal::OutOfRange(_)))),
        "{why:?}"
    );

    // A choice is kept by name and a number by number, and neither reads as the other.
    let waveform = "mixer.racks[0].instrument.zones[0].modules[0].params.waveform";
    let numbered = fault(|file| {
        file["mixer"]["racks"][0]["instrument"]["zones"][0]["modules"][0]["params"]["waveform"] =
            json!(2.0);
    });
    assert_eq!(numbered, (waveform.into(), Why::Not(Kind::Choice)));
    let named = fault(|file| file["mixer"]["racks"][0]["strip"]["params"]["gain"] = json!("loud"));
    assert_eq!(named, (at("gain"), Why::Not(Kind::Number)));
    let nothing = fault(|file| file["mixer"]["racks"][0]["strip"]["params"]["gain"] = json!(null));
    assert_eq!(nothing, (at("gain"), Why::Not(Kind::Number)));

    // A parameter left out rests where a new strip has it.
    let bytes = sketch_with(|file| {
        params(file);
        file["mixer"]["racks"][0]["strip"]["params"] = json!({});
    });
    let read = decode(&bytes).unwrap();
    let saw = read.mixer().rack(SAW).unwrap();
    assert_eq!(
        saw.strip().param(StripParam::Gain),
        StripParam::Gain.spec().default()
    );
}

#[test]
fn a_value_wrong_where_it_lies_is_found_where_it_lies() {
    let steps = "nodes[0].body.notes.steps";
    let twice = fault(|file| {
        let steps = file["nodes"][0]["body"]["notes"]["steps"]
            .as_array_mut()
            .unwrap();
        steps.push(steps[0].clone());
    });
    assert_eq!(twice, (format!("{steps}[5]"), Why::Twice));

    let tone = format!("{steps}[0].notes[0].tones[0]");
    let both = fault(|file| {
        file["nodes"][0]["body"]["notes"]["steps"][0]["notes"][0]["tones"][0]["key"] = json!(60);
    });
    assert_eq!(both, (tone.clone(), Why::Not(Kind::Pitch)));
    let loud = fault(|file| {
        file["nodes"][0]["body"]["notes"]["steps"][0]["notes"][0]["tones"][0]["velocity"] =
            json!(1.5);
    });
    assert_eq!(loud, (format!("{tone}.velocity"), Why::Not(Kind::Velocity)));

    let (at, why) = fault(|file| file["nodes"][0]["body"]["notes"]["length"] = json!(0));
    assert_eq!(at, "nodes[0].body");
    assert!(matches!(why, Why::Node(_)), "{why:?}");

    let (at, why) = fault(|file| file["mixer"]["racks"][0]["output"] = json!({"rack": 99}));
    assert_eq!(at, "mixer");
    assert!(matches!(why, Why::Project(Refused::Mixer(_))), "{why:?}");

    let (at, why) = fault(|file| file["arrangement"]["sheet"][0]["length"] = json!(0));
    assert_eq!(at, "arrangement.sheet[0]");
    assert!(matches!(why, Why::Item(_)), "{why:?}");

    // What is wrong only with the parts side by side is a fault of the whole file.
    let (at, why) = fault(|file| file["arrangement"]["lanes"][0]["rack"] = json!(4));
    assert_eq!(at, "");
    assert!(
        matches!(why, Why::Project(Refused::Unplayable { .. })),
        "{why:?}"
    );
}

#[test]
fn a_held_parameter_is_read_against_the_project_it_is_in() {
    let pins = "arrangement.sections[0].settings.pins";
    let pinned = |pins: Value| {
        fault(move |file| file["arrangement"]["sections"][0]["settings"] = json!({ "pins": pins }))
    };
    let tempo = json!({"song": "tempo"});

    let absent = pinned(json!([{"address": {"macro": 3}, "value": 0.5}]));
    assert_eq!(
        absent,
        (format!("{pins}[0].address"), Why::Param(ParamError::Absent))
    );
    let no_slot = pinned(json!([{"address": {"macro": 9}, "value": 0.5}]));
    assert_eq!(
        no_slot,
        (
            format!("{pins}[0].address.macro"),
            Why::Not(Kind::MacroSlot)
        )
    );
    let named = pinned(json!([{"address": tempo, "value": "fast"}]));
    assert_eq!(named, (format!("{pins}[0].value"), Why::Not(Kind::Number)));
    let twice = pinned(json!([
        {"address": tempo, "value": 100.0},
        {"address": tempo, "value": 120.0}
    ]));
    assert_eq!(twice, (format!("{pins}[1]"), Why::Twice));

    let bytes = sketch_with(|file| {
        file["arrangement"]["sections"][0]["settings"] =
            json!({"pins": [{"address": tempo, "value": 100.0}]});
    });
    let read = decode(&bytes).unwrap();
    let seed = read.arrangement().section(SEED).unwrap();
    let held = seed.settings.pins.get(Address::Song(ConductorParam::Tempo));
    assert_eq!(held, Some(100.0));
}

#[test]
fn whatever_is_wrong_with_a_value_of_a_project_is_found_at_it() {
    // Where a value right on its own is wrong beside the others its owner holds, the
    // owner refuses the whole that holds them.
    let whole = |held: &Place, why: &Why| {
        matches!(
            (crate::sweep::named(held), why),
            (Some("arrangement"), Why::Project(Refused::Arrangement(_)))
                | (
                    Some("sheet"),
                    Why::Item(_) | Why::Project(Refused::Arrangement(_))
                )
                | (Some("body"), Why::Node(_))
                | (Some("steps"), Why::Twice)
                | (Some("condition"), Why::Not(Kind::Condition))
                | (Some("scale"), Why::Not(Kind::Scale))
                | (Some("zones"), Why::Graph(_))
                | (Some("keys" | "velocities"), Why::Not(Kind::Range))
                | (Some("slices"), Why::Not(Kind::Slices))
                | (Some("bindings"), Why::Binding(_))
        )
    };
    crate::sweep::sweep(&encode(&everything()), decode, whole);
}

#[test]
fn what_is_held_once_is_refused_where_it_is_written_again() {
    let stand_ins = "arrangement.sections[0].settings.stand_ins";
    let stood_in = fault_in_everything(|file| {
        let settings = &mut file["arrangement"]["sections"][0]["settings"];
        let stand_ins = settings["stand_ins"].as_array_mut().unwrap();
        let again = json!({"node": MOTIF.number(), "stand_in": OFFBEATS.number()});
        stand_ins.push(again);
    });
    assert_eq!(stood_in, (format!("{stand_ins}[1]"), Why::Twice));

    let bound = fault_in_everything(|file| {
        let bindings = file["macros"][0]["bindings"].as_array_mut().unwrap();
        let again = json!({"target": bindings[2]["target"].clone(), "from": 0.0, "to": 1.0});
        bindings.push(again);
    });
    assert_eq!(bound, ("macros[0].bindings[3]".into(), Why::Twice));
}

#[test]
fn slices_are_written_in_order_of_frame_each_at_a_frame_of_its_own() {
    let file: Value = serde_json::from_slice(&encode(&everything())).unwrap();
    let pads = pads_at(&file);
    let at = format!("mixer.racks[{pads}].instrument.zones[0].modules[0].sample.slices");
    let sliced = |change: fn(&mut Vec<Value>)| {
        fault_in_everything(|file| {
            let sampler = &mut file["mixer"]["racks"][pads]["instrument"]["zones"][0]["modules"][0];
            change(sampler["sample"]["slices"].as_array_mut().unwrap());
        })
    };
    let slices = (at, Why::Not(Kind::Slices));
    assert_eq!(sliced(|slices| slices.reverse()), slices);
    assert_eq!(sliced(|slices| slices.push(slices[1].clone())), slices);
}

#[test]
fn what_a_file_writes_one_way_is_refused_written_another() {
    // A node read as itself is written as no stand-in, and one standing in for itself
    // is refused as the model refuses it.
    let stand_in = "arrangement.sections[0].settings.stand_ins[0]";
    let itself = fault_in_everything(|file| {
        let settings = &mut file["arrangement"]["sections"][0]["settings"];
        settings["stand_ins"][0]["stand_in"] = json!(MOTIF.number());
    });
    let refused = section::Refused::StandInForItself(MOTIF);
    assert_eq!(itself, (stand_in.into(), Why::Settings(refused)));

    // A name is written as itself, with no space around it.
    let padded = fault(|file| file["nodes"][0]["name"] = json!("Motif "));
    assert_eq!(
        padded,
        ("nodes[0].name".into(), Why::Name(NameError::Unseen))
    );
}

mod largest;
