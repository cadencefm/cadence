//! The 11 orthogonal Eurorack modules (`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`,
//! `Filter`, `Vca`, `Drive`, `LoFi`, `Resonator`, `Out`), port compatibility, and cable attenuverter SPOTs.

use crate::rack::params::{ModuleParam, LFO_DIVISIONS};
use crate::rack::types::{InPort, LfoShape, PitchTracking, Unit};
use crate::sample::{
    normalize_slices, parse_filename_midi, SampleData, SampleMetadata, SampleSlice,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_dsp::env::TriggerMode;
use cadence_dsp::env::{EnvMode, ModularEnvParams};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::SampleLoopMode;
use cadence_dsp::saturate::{DriveMode, DrivePatch};
use cadence_dsp::slice::MAX_SAMPLE_SLICES;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::units::ParamDescriptor;

cadence_notation::define_choice_enum! {
    /// Discriminant tag for the 11 modular Eurorack [`ModuleKind`] variants.
    pub enum ModuleKindTag {
        Vco => ("vco", "VCO", ["osc", "oscillator"]),
        Sampler => ("sampler", "Sampler", ["smp", "sample"]),
        Noise => ("noise", "Noise", ["noi"]),
        Env => ("env", "Env", ["envelope", "adsr"]),
        Lfo => ("lfo", "LFO"),
        Filter => ("filter", "Filter", ["flt", "vcf"]),
        Vca => ("vca", "VCA", ["amp", "ring", "ringmod"]),
        Drive => ("drive", "Drive", ["drv", "sat", "saturator", "dist", "fold"]),
        LoFi => ("lofi", "Lo-Fi", ["lo_fi", "lfi", "crush", "bitcrush", "bitcrusher"]),
        Resonator => ("resonator", "Resonator", ["res", "modal", "rings", "plate"]),
        Out => ("out", "Out", ["output"]),
    }
}

impl ModuleKindTag {
    /// All module kinds a user can freely add to a zone (`Out` is singular per zone).
    pub const ADDABLE: &'static [Self] = &[
        Self::Vco,
        Self::Sampler,
        Self::Noise,
        Self::Env,
        Self::Lfo,
        Self::Filter,
        Self::Vca,
        Self::Drive,
        Self::LoFi,
        Self::Resonator,
    ];

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Vco => "VCO",
            Self::Sampler => "SMP",
            Self::Noise => "NOISE",
            Self::Env => "ENV",
            Self::Lfo => "LFO",
            Self::Filter => "FLT",
            Self::Vca => "VCA",
            Self::Drive => "DRV",
            Self::LoFi => "LOFI",
            Self::Resonator => "RES",
            Self::Out => "OUT",
        }
    }

    pub fn default_name(self) -> &'static str {
        self.label()
    }

    /// True for inline audio processors (`Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`) that
    /// pass their summed `InPort::In` audio straight through when bypassed. Sources and
    /// modulators (`Vco`, `Sampler`, `Noise`, `Env`, `Lfo`) output silence (`0.0`) when bypassed.
    #[inline]
    pub const fn is_audio_processor(self) -> bool {
        matches!(
            self,
            Self::Filter | Self::Drive | Self::LoFi | Self::Resonator | Self::Vca
        )
    }

    /// True for every module kind except the zone's mandatory terminal `Out` module.
    #[inline]
    pub const fn is_bypassable(self) -> bool {
        !matches!(self, Self::Out)
    }

    /// Semantic Patchbay column (`0=SOURCES`, `1=MODULATORS`, `2=PROCESSORS`, `3=VCA/OUT`).
    pub const fn column(self) -> u8 {
        match self {
            Self::Vco | Self::Sampler | Self::Noise => 0,
            Self::Env | Self::Lfo => 1,
            Self::Filter | Self::Drive | Self::LoFi | Self::Resonator => 2,
            Self::Vca | Self::Out => 3,
        }
    }

    /// Whether this module kind produces a patchable `OutPort::Out` signal.
    pub const fn has_output(self) -> bool {
        !matches!(self, Self::Out)
    }

    /// Supported input ports for this module kind (SPOT for validation, Patchbay UI, and `:patch`).
    pub const fn in_ports(self) -> &'static [InPort] {
        match self {
            Self::Vco => &[InPort::PitchCv, InPort::FmIn, InPort::PwCv],
            Self::Sampler => &[InPort::PitchCv, InPort::TrigIn],
            Self::Noise | Self::Lfo => &[],
            Self::Env => &[InPort::TrigIn],
            Self::Filter | Self::Vca | Self::Drive | Self::Out => &[InPort::In, InPort::Cv],
            Self::LoFi => &[InPort::In],
            Self::Resonator => &[InPort::In, InPort::PitchCv, InPort::Cv],
        }
    }

    pub fn accepts_in_port(self, port: InPort) -> bool {
        self.in_ports().contains(&port)
    }

    /// Default target input port when `:patch <from> <to>` omits an explicit `.port`.
    pub fn default_in_port(self, from_kind: ModuleKindTag) -> Option<InPort> {
        let is_mod = matches!(from_kind, Self::Env | Self::Lfo);
        let ports = self.in_ports();
        if is_mod {
            for preferred in [InPort::Cv, InPort::PitchCv, InPort::TrigIn, InPort::PwCv] {
                if ports.contains(&preferred) {
                    return Some(preferred);
                }
            }
        } else {
            for preferred in [InPort::In, InPort::FmIn, InPort::Cv, InPort::PitchCv] {
                if ports.contains(&preferred) {
                    return Some(preferred);
                }
            }
        }
        ports.first().copied()
    }

    /// Ordered faceplate parameters owned by this module kind.
    pub const fn params(self) -> &'static [ModuleParam] {
        match self {
            Self::Vco => &[
                ModuleParam::Waveform,
                ModuleParam::Tune,
                ModuleParam::Fine,
                ModuleParam::PulseWidth,
                ModuleParam::Phase,
                ModuleParam::Level,
                ModuleParam::VcoPitchTrack,
                ModuleParam::FixedHz,
                ModuleParam::UnisonVoices,
                ModuleParam::UnisonDetune,
                ModuleParam::UnisonWidth,
            ],
            Self::Sampler => &[
                ModuleParam::RootMidi,
                ModuleParam::CoarseTune,
                ModuleParam::Fine,
                ModuleParam::SampleStart,
                ModuleParam::SampleEnd,
                ModuleParam::LoopMode,
                ModuleParam::LoopStart,
                ModuleParam::LoopEnd,
                ModuleParam::LoopXfade,
                ModuleParam::OneShot,
                ModuleParam::Level,
            ],
            Self::Noise => &[
                ModuleParam::NoiseColor,
                ModuleParam::HighpassHz,
                ModuleParam::LowpassHz,
                ModuleParam::Level,
            ],
            Self::Env => &[
                ModuleParam::EnvMode,
                ModuleParam::Attack,
                ModuleParam::Hold,
                ModuleParam::Decay,
                ModuleParam::Sustain,
                ModuleParam::Release,
                ModuleParam::TriggerMode,
                ModuleParam::DelayMs,
                ModuleParam::Bursts,
                ModuleParam::BurstSpacingMs,
            ],
            Self::Lfo => &[
                ModuleParam::LfoShape,
                ModuleParam::LfoRate,
                ModuleParam::LfoSync,
                ModuleParam::LfoDivision,
                ModuleParam::LfoRetrigger,
                ModuleParam::LfoBipolar,
            ],
            Self::Filter => &[
                ModuleParam::FilterMode,
                ModuleParam::Cutoff,
                ModuleParam::Resonance,
                ModuleParam::Drive,
                ModuleParam::KeyTrack,
                ModuleParam::VelAmount,
                ModuleParam::Mix,
            ],
            Self::Vca => &[ModuleParam::VcaGain, ModuleParam::VcaBias],
            Self::Drive => &[
                ModuleParam::DriveMode,
                ModuleParam::Drive,
                ModuleParam::Asymmetry,
                ModuleParam::ToneHz,
                ModuleParam::OutputDb,
                ModuleParam::Mix,
            ],
            Self::LoFi => &[
                ModuleParam::Bits,
                ModuleParam::SampleRateHz,
                ModuleParam::Mix,
            ],
            Self::Resonator => &[
                ModuleParam::ResonatorMode,
                ModuleParam::VcoPitchTrack,
                ModuleParam::Tune,
                ModuleParam::Fine,
                ModuleParam::FixedHz,
                ModuleParam::Structure,
                ModuleParam::ResonatorDecay,
                ModuleParam::Brightness,
                ModuleParam::Position,
                ModuleParam::Mix,
            ],
            Self::Out => &[ModuleParam::GainDb, ModuleParam::Pan, ModuleParam::Spread],
        }
    }

    pub fn default_kind(self) -> ModuleKind {
        match self {
            Self::Vco => ModuleKind::Vco(VcoModule::default()),
            Self::Sampler => ModuleKind::Sampler(SamplerModule::default()),
            Self::Noise => ModuleKind::Noise(NoiseModule::default()),
            Self::Env => ModuleKind::Env(EnvModule::default()),
            Self::Lfo => ModuleKind::Lfo(LfoModule::default()),
            Self::Filter => ModuleKind::Filter(FilterModule::default()),
            Self::Vca => ModuleKind::Vca(VcaModule::default()),
            Self::Drive => ModuleKind::Drive(DriveModule::default()),
            Self::LoFi => ModuleKind::LoFi(LoFiModule::default()),
            Self::Resonator => ModuleKind::Resonator(ResonatorModule::default()),
            Self::Out => ModuleKind::Out(OutModule::default()),
        }
    }
}

/// Bandlimited PolyBLEP/PolyBLAMP VCO with unison (1..=7), optional fixed-frequency mode,
/// start phase, through-zero linear FM (`FmIn`), pitch CV (`PitchCv`), and PWM (`PwCv`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VcoModule {
    pub waveform: Waveform,
    pub tune_semitones: f32,
    pub fine_cents: f32,
    pub pulse_width: f32,
    pub phase_deg: f32,
    pub level: f32,
    pub pitch_tracking: PitchTracking,
    pub fixed_hz: f32,
    pub unison_voices: u8,
    pub unison_detune_cents: f32,
    pub unison_width: f32,
}

impl Default for VcoModule {
    fn default() -> Self {
        Self {
            waveform: Waveform::Saw,
            tune_semitones: 0.0,
            fine_cents: 0.0,
            pulse_width: 0.5,
            phase_deg: 0.0,
            level: 0.75,
            pitch_tracking: PitchTracking::Chromatic,
            fixed_hz: 440.0,
            unison_voices: 1,
            unison_detune_cents: 12.0,
            unison_width: 0.7,
        }
    }
}

/// Stack-only `Copy` snapshot of [`SamplerModule`] synthesis parameters
/// (omits `path: Option<String>` so real-time voice setup never touches the heap).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerParams {
    pub root_midi: u8,
    pub coarse_semitones: i16,
    pub fine_cents: f32,
    pub sample_start: usize,
    /// `0` means play to the end of the loaded sample.
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
    pub one_shot: bool,
    pub level: f32,
}

impl Default for SamplerParams {
    fn default() -> Self {
        Self {
            root_midi: 60,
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
        }
    }
}

/// Current frame and legal edits for one side of a half-open sample or loop interval.
struct FrameControl {
    position: usize,
    min: usize,
    max: usize,
}

impl SamplerParams {
    /// Extract stack-only `Copy` synthesis parameters from a [`SamplerModule`].
    #[inline]
    pub const fn from_module(m: &SamplerModule) -> Self {
        m.params()
    }

    /// Playback window and loop configuration for [`cadence_dsp::sampler_voice::SamplerCursor`].
    #[inline]
    pub const fn region(self) -> cadence_dsp::sampler_voice::SamplerRegion {
        cadence_dsp::sampler_voice::SamplerRegion {
            sample_start: self.sample_start,
            sample_end: self.sample_end,
            loop_mode: self.loop_mode,
            loop_start: self.loop_start,
            loop_end: self.loop_end,
            loop_xfade_ms: self.loop_xfade_ms,
        }
    }

    /// A relinked sample can be shorter than the stored region. The control
    /// scale must still reach both authored endpoints.
    fn frame_scale(self, total_frames: usize) -> usize {
        total_frames.max(self.sample_end).max(self.loop_end)
    }

    fn frame_control(
        self,
        param: ModuleParam,
        frames: usize,
        max_end: usize,
    ) -> Option<FrameControl> {
        let end_frame = |frame| if frame == 0 { frames } else { frame };
        let start = |first, end| FrameControl {
            position: first,
            min: 0,
            max: end_frame(end).saturating_sub(1),
        };
        let end = |first: usize, end| {
            let min = first.saturating_add(1);
            FrameControl {
                position: end_frame(end),
                min,
                max: max_end.max(min),
            }
        };
        Some(match param {
            ModuleParam::SampleStart => start(self.sample_start, self.sample_end),
            ModuleParam::SampleEnd => end(self.sample_start, self.sample_end),
            ModuleParam::LoopStart => start(self.loop_start, self.loop_end),
            ModuleParam::LoopEnd => end(self.loop_start, self.loop_end),
            _ => return None,
        })
    }

    pub fn read_normalized(self, param: ModuleParam, total_frames: usize) -> Option<f32> {
        if let Some(frame) = self.frame_control(param, total_frames, total_frames) {
            if total_frames == 0 {
                return None;
            }
            return param
                .normalize_with_frames(frame.position as f32, self.frame_scale(total_frames));
        }
        param.normalize_with_frames(self.read_native(param)?, total_frames)
    }

    pub fn format_param(self, param: ModuleParam, total_frames: usize) -> Option<String> {
        if let Some(frame) = self.frame_control(param, total_frames, total_frames) {
            return Some(frame.position.to_string());
        }
        Some(param.format_native(self.read_native(param)?, total_frames))
    }

    #[inline]
    pub fn read_native(self, param: ModuleParam) -> Option<f32> {
        match param {
            ModuleParam::RootMidi => Some(f32::from(self.root_midi)),
            ModuleParam::CoarseTune => Some(f32::from(self.coarse_semitones)),
            ModuleParam::Fine => Some(self.fine_cents),
            ModuleParam::SampleStart => Some(self.sample_start as f32),
            ModuleParam::SampleEnd => Some(self.sample_end as f32),
            ModuleParam::LoopMode => Some(self.loop_mode.to_index() as f32),
            ModuleParam::LoopStart => Some(self.loop_start as f32),
            ModuleParam::LoopEnd => Some(self.loop_end as f32),
            ModuleParam::LoopXfade => Some(self.loop_xfade_ms),
            ModuleParam::OneShot => Some(if self.one_shot { 1.0 } else { 0.0 }),
            ModuleParam::Level => Some(self.level),
            _ => None,
        }
    }

    pub fn write_native(&mut self, param: ModuleParam, value: f32) -> Result<()> {
        ensure!(
            ModuleKindTag::Sampler.params().contains(&param),
            "{} module does not support parameter {}",
            ModuleKindTag::Sampler.label(),
            param.label()
        );
        param.validate_native(value)?;
        match param {
            ModuleParam::RootMidi => self.root_midi = value.round() as u8,
            ModuleParam::CoarseTune => self.coarse_semitones = value.round() as i16,
            ModuleParam::Fine => self.fine_cents = value,
            ModuleParam::SampleStart
            | ModuleParam::SampleEnd
            | ModuleParam::LoopStart
            | ModuleParam::LoopEnd => {
                self.set_frame(param, value.round() as usize);
            }
            ModuleParam::LoopMode => {
                self.loop_mode = SampleLoopMode::from_index(value.round().max(0.0) as usize)
            }
            ModuleParam::LoopXfade => self.loop_xfade_ms = value,
            ModuleParam::OneShot => self.one_shot = value >= 0.5,
            ModuleParam::Level => self.level = value,
            _ => bail!("Unsupported module parameter"),
        }
        Ok(())
    }

    pub fn write_normalized(&mut self, param: ModuleParam, norm: f32, total_frames: usize) -> bool {
        if !ModuleKindTag::Sampler.params().contains(&param) {
            return false;
        }
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some(control) = self.frame_control(param, total_frames, usize::MAX) {
            if total_frames == 0 {
                return false;
            }
            let frame = param.denormalize(n, self.frame_scale(total_frames)) as usize;
            return self.set_frame(param, frame.clamp(control.min, control.max));
        }
        self.write_native(param, param.denormalize(n, total_frames))
            .is_ok()
    }

    /// Apply simultaneous marker changes to a decoded sample. A native pin
    /// never travels through a normalized float. Unassigned modules keep their
    /// original window, including the zero end-of-sample sentinel.
    pub fn apply_frame_controls(&mut self, controls: FrameControls, frames: usize) {
        if frames == 0 {
            return;
        }
        let scale = self.frame_scale(frames);
        let frame = |param: ModuleParam| match controls.get(param) {
            FrameValue::Written => None,
            FrameValue::Native(n) => Some(n),
            FrameValue::Normalized(value) => Some(param.denormalize(value, scale) as usize),
        };
        let pair = |start: &mut usize, end: &mut usize, left, right| {
            let first = frame(left);
            let last = frame(right).map(|n| {
                if n == 0 && controls.get(right) == FrameValue::Native(0) {
                    frames
                } else {
                    n.clamp(1, frames)
                }
            });
            if let Some(n) = first {
                let limit = last.unwrap_or_else(|| {
                    if *end == 0 {
                        frames
                    } else {
                        (*end).min(frames)
                    }
                });
                *start = n.min(limit.saturating_sub(1));
            }
            if let Some(n) = last {
                *end = n.max((*start).saturating_add(1)).min(frames);
            }
        };
        pair(
            &mut self.sample_start,
            &mut self.sample_end,
            ModuleParam::SampleStart,
            ModuleParam::SampleEnd,
        );
        pair(
            &mut self.loop_start,
            &mut self.loop_end,
            ModuleParam::LoopStart,
            ModuleParam::LoopEnd,
        );
    }

    /// Current effective frame in the module's native and display units.
    pub fn frame_readout(self, param: ModuleParam, frames: usize) -> Option<(usize, f32)> {
        let frame = self.frame_control(param, frames, frames)?;
        Some((frame.position, self.read_normalized(param, frames)?))
    }

    fn set_frame(&mut self, param: ModuleParam, frame: usize) -> bool {
        match param {
            ModuleParam::SampleStart => self.sample_start = frame,
            ModuleParam::SampleEnd => self.sample_end = frame,
            ModuleParam::LoopStart => self.loop_start = frame,
            ModuleParam::LoopEnd => self.loop_end = frame,
            _ => return false,
        }
        true
    }

    /// A looping voice needs a sustained gate and a playable loop window.
    pub fn set_loop_mode(&mut self, mode: SampleLoopMode, total_frames: usize) {
        self.loop_mode = mode;
        if mode != SampleLoopMode::Off {
            self.one_shot = false;
            if self.loop_end <= self.loop_start && total_frames > 1 {
                self.loop_end = total_frames;
            }
        }
    }

    /// Emit only values changed by a loop-mode gesture. A neighboring edit
    /// in the same transaction can independently adjust another sampler field.
    pub fn loop_mode_changes(
        mut self,
        value: f32,
        total_frames: usize,
    ) -> Result<impl Iterator<Item = (ModuleParam, f32)>> {
        let before = self;
        self.write_native(ModuleParam::LoopMode, value)?;
        self.set_loop_mode(self.loop_mode, total_frames);

        // The end-of-sample sentinel is exact even for lengths that a native
        // f32 parameter would round to a neighboring frame.
        if self.loop_end != before.loop_end && self.loop_end as f32 as usize != self.loop_end {
            self.loop_end = 0;
        }
        Ok([
            ModuleParam::LoopMode,
            ModuleParam::OneShot,
            ModuleParam::LoopEnd,
        ]
        .into_iter()
        .filter_map(move |param| {
            let native = self.read_native(param)?;
            (Some(native) != before.read_native(param)).then_some((param, native))
        }))
    }

    pub fn nudge_param(
        &mut self,
        param: ModuleParam,
        dir: i8,
        coarse: bool,
        total_frames: usize,
    ) -> Result<f32> {
        let cap = total_frames.max(1);
        if param == ModuleParam::LoopMode {
            self.set_loop_mode(self.loop_mode.cycle(i32::from(dir)), total_frames);
        } else if let Some(control) = self.frame_control(param, cap, cap) {
            let step = if coarse {
                (cap / 25).max(64)
            } else {
                (cap / 250).max(8)
            };
            let next = if dir > 0 {
                control.position.saturating_add(step).min(control.max)
            } else if dir < 0 {
                control.position.saturating_sub(step).max(control.min)
            } else {
                return self.read_native(param).context("Sampler frame missing");
            };
            self.set_frame(param, next);
        } else {
            let current = self
                .read_native(param)
                .context("Sampler parameter missing")?;
            self.write_native(param, param.nudge_native(current, dir, coarse))?;
        }
        self.read_native(param).context("Sampler parameter missing")
    }
}

/// First-class modular stereo sample player accepting audio-rate `PitchCv` and external `TrigIn`.
#[derive(Clone, Debug, PartialEq)]
pub struct SamplerModule {
    pub path: Option<String>,
    pub root_midi: u8,
    pub coarse_semitones: i16,
    pub fine_cents: f32,
    pub sample_start: usize,
    /// `0` means play to the end of the loaded sample.
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub loop_xfade_ms: f32,
    pub one_shot: bool,
    pub level: f32,
    /// Optional slice / cue markers (sorted ascending by frame), synced from/to RIFF `cue `/`labl`.
    pub slices: Vec<SampleSlice>,
}

impl Default for SamplerModule {
    fn default() -> Self {
        let p = SamplerParams::default();
        Self {
            path: None,
            root_midi: p.root_midi,
            coarse_semitones: p.coarse_semitones,
            fine_cents: p.fine_cents,
            sample_start: p.sample_start,
            sample_end: p.sample_end,
            loop_mode: p.loop_mode,
            loop_start: p.loop_start,
            loop_end: p.loop_end,
            loop_xfade_ms: p.loop_xfade_ms,
            one_shot: p.one_shot,
            level: p.level,
            slices: Vec::new(),
        }
    }
}

impl SamplerModule {
    /// The playable half-open range in the decoded buffer. Zero denotes an open end.
    pub fn crop_bounds(&self, frames: usize) -> (usize, usize) {
        if frames == 0 {
            return (0, 0);
        }
        let start = self.sample_start.min(frames - 1);
        let end = if self.sample_end == 0 {
            frames
        } else {
            self.sample_end.clamp(start + 1, frames)
        };
        (start, end)
    }

    pub fn is_cropped(&self, frames: usize) -> bool {
        self.crop_bounds(frames) != (0, frames)
    }

    pub fn visible_markers(
        &self,
        frames: usize,
    ) -> impl Iterator<Item = crate::sample::SliceMarker<'_>> + Clone {
        let (start, end) = self.crop_bounds(frames);
        crate::sample::slice_markers(&self.slices, start, end)
    }

    /// The kit picker and the resulting notes and pads share this exact cue list.
    pub fn kit_markers(
        &self,
        frames: usize,
    ) -> Result<impl Iterator<Item = crate::sample::SliceMarker<'_>> + Clone> {
        let mut markers = self
            .visible_markers(frames)
            .take(super::MAX_ZONES)
            .peekable();
        ensure!(
            markers.peek().is_some(),
            "No slice markers in the crop · split the sample, detect transients or use Equal Grid"
        );
        Ok(markers)
    }

    /// Extract stack-only `Copy` synthesis parameters without cloning `path`.
    #[inline]
    pub const fn params(&self) -> SamplerParams {
        SamplerParams {
            root_midi: self.root_midi,
            coarse_semitones: self.coarse_semitones,
            fine_cents: self.fine_cents,
            sample_start: self.sample_start,
            sample_end: self.sample_end,
            loop_mode: self.loop_mode,
            loop_start: self.loop_start,
            loop_end: self.loop_end,
            loop_xfade_ms: self.loop_xfade_ms,
            one_shot: self.one_shot,
            level: self.level,
        }
    }

    /// Overwrite all synthesis parameters in place while preserving `path`.
    #[inline]
    pub fn apply_params(&mut self, p: SamplerParams) {
        self.root_midi = p.root_midi;
        self.coarse_semitones = p.coarse_semitones;
        self.fine_cents = p.fine_cents;
        self.sample_start = p.sample_start;
        self.sample_end = p.sample_end;
        self.loop_mode = p.loop_mode;
        self.loop_start = p.loop_start;
        self.loop_end = p.loop_end;
        self.loop_xfade_ms = p.loop_xfade_ms;
        self.one_shot = p.one_shot;
        self.level = p.level;
    }

    #[inline]
    pub fn read_native(&self, param: ModuleParam) -> Option<f32> {
        self.params().read_native(param)
    }

    pub fn write_native(&mut self, param: ModuleParam, value: f32) -> Result<()> {
        let mut p = self.params();
        p.write_native(param, value)?;
        self.apply_params(p);
        Ok(())
    }

    pub fn write_normalized(&mut self, param: ModuleParam, norm: f32, total_frames: usize) -> bool {
        let mut p = self.params();
        if p.write_normalized(param, norm, total_frames) {
            self.apply_params(p);
            true
        } else {
            false
        }
    }

    /// Populate pitch & loop fields from raw RIFF `smpl`/`inst` `SampleMetadata` and total frames.
    pub fn apply_metadata(
        &mut self,
        path_label: String,
        meta: &SampleMetadata,
        frames: usize,
        fallback_root: u8,
    ) {
        self.path = Some(path_label);
        self.root_midi = if meta.has_root {
            meta.root_midi.min(127)
        } else {
            fallback_root.min(127)
        };
        self.fine_cents = meta.fine_cents.clamp(-100.0, 100.0);
        self.sample_start = 0;
        self.sample_end = frames;
        if meta.loop_mode != SampleLoopMode::Off && meta.loop_end > meta.loop_start {
            self.loop_mode = meta.loop_mode;
            self.loop_start = meta.loop_start.min(frames.saturating_sub(1));
            self.loop_end = meta.loop_end.min(frames);
            self.one_shot = false;
            self.loop_xfade_ms = 4.0;
        } else {
            self.loop_mode = SampleLoopMode::Off;
            self.loop_start = 0;
            self.loop_end = frames;
            self.one_shot = true;
        }
        self.slices = meta.slices.clone();
        normalize_slices(&mut self.slices, (frames > 0).then_some(frames));
    }

    /// Build RIFF `SampleMetadata` (`inst`, `smpl`, `cue `, `labl`) from this module's current
    /// pitch, loop, and slice settings, preserving key/velocity bounds from `base` when provided.
    pub fn to_riff_metadata(&self, frames: usize, base: Option<&SampleMetadata>) -> SampleMetadata {
        let mut meta = base.cloned().unwrap_or_default();
        meta.root_midi = self.root_midi.min(127);
        meta.has_root = true;
        meta.fine_cents = self.fine_cents.clamp(-100.0, 100.0);
        if self.loop_mode != SampleLoopMode::Off && frames > 1 {
            let le = if self.loop_end == 0 {
                frames
            } else {
                self.loop_end.min(frames)
            };
            let ls = self.loop_start.min(le.saturating_sub(1));
            if le > ls {
                meta.loop_mode = self.loop_mode;
                meta.loop_start = ls;
                meta.loop_end = le;
            } else {
                meta.loop_mode = SampleLoopMode::Off;
                meta.loop_start = 0;
                meta.loop_end = 0;
            }
        } else {
            meta.loop_mode = SampleLoopMode::Off;
            meta.loop_start = 0;
            meta.loop_end = 0;
        }
        meta.slices = self.slices.clone();
        normalize_slices(&mut meta.slices, (frames > 0).then_some(frames));
        meta
    }

    /// Populate pitch & loop fields when loading a fresh sample from disk.
    pub fn apply_sample_defaults(&mut self, path_label: String, sample: &SampleData) {
        let fallback = parse_filename_midi(&sample.name)
            .or_else(|| parse_filename_midi(&path_label))
            .unwrap_or(60);
        self.apply_metadata(path_label, &sample.meta, sample.audio.frames(), fallback);
    }
}

/// White/Pink noise generator with independent high-pass and low-pass band shaping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseModule {
    pub color: NoiseColor,
    pub highpass_hz: f32,
    pub lowpass_hz: f32,
    pub level: f32,
}

impl Default for NoiseModule {
    fn default() -> Self {
        Self {
            color: NoiseColor::White,
            highpass_hz: 20.0,
            lowpass_hz: 20_000.0,
            level: 0.5,
        }
    }
}

/// Composable ADSR / Hold-Decay envelope generator with pre-delay and multi-burst retriggering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvModule {
    pub mode: EnvMode,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub decay_ms: f32,
    pub sustain: f32,
    pub release_ms: f32,
    pub trigger_mode: TriggerMode,
    pub delay_ms: f32,
    pub bursts: u8,
    pub burst_spacing_ms: f32,
}

impl Default for EnvModule {
    fn default() -> Self {
        Self {
            mode: EnvMode::Adsr,
            attack_ms: 4.0,
            hold_ms: 0.0,
            decay_ms: 250.0,
            sustain: 0.7,
            release_ms: 180.0,
            trigger_mode: TriggerMode::Gate,
            delay_ms: 0.0,
            bursts: 1,
            burst_spacing_ms: 10.0,
        }
    }
}

impl EnvModule {
    /// Convert directly into the pure DSP parameter snapshot shared by `ModularEnv` and UI curves.
    #[inline]
    pub fn to_dsp_params(&self) -> ModularEnvParams {
        ModularEnvParams {
            mode: self.mode,
            attack_ms: self.attack_ms,
            hold_ms: self.hold_ms,
            decay_ms: self.decay_ms,
            sustain: self.sustain,
            release_ms: self.release_ms,
            trigger_mode: self.trigger_mode,
            delay_ms: self.delay_ms,
            bursts: self.bursts,
            burst_spacing_ms: self.burst_spacing_ms,
        }
    }
}

/// Tempo-syncable multi-shape LFO (`bipolar = true` outputs `[-1, 1]`, `false` outputs `[0, 1]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoModule {
    pub shape: LfoShape,
    pub rate_hz: f32,
    pub sync: bool,
    pub division_steps: f32,
    pub retrigger: bool,
    pub bipolar: bool,
}

impl Default for LfoModule {
    fn default() -> Self {
        Self {
            shape: LfoShape::Sine,
            rate_hz: 1.0,
            sync: false,
            division_steps: 16.0,
            retrigger: true,
            bipolar: true,
        }
    }
}

impl LfoModule {
    #[inline]
    pub fn effective_hz(&self, bpm: f64) -> f64 {
        if self.sync {
            let safe_bpm = bpm.clamp(
                cadence_dsp::math::MIN_TEMPO_BPM,
                cadence_dsp::math::MAX_TEMPO_BPM,
            );
            (safe_bpm / 15.0) / f64::from(self.division_steps.max(0.25))
        } else {
            f64::from(self.rate_hz)
        }
    }

    /// Evaluate one LFO sample at normalized `phase ∈ [0.0, 1.0)` with S&H state `hold ∈ [-1.0, 1.0]`.
    /// Returns `[-1.0, 1.0]` when `bipolar == true` or `[0.0, 1.0]` when `bipolar == false`.
    #[inline]
    pub fn eval_sample(&self, phase: f64, hold: f64) -> f64 {
        let p = cadence_dsp::osc::phase_wrap(phase);
        let bipolar = match self.shape {
            LfoShape::Sine => cadence_dsp::osc::ideal_waveform_f64(Waveform::Sine, p, 0.5),
            LfoShape::Triangle => cadence_dsp::osc::ideal_waveform_f64(Waveform::Triangle, p, 0.5),
            LfoShape::Saw => cadence_dsp::osc::ideal_waveform_f64(Waveform::Saw, p, 0.5),
            LfoShape::Square => cadence_dsp::osc::ideal_waveform_f64(Waveform::Pulse, p, 0.5),
            LfoShape::SampleHold => hold.clamp(-1.0, 1.0),
        };
        if self.bipolar {
            bipolar
        } else {
            0.5 * (bipolar + 1.0)
        }
    }

    /// Deterministic analytical LFO value at fractional 16th-note step `clock_steps` and `bpm`
    /// (used for live UI modulation readouts and free-running phase alignment).
    #[inline]
    pub fn eval_at_steps(&self, clock_steps: f64, bpm: f64) -> f64 {
        let safe_steps = if clock_steps.is_finite() {
            clock_steps.max(0.0)
        } else {
            0.0
        };
        let phase = if self.sync {
            cadence_dsp::osc::phase_wrap(safe_steps / f64::from(self.division_steps.max(0.25)))
        } else {
            let safe_bpm = bpm.clamp(
                cadence_dsp::math::MIN_TEMPO_BPM,
                cadence_dsp::math::MAX_TEMPO_BPM,
            );
            let seconds = safe_steps * (15.0 / safe_bpm);
            cadence_dsp::osc::phase_wrap(seconds * f64::from(self.rate_hz))
        };
        let hold = if self.shape == LfoShape::SampleHold {
            let cycle = if self.sync {
                (safe_steps / f64::from(self.division_steps.max(0.25))).floor() as u32
            } else {
                let safe_bpm = bpm.clamp(
                    cadence_dsp::math::MIN_TEMPO_BPM,
                    cadence_dsp::math::MAX_TEMPO_BPM,
                );
                ((safe_steps * (15.0 / safe_bpm)) * f64::from(self.rate_hz)).floor() as u32
            };
            let mut rng = cadence_dsp::noise::XorShift32::new(
                cycle
                    .wrapping_mul(cadence_dsp::noise::SECONDARY_WEYL_SALT_32)
                    .wrapping_add(0xa511_e9b3),
            );
            rng.next_bipolar_f64()
        } else {
            0.0
        };
        self.eval_sample(phase, hold)
    }
}

/// Multi-mode ZDF filter (`LowPass`, `BandPass`, `HighPass`, `AcidLowPass`, `LowPass6`)
/// with pre-drive, key tracking, velocity/Acid accent modulation, and parallel dry/wet mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterModule {
    pub mode: FilterMode,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub drive: f32,
    pub key_tracking: f32,
    pub vel_amount: f32,
    pub mix: f32,
}

impl Default for FilterModule {
    fn default() -> Self {
        Self {
            mode: FilterMode::LowPass,
            cutoff_hz: 7_000.0,
            resonance: 0.12,
            drive: 0.0,
            key_tracking: 0.0,
            vel_amount: 0.0,
            mix: 1.0,
        }
    }
}

/// Voltage-controlled amplifier and 4-quadrant audio-rate Ring Modulator.
///
/// - When `Cv` has incoming cables: `output = in * gain * (bias + cv_sum)`.
///   With `bias = 0.0`, an `Env -> Vca.Cv` acts as an amp envelope and a `Vco -> Vca.Cv`
///   acts as a 4-quadrant audio-rate Ring Modulator.
/// - When `Cv` has no incoming cables: `output = in * gain` (passes cleanly when unpatched).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VcaModule {
    pub gain: f32,
    pub bias: f32,
}

impl Default for VcaModule {
    fn default() -> Self {
        Self {
            gain: 1.0,
            bias: 0.0,
        }
    }
}

/// Multi-mode waveshaper (`Tape`, `HardClip`, `Fold`) with bipolar asymmetry, tone LPF,
/// output trim, and dry/wet mix, backed directly by `cadence_dsp::saturate`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveModule {
    pub mode: DriveMode,
    pub drive: f32,
    pub asymmetry: f32,
    pub tone_hz: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for DriveModule {
    fn default() -> Self {
        Self {
            mode: DriveMode::Tape,
            drive: 0.35,
            asymmetry: 0.0,
            tone_hz: 12_000.0,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl DriveModule {
    /// Convert directly to [`DrivePatch`] for `dsp::saturate::drive_transfer_sample` and `Drive`.
    #[inline]
    pub fn to_drive_patch(&self) -> DrivePatch {
        DrivePatch {
            mode: self.mode,
            drive: self.drive,
            asymmetry: self.asymmetry,
            tone_hz: self.tone_hz,
            output_db: self.output_db,
            mix: self.mix,
        }
    }
}

/// Lo-Fi bit-depth quantizer (`2..=24` bits) and sample-rate clock decimator (`500..=48000 Hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoFiModule {
    pub bits: f32,
    pub rate_hz: f32,
    pub mix: f32,
}

impl Default for LoFiModule {
    fn default() -> Self {
        Self {
            bits: 12.0,
            rate_hz: 16_000.0,
            mix: 1.0,
        }
    }
}

/// Physical 32-mode modal resonator (`String`, `Bar`, `Membrane`, `Plate`) excited by `In`,
/// with chromatic or fixed pitch (`PitchCv`), continuous `brightness` modulation (`Cv`),
/// spatial strike `position`, inharmonic `structure`, and `-60 dB` RT60 `decay_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResonatorModule {
    pub mode: ResonatorMode,
    pub pitch_tracking: PitchTracking,
    pub tune_semitones: f32,
    pub fine_cents: f32,
    pub fixed_hz: f32,
    pub structure: f32,
    pub decay_ms: f32,
    pub brightness: f32,
    pub position: f32,
    pub mix: f32,
}

impl Default for ResonatorModule {
    fn default() -> Self {
        Self {
            mode: ResonatorMode::String,
            pitch_tracking: PitchTracking::Chromatic,
            tune_semitones: 0.0,
            fine_cents: 0.0,
            fixed_hz: 440.0,
            structure: 0.5,
            decay_ms: 900.0,
            brightness: 0.65,
            position: 0.35,
            mix: 1.0,
        }
    }
}

/// Minimum `OutModule::gain_db` in decibels shared by parameter metadata and `OutNode`.
pub const OUT_MIN_GAIN_DB: f32 = -36.0;
/// Maximum `OutModule::gain_db` in decibels shared by parameter metadata and `OutNode`.
pub const OUT_MAX_GAIN_DB: f32 = 12.0;

/// Terminal zone output module (DC block + voice safety guard + stereo gain/pan/spread).
/// Exactly one `OutModule` is required per [`crate::rack::RackZone`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutModule {
    pub gain_db: f32,
    pub pan: f32,
    pub spread: f32,
}

impl Default for OutModule {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            spread: 0.0,
        }
    }
}

/// The 11 orthogonal Eurorack module kinds composing every Cadence instrument zone.
#[derive(Clone, Debug, PartialEq)]
pub enum ModuleKind {
    Vco(VcoModule),
    Sampler(SamplerModule),
    Noise(NoiseModule),
    Env(EnvModule),
    Lfo(LfoModule),
    Filter(FilterModule),
    Vca(VcaModule),
    Drive(DriveModule),
    LoFi(LoFiModule),
    Resonator(ResonatorModule),
    Out(OutModule),
}

impl ModuleKind {
    pub const fn tag(&self) -> ModuleKindTag {
        match self {
            Self::Vco(_) => ModuleKindTag::Vco,
            Self::Sampler(_) => ModuleKindTag::Sampler,
            Self::Noise(_) => ModuleKindTag::Noise,
            Self::Env(_) => ModuleKindTag::Env,
            Self::Lfo(_) => ModuleKindTag::Lfo,
            Self::Filter(_) => ModuleKindTag::Filter,
            Self::Vca(_) => ModuleKindTag::Vca,
            Self::Drive(_) => ModuleKindTag::Drive,
            Self::LoFi(_) => ModuleKindTag::LoFi,
            Self::Resonator(_) => ModuleKindTag::Resonator,
            Self::Out(_) => ModuleKindTag::Out,
        }
    }

    pub fn label(&self) -> &'static str {
        self.tag().label()
    }

    pub const fn column(&self) -> u8 {
        self.tag().column()
    }

    pub const fn has_output(&self) -> bool {
        self.tag().has_output()
    }

    pub const fn in_ports(&self) -> &'static [InPort] {
        self.tag().in_ports()
    }

    pub fn accepts_in_port(&self, port: InPort) -> bool {
        self.tag().accepts_in_port(port)
    }

    pub const fn params(&self) -> &'static [ModuleParam] {
        self.tag().params()
    }

    pub fn supports_param(&self, param: ModuleParam) -> bool {
        self.params().contains(&param)
    }

    pub fn validate(&self) -> Result<()> {
        if let Self::Sampler(smp) = self {
            if let Some(p) = &smp.path {
                ensure!(
                    !p.trim().is_empty() && p.len() <= 1024 && !p.chars().any(char::is_control),
                    "Sample path must be 1–1024 printable characters"
                );
            }
            ensure!(
                smp.slices.len() <= MAX_SAMPLE_SLICES,
                "Sampler supports at most {MAX_SAMPLE_SLICES} slice markers"
            );
            for sl in &smp.slices {
                if let Some(lbl) = &sl.label {
                    ensure!(
                        lbl.chars().count() <= 48 && !lbl.chars().any(char::is_control),
                        "Sample slice label must be <= 48 printable characters"
                    );
                }
            }
            if smp.sample_end > 0 {
                ensure!(
                    smp.sample_start < smp.sample_end,
                    "Sampler sample_start ({}) must be less than sample_end ({})",
                    smp.sample_start,
                    smp.sample_end
                );
            }
            if smp.loop_mode != SampleLoopMode::Off && smp.loop_end > 0 {
                ensure!(
                    smp.loop_start < smp.loop_end,
                    "Sampler loop_start ({}) must be less than loop_end ({})",
                    smp.loop_start,
                    smp.loop_end
                );
            }
        }
        if let Self::Lfo(lfo) = self {
            ensure!(
                LFO_DIVISIONS.iter().any(
                    |&d| (d - lfo.division_steps).abs() < crate::rack::params::LFO_DIVISION_EPS
                ),
                "LFO division is not a supported musical fraction"
            );
        }
        for &param in self.params() {
            let value = self.read_native(param).unwrap_or(f32::NAN);
            param
                .validate_native(value)
                .with_context(|| format!("{} {}", self.label(), param.label()))?;
        }
        Ok(())
    }
}

macro_rules! impl_module_params {
    (
        $(
            $variant:ident {
                $( $param:ident => $field:ident : $kind:tt $( ($enum_ty:ty) )? ),+ $(,)?
            }
        ),+ $(,)?
    ) => {
        impl ModuleKind {
            pub fn read_native(&self, param: ModuleParam) -> Option<f32> {
                if let Self::Sampler(m) = self {
                    return m.read_native(param);
                }
                match (self, param) {
                    $(
                        $(
                            (Self::$variant(m), ModuleParam::$param) => {
                                Some(impl_module_params!(@read (m.$field), $kind $( ($enum_ty) )?))
                            }
                        )+
                    )+
                    _ => None,
                }
            }

            pub fn write_native(&mut self, param: ModuleParam, value: f32) -> Result<()> {
                if let Self::Sampler(m) = self {
                    return m.write_native(param, value);
                }
                ensure!(
                    self.supports_param(param),
                    "{} module does not support parameter {}",
                    self.label(),
                    param.label()
                );
                param.validate_native(value)?;
                match (self, param) {
                    $(
                        $(
                            (Self::$variant(m), ModuleParam::$param) => {
                                m.$field = impl_module_params!(@write value, $kind $( ($enum_ty) )?);
                            }
                        )+
                    )+
                    _ => bail!("Unsupported module parameter"),
                }
                Ok(())
            }
        }
    };
    (@read $val:expr, f32) => { $val };
    (@read $val:expr, u8) => { f32::from($val) };
    (@read $val:expr, bool) => { if $val { 1.0 } else { 0.0 } };
    (@read $val:expr, choice($enum_ty:ty)) => { $val.to_index() as f32 };
    (@write $val:expr, f32) => { $val };
    (@write $val:expr, u8) => { $val.round() as u8 };
    (@write $val:expr, bool) => { $val >= 0.5 };
    (@write $val:expr, choice($enum_ty:ty)) => { <$enum_ty>::from_index($val.round().max(0.0) as usize) };
}

impl_module_params! {
    Vco {
        Waveform      => waveform : choice(Waveform),
        Tune          => tune_semitones : f32,
        Fine          => fine_cents : f32,
        PulseWidth    => pulse_width : f32,
        Phase         => phase_deg : f32,
        Level         => level : f32,
        VcoPitchTrack => pitch_tracking : choice(PitchTracking),
        FixedHz       => fixed_hz : f32,
        UnisonVoices  => unison_voices : u8,
        UnisonDetune  => unison_detune_cents : f32,
        UnisonWidth   => unison_width : f32,
    },
    Noise {
        NoiseColor => color : choice(NoiseColor),
        HighpassHz => highpass_hz : f32,
        LowpassHz  => lowpass_hz : f32,
        Level      => level : f32,
    },
    Env {
        EnvMode        => mode : choice(EnvMode),
        Attack         => attack_ms : f32,
        Hold           => hold_ms : f32,
        Decay          => decay_ms : f32,
        Sustain        => sustain : f32,
        Release        => release_ms : f32,
        TriggerMode    => trigger_mode : choice(TriggerMode),
        DelayMs        => delay_ms : f32,
        Bursts         => bursts : u8,
        BurstSpacingMs => burst_spacing_ms : f32,
    },
    Lfo {
        LfoShape     => shape : choice(LfoShape),
        LfoRate      => rate_hz : f32,
        LfoSync      => sync : bool,
        LfoDivision  => division_steps : f32,
        LfoRetrigger => retrigger : bool,
        LfoBipolar   => bipolar : bool,
    },
    Filter {
        FilterMode => mode : choice(FilterMode),
        Cutoff     => cutoff_hz : f32,
        Resonance  => resonance : f32,
        Drive      => drive : f32,
        KeyTrack   => key_tracking : f32,
        VelAmount  => vel_amount : f32,
        Mix        => mix : f32,
    },
    Vca {
        VcaGain => gain : f32,
        VcaBias => bias : f32,
    },
    Drive {
        DriveMode => mode : choice(DriveMode),
        Drive     => drive : f32,
        Asymmetry => asymmetry : f32,
        ToneHz    => tone_hz : f32,
        OutputDb  => output_db : f32,
        Mix       => mix : f32,
    },
    LoFi {
        Bits         => bits : f32,
        SampleRateHz => rate_hz : f32,
        Mix          => mix : f32,
    },
    Resonator {
        ResonatorMode  => mode : choice(ResonatorMode),
        VcoPitchTrack  => pitch_tracking : choice(PitchTracking),
        Tune           => tune_semitones : f32,
        Fine           => fine_cents : f32,
        FixedHz        => fixed_hz : f32,
        Structure      => structure : f32,
        ResonatorDecay => decay_ms : f32,
        Brightness     => brightness : f32,
        Position       => position : f32,
        Mix            => mix : f32,
    },
    Out {
        GainDb => gain_db : f32,
        Pan    => pan : f32,
        Spread => spread : f32,
    },
}

impl ModuleKind {
    pub fn read_normalized(&self, param: ModuleParam, total_frames: usize) -> Option<f32> {
        if let Self::Sampler(smp) = self {
            return smp.params().read_normalized(param, total_frames);
        }
        param.normalize_with_frames(self.read_native(param)?, total_frames)
    }

    pub fn write_normalized(&mut self, param: ModuleParam, norm: f32, total_frames: usize) -> bool {
        if let Self::Sampler(smp) = self {
            return smp.write_normalized(param, norm, total_frames);
        }
        if !self.supports_param(param) {
            return false;
        }
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.write_native(param, param.denormalize(n, total_frames))
            .is_ok()
    }

    pub fn format_param(&self, param: ModuleParam, total_frames: usize) -> Option<String> {
        if let Self::Sampler(smp) = self {
            return smp.params().format_param(param, total_frames);
        }
        Some(param.format_native(self.read_native(param)?, total_frames))
    }

    pub fn nudge_param(
        &mut self,
        param: ModuleParam,
        dir: i8,
        coarse: bool,
        total_frames: usize,
    ) -> Result<f32> {
        ensure!(
            self.supports_param(param),
            "{} module does not support parameter {}",
            self.label(),
            param.label()
        );
        if let Self::Sampler(smp) = self {
            let mut state = smp.params();
            let next = state.nudge_param(param, dir, coarse, total_frames)?;
            smp.apply_params(state);
            return Ok(next);
        }
        let cur = self
            .read_native(param)
            .context("Missing module parameter")?;
        let next = param.nudge_native(cur, dir, coarse);
        self.write_native(param, next)?;
        Ok(next)
    }

    pub fn descriptors(&self, total_frames: usize) -> Vec<ParamDescriptor> {
        let group = self.tag().short_badge();
        self.params()
            .iter()
            .enumerate()
            .map(|(id, &param)| ParamDescriptor {
                id,
                module: group,
                name: param.label(),
                display: self
                    .format_param(param, total_frames)
                    .unwrap_or_else(|| "-".into()),
                normalized: self.read_normalized(param, total_frames).unwrap_or(0.0),
            })
            .collect()
    }
}

/// The destination sets a cable's physical units, symmetric depth limit and initial amount.
#[derive(Clone, Copy)]
struct CableDomain {
    unit: Unit,
    limit: f32,
    default: f32,
    /// Units per native value, fine increment and coarse increment.
    steps: (f32, f32, f32),
    hint: &'static str,
}

impl CableDomain {
    const PERCENT_STEPS: (f32, f32, f32) = (100.0, 2.0, 10.0);
    const LEVEL: Self = Self {
        unit: Unit::Percent,
        steps: Self::PERCENT_STEPS,
        limit: 2.0,
        default: 1.0,
        hint: "level (-2..+2 or -200%..+200%)",
    };

    const fn depth(default: f32) -> Self {
        Self {
            unit: Unit::Percent,
            steps: Self::PERCENT_STEPS,
            limit: 1.0,
            default,
            hint: "depth (-1..+1 or -100%..+100%)",
        }
    }

    const fn for_input(target: ModuleKindTag, port: InPort) -> Self {
        match port {
            InPort::In => Self::LEVEL,
            InPort::PitchCv => Self {
                unit: Unit::Semitones,
                steps: (1.0, 1.0, 12.0),
                limit: 48.0,
                default: 12.0,
                hint: "semitones (-48..+48, e.g. +12st)",
            },
            InPort::FmIn => Self::depth(0.35),
            InPort::PwCv => Self {
                unit: Unit::Percent,
                steps: Self::PERCENT_STEPS,
                limit: 0.45,
                default: 0.20,
                hint: "pulse width (-0.45..+0.45 or -45%..+45%)",
            },
            InPort::TrigIn => Self {
                unit: Unit::Plain,
                steps: (20.0, 1.0, 5.0),
                limit: 2.0,
                default: 1.0,
                hint: "trigger depth (-2..+2)",
            },
            InPort::Cv => match target {
                ModuleKindTag::Filter => Self {
                    unit: Unit::Octaves,
                    steps: (20.0, 1.0, 10.0),
                    limit: 6.0,
                    default: 2.0,
                    hint: "octaves (-6..+6, e.g. +2oct)",
                },
                ModuleKindTag::Drive | ModuleKindTag::Out => Self::depth(0.5),
                ModuleKindTag::Resonator => Self::depth(0.35),
                ModuleKindTag::Vca
                | ModuleKindTag::Vco
                | ModuleKindTag::Sampler
                | ModuleKindTag::Noise
                | ModuleKindTag::Lfo
                | ModuleKindTag::Env
                | ModuleKindTag::LoFi => Self::LEVEL,
            },
        }
    }
}

#[inline]
pub const fn cable_amount_range(target_kind: ModuleKindTag, to_port: InPort) -> (f32, f32) {
    let limit = CableDomain::for_input(target_kind, to_port).limit;
    (-limit, limit)
}

#[inline]
pub const fn cable_amount_unit(target_kind: ModuleKindTag, to_port: InPort) -> Unit {
    CableDomain::for_input(target_kind, to_port).unit
}

#[inline]
pub const fn cable_default_amount(target_kind: ModuleKindTag, to_port: InPort) -> f32 {
    CableDomain::for_input(target_kind, to_port).default
}

pub const fn cable_units_hint(target_kind: ModuleKindTag, to_port: InPort) -> &'static str {
    CableDomain::for_input(target_kind, to_port).hint
}

/// Compute the live telemetry signal magnitude carried by a patch cable given its
/// source module peak `src_mag` and live attenuverter `amount`.
///
/// - Audio cables (`InPort::In`) return unclamped linear audio peak `|src_mag| * |amount|`,
///   matching 32-bit float headroom conventions.
/// - Modulation/CV/Pitch/FM/Gate cables return a normalized `0.0..=1.0` activity magnitude
///   that drops strictly to `0.0` at zero source or zero attenuverter depth and scales
///   smoothly across the target port's musical operating range.
#[inline]
pub fn cable_signal_level(
    target_kind: ModuleKindTag,
    to_port: InPort,
    src_mag: f32,
    amount: f32,
) -> f32 {
    if !src_mag.is_finite() || !amount.is_finite() {
        return 0.0;
    }
    let src = src_mag.abs();
    let amt = amount.abs();
    if src <= 1e-6 || amt <= 1e-6 {
        return 0.0;
    }
    if to_port == InPort::In {
        return src * amt;
    }
    let ref_depth = cable_default_amount(target_kind, to_port).abs().max(1e-4);
    let depth_factor = (amt / ref_depth).min(1.0).sqrt();
    (src * depth_factor).clamp(0.0, 1.0)
}

#[inline]
pub fn normalize_cable_amount(target_kind: ModuleKindTag, to_port: InPort, amount: f32) -> f32 {
    let (lo, hi) = cable_amount_range(target_kind, to_port);
    if !amount.is_finite() {
        return 0.5;
    }
    ((amount - lo) / (hi - lo)).clamp(0.0, 1.0)
}

#[inline]
pub fn denormalize_cable_amount(target_kind: ModuleKindTag, to_port: InPort, norm: f32) -> f32 {
    let (lo, hi) = cable_amount_range(target_kind, to_port);
    let n = if norm.is_finite() {
        norm.clamp(0.0, 1.0)
    } else {
        0.5
    };
    (lo + n * (hi - lo)).clamp(lo, hi)
}

pub fn format_cable_amount(target_kind: ModuleKindTag, to_port: InPort, amount: f32) -> String {
    match cable_amount_unit(target_kind, to_port) {
        Unit::Semitones => format!("{amount:+.1} st"),
        Unit::Octaves => format!("{amount:+.2} oct"),
        Unit::Percent => format!("{:+.0}%", amount * 100.0),
        _ => format!("{amount:+.2}"),
    }
}

pub fn format_compact_cable_amount(
    target_kind: ModuleKindTag,
    to_port: InPort,
    amount: f32,
) -> String {
    match cable_amount_unit(target_kind, to_port) {
        Unit::Semitones => cadence_notation::units::format_compact_semitones(amount),
        Unit::Octaves => cadence_notation::units::format_compact_octaves(amount),
        Unit::Percent => format!("{:+.0}%", amount * 100.0),
        _ => format!("{amount:+.2}"),
    }
}

pub fn parse_cable_amount(target_kind: ModuleKindTag, to_port: InPort, input: &str) -> Result<f32> {
    let raw = input.trim();
    let lower = raw.to_ascii_lowercase().replace(' ', "");
    let unit = cable_amount_unit(target_kind, to_port);
    let (num, scale) = match unit {
        Unit::Semitones => (lower.strip_suffix("st").unwrap_or(&lower), 1.0),
        Unit::Octaves => (lower.strip_suffix("oct").unwrap_or(&lower), 1.0),
        Unit::Percent => {
            if let Some(v) = lower.strip_suffix('%') {
                (v, 0.01)
            } else {
                (lower.as_str(), 1.0)
            }
        }
        _ => (lower.as_str(), 1.0),
    };
    let val = num
        .parse::<f32>()
        .with_context(|| format!("Invalid cable amount '{raw}'"))?
        * scale;
    let (lo, hi) = cable_amount_range(target_kind, to_port);
    ensure!(
        val.is_finite() && (lo..=hi).contains(&val),
        "Cable amount must be finite and within {lo}..={hi}"
    );
    Ok(if val == 0.0 { 0.0 } else { val })
}

pub fn nudge_cable_amount(
    target_kind: ModuleKindTag,
    to_port: InPort,
    current: f32,
    dir: i8,
    coarse: bool,
) -> f32 {
    let domain = CableDomain::for_input(target_kind, to_port);
    let (scale, fine, large) = domain.steps;
    let current = if current.is_finite() {
        current
    } else {
        domain.default
    };
    let next = cadence_notation::units::nudge_quantized(current, dir, scale, fine, large, coarse);
    let clamped = next.clamp(-domain.limit, domain.limit);
    if clamped.abs() < 1e-6 {
        0.0
    } else {
        clamped
    }
}

/// A sampler marker may follow a normalized source, an absolute section pin,
/// or the module's authored window. Only the trigger knows the decoded bounds.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum FrameValue {
    #[default]
    Written,
    Native(usize),
    Normalized(f32),
}

/// All four markers are sampled before moving either edge of a region.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameControls {
    pub sample_start: FrameValue,
    pub sample_end: FrameValue,
    pub loop_start: FrameValue,
    pub loop_end: FrameValue,
}

impl FrameControls {
    pub fn get(&self, param: ModuleParam) -> FrameValue {
        match param {
            ModuleParam::SampleStart => self.sample_start,
            ModuleParam::SampleEnd => self.sample_end,
            ModuleParam::LoopStart => self.loop_start,
            ModuleParam::LoopEnd => self.loop_end,
            _ => FrameValue::Written,
        }
    }
}

impl FrameValue {
    /// Pins and gaps change at boundaries, even beside a ramped Macro.
    #[inline]
    pub fn interpolate(self, next: Self, frac: f32) -> Self {
        match (self, next) {
            (Self::Normalized(a), Self::Normalized(b)) => {
                Self::Normalized(crate::control::ramp_normalized(a, b, frac))
            }
            _ => self,
        }
    }
}

impl FromIterator<(ModuleParam, FrameValue)> for FrameControls {
    fn from_iter<I: IntoIterator<Item = (ModuleParam, FrameValue)>>(iter: I) -> Self {
        let mut frames = Self::default();
        for (param, value) in iter {
            match param {
                ModuleParam::SampleStart => frames.sample_start = value,
                ModuleParam::SampleEnd => frames.sample_end = value,
                ModuleParam::LoopStart => frames.loop_start = value,
                ModuleParam::LoopEnd => frames.loop_end = value,
                _ => {}
            }
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_notation::choice::ChoiceEnum;

    fn assert_choice_contract<T: ChoiceEnum + std::fmt::Debug>() {
        let n = T::ALL.len();
        assert!(n > 0);
        for (i, &v) in T::ALL.iter().enumerate() {
            assert_eq!(v.to_index(), i);
            assert_eq!(T::from_index(i), v);
            assert_eq!(T::parse(v.slug()), Some(v));
            assert_eq!(T::parse(&v.slug().to_ascii_uppercase()), Some(v));
            assert_eq!(T::parse(v.label()), Some(v));
            assert_eq!(v.cycle(n as i32), v);
            assert_eq!(v.cycle(-(n as i32)), v);
            assert_eq!(v.cycle(1).cycle(-1), v);
        }
        assert_eq!(T::from_index(n + 99), T::ALL[n - 1]);
        assert_eq!(T::ALL[0].cycle(-1), T::ALL[n - 1]);
        assert_eq!(T::ALL[n - 1].cycle(1), T::ALL[0]);
        assert_eq!(T::parse("___nonexistent_choice___"), None);
    }

    #[test]
    fn choice_enums_preserve_slugs_and_aliases() {
        assert_choice_contract::<ModuleKindTag>();
        assert_choice_contract::<SampleLoopMode>();
        assert_choice_contract::<EnvMode>();

        assert_eq!(ModuleKindTag::parse("oscillator"), Some(ModuleKindTag::Vco));
        assert_eq!(
            ModuleKindTag::parse("bitcrusher"),
            Some(ModuleKindTag::LoFi)
        );
        assert_eq!(ModuleKindTag::LoFi.slug(), "lofi");
        assert_eq!(SampleLoopMode::parse("oneshot"), Some(SampleLoopMode::Off));
        assert_eq!(SampleLoopMode::parse("fwd"), Some(SampleLoopMode::Forward));
        assert_eq!(SampleLoopMode::parse("pp"), Some(SampleLoopMode::PingPong));
        assert_eq!(EnvMode::parse("0"), Some(EnvMode::Adsr));
        assert_eq!(EnvMode::parse("perc"), Some(EnvMode::HoldDecay));
    }

    #[test]
    fn loop_mode_updates_preserve_exact_sample_ends_and_release_one_shot() {
        for frames in [2_400, (1 << f32::MANTISSA_DIGITS) + 1] {
            let initial = SamplerParams::default();
            let mut changed = initial;
            for (param, value) in initial.loop_mode_changes(1.0, frames).unwrap() {
                changed.write_native(param, value).unwrap();
            }
            assert_eq!(changed.loop_mode, SampleLoopMode::Forward);
            assert!(!changed.one_shot);
            assert_eq!(
                changed.format_param(ModuleParam::LoopEnd, frames),
                Some(frames.to_string())
            );
            assert_eq!(changed.loop_mode_changes(1.0, frames).unwrap().count(), 0);
            assert_eq!(
                changed
                    .loop_mode_changes(0.0, frames)
                    .unwrap()
                    .collect::<Vec<_>>(),
                [(ModuleParam::LoopMode, 0.0)]
            );
        }
    }

    #[test]
    fn an_unmarked_crop_can_play_without_creating_a_kit_pad() {
        let mut smp = SamplerModule {
            path: Some("kick.wav".into()),
            sample_start: 64,
            sample_end: 128,
            slices: vec![
                crate::sample::SampleSlice {
                    frame: 0,
                    label: None,
                },
                crate::sample::SampleSlice {
                    frame: 128,
                    label: None,
                },
            ],
            ..Default::default()
        };
        assert!(smp.visible_markers(256).next().is_none());
        assert!(smp.kit_markers(256).is_err());
        assert!(crate::rack::RackPatch::from_sample_slices("Kit", &smp, 256, None).is_err());
        smp.sample_end = 0;
        let marker = smp.kit_markers(256).unwrap().next().unwrap();
        assert_eq!(
            (marker.index, marker.start_frame, marker.end_frame),
            (1, 128, 256)
        );
    }

    #[test]
    fn sampler_frame_pins_resolve_pairs_once_against_the_decoded_sample() {
        let mut params = SamplerParams {
            sample_start: 100,
            sample_end: 800,
            loop_start: 120,
            loop_end: 700,
            ..Default::default()
        };
        let base = params;
        let controls = FrameControls {
            sample_start: FrameValue::Native(1_231),
            sample_end: FrameValue::Native(0),
            loop_start: FrameValue::Native(1_525),
            loop_end: FrameValue::Native(99_999),
        };
        params.apply_frame_controls(controls, 0);
        assert_eq!(params, base);
        params.apply_frame_controls(Default::default(), 3_001);
        assert_eq!(params, base);
        params.apply_frame_controls(controls, 3_001);
        assert_eq!((params.sample_start, params.sample_end), (1_231, 3_001));
        assert_eq!((params.loop_start, params.loop_end), (1_525, 3_001));
        let long = 16_777_219;
        params.apply_frame_controls(
            FrameControls {
                sample_start: FrameValue::Native(long - 2),
                sample_end: FrameValue::Native(0),
                ..Default::default()
            },
            long,
        );
        assert_eq!((params.sample_start, params.sample_end), (long - 2, long));
    }

    #[test]
    fn sampler_frame_scale_includes_a_longer_stored_loop() {
        let mut state = SamplerParams {
            sample_start: 20,
            sample_end: 0,
            loop_start: 30,
            loop_end: 200,
            ..SamplerParams::default()
        };
        assert_eq!(
            state.read_normalized(ModuleParam::SampleEnd, 100),
            Some(0.5)
        );
        assert!(state.write_normalized(ModuleParam::SampleStart, 0.9, 100));
        assert_eq!(state.sample_start, 99);
        assert!(state.write_normalized(ModuleParam::LoopStart, 0.75, 100));
        assert_eq!(state.loop_start, 150);
        assert_eq!(
            state
                .nudge_param(ModuleParam::LoopStart, 1, true, 100)
                .unwrap(),
            199.0
        );
        assert_eq!(
            state
                .nudge_param(ModuleParam::LoopStart, 1, true, 0)
                .unwrap(),
            199.0
        );
        assert_eq!(
            state
                .nudge_param(ModuleParam::LoopEnd, -1, true, 100)
                .unwrap(),
            200.0
        );
        assert!(state.loop_end > state.loop_start);
    }

    #[test]
    fn sampler_params_spot_delegation_preserves_fields() {
        let mut module = SamplerModule {
            path: Some("drums/kick.wav".into()),
            root_midi: 48,
            coarse_semitones: -5,
            fine_cents: 12.5,
            sample_start: 100,
            sample_end: 4000,
            loop_mode: SampleLoopMode::PingPong,
            loop_start: 500,
            loop_end: 3000,
            loop_xfade_ms: 8.5,
            one_shot: false,
            level: 0.85,
            slices: vec![
                SampleSlice::new(100, Some("Hit 1".into())),
                SampleSlice::new(2000, None),
            ],
        };

        // `SamplerParams` Copy snapshot & region extraction.
        let mut p: SamplerParams = module.params();
        let copy_check: SamplerParams = p;
        assert_eq!(p, copy_check);
        assert_eq!(p.region().sample_start, 100);
        assert_eq!(p.region().loop_mode, SampleLoopMode::PingPong);
        assert_eq!(p.read_native(ModuleParam::RootMidi), Some(48.0));
        assert_eq!(p.read_native(ModuleParam::Cutoff), None);

        // `write_native` & `write_normalized` round-trip via `apply_params` preserving `path`.
        p.write_native(ModuleParam::CoarseTune, 7.0).unwrap();
        assert!(p.write_normalized(ModuleParam::SampleStart, 0.25, 4000));
        assert!(!p.write_normalized(ModuleParam::Cutoff, 0.5, 4000));
        module.apply_params(p);
        assert_eq!(module.path.as_deref(), Some("drums/kick.wav"));
        assert_eq!(module.coarse_semitones, 7);
        assert_eq!(module.sample_start, 1000);
        assert_eq!(module.read_native(ModuleParam::CoarseTune), Some(7.0));
    }
}
