//! Reproducible builder for Cadence's Acid Electro / Hardware Groovebox flagship showcase:
//! **"Iron Circuit"**.
//!
//! 48 bars · 132 BPM · A natural minor (~1:27 full hardware-groovebox journey).
//!
//! Showcases Cadence capabilities musically:
//! - Unified modular `RackPatch` instruments together: dual drum kits (`TR-808` + `TR-909` with
//!   per-note `TransformOp::Control` locks & continuous modulations), standalone sampler (`Electro Stab`
//!   using `../../examples/demo/samples/brass-pad.wav`), and 3 sculpted modular synth Racks
//!   (`Acid 303` with native `AcidLowPass` velocity accent, `Fold Bass`, `Gate Pad`).
//! - Nested `Group -> Group` DAG routing:
//!   `808 Kit` + `909 Kit` -> `Percussion` Group -> `Rhythm` Group (joined by `Fold Bass`) -> `Master`,
//!   plus `Acid 303` + `Electro Stab` + `Gate Pad` -> `Synths` Group (sidechain `Duck` off `808 Kick` lane).
//! - All 8 native FX & modes: `Drive(HardClip)` on `Acid 303`, `Drive(Fold)` on `Fold Bass`,
//!   `Drive(Tape)` on `Percussion` & `Master`, rhythmic `Filter` (`FilterEnv` custom node) on
//!   `Gate Pad`, `Delay(Stereo)` 3/16 (`Dub Tape`) + `Delay(PingPong)` 6/16 (`PingPong`) + `Reverb`
//!   (`Room`), `Chorus`, `Compressor`, `Eq`, and `Master` `Limiter` (`-0.8 dBFS`).
//! - All 8 assignable Project Macros (`M1..M8`) populated (with inverted bindings on `M6` & `M8`)
//!   plus automated `ParamAddress::Send` dub throws on phrasing turnarounds.
//! - Retained node algebra: `Follow`, `Mask`, `Euclidean`, `Ratchet`, `Swing`, `Velocity`,
//!   `Control`, `SeededValues`, `RangeFold`, `Every`, `Stack`, `Shape`, and `Ramp` modulation curves.
//!
//! Run from the repository root:
//! ```bash
//! cargo run --release --example build-iron-circuit
//! ```

use anyhow::{ensure, Result};
use cadence_core::assets::load_project_samples;
use cadence_core::dsp::lin_to_db_f64;
use cadence_core::macros::{MacroBinding, MacroControl};
use cadence_core::material::{
    write_document_json, Id, InstrumentInstance, Lane, Launchable, LiveFlags, LiveTiming,
    MixerGraph, Modulation, Node, NodeBody, Placement, Project, Section, SectionInstance,
    TransformOp, ValuePoint, ValueUnit, VoiceSlots, VERSION,
};
use cadence_core::mixer::{
    Channel, ChannelKind, ChannelParam, ChannelRef, ChannelSend, ChannelStrip, ChorusPatch,
    CompressorPatch, DelayMode, DelayPatch, DriveMode, DrivePatch, Duck, EffectDevice, EffectKind,
    EffectParam, EqPatch, FilterPatch, LimiterPatch, MasterChannel, ReverbPatch,
};
use cadence_core::music::{ChordTone, EndRule, NoteEvent, Pitch};
use cadence_core::params::{ParamAddress, ValueMode};
use cadence_core::rack::{
    drum_midi, normalize_cable_amount, EnvMode, EnvModule, FilterMode, FilterModule, InPort,
    LfoModule, LfoShape, ModuleKind, ModuleKindTag, ModuleParam, OutModule, PanelPin, PatchCable,
    PitchTracking, RackModule, RackParam, RackPatch, RackZone, SampleLoopMode, SamplerModule,
    TriggerMode, VcaModule, VcoModule, VoiceMode, VoiceSettings, Waveform, ZoneParam,
};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::render_schedule_pcm;
use std::path::PathBuf;

const ROOT_MIDI: u8 = 45; // A2 (110 Hz)
const SCALE_A_MINOR: [i8; 7] = [0, 2, 3, 5, 7, 8, 10]; // A natural minor

// Stable module & cable IDs inside Iron Circuit Racks referenced by Controls, Macros & Modulations.
const KIT_SAMPLER_MOD: u16 = 1;
const KIT_FILTER_MOD: u16 = 2;
const ACID_FILTER_MOD: u16 = 2;
const ACID_ENV_MOD_CABLE: u16 = 5;
const FOLD_FILTER_MOD: u16 = 3;

// Stable 1-based zone IDs inside TR-808 & TR-909 kit Racks.
const ZONE_808_CP: u16 = 8;
const ZONE_808_CB: u16 = 9;
const ZONE_808_LC: u16 = 12;
const ZONE_808_MC: u16 = 13;
const ZONE_808_HC: u16 = 14;
const ZONE_909_CH: u16 = 7;
const ZONE_909_OH: u16 = 11;

struct IdGen(std::cell::Cell<Id>);
impl IdGen {
    fn new() -> Self {
        Self(std::cell::Cell::new(0))
    }
    fn next(&self) -> Id {
        let next = self.0.get() + 1;
        self.0.set(next);
        next
    }
}

fn fx(id: Id, name: &str, kind: EffectKind) -> EffectDevice {
    EffectDevice {
        id,
        name: name.into(),
        bypassed: false,
        kind,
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

/// A kit hit on a fixed MIDI note (e.g. `drum_midi::BD = 36`), whatever the song key.
fn drum_ev(step: u32, midi: u8, velocity: f32) -> NoteEvent {
    NoteEvent::midi(step, midi)
        .with_velocity(velocity)
        .with_gate(0.75)
}

/// A kit hit on a fixed MIDI note with an explicit gate length.
fn drum_ev_gate(step: u32, midi: u8, velocity: f32, gate: f32) -> NoteEvent {
    NoteEvent::midi(step, midi)
        .with_velocity(velocity)
        .with_gate(gate)
}

/// Stack multiple simultaneous drum hits on a single step (same kit).
fn drum_chord_ev(step: u32, hits: &[(u8, f32)]) -> NoteEvent {
    drum_ev(step, hits[0].0, hits[0].1).with_chord(
        hits[1..]
            .iter()
            .map(|&(midi, velocity)| ChordTone {
                pitch: Pitch::Midi(midi),
                velocity,
                gate: 0.75,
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

#[allow(clippy::too_many_arguments)]
fn sample_zone(
    id: u16,
    name: &str,
    midi: u8,
    path: &str,
    gain_db: f32,
    pan: f32,
    choke_group: Option<u8>,
    cutoff_hz: f32,
) -> RackZone {
    RackZone {
        id,
        name: name.into(),
        low_midi: midi,
        high_midi: midi,
        root_midi: midi,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db,
        pan,
        choke_group,
        muted: false,
        solo: false,
        voice: VoiceSettings::default(),
        modules: vec![
            RackModule::new(
                KIT_SAMPLER_MOD,
                "Sampler",
                ModuleKind::Sampler(SamplerModule {
                    path: Some(path.into()),
                    root_midi: midi,
                    one_shot: true,
                    ..SamplerModule::default()
                }),
            ),
            RackModule::new(
                KIT_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz,
                    resonance: 0.0,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(3, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, KIT_SAMPLER_MOD, KIT_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, KIT_FILTER_MOD, 3, InPort::In, 1.0),
        ],
    }
}

fn tr808_kit() -> RackPatch {
    // 16 authentic TR-808 zones using 100% MIT factory samples (repo-relative from examples/iron-circuit/).
    // Stable 1-based zone IDs: 1=BD, 2=SD, 3=LT, 4=MT, 5=HT, 6=RS, 7=CH, 8=CP,
    //                          9=CB, 10=CY, 11=OH, 12=LC, 13=MC, 14=HC, 15=CL, 16=MA.
    let base = "../../factory-samples/tr-808";
    RackPatch {
        kit_name: "TR-808".into(),
        zones: vec![
            sample_zone(
                1,
                "BD",
                drum_midi::BD,
                &format!("{base}/01-bd.wav"),
                0.0,
                0.0,
                None,
                20_000.0,
            ),
            sample_zone(
                2,
                "SD",
                drum_midi::SD,
                &format!("{base}/02-sd.wav"),
                -0.2,
                -0.04,
                None,
                20_000.0,
            ),
            sample_zone(
                3,
                "LT",
                drum_midi::LT,
                &format!("{base}/03-lt.wav"),
                0.0,
                -0.34,
                None,
                16_000.0,
            ),
            sample_zone(
                4,
                "MT",
                drum_midi::MT,
                &format!("{base}/04-mt.wav"),
                0.0,
                0.04,
                None,
                16_000.0,
            ),
            sample_zone(
                5,
                "HT",
                drum_midi::HT,
                &format!("{base}/05-ht.wav"),
                0.0,
                0.36,
                None,
                16_000.0,
            ),
            sample_zone(
                6,
                "RS",
                drum_midi::RS,
                &format!("{base}/06-rs.wav"),
                0.4,
                -0.26,
                None,
                18_000.0,
            ),
            sample_zone(
                7,
                "CH",
                drum_midi::CH,
                &format!("{base}/07-ch.wav"),
                -3.4,
                0.18,
                Some(1),
                18_000.0,
            ),
            sample_zone(
                8,
                "CP",
                drum_midi::CP,
                &format!("{base}/08-cp.wav"),
                -0.5,
                -0.10,
                None,
                14_000.0,
            ),
            sample_zone(
                9,
                "CB",
                drum_midi::CB_OR_CR,
                &format!("{base}/09-cb.wav"),
                -2.4,
                0.28,
                None,
                12_000.0,
            ),
            sample_zone(
                10,
                "CY",
                drum_midi::CY_OR_RD,
                &format!("{base}/10-cy.wav"),
                -6.5,
                -0.24,
                None,
                16_000.0,
            ),
            sample_zone(
                11,
                "OH",
                drum_midi::OH,
                &format!("{base}/11-oh.wav"),
                -4.2,
                0.24,
                Some(1),
                16_000.0,
            ),
            sample_zone(
                12,
                "LC",
                drum_midi::LC,
                &format!("{base}/12-lc.wav"),
                1.0,
                -0.42,
                None,
                12_000.0,
            ),
            sample_zone(
                13,
                "MC",
                drum_midi::MC,
                &format!("{base}/13-mc.wav"),
                0.8,
                0.08,
                None,
                12_000.0,
            ),
            sample_zone(
                14,
                "HC",
                drum_midi::HC,
                &format!("{base}/14-hc.wav"),
                0.8,
                0.44,
                None,
                14_000.0,
            ),
            sample_zone(
                15,
                "CL",
                drum_midi::CL,
                &format!("{base}/15-cl.wav"),
                -0.2,
                -0.32,
                None,
                16_000.0,
            ),
            sample_zone(
                16,
                "MA",
                drum_midi::MA,
                &format!("{base}/16-ma.wav"),
                -1.8,
                0.32,
                None,
                18_000.0,
            ),
        ],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 20_000.0,
        resonance: 0.0,
        panel_pins: vec![
            PanelPin::zone(ZONE_808_LC, ZoneParam::Pan, "LC Pan"),
            PanelPin::zone(ZONE_808_HC, ZoneParam::Pan, "HC Pan"),
            PanelPin::module(
                ZONE_808_CP,
                KIT_FILTER_MOD,
                ModuleParam::Cutoff,
                "CP Cutoff",
            ),
            PanelPin::module(
                ZONE_808_CB,
                KIT_SAMPLER_MOD,
                ModuleParam::CoarseTune,
                "CB Tune",
            ),
            PanelPin::module(
                ZONE_808_CB,
                KIT_FILTER_MOD,
                ModuleParam::Cutoff,
                "CB Cutoff",
            ),
        ],
    }
}

fn tr808_kick_rack() -> RackPatch {
    // Dedicated TR-808 BD instance routed into the same `808 Kit` channel so its Part
    // drives the `Synths` sidechain Duck cleanly without false triggers from congas/hats!
    let zone = RackZone {
        id: 1,
        name: "808 Kick".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: drum_midi::BD,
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
                "Sampler",
                ModuleKind::Sampler(SamplerModule {
                    path: Some("../../factory-samples/tr-808/01-bd.wav".into()),
                    root_midi: drum_midi::BD,
                    coarse_semitones: 0,
                    fine_cents: 0.0,
                    sample_start: 0,
                    sample_end: 0,
                    loop_mode: SampleLoopMode::Off,
                    loop_start: 0,
                    loop_end: 0,
                    loop_xfade_ms: 4.0,
                    one_shot: true,
                    level: 1.0,
                    slices: Vec::new(),
                }),
            ),
            RackModule::new(2, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, 1, ModuleParam::RootMidi, "Root"),
            PanelPin::module(1, 1, ModuleParam::CoarseTune, "Coarse"),
            PanelPin::module(1, 1, ModuleParam::Fine, "Fine"),
            PanelPin::module(1, 2, ModuleParam::Pan, "Pan"),
        ],
    )
}

fn tr909_kit() -> RackPatch {
    // 11 authentic TR-909 zones using 100% MIT factory samples.
    // Stable 1-based zone IDs: 1=BD, 2=SD, 3=LT, 4=MT, 5=HT, 6=RS, 7=CH, 8=CP, 9=CR, 10=RD, 11=OH.
    let base = "../../factory-samples/tr-909";
    RackPatch {
        kit_name: "TR-909".into(),
        zones: vec![
            sample_zone(
                1,
                "BD",
                drum_midi::BD,
                &format!("{base}/01-bd.wav"),
                -2.5,
                0.0,
                None,
                16_000.0,
            ),
            sample_zone(
                2,
                "SD",
                drum_midi::SD,
                &format!("{base}/02-sd.wav"),
                0.5,
                0.04,
                None,
                18_000.0,
            ),
            sample_zone(
                3,
                "LT",
                drum_midi::LT,
                &format!("{base}/03-lt.wav"),
                1.2,
                -0.32,
                None,
                16_000.0,
            ),
            sample_zone(
                4,
                "MT",
                drum_midi::MT,
                &format!("{base}/04-mt.wav"),
                1.2,
                0.05,
                None,
                16_000.0,
            ),
            sample_zone(
                5,
                "HT",
                drum_midi::HT,
                &format!("{base}/05-ht.wav"),
                1.2,
                0.34,
                None,
                16_000.0,
            ),
            sample_zone(
                6,
                "RS",
                drum_midi::RS,
                &format!("{base}/06-rs.wav"),
                1.8,
                0.28,
                None,
                18_000.0,
            ),
            sample_zone(
                7,
                "CH",
                drum_midi::CH,
                &format!("{base}/07-ch.wav"),
                -3.2,
                -0.18,
                Some(1),
                16_500.0,
            ),
            sample_zone(
                8,
                "CP",
                drum_midi::CP,
                &format!("{base}/08-cp.wav"),
                -0.8,
                0.12,
                None,
                15_000.0,
            ),
            sample_zone(
                9,
                "CR",
                drum_midi::CB_OR_CR,
                &format!("{base}/09-cr.wav"),
                -5.4,
                -0.26,
                None,
                16_000.0,
            ),
            sample_zone(
                10,
                "RD",
                drum_midi::CY_OR_RD,
                &format!("{base}/10-rd.wav"),
                -3.4,
                0.30,
                None,
                17_000.0,
            ),
            sample_zone(
                11,
                "OH",
                drum_midi::OH,
                &format!("{base}/11-oh.wav"),
                -2.2,
                0.22,
                Some(1),
                15_500.0,
            ),
        ],
        gain_db: 0.0,
        pan: 0.0,
        tune_semitones: 0.0,
        cutoff_hz: 16_000.0,
        resonance: 0.04,
        panel_pins: vec![
            PanelPin::zone(ZONE_909_OH, ZoneParam::Pan, "OH Pan"),
            PanelPin::module(
                ZONE_909_OH,
                KIT_FILTER_MOD,
                ModuleParam::Cutoff,
                "OH Cutoff",
            ),
            PanelPin::module(
                ZONE_909_CH,
                KIT_FILTER_MOD,
                ModuleParam::Cutoff,
                "CH Cutoff",
            ),
        ],
    }
}

fn electro_stab_rack() -> RackPatch {
    // Filtered Detroit electro chord stab using the MIT brass-pad.wav (root C4 = MIDI 60).
    let zone = RackZone {
        id: 1,
        name: "Electro Stab".into(),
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
                "Sampler",
                ModuleKind::Sampler(SamplerModule {
                    path: Some("../../examples/demo/samples/brass-pad.wav".into()),
                    root_midi: 60,
                    coarse_semitones: 0,
                    fine_cents: 0.0,
                    sample_start: 0,
                    sample_end: 0,
                    loop_mode: SampleLoopMode::Off,
                    loop_start: 0,
                    loop_end: 0,
                    loop_xfade_ms: 4.0,
                    one_shot: false,
                    level: 1.0,
                    slices: Vec::new(),
                }),
            ),
            RackModule::new(
                2,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 3600.0,
                    resonance: 0.24,
                    drive: 0.0,
                    key_tracking: 0.0,
                    vel_amount: 0.0,
                    mix: 1.0,
                }),
            ),
            RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                4,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.5,
                    decay_ms: 235.0,
                    sustain: 0.22,
                    release_ms: 145.0,
                    trigger_mode: TriggerMode::Gate,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(5, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, 2, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 5, InPort::In, 1.0),
            PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, 1, ModuleParam::RootMidi, "Root"),
            PanelPin::module(1, 2, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, 2, ModuleParam::Resonance, "Res"),
            PanelPin::module(1, 4, ModuleParam::Attack, "Attack"),
            PanelPin::module(1, 4, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, 4, ModuleParam::Sustain, "Sustain"),
            PanelPin::module(1, 4, ModuleParam::Release, "Release"),
            PanelPin::module(1, 5, ModuleParam::Pan, "Pan"),
        ],
    )
}

fn acid_303_rack() -> RackPatch {
    // Authentic TB-303 Acid Lead: single raw Saw into 4-pole nonlinear AcidLowPass
    // with mono legato glide and native velocity > 0.85 accent squelch!
    let zone = RackZone {
        id: 1,
        name: "Acid 303".into(),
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
            glide_ms: 56.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: true,
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Saw,
                    level: 0.92,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                ACID_FILTER_MOD,
                "Acid Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::AcidLowPass,
                    cutoff_hz: 420.0,
                    resonance: 0.72,
                    drive: 0.32,
                    key_tracking: 0.28,
                    vel_amount: 2.35, // Accents (vel >= 0.94) trigger authentic 303 wow + snappy decay!
                    mix: 1.0,
                }),
            ),
            RackModule::new(3, "VCA", ModuleKind::Vca(VcaModule::default())),
            RackModule::new(
                4,
                "Amp Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.0,
                    decay_ms: 260.0,
                    sustain: 0.56,
                    release_ms: 52.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                5,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 1.2,
                    decay_ms: 215.0,
                    sustain: 0.0,
                    release_ms: 85.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(6, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, ACID_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, ACID_FILTER_MOD, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 6, InPort::In, 1.0),
            PatchCable::new(4, 4, 3, InPort::Cv, 1.0),
            PatchCable::new(ACID_ENV_MOD_CABLE, 5, ACID_FILTER_MOD, InPort::Cv, 2.75),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, 1, ModuleParam::Waveform, "Wave"),
            PanelPin::module(1, 1, ModuleParam::Tune, "Tune"),
            PanelPin::module(1, ACID_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, ACID_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::cable(1, ACID_ENV_MOD_CABLE, "Env Mod"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::module(1, ACID_FILTER_MOD, ModuleParam::VelAmount, "Accent"),
            PanelPin::module(1, ACID_FILTER_MOD, ModuleParam::Drive, "Drive"),
            PanelPin::zone(1, ZoneParam::Glide, "Glide"),
        ],
    )
}

fn fold_bass_rack() -> RackPatch {
    // Funky West-Coast Triangle+Sine electro bass designed to bloom through Drive(Fold).
    let zone = RackZone {
        id: 1,
        name: "Fold Bass".into(),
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
            glide_ms: 22.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: true,
        },
        modules: vec![
            RackModule::new(
                1,
                "VCO A",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Triangle,
                    level: 0.88,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Sine,
                    fine_cents: 3.0,
                    level: 0.44,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                FOLD_FILTER_MOD,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 680.0,
                    resonance: 0.22,
                    drive: 0.16,
                    key_tracking: 0.18,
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
                    attack_ms: 1.2,
                    decay_ms: 220.0,
                    sustain: 0.72,
                    release_ms: 68.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "Filter Env",
                ModuleKind::Env(EnvModule {
                    mode: EnvMode::Adsr,
                    attack_ms: 0.8,
                    decay_ms: 135.0,
                    sustain: 0.16,
                    release_ms: 150.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(7, "Out", ModuleKind::Out(OutModule::default())),
        ],
        cables: vec![
            PatchCable::new(1, 1, FOLD_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(2, 2, FOLD_FILTER_MOD, InPort::In, 1.0),
            PatchCable::new(3, FOLD_FILTER_MOD, 4, InPort::In, 1.0),
            PatchCable::new(4, 4, 7, InPort::In, 1.0),
            PatchCable::new(5, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(6, 6, FOLD_FILTER_MOD, InPort::Cv, 1.9),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, FOLD_FILTER_MOD, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, FOLD_FILTER_MOD, ModuleParam::Resonance, "Res"),
            PanelPin::module(1, FOLD_FILTER_MOD, ModuleParam::Drive, "Drive"),
            PanelPin::cable(1, 6, "Env Mod"),
            PanelPin::module(1, 5, ModuleParam::Decay, "Decay"),
            PanelPin::zone(1, ZoneParam::Glide, "Glide"),
        ],
    )
}

fn gate_pad_rack() -> RackPatch {
    // Lush wide analog Detroit electro pad shaped rhythmically by the Filter(FilterEnv) insert.
    let zone = RackZone {
        id: 1,
        name: "Gate Pad".into(),
        low_midi: 0,
        high_midi: 127,
        root_midi: 60,
        low_vel: 0.0,
        high_vel: 1.0,
        gain_db: -11.0,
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
                    fine_cents: -9.0,
                    level: 0.48,
                    unison_voices: 2,
                    unison_detune_cents: 11.0,
                    unison_width: 0.86,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                2,
                "VCO B",
                ModuleKind::Vco(VcoModule {
                    waveform: Waveform::Pulse,
                    fine_cents: 9.0,
                    pulse_width: 0.38,
                    level: 0.42,
                    unison_voices: 2,
                    unison_detune_cents: 11.0,
                    unison_width: 0.86,
                    ..VcoModule::default()
                }),
            ),
            RackModule::new(
                3,
                "Filter",
                ModuleKind::Filter(FilterModule {
                    mode: FilterMode::LowPass,
                    cutoff_hz: 5600.0,
                    resonance: 0.14,
                    drive: 0.08,
                    key_tracking: 0.28,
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
                    attack_ms: 28.0,
                    decay_ms: 520.0,
                    sustain: 0.86,
                    release_ms: 280.0,
                    ..EnvModule::default()
                }),
            ),
            RackModule::new(
                6,
                "LFO",
                ModuleKind::Lfo(LfoModule {
                    shape: LfoShape::Sine,
                    rate_hz: 0.28,
                    retrigger: false,
                    ..LfoModule::default()
                }),
            ),
            RackModule::new(
                7,
                "Out",
                ModuleKind::Out(OutModule {
                    gain_db: 0.0,
                    pan: 0.0,
                    spread: 0.76,
                }),
            ),
        ],
        cables: vec![
            PatchCable::new(1, 1, 3, InPort::In, 1.0),
            PatchCable::new(2, 2, 3, InPort::In, 1.0),
            PatchCable::new(3, 3, 4, InPort::In, 1.0),
            PatchCable::new(4, 4, 7, InPort::In, 1.0),
            PatchCable::new(5, 5, 4, InPort::Cv, 1.0),
            PatchCable::new(6, 6, 3, InPort::Cv, 0.12),
            PatchCable::new(7, 6, 2, InPort::PwCv, 0.18),
        ],
    };
    single_zone_rack(
        zone,
        vec![
            PanelPin::module(1, 3, ModuleParam::Cutoff, "Cutoff"),
            PanelPin::module(1, 3, ModuleParam::Resonance, "Res"),
            PanelPin::module(1, 5, ModuleParam::Attack, "Attack"),
            PanelPin::module(1, 5, ModuleParam::Release, "Release"),
            PanelPin::module(1, 6, ModuleParam::LfoRate, "LFO Rate"),
            PanelPin::module(1, 7, ModuleParam::Spread, "Spread"),
        ],
    )
}

fn build_iron_circuit() -> Result<Project> {
    let ids = IdGen::new();

    // ─── 1. Pattern IDs needed ahead of mixer (Filter env_node_id) ───
    let pat_pad_gate_groove = ids.next();

    // ─── 2. Mixer Architecture: Nested Group -> Group DAG + 3 Returns + Master ───
    // Audio (6): 808 Kit, 909 Kit, Fold Bass, Acid 303, Electro Stab, Gate Pad
    // Groups (3): Percussion -> Rhythm -> Master; Synths -> Master (sidechained off 808 Kick)
    // Returns (3): Dub Tape (Stereo 3/16), PingPong (PingPong 6/16), Room (Reverb)
    let ch_perc_grp = ids.next();
    let ch_rhythm_grp = ids.next();
    let ch_synths_grp = ids.next();
    let ch_dub_ret = ids.next();
    let ch_pp_ret = ids.next();
    let ch_room_ret = ids.next();

    let ch_808 = ids.next();
    let ch_909 = ids.next();
    let ch_fold = ids.next();
    let ch_303 = ids.next();
    let ch_stab = ids.next();
    let ch_pad = ids.next();

    // Named FX device IDs for Macro bindings & clean signal graph inspection (22 total <= 22)
    let fx_perc_comp = ids.next();
    let fx_perc_tape = ids.next();
    let fx_rhythm_eq = ids.next();
    let fx_rhythm_comp = ids.next();
    let fx_synths_eq = ids.next();
    let fx_808_eq = ids.next();
    let fx_909_eq = ids.next();
    let fx_fold_drive = ids.next();
    let fx_fold_eq = ids.next();
    let fx_303_drive = ids.next();
    let fx_303_eq = ids.next();
    let fx_stab_chorus = ids.next();
    let fx_stab_eq = ids.next();
    let fx_pad_filter = ids.next();
    let fx_pad_chorus = ids.next();
    let fx_dub_delay = ids.next();
    let fx_dub_eq = ids.next();
    let fx_pp_delay = ids.next();
    let fx_room_verb = ids.next();
    let fx_master_tape = ids.next();
    let fx_master_eq = ids.next();
    let fx_master_lim = ids.next();

    // Nested Percussion Group -> Rhythm Group
    let mut perc_grp = Channel::new(ch_perc_grp, ChannelKind::Group, "Percussion");
    perc_grp.output = ChannelRef::Channel(ch_rhythm_grp);
    perc_grp.strip.gain = 0.70;
    perc_grp.inserts = vec![
        fx(
            fx_perc_comp,
            "Perc Glue",
            EffectKind::Compressor(CompressorPatch {
                threshold_db: -13.0,
                ratio: 2.6,
                attack_ms: 12.0,
                release_ms: 82.0,
                makeup_db: 0.8,
                mix: 0.62,
            }),
        ),
        fx(
            fx_perc_tape,
            "Perc Tape",
            EffectKind::Drive(DrivePatch {
                mode: DriveMode::Tape,
                drive: 0.24,
                asymmetry: 0.0,
                tone_hz: 14_500.0,
                output_db: 0.0,
                mix: 0.48,
            }),
        ),
    ];

    // Rhythm Group (Percussion Group + Fold Bass) -> Master
    let mut rhythm_grp = Channel::new(ch_rhythm_grp, ChannelKind::Group, "Rhythm");
    rhythm_grp.output = ChannelRef::Master;
    rhythm_grp.strip.gain = 0.74;
    rhythm_grp.inserts = vec![
        fx(
            fx_rhythm_eq,
            "Rhythm Sculpt",
            EffectKind::Eq(EqPatch {
                hpf_hz: 28.0,
                low_db: 1.0,
                mid_db: -0.9,
                mid_hz: 320.0,
                mid_q: 0.9,
                high_db: 1.0,
            }),
        ),
        fx(
            fx_rhythm_comp,
            "Rhythm Glue",
            EffectKind::Compressor(CompressorPatch {
                threshold_db: -12.5,
                ratio: 2.2,
                attack_ms: 16.0,
                release_ms: 98.0,
                makeup_db: 0.6,
                mix: 0.62,
            }),
        ),
    ];

    // Synths Group (Acid 303 + Electro Stab + Gate Pad) -> Master (sidechain Ducked off 808 Kick!)
    let mut synths_grp = Channel::new(ch_synths_grp, ChannelKind::Group, "Synths");
    synths_grp.output = ChannelRef::Master;
    synths_grp.strip.gain = 0.74;
    synths_grp.inserts = vec![fx(
        fx_synths_eq,
        "Synths Pocket",
        EffectKind::Eq(EqPatch {
            hpf_hz: 120.0,
            low_db: -1.4,
            mid_db: 0.5,
            mid_hz: 1450.0,
            mid_q: 0.8,
            high_db: 1.3,
        }),
    )];

    // Return 1: Dub Tape (Delay Stereo 3/16 + analog rolloff EQ)
    let mut dub_ret = Channel::new(ch_dub_ret, ChannelKind::Return, "Dub Tape");
    dub_ret.strip.gain = 0.68;
    dub_ret.inserts = vec![
        fx(
            fx_dub_delay,
            "Dub 3/16",
            EffectKind::Delay(DelayPatch {
                mode: DelayMode::Stereo,
                steps: 3.0,
                feedback: 0.38,
                mix: 1.0,
            }),
        ),
        fx(
            fx_dub_eq,
            "Dub Filter",
            EffectKind::Eq(EqPatch {
                hpf_hz: 340.0,
                low_db: -4.0,
                mid_db: 0.6,
                mid_hz: 1200.0,
                mid_q: 0.9,
                high_db: -3.2,
            }),
        ),
    ];

    // Return 2: PingPong (Delay PingPong 6/16)
    let mut pp_ret = Channel::new(ch_pp_ret, ChannelKind::Return, "PingPong");
    pp_ret.strip.gain = 0.64;
    pp_ret.inserts = vec![fx(
        fx_pp_delay,
        "PingPong 6/16",
        EffectKind::Delay(DelayPatch {
            mode: DelayMode::PingPong,
            steps: 6.0,
            feedback: 0.36,
            mix: 1.0,
        }),
    )];

    // Return 3: Room (Hardware Room Reverb)
    let mut room_ret = Channel::new(ch_room_ret, ChannelKind::Return, "Room");
    room_ret.strip.gain = 0.52;
    room_ret.inserts = vec![fx(
        fx_room_verb,
        "Hardware Room",
        EffectKind::Reverb(ReverbPatch {
            size: 0.54,
            decay_seconds: 1.45,
            damping_hz: 4800.0,
            predelay_ms: 14.0,
            mix: 1.0,
            width: 0.86,
        }),
    )];

    // Audio Channels
    let mut c_808 = Channel::new(ch_808, ChannelKind::Audio, "808 Kit");
    c_808.output = ChannelRef::Channel(ch_perc_grp);
    c_808.strip = ChannelStrip {
        gain: 0.78,
        pan: 0.0,
    };
    c_808.inserts = vec![fx(
        fx_808_eq,
        "808 Weight",
        EffectKind::Eq(EqPatch {
            hpf_hz: 30.0,
            low_db: 1.2,
            mid_db: -0.8,
            mid_hz: 380.0,
            mid_q: 0.9,
            high_db: 1.0,
        }),
    )];
    c_808.sends = vec![
        ChannelSend {
            target: ch_dub_ret,
            amount: 0.08,
        },
        ChannelSend {
            target: ch_room_ret,
            amount: 0.14,
        },
    ];

    let mut c_909 = Channel::new(ch_909, ChannelKind::Audio, "909 Kit");
    c_909.output = ChannelRef::Channel(ch_perc_grp);
    c_909.strip = ChannelStrip {
        gain: 0.62,
        pan: 0.04,
    };
    c_909.inserts = vec![fx(
        fx_909_eq,
        "909 Crisp",
        EffectKind::Eq(EqPatch {
            hpf_hz: 88.0,
            low_db: -2.0,
            mid_db: 0.8,
            mid_hz: 2600.0,
            mid_q: 0.9,
            high_db: 1.6,
        }),
    )];
    c_909.sends = vec![
        ChannelSend {
            target: ch_dub_ret,
            amount: 0.06,
        },
        ChannelSend {
            target: ch_room_ret,
            amount: 0.18,
        },
    ];

    let mut c_fold = Channel::new(ch_fold, ChannelKind::Audio, "Fold Bass");
    c_fold.output = ChannelRef::Channel(ch_rhythm_grp);
    c_fold.strip = ChannelStrip {
        gain: 0.50,
        pan: 0.0,
    };
    c_fold.inserts = vec![
        fx(
            fx_fold_drive,
            "West Fold",
            EffectKind::Drive(DrivePatch {
                mode: DriveMode::Fold,
                drive: 0.34,
                asymmetry: 0.0,
                tone_hz: 2600.0,
                output_db: 0.0,
                mix: 0.56,
            }),
        ),
        fx(
            fx_fold_eq,
            "Fold Anchor",
            EffectKind::Eq(EqPatch {
                hpf_hz: 34.0,
                low_db: 2.2,
                mid_db: -1.4,
                mid_hz: 460.0,
                mid_q: 0.9,
                high_db: -0.6,
            }),
        ),
    ];

    let mut c_303 = Channel::new(ch_303, ChannelKind::Audio, "Acid 303");
    c_303.output = ChannelRef::Channel(ch_synths_grp);
    c_303.strip = ChannelStrip {
        gain: 0.56,
        pan: 0.0,
    };
    c_303.inserts = vec![
        fx(
            fx_303_drive,
            "303 Diode",
            EffectKind::Drive(DrivePatch {
                mode: DriveMode::HardClip,
                drive: 0.38,
                asymmetry: 0.0,
                tone_hz: 3900.0,
                output_db: -2.4,
                mix: 0.56,
            }),
        ),
        fx(
            fx_303_eq,
            "303 Bite",
            EffectKind::Eq(EqPatch {
                hpf_hz: 155.0,
                low_db: -1.2,
                mid_db: 0.8,
                mid_hz: 1150.0,
                mid_q: 1.0,
                high_db: -2.2,
            }),
        ),
    ];
    c_303.sends = vec![
        ChannelSend {
            target: ch_pp_ret,
            amount: 0.16,
        },
        ChannelSend {
            target: ch_room_ret,
            amount: 0.18,
        },
    ];

    let mut c_stab = Channel::new(ch_stab, ChannelKind::Audio, "Electro Stab");
    c_stab.output = ChannelRef::Channel(ch_synths_grp);
    c_stab.strip = ChannelStrip {
        gain: 1.48,
        pan: 0.18,
    };
    c_stab.inserts = vec![
        fx(
            fx_stab_chorus,
            "Stab Width",
            EffectKind::Chorus(ChorusPatch {
                rate_hz: 0.52,
                depth: 0.46,
                width: 0.86,
                mix: 0.44,
            }),
        ),
        fx(
            fx_stab_eq,
            "Stab Crisp",
            EffectKind::Eq(EqPatch {
                hpf_hz: 200.0,
                low_db: -1.6,
                mid_db: 1.6,
                mid_hz: 1800.0,
                mid_q: 0.9,
                high_db: 2.0,
            }),
        ),
    ];
    c_stab.sends = vec![
        ChannelSend {
            target: ch_pp_ret,
            amount: 0.28,
        },
        ChannelSend {
            target: ch_room_ret,
            amount: 0.26,
        },
    ];

    let mut c_pad = Channel::new(ch_pad, ChannelKind::Audio, "Gate Pad");
    c_pad.output = ChannelRef::Channel(ch_synths_grp);
    c_pad.strip = ChannelStrip {
        gain: 0.96,
        pan: -0.14,
    };
    c_pad.inserts = vec![
        fx(
            fx_pad_filter,
            "Pad Gate",
            EffectKind::Filter(FilterPatch {
                mode: FilterMode::LowPass,
                cutoff_hz: 640.0,
                resonance: 0.36,
                drive: 0.16,
                mix: 1.0,
                env_pattern: 0,
                env_node_id: Some(pat_pad_gate_groove),
                env_amount: 2.35,
                env_decay_ms: 170.0,
            }),
        ),
        fx(
            fx_pad_chorus,
            "Pad Swirl",
            EffectKind::Chorus(ChorusPatch {
                rate_hz: 0.36,
                depth: 0.60,
                width: 0.94,
                mix: 0.48,
            }),
        ),
    ];
    c_pad.sends = vec![
        ChannelSend {
            target: ch_pp_ret,
            amount: 0.14,
        },
        ChannelSend {
            target: ch_room_ret,
            amount: 0.34,
        },
    ];

    let mixer = MixerGraph {
        channels: vec![
            c_808, c_909, c_fold, c_303, c_stab, c_pad, perc_grp, rhythm_grp, synths_grp, dub_ret,
            pp_ret, room_ret,
        ],
        master: MasterChannel {
            strip: ChannelStrip {
                gain: 1.0, // Unity 0.0 dB so Master Limiter -0.8 dBFS ceiling lands exact!
                pan: 0.0,
            },
            inserts: vec![
                fx(
                    fx_master_tape,
                    "Master Tape",
                    EffectKind::Drive(DrivePatch {
                        mode: DriveMode::Tape,
                        drive: 0.14,
                        asymmetry: 0.0,
                        tone_hz: 16_800.0,
                        output_db: 0.0,
                        mix: 0.28,
                    }),
                ),
                fx(
                    fx_master_eq,
                    "Master Tilt",
                    EffectKind::Eq(EqPatch {
                        hpf_hz: 26.0,
                        low_db: 0.6,
                        mid_db: -0.3,
                        mid_hz: 360.0,
                        mid_q: 0.8,
                        high_db: 0.9,
                    }),
                ),
                fx(
                    fx_master_lim,
                    "Master Limiter",
                    EffectKind::Limiter(LimiterPatch {
                        ceiling_db: -0.8,
                        input_drive_db: 2.2,
                        release_ms: 68.0,
                        mix: 1.0,
                    }),
                ),
            ],
        },
    };

    let total_fx: usize = mixer.master.inserts.len()
        + mixer
            .channels
            .iter()
            .map(|c| c.inserts.len())
            .sum::<usize>();
    ensure!(total_fx <= 22, "FX device count {total_fx} must stay <= 22");

    // ─── 3. Instruments (7 Unified Modular Rack Instruments) ───
    let inst_808_kick = ids.next();
    let inst_808 = ids.next();
    let inst_909 = ids.next();
    let inst_stab = ids.next();
    let inst_303 = ids.next();
    let inst_fold = ids.next();
    let inst_pad = ids.next();

    let instruments = vec![
        InstrumentInstance {
            id: inst_808_kick,
            name: "808 Kick".into(),
            channel: ch_808,
            rack: tr808_kick_rack(),
        },
        InstrumentInstance {
            id: inst_808,
            name: "TR-808".into(),
            channel: ch_808,
            rack: tr808_kit(),
        },
        InstrumentInstance {
            id: inst_909,
            name: "TR-909".into(),
            channel: ch_909,
            rack: tr909_kit(),
        },
        InstrumentInstance {
            id: inst_stab,
            name: "Electro Stab".into(),
            channel: ch_stab,
            rack: electro_stab_rack(),
        },
        InstrumentInstance {
            id: inst_303,
            name: "Acid 303".into(),
            channel: ch_303,
            rack: acid_303_rack(),
        },
        InstrumentInstance {
            id: inst_fold,
            name: "Fold Bass".into(),
            channel: ch_fold,
            rack: fold_bass_rack(),
        },
        InstrumentInstance {
            id: inst_pad,
            name: "Gate Pad".into(),
            channel: ch_pad,
            rack: gate_pad_rack(),
        },
    ];

    // ─── 4. Retained Nodes (Named Shared Cells + Unnamed Single-Consumer Chains) ───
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
    let value_points = |pairs: &[(u32, f32)]| -> Vec<ValuePoint> {
        pairs
            .iter()
            .map(|&(step, value)| ValuePoint { step, value })
            .collect()
    };

    // 4a. Custom rhythmic FilterEnv trigger groove for `Gate Pad` (`env_node_id`)
    // Syncopated 16-step electro gate: X . x X . x X . x . X x . X x .
    let gate_vels: [f32; 16] = [
        1.0, 0.0, 0.72, 0.92, 0.0, 0.68, 1.0, 0.0, 0.80, 0.0, 0.95, 0.62, 0.0, 0.86, 0.70, 0.0,
    ];
    nl.named(
        pat_pad_gate_groove,
        "Pad Gate Groove",
        NodeBody::Notes {
            length_steps: 16,
            events: gate_vels
                .iter()
                .enumerate()
                .filter(|(_, &v)| v > 0.0)
                .map(|(s, &v)| note_ev(s as u32, 1, v, 0.5))
                .collect(),
        },
    );

    // 4b. Master 4-bar A-minor electro harmony: Am (0) -> F (-2) -> G (-1) -> E (-3)
    let node_harmony = nl.named(
        ids.next(),
        "Circuit Harmony",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            period: 64,
            mode: ValueMode::Hold,
            points: value_points(&[(0, 0.0), (32, -2.0), (48, -1.0), (56, -3.0)]),
        },
    );

    // ─── 4c. TR-808 Kick (Lane 1, drives Sidechain Duck on Synths!) ───
    let node_808_kick_main = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(0, drum_midi::BD, 1.0),
                drum_ev(6, drum_midi::BD, 0.92),
                drum_ev(10, drum_midi::BD, 0.98),
            ],
        },
    );
    let node_808_kick_turn = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(0, drum_midi::BD, 1.0),
                drum_ev(6, drum_midi::BD, 0.92),
                drum_ev(10, drum_midi::BD, 0.96),
                drum_ev(14, drum_midi::BD, 0.86),
            ],
        },
    );
    let node_808_kick = nl.named(
        ids.next(),
        "808 Kick Groove",
        apply(
            TransformOp::Every { interval: 4 },
            node_808_kick_main,
            vec![node_808_kick_turn],
        ),
    );
    let node_808_kick_end_raw = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![drum_ev(0, drum_midi::BD, 0.96)],
        },
    );
    let node_808_kick_end = nl.named(
        ids.next(),
        "808 Kick Fin",
        apply(
            TransformOp::Velocity { scale: 0.96 },
            node_808_kick_end_raw,
            vec![],
        ),
    );

    // ─── 4d. TR-808 Perc (Lane 2 — strictly non-kick steps, with per-note Control locks!) ───
    let node_808_backbeat = nl.named(
        ids.next(),
        "808 Snare Clap",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_chord_ev(4, &[(drum_midi::SD, 0.94), (drum_midi::CP, 0.82)]),
                drum_chord_ev(12, &[(drum_midi::SD, 0.98), (drum_midi::CP, 0.88)]),
            ],
        },
    );
    let node_808_fill_hit = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![drum_ev(15, drum_midi::SD, 0.78)],
        },
    );
    let node_808_fill_ratchet = nl.inline(
        ids.next(),
        apply(TransformOp::Ratchet { count: 2 }, node_808_fill_hit, vec![]),
    );
    let node_808_backbeat_fill = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_808_backbeat,
            vec![node_808_fill_ratchet],
        ),
    );
    let node_808_snare_every = nl.named(
        ids.next(),
        "808 Snare Every4",
        apply(
            TransformOp::Every { interval: 4 },
            node_808_backbeat,
            vec![node_808_backbeat_fill],
        ),
    );

    let node_808_boot_hats = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: [
                (2, drum_midi::CH, 0.72),
                (3, drum_midi::CH, 0.56),
                (5, drum_midi::CH, 0.62),
                (7, drum_midi::OH, 0.76),
                (8, drum_midi::CH, 0.78),
                (9, drum_midi::CH, 0.58),
                (11, drum_midi::CH, 0.68),
                (13, drum_midi::CH, 0.60),
                (15, drum_midi::MA, 0.64),
            ]
            .into_iter()
            .map(|(s, midi, vel)| drum_ev(s, midi, vel))
            .collect(),
        },
    );

    // Swung 808 Congas + Clave + Rimshot (absolute MIDI drum hits, non-kick steps!)
    let node_808_conga_notes = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev_gate(2, drum_midi::LC, 0.80, 0.85),
                drum_ev_gate(5, drum_midi::MC, 0.80, 0.85),
                drum_ev_gate(7, drum_midi::RS, 0.80, 0.85),
                drum_ev_gate(8, drum_midi::HC, 0.98, 0.85),
                drum_ev_gate(11, drum_midi::LC, 0.80, 0.85),
                drum_ev_gate(13, drum_midi::CL, 0.80, 0.85),
                drum_ev_gate(15, drum_midi::MC, 0.80, 0.85),
            ],
        },
    );
    let node_808_conga_swung = nl.named(
        ids.next(),
        "808 Conga Swing",
        apply(
            TransformOp::Swing { amount: 0.14 },
            node_808_conga_notes,
            vec![],
        ),
    );

    // Syncopated 808 Cowbell via Euclidean(5, 16, 1) masked safely off kick steps!
    let node_808_cb_stream = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .map(|s| drum_ev(s, drum_midi::CB_OR_CR, 0.80))
                .collect(),
        },
    );
    let node_808_cb_euc = nl.inline(
        ids.next(),
        NodeBody::Euclidean {
            pulses: 5,
            steps: 16,
            rotation: 1,
        },
    );
    let node_808_cb_raw = nl.inline(
        ids.next(),
        apply(TransformOp::Mask, node_808_cb_stream, vec![node_808_cb_euc]),
    );
    let node_non_kick_mask = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str(".xxx xx.x xx.x xx.x"),
        },
    );
    let node_808_cb = nl.inline(
        ids.next(),
        apply(TransformOp::Mask, node_808_cb_raw, vec![node_non_kick_mask]),
    );

    // Per-note Control curves for TR-808 (`LC Pan`, `HC Pan`, `CP Cutoff`)
    let node_808_lc_pan = nl.named(
        ids.next(),
        "808 LC Pan Seed",
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            period: 16,
            seed: 808,
            min: ZoneParam::Pan.normalize(-0.72),
            max: ZoneParam::Pan.normalize(0.44),
        },
    );
    let node_808_hc_pan = nl.named(
        ids.next(),
        "808 HC Pan Wave",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, ZoneParam::Pan.normalize(0.68)),
                (8, ZoneParam::Pan.normalize(-0.44)),
                (15, ZoneParam::Pan.normalize(0.60)),
            ]),
        },
    );
    let node_808_cp_cutoff = nl.named(
        ids.next(),
        "808 CP Filter",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 32,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (
                    0,
                    ModuleParam::Cutoff
                        .normalize_with_frames(3200.0, 0)
                        .unwrap(),
                ),
                (
                    16,
                    ModuleParam::Cutoff
                        .normalize_with_frames(15_000.0, 0)
                        .unwrap(),
                ),
                (
                    31,
                    ModuleParam::Cutoff
                        .normalize_with_frames(4200.0, 0)
                        .unwrap(),
                ),
            ]),
        },
    );

    let wrap_808_controls = |nl: &mut NodeList, source: Id, name: &str, vel_scale: f32| -> Id {
        let base = if (vel_scale - 1.0).abs() > 1e-4 {
            nl.inline(
                ids.next(),
                apply(TransformOp::Velocity { scale: vel_scale }, source, vec![]),
            )
        } else {
            source
        };
        let c1 = nl.inline(
            ids.next(),
            apply(
                TransformOp::Control {
                    target: "LC Pan".into(),
                },
                base,
                vec![node_808_lc_pan],
            ),
        );
        let c2 = nl.inline(
            ids.next(),
            apply(
                TransformOp::Control {
                    target: "HC Pan".into(),
                },
                c1,
                vec![node_808_hc_pan],
            ),
        );
        nl.named(
            ids.next(),
            name,
            apply(
                TransformOp::Control {
                    target: "CP Cutoff".into(),
                },
                c2,
                vec![node_808_cp_cutoff],
            ),
        )
    };

    let node_808_boot_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_808_snare_every,
            vec![node_808_boot_hats],
        ),
    );
    let node_808_boot = wrap_808_controls(&mut nl, node_808_boot_raw, "808 Boot Break", 0.96);

    let node_808_perc_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_808_snare_every,
            vec![node_808_conga_swung],
        ),
    );
    let node_808_perc = wrap_808_controls(&mut nl, node_808_perc_raw, "808 Perc Groove", 0.96);

    let node_808_overload_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_808_snare_every,
            vec![node_808_conga_swung, node_808_cb],
        ),
    );
    let node_808_overload = wrap_808_controls(&mut nl, node_808_overload_raw, "808 Overload", 1.0);

    // Voltage Drop stripped 808 percussion (hypnotic congas + cowbell + claves + maracas)
    let node_808_drop_notes = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev_gate(0, drum_midi::LC, 0.80, 0.85),
                drum_ev_gate(2, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_ev_gate(3, drum_midi::CL, 0.80, 0.85),
                drum_ev_gate(5, drum_midi::MC, 0.80, 0.85),
                drum_ev_gate(6, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_ev_gate(8, drum_midi::HC, 0.98, 0.85),
                drum_ev_gate(9, drum_midi::MA, 0.80, 0.85),
                drum_ev_gate(10, drum_midi::LC, 0.80, 0.85),
                drum_ev_gate(12, drum_midi::CL, 0.80, 0.85),
                drum_ev_gate(13, drum_midi::CB_OR_CR, 0.80, 0.85),
                drum_ev_gate(14, drum_midi::MC, 0.80, 0.85),
            ],
        },
    );
    let node_808_drop_swung = nl.inline(
        ids.next(),
        apply(
            TransformOp::Swing { amount: 0.14 },
            node_808_drop_notes,
            vec![],
        ),
    );
    let node_808_drop = wrap_808_controls(&mut nl, node_808_drop_swung, "808 Voltage Drop", 1.0);

    // ─── 4e. TR-909 Crisp Top Kit (Lane 3 — with per-note `OH Pan` Control lock!) ───
    let node_909_hats_base = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .map(|s| match s {
                    2 => drum_ev(s, drum_midi::OH, 0.84),
                    10 => drum_ev(s, drum_midi::OH, 0.88),
                    14 => drum_ev(s, drum_midi::OH, 0.82),
                    _ => drum_ev(s, drum_midi::CH, 0.80),
                })
                .collect(),
        },
    );
    let node_909_hat_vel = nl.inline(
        ids.next(),
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Hold,
            points: value_points(&[
                (0, 0.78),
                (1, 0.44),
                (2, 0.86),
                (3, 0.52),
                (4, 0.72),
                (5, 0.42),
                (6, 0.82),
                (7, 0.48),
                (8, 0.76),
                (9, 0.44),
                (10, 0.90),
                (11, 0.54),
                (12, 0.74),
                (13, 0.46),
                (14, 0.84),
                (15, 0.56),
            ]),
        },
    );
    let node_909_hats_shaped = nl.inline(
        ids.next(),
        apply(
            TransformOp::Shape,
            node_909_hats_base,
            vec![node_909_hat_vel],
        ),
    );
    let node_909_hats_swung = nl.named(
        ids.next(),
        "909 Hats Groove",
        apply(
            TransformOp::Swing { amount: 0.14 },
            node_909_hats_shaped,
            vec![],
        ),
    );

    let node_909_snare = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(4, drum_midi::SD, 0.72),
                drum_ev(9, drum_midi::RS, 0.56),
                drum_ev(12, drum_midi::SD, 0.76),
            ],
        },
    );
    let node_909_fill = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                drum_ev(4, drum_midi::SD, 0.74),
                drum_chord_ev(12, &[(drum_midi::SD, 0.82), (drum_midi::CP, 0.70)]),
                drum_ev(13, drum_midi::HT, 0.72),
                drum_ev(14, drum_midi::MT, 0.78),
                drum_ev(15, drum_midi::LT, 0.82),
            ],
        },
    );
    let node_909_snare_every = nl.named(
        ids.next(),
        "909 Snare Every4",
        apply(
            TransformOp::Every { interval: 4 },
            node_909_snare,
            vec![node_909_fill],
        ),
    );

    let node_909_oh_pan = nl.named(
        ids.next(),
        "909 OH Pan",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 16,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, ZoneParam::Pan.normalize(-0.28)),
                (8, ZoneParam::Pan.normalize(0.44)),
                (15, ZoneParam::Pan.normalize(-0.20)),
            ]),
        },
    );

    let node_909_groove_stack = nl.named(
        ids.next(),
        "909 Circuit Groove",
        apply(
            TransformOp::Stack,
            node_909_hats_swung,
            vec![node_909_snare_every],
        ),
    );
    let node_909_groove_vel = nl.inline(
        ids.next(),
        apply(
            TransformOp::Velocity { scale: 0.94 },
            node_909_groove_stack,
            vec![],
        ),
    );
    let node_909_groove = nl.named(
        ids.next(),
        "909 Groove",
        apply(
            TransformOp::Control {
                target: "OH Pan".into(),
            },
            node_909_groove_vel,
            vec![node_909_oh_pan],
        ),
    );

    // 909 Ride Euclidean(7, 16, 0) for Overload climax!
    let node_909_ride_stream = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .map(|s| drum_ev(s, drum_midi::CY_OR_RD, 0.72))
                .collect(),
        },
    );
    let node_909_ride_euc = nl.inline(
        ids.next(),
        NodeBody::Euclidean {
            pulses: 7,
            steps: 16,
            rotation: 0,
        },
    );
    let node_909_ride = nl.inline(
        ids.next(),
        apply(
            TransformOp::Mask,
            node_909_ride_stream,
            vec![node_909_ride_euc],
        ),
    );
    let node_909_overload_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_909_hats_swung,
            vec![node_909_snare_every, node_909_ride],
        ),
    );
    let node_909_overload_vel = nl.inline(
        ids.next(),
        apply(
            TransformOp::Velocity { scale: 0.98 },
            node_909_overload_raw,
            vec![],
        ),
    );
    let node_909_overload = nl.named(
        ids.next(),
        "909 Overload",
        apply(
            TransformOp::Control {
                target: "OH Pan".into(),
            },
            node_909_overload_vel,
            vec![node_909_oh_pan],
        ),
    );

    // 909 Section Crash (shared by Drop Crash and Crash Fin!)
    let node_909_crash_hit = nl.named(
        ids.next(),
        "909 Crash",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![drum_ev(0, drum_midi::CB_OR_CR, 0.86)],
        },
    );
    let node_909_crash_stack = nl.inline(
        ids.next(),
        apply(
            TransformOp::Stack,
            node_909_crash_hit,
            vec![node_909_groove_stack],
        ),
    );
    let node_909_crash_vel = nl.inline(
        ids.next(),
        apply(
            TransformOp::Velocity { scale: 0.96 },
            node_909_crash_stack,
            vec![],
        ),
    );
    let node_909_drop_crash = nl.named(
        ids.next(),
        "909 Drop Crash",
        apply(
            TransformOp::Control {
                target: "OH Pan".into(),
            },
            node_909_crash_vel,
            vec![node_909_oh_pan],
        ),
    );
    let node_909_fin = nl.named(
        ids.next(),
        "909 Crash Fin",
        apply(
            TransformOp::Velocity { scale: 0.82 },
            node_909_crash_hit,
            vec![],
        ),
    );

    // 909 Voltage Drop soft ticking hats + Bar 40 Ratchet Snare Roll riser!
    let node_909_tick_raw = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: [
                (0, 0.56),
                (4, 0.48),
                (8, 0.56),
                (10, 0.62),
                (12, 0.48),
                (14, 0.52),
            ]
            .into_iter()
            .map(|(s, v)| {
                drum_ev(
                    s,
                    if s == 10 {
                        drum_midi::OH
                    } else {
                        drum_midi::CH
                    },
                    v,
                )
            })
            .collect(),
        },
    );
    let node_909_tick = nl.named(
        ids.next(),
        "909 Breakdown Tick",
        apply(
            TransformOp::Velocity { scale: 0.80 },
            node_909_tick_raw,
            vec![],
        ),
    );

    let node_909_riser_seed = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: [0u32, 2, 4, 6, 8, 9, 10, 11, 12, 13, 14, 15]
                .into_iter()
                .map(|s| {
                    let vel = 0.45 + (s as f32 / 15.0) * 0.52;
                    drum_ev(s, drum_midi::SD, vel)
                })
                .collect(),
        },
    );
    let node_909_riser_ratchet = nl.inline(
        ids.next(),
        apply(
            TransformOp::Ratchet { count: 2 },
            node_909_riser_seed,
            vec![],
        ),
    );
    let node_909_riser = nl.named(
        ids.next(),
        "909 Snare Roll",
        apply(
            TransformOp::Velocity { scale: 0.92 },
            node_909_riser_ratchet,
            vec![],
        ),
    );

    // ─── 4f. Fold Bass (Lane 4: West-Coast Electro Funk -> Follow + RangeFold!) ───
    let node_fold_cell = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 32,
            events: vec![
                // Bar 1: syncopated pocket around 808 kicks (0, 6, 10)
                note_ev(0, 1, 0.88, 1.5),
                note_ev(3, 1, 0.78, 1.4),
                note_ev(6, 3, 0.86, 1.2),
                note_ev(8, 1, 0.82, 1.4),
                note_ev(11, 0, 0.80, 1.2),
                note_ev(14, 5, 0.90, 1.5),
                // Bar 2: call-and-response bounce
                note_ev(16, 1, 0.88, 1.5),
                note_ev(19, 1, 0.76, 1.4),
                note_ev(22, 4, 0.86, 1.2),
                note_ev(24, 3, 0.84, 1.2),
                note_ev(26, 1, 0.90, 1.5),
                note_ev(28, 0, 0.78, 1.2),
                note_ev(30, 1, 0.86, 1.3),
            ],
        },
    );
    let node_fold_harm = nl.inline(
        ids.next(),
        apply(TransformOp::Follow, node_fold_cell, vec![node_harmony]),
    );
    let node_fold_groove = nl.named(
        ids.next(),
        "Fold Bass Groove",
        apply(
            TransformOp::RangeFold {
                low_midi: 33,
                high_midi: 45,
            },
            node_fold_harm,
            vec![],
        ),
    );
    let node_fold_main = nl.named(
        ids.next(),
        "Fold Bass",
        apply(
            TransformOp::Velocity { scale: 0.96 },
            node_fold_groove,
            vec![],
        ),
    );
    let node_fold_teaser_mask = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("x..x ..x. .... ...."),
        },
    );
    let node_fold_teaser_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Mask,
            node_fold_groove,
            vec![node_fold_teaser_mask],
        ),
    );
    let node_fold_teaser = nl.named(
        ids.next(),
        "Fold Bass Teaser",
        apply(
            TransformOp::Velocity { scale: 0.86 },
            node_fold_teaser_raw,
            vec![],
        ),
    );

    // ─── 4g. Acid 303 (Lane 5: Native Accents > 0.85 + Mono Legato Slides!) ───
    let node_303_main = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                note_ev(0, 1, 0.96, 0.65),
                note_ev(1, 1, 0.70, 0.55),
                note_ev(2, 8, 0.96, 1.35),
                note_ev(3, 7, 0.72, 0.65),
                note_ev(5, 5, 0.74, 0.60),
                note_ev(6, 3, 0.96, 1.35),
                note_ev(7, 4, 0.72, 0.65),
                note_ev(8, 1, 0.76, 0.60),
                note_ev(10, 0, 0.95, 0.65),
                note_ev(11, 1, 0.72, 1.30),
                note_ev(12, 3, 0.75, 0.65),
                note_ev(13, 5, 0.98, 0.60),
                note_ev(14, 7, 0.74, 1.35),
                note_ev(15, 5, 0.70, 0.55),
            ],
        },
    );
    let node_303_var = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                note_ev(0, 1, 0.96, 0.65),
                note_ev(2, 8, 0.96, 1.35),
                note_ev(3, 10, 0.76, 0.65),
                note_ev(5, 8, 0.74, 0.60),
                note_ev(6, 6, 0.96, 1.35),
                note_ev(7, 5, 0.74, 0.65),
                note_ev(8, 4, 0.76, 0.60),
                note_ev(10, 5, 0.96, 1.30),
                note_ev(11, 7, 0.74, 0.65),
                note_ev(12, 8, 0.98, 1.35),
                note_ev(13, 7, 0.74, 0.60),
                note_ev(14, 5, 0.95, 0.65),
                note_ev(15, 3, 0.70, 0.55),
            ],
        },
    );
    let node_303_line = nl.named(
        ids.next(),
        "Acid 303 Line",
        apply(
            TransformOp::Every { interval: 4 },
            node_303_main,
            vec![node_303_var],
        ),
    );
    let node_303_peak_cell = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![
                note_ev(0, 1, 0.98, 0.65),
                note_ev(1, 8, 0.72, 0.55),
                note_ev(2, 10, 0.98, 1.35),
                note_ev(3, 8, 0.74, 0.65),
                note_ev(5, 5, 0.76, 0.60),
                note_ev(6, 7, 0.96, 1.35),
                note_ev(7, 8, 0.74, 0.65),
                note_ev(8, 3, 0.76, 0.60),
                note_ev(10, 5, 0.96, 1.35),
                note_ev(11, 7, 0.74, 0.65),
                note_ev(12, 8, 0.76, 0.60),
                note_ev(13, 12, 0.98, 1.35),
                note_ev(14, 10, 0.74, 0.65),
                note_ev(15, 8, 0.70, 0.55),
            ],
        },
    );
    let node_303_peak = nl.named(
        ids.next(),
        "Acid 303 Overload",
        apply(
            TransformOp::Every { interval: 2 },
            node_303_line,
            vec![node_303_peak_cell],
        ),
    );
    let node_303_fin = nl.named(
        ids.next(),
        "Acid 303 Fin",
        NodeBody::Notes {
            length_steps: 16,
            events: vec![note_ev(0, 1, 0.98, 2.5)],
        },
    );

    // ─── 4h. Electro Stab (Lane 6: Sampler brass-pad.wav -> Follow + Mask!) ───
    let node_stab_chord = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: (0..16u32)
                .map(|s| chord_ev(s, &[8, 10, 12, 14], 0.86, 1.8))
                .collect(),
        },
    );
    let node_stab_harm = nl.named(
        ids.next(),
        "Stab Progression",
        apply(TransformOp::Follow, node_stab_chord, vec![node_harmony]),
    );
    let node_stab_rhy_sparse = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("x... .... ...x ...."),
        },
    );
    let node_stab_sparse_raw = nl.inline(
        ids.next(),
        apply(
            TransformOp::Mask,
            node_stab_harm,
            vec![node_stab_rhy_sparse],
        ),
    );
    let node_stab_dub = nl.named(
        ids.next(),
        "Electro Stab Dub",
        apply(
            TransformOp::Velocity { scale: 0.84 },
            node_stab_sparse_raw,
            vec![],
        ),
    );
    let node_stab_rhy_drive = nl.inline(
        ids.next(),
        NodeBody::Rhythm {
            steps: rhythm_from_str("x... ..x. ...x ..x."),
        },
    );
    let node_stab_drive_raw = nl.inline(
        ids.next(),
        apply(TransformOp::Mask, node_stab_harm, vec![node_stab_rhy_drive]),
    );
    let node_stab_drive = nl.named(
        ids.next(),
        "Electro Stab Drive",
        apply(
            TransformOp::Velocity { scale: 0.90 },
            node_stab_drive_raw,
            vec![],
        ),
    );
    let node_stab_fin_raw = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![chord_ev(0, &[8, 10, 12, 14], 0.88, 3.0)],
        },
    );
    let node_stab_fin = nl.named(
        ids.next(),
        "Electro Stab Fin",
        apply(
            TransformOp::Velocity { scale: 0.86 },
            node_stab_fin_raw,
            vec![],
        ),
    );

    // ─── 4i. Gate Pad (Lane 7: Lush sustained Am9 progression gated by FilterEnv!) ───
    let node_pad_cell = nl.inline(
        ids.next(),
        NodeBody::Notes {
            length_steps: 16,
            events: vec![chord_ev(0, &[8, 10, 12, 14, 16], 0.80, 15.6)],
        },
    );
    let node_pad_chords = nl.named(
        ids.next(),
        "Gate Pad Chords",
        apply(TransformOp::Follow, node_pad_cell, vec![node_harmony]),
    );

    // ─── 5. Automation & Macro Curves (48 bars = 768 steps, Ramp interpolation!) ───
    let node_m1_curve = nl.named(
        ids.next(),
        "M1 Acid Squelch Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.16),
                (192, 0.16),
                (254, 0.46),
                (256, 0.42),
                (368, 0.68),
                (384, 0.76),
                (496, 0.90),
                (512, 0.14),
                (576, 0.20),
                (638, 0.84),
                (640, 0.88),
                (704, 0.72),
                (736, 0.50),
                (767, 0.25),
            ]),
        },
    );
    let node_m2_curve = nl.named(
        ids.next(),
        "M2 Fold Grit Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.22),
                (128, 0.42),
                (256, 0.54),
                (384, 0.74),
                (510, 0.82),
                (512, 0.30),
                (640, 0.78),
                (720, 0.48),
                (767, 0.32),
            ]),
        },
    );
    let node_m3_curve = nl.named(
        ids.next(),
        "M3 Dub Throw Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.14),
                (112, 0.14),
                (120, 0.86),
                (128, 0.12),
                (240, 0.12),
                (248, 0.88),
                (256, 0.14),
                (368, 0.16),
                (376, 0.90),
                (384, 0.18),
                (496, 0.22),
                (504, 0.96),
                (514, 0.34),
                (620, 0.26),
                (630, 0.88),
                (640, 0.18),
                (716, 0.20),
                (724, 0.82),
                (734, 0.12),
                (740, 0.0),
                (767, 0.0),
            ]),
        },
    );
    let node_m4_curve = nl.named(
        ids.next(),
        "M4 808 Pitch Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.50),
                (384, 0.50),
                (448, 0.68),
                (512, 0.26),
                (576, 0.78),
                (640, 0.52),
                (767, 0.50),
            ]),
        },
    );
    let node_m6_curve = nl.named(
        ids.next(),
        "M6 Pad Gate Curve",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.38),
                (256, 0.36),
                (384, 0.54),
                (512, 0.30),
                (592, 0.88),
                (640, 0.66),
                (736, 0.28),
                (767, 0.20),
            ]),
        },
    );
    let node_303_pp_send = nl.named(
        ids.next(),
        "303 PingPong Throws",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 768,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (0, 0.14),
                (312, 0.16),
                (318, 0.68),
                (324, 0.16),
                (440, 0.18),
                (446, 0.74),
                (452, 0.20),
                (500, 0.22),
                (506, 0.82),
                (516, 0.38),
                (632, 0.64),
                (640, 0.18),
                (720, 0.72),
                (734, 0.10),
                (740, 0.0),
                (767, 0.0),
            ]),
        },
    );
    let node_909_oh_cutoff = nl.named(
        ids.next(),
        "909 OH Filter Sweep",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            period: 64,
            mode: ValueMode::Ramp,
            points: value_points(&[
                (
                    0,
                    ModuleParam::Cutoff
                        .normalize_with_frames(6500.0, 0)
                        .unwrap(),
                ),
                (
                    32,
                    ModuleParam::Cutoff
                        .normalize_with_frames(18_500.0, 0)
                        .unwrap(),
                ),
                (
                    63,
                    ModuleParam::Cutoff
                        .normalize_with_frames(7200.0, 0)
                        .unwrap(),
                ),
            ]),
        },
    );

    // ─── 6. 48-Bar Arrangement (6 Sections × 8 Bars, 7 Lanes Owning Instruments) ───
    let place = |node: Id, start_bar: u32, bars: u32| {
        Placement::new(ids.next(), node, (start_bar * 16) as i32, bars * 16)
    };
    let lane_808_kick = ids.next();

    let lanes = vec![
        Lane {
            id: lane_808_kick,
            name: "808 Kick".into(),
            instrument: inst_808_kick,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_808_kick),
                Launchable::new(node_808_kick_end),
            ],
            placements: vec![
                place(node_808_kick, 0, 32),     // Boot, Circuit, Acid Line, Overload
                place(node_808_kick, 40, 6),     // Surge & Out bars 41..46
                place(node_808_kick_end, 46, 1), // Bar 47 beat 1 crisp final hit!
            ],
        },
        Lane {
            id: ids.next(),
            name: "808 Perc".into(),
            instrument: inst_808,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_808_boot),
                Launchable::new(node_808_perc),
                Launchable::new(node_808_overload),
                Launchable::new(node_808_drop),
            ],
            placements: vec![
                place(node_808_boot, 0, 4),      // Bars 1..4: tight 808 electro break
                place(node_808_perc, 4, 20),     // Bars 5..24: congas + snare/clap lock in
                place(node_808_overload, 24, 8), // Bars 25..32: full 808 + cowbell climax
                place(node_808_drop, 32, 8),     // Bars 33..40: hypnotic tuned congas/cowbell
                place(node_808_overload, 40, 6), // Bars 41..46: final surge
            ],
        },
        Lane {
            id: ids.next(),
            name: "909 Kit".into(),
            instrument: inst_909,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_909_groove),
                Launchable::new(node_909_drop_crash),
                Launchable::new(node_909_overload),
                Launchable::new(node_909_tick),
                Launchable::new(node_909_riser),
                Launchable::new(node_909_fin),
            ],
            placements: vec![
                place(node_909_drop_crash, 8, 1), // Bar 9: Circuit drop crash + groove!
                place(node_909_groove, 9, 7),     // Bars 10..16: crisp 909 hats/snare
                place(node_909_drop_crash, 16, 1), // Bar 17: Acid Line entry crash
                place(node_909_groove, 17, 7),    // Bars 18..24
                place(node_909_drop_crash, 24, 1), // Bar 25: Overload drop crash
                place(node_909_groove, 25, 3),    // Bars 26..28
                place(node_909_overload, 28, 4),  // Bars 29..32: 909 Ride driving climax!
                place(node_909_tick, 32, 7),      // Bars 33..39: minimal breakdown pulse
                place(node_909_riser, 39, 1),     // Bar 40: snare roll riser!
                place(node_909_drop_crash, 40, 1), // Bar 41: Surge drop crash
                place(node_909_overload, 41, 3),  // Bars 42..44: peak ride surge
                place(node_909_groove, 44, 2),    // Bars 45..46: tight breakdown lead-out
                place(node_909_fin, 46, 1),       // Bar 47 beat 1: crisp crash tail
            ],
        },
        Lane {
            id: ids.next(),
            name: "Fold Bass".into(),
            instrument: inst_fold,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_fold_teaser),
                Launchable::new(node_fold_main),
            ],
            placements: vec![
                place(node_fold_teaser, 4, 4), // Bars 5..8: bass teaser
                place(node_fold_main, 8, 24),  // Bars 9..32: full West-Coast funk
                place(node_fold_main, 40, 4),  // Bars 41..44: final bass surge
            ],
        },
        Lane {
            id: ids.next(),
            name: "Acid 303".into(),
            instrument: inst_303,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_303_line),
                Launchable::new(node_303_peak),
                Launchable::new(node_303_fin),
            ],
            placements: vec![
                place(node_303_line, 12, 12), // Bars 13..16 teaser -> Bars 17..24 Acid Line!
                place(node_303_peak, 24, 8),  // Bars 25..32: Overload screaming acid!
                place(node_303_line, 36, 4),  // Bars 37..40: Voltage Drop rising tension
                place(node_303_peak, 40, 6),  // Bars 41..46: Surge climax
                place(node_303_fin, 46, 1),   // Bar 47 beat 1: final resolving acid hit
            ],
        },
        Lane {
            id: ids.next(),
            name: "Electro Stab".into(),
            instrument: inst_stab,
            voice: VoiceSlots::default(),
            launch: vec![
                Launchable::new(node_stab_dub),
                Launchable::new(node_stab_drive),
                Launchable::new(node_stab_fin),
            ],
            placements: vec![
                place(node_stab_dub, 0, 8),    // Bars 1..8: Boot dub stabs
                place(node_stab_drive, 8, 8),  // Bars 9..16: Circuit call-and-response
                place(node_stab_dub, 16, 8),   // Bars 17..24: space for Acid 303
                place(node_stab_drive, 24, 8), // Bars 25..32: Overload full drive
                place(node_stab_dub, 32, 8),   // Bars 33..40: Voltage Drop dub echoes
                place(node_stab_drive, 40, 4), // Bars 41..44: Surge
                place(node_stab_dub, 44, 2),   // Bars 45..46: dub breakdown
                place(node_stab_fin, 46, 1),   // Bar 47 beat 1: final chord stab
            ],
        },
        Lane {
            id: ids.next(),
            name: "Gate Pad".into(),
            instrument: inst_pad,
            voice: VoiceSlots {
                transpose: None,
                dynamics: Some(0.84),
                feel: None,
            },
            launch: vec![Launchable::new(node_pad_chords)],
            placements: vec![
                place(node_pad_chords, 16, 28), // Bars 17..44: Acid Line -> Overload -> Voltage Drop -> Surge!
            ],
        },
    ];

    // Each section with the step it is placed at.
    let placed: Vec<(Section, u32)> = vec![
        (Section::new(ids.next(), "Boot", 8 * 16), 0),
        (Section::new(ids.next(), "Circuit", 8 * 16), 8 * 16),
        (Section::new(ids.next(), "Acid Line", 8 * 16), 16 * 16),
        (Section::new(ids.next(), "Overload", 8 * 16), 24 * 16),
        (Section::new(ids.next(), "Voltage Drop", 8 * 16), 32 * 16),
        (Section::new(ids.next(), "Surge & Out", 8 * 16), 40 * 16),
    ];
    let instances: Vec<SectionInstance> = placed
        .iter()
        .enumerate()
        .map(|(index, (section, start_step))| {
            SectionInstance::new(index as u64 + 1, section.id, *start_step)
        })
        .collect();
    let sections: Vec<Section> = placed.into_iter().map(|(section, _)| section).collect();

    // ─── 8. Sidechain Ducking (808 Kick Lane -> Synths Group) ───
    let ducks = vec![Duck {
        id: ids.next(),
        name: "808 -> Synths".into(),
        source_lane: lane_808_kick,
        target: ChannelRef::Channel(ch_synths_grp),
        depth: 0.42,
        recovery_ms: 118.0,
    }];

    // ─── 9. All 8 Assignable Project Macros (M1..M8) ───
    let macros = vec![
        MacroControl {
            index: 0,
            name: "Acid Squelch".into(),
            value: 0.50,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_303,
                        zone: 1,
                        module: ACID_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(190.0, 0).unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(1900.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_303,
                        zone: 1,
                        module: ACID_FILTER_MOD,
                        param: ModuleParam::Resonance,
                    },
                    ModuleParam::Resonance
                        .normalize_with_frames(0.56, 0)
                        .unwrap(),
                    ModuleParam::Resonance
                        .normalize_with_frames(0.79, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_303_drive,
                        param: EffectParam::Drive,
                    },
                    EffectParam::Drive.normalize(0.18),
                    EffectParam::Drive.normalize(0.54),
                ),
                MacroBinding::new(
                    ParamAddress::Cable {
                        instrument: inst_303,
                        zone: 1,
                        cable: ACID_ENV_MOD_CABLE,
                    },
                    normalize_cable_amount(ModuleKindTag::Filter, InPort::Cv, 1.9),
                    normalize_cable_amount(ModuleKindTag::Filter, InPort::Cv, 3.1),
                ),
            ],
        },
        MacroControl {
            index: 1,
            name: "Fold Grit".into(),
            value: 0.45,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_fold_drive,
                        param: EffectParam::Drive,
                    },
                    EffectParam::Drive.normalize(0.18),
                    EffectParam::Drive.normalize(0.58),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_fold_drive,
                        param: EffectParam::Tone,
                    },
                    EffectParam::Tone.normalize(1500.0),
                    EffectParam::Tone.normalize(4400.0),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_fold,
                        zone: 1,
                        module: FOLD_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff.normalize_with_frames(420.0, 0).unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(1450.0, 0)
                        .unwrap(),
                ),
            ],
        },
        MacroControl {
            index: 2,
            name: "Dub Throw".into(),
            value: 0.14,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_stab),
                        target: ch_pp_ret,
                    },
                    0.16,
                    0.78,
                ),
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_808),
                        target: ch_dub_ret,
                    },
                    0.04,
                    0.56,
                ),
                MacroBinding::new(
                    ParamAddress::Send {
                        channel: ChannelRef::Channel(ch_909),
                        target: ch_dub_ret,
                    },
                    0.02,
                    0.42,
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_dub_delay,
                        param: EffectParam::Feedback,
                    },
                    EffectParam::Feedback.normalize(0.32),
                    EffectParam::Feedback.normalize(0.60),
                ),
            ],
        },
        MacroControl {
            index: 3,
            name: "808 Pitch".into(),
            value: 0.50,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_808,
                        zone: ZONE_808_CB, // CB Cowbell
                        module: KIT_SAMPLER_MOD,
                        param: ModuleParam::CoarseTune,
                    },
                    ModuleParam::CoarseTune
                        .normalize_with_frames(-4.0, 0)
                        .unwrap(),
                    ModuleParam::CoarseTune
                        .normalize_with_frames(4.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_808,
                        zone: ZONE_808_CB, // CB Cowbell
                        module: KIT_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff
                        .normalize_with_frames(2600.0, 0)
                        .unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(16_000.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_808,
                        zone: ZONE_808_MC, // MC Mid Conga
                        module: KIT_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff
                        .normalize_with_frames(1400.0, 0)
                        .unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(14_000.0, 0)
                        .unwrap(),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_808,
                        zone: ZONE_808_LC, // LC Low Conga
                        module: KIT_SAMPLER_MOD,
                        param: ModuleParam::Fine,
                    },
                    ModuleParam::Fine.normalize_with_frames(-40.0, 0).unwrap(),
                    ModuleParam::Fine.normalize_with_frames(40.0, 0).unwrap(),
                ),
            ],
        },
        MacroControl {
            index: 4,
            name: "909 Air".into(),
            value: 0.86, // Live-playable sweet spot (~14 kHz crisp 909 sheen)
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Rack {
                        instrument: inst_909,
                        param: RackParam::Cutoff,
                    },
                    RackParam::Cutoff.normalize(1500.0),
                    RackParam::Cutoff.normalize(20_000.0),
                ),
                MacroBinding::new(
                    ParamAddress::Rack {
                        instrument: inst_909,
                        param: RackParam::Resonance,
                    },
                    RackParam::Resonance.normalize(0.0),
                    RackParam::Resonance.normalize(0.28),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_909_eq,
                        param: EffectParam::High,
                    },
                    EffectParam::High.normalize(-3.0),
                    EffectParam::High.normalize(3.2),
                ),
                MacroBinding::new(
                    ParamAddress::Module {
                        instrument: inst_909,
                        zone: ZONE_909_CH, // CH Closed Hat
                        module: KIT_FILTER_MOD,
                        param: ModuleParam::Cutoff,
                    },
                    ModuleParam::Cutoff
                        .normalize_with_frames(3200.0, 0)
                        .unwrap(),
                    ModuleParam::Cutoff
                        .normalize_with_frames(20_000.0, 0)
                        .unwrap(),
                ),
            ],
        },
        MacroControl {
            index: 5,
            name: "Pad Gate".into(),
            value: 0.50,
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_pad_filter,
                        param: EffectParam::Cutoff,
                    },
                    EffectParam::Cutoff.normalize(280.0),
                    EffectParam::Cutoff.normalize(2400.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_pad_filter,
                        param: EffectParam::EnvAmount,
                    },
                    EffectParam::EnvAmount.normalize(0.9),
                    EffectParam::EnvAmount.normalize(3.3),
                ),
                // Inverted resonance binding (min > max): tightens smoothly as gate blooms open!
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_pad_filter,
                        param: EffectParam::Resonance,
                    },
                    EffectParam::Resonance.normalize(0.60),
                    EffectParam::Resonance.normalize(0.20),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_pad_filter,
                        param: EffectParam::EnvDecay,
                    },
                    EffectParam::EnvDecay.normalize(95.0),
                    EffectParam::EnvDecay.normalize(310.0),
                ),
            ],
        },
        MacroControl {
            index: 6,
            name: "Wide Field".into(),
            value: 0.68, // Live-playable stereo field sweet spot
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_stab_chorus,
                        param: EffectParam::Width,
                    },
                    EffectParam::Width.normalize(0.24),
                    EffectParam::Width.normalize(1.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_pad_chorus,
                        param: EffectParam::Mix,
                    },
                    EffectParam::Mix.normalize(0.16),
                    EffectParam::Mix.normalize(0.66),
                ),
                MacroBinding::new(
                    ParamAddress::Channel {
                        channel: ChannelRef::Channel(ch_stab),
                        param: ChannelParam::Pan,
                    },
                    0.50, // Center
                    0.66, // R32 equal-power pan
                ),
                MacroBinding::new(
                    ParamAddress::Channel {
                        channel: ChannelRef::Channel(ch_pad),
                        param: ChannelParam::Pan,
                    },
                    0.50, // Center
                    0.38, // L24 counter-balanced equal-power pan
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_room_verb,
                        param: EffectParam::Width,
                    },
                    EffectParam::Width.normalize(0.42),
                    EffectParam::Width.normalize(1.0),
                ),
            ],
        },
        MacroControl {
            index: 7,
            name: "Bus Glue".into(),
            value: 0.56, // Live-playable rhythm bus glue sweet spot
            bindings: vec![
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_perc_comp,
                        param: EffectParam::Mix,
                    },
                    EffectParam::Mix.normalize(0.32),
                    EffectParam::Mix.normalize(1.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_perc_tape,
                        param: EffectParam::Drive,
                    },
                    EffectParam::Drive.normalize(0.08),
                    EffectParam::Drive.normalize(0.44),
                ),
                // Inverted threshold (more glue as knob increases) paired with makeup gain!
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_rhythm_comp,
                        param: EffectParam::Threshold,
                    },
                    EffectParam::Threshold.normalize(-8.0),
                    EffectParam::Threshold.normalize(-15.0),
                ),
                MacroBinding::new(
                    ParamAddress::Effect {
                        device: fx_rhythm_comp,
                        param: EffectParam::Makeup,
                    },
                    EffectParam::Makeup.normalize(0.0),
                    EffectParam::Makeup.normalize(1.4),
                ),
            ],
        },
    ];

    // ─── 10. Song Modulations (Unified ParamAddress: Macros + Direct Send & Per-Zone Curves) ───
    let modulations = vec![
        Modulation {
            id: ids.next(),
            name: "M1 Acid Squelch".into(),
            target: ParamAddress::Macro { index: 0 },
            node: node_m1_curve,
        },
        Modulation {
            id: ids.next(),
            name: "M2 Fold Grit".into(),
            target: ParamAddress::Macro { index: 1 },
            node: node_m2_curve,
        },
        Modulation {
            id: ids.next(),
            name: "M3 Dub Throw".into(),
            target: ParamAddress::Macro { index: 2 },
            node: node_m3_curve,
        },
        Modulation {
            id: ids.next(),
            name: "M4 808 Pitch".into(),
            target: ParamAddress::Macro { index: 3 },
            node: node_m4_curve,
        },
        Modulation {
            id: ids.next(),
            name: "M6 Pad Gate".into(),
            target: ParamAddress::Macro { index: 5 },
            node: node_m6_curve,
        },
        Modulation {
            id: ids.next(),
            name: "303 PingPong Dub".into(),
            target: ParamAddress::Send {
                channel: ChannelRef::Channel(ch_303),
                target: ch_pp_ret,
            },
            node: node_303_pp_send,
        },
        Modulation {
            id: ids.next(),
            name: "909 OH Filter".into(),
            target: ParamAddress::Module {
                instrument: inst_909,
                zone: ZONE_909_OH,
                module: KIT_FILTER_MOD,
                param: ModuleParam::Cutoff,
            },
            node: node_909_oh_cutoff,
        },
    ];

    let project = Project {
        version: VERSION,
        title: "Iron Circuit".into(),
        bpm: 132.0,
        time_signature: cadence_core::music::TimeSignature::default(),
        root_midi: ROOT_MIDI,
        scale: SCALE_A_MINOR.to_vec(),
        bars: 48,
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
        end: EndRule::Stop,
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
    let project = build_iron_circuit()?;

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/iron-circuit");
    std::fs::create_dir_all(&out_dir)?;
    let out_path = out_dir.join("project.json");
    let mut json = Vec::new();
    write_document_json(&mut json, &project, &LiveFlags::default())?;
    std::fs::write(&out_path, &json)?;

    // Verify compilation and all 100% MIT repo-relative sample assets resolve cleanly.
    let grooves =
        cadence_core::filter_patterns::FilterGrooveCatalog::load_from_roots(&[PathBuf::from(
            env!("CARGO_MANIFEST_DIR"),
        )
        .join("presets")])
        .compiled_bank();
    let compiled = project.compile_with_grooves(&LiveFlags::default(), &[], grooves)?;
    let mut library = SampleLibrary::from_roots(&[], Some(&out_path));
    let samples = load_project_samples(&compiled, &mut library);
    samples.ensure_ready()?;

    let total_fx: usize = project.mixer.master.inserts.len()
        + project
            .mixer
            .channels
            .iter()
            .map(|c| c.inserts.len())
            .sum::<usize>();
    let named_nodes = project.nodes.iter().filter(|n| n.is_named()).count();
    println!(
        "Built {} ({} bytes · {} bars @ {:.0} BPM · {} channels · {} FX · {} instruments · {} nodes ({} named) · {} lanes · {} macros · {} samples) -> {}",
        project.title,
        json.len(),
        project.bars,
        project.bpm,
        project.mixer.channels.len(),
        total_fx,
        project.instruments.len(),
        project.nodes.len(),
        named_nodes,
        project.lanes.len(),
        project.macros.len(),
        samples.bank.len(),
        out_path.display()
    );

    if std::env::args().any(|a| a == "--analyze") {
        let sr = 48_000_u32;
        let total_steps = project.bars as u64 * 16;
        let (rep, pcm) = render_schedule_pcm(&[(0, &compiled)], 0, total_steps, samples.bank, sr)?;
        let peak_db = lin_to_db_f64(rep.output.peak[0].max(rep.output.peak[1]));
        let rms_l = lin_to_db_f64(rep.output.rms[0]);
        let rms_r = lin_to_db_f64(rep.output.rms[1]);
        let tail_db = lin_to_db_f64(rep.tail.peak[0].max(rep.tail.peak[1]));
        let dc_max = rep.output.dc[0].abs().max(rep.output.dc[1].abs());
        println!(
            "48 kHz Full Render: peak={peak_db:+.2} dBFS  RMS L/R={rms_l:+.2}/{rms_r:+.2} dBFS  clips={}  DC={dc_max:.6}  tail={tail_db:+.2} dBFS",
            rep.output.full_scale_samples
        );
        let frames_per_step = (f64::from(sr) * 60.0 / project.bpm) / 4.0;
        for (instance, sec) in project.form() {
            let f0 = ((instance.start_step as f64) * frames_per_step).round() as usize;
            let f1 = (((instance.start_step + sec.length_steps) as f64) * frames_per_step).round()
                as usize;
            let slice = &pcm[f0.min(pcm.len())..f1.min(pcm.len())];
            let mut pk = 0.0_f64;
            let mut sq = 0.0_f64;
            for &[li, ri] in slice {
                let l = f64::from(li) / 32768.0;
                let r = f64::from(ri) / 32768.0;
                pk = pk.max(l.abs()).max(r.abs());
                sq += 0.5 * (l * l + r * r);
            }
            let rms = (sq / slice.len().max(1) as f64).sqrt();
            println!(
                "  Section {:14} (bars {:2}..={:2}): peak={:+6.2} dBFS  RMS={:+6.2} dBFS",
                sec.name,
                instance.start_step / 16 + 1,
                (instance.start_step + sec.length_steps) / 16,
                lin_to_db_f64(pk),
                lin_to_db_f64(rms),
            );
        }
    }
    Ok(())
}
