//! Zones, notes and samples for the tests of the voice: modules and cables given by
//! number, and everything built in memory.

use super::{ModularVoice, SampleSource, Samples, Struck, VoiceStart, ZoneTriggerSpec};
use cadence_dsp::env::TriggerMode;
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::sampler_voice::SampleFrames;
use cadence_dsp::tempo::Bpm;
use cadence_id::{id, CableId, ModuleId, RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_sound::instrument::{
    cable_amount_spec, Cable, Common, EnvModule, FilterModule, Graph, InPort, Instrument,
    LfoModule, LfoShape, Module, ModuleKind, ModuleKindTag, ModuleParam, NoiseModule, OutModule,
    PartName, PitchTracking, Playing, RackParam, SamplerModule, SamplerParams, VcaModule,
    VcoModule, VoiceMode, Zone, ZoneParam,
};
use cadence_sound::sample::{ModuleSampleKey, SampleData, SampleMetadata};
use std::f64::consts::TAU;
use std::sync::Arc;

/// The rack and the zone a voice of a test plays, unless the test says another rack.
const RACK: RackId = id!(RackId(1));
const ZONE: ZoneId = id!(ZoneId(1));

pub(crate) fn m(number: u16) -> ModuleId {
    ModuleId::new(number).expect("a module of a test is numbered from one")
}

pub(super) fn c(number: u16) -> CableId {
    CableId::new(number).expect("a cable of a test is numbered from one")
}

pub(crate) fn module(number: u16, name: &str, kind: ModuleKind) -> Module {
    Module::new(m(number), PartName::new(name).expect("a short name"), kind)
}

pub(crate) fn cable(number: u16, from: u16, to: u16, port: InPort, amount: f32) -> Cable {
    Cable::new(c(number), m(from), m(to), port, amount)
}

/// The settings of a sampler that plays the sample at `path`.
pub(crate) fn sampler(path: Option<&str>, params: SamplerParams) -> ModuleKind {
    ModuleKind::Sampler(SamplerModule {
        path: path.map(str::to_owned),
        params,
        ..SamplerModule::default()
    })
}

pub(crate) fn build_zone(modules: Vec<Module>, cables: Vec<Cable>) -> Zone {
    let graph = Graph::new(modules, cables).expect("the modules and cables of a test fit");
    Zone::new(PartName::new("Test").expect("a short name"), graph)
}

/// A sine into a VCA of gain two that feeds itself twice over, a frame late, so what
/// goes round the loop is four times as loud each frame.
pub(crate) fn runaway_zone(out_gain_db: f32, out_pan: f32) -> Zone {
    build_zone(
        vec![
            module(
                1,
                "Sine",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    pitch_tracking: PitchTracking::Fixed,
                    fixed_hz: 220.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "LoopVCA",
                ModuleKind::Vca(VcaModule {
                    gain: 2.0,
                    bias: 0.0,
                }),
            ),
            module(
                3,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: out_gain_db,
                    pan: out_pan,
                    spread: 0.0,
                }),
            ),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 2, InPort::In, 2.0),
            cable(3, 2, 3, InPort::In, 1.0),
        ],
    )
}

/// The zone of the default synth: a VCO (1) through a filter (2) and a VCA (3) to the
/// output (6), an envelope (4) on the VCA and another (5) on the filter by cable 5.
pub(crate) fn default_synth_zone() -> Zone {
    Instrument::default_synth().first().1.clone()
}

/// The zone of the acid bass: as the default synth's, with an acid filter that the
/// second envelope sweeps, played one note at a time.
pub(super) fn acid_zone() -> Zone {
    Instrument::acid_303().first().1.clone()
}

/// Changes the settings of one module of a zone.
pub(crate) fn adjust(zone: &mut Zone, module: u16, change: impl FnOnce(&mut ModuleKind)) {
    let id = m(module);
    let mut kind = zone
        .graph()
        .module(id)
        .expect("a module of the zone")
        .kind
        .clone();
    change(&mut kind);
    let taken = zone.graph_mut().set_settings(id, kind);
    taken.expect("settings the module takes");
}

/// Changes how much one cable of a zone carries.
pub(super) fn set_amount(zone: &mut Zone, cable: u16, amount: f32) {
    let id = c(cable);
    let graph = zone.graph();
    let cables = graph.cables().iter().map(|held| Cable {
        amount: if held.id == id { amount } else { held.amount },
        ..*held
    });
    let moved = Graph::new(graph.modules().to_vec(), cables.collect());
    *zone.graph_mut() = moved.expect("an amount the cable carries");
}

pub(super) fn start(note: u8, gate_frames: Option<u32>) -> VoiceStart {
    VoiceStart {
        note: MidiNote::new(note).expect("a note"),
        velocity: Struck::new(0.9),
        gate_frames,
        seed: 0x1234_abcd,
        clock_seconds: 1.25,
        glide_from_pitch: None,
    }
}

/// The samples of a rack's first zone.
pub(super) fn in_rack(rack: u64) -> SampleSource {
    SampleSource::Rack {
        rack: RackId::new(rack).expect("a rack of a test is numbered from one"),
        zone: ZONE,
    }
}

pub(super) fn sample_key(rack: u64, zone: u16, module: u16) -> ModuleSampleKey {
    ModuleSampleKey {
        rack: RackId::new(rack).expect("a rack of a test is numbered from one"),
        zone: ZoneId::new(zone).expect("a zone of a test is numbered from one"),
        module: m(module),
    }
}

/// A zone as a note plays it, with nothing moved or held: its samples are those of the
/// first zone of rack 1.
pub(super) fn spec(zone: &Zone, bpm: f64) -> ZoneTriggerSpec<'_> {
    ZoneTriggerSpec {
        zone,
        samples: SampleSource::Rack {
            rack: RACK,
            zone: ZONE,
        },
        bpm: Bpm::clamped(bpm),
        playing: zone.playing(),
        common: Common::default(),
    }
}

/// What an instrument does to its voices when it is at rest but for its tuning.
pub(super) fn tuned(semitones: f32) -> Common {
    let mut common = Common::default();
    let taken = common.set_param(RackParam::Tune, semitones);
    taken.expect("a tuning an instrument takes");
    common
}

/// How a zone plays a note, but for where it puts it in the stereo field.
pub(super) fn panned(zone: &Zone, pan: f32) -> Playing {
    let mut playing = zone.playing();
    playing.set_position(ZoneParam::Pan, ZoneParam::Pan.spec().normalize(pan));
    playing
}

/// A voice made at `sample_rate` and started on this note from rest.
pub(super) fn sounding(
    sample_rate: f64,
    spec: &ZoneTriggerSpec<'_>,
    start: VoiceStart,
) -> Box<ModularVoice> {
    let mut voice = ModularVoice::idle(sample_rate);
    voice.stage(spec).start(start);
    voice
}

/// A bank as a voice renders from it, with no sample auditioned.
pub(super) fn of(bank: &SampleBank) -> Samples<'_> {
    Samples {
        bank,
        preview: None,
    }
}

pub(crate) fn sample(
    sample_rate: u32,
    left: Box<[f32]>,
    right: Option<Box<[f32]>>,
) -> Arc<SampleData> {
    let audio = SampleFrames::new(sample_rate, left, right).expect("channels of one length");
    let sample = SampleData::new(audio, SampleMetadata::default());
    Arc::new(sample.expect("a sample of at least one frame"))
}

/// A mono sine.
pub(crate) fn synthetic_sample(frames: usize, sample_rate: u32, freq_hz: f64) -> Arc<SampleData> {
    let left: Box<[f32]> = (0..frames)
        .map(|i| (TAU * freq_hz * i as f64 / f64::from(sample_rate)).sin() as f32)
        .collect::<Vec<_>>()
        .into_boxed_slice();
    sample(sample_rate, left, None)
}

/// The power of one frequency in a Hann-windowed stretch of signal.
pub(crate) fn dft_power(samples: &[f64], freq_hz: f64, sr: f64) -> f64 {
    let n = samples.len();
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &val) in samples.iter().enumerate() {
        let win = 0.5 - 0.5 * (TAU * i as f64 / (n.saturating_sub(1).max(1)) as f64).cos();
        let phase = TAU * freq_hz * i as f64 / sr;
        re += val * win * phase.cos();
        im += val * win * phase.sin();
    }
    (re * re + im * im) / (n as f64).powi(2)
}

/// A sine through a 200 Hz lowpass and a VCA that closes in 5 ms, beside noise above
/// 4 kHz through a VCA that closes in 300 ms: the noise goes round the lowpass.
pub(super) fn body_and_noise_zone() -> Zone {
    build_zone(
        vec![
            module(
                1,
                "Body",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.8,
                    ..VcoModule::default()
                }),
            ),
            module(
                2,
                "LP",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 200.0,
                    ..FilterModule::default()
                }),
            ),
            module(3, "BodyVCA", ModuleKind::Vca(VcaModule::default())),
            module(
                4,
                "BodyEnv",
                ModuleKind::Env(EnvModule {
                    attack_ms: 0.2,
                    decay_ms: 5.0,
                    sustain: 0.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(
                5,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 4_000.0,
                    lowpass_hz: 18_000.0,
                    level: 0.8,
                }),
            ),
            module(6, "NoiseVCA", ModuleKind::Vca(VcaModule::default())),
            module(
                7,
                "NoiseEnv",
                ModuleKind::Env(EnvModule {
                    attack_ms: 0.2,
                    decay_ms: 300.0,
                    sustain: 0.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            module(8, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 2, 3, InPort::In, 1.0),
            cable(3, 4, 3, InPort::Cv, 1.0),
            cable(4, 3, 8, InPort::In, 1.0),
            cable(5, 5, 6, InPort::In, 1.0),
            cable(6, 7, 6, InPort::Cv, 1.0),
            cable(7, 6, 8, InPort::In, 1.0),
        ],
    )
}

/// A VCO through a lowpass whose cutoff an LFO sweeps.
pub(super) fn lfo_swept_filter_zone() -> Zone {
    build_zone(
        vec![
            module(1, "VCO", ModuleKind::Vco(VcoModule::default())),
            module(
                2,
                "LPF",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 1_200.0,
                    resonance: 0.35,
                    mix: 0.75,
                    ..FilterModule::default()
                }),
            ),
            module(
                3,
                "ModLfo",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Sine,
                    rate_hz: 6.0,
                    retrigger: true,
                    bipolar: true,
                    ..LfoModule::default()
                }),
            ),
            module(4, "Out", ModuleKind::Out(OutModule::default())),
        ],
        vec![
            cable(1, 1, 2, InPort::In, 1.0),
            cable(2, 3, 2, InPort::Cv, 1.5),
            cable(3, 2, 4, InPort::In, 1.0),
        ],
    )
}

/// A voice of the default synth whose note holds the filter's cutoff at 7 kHz and the
/// envelope's cable into the filter at two octaves, a tenth of a second after the zone
/// under it was given a pulse wave, a cutoff of 200 Hz, a resonance of 0.75 and nothing
/// on that cable.
pub(super) fn held_voice_following_an_edited_zone() -> Box<ModularVoice> {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let mut zone = default_synth_zone();

    let mut voice = ModularVoice::idle(sr);
    let mut staged = voice.stage(&spec(&zone, 120.0));
    let cutoff = ModuleParam::Cutoff.spec().normalize(7_000.0);
    staged.dial(m(2), ModuleParam::Cutoff, cutoff, true);
    let two_octaves = cable_amount_spec(ModuleKindTag::Filter, InPort::Cv).normalize(2.0);
    staged.cable(c(5), two_octaves, true);
    staged.start(start(60, None));

    adjust(&mut zone, 1, |kind| {
        if let ModuleKind::Vco(vco) = kind {
            vco.waveform = Waveform::Pulse;
        }
    });

    adjust(&mut zone, 2, |kind| {
        if let ModuleKind::Filter(flt) = kind {
            flt.cutoff_hz = 200.0;
            flt.resonance = 0.75;
        }
    });

    set_amount(&mut zone, 5, 0.0);

    voice.follow_zone(&zone, zone.playing(), Common::default());
    for _ in 0..4800 {
        voice.next_frame(of(&bank));
    }
    voice
}

/// A voice struck on the default synth with this waveform, cutoff and resonance (its
/// own where none is given), and the envelope's cable into the filter at two octaves, a
/// tenth of a second after it was struck, as [`held_voice_following_an_edited_zone`] is.
pub(super) fn struck_as_held(
    waveform: Waveform,
    cutoff_hz: f32,
    resonance: Option<f32>,
) -> Box<ModularVoice> {
    let bank = SampleBank::default();
    let mut zone = default_synth_zone();
    adjust(&mut zone, 1, |kind| {
        if let ModuleKind::Vco(vco) = kind {
            vco.waveform = waveform;
        }
    });
    adjust(&mut zone, 2, |kind| {
        if let ModuleKind::Filter(flt) = kind {
            flt.cutoff_hz = cutoff_hz;
            flt.resonance = resonance.unwrap_or(flt.resonance);
        }
    });
    set_amount(&mut zone, 5, 2.0);
    let mut voice = sounding(48_000.0, &spec(&zone, 120.0), start(60, None));
    for _ in 0..4800 {
        voice.next_frame(of(&bank));
    }
    voice
}

/// How far apart what two voices play over their next 960 frames on the left is at
/// most, as a share of the loudest the first plays.
pub(super) fn apart(one: &mut ModularVoice, other: &mut ModularVoice) -> f64 {
    let bank = SampleBank::default();
    let mut loudest = 0.0_f64;
    let mut most = 0.0_f64;
    for _ in 0..960 {
        let (a, b) = (one.next_frame(of(&bank))[0], other.next_frame(of(&bank))[0]);
        loudest = loudest.max(f64::from(a.abs()));
        most = most.max(f64::from((a - b).abs()));
    }
    most / loudest
}

/// A zone played one note at a time, tied and gliding over 60 ms, with a 100 ms attack;
/// the same zone with a 200 ms attack and a 20 ms release; and a voice on note 38 of the
/// first, a quarter of the way up its attack.
pub(super) fn gliding_mono_note() -> (Zone, Zone, Box<ModularVoice>) {
    let sr = 48_000.0;
    let bank = SampleBank::default();
    let mut zone = default_synth_zone();
    zone.set_voice(
        zone.playing()
            .voice()
            .with_voice_mode(VoiceMode::Mono)
            .with_legato(true)
            .with_glide_ms(60.0)
            .unwrap(),
    );
    adjust(&mut zone, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.attack_ms = 100.0;
            amp.decay_ms = 200.0;
            amp.sustain = 0.8;
            amp.release_ms = 400.0;
        }
    });

    let mut voice = sounding(sr, &spec(&zone, 120.0), start(38, None));
    // Run 1200 frames = 25 ms = 25% of 100 ms attack.
    for _ in 0..1200 {
        voice.next_frame(of(&bank));
    }
    // A legato take-over onto the second zone carries the 25% level into its attack,
    // leaving 75% * 200 ms = 150 ms (7200 frames) of it, while the pitch glides.
    let mut next_zone = zone.clone();
    adjust(&mut next_zone, 4, |kind| {
        if let ModuleKind::Env(amp) = kind {
            amp.attack_ms = 200.0;
            amp.release_ms = 20.0;
        }
    });

    (zone, next_zone, voice)
}
