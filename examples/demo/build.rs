//! Reproducible builder for Cadence's flagship modern melodic EDM showcase: **"Afterglow"**.
//!
//! 64 bars · 128 BPM · F natural minor (~2:00 full journey).
//! Demonstrates Cadence's full production stack:
//! - Retained node algebra (`Harmony` driving harmonic layers via `Follow`, `Mask`, `Arp`,
//!   `RangeFold`, `Shape`, `Velocity`, `Control`, `Stack`, `Every`, `Concat`, `Ratchet`, `Swing`,
//!   `Chance`, `Euclidean`, `SeededValues`, and sub-step/retrigger `NoteEvent` flourishes)
//! - Reusable `Section` sheets (`Build ×2`, `Drop ×2`) over song-level `Chords` and `Arp` lanes,
//!   with `Item::Silence` pre-drop breaths, `SectionInstance.values` (`ArpRate = 2` on Build 2 &
//!   Climax), and `SectionInstance.overrides`
//! - First-class MIT **`RackPatch`** (`EDM Kit` referencing relative `../../factory-samples/edm-kit/`
//!   WAVs) with stereo zone layout, hi-hat choke group 1, 7 folded kit lanes, and per-note
//!   `TransformOp::Control` locks resolved via curated `panel_pins`
//! - 6 playable & automated **Project Macros** (`M1 Filter Lift`, `M2 Drop Wash`, `M3 Kit Crisp`,
//!   `M4 Bass Grit`, `M5 Space Air`, `M6 Gate Pump`) driving synths, sends, zones, and rhythmic `Filter`
//! - Studio bus mixing & mastering (20 FX across 9 Audio channels, 2 Groups, 2 Returns & Master:
//!   `Compressor`, `Drive`, `Eq`, rhythmic `Filter`, `Chorus`, `Delay(PingPong)`, `Reverb`, and
//!   `Master Limiter` at `-0.8 dBFS` ceiling), plus dedicated `FX Sweep` riser/downlifter lane
//!   and 5 lane-triggered sidechain `Duck` envelopes off the sculpted F1 Analog Kick.
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-demo -- --analyze
//! ```

use anyhow::{ensure, Result};
use cadence_core::assets::load_project_samples;
use cadence_core::dsp::lin_to_db_f64;
use cadence_core::macros::{MacroBinding, MacroControl};
use cadence_core::material::{
    write_document_json, ArpMode, ConductorSlots, ContextMode, Id, InstrumentInstance, Item, Lane,
    Launchable, LiveFlags, LiveTiming, MixerGraph, Modulation, Node, NodeBody, PhaseMode,
    Placement, Project, Section, SectionInstance, TransformOp, ValuePoint, ValueUnit, VoiceSlots,
    VERSION,
};
use cadence_core::mixer::{
    Channel, ChannelKind, ChannelParam, ChannelRef, ChannelSend, ChannelStrip, ChorusPatch,
    CompressorPatch, DelayMode, DelayPatch, DriveMode, DrivePatch, Duck, EffectDevice, EffectKind,
    EffectParam, EqPatch, FilterPatch, LimiterPatch, MasterChannel, ReverbPatch,
};
use cadence_core::music::{ChordTone, EndRule, NoteEvent, Pitch};
use cadence_core::params::{NodeParam, ParamAddress, ValueMode, VoiceSlotParam};
use cadence_core::rack::{
    drum_midi, normalize_cable_amount, EnvMode, EnvModule, FilterMode, FilterModule, InPort,
    LfoModule, LfoShape, ModuleKind, ModuleKindTag, ModuleParam, NoiseColor, NoiseModule,
    OutModule, PanelPin, PatchCable, PitchTracking, RackModule, RackParam, RackPatch, RackZone,
    SamplerModule, TriggerMode, VcaModule, VcoModule, VoiceMode, VoiceSettings, Waveform,
    ZoneParam,
};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::render_schedule_pcm;
use std::path::PathBuf;

const ROOT_MIDI: u8 = 53; // F3 (F natural minor)
const F_MINOR: [i8; 7] = [0, 2, 3, 5, 7, 8, 10];

// Stable ID for `Live Hats` (`Chance`) so its deterministic per-step hash stays fixed.
const LIVE_HATS_NODE_ID: Id = 78;

// Stable 1-based zone & module IDs inside `EDM Kit` Rack (used by Macros & Controls).
const ZONE_SD: u16 = 1;
const ZONE_CH: u16 = 3;
const ZONE_OH: u16 = 4;
const ZONE_RS: u16 = 9;
const KIT_SAMPLER_MOD: u16 = 1;
const KIT_FILTER_MOD: u16 = 2;

// Stable module & cable IDs inside synth Racks referenced by Macros & Modulations.
const BASS_FILTER_MOD: u16 = 4;
const SUPERSAW_FILTER_MOD: u16 = 3;
const LEAD_FILTER_MOD: u16 = 3;
const ARP_FILTER_MOD: u16 = 3;
const BELL_FM_CABLE: u16 = 7;
const FX_SWEEP_FILTER_MOD: u16 = 4;

fn fx(id: Id, name: &str, kind: EffectKind) -> EffectDevice {
    EffectDevice {
        id,
        name: name.into(),
        bypassed: false,
        kind,
    }
}

struct IdGen(std::cell::Cell<Id>);
impl IdGen {
    fn new() -> Self {
        Self(std::cell::Cell::new(0))
    }
    fn next(&self) -> Id {
        let mut next = self.0.get() + 1;
        if next == LIVE_HATS_NODE_ID {
            next += 1;
        }
        self.0.set(next);
        next
    }
}

fn note_ev(step: u32, degree: i16, velocity: f32, gate: f32) -> NoteEvent {
    NoteEvent::degree(step, degree)
        .with_velocity(velocity)
        .with_gate(gate)
}

fn chord_ev(step: u32, degrees: &[i16], velocity: f32, gate: f32) -> NoteEvent {
    note_ev(step, degrees[0], velocity, gate).with_chord(
        degrees[1..]
            .iter()
            .map(|&d| ChordTone {
                pitch: Pitch::degree(d),
                velocity,
                gate,
            })
            .collect(),
    )
}

fn drum_ev(step: u32, midi: u8, velocity: f32, gate: f32) -> NoteEvent {
    NoteEvent::midi(step, midi)
        .with_velocity(velocity)
        .with_gate(gate)
}

fn drum_chord_ev(step: u32, midis: &[u8], velocity: f32, gate: f32) -> NoteEvent {
    drum_ev(step, midis[0], velocity, gate).with_chord(
        midis[1..]
            .iter()
            .map(|&m| ChordTone {
                pitch: Pitch::Midi(m),
                velocity,
                gate,
            })
            .collect(),
    )
}

fn rhythm_from_str(pattern: &str) -> Vec<bool> {
    pattern
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| matches!(c, 'x' | 'X' | '1'))
        .collect()
}

fn value_points(pairs: &[(u32, f32)]) -> Vec<ValuePoint> {
    pairs
        .iter()
        .map(|&(step, value)| ValuePoint { step, value })
        .collect()
}

struct ZoneSpec<'a> {
    name: &'a str,
    midi: u8,
    file: &'a str,
    gain_db: f32,
    pan: f32,
    choke_group: Option<u8>,
    coarse_semitones: i16,
    cutoff_hz: f32,
    decay_ms: f32,
    sustain: f32,
}

fn single_zone_rack(zone: RackZone, panel_pins: Vec<PanelPin>) -> RackPatch {
    RackPatch {
        kit_name: String::new(),
        zones: vec![zone],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins,
    }
}

fn edm_zone(id: u16, spec: ZoneSpec<'_>) -> RackZone {
    let sampler = RackModule::new(
        KIT_SAMPLER_MOD,
        "Sampler",
        ModuleKind::Sampler(SamplerModule {
            path: Some(format!("../../factory-samples/edm-kit/{}", spec.file)),
            root_midi: spec.midi,
            coarse_semitones: spec.coarse_semitones,
            one_shot: true,
            ..SamplerModule::default()
        }),
    );
    let filter = RackModule::new(
        KIT_FILTER_MOD,
        "Filter",
        ModuleKind::Filter(FilterModule {
            mode: FilterMode::LowPass,
            cutoff_hz: spec.cutoff_hz,
            resonance: 0.04,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
        }),
    );
    let (modules, cables) = if spec.sustain < 0.01 {
        (
            vec![
                sampler,
                filter,
                RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
                RackModule::new(
                    4,
                    "Amp Env",
                    ModuleKind::Env(EnvModule {
                        mode: EnvMode::Adsr,
                        attack_ms: 0.1,
                        decay_ms: spec.decay_ms,
                        sustain: 0.0,
                        release_ms: 30.0,
                        trigger_mode: TriggerMode::OneShot,
                        ..EnvModule::default()
                    }),
                ),
                RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                PatchCable::new(1, KIT_SAMPLER_MOD, KIT_FILTER_MOD, InPort::In, 1.0),
                PatchCable::new(2, KIT_FILTER_MOD, 3, InPort::In, 1.0),
                PatchCable::new(3, 3, 5, InPort::In, 1.0),
                PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
            ],
        )
    } else {
        (
            vec![
                sampler,
                filter,
                RackModule::new(3, "Out", ModuleKind::Out(OutModule::default())),
            ],
            vec![
                PatchCable::new(1, KIT_SAMPLER_MOD, KIT_FILTER_MOD, InPort::In, 1.0),
                PatchCable::new(2, KIT_FILTER_MOD, 3, InPort::In, 1.0),
            ],
        )
    };
    RackZone {
        id,
        name: spec.name.into(),
        low_midi: spec.midi,
        high_midi: spec.midi,
        root_midi: spec.midi,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: spec.gain_db,
        pan: spec.pan,
        choke_group: spec.choke_group,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules,
        cables,
    }
}

fn edm_kit_rack() -> RackPatch {
    RackPatch {
        kit_name: "EDM Kit".into(),
        zones: vec![
            // z1: SD — snappy center snare
            edm_zone(
                1,
                ZoneSpec {
                    name: "SD",
                    midi: drum_midi::SD,
                    file: "02-sd.wav",
                    gain_db: -2.0,
                    pan: 0.0,
                    choke_group: None,
                    coarse_semitones: 0,
                    cutoff_hz: 16_500.0,
                    decay_ms: 180.0,
                    sustain: 1.0,
                },
            ),
            // z2: CP — glossy wide stadium clap
            edm_zone(
                2,
                ZoneSpec {
                    name: "CP",
                    midi: drum_midi::CP,
                    file: "08-cp.wav",
                    gain_db: -2.5,
                    pan: 0.0,
                    choke_group: None,
                    coarse_semitones: 0,
                    cutoff_hz: 18_500.0,
                    decay_ms: 260.0,
                    sustain: 1.0,
                },
            ),
            // z3: CH — tight swung closed hat (choke group 1)
            edm_zone(
                3,
                ZoneSpec {
                    name: "CH",
                    midi: drum_midi::CH,
                    file: "07-ch.wav",
                    gain_db: -4.5,
                    pan: 0.26,
                    choke_group: Some(1),
                    coarse_semitones: 0,
                    cutoff_hz: 15_500.0,
                    decay_ms: 95.0,
                    sustain: 0.85,
                },
            ),
            // z4: OH — shimmering offbeat open hat (choke group 1)
            edm_zone(
                4,
                ZoneSpec {
                    name: "OH",
                    midi: drum_midi::OH,
                    file: "11-oh.wav",
                    gain_db: -3.5,
                    pan: 0.32,
                    choke_group: Some(1),
                    coarse_semitones: 0,
                    cutoff_hz: 17_500.0,
                    decay_ms: 320.0,
                    sustain: 0.0,
                },
            ),
            // z5: CR — lush drop impact crash (left-center)
            edm_zone(
                5,
                ZoneSpec {
                    name: "CR",
                    midi: drum_midi::CB_OR_CR,
                    file: "09-cr.wav",
                    gain_db: -5.5,
                    pan: -0.28,
                    choke_group: None,
                    coarse_semitones: 0,
                    cutoff_hz: 16_500.0,
                    decay_ms: 600.0,
                    sustain: 1.0,
                },
            ),
            // z6: RD — silvery driving Climax ride (right-center)
            edm_zone(
                6,
                ZoneSpec {
                    name: "RD",
                    midi: drum_midi::CY_OR_RD,
                    file: "10-rd.wav",
                    gain_db: -6.0,
                    pan: 0.36,
                    choke_group: None,
                    coarse_semitones: 0,
                    cutoff_hz: 15_000.0,
                    decay_ms: 400.0,
                    sustain: 1.0,
                },
            ),
            // z7: LT — punchy low tom tuned to F minor (left)
            edm_zone(
                7,
                ZoneSpec {
                    name: "LT",
                    midi: drum_midi::LT,
                    file: "03-lt.wav",
                    gain_db: -3.5,
                    pan: -0.38,
                    choke_group: None,
                    coarse_semitones: -1,
                    cutoff_hz: 9_500.0,
                    decay_ms: 220.0,
                    sustain: 1.0,
                },
            ),
            // z8: HT — snappy high tom (right)
            edm_zone(
                8,
                ZoneSpec {
                    name: "HT",
                    midi: drum_midi::HT,
                    file: "05-ht.wav",
                    gain_db: -3.5,
                    pan: 0.34,
                    choke_group: None,
                    coarse_semitones: 1,
                    cutoff_hz: 12_000.0,
                    decay_ms: 180.0,
                    sustain: 1.0,
                },
            ),
            // z9: RS — syncopated woody rimshot (left-mid, modulated via ZoneParam P-locks)
            edm_zone(
                9,
                ZoneSpec {
                    name: "RS",
                    midi: drum_midi::RS,
                    file: "06-rs.wav",
                    gain_db: -6.0,
                    pan: -0.30,
                    choke_group: None,
                    coarse_semitones: 0,
                    cutoff_hz: 13_500.0,
                    decay_ms: 120.0,
                    sustain: 1.0,
                },
            ),
        ],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 16_500.0,
        resonance: 0.04,
        panel_pins: vec![
            PanelPin::module(
                ZONE_SD,
                KIT_SAMPLER_MOD,
                ModuleParam::CoarseTune,
                "SD Pitch",
            ),
            PanelPin::module(ZONE_SD, KIT_FILTER_MOD, ModuleParam::Cutoff, "SD Cutoff"),
            PanelPin::zone(ZONE_RS, ZoneParam::Pan, "RS Pan"),
            PanelPin::module(ZONE_CH, KIT_FILTER_MOD, ModuleParam::Cutoff, "CH Cutoff"),
            PanelPin::module(ZONE_OH, KIT_FILTER_MOD, ModuleParam::Cutoff, "OH Cutoff"),
        ],
    }
}

// Sculpted F1 Analog Kick (pure sine body + crisp transient click, fixed at 43.65 Hz).
fn kick_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Club Kick".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 29, // F1 (43.65 Hz) — locked to song tonic!
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings {
            pitch_tracking: PitchTracking::Fixed,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "Body VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 1.0,
                    unison_detune_cents: 0.0,
                    unison_width: 0.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "Pitch Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.1,
                    decay_ms: 27.0,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 7800.0,
                    resonance: 0.05,
                    drive: 0.34,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(4, "Body VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.15,
                    decay_ms: 235.0,
                    sustain: 0.0,
                    release_ms: 32.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Click Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 2600.0,
                    lowpass_hz: 7800.0,
                    level: 0.16,
                }),
            ),
            RackModule::new(7, "Click VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                8,
                "Click Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 3.2,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(9, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 2, 1, InPort::PitchCv, 31.0),
            PatchCable::new(2, 1, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 4, InPort::In, 1.0),
            PatchCable::new(4, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(5, 4, 9, InPort::In, 1.0),
            PatchCable::new(6, 6, 7, InPort::In, 1.0),
            PatchCable::new(7, 8, 7, InPort::Cv, 1.0),
            PatchCable::new(8, 7, 9, InPort::In, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::cable(1, 1, "Sweep"),
            PanelPin::module(1, 2, ModuleParam::Decay, "Pitch Dec"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Body Dec"),
            PanelPin::module(1, 6, ModuleParam::Level, "Click"),
            PanelPin::module(1, 3, ModuleParam::Drive, "Drive"),
            PanelPin::zone(1, ZoneParam::RootMidi, "Root"),
        ],
    )
}

fn perc_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Tech Perc".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    level: 0.72,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: 12.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 3600.0,
                    resonance: 0.28,
                    drive: 0.16,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 78.0,
                    sustain: 0.0,
                    release_ms: 30.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Pitch Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::HoldDecay,
                    attack_ms: 0.1,
                    decay_ms: 18.0,
                    sustain: 0.0,
                    release_ms: 20.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 3000.0,
                    lowpass_hz: 3600.0,
                    level: 0.14,
                }),
            ),
            RackModule::new(8, "Noise VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                9,
                "Noise Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 10.0,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                10,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.35,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, 3, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 0.30),
            PatchCable::new(3, 2, 1, InPort::FmIn, 0.14),
            PatchCable::new(4, 3, 4, InPort::In, 1.0),
            PatchCable::new(5, 4, 10, InPort::In, 1.0),
            PatchCable::new(6, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(7, 6, 1, InPort::PitchCv, 14.0),
            PatchCable::new(8, 6, 2, InPort::PitchCv, 14.0),
            PatchCable::new(9, 7, 8, InPort::In, 1.0),
            PatchCable::new(10, 9, 8, InPort::Cv, 1.0),
            PatchCable::new(11, 8, 10, InPort::In, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::cable(1, 3, "FM Depth"),
            PanelPin::cable(1, 7, "Sweep"),
            PanelPin::module(1, 3, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, 3, ModuleParam::Resonance, "Res"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, 10, ModuleParam::Spread, "Spread"),
        ],
    )
}

fn bass_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Sub Drive".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings {
            voice_mode: VoiceMode::Mono,
            legato: true,
            glide_ms: 16.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: true,
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: -4.0,
                    level: 0.62,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Pulse,
                    fine_cents: 4.0,
                    pulse_width: 0.40,
                    level: 0.32,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Sub",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: -12.0, // With RangeFold 36..48, pure sine sub hits 34.6..51.9 Hz!
                    level: 0.62,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                BASS_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 740.0,
                    resonance: 0.20,
                    drive: 0.35,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(5, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                6,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.2,
                    decay_ms: 210.0,
                    sustain: 0.80,
                    release_ms: 68.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.8,
                    decay_ms: 140.0,
                    sustain: 0.20,
                    release_ms: 150.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                8,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.06,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, BASS_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, BASS_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(3, 3, BASS_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(4, BASS_FILTER_MOD, 5, InPort::In, 1.0),
            PatchCable::new(5, 5, 8, InPort::In, 1.0),
            PatchCable::new(6, 6, 5, InPort::Cv, 1.0),
            PatchCable::new(7, 7, BASS_FILTER_MOD, InPort::Cv, 1.9),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, BASS_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, BASS_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::module(1, BASS_FILTER_MOD, ModuleParam::Drive, "Drive"),
            PanelPin::cable(1, 7, "Env Mod"),
            PanelPin::module(1, 3, ModuleParam::Level, "Sub Level"),
            PanelPin::module(1, 6, ModuleParam::Decay, "Decay"),
            PanelPin::zone(1, ZoneParam::Glide, "Glide"),
        ],
    )
}

// Widened/tightened 5-voice Supersaw pad & drop stab stack.
fn supersaw_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Supersaw".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: -12.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings {
            phase_reset: false,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: -5.0,
                    level: 0.42,
                    unison_voices: 5,
                    unison_detune_cents: 16.0,
                    unison_width: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: 5.0,
                    level: 0.40,
                    unison_voices: 5,
                    unison_detune_cents: 16.0,
                    unison_width: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                SUPERSAW_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 3000.0,
                    resonance: 0.14,
                    drive: 0.16,
                    key_tracking: 0.30,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 4.0,
                    decay_ms: 460.0,
                    sustain: 0.80,
                    release_ms: 280.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 6.0,
                    decay_ms: 220.0,
                    sustain: 0.48,
                    release_ms: 320.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Sine,
                    rate_hz: 0.32,
                    retrigger: false,
                    ..LfoModule::default()
                }),
            ),
            RackModule::new(
                8,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.94,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, SUPERSAW_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, SUPERSAW_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(3, SUPERSAW_FILTER_MOD, 4, InPort::In, 1.0),
            PatchCable::new(4, 4, 8, InPort::In, 1.0),
            PatchCable::new(5, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(6, 6, SUPERSAW_FILTER_MOD, InPort::Cv, 1.65),
            PatchCable::new(7, 7, SUPERSAW_FILTER_MOD, InPort::Cv, 0.08),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, SUPERSAW_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, SUPERSAW_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::cable(1, 6, "Env Mod"),
            PanelPin::module(1, 1, ModuleParam::UnisonDetune, "Detune"),
            PanelPin::module(1, 5, ModuleParam::Attack, "Attack"),
            PanelPin::module(1, 5, ModuleParam::Release, "Release"),
            PanelPin::module(1, 8, ModuleParam::Spread, "Spread"),
        ],
    )
}

// Octave-stacked 5-voice Anthem Lead with crisp breath-transient noise chiff.
fn lead_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Anthem Lead".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: -5.5,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings {
            voice_mode: VoiceMode::Poly,
            phase_reset: false,
            ..VoiceSettings::default()
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: -4.0,
                    level: 0.56,
                    unison_voices: 5,
                    unison_detune_cents: 15.0,
                    unison_width: 0.88,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    tune_semitones: 12.0, // Octave shimmer stack!
                    fine_cents: 4.0,
                    pulse_width: 0.38,
                    level: 0.36,
                    unison_voices: 5,
                    unison_detune_cents: 15.0,
                    unison_width: 0.88,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                LEAD_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 4200.0,
                    resonance: 0.15,
                    drive: 0.12,
                    key_tracking: 0.45,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.5,
                    decay_ms: 280.0,
                    sustain: 0.58,
                    release_ms: 250.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 145.0,
                    sustain: 0.32,
                    release_ms: 150.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 5500.0,
                    lowpass_hz: (4200.0 * 2.0_f32.powf(1.85)).clamp(20.0, 20_000.0),
                    level: 0.055,
                }),
            ),
            RackModule::new(8, "Noise VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                9,
                "Noise Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 22.0,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                10,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Sine,
                    rate_hz: 5.4,
                    ..LfoModule::default()
                }),
            ),
            RackModule::new(
                11,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.72,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, LEAD_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, LEAD_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(3, LEAD_FILTER_MOD, 4, InPort::In, 1.0),
            PatchCable::new(4, 4, 11, InPort::In, 1.0),
            PatchCable::new(5, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(6, 6, LEAD_FILTER_MOD, InPort::Cv, 1.85),
            PatchCable::new(7, 7, 8, InPort::In, 1.0),
            PatchCable::new(8, 9, 8, InPort::Cv, 1.0),
            PatchCable::new(9, 8, 11, InPort::In, 1.0),
            PatchCable::new(10, 10, 1, InPort::PitchCv, 0.05),
            PatchCable::new(11, 10, 2, InPort::PitchCv, 0.05),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, LEAD_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, LEAD_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::cable(1, 6, "Env Mod"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, 5, ModuleParam::Release, "Release"),
            PanelPin::module(1, 11, ModuleParam::Spread, "Spread"),
        ],
    )
}

fn arp_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Glass Arp".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: 0.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    level: 0.64,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    tune_semitones: 12.0,
                    fine_cents: 4.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                ARP_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 1900.0,
                    resonance: 0.24,
                    drive: 0.05,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.6,
                    decay_ms: 210.0,
                    sustain: 0.04,
                    release_ms: 110.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.5,
                    decay_ms: 115.0,
                    sustain: 0.0,
                    release_ms: 150.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 5800.0,
                    lowpass_hz: (1900.0 * 2.0_f32.powf(2.4)).clamp(20.0, 20_000.0),
                    level: 0.04,
                }),
            ),
            RackModule::new(8, "Noise VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                9,
                "Noise Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 8.0,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                10,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.50,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, ARP_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, ARP_FILTER_MOD, InPort::In, 0.34),
            PatchCable::new(3, 2, 1, InPort::FmIn, 0.10),
            PatchCable::new(4, ARP_FILTER_MOD, 4, InPort::In, 1.0),
            PatchCable::new(5, 4, 10, InPort::In, 1.0),
            PatchCable::new(6, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(7, 6, ARP_FILTER_MOD, InPort::Cv, 2.4),
            PatchCable::new(8, 7, 8, InPort::In, 1.0),
            PatchCable::new(9, 9, 8, InPort::Cv, 1.0),
            PatchCable::new(10, 8, 10, InPort::In, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, ARP_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, ARP_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::cable(1, 7, "Env Mod"),
            PanelPin::cable(1, 3, "FM Depth"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, 10, ModuleParam::Spread, "Spread"),
        ],
    )
}

fn bell_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "Shimmer Bell".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: -2.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    level: 0.72,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    tune_semitones: 12.0,
                    fine_cents: 4.0,
                    level: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 5600.0,
                    resonance: 0.12,
                    drive: 0.05,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(4, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                5,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 420.0,
                    sustain: 0.06,
                    release_ms: 480.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 2.0,
                    decay_ms: 220.0,
                    sustain: 0.0,
                    release_ms: 150.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 6800.0,
                    lowpass_hz: (5600.0 * 2.0_f32.powf(1.4)).clamp(20.0, 20_000.0),
                    level: 0.03,
                }),
            ),
            RackModule::new(8, "Noise VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                9,
                "Noise Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.2,
                    decay_ms: 8.0,
                    sustain: 0.0,
                    release_ms: 5.0,
                    trigger_mode: TriggerMode::OneShot,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                10,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.58,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, 3, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 0.26),
            PatchCable::new(3, 3, 4, InPort::In, 1.0),
            PatchCable::new(4, 4, 10, InPort::In, 1.0),
            PatchCable::new(5, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(6, 6, 3, InPort::Cv, 1.4),
            PatchCable::new(BELL_FM_CABLE, 2, 1, InPort::FmIn, 0.26),
            PatchCable::new(8, 7, 8, InPort::In, 1.0),
            PatchCable::new(9, 9, 8, InPort::Cv, 1.0),
            PatchCable::new(10, 8, 10, InPort::In, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::cable(1, BELL_FM_CABLE, "FM Depth"),
            PanelPin::module(1, 3, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::cable(1, 6, "Env Mod"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, 5, ModuleParam::Release, "Release"),
            PanelPin::module(1, 10, ModuleParam::Spread, "Spread"),
        ],
    )
}

// Mono legato wide noise + fifth-detuned saw riser & drop downlifter synth.
fn fx_sweep_rack() -> RackPatch {
    let zone = RackZone {
        id: 1,
        name: "FX Sweep".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: -3.0,
        pan: 0.0,
        choke_group: None,
        muted: false,
        solo: false,
        voice: VoiceSettings {
            voice_mode: VoiceMode::Mono,
            legato: true,
            glide_ms: 0.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: false,
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    fine_cents: -8.0,
                    level: 0.22,
                    unison_voices: 3,
                    unison_detune_cents: 18.0,
                    unison_width: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    tune_semitones: 7.0, // Perfect-fifth harmonic lift
                    fine_cents: 8.0,
                    level: 0.15,
                    unison_voices: 3,
                    unison_detune_cents: 18.0,
                    unison_width: 1.0,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Noise",
                ModuleKind::Noise(NoiseModule {
                    color: NoiseColor::White,
                    highpass_hz: 240.0,
                    lowpass_hz: 20_000.0,
                    level: 0.92,
                }),
            ),
            RackModule::new(
                FX_SWEEP_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 300.0,
                    resonance: 0.42,
                    drive: 0.12,
                    ..FilterModule::default()
                }),
            ),
            RackModule::new(5, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                6,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 45.0,
                    decay_ms: 200.0,
                    sustain: 1.0,
                    release_ms: 360.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 1.0,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, FX_SWEEP_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, FX_SWEEP_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(3, 3, FX_SWEEP_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(4, FX_SWEEP_FILTER_MOD, 5, InPort::In, 1.0),
            PatchCable::new(5, 5, 7, InPort::In, 1.0),
            PatchCable::new(6, 6, 5, InPort::Cv, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, FX_SWEEP_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, FX_SWEEP_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::rack(RackParam::Tune, "Pitch"),
            PanelPin::module(1, 3, ModuleParam::Level, "Noise"),
            PanelPin::module(1, 7, ModuleParam::Spread, "Spread"),
        ],
    )
}

fn build_afterglow() -> Result<Project> {
    let ids = IdGen::new();

    // Pre-allocate rhythmic filter gate pattern ID so `Music Filter` binds directly to it.
    let pat_gate_rhythm = ids.next();

    // ─── 1. Mixer Architecture (9 Audio → 2 Groups + 2 Returns → Master, 20 total FX) ───
    let ch_drums_grp = ids.next();
    let ch_music_grp = ids.next();
    let ch_echo_ret = ids.next();
    let ch_hall_ret = ids.next();

    let ch_kick = ids.next();
    let ch_kit = ids.next();
    let ch_perc = ids.next();
    let ch_bass = ids.next();
    let ch_chords = ids.next();
    let ch_lead = ids.next();
    let ch_arp = ids.next();
    let ch_bell = ids.next();
    let ch_fx_sweep = ids.next();

    // FX IDs referenced by Project Macros
    let fx_drum_punch = ids.next();
    let fx_music_filter = ids.next();
    let fx_echo_delay = ids.next();
    let fx_sky_hall = ids.next();
    let fx_bass_drive = ids.next();

    // Drums Group (3 inserts)
    let mut drums_grp = Channel::new(ch_drums_grp, ChannelKind::Group, "Drums");
    drums_grp.strip.gain = 0.76;
    drums_grp.inserts = vec![
        fx(
            ids.next(),
            "Drum Glue",
            EffectKind::Compressor(CompressorPatch {
                threshold_db: -12.0,
                ratio: 2.6,
                attack_ms: 26.0,
                release_ms: 60.0,
                makeup_db: 0.8,
                mix: 0.65,
            }),
        ),
        fx(
            ids.next(),
            "Drum Tape",
            EffectKind::Drive(DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.30,
                asymmetry: 0.0,
                tone_hz: 15_000.0,
                output_db: 0.0,
                mix: 0.30,
            }),
        ),
        fx(
            fx_drum_punch,
            "Drum Punch",
            EffectKind::Eq(EqPatch {
                hpf_hz: 30.0,
                low_db: 1.4,
                mid_db: -1.8,
                mid_hz: 360.0,
                mid_q: 1.2,
                high_db: 1.6,
            }),
        ),
    ];

    // Music Group (3 inserts: rhythmic Filter + Bus Glue Compressor + Carve EQ)
    let mut music_grp = Channel::new(ch_music_grp, ChannelKind::Group, "Music");
    music_grp.strip.gain = 0.76;
    music_grp.inserts = vec![
        fx(
            fx_music_filter,
            "Music Filter",
            EffectKind::Filter(FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: 18_000.0,
                resonance: 0.10,
                drive: 0.06,
                mix: 1.0,
                env_pattern: 8,
                env_node_id: Some(pat_gate_rhythm),
                env_amount: 0.0,
                env_decay_ms: 165.0,
            }),
        ),
        fx(
            ids.next(),
            "Music Glue",
            EffectKind::Compressor(CompressorPatch {
                threshold_db: -14.0,
                ratio: 2.2,
                attack_ms: 16.0,
                release_ms: 80.0,
                makeup_db: 0.6,
                mix: 0.60,
            }),
        ),
        fx(
            ids.next(),
            "Music Carve",
            EffectKind::Eq(EqPatch {
                hpf_hz: 160.0,
                low_db: -2.2,
                mid_db: -1.6,
                mid_hz: 420.0,
                mid_q: 1.0,
                high_db: 1.4,
            }),
        ),
    ];

    // Echo Return (2 inserts)
    let mut echo_ret = Channel::new(ch_echo_ret, ChannelKind::Return, "Echo");
    echo_ret.strip.gain = 0.84;
    echo_ret.inserts = vec![
        fx(
            fx_echo_delay,
            "Dotted 8th",
            EffectKind::Delay(DelayPatch {
                mode: DelayMode::PingPong,
                steps: 3.0, // Dotted-8th stereo ping-pong shimmer!
                feedback: 0.36,
                mix: 1.0,
            }),
        ),
        fx(
            ids.next(),
            "Echo Sculpt",
            EffectKind::Eq(EqPatch {
                hpf_hz: 450.0,
                low_db: -4.0,
                mid_db: -1.5,
                mid_hz: 1400.0,
                mid_q: 0.9,
                high_db: -0.4,
            }),
        ),
    ];

    // Hall Return (2 inserts)
    let mut hall_ret = Channel::new(ch_hall_ret, ChannelKind::Return, "Hall");
    hall_ret.strip.gain = 0.96;
    hall_ret.inserts = vec![
        fx(
            fx_sky_hall,
            "Sky Hall",
            EffectKind::Reverb(ReverbPatch {
                size: 0.78,
                decay_seconds: 3.4,
                damping_hz: 5200.0,
                predelay_ms: 24.0,
                width: 0.96,
                mix: 1.0,
            }),
        ),
        fx(
            ids.next(),
            "Hall Sculpt",
            EffectKind::Eq(EqPatch {
                hpf_hz: 380.0,
                low_db: -5.0,
                mid_db: -2.0,
                mid_hz: 800.0,
                mid_q: 0.8,
                high_db: 1.8,
            }),
        ),
    ];

    // ch0: Kick (1 insert: Kick Sculpt EQ, clean headroom into Drums bus)
    let mut kick_ch = Channel::new(ch_kick, ChannelKind::Audio, "Kick");
    kick_ch.output = ChannelRef::Channel(ch_drums_grp);
    kick_ch.strip.gain = 0.88;
    kick_ch.inserts = vec![fx(
        ids.next(),
        "Kick Sculpt",
        EffectKind::Eq(EqPatch {
            hpf_hz: 32.0,
            low_db: 1.8,
            mid_db: -2.2,
            mid_hz: 280.0,
            mid_q: 1.3,
            high_db: 1.8,
        }),
    )];

    // ch1: EDM Kit multi-zone Rack (0 inserts)
    let mut kit_ch = Channel::new(ch_kit, ChannelKind::Audio, "EDM Kit");
    kit_ch.output = ChannelRef::Channel(ch_drums_grp);
    kit_ch.strip.gain = 0.72;
    kit_ch.sends = vec![
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.14,
        },
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.08,
        },
    ];

    // ch2: Tech Perc (0 inserts)
    let mut perc_ch = Channel::new(ch_perc, ChannelKind::Audio, "Perc");
    perc_ch.output = ChannelRef::Channel(ch_drums_grp);
    perc_ch.strip = ChannelStrip {
        gain: 0.80,
        pan: -0.30,
    };
    perc_ch.sends = vec![
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.30,
        },
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.18,
        },
    ];

    // ch3: Sub Drive Bass (2 inserts, direct to Master, ducked independently!)
    let mut bass_ch = Channel::new(ch_bass, ChannelKind::Audio, "Bass");
    bass_ch.output = ChannelRef::Master;
    bass_ch.strip.gain = 0.58;
    bass_ch.inserts = vec![
        fx(
            fx_bass_drive,
            "Bass Drive",
            EffectKind::Drive(DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.38,
                asymmetry: 0.0,
                tone_hz: 2400.0,
                output_db: 0.0,
                mix: 0.42,
            }),
        ),
        fx(
            ids.next(),
            "Bass Sculpt",
            EffectKind::Eq(EqPatch {
                hpf_hz: 32.0,
                low_db: 2.2,
                mid_db: -1.0,
                mid_hz: 340.0,
                mid_q: 1.0,
                high_db: 2.0,
            }),
        ),
    ];

    // ch4: Supersaw Chords (2 inserts)
    let mut chords_ch = Channel::new(ch_chords, ChannelKind::Audio, "Chords");
    chords_ch.output = ChannelRef::Channel(ch_music_grp);
    chords_ch.strip.gain = 0.72; // -2.85 dB — leaves clean pocket for octave Lead
    chords_ch.inserts = vec![
        fx(
            ids.next(),
            "Wide Chorus",
            EffectKind::Chorus(ChorusPatch {
                rate_hz: 0.30,
                depth: 0.24,
                width: 1.0,
                mix: 0.16,
            }),
        ),
        fx(
            ids.next(),
            "Chord Warmth",
            EffectKind::Eq(EqPatch {
                hpf_hz: 210.0,
                low_db: -3.2,
                mid_db: -3.4,
                mid_hz: 2300.0,
                mid_q: 1.0,
                high_db: 2.0,
            }),
        ),
    ];
    chords_ch.sends = vec![ChannelSend {
        target: ch_hall_ret,
        amount: 0.28,
    }];

    // ch5: Anthem Lead (1 insert)
    let mut lead_ch = Channel::new(ch_lead, ChannelKind::Audio, "Lead");
    lead_ch.output = ChannelRef::Channel(ch_music_grp);
    lead_ch.strip.gain = 0.80;
    lead_ch.inserts = vec![fx(
        ids.next(),
        "Lead Presence",
        EffectKind::Eq(EqPatch {
            hpf_hz: 320.0,
            low_db: -3.2,
            mid_db: 0.8,
            mid_hz: 3400.0,
            mid_q: 1.0,
            high_db: 2.4,
        }),
    )];
    lead_ch.sends = vec![
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.30,
        },
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.28,
        },
    ];

    // ch6: Glass Arp (0 inserts, clear left stereo pocket!)
    let mut arp_ch = Channel::new(ch_arp, ChannelKind::Audio, "Arp");
    arp_ch.output = ChannelRef::Channel(ch_music_grp);
    arp_ch.strip = ChannelStrip {
        gain: 0.82,
        pan: -0.36,
    };
    arp_ch.sends = vec![
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.42,
        },
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.28,
        },
    ];

    // ch7: Shimmer Bell (0 inserts, clear right stereo pocket!)
    let mut bell_ch = Channel::new(ch_bell, ChannelKind::Audio, "Bell");
    bell_ch.output = ChannelRef::Channel(ch_music_grp);
    bell_ch.strip = ChannelStrip {
        gain: 0.84,
        pan: 0.38,
    };
    bell_ch.sends = vec![
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.46,
        },
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.44,
        },
    ];

    // ch8: FX Sweep (1 insert, direct to Master, ducked independently on drops!)
    let mut fx_sweep_ch = Channel::new(ch_fx_sweep, ChannelKind::Audio, "FX Sweep");
    fx_sweep_ch.output = ChannelRef::Master;
    fx_sweep_ch.strip.gain = 0.54;
    fx_sweep_ch.inserts = vec![fx(
        ids.next(),
        "Sweep Sculpt",
        EffectKind::Eq(EqPatch {
            hpf_hz: 180.0,
            low_db: -3.0,
            mid_db: -1.2,
            mid_hz: 1600.0,
            mid_q: 0.9,
            high_db: 2.0,
        }),
    )];
    fx_sweep_ch.sends = vec![
        ChannelSend {
            target: ch_hall_ret,
            amount: 0.50,
        },
        ChannelSend {
            target: ch_echo_ret,
            amount: 0.28,
        },
    ];

    // Master Bus (3 inserts: Compressor + EQ + Limiter @ -0.6 dBFS!)
    let mixer = MixerGraph {
        channels: vec![
            kick_ch,
            kit_ch,
            perc_ch,
            bass_ch,
            chords_ch,
            lead_ch,
            arp_ch,
            bell_ch,
            fx_sweep_ch,
            drums_grp,
            music_grp,
            echo_ret,
            hall_ret,
        ],
        master: MasterChannel {
            strip: ChannelStrip {
                gain: 1.0,
                pan: 0.0,
            },
            inserts: vec![
                fx(
                    ids.next(),
                    "Master Glue",
                    EffectKind::Compressor(CompressorPatch {
                        threshold_db: -12.0,
                        ratio: 1.8,
                        attack_ms: 25.0,
                        release_ms: 85.0,
                        makeup_db: 0.6,
                        mix: 0.65,
                    }),
                ),
                fx(
                    ids.next(),
                    "Master Air",
                    EffectKind::Eq(EqPatch {
                        hpf_hz: 28.0,
                        low_db: 0.6,
                        mid_db: -0.4,
                        mid_hz: 600.0,
                        mid_q: 0.8,
                        high_db: 1.0,
                    }),
                ),
                fx(
                    ids.next(),
                    "Master Limiter",
                    EffectKind::Limiter(LimiterPatch {
                        ceiling_db: -0.8,
                        input_drive_db: 2.2,
                        release_ms: 45.0,
                        mix: 1.0,
                    }),
                ),
            ],
        },
    };

    // ─── 2. Sculpted Instruments (8 Synth Racks + 1 MIT Multi-Zone EDM Kit Rack) ───
    let inst_kick = ids.next();
    let inst_kit = ids.next();
    let inst_perc = ids.next();
    let inst_bass = ids.next();
    let inst_chords = ids.next();
    let inst_lead = ids.next();
    let inst_arp = ids.next();
    let inst_bell = ids.next();
    let inst_fx_sweep = ids.next();

    let instruments = vec![
        InstrumentInstance {
            id: inst_kick,
            name: "Club Kick".into(),
            channel: ch_kick,
            rack: kick_rack(),
        },
        InstrumentInstance {
            id: inst_kit,
            name: "EDM Kit".into(),
            channel: ch_kit,
            rack: edm_kit_rack(),
        },
        InstrumentInstance {
            id: inst_perc,
            name: "Tech Perc".into(),
            channel: ch_perc,
            rack: perc_rack(),
        },
        InstrumentInstance {
            id: inst_bass,
            name: "Sub Drive".into(),
            channel: ch_bass,
            rack: bass_rack(),
        },
        InstrumentInstance {
            id: inst_chords,
            name: "Supersaw".into(),
            channel: ch_chords,
            rack: supersaw_rack(),
        },
        InstrumentInstance {
            id: inst_lead,
            name: "Anthem Lead".into(),
            channel: ch_lead,
            rack: lead_rack(),
        },
        InstrumentInstance {
            id: inst_arp,
            name: "Glass Arp".into(),
            channel: ch_arp,
            rack: arp_rack(),
        },
        InstrumentInstance {
            id: inst_bell,
            name: "Shimmer Bell".into(),
            channel: ch_bell,
            rack: bell_rack(),
        },
        InstrumentInstance {
            id: inst_fx_sweep,
            name: "FX Sweep".into(),
            channel: ch_fx_sweep,
            rack: fx_sweep_rack(),
        },
    ];

    // ─── 3. Expressive Nodes (Named Shared Cells + Unnamed Single-Consumer Chains) ───
    struct NodeList(Vec<Node>);
    impl NodeList {
        fn named(&mut self, id: Id, name: &str, body: NodeBody) -> Id {
            self.0.push(Node::named(id, name, body));
            id
        }
        fn inline(&mut self, id: Id, body: NodeBody) -> Id {
            self.0.push(Node::new(id, body));
            id
        }
    }
    let mut nl = NodeList(Vec::new());
    let apply = |op: TransformOp, main: Id, side: Vec<Id>| NodeBody::Apply {
        op,
        bypassed: false,
        main,
        side,
    };

    // Rhythmic gate node bound to `Music Filter`'s step envelope (driven by `M6 Gate Pump`)
    nl.named(
        pat_gate_rhythm,
        "Gate Pulse",
        NodeBody::Rhythm {
            steps: rhythm_from_str("x.x..x..x..x..x."),
        },
    );

    // Master 4-bar harmonic progression: Fm (0) → Dbmaj7 (-2) → Abmaj7 (+2) → Eb (-1)
    let node_harmony = nl.named(
        ids.next(),
        "Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 64,
            mode: ValueMode::Hold,
            points: value_points(&[(0, 0.0), (16, -2.0), (32, 2.0), (48, -1.0)]),
        },
    );

    // Single 1-bar sustained chord cell → shared Pad Chords (`Follow(Chord Cell, Harmony)`)
    let node_chord_cell = nl.named(
        ids.next(),
        "Chord Cell",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![chord_ev(0, &[1, 3, 5, 8], 0.70, 14.8)],
        },
    );
    let node_pad_chords = nl.named(
        ids.next(),
        "Pad Chords",
        apply(TransformOp::Follow, node_chord_cell, vec![node_harmony]),
    );
    let node_lush_pad = nl.named(
        ids.next(),
        "Lush Pad",
        apply(
            TransformOp::Velocity { scale: 0.54 },
            node_pad_chords,
            vec![],
        ),
    );

    // 1-bar pumping EDM Drop supersaw stabs: unnamed inline voicing + follow + rhythm → named Drop Stabs
    let node_stab_cell = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16)
                .map(|s| chord_ev(s, &[1, 3, 5, 8], 0.94, 2.9))
                .collect(),
        },
    );
    let node_stab_followed = nl.inline(
        ids.next(),
        apply(TransformOp::Follow, node_stab_cell, vec![node_harmony]),
    );
    let node_stab_rhythm = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("x..x..x...x.x..."),
        },
    );
    let node_drop_stabs = nl.named(
        ids.next(),
        "Drop Stabs",
        apply(
            TransformOp::Mask,
            node_stab_followed,
            vec![node_stab_rhythm],
        ),
    );

    // Sparkling Arp derived from Pad Chords (`rate = 1` default, pinned to `2` via SectionInstance.values on Build 2 & Climax!)
    let node_sparkle_arp = nl.named(
        ids.next(),
        "Sparkle Arp",
        apply(
            TransformOp::Arp {
                mode: ArpMode::UpDown,
                rate: 1,
            },
            node_pad_chords,
            vec![],
        ),
    );
    let node_arp_accent = nl.named(
        ids.next(),
        "Arp Accent",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 8,
            mode: ValueMode::Ramp,
            points: value_points(&[(0, 0.96), (3, 0.56), (5, 0.88), (7, 0.62)]),
        },
    );
    let node_arp_shaped_raw = nl.inline(
        ids.next(),
        apply(TransformOp::Shape, node_sparkle_arp, vec![node_arp_accent]),
    );
    let node_arp_shimmer = nl.named(
        ids.next(),
        "Arp Shimmer",
        apply(
            TransformOp::Velocity { scale: 0.80 },
            node_arp_shaped_raw,
            vec![],
        ),
    );
    // Unshaped Arp lift sharing `Sparkle Arp` (reads `ArpRate = 2` pinned in Build 2 & Climax!)
    let node_arp_lift = nl.named(
        ids.next(),
        "Arp 32nd Lift",
        apply(
            TransformOp::Velocity { scale: 0.86 },
            node_sparkle_arp,
            vec![],
        ),
    );

    // Catchy 4-bar vocal-anthem lead hook (Fm → Db → Ab → Eb)
    // Degrees (F3=1): C5=12, Db5=13, Eb5=14, F5=15, G5=16, Ab4=10, Bb4=11, G4=9
    let node_hook_main = nl.named(
        ids.next(),
        "Afterglow Hook",
        NodeBody::Notes {
            length_steps: 64,
            events: vec![
                // Bar 1 (Fm)
                note_ev(0, 12, 0.92, 2.6),
                note_ev(3, 14, 0.88, 2.5),
                note_ev(6, 15, 0.96, 3.2),
                note_ev(10, 14, 0.82, 1.7),
                note_ev(12, 12, 0.86, 1.8),
                note_ev(14, 11, 0.80, 1.6),
                // Bar 2 (Dbmaj7)
                note_ev(16, 10, 0.90, 2.6),
                note_ev(19, 12, 0.88, 2.5),
                note_ev(22, 13, 0.92, 3.2),
                note_ev(26, 12, 0.84, 1.7),
                note_ev(28, 10, 0.82, 3.0),
                // Bar 3 (Abmaj7 — euphoric high G5 peak!)
                note_ev(32, 12, 0.92, 2.6),
                note_ev(35, 14, 0.90, 2.5),
                note_ev(38, 16, 1.00, 3.5),
                note_ev(42, 15, 0.88, 1.7),
                note_ev(44, 14, 0.86, 1.8),
                note_ev(46, 12, 0.84, 1.6),
                // Bar 4 (Ebadd9 — radiant lift back to C5!)
                note_ev(48, 11, 0.90, 2.6),
                note_ev(51, 14, 0.92, 2.5),
                note_ev(54, 15, 0.96, 2.8),
                note_ev(58, 14, 0.86, 1.7),
                note_ev(60, 11, 0.82, 1.8),
                note_ev(62, 9, 0.78, 1.6),
            ],
        },
    );

    // Sparse Hook Tease (`Afterglow Hook |> Mask(Tease Mask) |> Velocity(60%)`)
    let node_tease_mask = nl.named(
        ids.next(),
        "Tease Mask",
        NodeBody::Rhythm {
            steps: rhythm_from_str("xxxxxxxx........"),
        },
    );
    let node_hook_tease_raw = nl.inline(
        ids.next(),
        apply(TransformOp::Mask, node_hook_main, vec![node_tease_mask]),
    );
    let node_hook_tease = nl.named(
        ids.next(),
        "Hook Tease",
        apply(
            TransformOp::Velocity { scale: 0.60 },
            node_hook_tease_raw,
            vec![],
        ),
    );

    // Climax anthem Stack: `Every(2, Afterglow Hook, Stack(Afterglow Hook, Hook |> +12st |> Velocity 42%))`
    let node_hook_high = nl.inline(
        ids.next(),
        apply(
            TransformOp::Transpose { semitones: 12 },
            node_hook_main,
            vec![],
        ),
    );
    let node_hook_halo = nl.inline(
        ids.next(),
        apply(
            TransformOp::Velocity { scale: 0.42 },
            node_hook_high,
            vec![],
        ),
    );
    let node_hook_stack = nl.inline(
        ids.next(),
        apply(TransformOp::Stack, node_hook_main, vec![node_hook_halo]),
    );
    let node_hook_climax = nl.named(
        ids.next(),
        "Hook Climax",
        apply(
            TransformOp::Every { interval: 2 },
            node_hook_main,
            vec![node_hook_stack],
        ),
    );

    // Shimmering bell counter-melody with sub-step flourishes and step-12 retrigger (F natural minor)
    let node_bell_shimmer = nl.named(
        ids.next(),
        "Bell Shimmer",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                note_ev(1, 12, 0.80, 0.85),
                note_ev(3, 14, 0.80, 0.425),
                note_ev(3, 15, 0.80, 0.425).with_offset(0.5),
                note_ev(6, 16, 0.80, 0.425),
                note_ev(6, 15, 0.80, 0.425).with_offset(0.5),
                note_ev(7, 14, 0.80, 0.85),
                note_ev(9, 12, 0.80, 0.85),
                note_ev(11, 11, 0.80, 0.425),
                note_ev(11, 12, 0.80, 0.425).with_offset(0.5),
                note_ev(12, 14, 0.80, 0.85).with_retrigger(2),
                note_ev(14, 15, 0.80, 0.425),
                note_ev(14, 16, 0.80, 0.425).with_offset(0.5),
            ],
        },
    );

    // Rolling Club Bass derived from Harmony → RangeFold(36..48) → Shape(Bass Bounce)
    let node_bass_rhythm = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("..xx..xx..xx.xxx"),
        },
    );
    let node_bass_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: 0.90,
                gate: 0.80,
            },
            node_harmony,
            vec![node_bass_rhythm],
        ),
    );
    let node_bass_folded = nl.inline(
        ids.next(),
        apply(
            TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 48,
            },
            node_bass_raw,
            vec![],
        ),
    );
    let node_bass_bounce = nl.named(
        ids.next(),
        "Bass Bounce",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 4,
            mode: ValueMode::Hold,
            points: value_points(&[(0, 0.72), (2, 0.98), (3, 0.78)]),
        },
    );
    let node_rolling_bass = nl.named(
        ids.next(),
        "Rolling Bass",
        apply(TransformOp::Shape, node_bass_folded, vec![node_bass_bounce]),
    );

    // Warm Intro/Breakdown gentle 1-bar breathing sub swell (`Velocity(44%)`)
    let node_sub_rhythm = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("x..............."),
        },
    );
    let node_sub_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::NotesFromValues {
                degree_offset: 0,
                velocity: 0.56,
                gate: 11.0,
            },
            node_harmony,
            vec![node_sub_rhythm],
        ),
    );
    let node_sub_folded = nl.inline(
        ids.next(),
        apply(
            TransformOp::RangeFold {
                low_midi: 36,
                high_midi: 48,
            },
            node_sub_raw,
            vec![],
        ),
    );
    let node_warm_sub = nl.named(
        ids.next(),
        "Warm Sub",
        apply(
            TransformOp::Velocity { scale: 0.44 },
            node_sub_folded,
            vec![],
        ),
    );

    // Punchy 4-on-floor Club Kick + Build-up Kick (cuts cleanly 2 beats before Drops!)
    let node_kick_4 = nl.named(
        ids.next(),
        "Kick 4x4",
        NodeBody::Notes {
            length_steps: 16,
            events: [0, 4, 8, 12]
                .into_iter()
                .map(|s| drum_ev(s, drum_midi::BD, 0.98, 0.9))
                .collect(),
        },
    );
    let node_kick_half = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: [0, 4]
                .into_iter()
                .map(|s| drum_ev(s, drum_midi::BD, 0.96, 0.9))
                .collect(),
        },
    );
    let node_kick_8ths = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .step_by(2)
                .map(|s| {
                    let vel = if s % 4 == 0 { 0.96 } else { 0.82 };
                    drum_ev(s, drum_midi::BD, vel, 0.85)
                })
                .collect(),
        },
    );
    let node_kick_build = nl.named(
        ids.next(),
        "Kick Build",
        apply(
            TransformOp::Concat,
            node_kick_4,
            vec![node_kick_4, node_kick_8ths, node_kick_half],
        ),
    );

    // ─── EDM Kit Rack Nodes (7 Folded Kit Lanes Sharing `EDM Kit`) ───
    // 1. Swung + Chance Closed Hats (`LIVE_HATS_NODE_ID = 78` preserves deterministic rolls)
    let node_kit_ch_base = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .filter(|s| s % 4 != 2)
                .map(|s| {
                    let vel = match s % 4 {
                        0 => 0.42,
                        1 => 0.56,
                        _ => 0.68,
                    };
                    drum_ev(s, drum_midi::CH, vel, 0.45)
                })
                .collect(),
        },
    );
    let node_kit_ch_swung = nl.inline(
        ids.next(),
        apply(
            TransformOp::Swing { amount: 0.14 },
            node_kit_ch_base,
            vec![],
        ),
    );
    let node_live_hats = nl.named(
        LIVE_HATS_NODE_ID,
        "Live Hats",
        apply(
            TransformOp::Chance {
                probability: 0.90,
                seed: 42,
            },
            node_kit_ch_swung,
            vec![],
        ),
    );

    // 2. Driving offbeat Open Hat + crisp choke on following 16th
    let mut oh_events = Vec::with_capacity(8);
    for s in [2u32, 6, 10, 14] {
        oh_events.push(drum_ev(s, drum_midi::OH, 0.86, 1.1));
        oh_events.push(drum_ev(s + 1, drum_midi::CH, 0.46, 0.4));
    }
    let node_open_hat = nl.named(
        ids.next(),
        "Offbeat Open Hat",
        NodeBody::Notes {
            length_steps: 16,
            events: oh_events,
        },
    );

    // 3. Syncopated woody Rimshot bounce + Drop per-note `RS Pan` Control lock
    let node_rim_raw = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(3, drum_midi::RS, 0.72, 0.5),
                drum_ev(10, drum_midi::RS, 0.64, 0.5),
                drum_ev(15, drum_midi::RS, 0.78, 0.5),
            ],
        },
    );
    let node_swung_rim = nl.named(
        ids.next(),
        "Swung Rim",
        apply(TransformOp::Swing { amount: 0.12 }, node_rim_raw, vec![]),
    );
    let node_rim_pan_motion = nl.named(
        ids.next(),
        "Rim Pan Motion",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: value_points(&[
                (0, ZoneParam::Pan.normalize(-0.38)),
                (8, ZoneParam::Pan.normalize(0.22)),
                (14, ZoneParam::Pan.normalize(-0.24)),
            ]),
        },
    );
    let node_drop_rim = nl.named(
        ids.next(),
        "Drop Rim",
        apply(
            TransformOp::Control {
                target: "RS Pan".into(),
            },
            node_swung_rim,
            vec![node_rim_pan_motion],
        ),
    );

    // 4. Soft Backbeat Clap (Tease Lift & Outro)
    let node_backbeat_clap = nl.named(
        ids.next(),
        "Backbeat Clap",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(4, drum_midi::CP, 0.80, 0.9),
                drum_ev(12, drum_midi::CP, 0.86, 0.9),
            ],
        },
    );

    // 5. Layered Drop Backbeat (Snare + Clap punch on 2 & 4 + ghost) with Every(4) Stereo Tom Turnaround
    let node_drop_backbeat = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_chord_ev(4, &[drum_midi::SD, drum_midi::CP], 0.95, 1.0),
                drum_chord_ev(12, &[drum_midi::SD, drum_midi::CP], 0.98, 1.0),
                drum_ev(15, drum_midi::SD, 0.36, 0.5),
            ],
        },
    );
    let node_tom_fill = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_chord_ev(4, &[drum_midi::SD, drum_midi::CP], 0.94, 1.0),
                drum_ev(10, drum_midi::HT, 0.82, 0.7),
                drum_chord_ev(12, &[drum_midi::SD, drum_midi::CP], 0.96, 1.0),
                drum_ev(13, drum_midi::HT, 0.78, 0.6),
                drum_ev(14, drum_midi::LT, 0.88, 0.8),
                drum_ev(15, drum_midi::LT, 0.94, 0.9),
            ],
        },
    );
    let node_drop_kit_backbeat = nl.named(
        ids.next(),
        "Drop Kit Backbeat",
        apply(
            TransformOp::Every { interval: 4 },
            node_drop_backbeat,
            vec![node_tom_fill],
        ),
    );

    // 6. Crash Impacts & Silvery Climax Ride
    let node_drop_crash = nl.named(
        ids.next(),
        "Drop Crash",
        NodeBody::Notes {
            length_steps: 64,
            events: vec![drum_ev(0, drum_midi::CB_OR_CR, 0.94, 4.0)],
        },
    );
    let node_release_crash = nl.named(
        ids.next(),
        "Release Crash",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![drum_ev(0, drum_midi::CB_OR_CR, 0.84, 4.0)],
        },
    );
    let node_climax_ride = nl.named(
        ids.next(),
        "Climax Ride",
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .step_by(2)
                .map(|s| {
                    let vel = if s % 4 == 2 { 0.88 } else { 0.58 };
                    drum_ev(s, drum_midi::CY_OR_RD, vel, 1.2)
                })
                .collect(),
        },
    );

    // 7. Festival 4-bar EDM Snare Build with per-note `SD Pitch` (0 → +12 st) and `SD Cutoff` Controls!
    let node_snare_quarters = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: [(0, 0.82), (4, 0.84), (8, 0.88), (12, 0.90)]
                .into_iter()
                .map(|(s, vel)| drum_chord_ev(s, &[drum_midi::SD, drum_midi::CP], vel, 0.85))
                .collect(),
        },
    );
    let node_snare_8_heavy = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_chord_ev(0, &[drum_midi::SD, drum_midi::CP], 0.84, 0.85),
                drum_ev(2, drum_midi::SD, 0.72, 0.85),
                drum_chord_ev(4, &[drum_midi::SD, drum_midi::CP], 0.86, 0.85),
                drum_ev(6, drum_midi::SD, 0.74, 0.85),
                drum_chord_ev(8, &[drum_midi::SD, drum_midi::CP], 0.88, 0.85),
                drum_ev(10, drum_midi::SD, 0.76, 0.85),
                drum_chord_ev(12, &[drum_midi::SD, drum_midi::CP], 0.92, 0.85),
                drum_ev(14, drum_midi::SD, 0.80, 0.85),
            ],
        },
    );
    let node_snare_16_heavy = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .map(|s| {
                    if s % 4 == 0 {
                        drum_chord_ev(s, &[drum_midi::SD, drum_midi::CP], 0.94, 0.85)
                    } else {
                        drum_ev(s, drum_midi::SD, 0.78, 0.85)
                    }
                })
                .collect(),
        },
    );
    let node_build_q1 = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                drum_chord_ev(0, &[drum_midi::SD, drum_midi::CP], 0.96, 0.85),
                drum_ev(1, drum_midi::SD, 0.82, 0.85),
                drum_ev(2, drum_midi::SD, 0.86, 0.85),
                drum_ev(3, drum_midi::SD, 0.90, 0.85),
            ],
        },
    );
    let node_roll_q2_base = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                drum_ev(0, drum_midi::SD, 0.90, 0.85),
                drum_ev(1, drum_midi::SD, 0.93, 0.85),
                drum_ev(2, drum_midi::SD, 0.96, 0.85),
                drum_ev(3, drum_midi::SD, 1.00, 0.85),
            ],
        },
    );
    let node_snare_ratchet = nl.inline(
        ids.next(),
        apply(TransformOp::Ratchet { count: 2 }, node_roll_q2_base, vec![]),
    );
    let node_build_breath = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 4,
            events: Vec::new(),
        },
    );
    let node_build_drop_fill = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 4,
            events: vec![
                drum_chord_ev(0, &[drum_midi::HT, drum_midi::SD], 0.92, 0.85),
                drum_chord_ev(2, &[drum_midi::LT, drum_midi::SD], 0.96, 0.85),
                drum_chord_ev(3, &[drum_midi::SD, drum_midi::CP], 1.00, 0.85),
            ],
        },
    );
    let node_snare_concat = nl.inline(
        ids.next(),
        apply(
            TransformOp::Concat,
            node_snare_quarters,
            vec![
                node_snare_8_heavy,
                node_snare_16_heavy,
                node_build_q1,
                node_snare_ratchet,
                node_build_breath,
                node_build_drop_fill,
            ],
        ),
    );
    let node_crescendo = nl.named(
        ids.next(),
        "Crescendo",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 64,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.58),
                (16, 0.70),
                (32, 0.82),
                (48, 0.92),
                (55, 1.00),
                (56, 0.95),
                (60, 0.98),
                (63, 1.00),
            ]),
        },
    );
    let node_snare_shaped = nl.inline(
        ids.next(),
        apply(TransformOp::Shape, node_snare_concat, vec![node_crescendo]),
    );
    let node_sd_pitch_rise = nl.named(
        ids.next(),
        "Snare Pitch Rise",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 64,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (
                    0,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(0.0, 0)
                        .unwrap(),
                ),
                (
                    32,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(2.4, 0)
                        .unwrap(),
                ),
                (
                    48,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(5.76, 0)
                        .unwrap(),
                ),
                (
                    55,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(12.0, 0)
                        .unwrap(),
                ),
                (
                    56,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(0.0, 0)
                        .unwrap(),
                ),
                (
                    63,
                    ModuleParam::CoarseTune
                        .normalize_with_frames(0.0, 0)
                        .unwrap(),
                ),
            ]),
        },
    );
    let node_sd_cutoff_rise = nl.named(
        ids.next(),
        "Snare Filter Rise",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 64,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (
                    0,
                    ModuleParam::Cutoff
                        .normalize_with_frames(4_200.0, 0)
                        .unwrap(),
                ),
                (
                    48,
                    ModuleParam::Cutoff
                        .normalize_with_frames(14_000.0, 0)
                        .unwrap(),
                ),
                (
                    55,
                    ModuleParam::Cutoff
                        .normalize_with_frames(18_500.0, 0)
                        .unwrap(),
                ),
                (
                    63,
                    ModuleParam::Cutoff
                        .normalize_with_frames(16_500.0, 0)
                        .unwrap(),
                ),
            ]),
        },
    );
    let node_snare_pitched = nl.inline(
        ids.next(),
        apply(
            TransformOp::Control {
                target: "SD Pitch".into(),
            },
            node_snare_shaped,
            vec![node_sd_pitch_rise],
        ),
    );
    let node_snare_build = nl.named(
        ids.next(),
        "EDM Snare Build",
        apply(
            TransformOp::Control {
                target: "SD Cutoff".into(),
            },
            node_snare_pitched,
            vec![node_sd_cutoff_rise],
        ),
    );

    // Afro-tech / Melodic-techno Euclidean(5, 16, 2) Percussion with Seeded pitch contour
    let node_perc_euclid = nl.inline(
        ids.next(),
        NodeBody::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 2,
        },
    );
    let node_perc_pitch = nl.inline(
        ids.next(),
        NodeBody::SeededValues {
            unit: ValueUnit::Degrees,
            period: 16,
            seed: 707,
            min: 0.0,
            max: 7.0,
        },
    );
    let node_perc_groove = nl.named(
        ids.next(),
        "Euclid Perc",
        apply(
            TransformOp::NotesFromValues {
                degree_offset: 7,
                velocity: 0.78,
                gate: 0.65,
            },
            node_perc_pitch,
            vec![node_perc_euclid],
        ),
    );

    // FX Sweep notes: 8-bar sustained Build Riser + 4-bar Drop/Breakdown Downlifter Impact
    let node_fx_riser = nl.named(
        ids.next(),
        "Build Riser",
        NodeBody::Notes {
            length_steps: 128,
            events: vec![note_ev(0, 8, 0.90, 64.0), note_ev(64, 8, 0.92, 55.0)],
        },
    );
    let node_fx_impact = nl.named(
        ids.next(),
        "Drop Impact",
        NodeBody::Notes {
            length_steps: 64,
            events: vec![note_ev(0, 1, 0.96, 30.0)],
        },
    );

    // ─── 4. 64-Bar Macro & FX Sweep Automation Curves (1024-Step Emotional Arcs) ───
    let node_macro_filter_lift = nl.named(
        ids.next(),
        "Filter Lift Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.18),
                (112, 0.32),
                (128, 0.28),
                (240, 0.40),
                (256, 0.40),
                (368, 0.90),
                (376, 0.96),
                (383, 0.88),
                (384, 0.88),
                (504, 0.94),
                (512, 0.16),
                (624, 0.30),
                (640, 0.36),
                (752, 0.94),
                (760, 0.98),
                (767, 0.96),
                (768, 0.96),
                (888, 1.00),
                (896, 0.56),
                (992, 0.22),
                (1023, 0.12),
            ]),
        },
    );

    let node_macro_drop_wash = nl.named(
        ids.next(),
        "Drop Wash Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.32),
                (120, 0.18),
                (128, 0.24),
                (256, 0.20),
                (320, 0.48),
                (374, 0.94),
                (382, 0.96),
                (384, 0.08),
                (504, 0.22),
                (512, 0.60),
                (636, 0.44),
                (640, 0.26),
                (720, 0.58),
                (758, 0.98),
                (766, 1.00),
                (768, 0.08),
                (888, 0.22),
                (896, 0.44),
                (960, 0.68),
                (1023, 0.78),
            ]),
        },
    );

    let node_macro_gate_pump = nl.named(
        ids.next(),
        "Gate Pump Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.0),
                (639, 0.0),
                (640, 0.26),
                (728, 0.62),
                (756, 0.42),
                (760, 0.0),
                (768, 0.0),
                (1023, 0.0),
            ]),
        },
    );

    let node_sweep_cutoff_arc = nl.named(
        ids.next(),
        "Sweep Cutoff Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.20),
                (256, 0.20),
                (320, 0.48),
                (374, 0.96),
                (376, 0.88),
                (383, 0.95),
                (384, 0.95),
                (416, 0.16),
                (448, 0.14),
                (511, 0.86),
                (512, 0.86),
                (544, 0.14),
                (576, 0.14),
                (640, 0.22),
                (704, 0.54),
                (758, 0.98),
                (760, 0.90),
                (767, 0.96),
                (768, 0.96),
                (802, 0.16),
                (832, 0.14),
                (1023, 0.14),
            ]),
        },
    );

    let node_sweep_pitch_arc = nl.named(
        ids.next(),
        "Sweep Pitch Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, RackParam::Tune.normalize(0.0)),
                (256, RackParam::Tune.normalize(0.0)),
                (320, RackParam::Tune.normalize(5.76)),
                (375, RackParam::Tune.normalize(24.0)),
                (383, RackParam::Tune.normalize(0.0)),
                (384, RackParam::Tune.normalize(0.0)),
                (416, RackParam::Tune.normalize(-12.0)),
                (448, RackParam::Tune.normalize(-12.0)),
                (511, RackParam::Tune.normalize(0.0)),
                (512, RackParam::Tune.normalize(0.0)),
                (544, RackParam::Tune.normalize(-12.0)),
                (640, RackParam::Tune.normalize(0.0)),
                (704, RackParam::Tune.normalize(7.68)),
                (759, RackParam::Tune.normalize(24.0)),
                (767, RackParam::Tune.normalize(0.0)),
                (768, RackParam::Tune.normalize(0.0)),
                (802, RackParam::Tune.normalize(-12.0)),
                (1023, RackParam::Tune.normalize(-12.0)),
            ]),
        },
    );

    let node_sweep_gain_arc = nl.named(
        ids.next(),
        "Sweep Gain Arc",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 1024,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.00),
                (255, 0.00),
                (256, 0.14),
                (320, 0.38),
                (374, 0.70),
                (376, 0.16),
                (383, 0.00),
                (384, 0.68),
                (390, 0.32),
                (398, 0.12),
                (408, 0.03),
                (416, 0.00),
                (448, 0.00),
                (511, 0.00),
                (512, 0.46),
                (518, 0.22),
                (528, 0.07),
                (540, 0.00),
                (576, 0.00),
                (639, 0.00),
                (640, 0.16),
                (704, 0.42),
                (758, 0.74),
                (760, 0.18),
                (767, 0.00),
                (768, 0.66),
                (774, 0.30),
                (782, 0.10),
                (792, 0.02),
                (800, 0.00),
                (832, 0.00),
                (1023, 0.00),
            ]),
        },
    );

    // ─── 5. Lanes (16 Lanes Folding to 9 Instruments: 7 Kit Lanes + 2 Kick Lanes) ───
    let lane_lead = ids.next();
    let lane_chords = ids.next();
    let lane_arp = ids.next();
    let lane_bell = ids.next();
    let lane_bass = ids.next();
    let lane_kick = ids.next();
    let lane_build_kick = ids.next();
    let lane_crash = ids.next();
    let lane_snare = ids.next();
    let lane_clap = ids.next();
    let lane_hats = ids.next();
    let lane_open_hat = ids.next();
    let lane_ride = ids.next();
    let lane_rim = ids.next();
    let lane_perc = ids.next();
    let lane_fx_sweep = ids.next();

    let launch_restart = |node: Id| Launchable {
        node,
        phase: PhaseMode::Restart,
        offset_steps: 0,
    };

    // Chords & Arp run continuously on the Song sheet so sections only state overrides & breaths!
    let lanes = vec![
        Lane {
            id: lane_lead,
            name: "Lead".into(),
            instrument: inst_lead,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_hook_tease),
                Launchable::new(node_hook_main),
                Launchable::new(node_hook_climax),
            ],
            placements: Vec::new(),
        },
        Lane {
            id: lane_chords,
            name: "Chords".into(),
            instrument: inst_chords,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_lush_pad),
                Launchable::new(node_drop_stabs),
            ],
            // Bars 1..63 (bar 64 = clean reverb tail); covered by Build Silence & Drop Stabs.
            placements: vec![Placement::new(ids.next(), node_lush_pad, 0, 1008)],
        },
        Lane {
            id: lane_arp,
            name: "Arp".into(),
            instrument: inst_arp,
            voice: VoiceSlots {
                transpose: Some(12),
                dynamics: None,
                feel: None,
            },
            launch: vec![
                Launchable::new(node_arp_shimmer),
                Launchable::new(node_arp_lift),
            ],
            // Bars 5..62; covered by Build Silence & Build 2 / Climax `ArpRate = 2` overrides.
            placements: vec![Placement::new(ids.next(), node_arp_shimmer, 64, 928)],
        },
        Lane {
            id: lane_bell,
            name: "Bell".into(),
            instrument: inst_bell,
            voice: VoiceSlots {
                transpose: None,
                dynamics: Some(0.92),
                feel: None,
            },
            launch: vec![Launchable::new(node_bell_shimmer)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_bass,
            name: "Bass".into(),
            instrument: inst_bass,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_warm_sub),
                Launchable::new(node_rolling_bass),
            ],
            placements: Vec::new(),
        },
        Lane {
            id: lane_kick,
            name: "Kick".into(),
            instrument: inst_kick,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node_kick_4)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_build_kick,
            name: "Build Kick".into(),
            instrument: inst_kick,
            voice: VoiceSlots {
                transpose: None,
                dynamics: Some(0.94),
                feel: None,
            },
            launch: vec![launch_restart(node_kick_build)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_crash,
            name: "Crash".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![
                launch_restart(node_drop_crash),
                launch_restart(node_release_crash),
            ],
            placements: Vec::new(),
        },
        Lane {
            id: lane_snare,
            name: "Snare".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_drop_kit_backbeat),
                launch_restart(node_snare_build),
            ],
            placements: Vec::new(),
        },
        Lane {
            id: lane_clap,
            name: "Clap".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node_backbeat_clap)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_hats,
            name: "Hats".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node_live_hats)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_open_hat,
            name: "Open Hat".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node_open_hat)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_ride,
            name: "Ride".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![Launchable::new(node_climax_ride)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_rim,
            name: "Rim".into(),
            instrument: inst_kit,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_swung_rim),
                Launchable::new(node_drop_rim),
            ],
            placements: Vec::new(),
        },
        Lane {
            id: lane_perc,
            name: "Perc".into(),
            instrument: inst_perc,
            voice: VoiceSlots {
                transpose: None,
                dynamics: Some(0.94),
                feel: None,
            },
            launch: vec![Launchable::new(node_perc_groove)],
            placements: Vec::new(),
        },
        Lane {
            id: lane_fx_sweep,
            name: "FX Sweep".into(),
            instrument: inst_fx_sweep,
            voice: VoiceSlots::default(),
            launch: vec![
                launch_restart(node_fx_riser),
                launch_restart(node_fx_impact),
            ],
            placements: Vec::new(),
        },
    ];

    // ─── 6. Reusable Sections (6 Definitions → 8 Instances: Build ×2, Drop ×2) ───
    let play_item = |lane: Id,
                     node: Id,
                     start_step: i32,
                     length_steps: u32,
                     phase: PhaseMode,
                     dynamics: Option<f32>| {
        Item::Play {
            lane,
            placement: Placement {
                id: ids.next(),
                node,
                start_step,
                length_steps,
                phase,
                offset_steps: 0,
                context: ContextMode::Own,
                voice: VoiceSlots {
                    transpose: None,
                    dynamics,
                    feel: None,
                },
                exceptions: Vec::new(),
            },
        }
    };
    let silence_item = |lane: Id, start_step: i32, length_steps: u32| Item::Silence {
        id: ids.next(),
        lane,
        start_step,
        length_steps,
    };

    let sec_intro_id = ids.next();
    let sec_tease_id = ids.next();
    let sec_build_id = ids.next();
    let sec_drop_id = ids.next();
    let sec_breakdown_id = ids.next();
    let sec_outro_id = ids.next();

    let drop_kit_lanes = [lane_crash, lane_snare, lane_hats, lane_open_hat, lane_rim];

    let sections = vec![
        // S1: Intro (bars 1–8)
        Section {
            id: sec_intro_id,
            name: "Intro".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            items: vec![play_item(
                lane_bass,
                node_warm_sub,
                64,
                64,
                PhaseMode::Song,
                None,
            )],
        },
        // S2: Hook Tease (bars 9–16)
        Section {
            id: sec_tease_id,
            name: "Hook Tease".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            items: vec![
                play_item(lane_lead, node_hook_tease, 0, 128, PhaseMode::Song, None),
                play_item(
                    lane_bass,
                    node_rolling_bass,
                    0,
                    128,
                    PhaseMode::Song,
                    Some(0.72),
                ),
                play_item(lane_kick, node_kick_4, 0, 128, PhaseMode::Song, None),
                play_item(
                    lane_hats,
                    node_live_hats,
                    0,
                    64,
                    PhaseMode::Song,
                    Some(0.78),
                ),
                play_item(
                    lane_hats,
                    node_live_hats,
                    64,
                    64,
                    PhaseMode::Song,
                    Some(0.84),
                ),
                play_item(
                    lane_open_hat,
                    node_open_hat,
                    0,
                    64,
                    PhaseMode::Song,
                    Some(0.78),
                ),
                play_item(
                    lane_open_hat,
                    node_open_hat,
                    64,
                    64,
                    PhaseMode::Song,
                    Some(0.84),
                ),
                play_item(lane_rim, node_swung_rim, 0, 64, PhaseMode::Song, Some(0.78)),
                play_item(
                    lane_rim,
                    node_swung_rim,
                    64,
                    64,
                    PhaseMode::Song,
                    Some(0.84),
                ),
                play_item(
                    lane_clap,
                    node_backbeat_clap,
                    64,
                    64,
                    PhaseMode::Song,
                    Some(0.84),
                ),
            ],
        },
        // S3 & S6: Build (bars 17–24 & bars 41–48)
        Section {
            id: sec_build_id,
            name: "Build".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            items: vec![
                play_item(lane_lead, node_hook_tease, 0, 120, PhaseMode::Song, None),
                silence_item(lane_chords, 120, 8),
                silence_item(lane_arp, 120, 8),
                play_item(lane_bass, node_warm_sub, 0, 64, PhaseMode::Song, None),
                play_item(
                    lane_build_kick,
                    node_kick_build,
                    64,
                    64,
                    PhaseMode::Restart,
                    None,
                ),
                play_item(
                    lane_hats,
                    node_live_hats,
                    0,
                    64,
                    PhaseMode::Song,
                    Some(0.78),
                ),
                play_item(
                    lane_open_hat,
                    node_open_hat,
                    0,
                    64,
                    PhaseMode::Song,
                    Some(0.78),
                ),
                play_item(lane_rim, node_swung_rim, 0, 64, PhaseMode::Song, Some(0.78)),
                play_item(
                    lane_snare,
                    node_snare_build,
                    64,
                    64,
                    PhaseMode::Restart,
                    Some(0.98),
                ),
                play_item(
                    lane_fx_sweep,
                    node_fx_riser,
                    0,
                    120,
                    PhaseMode::Restart,
                    None,
                ),
            ],
        },
        // S4 & S7: Drop (bars 25–32 & bars 49–56 as Climax)
        Section {
            id: sec_drop_id,
            name: "Drop".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: drop_kit_lanes
                .iter()
                .map(|&lane| {
                    (
                        ParamAddress::Lane {
                            lane,
                            slot: VoiceSlotParam::Dynamics,
                        },
                        0.98,
                    )
                })
                .collect(),
            items: vec![
                play_item(
                    lane_lead,
                    node_hook_main,
                    0,
                    128,
                    PhaseMode::Song,
                    Some(0.92),
                ),
                play_item(lane_chords, node_drop_stabs, 0, 128, PhaseMode::Song, None),
                play_item(lane_bass, node_rolling_bass, 0, 128, PhaseMode::Song, None),
                play_item(lane_kick, node_kick_4, 0, 128, PhaseMode::Song, None),
                play_item(
                    lane_crash,
                    node_drop_crash,
                    0,
                    128,
                    PhaseMode::Section,
                    None,
                ),
                play_item(
                    lane_snare,
                    node_drop_kit_backbeat,
                    0,
                    128,
                    PhaseMode::Section,
                    None,
                ),
                play_item(lane_hats, node_live_hats, 0, 128, PhaseMode::Section, None),
                play_item(
                    lane_open_hat,
                    node_open_hat,
                    0,
                    128,
                    PhaseMode::Section,
                    None,
                ),
                play_item(lane_rim, node_drop_rim, 0, 128, PhaseMode::Section, None),
                play_item(lane_perc, node_perc_groove, 64, 64, PhaseMode::Song, None),
                play_item(
                    lane_fx_sweep,
                    node_fx_impact,
                    0,
                    64,
                    PhaseMode::Restart,
                    None,
                ),
            ],
        },
        // S5: Breakdown (bars 33–40)
        Section {
            id: sec_breakdown_id,
            name: "Breakdown".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            items: vec![
                play_item(lane_bell, node_bell_shimmer, 0, 128, PhaseMode::Song, None),
                play_item(lane_bass, node_warm_sub, 64, 64, PhaseMode::Song, None),
                play_item(
                    lane_crash,
                    node_release_crash,
                    0,
                    16,
                    PhaseMode::Section,
                    Some(0.88),
                ),
                play_item(
                    lane_fx_sweep,
                    node_fx_impact,
                    0,
                    64,
                    PhaseMode::Restart,
                    None,
                ),
            ],
        },
        // S8: Outro (bars 57–64)
        Section {
            id: sec_outro_id,
            name: "Outro".into(),
            length_steps: 128,
            conductor: ConductorSlots::default(),
            values: Vec::new(),
            items: vec![
                play_item(lane_lead, node_hook_tease, 0, 64, PhaseMode::Song, None),
                play_item(lane_bell, node_bell_shimmer, 0, 64, PhaseMode::Song, None),
                play_item(lane_bass, node_warm_sub, 0, 80, PhaseMode::Song, None),
                play_item(lane_kick, node_kick_4, 0, 64, PhaseMode::Song, None),
                play_item(
                    lane_crash,
                    node_drop_crash,
                    0,
                    64,
                    PhaseMode::Section,
                    Some(0.84),
                ),
                play_item(
                    lane_clap,
                    node_backbeat_clap,
                    0,
                    64,
                    PhaseMode::Section,
                    Some(0.84),
                ),
                play_item(
                    lane_hats,
                    node_live_hats,
                    0,
                    64,
                    PhaseMode::Section,
                    Some(0.84),
                ),
            ],
        },
    ];

    let mut climax_values = vec![(
        ParamAddress::Node {
            node: node_sparkle_arp,
            param: NodeParam::ArpRate,
        },
        2.0,
    )];
    climax_values.extend(drop_kit_lanes.iter().map(|&lane| {
        (
            ParamAddress::Lane {
                lane,
                slot: VoiceSlotParam::Dynamics,
            },
            1.0,
        )
    }));

    let instances = vec![
        SectionInstance::new(1, sec_intro_id, 0),
        SectionInstance::new(2, sec_tease_id, 128),
        SectionInstance::new(3, sec_build_id, 256),
        SectionInstance::new(4, sec_drop_id, 384),
        SectionInstance::new(5, sec_breakdown_id, 512),
        // Build #2 (bars 41–48): pins `Sparkle Arp` rate ×2 and lifts Arp without accent shaping.
        SectionInstance {
            id: 6,
            section: sec_build_id,
            start_step: 640,
            conductor: ConductorSlots::default(),
            values: vec![(
                ParamAddress::Node {
                    node: node_sparkle_arp,
                    param: NodeParam::ArpRate,
                },
                2.0,
            )],
            overrides: vec![play_item(
                lane_arp,
                node_arp_lift,
                0,
                120,
                PhaseMode::Song,
                None,
            )],
        },
        // Drop #2 as Climax (bars 49–56): octave Lead, Arp ×2, Ride, Bell, full-bar Perc, kit 100%.
        SectionInstance {
            id: 7,
            section: sec_drop_id,
            start_step: 768,
            conductor: ConductorSlots::default(),
            values: climax_values,
            overrides: vec![
                play_item(lane_lead, node_hook_climax, 0, 128, PhaseMode::Song, None),
                play_item(lane_arp, node_arp_lift, 0, 128, PhaseMode::Song, None),
                play_item(lane_bell, node_bell_shimmer, 0, 128, PhaseMode::Song, None),
                play_item(
                    lane_ride,
                    node_climax_ride,
                    0,
                    128,
                    PhaseMode::Section,
                    None,
                ),
                play_item(lane_perc, node_perc_groove, 0, 128, PhaseMode::Song, None),
            ],
        },
        SectionInstance::new(8, sec_outro_id, 896),
    ];

    // ─── 7. 6 Project Macros (M1..M6), Modulations & Lane-Triggered Sidechain Ducks ───
    let macros = vec![
        // M1: Filter Lift (AUTOMATED across full 64-bar arc!)
        MacroControl {
            index: 0,
            name: "Filter Lift".into(),
            value: 0.60,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_chords,
                        zone: 1,
                        module: SUPERSAW_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(520.0, 0).unwrap(),
                    0.90, // ~10.0 kHz wide-open Supersaw bloom
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_lead,
                        zone: 1,
                        module: LEAD_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(950.0, 0).unwrap(),
                    0.89, // ~9.35 kHz soaring octave Lead bloom
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_arp,
                        zone: 1,
                        module: ARP_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(850.0, 0).unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(8_400.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_chords,
                        zone: 1,
                        module: SUPERSAW_FILTER_MOD,
                        param: ModuleParam::Resonance,
                    },
                    ModuleParam::Resonance
                        .normalize_with_frames(0.12, 0)
                        .unwrap(),
                    ModuleParam::Resonance
                        .normalize_with_frames(0.24, 0)
                        .unwrap(),
                ),
            ],
        },
        // M2: Drop Wash (AUTOMATED transition send throws into Hall + Echo!)
        MacroControl {
            index: 1,
            name: "Drop Wash".into(),
            value: 0.25,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_chords),
                        target: ch_hall_ret,
                    },
                    0.22,
                    0.72,
                ),
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_lead),
                        target: ch_hall_ret,
                    },
                    0.28,
                    0.68,
                ),
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_lead),
                        target: ch_echo_ret,
                    },
                    0.32,
                    0.64,
                ),
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_kit),
                        target: ch_hall_ret,
                    },
                    0.12,
                    0.44,
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_echo_delay,
                        param: EffectParam::Feedback,
                    },
                    EffectParam::Feedback.normalize(0.32),
                    EffectParam::Feedback.normalize(0.60),
                ),
            ],
        },
        // M3: Kit Crisp (playable live — shapes EDM Kit filter, hat zones & Drum Punch air!)
        MacroControl {
            index: 2,
            name: "Kit Crisp".into(),
            value: 0.72,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Rack {
                        instrument: inst_kit,
                        param: RackParam::Cutoff,
                    },
                    RackParam::Cutoff.normalize(2_200.0),
                    RackParam::Cutoff.normalize(20_000.0),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_kit,
                        zone: ZONE_CH,
                        module: KIT_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff
                        .normalize_with_frames(4_200.0, 0)
                        .unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(20_000.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_kit,
                        zone: ZONE_OH,
                        module: KIT_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff
                        .normalize_with_frames(5_000.0, 0)
                        .unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(20_000.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_drum_punch,
                        param: EffectParam::High,
                    },
                    EffectParam::High.normalize(-3.0),
                    EffectParam::High.normalize(3.5),
                ),
            ],
        },
        // M4: Bass Grit (playable live — sweeps Sub Drive cutoff, synth drive & tape saturation!)
        MacroControl {
            index: 3,
            name: "Bass Grit".into(),
            value: 0.45,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_bass,
                        zone: 1,
                        module: BASS_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(280.0, 0).unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(2_400.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_bass,
                        zone: 1,
                        module: BASS_FILTER_MOD,
                        param: ModuleParam::Drive,
                    },
                    ModuleParam::Drive.normalize_with_frames(0.10, 0).unwrap(),
                    ModuleParam::Drive.normalize_with_frames(0.65, 0).unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_bass_drive,
                        param: EffectParam::Drive,
                    },
                    EffectParam::Drive.normalize(0.15),
                    EffectParam::Drive.normalize(0.78),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_bass_drive,
                        param: EffectParam::Mix,
                    },
                    EffectParam::Mix.normalize(0.20),
                    EffectParam::Mix.normalize(0.75),
                ),
            ],
        },
        // M5: Space Air (playable live — expands Sky Hall cathedral + crystalline Bell FM!)
        MacroControl {
            index: 4,
            name: "Space Air".into(),
            value: 0.44,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_sky_hall,
                        param: EffectParam::Decay,
                    },
                    EffectParam::Decay.normalize(1.8),
                    EffectParam::Decay.normalize(5.6),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_sky_hall,
                        param: EffectParam::Damping,
                    },
                    EffectParam::Damping.normalize(2_400.0),
                    EffectParam::Damping.normalize(11_000.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_sky_hall,
                        param: EffectParam::Size,
                    },
                    EffectParam::Size.normalize(0.54),
                    EffectParam::Size.normalize(0.96),
                ),
                MacroBinding::new(
                    ParamAddress::Cable {
                        instrument: inst_bell,
                        zone: 1,
                        cable: BELL_FM_CABLE,
                    },
                    normalize_cable_amount(ModuleKindTag::Vco, InPort::FmIn, 0.08),
                    normalize_cable_amount(ModuleKindTag::Vco, InPort::FmIn, 0.45),
                ),
            ],
        },
        // M6: Gate Pump (AUTOMATED on Build 2 + crankable live — rhythmic Music Filter gate!)
        MacroControl {
            index: 5,
            name: "Gate Pump".into(),
            value: 0.0,
            bindings: vec![
                // Inverted cutoff sweep: 18 kHz transparent at 0% → 1.8 kHz pulsing floor at 100%!
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_music_filter,
                        param: EffectParam::Cutoff,
                    },
                    EffectParam::Cutoff.normalize(18_000.0),
                    EffectParam::Cutoff.normalize(1_800.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_music_filter,
                        param: EffectParam::EnvAmount,
                    },
                    EffectParam::EnvAmount.normalize(0.0),
                    EffectParam::EnvAmount.normalize(3.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_music_filter,
                        param: EffectParam::Resonance,
                    },
                    EffectParam::Resonance.normalize(0.10),
                    EffectParam::Resonance.normalize(0.42),
                ),
            ],
        },
    ];

    let modulations = vec![
        Modulation {
            id: ids.next(),
            name: "M1 Filter Lift".into(),
            target: ParamAddress::Macro { index: 0 },
            node: node_macro_filter_lift,
        },
        Modulation {
            id: ids.next(),
            name: "M2 Drop Wash".into(),
            target: ParamAddress::Macro { index: 1 },
            node: node_macro_drop_wash,
        },
        Modulation {
            id: ids.next(),
            name: "M6 Gate Pump".into(),
            target: ParamAddress::Macro { index: 5 },
            node: node_macro_gate_pump,
        },
        Modulation {
            id: ids.next(),
            name: "FX Sweep Cutoff".into(),
            target: ParamAddress::Module {
                instrument: inst_fx_sweep,
                zone: 1,
                module: FX_SWEEP_FILTER_MOD,
                param: ModuleParam::Cutoff,
            },
            node: node_sweep_cutoff_arc,
        },
        Modulation {
            id: ids.next(),
            name: "FX Sweep Pitch".into(),
            target: ParamAddress::Rack {
                instrument: inst_fx_sweep,
                param: RackParam::Tune,
            },
            node: node_sweep_pitch_arc,
        },
        Modulation {
            id: ids.next(),
            name: "FX Sweep Gain".into(),
            target: ParamAddress::Channel {
                channel: ChannelRef::Channel(ch_fx_sweep),
                param: ChannelParam::Gain,
            },
            node: node_sweep_gain_arc,
        },
    ];

    let ducks = vec![
        Duck {
            id: ids.next(),
            name: "Kick -> Music".into(),
            source_lane: lane_kick,
            target: ChannelRef::Channel(ch_music_grp),
            depth: 0.80,
            recovery_ms: 135.0,
        },
        Duck {
            id: ids.next(),
            name: "Kick -> Bass".into(),
            source_lane: lane_kick,
            target: ChannelRef::Channel(ch_bass),
            depth: 0.82,
            recovery_ms: 84.0,
        },
        Duck {
            id: ids.next(),
            name: "Kick -> Hall".into(),
            source_lane: lane_kick,
            target: ChannelRef::Channel(ch_hall_ret),
            depth: 0.86,
            recovery_ms: 175.0,
        },
        Duck {
            id: ids.next(),
            name: "Build Kick -> Music".into(),
            source_lane: lane_build_kick,
            target: ChannelRef::Channel(ch_music_grp),
            depth: 0.50,
            recovery_ms: 105.0,
        },
        Duck {
            id: ids.next(),
            name: "Kick -> FX Sweep".into(),
            source_lane: lane_kick,
            target: ChannelRef::Channel(ch_fx_sweep),
            depth: 0.72,
            recovery_ms: 110.0,
        },
    ];

    let project = Project {
        version: VERSION,
        title: "Afterglow".into(),
        bpm: 128.0,
        time_signature: cadence_core::music::TimeSignature::default(),
        root_midi: ROOT_MIDI,
        scale: F_MINOR.to_vec(),
        bars: 64,
        harmony: None,
        feel: None,
        nodes: nl.0,
        instruments,
        lanes,
        sections,
        instances,
        mixer,
        ducks,
        modulations,
        macros,
        timing: LiveTiming::default(),
        end: EndRule::Loop,
    };
    project.validate()?;
    let control_warnings = project.check_control_warnings();
    ensure!(
        control_warnings.is_empty(),
        "Unexpected control warnings: {control_warnings:?}"
    );
    Ok(project)
}

fn main() -> Result<()> {
    let project = build_afterglow()?;
    let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/demo/project.json");
    let mut json = Vec::new();
    write_document_json(&mut json, &project, &LiveFlags::default())?;
    std::fs::write(&out_path, &json)?;
    let fx_count: usize = project.mixer.master.inserts.len()
        + project
            .mixer
            .channels
            .iter()
            .map(|c| c.inserts.len())
            .sum::<usize>();
    let named_nodes = project.nodes.iter().filter(|n| n.is_named()).count();
    println!(
        "Wrote {} ({} bytes · {} nodes ({} named) · {} instruments · {} lanes · {} sections ({} instances) · {} macros · {} FX)",
        out_path.display(),
        json.len(),
        project.nodes.len(),
        named_nodes,
        project.instruments.len(),
        project.lanes.len(),
        project.sections.len(),
        project.instances.len(),
        project.macros.len(),
        fx_count,
    );

    if std::env::args().any(|a| a == "--analyze") {
        let grooves =
            cadence_core::filter_patterns::FilterGrooveCatalog::load_from_roots(&[PathBuf::from(
                env!("CARGO_MANIFEST_DIR"),
            )
            .join("presets")])
            .compiled_bank();
        let score = project.compile_with_grooves(&LiveFlags::default(), &[], grooves)?;
        let mut library = SampleLibrary::from_roots(&[], Some(&out_path));
        let loaded = load_project_samples(&score, &mut library);
        loaded.ensure_ready()?;
        let sr = 48_000u32;
        let (report, pcm) = render_schedule_pcm(&[(0, &score)], 0, 1024, loaded.bank, sr)?;
        let frames = pcm.len();
        let mut peak = 0.0_f64;
        let mut clipped = 0usize;
        let mut mid_sq = 0.0_f64;
        let mut side_sq = 0.0_f64;
        for &[li, ri] in &pcm {
            let l = f64::from(li) / 32768.0;
            let r = f64::from(ri) / 32768.0;
            peak = peak.max(l.abs()).max(r.abs());
            if li.abs() >= 32766 || ri.abs() >= 32766 {
                clipped += 1;
            }
            let m = 0.5 * (l + r);
            let s = 0.5 * (l - r);
            mid_sq += m * m;
            side_sq += s * s;
        }
        let rms = ((mid_sq + side_sq) / frames.max(1) as f64).sqrt();
        let width = (side_sq / mid_sq.max(1e-12)).sqrt();
        let tail_peak = report.tail.peak[0].max(report.tail.peak[1]);
        println!(
            "\nAudio analysis (48 kHz, {:.1}s): peak={:.2} dBFS  RMS={:.2} dBFS  tail={:.2} dBFS  width={:.2}  clipped={}  dc={:.6}",
            frames as f64 / f64::from(sr),
            lin_to_db_f64(peak),
            lin_to_db_f64(rms),
            lin_to_db_f64(tail_peak),
            width,
            clipped,
            report.output.dc[0].abs().max(report.output.dc[1].abs()),
        );
        let form = project.form();
        let total_steps = (project.bars * 16).max(1);
        for (i, (inst, sec)) in form.iter().enumerate() {
            let start = (inst.start_step as usize * frames) / total_steps;
            let end = (((inst.start_step + sec.length_steps) as usize * frames) / total_steps)
                .min(frames);
            let mut s_peak = 0.0_f64;
            let mut s_sq = 0.0_f64;
            for &[li, ri] in &pcm[start..end] {
                let l = f64::from(li) / 32768.0;
                let r = f64::from(ri) / 32768.0;
                s_peak = s_peak.max(l.abs()).max(r.abs());
                s_sq += 0.5 * (l * l + r * r);
            }
            let s_rms = (s_sq / (end - start).max(1) as f64).sqrt();
            println!(
                "  S{} {:<12}  peak={:+6.2} dBFS   RMS={:+6.2} dBFS",
                i + 1,
                sec.name,
                lin_to_db_f64(s_peak),
                lin_to_db_f64(s_rms)
            );
        }
        println!("\nChannel peaks (pre → post):");
        for ch in &report.channels {
            let pre = f64::from(ch.input_peak_hold[0].max(ch.input_peak_hold[1]));
            let post = f64::from(ch.output_peak_hold[0].max(ch.output_peak_hold[1]));
            println!(
                "  {:<12}  pre={:+6.2} dBFS ({:.2})  post={:+6.2} dBFS ({:.2}){}{}",
                ch.name,
                lin_to_db_f64(pre),
                pre,
                lin_to_db_f64(post),
                post,
                if ch.hot { "  HOT" } else { "" },
                if ch.clipped { "  !CLIP" } else { "" },
            );
        }
        if let Some(wav_arg) = std::env::args().skip_while(|a| a != "--wav").nth(1) {
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: sr,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&wav_arg, spec)?;
            for &[l, r] in &pcm {
                writer.write_sample(l)?;
                writer.write_sample(r)?;
            }
            writer.finalize()?;
            println!("Rendered WAV -> {wav_arg}");
        }
    }
    Ok(())
}
