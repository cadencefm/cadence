//! Core Modular Rack domain types, shared enums, zone/module/cable containers,
//! sample-bank key derivation, and unified parameter access.

use crate::control::InstrumentParam;
use crate::rack::modules::{
    cable_amount_range, format_cable_amount, nudge_cable_amount, parse_cable_amount, ModuleKind,
    ModuleKindTag, SamplerModule,
};
use crate::rack::params::ModuleParam;
use crate::rack::RackParam;
use crate::rack::ZoneParam;
use crate::sample::parse_filename_midi;
use crate::sample::SampleData;
use crate::sample::SampleMetadata;
use crate::units::ParamDescriptor;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;

pub const MAX_ZONES: usize = 32;
pub const MAX_CHOKE_GROUPS: u8 = 8;
pub const MAX_MODULES_PER_ZONE: usize = 24;
pub const MAX_RESONATORS_PER_ZONE: usize = 4;
pub const MAX_CABLES_PER_ZONE: usize = 64;
pub const MAX_PANEL_PINS: usize = 16;

/// Standard MIDI note map shared across factory Kit presets and song importers.
pub mod drum_midi {
    pub const BD: u8 = 36; // C2  - Bass Drum / Kick
    pub const SD: u8 = 37; // C#2 - Snare Drum
    pub const LT: u8 = 38; // D2  - Low Tom
    pub const MT: u8 = 39; // D#2 - Mid Tom
    pub const HT: u8 = 40; // E2  - High Tom
    pub const RS: u8 = 41; // F2  - Rimshot / Clave
    pub const CH: u8 = 42; // F#2 - Closed Hi-Hat (choke group 1)
    pub const CP: u8 = 43; // G2  - Handclap
    pub const CB_OR_CR: u8 = 44; // G#2 - 808 Cowbell / 909 & EDM Crash
    pub const CY_OR_RD: u8 = 45; // A2  - 808 Cymbal / 909 & EDM Ride
    pub const OH: u8 = 46; // A#2 - Open Hi-Hat (choke group 1)
    pub const LC: u8 = 47; // B2  - 808 Low Conga
    pub const MC: u8 = 48; // C3  - 808 Mid Conga
    pub const HC: u8 = 49; // C#3 - 808 High Conga
    pub const CL: u8 = 50; // D3  - 808 Claves
    pub const MA: u8 = 51; // D#3 - 808 Maracas

    /// Map standard drum voice names (`BD`, `SD`, `CH`, `OH`, `Kick`, `Snare`, etc.)
    /// to canonical MIDI note and default choke group, falling back to the next free
    /// note in `36..=127` when a voice name is unrecognized or already taken.
    pub fn infer_mapping(channel_name: &str, used_notes: &[u8]) -> (u8, Option<u8>) {
        let lower = channel_name.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let has = |tok: &str| tokens.contains(&tok);

        let mapped = if has("bd") || has("kick") || has("bassdrum") {
            Some((BD, None))
        } else if has("sd") || has("snare") {
            Some((SD, None))
        } else if has("rs") || has("rim") || has("rimshot") {
            Some((RS, None))
        } else if has("cp") || has("clap") || has("handclap") {
            Some((CP, None))
        } else if has("lt") || (has("low") && has("tom")) {
            Some((LT, None))
        } else if has("mt") || (has("mid") && has("tom")) {
            Some((MT, None))
        } else if has("ht") || ((has("hi") || has("high")) && has("tom")) {
            Some((HT, None))
        } else if has("ch") || (has("closed") && has("hat")) {
            Some((CH, Some(1)))
        } else if has("oh") || (has("open") && has("hat")) {
            Some((OH, Some(1)))
        } else if has("cb") || has("cowbell") || has("cr") || has("crash") {
            Some((CB_OR_CR, None))
        } else if has("cy") || has("cymbal") || has("rd") || has("ride") {
            Some((CY_OR_RD, None))
        } else if has("lc") || (has("low") && has("conga")) {
            Some((LC, None))
        } else if has("mc") || (has("mid") && has("conga")) {
            Some((MC, None))
        } else if has("hc") || ((has("hi") || has("high")) && has("conga")) {
            Some((HC, None))
        } else if has("cl") || has("clave") || has("claves") {
            Some((CL, None))
        } else if has("ma") || has("maraca") || has("maracas") {
            Some((MA, None))
        } else {
            None
        };

        if let Some((midi, choke)) = mapped {
            if !used_notes.contains(&midi) {
                return (midi, choke);
            }
        }
        for candidate in 36u8..=127 {
            if !used_notes.contains(&candidate) {
                return (candidate, None);
            }
        }
        (60, None)
    }
}

/// Collision-free `SampleBank` lookup key for a Voice Rack zone's `Sampler` module.
///
/// Preserves the full 64-bit rack ID alongside 16-bit `zone_id` and `module_id`
/// with zero bit truncation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleSampleKey {
    pub rack_id: u64,
    pub zone_id: u16,
    pub module_id: u16,
}

#[inline]
pub const fn module_sample_key(rack_id: u64, zone_id: u16, module_id: u16) -> ModuleSampleKey {
    ModuleSampleKey {
        rack_id,
        zone_id,
        module_id,
    }
}

crate::describe_choice! {
    cadence_dsp::osc::Waveform {
        Sine => ("sine", "Sine", ["0", "sin"]),
        Triangle => ("triangle", "Triangle", ["1", "tri"]),
        Saw => ("saw", "Saw", ["2", "sawtooth"]),
        Pulse => ("pulse", "Pulse", ["3", "square", "sqr"]),
    }
}

crate::describe_choice! {
    cadence_dsp::filter::FilterMode {
        LowPass => ("low_pass", "Low-pass", ["0", "lp", "lp12", "lp_12", "lowpass", "low_pass_12", "lowpass12"]),
        BandPass => ("band_pass", "Band-pass", ["1", "bp", "bandpass"]),
        HighPass => ("high_pass", "High-pass", ["2", "hp", "highpass"]),
        AcidLowPass => ("acid_low_pass", "Acid LP", ["3", "acid", "303", "acid_lp", "acidlp"]),
        LowPass6 => ("low_pass_6", "LP 6dB", ["4", "lp6", "lp_6", "lp6db", "lp_6db", "lowpass6", "low_pass6", "1pole", "one_pole", "6db"]),
    }
}

crate::describe_choice! {
    cadence_dsp::resonator::ResonatorMode {
        String => ("string", "String", ["0", "str", "pluck", "wire"]),
        Bar => ("bar", "Bar", ["1", "marimba", "beam", "chime", "vibe"]),
        Membrane => ("membrane", "Membrane", ["2", "mem", "drum", "head", "skin"]),
        Plate => ("plate", "Plate", ["3", "plt", "cymbal", "gong", "bell", "metal"]),
    }
}

crate::define_choice_enum! {
    #[derive(Default)]
    pub enum LfoShape {
        #[default]
        Sine => ("sine", "Sine", ["0", "sin"]),
        Triangle => ("triangle", "Triangle", ["1", "tri"]),
        Saw => ("saw", "Saw", ["2", "sawtooth"]),
        Square => ("square", "Square", ["3", "sqr", "pulse"]),
        SampleHold => ("sample_hold", "Sample/Hold", ["4", "samplehold", "sh", "s_h", "random"]),
    }
}

crate::define_choice_enum! {
    #[derive(Default)]
    pub enum VoiceMode {
        #[default]
        Poly => ("poly", "Poly", ["0", "polyphonic"]),
        Mono => ("mono", "Mono", ["1", "monophonic"]),
    }
}

crate::define_choice_enum! {
    #[derive(Default)]
    pub enum PitchTracking {
        #[default]
        Chromatic => ("chromatic", "Chromatic", ["0", "track", "key", "note"]),
        Fixed => ("fixed", "Fixed", ["1", "const", "constant"]),
    }
}

crate::describe_choice! {
    cadence_dsp::env::TriggerMode {
        Gate => ("gate", "Gate", ["0", "adsr"]),
        OneShot => ("one_shot", "One-shot", ["1", "oneshot", "perc", "trigger"]),
    }
}

crate::describe_choice! {
    cadence_dsp::noise::NoiseColor {
        White => ("white", "White", ["0", "w"]),
        Pink => ("pink", "Pink", ["1", "p"]),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePolicy {
    Continuous,
    OnTrigger,
    Structural,
}

impl UpdatePolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Continuous => "LIVE",
            Self::OnTrigger => "TRIG",
            Self::Structural => "VOICE",
        }
    }
}

/// Physical unit shared across Rack, Zone, Module, and Cable parameter formatting/parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Plain,
    Percent,
    BipolarPercent,
    Hz,
    Ms,
    Semitones,
    Cents,
    Degrees,
    Octaves,
    Note,
    Db,
    Pan,
    Bits,
}

crate::define_choice_enum! {
    /// Neutral bare engine templates for new instruments and bare default presets.
    pub enum RackTemplate {
        Synth => ("synth", "Synth", ["syn", "init", "init_synth"]),
        Sampler => ("sampler", "Sampler", ["smp", "sample", "blank_sampler"]),
        Kit => ("kit", "Kit", ["drums", "blank_kit"]),
        SynthKit => ("synth_kit", "Synth Kit", ["blank_synth_kit", "synth-kit", "drum_synth_kit"]),
        Modular => ("modular", "Modular", ["mod", "blank", "blank_modular", "rack"]),
    }
}

impl RackTemplate {
    pub fn default_preset_name(self) -> &'static str {
        match self {
            Self::Synth => "Init Synth",
            Self::Sampler => "Blank Sampler",
            Self::Kit => "Blank Kit",
            Self::SynthKit => "Blank Synth Kit",
            Self::Modular => "Blank Modular",
        }
    }
}

crate::define_choice_enum! {
    /// Input port on a Eurorack [`RackModule`].
    pub enum InPort {
        /// Stereo audio input (multiple incoming cables sum).
        In => ("in", "Audio In", ["audio", "audio_in", "sig"]),
        /// Modulation / control CV (Filter cutoff octaves, VCA gain/RingMod, Drive CV, Out CV).
        Cv => ("cv", "CV", ["mod", "cutoff", "gain", "amp"]),
        /// Pitch modulation in semitones (VCO, Sampler).
        PitchCv => ("pitch_cv", "Pitch CV", ["pitch", "v_oct", "voct", "freq"]),
        /// Audio-rate through-zero linear FM (VCO).
        FmIn => ("fm_in", "FM In", ["fm", "lin_fm"]),
        /// Pulse-width modulation (VCO).
        PwCv => ("pw_cv", "PW CV", ["pw", "pwm"]),
        /// Gate / trigger input (Env, Sampler; defaults to voice gate if unpatched).
        TrigIn => ("trig_in", "Trig In", ["trig", "gate", "trigger"]),
    }
}

impl InPort {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Cv => "cv",
            Self::PitchCv => "pitch",
            Self::FmIn => "fm",
            Self::PwCv => "pw",
            Self::TrigIn => "trig",
        }
    }
}

crate::define_choice_enum! {
    /// Output port on a Eurorack [`RackModule`].
    #[derive(Default)]
    pub enum OutPort {
        /// Stereo `[f64; 2]` signal (mono modules write `[x, x]`).
        #[default]
        Out => ("out", "Out"),
    }
}

fn default_cutoff() -> f32 {
    20_000.0
}

/// Per-zone polyphony, legato, glide, pitch-tracking, and oscillator phase-reset settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSettings {
    pub voice_mode: VoiceMode,
    pub legato: bool,
    glide_ms: f32,
    pub pitch_tracking: PitchTracking,
    pub phase_reset: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            voice_mode: VoiceMode::Poly,
            legato: false,
            glide_ms: 0.0,
            pitch_tracking: PitchTracking::Chromatic,
            phase_reset: true,
        }
    }
}

impl VoiceSettings {
    pub const MIN_GLIDE_MS: f32 = 0.0;
    pub const MAX_GLIDE_MS: f32 = 2_000.0;

    pub fn new(
        voice_mode: VoiceMode,
        legato: bool,
        glide_ms: f32,
        pitch_tracking: PitchTracking,
        phase_reset: bool,
    ) -> Result<Self> {
        let settings = Self {
            voice_mode,
            legato,
            glide_ms,
            pitch_tracking,
            phase_reset,
        };
        settings.validate()?;
        Ok(settings)
    }

    #[inline]
    pub const fn glide_ms(self) -> f32 {
        self.glide_ms
    }

    pub fn set_glide_ms(&mut self, glide_ms: f32) -> Result<()> {
        ensure!(
            glide_ms.is_finite() && (Self::MIN_GLIDE_MS..=Self::MAX_GLIDE_MS).contains(&glide_ms),
            "Voice glide_ms must be finite and within {}..={}",
            Self::MIN_GLIDE_MS,
            Self::MAX_GLIDE_MS
        );
        self.glide_ms = glide_ms;
        Ok(())
    }

    /// Real-time-safe clamped glide setter for audio-thread modulation.
    #[inline]
    pub fn set_glide_ms_clamped(&mut self, glide_ms: f32) {
        self.glide_ms = if glide_ms.is_finite() {
            glide_ms.clamp(Self::MIN_GLIDE_MS, Self::MAX_GLIDE_MS)
        } else {
            Self::MIN_GLIDE_MS
        };
    }

    #[inline]
    pub const fn with_voice_mode(mut self, voice_mode: VoiceMode) -> Self {
        self.voice_mode = voice_mode;
        self
    }

    #[inline]
    pub const fn with_legato(mut self, legato: bool) -> Self {
        self.legato = legato;
        self
    }

    pub fn with_glide_ms(mut self, glide_ms: f32) -> Result<Self> {
        self.set_glide_ms(glide_ms)?;
        Ok(self)
    }

    #[inline]
    pub const fn with_pitch_tracking(mut self, pitch_tracking: PitchTracking) -> Self {
        self.pitch_tracking = pitch_tracking;
        self
    }

    #[inline]
    pub const fn with_phase_reset(mut self, phase_reset: bool) -> Self {
        self.phase_reset = phase_reset;
        self
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.glide_ms.is_finite()
                && (Self::MIN_GLIDE_MS..=Self::MAX_GLIDE_MS).contains(&self.glide_ms),
            "Voice glide_ms must be finite and within {}..={}",
            Self::MIN_GLIDE_MS,
            Self::MAX_GLIDE_MS
        );
        Ok(())
    }
}

/// Directed audio/CV patch cable with inline bipolar attenuverter `amount`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatchCable {
    pub id: u16,
    pub from_module: u16,
    pub from_port: OutPort,
    pub to_module: u16,
    pub to_port: InPort,
    /// Bipolar attenuverter depth (audio gain, pitch semitones, cutoff octaves, etc.).
    pub amount: f32,
}

impl PatchCable {
    pub fn new(id: u16, from_module: u16, to_module: u16, to_port: InPort, amount: f32) -> Self {
        Self {
            id,
            from_module,
            from_port: OutPort::Out,
            to_module,
            to_port,
            amount,
        }
    }
}

/// One curated quick-control pinned to the Rack's top-level Performance Panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelPin {
    pub target: InstrumentParam,
    pub label: String,
}

impl PanelPin {
    pub fn module(zone: u16, module: u16, param: ModuleParam, label: impl Into<String>) -> Self {
        Self {
            target: InstrumentParam::Module {
                zone,
                module,
                param,
            },
            label: label.into(),
        }
    }

    pub fn cable(zone: u16, cable: u16, label: impl Into<String>) -> Self {
        Self {
            target: InstrumentParam::Cable { zone, cable },
            label: label.into(),
        }
    }

    pub fn zone(zone: u16, param: ZoneParam, label: impl Into<String>) -> Self {
        Self {
            target: InstrumentParam::Zone { zone, param },
            label: label.into(),
        }
    }

    pub fn rack(param: RackParam, label: impl Into<String>) -> Self {
        Self {
            target: InstrumentParam::Rack { param },
            label: label.into(),
        }
    }

    pub fn display_label(&self) -> &str {
        if self.label.trim().is_empty() {
            self.target.short_label()
        } else {
            self.label.as_str()
        }
    }
}

/// One Eurorack module instance inside a [`RackZone`].
#[derive(Clone, Debug, PartialEq)]
pub struct RackModule {
    pub id: u16,
    pub name: String,
    pub kind: ModuleKind,
    pub bypassed: bool,
}

impl RackModule {
    pub fn new(id: u16, name: impl Into<String>, kind: ModuleKind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            bypassed: false,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Module ID must be nonzero");
        crate::units::validate_entity_name(&self.name, 32, "Module")?;
        ensure!(
            !(self.bypassed && !self.kind.tag().is_bypassable()),
            "Mandatory Out module '{}' (#{}) cannot be bypassed",
            self.name,
            self.id
        );
        self.kind
            .validate()
            .with_context(|| format!("Module '{}' (#{})", self.name, self.id))
    }
}

/// Unvalidated construction input for [`RackZone::from_spec`].
#[derive(Clone, Debug, PartialEq)]
pub struct RackZoneSpec {
    pub id: u16,
    pub name: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub root_midi: u8,
    pub low_vel: f32,
    pub high_vel: f32,
    pub gain_db: f32,
    pub pan: f32,
    pub choke_group: Option<u8>,
    pub muted: bool,
    pub solo: bool,
    pub voice: VoiceSettings,
    pub modules: Vec<RackModule>,
    pub cables: Vec<PatchCable>,
}

impl Default for RackZoneSpec {
    fn default() -> Self {
        Self {
            id: 1,
            name: "Zone".into(),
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
            modules: Vec::new(),
            cables: Vec::new(),
        }
    }
}

/// One key/velocity-split zone inside a [`RackPatch`] containing a modular patchbay.
///
/// All structural, key/velocity bound, mix scalar, and module/cable graph invariants are
/// enforced at construction and on every mutator.
#[derive(Clone, Debug, PartialEq)]
pub struct RackZone {
    id: u16,
    name: String,
    low_midi: u8,
    high_midi: u8,
    root_midi: u8,
    low_vel: f32,
    high_vel: f32,
    gain_db: f32,
    pan: f32,
    choke_group: Option<u8>,
    pub muted: bool,
    pub solo: bool,
    pub voice: VoiceSettings,
    modules: Vec<RackModule>,
    cables: Vec<PatchCable>,
}

impl RackZone {
    pub const MAX_NAME_CHARS: usize = 32;
    pub const MIN_GAIN_DB: f32 = -36.0;
    pub const MAX_GAIN_DB: f32 = 12.0;
    pub const MIN_PAN: f32 = -1.0;
    pub const MAX_PAN: f32 = 1.0;

    /// Validate and construct a [`RackZone`] from raw fields.
    pub fn from_spec(spec: RackZoneSpec) -> Result<Self> {
        let zone = Self {
            id: spec.id,
            name: spec.name,
            low_midi: spec.low_midi,
            high_midi: spec.high_midi,
            root_midi: spec.root_midi,
            low_vel: spec.low_vel,
            high_vel: spec.high_vel,
            gain_db: spec.gain_db,
            pan: spec.pan,
            choke_group: spec.choke_group,
            muted: spec.muted,
            solo: spec.solo,
            voice: spec.voice,
            modules: spec.modules,
            cables: spec.cables,
        };
        zone.validate()?;
        Ok(zone)
    }

    /// Decompose this zone into a mutable [`RackZoneSpec`] for checked reconstruction.
    pub fn into_spec(self) -> RackZoneSpec {
        RackZoneSpec {
            id: self.id,
            name: self.name,
            low_midi: self.low_midi,
            high_midi: self.high_midi,
            root_midi: self.root_midi,
            low_vel: self.low_vel,
            high_vel: self.high_vel,
            gain_db: self.gain_db,
            pan: self.pan,
            choke_group: self.choke_group,
            muted: self.muted,
            solo: self.solo,
            voice: self.voice,
            modules: self.modules,
            cables: self.cables,
        }
    }

    /// Return a copy/value of this owned zone with a validated nonzero `id`.
    pub fn with_id(mut self, id: u16) -> Result<Self> {
        ensure!(id > 0, "Zone ID must be nonzero");
        self.id = id;
        Ok(self)
    }

    #[inline]
    pub const fn id(&self) -> u16 {
        self.id
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub const fn low_midi(&self) -> u8 {
        self.low_midi
    }

    #[inline]
    pub const fn high_midi(&self) -> u8 {
        self.high_midi
    }

    #[inline]
    pub const fn root_midi(&self) -> u8 {
        self.root_midi
    }

    #[inline]
    pub const fn low_vel(&self) -> f32 {
        self.low_vel
    }

    #[inline]
    pub const fn high_vel(&self) -> f32 {
        self.high_vel
    }

    #[inline]
    pub const fn gain_db(&self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    #[inline]
    pub const fn choke_group(&self) -> Option<u8> {
        self.choke_group
    }

    #[inline]
    pub fn modules(&self) -> &[RackModule] {
        &self.modules
    }

    #[inline]
    pub fn cables(&self) -> &[PatchCable] {
        &self.cables
    }

    #[inline]
    pub const fn is_single_key(&self) -> bool {
        self.low_midi == self.high_midi
    }

    #[inline]
    pub const fn is_full_range(&self) -> bool {
        self.low_midi == 0 && self.high_midi == 127
    }

    /// Blank full-range sample zone (`[Sampler -> Out]`, `0..=127`, root `C4`).
    pub fn blank_sample(id: u16, name: impl Into<String>) -> Self {
        let cleaned = crate::sample::sanitize_printable_label(&name.into(), Self::MAX_NAME_CHARS);
        let name = if cleaned.is_empty() {
            "Zone".into()
        } else {
            cleaned
        };
        Self {
            id: id.max(1),
            name,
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
                RackModule::new(1, "Sampler", ModuleKind::Sampler(SamplerModule::default())),
                RackModule::new(2, "Out", ModuleKind::Out(Default::default())),
            ],
            cables: vec![PatchCable::new(1, 1, 2, InPort::In, 1.0)],
        }
    }

    /// Single-MIDI-note drum/sample pad (`[Sampler -> Out]`).
    pub fn sample_pad(id: u16, name: impl Into<String>, midi: u8, path: impl Into<String>) -> Self {
        let midi = midi.min(127);
        let mut zone = Self::blank_sample(id, name);
        zone.low_midi = midi;
        zone.high_midi = midi;
        zone.root_midi = midi;
        if let Some(ModuleKind::Sampler(smp)) = zone.modules.first_mut().map(|m| &mut m.kind) {
            smp.path = Some(path.into());
            smp.root_midi = midi;
        }
        zone
    }

    /// Construct a validated sample zone from decoded RIFF `smpl`/`inst` metadata.
    pub fn from_sample_metadata(
        id: u16,
        name: impl Into<String>,
        rel_path: impl Into<String>,
        meta: &SampleMetadata,
        frames: usize,
        fallback_midi: u8,
    ) -> Self {
        let root = if meta.has_root {
            meta.root_midi.min(127)
        } else {
            fallback_midi.min(127)
        };
        let raw_name = name.into();
        let trimmed = raw_name.trim();
        let clean_name: String = if trimmed.is_empty() {
            "Zone".into()
        } else {
            trimmed.chars().take(Self::MAX_NAME_CHARS).collect()
        };
        let mut zone = Self::blank_sample(id, clean_name);
        zone.low_midi = root;
        zone.high_midi = root;
        zone.root_midi = root;
        zone.apply_sample_metadata(Some(1), rel_path.into(), meta, frames, root);
        zone
    }

    /// Apply decoded RIFF `smpl`/`inst` metadata onto the target `Sampler` module
    /// (or the first `Sampler` module in this zone if `module_id` is `None`),
    /// updating zone key/velocity bounds when present.
    pub fn apply_sample_metadata(
        &mut self,
        module_id: Option<u16>,
        rel_path: String,
        meta: &SampleMetadata,
        frames: usize,
        fallback_midi: u8,
    ) -> bool {
        let root = if meta.has_root {
            meta.root_midi.min(127)
        } else {
            fallback_midi.min(127)
        };
        let first_sampler_id = self.modules.iter().find_map(|m| match &m.kind {
            ModuleKind::Sampler(_) => Some(m.id),
            _ => None,
        });
        let target_id = module_id.or(first_sampler_id);
        let other_sampler_loaded = self.modules.iter().any(|m| match &m.kind {
            ModuleKind::Sampler(s) => Some(m.id) != target_id && s.path.is_some(),
            _ => false,
        });
        let Some(smp) = target_id.and_then(|mid| {
            self.modules
                .iter_mut()
                .find(|m| m.id == mid)
                .and_then(|m| match &mut m.kind {
                    ModuleKind::Sampler(s) => Some(s),
                    _ => None,
                })
        }) else {
            return false;
        };
        smp.apply_metadata(rel_path, meta, frames, root);
        if target_id == first_sampler_id && !other_sampler_loaded {
            self.root_midi = root;
            if let (Some(lo), Some(hi)) = (meta.low_midi, meta.high_midi) {
                if lo <= hi && hi <= 127 {
                    self.low_midi = lo;
                    self.high_midi = hi;
                }
            }
            if let (Some(lo_v), Some(hi_v)) = (meta.low_vel, meta.high_vel) {
                if lo_v <= hi_v && hi_v <= 127 && hi_v > 0 {
                    let low = if lo_v <= 1 {
                        0.0
                    } else {
                        (f32::from(lo_v) / 127.0).clamp(0.0, 1.0)
                    };
                    let high = if hi_v >= 127 {
                        1.0
                    } else {
                        (f32::from(hi_v) / 127.0).clamp(0.0, 1.0)
                    };
                    self.set_vel_bounds(low, high);
                }
            }
        }
        true
    }

    /// Apply decoded `SampleData` onto the target (or first) `Sampler` module in this zone.
    pub fn apply_sample_defaults(
        &mut self,
        module_id: Option<u16>,
        path_label: String,
        sample: &SampleData,
    ) -> bool {
        let fallback = parse_filename_midi(&sample.name)
            .or_else(|| parse_filename_midi(&path_label))
            .unwrap_or(self.root_midi);
        self.apply_sample_metadata(
            module_id,
            path_label,
            &sample.meta,
            sample.audio.frames(),
            fallback,
        )
    }

    pub fn module(&self, id: u16) -> Option<&RackModule> {
        self.modules.iter().find(|m| m.id == id)
    }

    pub fn cable(&self, id: u16) -> Option<&PatchCable> {
        self.cables.iter().find(|c| c.id == id)
    }

    pub fn sampler(&self, module_id: u16) -> Option<&SamplerModule> {
        match &self.module(module_id)?.kind {
            ModuleKind::Sampler(smp) => Some(smp),
            _ => None,
        }
    }

    pub fn add_module(&mut self, module: RackModule) -> Result<()> {
        self.validate_new_module(&module)?;
        self.modules.push(module);
        Ok(())
    }

    pub fn insert_module_before_out(&mut self, module: RackModule) -> Result<()> {
        self.validate_new_module(&module)?;
        let out_pos = self
            .modules
            .iter()
            .position(|m| matches!(m.kind, ModuleKind::Out(_)))
            .unwrap_or(self.modules.len());
        self.modules.insert(out_pos, module);
        Ok(())
    }

    fn validate_new_module(&self, module: &RackModule) -> Result<()> {
        module
            .validate()
            .with_context(|| format!("Zone '{}'", self.name))?;
        ensure!(
            self.module(module.id).is_none(),
            "Module m{} already exists in zone '{}'",
            module.id,
            self.name
        );
        ensure!(
            self.modules.len() < MAX_MODULES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_MODULES_PER_ZONE} modules",
            self.name
        );
        ensure!(
            !matches!(module.kind, ModuleKind::Out(_)),
            "Zone '{}' already has a mandatory Out module",
            self.name
        );
        if matches!(module.kind, ModuleKind::Resonator(_)) {
            let count = self
                .modules
                .iter()
                .filter(|m| matches!(m.kind, ModuleKind::Resonator(_)))
                .count();
            ensure!(
                count < MAX_RESONATORS_PER_ZONE,
                "Zone '{}' exceeds maximum of {MAX_RESONATORS_PER_ZONE} Resonator modules",
                self.name
            );
        }
        Ok(())
    }

    pub fn remove_module(&mut self, module_id: u16) -> Result<RackModule> {
        let pos = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .with_context(|| {
                format!("Module m{module_id} does not exist in zone '{}'", self.name)
            })?;
        ensure!(
            !matches!(self.modules[pos].kind, ModuleKind::Out(_)),
            "Cannot remove the mandatory Out module from zone '{}'",
            self.name
        );
        let removed = self.modules.remove(pos);
        self.cables
            .retain(|c| c.from_module != module_id && c.to_module != module_id);
        Ok(removed)
    }

    pub fn rename_module(&mut self, module_id: u16, name: impl AsRef<str>) -> Result<()> {
        let trimmed = name.as_ref().trim();
        crate::units::validate_entity_name(trimmed, 32, "Module")?;
        let module = self
            .modules
            .iter_mut()
            .find(|m| m.id == module_id)
            .with_context(|| format!("Module m{module_id} does not exist"))?;
        module.name = trimmed.to_string();
        Ok(())
    }

    pub fn set_module_bypass(&mut self, module_id: u16, bypassed: bool) -> Result<()> {
        let module = self
            .modules
            .iter_mut()
            .find(|m| m.id == module_id)
            .with_context(|| format!("Module m{module_id} does not exist"))?;
        ensure!(
            !(bypassed && !module.kind.tag().is_bypassable()),
            "Mandatory Out module '{}' cannot be bypassed",
            module.name
        );
        module.bypassed = bypassed;
        Ok(())
    }

    /// Edit a module's parameters in place while preserving its module kind tag and invariants.
    pub fn update_module_kind<R>(
        &mut self,
        module_id: u16,
        f: impl FnOnce(&mut ModuleKind) -> R,
    ) -> Result<R> {
        let idx = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .with_context(|| format!("Module m{module_id} does not exist"))?;
        let mut next = self.modules[idx].kind.clone();
        let old_tag = next.tag();
        let out = f(&mut next);
        ensure!(
            next.tag() == old_tag,
            "Module m{module_id} cannot change kind from {} to {}",
            old_tag.label(),
            next.tag().label()
        );
        next.validate()
            .with_context(|| format!("Module '{}' (#{module_id})", self.modules[idx].name))?;
        self.modules[idx].kind = next;
        Ok(out)
    }

    /// Edit a specific `Sampler` module in place with full post-edit validation.
    pub fn update_sampler<R>(
        &mut self,
        module_id: u16,
        f: impl FnOnce(&mut SamplerModule) -> R,
    ) -> Result<R> {
        let idx = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .with_context(|| format!("Module m{module_id} does not exist"))?;
        let ModuleKind::Sampler(mut next) = self.modules[idx].kind.clone() else {
            bail!(
                "Module '{}' (#{module_id}) is not a Sampler",
                self.modules[idx].name
            );
        };
        let out = f(&mut next);
        let wrapped = ModuleKind::Sampler(next);
        wrapped
            .validate()
            .with_context(|| format!("Module '{}' (#{module_id})", self.modules[idx].name))?;
        self.modules[idx].kind = wrapped;
        Ok(out)
    }

    /// Edit the first `Sampler` module in this zone with full post-edit validation.
    pub fn update_first_sampler<R>(
        &mut self,
        f: impl FnOnce(&mut SamplerModule) -> R,
    ) -> Result<R> {
        let id = self
            .modules
            .iter()
            .find_map(|m| matches!(m.kind, ModuleKind::Sampler(_)).then_some(m.id))
            .with_context(|| format!("Zone '{}' has no Sampler module", self.name))?;
        self.update_sampler(id, f)
    }

    pub fn add_cable(&mut self, cable: PatchCable) -> Result<()> {
        ensure!(
            cable.id > 0,
            "Zone '{}' cable ID must be nonzero",
            self.name
        );
        ensure!(
            self.cable(cable.id).is_none(),
            "Cable c{} already exists in zone '{}'",
            cable.id,
            self.name
        );
        ensure!(
            self.cables.len() < MAX_CABLES_PER_ZONE,
            "Zone '{}' already has the maximum {MAX_CABLES_PER_ZONE} patch cables",
            self.name
        );
        self.validate_cable_against_modules(&cable)?;
        ensure!(
            !self.cables.iter().any(|existing| {
                existing.from_module == cable.from_module
                    && existing.from_port == cable.from_port
                    && existing.to_module == cable.to_module
                    && existing.to_port == cable.to_port
            }),
            "Zone '{}' has duplicate cable between module #{} and #{}.{}",
            self.name,
            cable.from_module,
            cable.to_module,
            cable.to_port.slug()
        );
        self.cables.push(cable);
        Ok(())
    }

    pub fn remove_cable(&mut self, cable_id: u16) -> Result<PatchCable> {
        let pos = self
            .cables
            .iter()
            .position(|c| c.id == cable_id)
            .with_context(|| format!("Cable c{cable_id} does not exist in zone '{}'", self.name))?;
        Ok(self.cables.remove(pos))
    }

    pub fn set_cable_amount(&mut self, cable_id: u16, amount: f32) -> Result<()> {
        let (to_module, to_port) = {
            let cable = self
                .cable(cable_id)
                .with_context(|| format!("Cable c{cable_id} does not exist"))?;
            (cable.to_module, cable.to_port)
        };
        let to_kind = self
            .module(to_module)
            .context("Cable target module is missing")?
            .kind
            .tag();
        let (lo, hi) = cable_amount_range(to_kind, to_port);
        ensure!(
            amount.is_finite() && (lo..=hi).contains(&amount),
            "Cable c{cable_id} amount must be finite and within {lo}..={hi}"
        );
        if let Some(c) = self.cables.iter_mut().find(|c| c.id == cable_id) {
            c.amount = amount;
        }
        Ok(())
    }

    /// Atomically replace this zone's module and cable graph after validating all invariants.
    pub fn replace_graph(
        &mut self,
        modules: Vec<RackModule>,
        cables: Vec<PatchCable>,
    ) -> Result<()> {
        let mut candidate = self.clone();
        candidate.modules = modules;
        candidate.cables = cables;
        candidate.validate()?;
        self.modules = candidate.modules;
        self.cables = candidate.cables;
        Ok(())
    }

    fn validate_cable_against_modules(&self, c: &PatchCable) -> Result<()> {
        let from_mod = self.module(c.from_module).with_context(|| {
            format!(
                "Zone '{}' cable #{} references missing source module #{}",
                self.name, c.id, c.from_module
            )
        })?;
        ensure!(
            from_mod.kind.has_output(),
            "Zone '{}' cable #{} cannot originate from sink module '{}' (#{})",
            self.name,
            c.id,
            from_mod.name,
            from_mod.id
        );
        let to_mod = self.module(c.to_module).with_context(|| {
            format!(
                "Zone '{}' cable #{} references missing target module #{}",
                self.name, c.id, c.to_module
            )
        })?;
        ensure!(
            to_mod.kind.accepts_in_port(c.to_port),
            "Zone '{}' cable #{} cannot patch into {} port on {} module '{}'",
            self.name,
            c.id,
            c.to_port.label(),
            to_mod.kind.label(),
            to_mod.name
        );
        let (lo, hi) = cable_amount_range(to_mod.kind.tag(), c.to_port);
        ensure!(
            c.amount.is_finite() && (lo..=hi).contains(&c.amount),
            "Zone '{}' cable #{} amount must be finite and within {lo}..={hi}",
            self.name,
            c.id
        );
        Ok(())
    }

    pub fn out_module(&self) -> Option<&RackModule> {
        self.modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Out(_)))
    }

    /// Fold source-project channel/master/velocity gain and pan into this live synth zone so
    /// playback matches a baked `[Sampler -> Out(pan = 0)]` WAV kit 1:1.
    ///
    /// Reference bake velocity is folded into `Out.gain_db` so playback at velocity `1.0`
    /// drives `OutNode`'s soft safety guard identically to the baked WAV render; the remaining
    /// post-`Out` gain (including center-pan parity from `cadence_dsp::gain::pan_mono_equal_power(0.0)`)
    /// is returned in dB for the caller to lift onto `RackPatch.gain_db` + relative `zone.gain_db`.
    pub fn fold_channel_mix(
        &mut self,
        inst_rack: &RackPatch,
        channel_gain: f32,
        channel_pan: f32,
        master_gain: f32,
        ref_velocity: f32,
    ) -> f32 {
        let ref_vel_db = cadence_dsp::math::lin_to_db(ref_velocity.max(1e-6));
        let (out_lo, out_hi) = ModuleParam::GainDb.range();
        let mut rem_ref_db = ref_vel_db;
        for module in &mut self.modules {
            if let ModuleKind::Out(out) = &mut module.kind {
                let target = out.gain_db + ref_vel_db;
                let clamped = target.clamp(out_lo, out_hi);
                out.gain_db = clamped;
                rem_ref_db = target - clamped;
            }
        }
        let center_pan_gain = cadence_dsp::gain::pan_mono_equal_power(0.0)[0];
        let post_db = self.gain_db
            + inst_rack.gain_db
            + rem_ref_db
            + cadence_dsp::math::lin_to_db(
                (channel_gain * master_gain * center_pan_gain).max(1e-6),
            );
        self.gain_db = 0.0;
        self.pan = (self.pan + inst_rack.pan + channel_pan).clamp(-1.0, 1.0);
        post_db
    }

    pub fn next_module_id(&self) -> u16 {
        let max = self.modules.iter().map(|m| m.id).max().unwrap_or(0);
        max.checked_add(1).unwrap_or_else(|| {
            (1..=u16::MAX)
                .find(|&id| self.module(id).is_none())
                .unwrap_or(u16::MAX)
        })
    }

    pub fn next_cable_id(&self) -> u16 {
        let max = self.cables.iter().map(|c| c.id).max().unwrap_or(0);
        max.checked_add(1).unwrap_or_else(|| {
            (1..=u16::MAX)
                .find(|&id| self.cable(id).is_none())
                .unwrap_or(u16::MAX)
        })
    }

    /// Resolve a module token (`m3`, `3`, module name, or unique kind tag like `filter`/`vca`/`out`)
    /// into its stable `module_id`.
    pub fn resolve_module_id(&self, token: &str) -> Option<u16> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        let stripped = trimmed
            .strip_prefix('m')
            .or_else(|| trimmed.strip_prefix('M'))
            .unwrap_or(trimmed);
        if !stripped.is_empty() && stripped.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(id) = stripped.parse::<u16>() {
                if self.module(id).is_some() {
                    return Some(id);
                }
            }
        }
        let norm = trimmed.to_ascii_lowercase().replace([' ', '-'], "_");
        if let Some(m) = self.modules.iter().find(|m| {
            m.name.eq_ignore_ascii_case(trimmed)
                || m.name.to_ascii_lowercase().replace([' ', '-'], "_") == norm
        }) {
            return Some(m.id);
        }
        if let Some(tag) = ModuleKindTag::parse(trimmed) {
            let mut matches = self.modules.iter().filter(|m| m.kind.tag() == tag);
            if let Some(first) = matches.next() {
                if matches.next().is_none() {
                    return Some(first.id);
                }
            }
        }
        let lower = trimmed.to_ascii_lowercase();
        let mut prefix_matches = self
            .modules
            .iter()
            .filter(|m| m.name.to_ascii_lowercase().starts_with(&lower));
        if let Some(first) = prefix_matches.next() {
            if prefix_matches.next().is_none() {
                return Some(first.id);
            }
        }
        None
    }

    pub fn validate_name(name: &str) -> Result<()> {
        crate::units::validate_entity_name(name, Self::MAX_NAME_CHARS, "Zone")
    }

    pub fn validate_midi_bounds(low: u8, high: u8, root: Option<u8>) -> Result<()> {
        ensure!(
            low <= high && high <= 127 && root.is_none_or(|note| note <= 127),
            "Zone MIDI range must satisfy 0 <= low <= high <= 127"
        );
        Ok(())
    }

    pub fn validate_velocity_bounds(low: f32, high: f32) -> Result<()> {
        ensure!(
            low.is_finite()
                && high.is_finite()
                && (0.0..=1.0).contains(&low)
                && (low..=1.0).contains(&high),
            "Zone velocity range must satisfy 0 <= low <= high <= 1"
        );
        Ok(())
    }

    pub fn set_name(&mut self, name: impl AsRef<str>) -> Result<()> {
        let trimmed = name.as_ref().trim();
        Self::validate_name(trimmed)?;
        self.name = trimmed.to_string();
        Ok(())
    }

    pub fn set_gain_db(&mut self, gain_db: f32) -> Result<()> {
        ensure!(
            gain_db.is_finite() && (Self::MIN_GAIN_DB..=Self::MAX_GAIN_DB).contains(&gain_db),
            "Zone '{}' gain_db must be within {}..={} dB",
            self.name,
            Self::MIN_GAIN_DB,
            Self::MAX_GAIN_DB
        );
        self.gain_db = gain_db;
        Ok(())
    }

    pub fn set_pan(&mut self, pan: f32) -> Result<()> {
        ensure!(
            pan.is_finite() && (Self::MIN_PAN..=Self::MAX_PAN).contains(&pan),
            "Zone '{}' pan must be within {}..={}",
            self.name,
            Self::MIN_PAN,
            Self::MAX_PAN
        );
        self.pan = pan;
        Ok(())
    }

    pub fn set_low_midi(&mut self, midi: u8) {
        self.low_midi = midi.min(127);
        if self.low_midi > self.high_midi {
            self.high_midi = self.low_midi;
        }
    }

    pub fn set_high_midi(&mut self, midi: u8) {
        self.high_midi = midi.min(127);
        if self.high_midi < self.low_midi {
            self.low_midi = self.high_midi;
        }
    }

    pub fn set_root_midi(&mut self, midi: u8) {
        let clamped = midi.min(127);
        let delta = i16::from(clamped) - i16::from(self.root_midi);
        self.root_midi = clamped;
        if delta != 0 {
            for m in &mut self.modules {
                if let ModuleKind::Sampler(smp) = &mut m.kind {
                    smp.root_midi = (i16::from(smp.root_midi) + delta).clamp(0, 127) as u8;
                }
            }
        }
    }

    pub fn set_midi_bounds(&mut self, low: u8, high: u8, root: Option<u8>) {
        let a = low.min(127);
        let b = high.min(127);
        self.low_midi = a.min(b);
        self.high_midi = a.max(b);
        if let Some(r) = root {
            self.set_root_midi(r);
        }
    }

    /// Set validated MIDI key bounds, shifting sampler roots when `root` is `Some`.
    pub fn try_set_midi_bounds(&mut self, low: u8, high: u8, root: Option<u8>) -> Result<()> {
        Self::validate_midi_bounds(low, high, root)?;
        self.low_midi = low;
        self.high_midi = high;
        if let Some(r) = root {
            self.set_root_midi(r);
        }
        Ok(())
    }

    /// Set validated MIDI key range and zone root directly without shifting sampler roots.
    pub fn try_set_key_range(&mut self, low: u8, high: u8, root: u8) -> Result<()> {
        Self::validate_midi_bounds(low, high, Some(root))?;
        self.low_midi = low;
        self.high_midi = high;
        self.root_midi = root;
        Ok(())
    }

    pub fn set_low_vel(&mut self, vel: f32) {
        let v = if vel.is_finite() {
            vel.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.low_vel = v;
        if self.low_vel > self.high_vel {
            self.high_vel = self.low_vel;
        }
    }

    pub fn set_high_vel(&mut self, vel: f32) {
        let v = if vel.is_finite() {
            vel.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.high_vel = v;
        if self.high_vel < self.low_vel {
            self.low_vel = self.high_vel;
        }
    }

    pub fn set_vel_bounds(&mut self, low: f32, high: f32) {
        let a = if low.is_finite() {
            low.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let b = if high.is_finite() {
            high.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.low_vel = a.min(b);
        self.high_vel = a.max(b);
    }

    pub fn try_set_vel_bounds(&mut self, low: f32, high: f32) -> Result<()> {
        Self::validate_velocity_bounds(low, high)?;
        self.low_vel = low;
        self.high_vel = high;
        Ok(())
    }

    pub fn set_choke_group(&mut self, group: Option<u8>) -> Result<()> {
        if let Some(g) = group {
            ensure!(
                (1..=MAX_CHOKE_GROUPS).contains(&g),
                "Choke group must be within 1..={MAX_CHOKE_GROUPS}"
            );
        }
        self.choke_group = group;
        Ok(())
    }

    #[inline]
    pub fn matches(&self, midi: u8, velocity: f32) -> bool {
        if !velocity.is_finite() || midi < self.low_midi || midi > self.high_midi {
            return false;
        }
        let v = velocity.clamp(0.0, 1.0);
        if (self.high_vel - self.low_vel).abs() <= 1e-6 {
            return (v - self.low_vel).abs() <= 1e-5;
        }
        let above_low = v >= self.low_vel;
        let below_high = if self.high_vel >= 1.0 - 1e-5 {
            v <= 1.0
        } else {
            v < self.high_vel
        };
        above_low && below_high
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "Zone ID must be nonzero");
        Self::validate_name(&self.name)?;
        Self::validate_midi_bounds(self.low_midi, self.high_midi, Some(self.root_midi))
            .with_context(|| format!("Invalid note range for zone '{}'", self.name))?;
        Self::validate_velocity_bounds(self.low_vel, self.high_vel)
            .with_context(|| format!("Invalid velocity range for zone '{}'", self.name))?;
        ensure!(
            self.gain_db.is_finite()
                && (Self::MIN_GAIN_DB..=Self::MAX_GAIN_DB).contains(&self.gain_db),
            "Zone '{}' gain_db must be within {}..={} dB",
            self.name,
            Self::MIN_GAIN_DB,
            Self::MAX_GAIN_DB
        );
        ensure!(
            self.pan.is_finite() && (Self::MIN_PAN..=Self::MAX_PAN).contains(&self.pan),
            "Zone '{}' pan must be within {}..={}",
            self.name,
            Self::MIN_PAN,
            Self::MAX_PAN
        );
        if let Some(group) = self.choke_group {
            ensure!(
                (1..=MAX_CHOKE_GROUPS).contains(&group),
                "Zone '{}' choke_group must be within 1..={MAX_CHOKE_GROUPS}",
                self.name
            );
        }
        self.voice
            .validate()
            .with_context(|| format!("Zone '{}'", self.name))?;

        ensure!(
            !self.modules.is_empty() && self.modules.len() <= MAX_MODULES_PER_ZONE,
            "Zone '{}' must contain 1..={MAX_MODULES_PER_ZONE} modules",
            self.name
        );
        ensure!(
            self.cables.len() <= MAX_CABLES_PER_ZONE,
            "Zone '{}' exceeds maximum of {MAX_CABLES_PER_ZONE} patch cables",
            self.name
        );

        let mut mod_ids = HashSet::with_capacity(self.modules.len());
        let mut out_count = 0usize;
        let mut resonator_count = 0usize;
        for m in &self.modules {
            m.validate()
                .with_context(|| format!("Zone '{}'", self.name))?;
            ensure!(
                mod_ids.insert(m.id),
                "Zone '{}' has duplicate module ID {}",
                self.name,
                m.id
            );
            if matches!(m.kind, ModuleKind::Out(_)) {
                out_count += 1;
            }
            if matches!(m.kind, ModuleKind::Resonator(_)) {
                resonator_count += 1;
            }
        }
        ensure!(
            out_count == 1,
            "Zone '{}' must contain exactly one Out module (found {out_count})",
            self.name
        );
        ensure!(
            resonator_count <= MAX_RESONATORS_PER_ZONE,
            "Zone '{}' exceeds maximum of {MAX_RESONATORS_PER_ZONE} Resonator modules (found {resonator_count})",
            self.name
        );

        let mut cable_ids = HashSet::with_capacity(self.cables.len());
        let mut seen_edges = HashSet::with_capacity(self.cables.len());
        for c in &self.cables {
            ensure!(c.id > 0, "Zone '{}' cable ID must be nonzero", self.name);
            ensure!(
                cable_ids.insert(c.id),
                "Zone '{}' has duplicate cable ID {}",
                self.name,
                c.id
            );
            self.validate_cable_against_modules(c)?;
            ensure!(
                seen_edges.insert((c.from_module, c.from_port, c.to_module, c.to_port)),
                "Zone '{}' has duplicate cable between module #{} and #{}.{}",
                self.name,
                c.from_module,
                c.to_module,
                c.to_port.slug()
            );
        }
        Ok(())
    }
}

/// Unvalidated construction input for [`RackPatch::from_spec`].
#[derive(Clone, Debug, PartialEq)]
pub struct RackPatchSpec {
    pub kit_name: String,
    pub zones: Vec<RackZone>,
    pub gain_db: f32,
    pub pan: f32,
    pub tune_semitones: f32,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub panel_pins: Vec<PanelPin>,
}

impl Default for RackPatchSpec {
    fn default() -> Self {
        Self {
            kit_name: String::new(),
            zones: Vec::new(),
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: default_cutoff(),
            resonance: 0.0,
            panel_pins: Vec::new(),
        }
    }
}

/// Unified modular Eurorack instrument (`InstrumentInstance.rack`).
///
/// Single-sound synths and samplers are 1-zone Racks; drum kits and multisamples
/// are N-zone Racks with key/velocity splits and choke groups. All zone count,
/// zone ID uniqueness, bus parameter, and panel pin invariants are enforced at
/// construction and on every mutator.
#[derive(Clone, Debug, PartialEq)]
pub struct RackPatch {
    kit_name: String,
    zones: Vec<RackZone>,
    gain_db: f32,
    pan: f32,
    tune_semitones: f32,
    cutoff_hz: f32,
    resonance: f32,
    panel_pins: Vec<PanelPin>,
}

impl Default for RackPatch {
    fn default() -> Self {
        Self::default_synth()
    }
}

/// Rack-local allocation cursor. A transaction can reserve several IDs before
/// publishing a patch. Observing a smaller patch never makes old IDs available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoneIds {
    high_water: u16,
}

impl ZoneIds {
    pub fn observe(&mut self, patch: &RackPatch) {
        for zone in &patch.zones {
            self.high_water = self.high_water.max(zone.id);
        }
    }

    pub fn allocate(&mut self) -> Result<u16> {
        self.high_water = self
            .high_water
            .checked_add(1)
            .context("Zone identity space exhausted")?;
        Ok(self.high_water)
    }
}

impl RackPatch {
    /// Validate and construct a [`RackPatch`] from raw fields.
    pub fn from_spec(spec: RackPatchSpec) -> Result<Self> {
        let patch = Self {
            kit_name: spec.kit_name,
            zones: spec.zones,
            gain_db: spec.gain_db,
            pan: spec.pan,
            tune_semitones: spec.tune_semitones,
            cutoff_hz: spec.cutoff_hz,
            resonance: spec.resonance,
            panel_pins: spec.panel_pins,
        };
        patch.validate()?;
        Ok(patch)
    }

    /// Construct a single-zone [`RackPatch`] with default bus parameters and no panel pins.
    pub fn single_zone(zone: RackZone) -> Result<Self> {
        Self::from_spec(RackPatchSpec {
            zones: vec![zone],
            ..RackPatchSpec::default()
        })
    }

    /// Construct a multi-zone [`RackPatch`] with validated kit name and unique zones.
    pub fn from_zones(kit_name: impl Into<String>, zones: Vec<RackZone>) -> Result<Self> {
        Self::from_spec(RackPatchSpec {
            kit_name: kit_name.into(),
            zones,
            ..RackPatchSpec::default()
        })
    }

    /// Decompose this patch into a mutable [`RackPatchSpec`] for checked reconstruction.
    pub fn into_spec(self) -> RackPatchSpec {
        RackPatchSpec {
            kit_name: self.kit_name,
            zones: self.zones,
            gain_db: self.gain_db,
            pan: self.pan,
            tune_semitones: self.tune_semitones,
            cutoff_hz: self.cutoff_hz,
            resonance: self.resonance,
            panel_pins: self.panel_pins,
        }
    }

    /// Consume this patch and return its owned zones (guaranteed non-empty).
    pub fn into_zones(self) -> Vec<RackZone> {
        self.zones
    }

    /// Consume this patch and return its first zone (guaranteed present by construction).
    pub fn into_first_zone(mut self) -> RackZone {
        self.zones.remove(0)
    }

    #[inline]
    pub fn kit_name(&self) -> &str {
        &self.kit_name
    }

    #[inline]
    pub fn zones(&self) -> &[RackZone] {
        &self.zones
    }

    #[inline]
    pub fn first_zone(&self) -> &RackZone {
        &self.zones[0]
    }

    #[inline]
    pub const fn gain_db(&self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    #[inline]
    pub const fn tune_semitones(&self) -> f32 {
        self.tune_semitones
    }

    #[inline]
    pub const fn cutoff_hz(&self) -> f32 {
        self.cutoff_hz
    }

    #[inline]
    pub const fn resonance(&self) -> f32 {
        self.resonance
    }

    #[inline]
    pub fn panel_pins(&self) -> &[PanelPin] {
        &self.panel_pins
    }

    pub fn set_kit_name(&mut self, name: impl Into<String>) -> Result<()> {
        let next = name.into();
        ensure!(
            next.chars().count() <= 64 && !next.chars().any(char::is_control),
            "Rack kit_name must be <= 64 printable characters"
        );
        self.kit_name = next;
        Ok(())
    }

    pub fn set_gain_db(&mut self, value: f32) -> Result<()> {
        RackParam::Gain.validate_native(value)?;
        self.gain_db = value;
        Ok(())
    }

    pub fn set_pan(&mut self, value: f32) -> Result<()> {
        RackParam::Pan.validate_native(value)?;
        self.pan = value;
        Ok(())
    }

    pub fn set_tune_semitones(&mut self, value: f32) -> Result<()> {
        RackParam::Tune.validate_native(value)?;
        self.tune_semitones = value;
        Ok(())
    }

    pub fn set_cutoff_hz(&mut self, value: f32) -> Result<()> {
        RackParam::Cutoff.validate_native(value)?;
        self.cutoff_hz = value;
        Ok(())
    }

    pub fn set_resonance(&mut self, value: f32) -> Result<()> {
        RackParam::Resonance.validate_native(value)?;
        self.resonance = value;
        Ok(())
    }

    pub fn add_zone(&mut self, zone: RackZone) -> Result<()> {
        self.insert_zone(None, zone)
    }

    pub fn insert_zone(&mut self, index: Option<usize>, zone: RackZone) -> Result<()> {
        zone.validate()?;
        ensure!(
            self.zone(zone.id).is_none(),
            "Zone z{} already exists on Rack",
            zone.id
        );
        ensure!(
            self.zones.len() < MAX_ZONES,
            "Rack already has the maximum {MAX_ZONES} zones"
        );
        match index {
            Some(at) => {
                ensure!(
                    at <= self.zones.len(),
                    "Zone index {at} is out of range (0..={})",
                    self.zones.len()
                );
                self.zones.insert(at, zone);
            }
            None => self.zones.push(zone),
        }
        Ok(())
    }

    pub fn remove_zone(&mut self, zone_id: u16) -> Result<RackZone> {
        ensure!(
            self.zones.len() > 1,
            "Cannot remove the last zone from Rack"
        );
        let pos = self
            .zone_index(zone_id)
            .with_context(|| format!("Zone z{zone_id} does not exist"))?;
        let removed = self.zones.remove(pos);
        self.prune_invalid_pins();
        Ok(removed)
    }

    pub fn reorder_zone(&mut self, zone_id: u16, target_index: usize) -> Result<()> {
        let pos = self
            .zone_index(zone_id)
            .with_context(|| format!("Zone z{zone_id} does not exist"))?;
        ensure!(
            target_index < self.zones.len(),
            "Target zone index {target_index} is out of range (0..{})",
            self.zones.len()
        );
        let item = self.zones.remove(pos);
        self.zones.insert(target_index, item);
        Ok(())
    }

    pub fn swap_zones(&mut self, a: usize, b: usize) -> Result<()> {
        ensure!(
            a < self.zones.len() && b < self.zones.len(),
            "Zone swap indices ({a}, {b}) out of range (0..{})",
            self.zones.len()
        );
        self.zones.swap(a, b);
        Ok(())
    }

    pub fn replace_zones(&mut self, zones: Vec<RackZone>) -> Result<()> {
        ensure!(
            !zones.is_empty() && zones.len() <= MAX_ZONES,
            "Rack must have 1..={MAX_ZONES} zones"
        );
        let mut seen = HashSet::with_capacity(zones.len());
        for zone in &zones {
            zone.validate()?;
            ensure!(
                seen.insert(zone.id),
                "Rack has duplicate zone ID {}",
                zone.id
            );
        }
        self.zones = zones;
        self.prune_invalid_pins();
        Ok(())
    }

    pub fn reid_zone(&mut self, old_id: u16, new_id: u16) -> Result<()> {
        ensure!(new_id > 0, "Zone ID must be nonzero");
        let pos = self
            .zone_index(old_id)
            .with_context(|| format!("Zone z{old_id} does not exist"))?;
        if old_id != new_id {
            ensure!(
                self.zone(new_id).is_none(),
                "Rack has duplicate zone ID {new_id}"
            );
            self.zones[pos].id = new_id;
            self.prune_invalid_pins();
        }
        Ok(())
    }

    /// Edit a zone by ID while preserving all `RackPatch` invariants (including `panel_pins`).
    pub fn edit_zone<R>(&mut self, zone_id: u16, f: impl FnOnce(&mut RackZone) -> R) -> Option<R> {
        let zone = self.zones.iter_mut().find(|z| z.id == zone_id)?;
        let out = f(zone);
        self.prune_invalid_pins();
        Some(out)
    }

    /// Fallibly edit a zone by ID while preserving all `RackPatch` invariants.
    pub fn try_edit_zone<R>(
        &mut self,
        zone_id: u16,
        f: impl FnOnce(&mut RackZone) -> Result<R>,
    ) -> Result<R> {
        let pos = self
            .zone_index(zone_id)
            .with_context(|| format!("Zone z{zone_id} does not exist"))?;
        let res = f(&mut self.zones[pos]);
        self.prune_invalid_pins();
        res
    }

    /// Edit a zone by positional index while preserving all `RackPatch` invariants.
    pub fn edit_zone_at<R>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut RackZone) -> R,
    ) -> Option<R> {
        let zone = self.zones.get_mut(index)?;
        let out = f(zone);
        self.prune_invalid_pins();
        Some(out)
    }

    /// Fallibly edit a zone by positional index while preserving all `RackPatch` invariants.
    pub fn try_edit_zone_at<R>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut RackZone) -> Result<R>,
    ) -> Result<R> {
        let zone = self
            .zones
            .get_mut(index)
            .with_context(|| format!("Zone index {index} out of range"))?;
        let res = f(zone);
        self.prune_invalid_pins();
        res
    }

    /// Visit every zone mutably while preserving `panel_pins` integrity afterwards.
    pub fn for_each_zone_mut(&mut self, mut f: impl FnMut(&mut RackZone)) {
        for zone in &mut self.zones {
            f(zone);
        }
        self.prune_invalid_pins();
    }

    /// Edit a specific `Sampler` module inside a zone with full post-edit validation.
    pub fn update_sampler<R>(
        &mut self,
        zone_id: u16,
        module_id: u16,
        f: impl FnOnce(&mut SamplerModule) -> R,
    ) -> Result<R> {
        self.try_edit_zone(zone_id, |z| z.update_sampler(module_id, f))
    }

    /// Rewrite sampler file paths across all zones (e.g. path relativization or rebasing).
    pub fn rewrite_sampler_paths(&mut self, mut f: impl FnMut(u16, u16, &mut Option<String>)) {
        for zone in &mut self.zones {
            let zone_id = zone.id;
            for module in &mut zone.modules {
                let mod_id = module.id;
                if let ModuleKind::Sampler(smp) = &mut module.kind {
                    f(zone_id, mod_id, &mut smp.path);
                }
            }
        }
    }

    /// Pin or reposition a validated quick-control on the performance panel.
    pub fn pin_control(&mut self, pin: PanelPin, index: Option<usize>) -> Result<()> {
        ensure!(
            self.contains_param(pin.target),
            "Panel pin '{}' references a missing zone, module, cable, or unsupported parameter",
            pin.display_label()
        );
        let mut clean = pin;
        clean.label = clean.label.trim().into();
        ensure!(
            clean.label.chars().count() <= 32 && !clean.label.chars().any(char::is_control),
            "Panel pin label must be <= 32 printable characters"
        );
        let mut next = self.panel_pins.clone();
        if let Some(existing) = next.iter().position(|p| p.target == clean.target) {
            next.remove(existing);
        }
        ensure!(
            next.len() < MAX_PANEL_PINS,
            "Rack already has the maximum {MAX_PANEL_PINS} panel pins"
        );
        match index {
            Some(at) => {
                ensure!(
                    at <= next.len(),
                    "Panel pin index {at} is out of range (0..={})",
                    next.len()
                );
                next.insert(at, clean);
            }
            None => next.push(clean),
        }
        self.panel_pins = next;
        Ok(())
    }

    pub fn unpin_control(&mut self, index: usize) -> Result<PanelPin> {
        ensure!(
            index < self.panel_pins.len(),
            "Panel pin index {index} is out of range"
        );
        Ok(self.panel_pins.remove(index))
    }

    pub fn set_panel_pins(&mut self, pins: Vec<PanelPin>) -> Result<()> {
        let mut candidate = self.clone();
        candidate.panel_pins = pins;
        candidate.validate()?;
        self.panel_pins = candidate.panel_pins;
        Ok(())
    }

    pub fn clear_panel_pins(&mut self) {
        self.panel_pins.clear();
    }

    /// Single-point-of-truth iterator yielding every `Sampler` module across every zone
    /// as `(zone_id, &RackZone, module_id, &SamplerModule)`.
    pub fn sampler_modules(
        &self,
    ) -> impl Iterator<Item = (u16, &RackZone, u16, &SamplerModule)> + '_ {
        self.zones.iter().flat_map(|zone| {
            zone.modules.iter().filter_map(move |m| match &m.kind {
                ModuleKind::Sampler(smp) => Some((zone.id, zone, m.id, smp)),
                _ => None,
            })
        })
    }

    pub fn has_samplers(&self) -> bool {
        self.sampler_modules().next().is_some()
    }

    /// True when the rack is a kit: either it has multiple pad zones each answering a single
    /// key (even without a `kit_name`), or it carries a `kit_name` with its single initial
    /// zone. A kit is played by fixed notes, so notes written for it are absolute by default.
    /// A multisample spreads its zones over key ranges and is played by pitch, so it is not
    /// a kit.
    pub fn is_kit(&self) -> bool {
        (self.zones.len() > 1
            && self
                .zones
                .iter()
                .all(|zone| zone.low_midi == zone.high_midi))
            || (!self.kit_name.is_empty() && self.zones.len() == 1)
    }

    /// The lowest key any zone answers, the first pad of a kit.
    pub fn lowest_key(&self) -> Option<u8> {
        self.zones.iter().map(|zone| zone.low_midi).min()
    }

    pub fn zone(&self, zone_id: u16) -> Option<&RackZone> {
        self.zones.iter().find(|z| z.id == zone_id)
    }

    pub fn zone_index(&self, zone_id: u16) -> Option<usize> {
        self.zones.iter().position(|z| z.id == zone_id)
    }

    /// True if any zone in this Rack currently has `solo == true`.
    #[inline]
    pub fn any_zone_solo(&self) -> bool {
        self.zones.iter().any(|z| z.solo)
    }

    /// Effective audibility of `zone` within this Rack (`solo` overrides `muted`).
    #[inline]
    pub fn zone_audible(&self, zone: &RackZone) -> bool {
        if self.any_zone_solo() {
            zone.solo
        } else {
            !zone.muted
        }
    }

    pub fn clamp_zone_index(&self, index: usize) -> usize {
        if self.zones.is_empty() {
            0
        } else {
            index.min(self.zones.len() - 1)
        }
    }

    fn parse_z_prefixed_zone_id(&self, trimmed: &str) -> Option<u16> {
        let rest = trimmed
            .strip_prefix('z')
            .or_else(|| trimmed.strip_prefix('Z'))?;
        if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id = rest.parse::<u16>().ok()?;
        if self.zone(id).is_some() {
            Some(id)
        } else {
            None
        }
    }

    fn find_zone_index_by_name(&self, trimmed: &str) -> Option<usize> {
        let norm_query = trimmed.to_ascii_lowercase().replace([' ', '-'], "_");
        if let Some(idx) = self.zones.iter().position(|z| {
            z.name.eq_ignore_ascii_case(trimmed)
                || z.name.to_ascii_lowercase().replace([' ', '-'], "_") == norm_query
        }) {
            return Some(idx);
        }
        let lower = trimmed.to_ascii_lowercase();
        self.zones
            .iter()
            .position(|z| z.name.to_ascii_lowercase().contains(&lower))
    }

    /// Parse an explicit numeric zone identifier (`z<id>` or bare `<id>`) that exists on this Rack.
    pub(crate) fn explicit_zone_id(&self, trimmed: &str) -> Option<u16> {
        if let Some(id) = self.parse_z_prefixed_zone_id(trimmed) {
            return Some(id);
        }
        if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
            let id = trimmed.parse::<u16>().ok()?;
            return self.zone(id).map(|_| id);
        }
        None
    }

    /// Resolve a zone token (`z1`, `1`, or case-insensitive zone name) into its stable `zone_id`.
    pub fn resolve_zone_id(&self, token: &str) -> Option<u16> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(id) = self.explicit_zone_id(trimmed) {
            return Some(id);
        }
        self.find_zone_index_by_name(trimmed)
            .map(|idx| self.zones[idx].id)
    }

    /// Find a zone's slice index by `z<id>`, stable `<zone_id>` (falling back to 1-based
    /// positional index if no zone bears that ID), or case-insensitive name.
    pub fn find_zone(&self, query: &str) -> Option<usize> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(id) = self.explicit_zone_id(trimmed) {
            return self.zone_index(id);
        }
        if trimmed.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = trimmed.parse::<usize>() {
                if n >= 1 && n <= self.zones.len() {
                    return Some(n - 1);
                }
            }
        }
        self.find_zone_index_by_name(trimmed)
    }

    /// True if `target` addresses a valid existing parameter/cable on this Rack
    /// (ignoring whether it is automatable).
    pub fn contains_param(&self, target: InstrumentParam) -> bool {
        match target {
            InstrumentParam::Rack { .. } => true,
            InstrumentParam::Zone { zone, .. } => self.zone(zone).is_some(),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self
                .zone(zone)
                .and_then(|z| z.module(module))
                .is_some_and(|m| m.kind.supports_param(param)),
            InstrumentParam::Cable { zone, cable } => {
                self.zone(zone).and_then(|z| z.cable(cable)).is_some()
            }
        }
    }

    /// True if `target` exists on this Rack AND is automatable (links/modulations/macros).
    pub fn supports_automatable_param(&self, target: InstrumentParam) -> bool {
        target.is_automatable() && self.contains_param(target)
    }

    /// Validate that `target` exists on this Rack and is automatable.
    pub fn validate_automatable_param(&self, target: InstrumentParam) -> Result<()> {
        match target {
            InstrumentParam::Rack { param } => {
                ensure!(
                    param.is_automatable(),
                    "Rack parameter {} cannot be linked or bound",
                    param.label()
                );
            }
            InstrumentParam::Zone { zone, param } => {
                let z = self
                    .zone(zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                ensure!(
                    param.is_automatable(),
                    "Zone '{}' parameter {} cannot be linked or bound",
                    z.name,
                    param.label()
                );
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                let z = self
                    .zone(zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let m = z.module(module).with_context(|| {
                    format!("Module m{module} does not exist in zone '{}'", z.name)
                })?;
                ensure!(
                    m.kind.supports_param(param),
                    "Module '{}' ({}) does not support parameter {}",
                    m.name,
                    m.kind.label(),
                    param.label()
                );
                ensure!(
                    param.is_automatable(),
                    "Module '{}' parameter {} cannot be linked or bound",
                    m.name,
                    param.label()
                );
            }
            InstrumentParam::Cable { zone, cable } => {
                let z = self
                    .zone(zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                ensure!(
                    z.cable(cable).is_some(),
                    "Cable c{cable} does not exist in zone '{}'",
                    z.name
                );
            }
        }
        Ok(())
    }

    /// Remove any `panel_pins` whose targets no longer exist on this Rack.
    pub fn prune_invalid_pins(&mut self) {
        let keep: Vec<bool> = self
            .panel_pins
            .iter()
            .map(|pin| self.contains_param(pin.target))
            .collect();
        let mut idx = 0usize;
        self.panel_pins.retain(|_| {
            let ok = keep[idx];
            idx += 1;
            ok
        });
    }

    /// Read any Rack/Zone/Module/Cable parameter in its native physical unit.
    pub fn read_param_native(&self, target: InstrumentParam) -> Option<f32> {
        match target {
            InstrumentParam::Rack { param } => Some(param.read_native(self)),
            InstrumentParam::Zone { zone, param } => Some(param.read_native(self.zone(zone)?)),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self.zone(zone)?.module(module)?.kind.read_native(param),
            InstrumentParam::Cable { zone, cable } => Some(self.zone(zone)?.cable(cable)?.amount),
        }
    }

    /// Write a validated native-unit value onto any Rack/Zone/Module/Cable parameter.
    pub fn write_param_native(&mut self, target: InstrumentParam, value: f32) -> Result<()> {
        match target {
            InstrumentParam::Rack { param } => param.write_native(self, value),
            InstrumentParam::Zone { zone, param } => {
                self.try_edit_zone(zone, |z| param.write_native(z, value))
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self.try_edit_zone(zone, |z| {
                z.update_module_kind(module, |kind| kind.write_native(param, value))?
            }),
            InstrumentParam::Cable { zone, cable } => {
                self.try_edit_zone(zone, |z| z.set_cable_amount(cable, value))
            }
        }
    }

    /// Read any Rack/Zone/Module/Cable parameter normalized onto `[0.0, 1.0]`.
    pub fn read_param_normalized(
        &self,
        target: InstrumentParam,
        total_frames: usize,
    ) -> Option<f32> {
        match target {
            InstrumentParam::Rack { param } => Some(param.read_normalized(self)),
            InstrumentParam::Zone { zone, param } => Some(param.read_normalized(self.zone(zone)?)),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self
                .zone(zone)?
                .module(module)?
                .kind
                .read_normalized(param, total_frames),
            InstrumentParam::Cable { zone, cable } => {
                let z = self.zone(zone)?;
                let c = z.cable(cable)?;
                let to_kind = z.module(c.to_module)?.kind.tag();
                Some(crate::rack::modules::normalize_cable_amount(
                    to_kind, c.to_port, c.amount,
                ))
            }
        }
    }

    /// Write a normalized `[0.0, 1.0]` value onto any Rack/Zone/Module/Cable parameter.
    pub fn write_param_normalized(
        &mut self,
        target: InstrumentParam,
        norm: f32,
        total_frames: usize,
    ) -> bool {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match target {
            InstrumentParam::Rack { param } => {
                param.write_normalized(self, n);
                true
            }
            InstrumentParam::Zone { zone, param } => self
                .edit_zone(zone, |z| param.write_normalized(z, n))
                .is_some(),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self
                .edit_zone(zone, |z| {
                    z.update_module_kind(module, |kind| {
                        kind.write_normalized(param, n, total_frames)
                    })
                    .unwrap_or(false)
                })
                .unwrap_or(false),
            InstrumentParam::Cable { zone, cable } => self
                .edit_zone(zone, |z| {
                    let Some((to_module, to_port)) =
                        z.cable(cable).map(|c| (c.to_module, c.to_port))
                    else {
                        return false;
                    };
                    let Some(to_kind) = z.module(to_module).map(|m| m.kind.tag()) else {
                        return false;
                    };
                    let val = crate::rack::modules::denormalize_cable_amount(to_kind, to_port, n);
                    z.set_cable_amount(cable, val).is_ok()
                })
                .unwrap_or(false),
        }
    }

    /// Format a parameter's current value in human-readable native units.
    pub fn format_param(&self, target: InstrumentParam, total_frames: usize) -> Option<String> {
        match target {
            InstrumentParam::Rack { param } => Some(param.format_native(param.read_native(self))),
            InstrumentParam::Zone { zone, param } => {
                let z = self.zone(zone)?;
                Some(param.format_native(param.read_native(z)))
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self
                .zone(zone)?
                .module(module)?
                .kind
                .format_param(param, total_frames),
            InstrumentParam::Cable { zone, cable } => {
                let z = self.zone(zone)?;
                let c = z.cable(cable)?;
                let to_kind = z.module(c.to_module)?.kind.tag();
                Some(format_cable_amount(to_kind, c.to_port, c.amount))
            }
        }
    }

    /// Format a normalized `0.0..=1.0` value for `target` in the context of this Rack.
    pub fn format_param_normalized(
        &self,
        target: InstrumentParam,
        norm: f32,
        total_frames: usize,
    ) -> String {
        match target {
            InstrumentParam::Rack { param } => param.format_normalized(norm),
            InstrumentParam::Zone { param, .. } => param.format_normalized(norm),
            InstrumentParam::Module { param, .. } => param.format_normalized(norm, total_frames),
            InstrumentParam::Cable { zone, cable } => {
                if let Some(z) = self.zone(zone) {
                    if let Some(c) = z.cable(cable) {
                        if let Some(m) = z.module(c.to_module) {
                            let native = crate::rack::modules::denormalize_cable_amount(
                                m.kind.tag(),
                                c.to_port,
                                norm,
                            );
                            return format_cable_amount(m.kind.tag(), c.to_port, native);
                        }
                    }
                }
                let amt = crate::rack::modules::denormalize_cable_amount(
                    ModuleKindTag::Vca,
                    InPort::In,
                    norm,
                );
                format_cable_amount(ModuleKindTag::Vca, InPort::In, amt)
            }
        }
    }

    /// Parse a user-supplied native-unit string for `target` on this Rack.
    pub fn parse_param_value_native(&self, target: InstrumentParam, input: &str) -> Result<f32> {
        match target {
            InstrumentParam::Rack { param } => param.parse_value_native(input),
            InstrumentParam::Zone { param, .. } => param.parse_value_native(input),
            InstrumentParam::Module { param, .. } => param.parse_value_native(input),
            InstrumentParam::Cable { zone, cable } => {
                let z = self
                    .zone(zone)
                    .with_context(|| format!("Zone z{zone} does not exist"))?;
                let c = z
                    .cable(cable)
                    .with_context(|| format!("Cable c{cable} does not exist"))?;
                let to_kind = z
                    .module(c.to_module)
                    .context("Cable target module is missing")?
                    .kind
                    .tag();
                parse_cable_amount(to_kind, c.to_port, input)
            }
        }
    }

    /// Nudge any Rack/Zone/Module/Cable parameter in place and return its new native value.
    pub fn nudge_param(
        &mut self,
        target: InstrumentParam,
        dir: i8,
        coarse: bool,
        total_frames: usize,
    ) -> Result<f32> {
        match target {
            InstrumentParam::Rack { param } => {
                let next = param.nudge_native(param.read_native(self), dir, coarse);
                param.write_native(self, next)?;
                Ok(next)
            }
            InstrumentParam::Zone { zone, param } => self.try_edit_zone(zone, |z| {
                let next = param.nudge_native(param.read_native(z), dir, coarse);
                param.write_native(z, next)?;
                Ok(next)
            }),
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => self.try_edit_zone(zone, |z| {
                z.update_module_kind(module, |kind| {
                    kind.nudge_param(param, dir, coarse, total_frames)
                })?
            }),
            InstrumentParam::Cable { zone, cable } => self.try_edit_zone(zone, |z| {
                let (to_module, to_port, current) = {
                    let c = z
                        .cable(cable)
                        .with_context(|| format!("Cable c{cable} does not exist"))?;
                    (c.to_module, c.to_port, c.amount)
                };
                let to_kind = z
                    .module(to_module)
                    .context("Cable target module is missing")?
                    .kind
                    .tag();
                let next = nudge_cable_amount(to_kind, to_port, current, dir, coarse);
                z.set_cable_amount(cable, next)?;
                Ok(next)
            }),
        }
    }

    pub fn descriptors(&self) -> Vec<ParamDescriptor> {
        RackParam::ALL
            .into_iter()
            .map(|p| ParamDescriptor {
                id: p.id(),
                module: p.module(),
                name: p.label(),
                display: p.format_native(p.read_native(self)),
                normalized: p.read_normalized(self),
            })
            .collect()
    }

    /// Build a multi-sampled `RackPatch` from decoded `(name, rel_path, meta, frames)` entries,
    /// preserving RIFF `smpl`/`inst` bounds and auto-splitting pitched roots across `0..=127`.
    pub fn from_multisample_entries(
        entries: &[(String, String, SampleMetadata, usize)],
    ) -> Result<Self> {
        ensure!(
            !entries.is_empty(),
            "Cannot build Rack from an empty sample list"
        );
        struct ResolvedEntry<'a> {
            name: &'a str,
            rel_path: &'a str,
            meta: SampleMetadata,
            frames: usize,
            root_midi: u8,
            has_pitch: bool,
            has_inst_key_bounds: bool,
            orig_idx: usize,
        }
        let mut resolved: Vec<ResolvedEntry<'_>> = entries
            .iter()
            .enumerate()
            .map(|(orig_idx, (name, rel_path, meta, frames))| {
                let (root_midi, has_pitch) = if meta.has_root {
                    (meta.root_midi.min(127), true)
                } else if let Some(parsed) =
                    parse_filename_midi(name).or_else(|| parse_filename_midi(rel_path))
                {
                    (parsed.min(127), true)
                } else {
                    (0, false)
                };
                let has_inst_key_bounds = matches!(
                    (meta.low_midi, meta.high_midi),
                    (Some(lo), Some(hi)) if lo <= hi && hi <= 127
                );
                ResolvedEntry {
                    name: name.as_str(),
                    rel_path: rel_path.as_str(),
                    meta: meta.clone(),
                    frames: *frames,
                    root_midi,
                    has_pitch,
                    has_inst_key_bounds,
                    orig_idx,
                }
            })
            .collect();

        let any_pitched = resolved.iter().any(|e| e.has_pitch);
        if any_pitched {
            let mut next_fallback = 60u8;
            for entry in &mut resolved {
                if !entry.has_pitch {
                    entry.root_midi = next_fallback;
                    next_fallback = next_fallback.saturating_add(1).min(127);
                }
            }
            resolved.sort_by(|a, b| {
                a.root_midi
                    .cmp(&b.root_midi)
                    .then_with(|| {
                        a.meta
                            .low_vel
                            .unwrap_or(0)
                            .cmp(&b.meta.low_vel.unwrap_or(0))
                    })
                    .then_with(|| a.name.cmp(b.name))
                    .then_with(|| a.orig_idx.cmp(&b.orig_idx))
            });
        } else {
            for (i, entry) in resolved.iter_mut().enumerate() {
                entry.root_midi = (36usize + i).min(127) as u8;
            }
        }

        let selected: Vec<ResolvedEntry<'_>> = if resolved.len() > MAX_ZONES {
            if any_pitched {
                let total = resolved.len();
                let mut picked = Vec::with_capacity(MAX_ZONES);
                let mut indices = Vec::with_capacity(MAX_ZONES);
                for i in 0..MAX_ZONES {
                    indices.push(i * (total - 1) / (MAX_ZONES - 1));
                }
                for (pos, entry) in resolved.into_iter().enumerate() {
                    if indices.binary_search(&pos).is_ok() {
                        picked.push(entry);
                    }
                }
                picked
            } else {
                resolved.into_iter().take(MAX_ZONES).collect()
            }
        } else {
            resolved
        };

        let mut unique_roots: Vec<u8> = selected
            .iter()
            .filter(|e| any_pitched && !e.has_inst_key_bounds)
            .map(|e| e.root_midi)
            .collect();
        unique_roots.sort_unstable();
        unique_roots.dedup();

        let mut used_names: Vec<String> = Vec::with_capacity(selected.len());
        let mut zones = Vec::with_capacity(selected.len());
        for (i, entry) in selected.into_iter().enumerate() {
            let zone_id = (i + 1) as u16;
            let zone_name =
                unique_zone_name(entry.name, format!("Zone {zone_id}"), &mut used_names);

            let mut zone = RackZone::from_sample_metadata(
                zone_id,
                zone_name,
                entry.rel_path,
                &entry.meta,
                entry.frames,
                entry.root_midi,
            );
            if any_pitched && !entry.has_inst_key_bounds && !unique_roots.is_empty() {
                if let Ok(r_idx) = unique_roots.binary_search(&entry.root_midi) {
                    let lo = if r_idx == 0 {
                        0
                    } else {
                        ((u16::from(unique_roots[r_idx - 1]) + u16::from(unique_roots[r_idx])) / 2
                            + 1)
                        .min(127) as u8
                    };
                    let hi = if r_idx + 1 == unique_roots.len() {
                        127
                    } else {
                        ((u16::from(unique_roots[r_idx]) + u16::from(unique_roots[r_idx + 1])) / 2)
                            .min(127) as u8
                    };
                    zone.set_midi_bounds(lo, hi, Some(entry.root_midi));
                }
            }
            zones.push(zone);
        }

        let patch = Self {
            kit_name: String::new(),
            zones,
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: default_cutoff(),
            resonance: 0.0,
            panel_pins: Vec::new(),
        };
        patch.validate()?;
        Ok(patch)
    }

    /// Convert a sliced `SamplerModule` into a chromatic multi-zone Rack drum kit starting at
    /// C2 (MIDI 36), mapping each slice region (`[start, end)`) to its own fixed-pitch zone
    /// with optional choke group (capped to `MAX_ZONES = 32` pads).
    pub fn from_sample_slices(
        source_name: &str,
        source: &SamplerModule,
        frames: usize,
        choke_group: Option<u8>,
    ) -> Result<Self> {
        ensure!(
            source.path.is_some() && frames > 0,
            "Cannot slice to Rack kit without a loaded sample"
        );
        let regions = source.kit_markers(frames)?;
        let pad_count = regions.clone().count();
        let choke = choke_group.map(|g| g.clamp(1, MAX_CHOKE_GROUPS));
        let mut used_names: Vec<String> = Vec::with_capacity(pad_count);
        let mut zones = Vec::with_capacity(pad_count);

        for (i, marker) in regions.enumerate() {
            let crate::sample::SliceMarker {
                start_frame: r_start,
                end_frame: r_end,
                label,
                ..
            } = marker;
            let zone_id = (i + 1) as u16;
            let midi = (36usize + i).min(127) as u8;
            let zone_name = unique_zone_name(
                label.unwrap_or(""),
                format!("Slice {:02}", i + 1),
                &mut used_names,
            );

            let mut zone = RackZone::blank_sample(zone_id, zone_name);
            zone.low_midi = midi;
            zone.high_midi = midi;
            zone.root_midi = midi;
            zone.choke_group = choke;
            zone.voice.pitch_tracking = PitchTracking::Fixed;
            if let Some(ModuleKind::Sampler(smp)) = zone.modules.first_mut().map(|m| &mut m.kind) {
                smp.path = source.path.clone();
                smp.root_midi = midi;
                smp.coarse_semitones = source.coarse_semitones;
                smp.fine_cents = source.fine_cents;
                smp.sample_start = r_start;
                smp.sample_end = r_end;
                smp.loop_mode = cadence_dsp::sampler_voice::SampleLoopMode::Off;
                smp.loop_start = r_start;
                smp.loop_end = r_end;
                smp.one_shot = true;
                smp.level = source.level;
                smp.slices.clear();
            }
            zones.push(zone);
        }

        let clean_source = crate::sample::sanitize_printable_label(source_name, 60);
        let kit_name = if clean_source.is_empty() {
            "Sliced Kit".into()
        } else {
            format!("{clean_source} Kit")
        };
        let patch = Self {
            kit_name,
            zones,
            gain_db: 0.0,
            pan: 0.0,
            tune_semitones: 0.0,
            cutoff_hz: default_cutoff(),
            resonance: 0.0,
            panel_pins: Vec::new(),
        };
        patch.validate()?;
        Ok(patch)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.kit_name.chars().count() <= 64 && !self.kit_name.chars().any(char::is_control),
            "Rack kit_name must be <= 64 printable characters"
        );
        ensure!(
            !self.zones.is_empty() && self.zones.len() <= MAX_ZONES,
            "Rack must have 1..={MAX_ZONES} zones"
        );
        for param in RackParam::ALL {
            let v = param.read_native(self);
            let (lo, hi) = param.range();
            ensure!(
                v.is_finite() && (lo..=hi).contains(&v),
                "Rack {} must be finite and within {lo}..={hi}",
                param.label()
            );
        }
        let mut zone_ids = HashSet::with_capacity(self.zones.len());
        for zone in &self.zones {
            zone.validate()?;
            ensure!(
                zone_ids.insert(zone.id),
                "Rack has duplicate zone ID {}",
                zone.id
            );
        }
        ensure!(
            self.panel_pins.len() <= MAX_PANEL_PINS,
            "Rack exceeds maximum of {MAX_PANEL_PINS} panel pins"
        );
        let mut seen_pins = HashSet::with_capacity(self.panel_pins.len());
        for pin in &self.panel_pins {
            ensure!(
                pin.label.chars().count() <= 32 && !pin.label.chars().any(char::is_control),
                "Panel pin label must be <= 32 printable characters"
            );
            ensure!(
                self.contains_param(pin.target),
                "Panel pin '{}' references a missing zone, module, cable, or unsupported parameter",
                pin.display_label()
            );
            if !seen_pins.insert(pin.target) {
                bail!("Duplicate panel pin for the same target");
            }
        }
        Ok(())
    }
}

fn unique_zone_name(raw: &str, fallback: String, used: &mut Vec<String>) -> String {
    let cleaned = crate::sample::sanitize_printable_label(raw, 32);
    let base = if cleaned.is_empty() {
        fallback
    } else {
        cleaned
    };
    let mut zone_name = base.clone();
    let mut suffix = 2usize;
    while used
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&zone_name))
    {
        let tag = format!(" {suffix}");
        let max_base = 32usize.saturating_sub(tag.len());
        let prefix: String = base.chars().take(max_base).collect();
        zone_name = format!("{}{tag}", prefix.trim_end());
        suffix += 1;
    }
    used.push(zone_name.clone());
    zone_name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad_zone(id: u16, name: &str, midi: u8) -> RackZone {
        let mut zone = RackZone::blank_sample(id, name);
        zone.low_midi = midi;
        zone.high_midi = midi;
        zone.root_midi = midi;
        zone
    }

    #[test]
    fn rack_is_kit_detects_single_key_pad_kits_with_or_without_kit_name() {
        let unnamed_pad_kit = RackPatch {
            kit_name: String::new(),
            zones: vec![pad_zone(1, "Kick", 36), pad_zone(2, "Snare", 38)],
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        };
        assert!(
            unnamed_pad_kit.is_kit(),
            "multi-zone single-key pad rack must be detected as a kit even with empty kit_name"
        );

        let named_pad_kit = RackPatch {
            kit_name: "TR-909".into(),
            zones: vec![pad_zone(1, "Kick", 36), pad_zone(2, "Snare", 38)],
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        };
        assert!(named_pad_kit.is_kit());

        let blank_named_kit = RackPatch {
            kit_name: "Blank Kit".into(),
            zones: vec![RackZone::blank_sample(1, "Pad 1")],
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        };
        assert!(blank_named_kit.is_kit());

        assert!(!RackPatch::default_synth().is_kit());
        assert!(!RackPatch::default_sampler().is_kit());

        // Multi-zone pitched multisample spans key ranges -> never treated as a fixed-key kit.
        let mut low = RackZone::blank_sample(1, "Low");
        low.low_midi = 0;
        low.high_midi = 59;
        low.root_midi = 48;
        let mut high = RackZone::blank_sample(2, "High");
        high.low_midi = 60;
        high.high_midi = 127;
        high.root_midi = 72;
        let multisample = RackPatch {
            kit_name: "Grand Piano".into(),
            zones: vec![low, high],
            panel_pins: Vec::new(),
            ..RackPatch::default_synth()
        };
        assert!(!multisample.is_kit());

        assert!(RackPatch::from_zones("Empty", Vec::new()).is_err());
    }
}

crate::describe_choice! {
    cadence_dsp::env::EnvMode {
        Adsr => ("adsr", "ADSR", ["0"]),
        HoldDecay => ("hold_decay", "Hold-Decay", ["1", "holddecay", "hd", "hold", "decay", "perc"]),
    }
}
