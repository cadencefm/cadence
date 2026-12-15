//! The modules a zone is patched from, the settings of each kind, and what a
//! cable into each of their inputs may carry.
//!
//! A module and its settings are plain data. A [graph](super::Graph) checks them on the
//! way in and never hands them out to be changed, so the ones in a zone are sound.

use super::cable::InPort;
use super::compile::Column;
use super::voice::PitchTracking;
use crate::instrument::params::{ModuleParam, SampleMarker, UpdatePolicy};
use crate::param::{held_as_written, listed_once, ParamError, Unfit};
use crate::sample::{Loop, SampleData, SampleMetadata, SliceMarker, Slices, Tuning};
use crate::steps::{ONE_OR_TWELVE, TWENTIETH_OR_HALF, TWO_HUNDREDTHS_OR_TENTH};
use cadence_dsp::env::TriggerMode;
use cadence_dsp::env::{EnvMode, ModularEnvParams};
use cadence_dsp::filter::FilterMode;
use cadence_dsp::noise::NoiseColor;
use cadence_dsp::osc::Waveform;
use cadence_dsp::resonator::ResonatorMode;
use cadence_dsp::sampler_voice::{played_loop, played_region, SampleLoopMode};
use cadence_dsp::saturate::DriveMode;
use cadence_dsp::tempo::Bpm;
use cadence_id::ModuleId;
use cadence_notation::choice::ChoiceEnum;
use cadence_notation::note::MidiNote;
use cadence_notation::spec::{Spec, Step};
use cadence_notation::unit::{self, Frames};
use std::num::NonZeroUsize;

use super::PartName;

cadence_notation::define_choice_enum! {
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

    /// The column of the patchbay this kind sits in.
    pub const fn column(self) -> Column {
        match self {
            Self::Vco | Self::Sampler | Self::Noise => Column::Sources,
            Self::Env | Self::Lfo => Column::Modulators,
            Self::Filter | Self::Drive | Self::LoFi | Self::Resonator => Column::Processors,
            Self::Vca | Self::Out => Column::Output,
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

    pub const fn accepts_in_port(self, port: InPort) -> bool {
        let ports = self.in_ports();
        let mut at = 0;
        while at < ports.len() {
            if ports[at] as u8 == port as u8 {
                return true;
            }
            at += 1;
        }
        false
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

    /// This kind's parameters, in the order its faceplate shows them.
    pub const fn params(self) -> &'static [ModuleParam] {
        match self {
            Self::Vco => VcoModule::PARAMS,
            Self::Sampler => SamplerParams::PARAMS,
            Self::Noise => NoiseModule::PARAMS,
            Self::Env => EnvModule::PARAMS,
            Self::Lfo => LfoModule::PARAMS,
            Self::Filter => FilterModule::PARAMS,
            Self::Vca => VcaModule::PARAMS,
            Self::Drive => DriveModule::PARAMS,
            Self::LoFi => LoFiModule::PARAMS,
            Self::Resonator => ResonatorModule::PARAMS,
            Self::Out => OutModule::PARAMS,
        }
    }

    /// What one of this kind's parameters may be, resting where a new module
    /// of this kind has it. Nothing when this kind has no such parameter.
    pub fn spec(self, param: ModuleParam) -> Option<Spec<'static>> {
        self.dial(param).copied()
    }

    /// [`Self::spec`], lent from the kind's table, which was made when the program was
    /// built: nothing is made or allocated to answer it.
    pub(crate) const fn dial(self, param: ModuleParam) -> Option<&'static Spec<'static>> {
        match self {
            Self::Vco => VcoModule::dial(param),
            Self::Sampler => SamplerParams::dial(param),
            Self::Noise => NoiseModule::dial(param),
            Self::Env => EnvModule::dial(param),
            Self::Lfo => LfoModule::dial(param),
            Self::Filter => FilterModule::dial(param),
            Self::Vca => VcaModule::dial(param),
            Self::Drive => DriveModule::dial(param),
            Self::LoFi => LoFiModule::dial(param),
            Self::Resonator => ResonatorModule::dial(param),
            Self::Out => OutModule::dial(param),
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

impl VcoModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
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
    };
}

impl Default for VcoModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How a sampler plays its sample. It is `Copy` and holds no path, so setting
/// up a voice never touches the heap.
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
    /// Whether, when it does not loop, it plays through once whatever the key does. A
    /// sampler that loops is held by its key either way; see [`Self::plays_once`].
    pub one_shot: bool,
    pub level: f32,
}

impl SamplerParams {
    /// Moves the root by `keys`, no further than the lowest key or the top one. A
    /// zone whose root moves takes its samplers with it by this much, so that each
    /// sample still sounds at the pitch it did against the zone.
    #[inline]
    pub fn move_root(&mut self, keys: i16) {
        let moved = i16::from(self.root_midi) + keys;
        self.root_midi = moved.clamp(0, i16::from(super::TOP_KEY)) as u8;
    }
}

impl SamplerParams {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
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
    };
}

impl Default for SamplerParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One edge of the window or of the loop, measured against a loaded sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    frame: usize,
    least: usize,
    most: usize,
    scale: NonZeroUsize,
    rest: usize,
    unit: Frames,
}

impl Marker {
    /// The frame the marker sits at. An end left open sits at the end of the sample.
    pub const fn frame(&self) -> usize {
        self.frame
    }

    /// The nearest and the farthest frame the marker may move to while the
    /// marker opposite stays where it is.
    pub const fn reach(&self) -> (usize, usize) {
        (self.least, self.most)
    }

    /// The marker as a dial along the whole sample: where it sits, how it is
    /// written and read, and how far a nudge moves it.
    pub fn spec(&self) -> Spec<'_> {
        dial(self.scale, self.rest, &self.unit)
    }
}

/// A position along `scale` frames, resting at `rest`. A nudge moves it a 250th of
/// the way, or a 25th at a coarse step, and never fewer than 8 or 64 frames.
fn dial(scale: NonZeroUsize, rest: usize, unit: &Frames) -> Spec<'_> {
    let frames = scale.get();
    let step = Step::add((frames / 250).max(8) as f32, (frames / 25).max(64) as f32);
    Spec::positions(scale, rest, unit, step)
}

impl SamplerParams {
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

    /// The region a voice plays of a sample of `frames` frames, as [`played_region`] has
    /// it. Nothing of a sample with no frames.
    fn played(self, frames: usize) -> (usize, usize) {
        played_region(self.sample_start, self.sample_end, frames).unwrap_or((0, 0))
    }

    /// Stores the region from `start` to `end` as a voice plays it on a sample of
    /// `frames` frames, an end at `0` left open.
    fn hold_region(&mut self, start: usize, end: usize, frames: usize) {
        let (start, played_end) = played_region(start, end, frames).unwrap_or((0, 0));
        self.sample_start = start;
        self.sample_end = if end == 0 { 0 } else { played_end };
    }

    /// The loop as a voice plays it on the whole of a sample of `frames` frames: its first
    /// frame and the frame after its last. From the first frame to the end on a sample
    /// with no room for a loop.
    fn looped(self, frames: usize) -> (usize, usize) {
        played_loop(0, frames, self.loop_start, self.loop_end).unwrap_or((0, frames))
    }

    /// Stores the loop from `start` to `end` as a voice plays it on the whole of a sample
    /// of `frames` frames, an end at `0` left open. On a sample with no room for a loop it
    /// is left open from the first frame.
    fn hold_loop(&mut self, start: usize, end: usize, frames: usize) {
        let (start, played_end) = played_loop(0, frames, start, end).unwrap_or((0, 0));
        self.loop_start = start;
        self.loop_end = if end == 0 { 0 } else { played_end };
    }

    /// A marker measured against a sample of `frames` frames, or nothing when
    /// no sample is loaded. Each marker sits where a voice plays it: the region's
    /// markers on the sample, and the loop's on the whole sample. Its dial runs along
    /// the sample, and neither end reaches further than the sample's, whatever is stored.
    pub fn marker(self, marker: SampleMarker, frames: usize) -> Option<Marker> {
        let scale = NonZeroUsize::new(frames)?;
        let (start, end) = self.played(frames);
        let (loop_start, loop_end) = self.looped(frames);
        let gap = Loop::MIN_FRAMES;
        // What plays holds at least one frame, and a loop its fewest.
        let (frame, least, most, rest) = match marker {
            SampleMarker::Start => (start, 0, end - 1, 0),
            SampleMarker::End => (end, start + 1, frames, frames),
            SampleMarker::LoopStart => (loop_start, 0, loop_end.saturating_sub(gap), 0),
            SampleMarker::LoopEnd => (loop_end, (loop_start + gap).min(frames), frames, frames),
        };
        Some(Marker {
            frame,
            least,
            most,
            scale,
            rest,
            unit: Frames {
                length: frames,
                names_end: marker.is_end(),
            },
        })
    }

    /// Moves a marker to `frame` in a sample of `frames` frames, stopping
    /// short of the marker opposite. Gives the frame it comes to rest at, or
    /// nothing when no sample is loaded. Moving one of a pair stores the pair as a voice
    /// plays it, the region on the sample and the loop on the whole sample, an end left
    /// open kept open. A sampler holds its markers to its sample: on a sample shorter
    /// than a stored end, moving either marker of the pair stores the end at the
    /// sample's end, so a region stored from 0 to 10 on a sample of 4 frames is stored
    /// from 2 to 4 once its start is moved to 2.
    pub fn move_marker(
        &mut self,
        marker: SampleMarker,
        frame: usize,
        frames: usize,
    ) -> Option<usize> {
        let (least, most) = self.marker(marker, frames)?.reach();
        let frame = frame.clamp(least, most);
        let (loop_start, loop_end) = self.looped(frames);
        let open = if self.loop_end == 0 { 0 } else { loop_end };
        match marker {
            SampleMarker::Start => self.hold_region(frame, self.sample_end, frames),
            SampleMarker::End => self.hold_region(self.sample_start, frame, frames),
            SampleMarker::LoopStart => self.hold_loop(frame, open, frames),
            SampleMarker::LoopEnd => self.hold_loop(loop_start, frame, frames),
        }
        Some(frame)
    }

    /// Apply simultaneous marker changes to a decoded sample. A native pin
    /// never travels through a normalized float. Unassigned modules keep their
    /// original window, including the zero end-of-sample sentinel. A pair with either
    /// marker assigned is stored as a voice plays it, the region on the sample and the
    /// loop on the whole sample: its end gives way to its start, and an end pinned at `0`
    /// is left open.
    pub fn apply_frame_controls(&mut self, controls: FrameControls, frames: usize) {
        let Some(length) = NonZeroUsize::new(frames) else {
            return;
        };
        let unit = Frames {
            length: frames,
            names_end: false,
        };
        let along = dial(length, 0, &unit);
        let frame = |marker: SampleMarker| match controls.get(marker) {
            FrameValue::Written => None,
            FrameValue::Native(n) => Some(n),
            FrameValue::Normalized(position) => Some(along.denormalize(position) as usize),
        };
        // An end pinned at 0 is open; one denormalised to 0 is as early as an end can
        // be, which frame 1 is too, as what plays holds a frame.
        let end = |marker: SampleMarker| {
            let open = controls.get(marker) == FrameValue::Native(0);
            frame(marker).map(|n| if open { 0 } else { n.max(1) })
        };
        let (first, last) = (frame(SampleMarker::Start), end(SampleMarker::End));
        if first.is_some() || last.is_some() {
            let start = first.unwrap_or(self.sample_start);
            self.hold_region(start, last.unwrap_or(self.sample_end), frames);
        }
        let (first, last) = (frame(SampleMarker::LoopStart), end(SampleMarker::LoopEnd));
        if first.is_some() || last.is_some() {
            let (loop_start, loop_end) = self.looped(frames);
            let kept = if self.loop_end == 0 { 0 } else { loop_end };
            self.hold_loop(first.unwrap_or(loop_start), last.unwrap_or(kept), frames);
        }
    }

    /// Whether the crop is one a zone takes: its end left open, or after its start.
    const fn crop_fits(&self) -> bool {
        self.sample_end == 0 || self.sample_start < self.sample_end
    }

    /// Whether a note plays the sampler through once whatever the key does: it is
    /// one-shot and does not loop. A sampler that loops plays until its key is let go.
    #[inline]
    pub const fn plays_once(self) -> bool {
        self.one_shot && matches!(self.loop_mode, SampleLoopMode::Off)
    }

    /// Chooses how the sampler loops, and nothing else. The loop's markers stay as they
    /// are stored, and a voice plays them as [`played_loop`] does, so a loop stored shorter
    /// than [`Loop::MIN_FRAMES`] plays, shows and is restated that many frames long.
    /// Whether it is one-shot stays as it was, and counts again when looping is turned
    /// off.
    pub fn set_loop_mode(&mut self, mode: SampleLoopMode) {
        self.loop_mode = mode;
    }
}

/// A sample player: the file it plays, how it plays it, and the slices marked in it.
#[derive(Clone, Debug, PartialEq)]
pub struct SamplerModule {
    pub path: Option<String>,
    pub params: SamplerParams,
    /// The slices marked in its sample.
    pub slices: Slices,
}

impl SamplerModule {
    /// A new one: no sample, and its settings as a new one starts with them.
    pub(super) const DEFAULT: Self = Self {
        path: None,
        params: SamplerParams::DEFAULT,
        slices: Slices::NONE,
    };
}

impl Default for SamplerModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl SamplerModule {
    /// The region a voice plays of a sample of `frames` frames, as [`played_region`]
    /// has it: its first frame and the frame after its last. Nothing of a sample with no
    /// frames.
    pub fn crop_bounds(&self, frames: usize) -> (usize, usize) {
        self.params.played(frames)
    }

    pub fn is_cropped(&self, frames: usize) -> bool {
        self.crop_bounds(frames) != (0, frames)
    }

    /// The slices that start where it plays. A kit cut from the sample has a pad for
    /// each, and a sample has no more slices than a kit has pads.
    pub fn visible_markers(&self, frames: usize) -> impl Iterator<Item = SliceMarker<'_>> + Clone {
        let (start, end) = self.crop_bounds(frames);
        self.slices.markers(start..end)
    }

    /// Takes the sample at `path`, recorded at the key `root`: all of it, with the
    /// tuning, the loop and the slices its file states. A sample whose file states no
    /// loop plays once.
    pub fn load(&mut self, path: String, sample: &SampleData, root: u8) {
        let (stated, frames) = (sample.stated(), sample.frames());
        self.path = Some(path);
        self.params.root_midi = root.min(super::TOP_KEY);
        self.params.fine_cents = stated.tuning.cents();
        self.params.sample_start = 0;
        self.params.sample_end = frames;
        match stated.looped {
            Some(looped) => {
                self.params.loop_mode = looped.mode();
                self.params.loop_start = looped.start();
                self.params.loop_end = looped.end();
                self.params.one_shot = false;
                self.params.loop_xfade_ms = 4.0;
            }
            None => {
                self.params.loop_mode = SampleLoopMode::Off;
                self.params.loop_start = 0;
                self.params.loop_end = frames;
                self.params.one_shot = true;
            }
        }
        self.slices = stated.slices.clone();
    }

    /// What this sampler would have the file of its sample say: its root and fine tune
    /// as the key nearest their pitch; the loop a voice plays on the whole sample, an end
    /// at `0` the sample's end, and none when it does not loop or the sample has no room
    /// for one; and its slices, with the keys and velocities the file states already.
    pub fn restated(&self, sample: &SampleData) -> SampleMetadata {
        let (frames, params) = (sample.frames(), self.params);
        let looped = played_loop(0, frames, params.loop_start, params.loop_end);
        let stated = SampleMetadata {
            tuning: Tuning::nearest(
                MidiNote::new(params.root_midi.min(super::TOP_KEY)),
                params.fine_cents,
            ),
            looped: looped.and_then(|(start, end)| Loop::new(params.loop_mode, start, end)),
            slices: self.slices.clone(),
            ..sample.stated().clone()
        };
        stated.within(frames)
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

impl NoiseModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        color: NoiseColor::White,
        highpass_hz: 20.0,
        lowpass_hz: 20_000.0,
        level: 0.5,
    };
}

impl Default for NoiseModule {
    fn default() -> Self {
        Self::DEFAULT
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

impl EnvModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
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
    };
}

impl Default for EnvModule {
    fn default() -> Self {
        Self::DEFAULT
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

impl LfoModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        shape: LfoShape::Sine,
        rate_hz: 1.0,
        sync: false,
        division_steps: 16.0,
        retrigger: true,
        bipolar: true,
    };
}

impl Default for LfoModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl LfoModule {
    #[inline]
    pub fn effective_hz(&self, bpm: Bpm) -> f64 {
        if self.sync {
            (bpm.as_f64() / 15.0) / f64::from(self.division_steps.max(0.25))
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
            LfoShape::Sine => cadence_dsp::osc::ideal_waveform(Waveform::Sine, p, 0.5),
            LfoShape::Triangle => cadence_dsp::osc::ideal_waveform(Waveform::Triangle, p, 0.5),
            LfoShape::Saw => cadence_dsp::osc::ideal_waveform(Waveform::Saw, p, 0.5),
            LfoShape::Square => cadence_dsp::osc::ideal_waveform(Waveform::Pulse, p, 0.5),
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
    pub fn eval_at_steps(&self, clock_steps: f64, bpm: Bpm) -> f64 {
        let safe_steps = if clock_steps.is_finite() {
            clock_steps.max(0.0)
        } else {
            0.0
        };
        let phase = if self.sync {
            cadence_dsp::osc::phase_wrap(safe_steps / f64::from(self.division_steps.max(0.25)))
        } else {
            let seconds = safe_steps * bpm.step_seconds();
            cadence_dsp::osc::phase_wrap(seconds * f64::from(self.rate_hz))
        };
        let hold = if self.shape == LfoShape::SampleHold {
            let cycle = if self.sync {
                (safe_steps / f64::from(self.division_steps.max(0.25))).floor() as u32
            } else {
                ((safe_steps * bpm.step_seconds()) * f64::from(self.rate_hz)).floor() as u32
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

impl FilterModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        mode: FilterMode::LowPass,
        cutoff_hz: 7_000.0,
        resonance: 0.12,
        drive: 0.0,
        key_tracking: 0.0,
        vel_amount: 0.0,
        mix: 1.0,
    };
}

impl Default for FilterModule {
    fn default() -> Self {
        Self::DEFAULT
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

impl VcaModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        gain: 1.0,
        bias: 0.0,
    };
}

impl Default for VcaModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A drive: a waveshaper of one of three circuits with an amount of asymmetry, a DC
/// block for the offset asymmetry leaves, a tone, an output level and a mix with the
/// sound that came in. A voice runs it as a `cadence_dsp::saturate::DriveStage`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveModule {
    pub mode: DriveMode,
    pub drive: f32,
    pub asymmetry: f32,
    /// Whether the offset the shape leaves is taken out. It stays unless this is set.
    pub block_dc: bool,
    pub tone_hz: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl DriveModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        mode: DriveMode::Tape,
        drive: 0.35,
        asymmetry: 0.0,
        block_dc: false,
        tone_hz: 12_000.0,
        output_db: 0.0,
        mix: 1.0,
    };
}

impl Default for DriveModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Lo-Fi bit-depth quantizer (`2..=24` bits) and sample-rate clock decimator (`500..=48000 Hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoFiModule {
    pub bits: f32,
    pub rate_hz: f32,
    pub mix: f32,
}

impl LoFiModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        bits: 12.0,
        rate_hz: 16_000.0,
        mix: 1.0,
    };
}

impl Default for LoFiModule {
    fn default() -> Self {
        Self::DEFAULT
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

impl ResonatorModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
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
    };
}

impl Default for ResonatorModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Minimum `OutModule::gain_db` in decibels shared by parameter metadata and `OutNode`.
pub const OUT_MIN_GAIN_DB: f32 = -36.0;
/// Maximum `OutModule::gain_db` in decibels shared by parameter metadata and `OutNode`.
pub const OUT_MAX_GAIN_DB: f32 = 12.0;

/// Where a zone's sound leaves its graph: a level, a place between left and right, and
/// a spread of the voices across them.
/// A zone's [graph](super::Graph) has exactly one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutModule {
    pub gain_db: f32,
    pub pan: f32,
    pub spread: f32,
}

impl OutModule {
    /// The settings a new one starts with.
    pub(super) const DEFAULT: Self = Self {
        gain_db: 0.0,
        pan: 0.0,
        spread: 0.0,
    };
}

impl Default for OutModule {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The most bytes of text a sampler names its file by.
pub const MAX_PATH_BYTES: usize = 1024;

/// Why a module's settings cannot go in a zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Malformed {
    /// A parameter holds a value its specification refuses.
    Param(Unfit<ModuleParam>),
    /// A sampler names its file by nothing, by more than [`MAX_PATH_BYTES`] of text, or
    /// with a control character.
    Path,
    /// A sampler plays from at or past where it stops.
    Crop,
}

/// One module in a zone: which it is, what it is called, what kind it is and how that
/// kind is set, and whether the signal passes it by.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub id: ModuleId,
    pub name: PartName,
    pub kind: ModuleKind,
    pub bypassed: bool,
}

impl Module {
    pub fn new(id: ModuleId, name: PartName, kind: ModuleKind) -> Self {
        Self {
            id,
            name,
            kind,
            bypassed: false,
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

    pub const fn column(&self) -> Column {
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

    /// These settings as they go in a zone, with every parameter at the value its
    /// specification holds for it, or why they cannot: a parameter whose specification
    /// holds none, or a sampler that does not name its file sensibly or play forwards.
    /// A sampler's loop is whatever pair of markers is written, which a voice plays as
    /// [`played_loop`] plays it, so holding the settings neither refuses nor changes it,
    /// in whatever order its parameters are held.
    pub fn check(mut self) -> Result<Self, Malformed> {
        let params = self.params();
        self.settings_mut().hold(params).map_err(Malformed::Param)?;
        if let Self::Sampler(sampler) = &self {
            if let Some(path) = &sampler.path {
                let named = !path.trim().is_empty()
                    && path.len() <= MAX_PATH_BYTES
                    && !path.chars().any(char::is_control);
                if !named {
                    return Err(Malformed::Path);
                }
            }
            if !sampler.params.crop_fits() {
                return Err(Malformed::Crop);
            }
        }
        Ok(self)
    }

    /// Whether these settings go in a zone as they are: each parameter at a value its
    /// specification holds as it is, and a sampler naming no file and cropped as a zone
    /// takes it. A built-in instrument's modules are asked when the program is built.
    pub(crate) const fn is_held(&self) -> bool {
        match self {
            Self::Vco(settings) => settings.is_held(),
            Self::Sampler(sampler) => {
                sampler.params.is_held() && sampler.path.is_none() && sampler.params.crop_fits()
            }
            Self::Noise(settings) => settings.is_held(),
            Self::Env(settings) => settings.is_held(),
            Self::Lfo(settings) => settings.is_held(),
            Self::Filter(settings) => settings.is_held(),
            Self::Vca(settings) => settings.is_held(),
            Self::Drive(settings) => settings.is_held(),
            Self::LoFi(settings) => settings.is_held(),
            Self::Resonator(settings) => settings.is_held(),
            Self::Out(settings) => settings.is_held(),
        }
    }
}

/// The settings of one kind of module, by the parameter that names each.
pub(crate) trait Settings {
    /// The value of a parameter, or nothing when this kind has no such parameter.
    fn param(&self, param: ModuleParam) -> Option<f32>;
    /// Stores a value that the parameter's specification has accepted. A
    /// parameter this kind does not have is left alone.
    fn store(&mut self, param: ModuleParam, value: f32);
}

impl dyn Settings + '_ {
    /// Sets a parameter to the value its specification holds for `value`.
    pub(crate) fn set_param(&mut self, param: ModuleParam, value: f32) -> Result<(), ParamError> {
        if self.param(param).is_none() {
            return Err(ParamError::Absent);
        }
        let held = param.spec().check(value)?;
        self.store(param, held);
        Ok(())
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`, as the
    /// settings of `kind` have it, so a place that is not a number puts it where a new
    /// module of that kind has it. A parameter the kind does not have is left alone.
    /// Nothing is made or allocated: the dial is lent from the kind's table.
    pub(crate) fn set_position(&mut self, kind: ModuleKindTag, param: ModuleParam, position: f32) {
        if let Some(dial) = kind.dial(param) {
            self.store(param, dial.denormalize(position));
        }
    }

    /// Puts each of `params` that these settings have at the value its specification
    /// holds for it, or gives the first whose specification holds none.
    pub(crate) fn hold(&mut self, params: &[ModuleParam]) -> Result<(), Unfit<ModuleParam>> {
        for &param in params {
            if let Some(value) = self.param(param) {
                let held = param.spec().check(value);
                let held = held.map_err(|refusal| Unfit { param, refusal })?;
                self.store(param, held);
            }
        }
        Ok(())
    }
}

/// The one statement of which parameters a kind of module has: for each kind, its
/// parameters in the order its faceplate shows them, and the field of its settings that
/// holds each, read and stored as its sort says, with any field that is no parameter
/// named apart. From it come the kind's list of parameters, the reading and the storing
/// of each, and each one's dial resting where a new module of the kind has it, made
/// when the program is built. A table that lists a parameter twice, names no entry for a
/// field, or starts a new module at a setting its parameter does not hold as it is, does
/// not build, and says which kind and which parameter.
macro_rules! settings_table {
    (
        $(
            $module:ident {
                $( $param:ident => $field:ident : $sort:tt $( ($enum_ty:ty) )? ),+ $(,)?
            } $( apart { $( $apart:ident ),+ $(,)? } )?
        ),+ $(,)?
    ) => {
        $(
            impl $module {
                /// Its parameters, in the order its faceplate shows them.
                const PARAMS: &'static [ModuleParam] = &[$( ModuleParam::$param ),+];

                /// The value of a parameter, or nothing when this kind has no such
                /// parameter.
                const fn read(&self, param: ModuleParam) -> Option<f32> {
                    match param {
                        $( ModuleParam::$param => Some(settings_table!(@read self.$field, $sort)), )+
                        _ => None,
                    }
                }

                /// Whether each parameter is at a value its specification holds as it
                /// is, so that holding these settings leaves them as they are.
                const fn is_held(&self) -> bool {
                    $( held_as_written(
                        ModuleParam::$param.spec(),
                        settings_table!(@read self.$field, $sort),
                    ) && )+ true
                }

                /// What a parameter may be, resting where a new module of this kind
                /// has it, or nothing when this kind has no such parameter.
                const fn dial(param: ModuleParam) -> Option<&'static Spec<'static>> {
                    match param {
                        $(
                            ModuleParam::$param => Some(const {
                                let rest = settings_table!(@read Self::DEFAULT.$field, $sort);
                                &ModuleParam::$param.spec().resting_at(rest)
                            }),
                        )+
                        _ => None,
                    }
                }
            }

            const _: () = {
                // Every field is a parameter's or is named apart, each once.
                let _ = $module {
                    $( $field: $module::DEFAULT.$field, )+
                    $( $( $apart: $module::DEFAULT.$apart, )+ )?
                };
                let listed = [$( ModuleParam::$param as usize ),+];
                $(
                    assert!(
                        listed_once(&listed, ModuleParam::$param as usize),
                        concat!(
                            "the module table lists ", stringify!($param), " of ",
                            stringify!($module), " more than once",
                        ),
                    );
                    assert!(
                        held_as_written(
                            ModuleParam::$param.spec(),
                            settings_table!(@read $module::DEFAULT.$field, $sort),
                        ),
                        concat!(
                            "the module table: a new ", stringify!($module), " starts its ",
                            stringify!($param), " at a value its specification does not hold as it is",
                        ),
                    );
                )+
            };

            impl Settings for $module {
                fn param(&self, param: ModuleParam) -> Option<f32> {
                    self.read(param)
                }

                fn store(&mut self, param: ModuleParam, value: f32) {
                    match param {
                        $( ModuleParam::$param => {
                            self.$field = settings_table!(@write $param, value, $sort $( ($enum_ty) )?);
                        } )+
                        _ => {}
                    }
                }
            }
        )+
    };
    (@read $val:expr, f32) => { $val };
    (@read $val:expr, u8) => { $val as f32 };
    (@read $val:expr, i16) => { $val as f32 };
    (@read $val:expr, bool) => { if $val { 1.0 } else { 0.0 } };
    (@read $val:expr, choice) => { $val as usize as f32 };
    (@write $param:ident, $val:expr, f32) => { $val };
    (@write $param:ident, $val:expr, u8) => { $val.round() as u8 };
    (@write $param:ident, $val:expr, i16) => { $val.round() as i16 };
    (@write $param:ident, $val:expr, bool) => { $val >= 0.5 };
    (@write $param:ident, $val:expr, choice($enum_ty:ty)) => { <$enum_ty>::from_index($val.round().max(0.0) as usize) };
    (@write $param:ident, $val:expr, choice) => {
        compile_error!(concat!(
            "the module table: the choice ", stringify!($param),
            " names the type it is stored as, as `", stringify!($param), " => field : choice(Type)`",
        ))
    };
}

settings_table! {
    VcoModule {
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
    SamplerParams {
        RootMidi   => root_midi : u8,
        CoarseTune => coarse_semitones : i16,
        Fine       => fine_cents : f32,
        LoopMode   => loop_mode : choice(SampleLoopMode),
        LoopXfade  => loop_xfade_ms : f32,
        OneShot    => one_shot : bool,
        Level      => level : f32,
    } apart { sample_start, sample_end, loop_start, loop_end },
    NoiseModule {
        NoiseColor => color : choice(NoiseColor),
        HighpassHz => highpass_hz : f32,
        LowpassHz  => lowpass_hz : f32,
        Level      => level : f32,
    },
    EnvModule {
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
    LfoModule {
        LfoShape     => shape : choice(LfoShape),
        LfoRate      => rate_hz : f32,
        LfoSync      => sync : bool,
        LfoDivision  => division_steps : f32,
        LfoRetrigger => retrigger : bool,
        LfoBipolar   => bipolar : bool,
    },
    FilterModule {
        FilterMode => mode : choice(FilterMode),
        Cutoff     => cutoff_hz : f32,
        Resonance  => resonance : f32,
        Drive      => drive : f32,
        KeyTrack   => key_tracking : f32,
        VelAmount  => vel_amount : f32,
        Mix        => mix : f32,
    },
    VcaModule {
        VcaGain => gain : f32,
        VcaBias => bias : f32,
    },
    DriveModule {
        DriveMode => mode : choice(DriveMode),
        Drive     => drive : f32,
        Asymmetry => asymmetry : f32,
        BlockDc   => block_dc : bool,
        ToneHz    => tone_hz : f32,
        OutputDb  => output_db : f32,
        Mix       => mix : f32,
    },
    LoFiModule {
        Bits         => bits : f32,
        SampleRateHz => rate_hz : f32,
        Mix          => mix : f32,
    },
    ResonatorModule {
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
    OutModule {
        GainDb => gain_db : f32,
        Pan    => pan : f32,
        Spread => spread : f32,
    },
}

/// The settings of one kind of module, apart from which file a sampler plays: what a
/// voice copies when a note starts, and moves while the note sounds.
pub trait ModuleSettings: Copy {
    /// The kind of module these are the settings of.
    const KIND: ModuleKindTag;

    /// These settings of a module, or nothing when the module is of another kind.
    fn of(kind: &ModuleKind) -> Option<Self>;

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A parameter
    /// these settings do not have is left alone. Nothing is allocated.
    fn set_position(&mut self, param: ModuleParam, position: f32);

    /// Takes from `written` every setting that reaches a sounding voice at once (see
    /// [`UpdatePolicy::Continuous`]), but for those `held` names. Nothing is allocated.
    fn follow(&mut self, written: &Self, held: impl Fn(ModuleParam) -> bool);
}

/// Lists the settings of each kind beside the kind, and how a module of that kind
/// gives them.
macro_rules! impl_module_settings {
    ($($settings:ty => $kind:ident(|$module:ident| $given:expr)),+ $(,)?) => {
        $(
            impl ModuleSettings for $settings {
                const KIND: ModuleKindTag = ModuleKindTag::$kind;

                fn of(kind: &ModuleKind) -> Option<Self> {
                    match kind {
                        ModuleKind::$kind($module) => Some($given),
                        _ => None,
                    }
                }

                fn set_position(&mut self, param: ModuleParam, position: f32) {
                    (self as &mut dyn Settings).set_position(Self::KIND, param, position);
                }

                fn follow(&mut self, written: &Self, held: impl Fn(ModuleParam) -> bool) {
                    for &param in Self::KIND.params() {
                        if param.policy() != UpdatePolicy::Continuous || held(param) {
                            continue;
                        }
                        if let Some(value) = written.param(param) {
                            self.store(param, value);
                        }
                    }
                }
            }
        )+
    };
}

impl_module_settings!(
    VcoModule => Vco(|m| *m),
    SamplerParams => Sampler(|m| m.params),
    NoiseModule => Noise(|m| *m),
    EnvModule => Env(|m| *m),
    LfoModule => Lfo(|m| *m),
    FilterModule => Filter(|m| *m),
    VcaModule => Vca(|m| *m),
    DriveModule => Drive(|m| *m),
    LoFiModule => LoFi(|m| *m),
    ResonatorModule => Resonator(|m| *m),
    OutModule => Out(|m| *m),
);

impl ModuleKind {
    pub(crate) fn settings(&self) -> &dyn Settings {
        match self {
            Self::Vco(m) => m,
            Self::Sampler(m) => &m.params,
            Self::Noise(m) => m,
            Self::Env(m) => m,
            Self::Lfo(m) => m,
            Self::Filter(m) => m,
            Self::Vca(m) => m,
            Self::Drive(m) => m,
            Self::LoFi(m) => m,
            Self::Resonator(m) => m,
            Self::Out(m) => m,
        }
    }

    pub(crate) fn settings_mut(&mut self) -> &mut dyn Settings {
        match self {
            Self::Vco(m) => m,
            Self::Sampler(m) => &mut m.params,
            Self::Noise(m) => m,
            Self::Env(m) => m,
            Self::Lfo(m) => m,
            Self::Filter(m) => m,
            Self::Vca(m) => m,
            Self::Drive(m) => m,
            Self::LoFi(m) => m,
            Self::Resonator(m) => m,
            Self::Out(m) => m,
        }
    }

    /// The value of a parameter, or nothing when this kind of module has no
    /// such parameter.
    pub fn param(&self, param: ModuleParam) -> Option<f32> {
        self.settings().param(param)
    }

    /// Sets a parameter to a value its specification accepts.
    pub fn set_param(&mut self, param: ModuleParam, value: f32) -> Result<(), ParamError> {
        self.settings_mut().set_param(param, value)
    }

    /// Moves a parameter to a place along its dial, from `0.0` to `1.0`. A
    /// parameter this kind does not have is left alone. Nothing is allocated.
    pub fn set_position(&mut self, param: ModuleParam, position: f32) {
        let kind = self.tag();
        self.settings_mut().set_position(kind, param, position);
    }
}

/// What the amount of a cable may be. Its destination decides: the input it
/// arrives at, and for a control input the kind of module that input is on.
pub const fn cable_amount_spec(target: ModuleKindTag, port: InPort) -> &'static Spec<'static> {
    const fn level() -> Spec<'static> {
        Spec::linear(-2.0, 2.0, &unit::Percent::BIPOLAR, TWO_HUNDREDTHS_OR_TENTH).resting_at(1.0)
    }
    const fn depth(rest: f32) -> Spec<'static> {
        Spec::linear(-1.0, 1.0, &unit::Percent::BIPOLAR, TWO_HUNDREDTHS_OR_TENTH).resting_at(rest)
    }
    match port {
        InPort::In => const { &level() },
        InPort::PitchCv => {
            const {
                &Spec::linear(-48.0, 48.0, &unit::Semitones::FRACTIONAL, ONE_OR_TWELVE)
                    .resting_at(12.0)
            }
        }
        InPort::FmIn => const { &depth(0.35) },
        InPort::PwCv => {
            const {
                &Spec::linear(
                    -0.45,
                    0.45,
                    &unit::Percent::BIPOLAR,
                    TWO_HUNDREDTHS_OR_TENTH,
                )
                .resting_at(0.20)
            }
        }
        InPort::TrigIn => {
            const {
                &Spec::linear(
                    -2.0,
                    2.0,
                    &unit::Plain::SIGNED,
                    Step::quanta(20.0, 1.0, 5.0),
                )
                .resting_at(1.0)
            }
        }
        InPort::Cv => match target {
            ModuleKindTag::Filter => {
                const {
                    &Spec::linear(-6.0, 6.0, &unit::Octaves::PLAIN, TWENTIETH_OR_HALF)
                        .resting_at(2.0)
                }
            }
            ModuleKindTag::Drive | ModuleKindTag::Out => const { &depth(0.5) },
            ModuleKindTag::Resonator => const { &depth(0.35) },
            ModuleKindTag::Vca
            | ModuleKindTag::Vco
            | ModuleKindTag::Sampler
            | ModuleKindTag::Noise
            | ModuleKindTag::Lfo
            | ModuleKindTag::Env
            | ModuleKindTag::LoFi => const { &level() },
        },
    }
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
    let ref_depth = cable_amount_spec(target_kind, to_port)
        .default()
        .abs()
        .max(1e-4);
    let depth_factor = (amt / ref_depth).min(1.0).sqrt();
    (src * depth_factor).clamp(0.0, 1.0)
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

/// What drives each of a sampler's four markers. All four are sampled before
/// either edge of a pair moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameControls([FrameValue; SampleMarker::ALL.len()]);

impl FrameControls {
    pub fn get(&self, marker: SampleMarker) -> FrameValue {
        self.0[marker.to_index()]
    }

    pub fn set(&mut self, marker: SampleMarker, value: FrameValue) {
        self.0[marker.to_index()] = value;
    }
}

impl FromIterator<(SampleMarker, FrameValue)> for FrameControls {
    fn from_iter<I: IntoIterator<Item = (SampleMarker, FrameValue)>>(iter: I) -> Self {
        let mut controls = Self::default();
        for (marker, value) in iter {
            controls.set(marker, value);
        }
        controls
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
    fn a_sampler_that_loops_is_held_by_its_key_and_keeps_one_shot_as_it_was_set() {
        let mut backwards = SamplerParams {
            loop_start: 400,
            loop_end: 100,
            ..Default::default()
        };
        assert!(backwards.one_shot && backwards.plays_once());
        backwards.set_loop_mode(SampleLoopMode::Forward);
        assert!(backwards.one_shot && !backwards.plays_once());
        backwards.set_loop_mode(SampleLoopMode::Off);
        assert!(backwards.plays_once());

        let mut playable = SamplerParams {
            loop_start: 100,
            loop_end: 400,
            one_shot: false,
            ..Default::default()
        };
        playable.set_loop_mode(SampleLoopMode::PingPong);
        assert_eq!((playable.loop_start, playable.loop_end), (100, 400));
        playable.set_loop_mode(SampleLoopMode::Off);
        assert!(!playable.one_shot && !playable.plays_once());

        // Each parameter sets itself and no other.
        let mut kind = ModuleKind::Sampler(SamplerModule::default());
        assert_eq!(kind.param(ModuleParam::OneShot), Some(1.0));
        kind.set_param(ModuleParam::LoopMode, 1.0).unwrap();
        assert_eq!(kind.param(ModuleParam::OneShot), Some(1.0));
        kind.set_param(ModuleParam::OneShot, 0.0).unwrap();
        assert_eq!(kind.param(ModuleParam::LoopMode), Some(1.0));
    }

    #[test]
    fn an_unmarked_crop_can_play_without_creating_a_kit_pad() {
        let mut smp = SamplerModule {
            path: Some("kick.wav".into()),
            params: SamplerParams {
                sample_start: 64,
                sample_end: 128,
                ..Default::default()
            },
            slices: [0, 128]
                .map(|frame| crate::sample::SampleSlice { frame, label: None })
                .into_iter()
                .collect(),
        };
        assert!(smp.visible_markers(256).next().is_none());
        assert_eq!(
            crate::instrument::Instrument::from_slices("Kit", &smp, 256, None),
            Err(crate::instrument::samples::Refused::NoSlices)
        );
        smp.params.sample_end = 0;
        let marker = smp.visible_markers(256).next().unwrap();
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
        let controls: FrameControls = [
            (SampleMarker::Start, FrameValue::Native(1_231)),
            (SampleMarker::End, FrameValue::Native(0)),
            (SampleMarker::LoopStart, FrameValue::Native(1_525)),
            (SampleMarker::LoopEnd, FrameValue::Native(99_999)),
        ]
        .into_iter()
        .collect();
        params.apply_frame_controls(controls, 0);
        assert_eq!(params, base);
        params.apply_frame_controls(Default::default(), 3_001);
        assert_eq!(params, base);
        params.apply_frame_controls(controls, 3_001);
        // An end pinned at 0 is left open, and a voice plays to the sample's end.
        assert_eq!((params.sample_start, params.sample_end), (1_231, 0));
        assert_eq!(params.played(3_001), (1_231, 3_001));
        assert_eq!((params.loop_start, params.loop_end), (1_525, 3_001));
        let long = 16_777_219;
        params.apply_frame_controls(
            [
                (SampleMarker::Start, FrameValue::Native(long - 2)),
                (SampleMarker::End, FrameValue::Native(0)),
            ]
            .into_iter()
            .collect(),
            long,
        );
        assert_eq!((params.sample_start, params.sample_end), (long - 2, 0));
        assert_eq!(params.played(long), (long - 2, long));
    }

    #[test]
    fn a_marker_follows_a_normalized_source_along_the_same_dial_it_shows() {
        let mut params = SamplerParams {
            sample_start: 0,
            sample_end: 0,
            ..Default::default()
        };
        let shown = params.marker(SampleMarker::Start, 4_000).unwrap();
        let frame = shown.spec().denormalize(0.25) as usize;
        params.apply_frame_controls(
            [(SampleMarker::Start, FrameValue::Normalized(0.25))]
                .into_iter()
                .collect(),
            4_000,
        );
        assert_eq!((frame, params.sample_start), (1_000, 1_000));
    }

    #[test]
    fn a_marker_is_measured_against_the_sample_and_stops_short_of_its_partner() {
        use cadence_notation::spec::{Direction, Stride};
        let mut state = SamplerParams {
            sample_start: 20,
            sample_end: 0,
            loop_start: 30,
            loop_end: 200,
            ..SamplerParams::default()
        };
        assert_eq!(state.marker(SampleMarker::End, 0), None);
        assert_eq!(state.move_marker(SampleMarker::End, 50, 0), None);

        // The dial runs along this sample, though the stored loop end lies beyond it.
        let end = state.marker(SampleMarker::End, 100).unwrap();
        assert_eq!((end.frame(), end.reach()), (100, (21, 100)));
        assert_eq!(end.spec().normalize(end.frame() as f32), 1.0);
        assert_eq!(end.spec().denormalize(0.5), 50.0);
        assert_eq!(end.spec().write(100.0), "End");
        assert_eq!(end.spec().write(50.0), "50 (50%)");
        assert_eq!(end.spec().read("end"), Ok(100.0));

        let start = state.marker(SampleMarker::Start, 100).unwrap();
        let wanted = start.spec().denormalize(1.0) as usize;
        assert_eq!(wanted, 100);
        assert_eq!(
            state.move_marker(SampleMarker::Start, wanted, 100),
            Some(99)
        );
        // The loop's markers sit where a voice plays the loop on this sample: its end, at
        // the sample's end, which a loop's end reaches no further than.
        let gap = Loop::MIN_FRAMES;
        let loop_end = state.marker(SampleMarker::LoopEnd, 100).unwrap();
        assert_eq!((loop_end.frame(), loop_end.reach()), (100, (30 + gap, 100)));
        assert_eq!(
            state.move_marker(SampleMarker::LoopStart, 150, 100),
            Some(100 - gap)
        );
        assert_eq!((state.loop_start, state.loop_end), (100 - gap, 100));

        let loop_end = state.marker(SampleMarker::LoopEnd, 100).unwrap();
        let nudged = loop_end
            .spec()
            .nudge(100.0, Direction::Down, Stride::Coarse) as usize;
        assert_eq!(nudged, 36);
        assert_eq!(
            state.move_marker(SampleMarker::LoopEnd, nudged, 100),
            Some(100)
        );
        assert_eq!((state.loop_start, state.loop_end), (100 - gap, 100));
    }

    #[test]
    fn a_sampler_loop_holds_the_fewest_frames_a_loop_holds() {
        let gap = Loop::MIN_FRAMES;
        let state = SamplerParams {
            sample_start: 100,
            sample_end: 900,
            loop_start: 300,
            loop_end: 600,
            ..SamplerParams::default()
        };
        // A loop marker stops that far short of its partner; what plays, one frame.
        let reach = |marker| state.marker(marker, 1_000).unwrap().reach();
        assert_eq!(reach(SampleMarker::LoopEnd).0, 300 + gap);
        assert_eq!(reach(SampleMarker::LoopStart).1, 600 - gap);
        assert_eq!(reach(SampleMarker::End).0, 101);
        assert_eq!(reach(SampleMarker::Start).1, 899);
        let mut moved = state;
        assert_eq!(
            moved.move_marker(SampleMarker::LoopEnd, 301, 1_000),
            Some(300 + gap)
        );
        assert_eq!(
            moved.move_marker(SampleMarker::LoopStart, 599, 1_000),
            Some(300)
        );

        // A loop's markers set together are stored as a voice plays them: the end gives
        // way to the start, and the start moves back only as far as the sample needs.
        let set = |pairs: [(SampleMarker, usize); 2]| {
            let mut set = state;
            let native = pairs.map(|(marker, frame)| (marker, FrameValue::Native(frame)));
            set.apply_frame_controls(native.into_iter().collect(), 1_000);
            set
        };
        let looped = set([(SampleMarker::LoopStart, 400), (SampleMarker::LoopEnd, 401)]);
        assert_eq!((looped.loop_start, looped.loop_end), (400, 400 + gap));
        let looped = set([(SampleMarker::LoopStart, 999), (SampleMarker::LoopEnd, 1)]);
        assert_eq!((looped.loop_start, looped.loop_end), (1_000 - gap, 1_000));
        let cropped = set([(SampleMarker::Start, 400), (SampleMarker::End, 401)]);
        assert_eq!((cropped.sample_start, cropped.sample_end), (400, 401));
    }

    /// Loops as they may be stored on a sampler of a sample of 1,000 frames: shorter than
    /// a loop's fewest frames, ending where or before it starts, left open, and long.
    const STORED_LOOPS: [(usize, usize); 6] = [
        (300, 301),
        (300, 300),
        (400, 100),
        (999, 1_000),
        (300, 0),
        (300, 600),
    ];

    fn sampler_looping(mode: SampleLoopMode, (loop_start, loop_end): (usize, usize)) -> ModuleKind {
        ModuleKind::Sampler(SamplerModule {
            params: SamplerParams {
                loop_mode: mode,
                loop_start,
                loop_end,
                ..SamplerParams::default()
            },
            ..SamplerModule::default()
        })
    }

    fn sampler_params(kind: &ModuleKind) -> SamplerParams {
        match kind {
            ModuleKind::Sampler(sampler) => sampler.params,
            _ => unreachable!(),
        }
    }

    #[test]
    fn choosing_a_loop_mode_leaves_the_loops_markers_as_they_are() {
        for pair in STORED_LOOPS {
            let modes = SampleLoopMode::ALL;
            for (from, to) in modes.iter().flat_map(|from| modes.map(|to| (*from, to))) {
                let context = format!("{pair:?}, {from:?} to {to:?}");
                let kind = sampler_looping(from, pair);
                let before = sampler_params(&kind);
                let shown = |params: SamplerParams| {
                    [SampleMarker::LoopStart, SampleMarker::LoopEnd]
                        .map(|marker| params.marker(marker, 1_000).map(|shown| shown.frame()))
                };

                let mut set = before;
                set.set_loop_mode(to);
                let mut chosen = kind.clone();
                chosen
                    .set_param(ModuleParam::LoopMode, to.to_index() as f32)
                    .unwrap();
                for after in [set, sampler_params(&chosen)] {
                    assert_eq!(after.loop_mode, to, "{context}");
                    assert_eq!((after.loop_start, after.loop_end), pair, "{context}");
                    assert_eq!(shown(after), shown(before), "{context}");
                }
            }
        }
    }

    #[test]
    fn holding_a_samplers_settings_gives_back_its_loop_as_written_in_any_order() {
        for pair in STORED_LOOPS {
            for mode in SampleLoopMode::ALL {
                let context = format!("{pair:?}, {mode:?}");
                let written = sampler_looping(mode, pair);
                // In the order of its table.
                let held = written.clone().check().unwrap();
                assert_eq!(held, written, "{context}");
                // In the order opposite.
                let mut reversed = written.clone();
                let mut order = reversed.params().to_vec();
                order.reverse();
                reversed.settings_mut().hold(&order).unwrap();
                assert_eq!(reversed, written, "{context}");
                // The mode chosen before the loop is written, and after.
                let mut mode_first = sampler_looping(SampleLoopMode::Off, (0, 0));
                mode_first
                    .set_param(ModuleParam::LoopMode, mode.to_index() as f32)
                    .unwrap();
                if let ModuleKind::Sampler(sampler) = &mut mode_first {
                    (sampler.params.loop_start, sampler.params.loop_end) = pair;
                }
                let mut mode_last = sampler_looping(SampleLoopMode::Off, pair);
                mode_last
                    .set_param(ModuleParam::LoopMode, mode.to_index() as f32)
                    .unwrap();
                for held in [mode_first, mode_last] {
                    assert_eq!(held.check().unwrap(), written, "{context}");
                }
            }
        }
    }

    #[test]
    fn a_sampler_stored_with_a_short_loop_shows_and_restates_the_loop_a_voice_plays() {
        let gap = Loop::MIN_FRAMES;
        let sample = sample_stating(1_000, SampleMetadata::default());
        // Shorter than a loop's fewest frames, and ending before it starts: the end gives
        // way to the start.
        for (pair, played) in [
            ((300, 301), (300, 300 + gap)),
            ((400, 100), (400, 400 + gap)),
        ] {
            assert_eq!(played_loop(0, 1_000, pair.0, pair.1), Some(played));
            for mode in [SampleLoopMode::Forward, SampleLoopMode::PingPong] {
                let mut kind = sampler_looping(SampleLoopMode::Off, pair);
                kind.set_param(ModuleParam::LoopMode, mode.to_index() as f32)
                    .unwrap();
                let ModuleKind::Sampler(sampler) = kind.check().unwrap() else {
                    unreachable!()
                };
                let params = sampler.params;
                assert_eq!((params.loop_start, params.loop_end), pair);
                let shown = |marker| params.marker(marker, 1_000).unwrap().frame();
                assert_eq!(
                    (shown(SampleMarker::LoopStart), shown(SampleMarker::LoopEnd)),
                    played,
                    "{pair:?}, {mode:?}"
                );
                let looped = Loop::new(mode, played.0, played.1);
                assert!(looped.is_some());
                assert_eq!(
                    sampler.restated(&sample).looped,
                    looped,
                    "{pair:?}, {mode:?}"
                );
            }
        }
    }

    #[test]
    fn each_kind_of_module_shows_its_parameters_in_its_faceplate_order() {
        let faceplate = |kind: ModuleKindTag| -> Vec<&str> {
            kind.params().iter().map(|param| param.slug()).collect()
        };
        assert_eq!(
            faceplate(ModuleKindTag::Vco),
            [
                "waveform",
                "tune",
                "fine",
                "pulse_width",
                "phase",
                "level",
                "vco_pitch_track",
                "fixed_hz",
                "unison_voices",
                "unison_detune",
                "unison_width",
            ]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Sampler),
            [
                "root_midi",
                "coarse_tune",
                "fine",
                "loop_mode",
                "loop_xfade",
                "one_shot",
                "level"
            ]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Noise),
            ["noise_color", "highpass_hz", "lowpass_hz", "level"]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Env),
            [
                "env_mode",
                "attack",
                "hold",
                "decay",
                "sustain",
                "release",
                "trigger_mode",
                "delay_ms",
                "bursts",
                "burst_spacing_ms",
            ]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Lfo),
            [
                "lfo_shape",
                "lfo_rate",
                "lfo_sync",
                "lfo_division",
                "lfo_retrigger",
                "lfo_bipolar"
            ]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Filter),
            [
                "filter_mode",
                "cutoff",
                "resonance",
                "drive",
                "key_track",
                "vel_amount",
                "mix"
            ]
        );
        assert_eq!(faceplate(ModuleKindTag::Vca), ["vca_gain", "vca_bias"]);
        assert_eq!(
            faceplate(ModuleKindTag::Drive),
            [
                "drive_mode",
                "drive",
                "asymmetry",
                "dc_block",
                "tone_hz",
                "output_db",
                "mix"
            ]
        );
        assert_eq!(
            faceplate(ModuleKindTag::LoFi),
            ["bits", "sample_rate_hz", "mix"]
        );
        assert_eq!(
            faceplate(ModuleKindTag::Resonator),
            [
                "resonator_mode",
                "vco_pitch_track",
                "tune",
                "fine",
                "fixed_hz",
                "structure",
                "resonator_decay",
                "brightness",
                "position",
                "mix",
            ]
        );
        assert_eq!(faceplate(ModuleKindTag::Out), ["gain_db", "pan", "spread"]);
        assert_eq!(ModuleKindTag::ALL.len(), 11);
    }

    /// Where each of the parameters of `kind` rests, in its faceplate order, having
    /// found a new module of the kind holding each where its dial rests.
    fn rests(kind: ModuleKindTag) -> Vec<(ModuleParam, f32)> {
        let new = kind.default_kind();
        let rest = |&param: &ModuleParam| {
            let rest = kind.spec(param).map(|dial| dial.default());
            assert_eq!(new.param(param), rest, "{kind:?} {param:?}");
            (param, rest.unwrap_or(f32::NAN))
        };
        kind.params().iter().map(rest).collect()
    }

    #[test]
    fn a_new_module_starts_where_its_kind_rests_each_dial() {
        use ModuleParam as P;
        let choice = |index: usize| index as f32;
        assert_eq!(
            rests(ModuleKindTag::Vco),
            [
                (P::Waveform, choice(Waveform::Saw.to_index())),
                (P::Tune, 0.0),
                (P::Fine, 0.0),
                (P::PulseWidth, 0.5),
                (P::Phase, 0.0),
                (P::Level, 0.75),
                (
                    P::VcoPitchTrack,
                    choice(PitchTracking::Chromatic.to_index())
                ),
                (P::FixedHz, 440.0),
                (P::UnisonVoices, 1.0),
                (P::UnisonDetune, 12.0),
                (P::UnisonWidth, 0.7),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Sampler),
            [
                (P::RootMidi, 60.0),
                (P::CoarseTune, 0.0),
                (P::Fine, 0.0),
                (P::LoopMode, choice(SampleLoopMode::Off.to_index())),
                (P::LoopXfade, 4.0),
                (P::OneShot, 1.0),
                (P::Level, 1.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Noise),
            [
                (P::NoiseColor, choice(NoiseColor::White.to_index())),
                (P::HighpassHz, 20.0),
                (P::LowpassHz, 20_000.0),
                (P::Level, 0.5),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Env),
            [
                (P::EnvMode, choice(EnvMode::Adsr.to_index())),
                (P::Attack, 4.0),
                (P::Hold, 0.0),
                (P::Decay, 250.0),
                (P::Sustain, 0.7),
                (P::Release, 180.0),
                (P::TriggerMode, choice(TriggerMode::Gate.to_index())),
                (P::DelayMs, 0.0),
                (P::Bursts, 1.0),
                (P::BurstSpacingMs, 10.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Lfo),
            [
                (P::LfoShape, choice(LfoShape::Sine.to_index())),
                (P::LfoRate, 1.0),
                (P::LfoSync, 0.0),
                (P::LfoDivision, 16.0),
                (P::LfoRetrigger, 1.0),
                (P::LfoBipolar, 1.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Filter),
            [
                (P::FilterMode, choice(FilterMode::LowPass.to_index())),
                (P::Cutoff, 7_000.0),
                (P::Resonance, 0.12),
                (P::Drive, 0.0),
                (P::KeyTrack, 0.0),
                (P::VelAmount, 0.0),
                (P::Mix, 1.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Vca),
            [(P::VcaGain, 1.0), (P::VcaBias, 0.0)]
        );
        assert_eq!(
            rests(ModuleKindTag::Drive),
            [
                (P::DriveMode, choice(DriveMode::Tape.to_index())),
                (P::Drive, 0.35),
                (P::Asymmetry, 0.0),
                (P::BlockDc, 0.0),
                (P::ToneHz, 12_000.0),
                (P::OutputDb, 0.0),
                (P::Mix, 1.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::LoFi),
            [(P::Bits, 12.0), (P::SampleRateHz, 16_000.0), (P::Mix, 1.0)]
        );
        assert_eq!(
            rests(ModuleKindTag::Resonator),
            [
                (P::ResonatorMode, choice(ResonatorMode::String.to_index())),
                (
                    P::VcoPitchTrack,
                    choice(PitchTracking::Chromatic.to_index())
                ),
                (P::Tune, 0.0),
                (P::Fine, 0.0),
                (P::FixedHz, 440.0),
                (P::Structure, 0.5),
                (P::ResonatorDecay, 900.0),
                (P::Brightness, 0.65),
                (P::Position, 0.35),
                (P::Mix, 1.0),
            ]
        );
        assert_eq!(
            rests(ModuleKindTag::Out),
            [(P::GainDb, 0.0), (P::Pan, 0.0), (P::Spread, 0.0)]
        );
    }

    /// A new module of `kind` with each of `values` set through the kind's table, which
    /// gives a value for every parameter the kind has, in its faceplate order.
    fn set_each(kind: ModuleKindTag, values: &[(ModuleParam, f32)]) -> ModuleKind {
        let listed: Vec<ModuleParam> = values.iter().map(|&(param, _)| param).collect();
        assert_eq!(listed, kind.params(), "{kind:?}");
        let mut module = kind.default_kind();
        for &(param, value) in values {
            assert_eq!(module.set_param(param, value), Ok(()), "{kind:?} {param:?}");
        }
        module
    }

    #[test]
    fn each_parameter_of_a_module_is_stored_in_its_own_field() {
        use ModuleParam as P;
        let vco = [
            (P::Waveform, 3.0),
            (P::Tune, 7.0),
            (P::Fine, -13.0),
            (P::PulseWidth, 0.3),
            (P::Phase, 90.0),
            (P::Level, 0.6),
            (P::VcoPitchTrack, 1.0),
            (P::FixedHz, 220.0),
            (P::UnisonVoices, 3.0),
            (P::UnisonDetune, 25.0),
            (P::UnisonWidth, 0.4),
        ];
        let vco_written = VcoModule {
            waveform: Waveform::Pulse,
            tune_semitones: 7.0,
            fine_cents: -13.0,
            pulse_width: 0.3,
            phase_deg: 90.0,
            level: 0.6,
            pitch_tracking: PitchTracking::Fixed,
            fixed_hz: 220.0,
            unison_voices: 3,
            unison_detune_cents: 25.0,
            unison_width: 0.4,
        };
        assert_eq!(
            set_each(ModuleKindTag::Vco, &vco),
            ModuleKind::Vco(vco_written)
        );

        let sampler = [
            (P::RootMidi, 48.0),
            (P::CoarseTune, -5.0),
            (P::Fine, 20.0),
            (P::LoopMode, 1.0),
            (P::LoopXfade, 12.0),
            (P::OneShot, 0.0),
            (P::Level, 0.8),
        ];
        let sampler_written = SamplerParams {
            root_midi: 48,
            coarse_semitones: -5,
            fine_cents: 20.0,
            sample_start: 0,
            sample_end: 0,
            loop_mode: SampleLoopMode::Forward,
            loop_start: 0,
            loop_end: 0,
            loop_xfade_ms: 12.0,
            one_shot: false,
            level: 0.8,
        };
        assert_eq!(
            set_each(ModuleKindTag::Sampler, &sampler),
            ModuleKind::Sampler(SamplerModule {
                params: sampler_written,
                ..SamplerModule::DEFAULT
            })
        );

        let noise = [
            (P::NoiseColor, 1.0),
            (P::HighpassHz, 200.0),
            (P::LowpassHz, 9_000.0),
            (P::Level, 0.25),
        ];
        let noise_written = NoiseModule {
            color: NoiseColor::Pink,
            highpass_hz: 200.0,
            lowpass_hz: 9_000.0,
            level: 0.25,
        };
        assert_eq!(
            set_each(ModuleKindTag::Noise, &noise),
            ModuleKind::Noise(noise_written)
        );

        let env = [
            (P::EnvMode, 1.0),
            (P::Attack, 12.0),
            (P::Hold, 30.0),
            (P::Decay, 400.0),
            (P::Sustain, 0.5),
            (P::Release, 600.0),
            (P::TriggerMode, 1.0),
            (P::DelayMs, 40.0),
            (P::Bursts, 3.0),
            (P::BurstSpacingMs, 15.0),
        ];
        let env_written = EnvModule {
            mode: EnvMode::HoldDecay,
            attack_ms: 12.0,
            hold_ms: 30.0,
            decay_ms: 400.0,
            sustain: 0.5,
            release_ms: 600.0,
            trigger_mode: TriggerMode::OneShot,
            delay_ms: 40.0,
            bursts: 3,
            burst_spacing_ms: 15.0,
        };
        assert_eq!(
            set_each(ModuleKindTag::Env, &env),
            ModuleKind::Env(env_written)
        );

        // An LFO has three switches, so it is set twice: each pair of them is set apart
        // once.
        let lfo = |sync: f32, retrigger: f32, bipolar: f32| {
            let values = [
                (P::LfoShape, 3.0),
                (P::LfoRate, 2.5),
                (P::LfoSync, sync),
                (P::LfoDivision, 8.0),
                (P::LfoRetrigger, retrigger),
                (P::LfoBipolar, bipolar),
            ];
            set_each(ModuleKindTag::Lfo, &values)
        };
        let lfo_written = |sync: bool, retrigger: bool, bipolar: bool| {
            ModuleKind::Lfo(LfoModule {
                shape: LfoShape::Square,
                rate_hz: 2.5,
                sync,
                division_steps: 8.0,
                retrigger,
                bipolar,
            })
        };
        assert_eq!(lfo(1.0, 0.0, 1.0), lfo_written(true, false, true));
        assert_eq!(lfo(1.0, 1.0, 0.0), lfo_written(true, true, false));

        let filter = [
            (P::FilterMode, 2.0),
            (P::Cutoff, 1_200.0),
            (P::Resonance, 0.4),
            (P::Drive, 0.2),
            (P::KeyTrack, 0.5),
            (P::VelAmount, 1.5),
            (P::Mix, 0.75),
        ];
        let filter_written = FilterModule {
            mode: FilterMode::HighPass,
            cutoff_hz: 1_200.0,
            resonance: 0.4,
            drive: 0.2,
            key_tracking: 0.5,
            vel_amount: 1.5,
            mix: 0.75,
        };
        assert_eq!(
            set_each(ModuleKindTag::Filter, &filter),
            ModuleKind::Filter(filter_written)
        );

        let vca = [(P::VcaGain, 1.5), (P::VcaBias, 0.25)];
        let vca_written = VcaModule {
            gain: 1.5,
            bias: 0.25,
        };
        assert_eq!(
            set_each(ModuleKindTag::Vca, &vca),
            ModuleKind::Vca(vca_written)
        );

        let drive = [
            (P::DriveMode, 2.0),
            (P::Drive, 0.6),
            (P::Asymmetry, -0.3),
            (P::BlockDc, 1.0),
            (P::ToneHz, 5_000.0),
            (P::OutputDb, -3.0),
            (P::Mix, 0.9),
        ];
        let drive_written = DriveModule {
            mode: DriveMode::Fold,
            drive: 0.6,
            asymmetry: -0.3,
            block_dc: true,
            tone_hz: 5_000.0,
            output_db: -3.0,
            mix: 0.9,
        };
        assert_eq!(
            set_each(ModuleKindTag::Drive, &drive),
            ModuleKind::Drive(drive_written)
        );

        let lofi = [(P::Bits, 8.0), (P::SampleRateHz, 8_000.0), (P::Mix, 0.5)];
        let lofi_written = LoFiModule {
            bits: 8.0,
            rate_hz: 8_000.0,
            mix: 0.5,
        };
        assert_eq!(
            set_each(ModuleKindTag::LoFi, &lofi),
            ModuleKind::LoFi(lofi_written)
        );

        let resonator = [
            (P::ResonatorMode, 3.0),
            (P::VcoPitchTrack, 1.0),
            (P::Tune, -7.0),
            (P::Fine, 33.0),
            (P::FixedHz, 330.0),
            (P::Structure, 0.2),
            (P::ResonatorDecay, 2_500.0),
            (P::Brightness, 0.9),
            (P::Position, 0.6),
            (P::Mix, 0.45),
        ];
        let resonator_written = ResonatorModule {
            mode: ResonatorMode::Plate,
            pitch_tracking: PitchTracking::Fixed,
            tune_semitones: -7.0,
            fine_cents: 33.0,
            fixed_hz: 330.0,
            structure: 0.2,
            decay_ms: 2_500.0,
            brightness: 0.9,
            position: 0.6,
            mix: 0.45,
        };
        assert_eq!(
            set_each(ModuleKindTag::Resonator, &resonator),
            ModuleKind::Resonator(resonator_written)
        );

        let out = [(P::GainDb, -6.0), (P::Pan, 0.25), (P::Spread, 0.5)];
        let out_written = OutModule {
            gain_db: -6.0,
            pan: 0.25,
            spread: 0.5,
        };
        assert_eq!(
            set_each(ModuleKindTag::Out, &out),
            ModuleKind::Out(out_written)
        );
    }

    #[test]
    fn settings_go_in_a_zone_as_they_are_when_each_parameter_is_held_as_it_is() {
        for &kind in ModuleKindTag::ALL {
            let new = kind.default_kind();
            assert!(new.is_held(), "{kind:?}");
            assert_eq!(new.clone().check(), Ok(new));
        }
        let loud = ModuleKind::Vco(VcoModule {
            level: 5.0,
            ..VcoModule::DEFAULT
        });
        assert!(!loud.is_held());
        assert!(loud.check().is_err());
        // A division a hair from sixteen steps is held as sixteen, so it is not as
        // written.
        let near = ModuleKind::Lfo(LfoModule {
            division_steps: 16.00005,
            ..LfoModule::DEFAULT
        });
        assert!(!near.is_held());
        // A sampler that names a file, or crops its sample backwards, is not one a
        // built-in writes.
        let named = ModuleKind::Sampler(SamplerModule {
            path: Some("kick.wav".to_owned()),
            ..SamplerModule::DEFAULT
        });
        assert!(!named.is_held());
        let backwards = SamplerParams {
            sample_start: 10,
            sample_end: 5,
            ..SamplerParams::DEFAULT
        };
        let backwards = ModuleKind::Sampler(SamplerModule {
            params: backwards,
            ..SamplerModule::DEFAULT
        });
        assert!(!backwards.is_held());
        assert_eq!(backwards.check(), Err(Malformed::Crop));
    }

    #[test]
    fn a_sampler_holds_its_markers_to_its_sample() {
        // A region and a loop stored past the end of a sample of 4 frames.
        let stored = SamplerParams {
            sample_start: 0,
            sample_end: 10,
            loop_start: 0,
            loop_end: 10,
            ..SamplerParams::default()
        };
        let mut moved = stored;
        assert_eq!(moved.move_marker(SampleMarker::Start, 2, 4), Some(2));
        assert_eq!((moved.sample_start, moved.sample_end), (2, 4));
        let mut moved = stored;
        assert_eq!(moved.move_marker(SampleMarker::End, 3, 4), Some(3));
        assert_eq!((moved.sample_start, moved.sample_end), (0, 3));
        let mut moved = stored;
        assert_eq!(moved.move_marker(SampleMarker::LoopStart, 0, 4), Some(0));
        assert_eq!((moved.loop_start, moved.loop_end), (0, 4));
        // Each marker's dial runs along the 4 frames, its top at the sample's end.
        for marker in SampleMarker::ALL {
            let shown = stored.marker(marker, 4).unwrap();
            assert_eq!(shown.spec().denormalize(1.0), 4.0, "{marker:?}");
            assert_eq!(shown.spec().denormalize(0.5), 2.0, "{marker:?}");
        }
        // A position along the dial lands where the dial shows it.
        let mut set = stored;
        set.apply_frame_controls(
            [(SampleMarker::End, FrameValue::Normalized(0.75))]
                .into_iter()
                .collect(),
            4,
        );
        assert_eq!((set.sample_start, set.sample_end), (0, 3));
    }

    #[test]
    fn a_start_rests_at_the_first_frame_and_an_end_at_the_sample_end() {
        let cropped = SamplerParams {
            sample_start: 100,
            sample_end: 300,
            loop_start: 120,
            loop_end: 280,
            ..SamplerParams::default()
        };
        let stored_past = SamplerParams {
            sample_end: 5_000,
            loop_end: 5_000,
            ..SamplerParams::default()
        };
        for params in [SamplerParams::default(), cropped, stored_past] {
            let rest = |marker: SampleMarker| {
                let shown = params.marker(marker, 1_000).unwrap();
                shown.spec().default()
            };
            assert_eq!(rest(SampleMarker::Start), 0.0);
            assert_eq!(rest(SampleMarker::End), 1_000.0);
            assert_eq!(rest(SampleMarker::LoopStart), 0.0);
            assert_eq!(rest(SampleMarker::LoopEnd), 1_000.0);
        }
    }

    #[test]
    fn a_sampler_on_a_sample_with_no_frames_plays_nothing_and_is_not_cropped() {
        let module = SamplerModule {
            params: SamplerParams {
                sample_start: 5,
                sample_end: 9,
                ..SamplerParams::default()
            },
            ..SamplerModule::default()
        };
        assert_eq!(module.crop_bounds(0), (0, 0));
        assert!(!module.is_cropped(0));
        assert_eq!(SamplerModule::default().crop_bounds(0), (0, 0));
        assert!(!SamplerModule::default().is_cropped(0));
    }

    #[test]
    fn a_region_shown_moved_or_set_is_where_a_voice_plays_it_inside_the_sample() {
        // A region stored on a longer sample, read against this one, and a sample
        // emptied of all but its first frame.
        let shown = |start: usize, end: usize, frames: usize| {
            let stored = SamplerParams {
                sample_start: start,
                sample_end: end,
                ..SamplerParams::default()
            };
            let at = |marker| {
                let marker = stored.marker(marker, frames).unwrap();
                (marker.frame(), marker.reach())
            };
            let module = SamplerModule {
                params: stored,
                ..SamplerModule::default()
            };
            (
                at(SampleMarker::Start),
                at(SampleMarker::End),
                module.crop_bounds(frames),
            )
        };
        assert_eq!(
            shown(100, 900, 1_000),
            ((100, (0, 899)), (900, (101, 1_000)), (100, 900))
        );
        assert_eq!(
            shown(100, 0, 1_000),
            ((100, (0, 999)), (1_000, (101, 1_000)), (100, 1_000))
        );
        assert_eq!(
            shown(600, 900, 400),
            ((399, (0, 399)), (400, (400, 400)), (399, 400))
        );
        assert_eq!(
            shown(100, 900, 400),
            ((100, (0, 399)), (400, (101, 400)), (100, 400))
        );
        assert_eq!(shown(5, 0, 1), ((0, (0, 0)), (1, (1, 1)), (0, 1)));

        // Whatever a marker is moved or set to, the region is stored as a voice plays it,
        // an end left open kept open, and the module holds it as it is.
        for frames in [1, 2, 10, 1_000] {
            let places = [
                0,
                1,
                frames / 2,
                frames - 1,
                frames,
                frames + 1,
                5_000,
                usize::MAX,
            ];
            let stored = places
                .iter()
                .flat_map(|&start| places.map(|end| (start, end)))
                .filter(|&(start, end)| end == 0 || start < end);
            for (start, end) in stored {
                let stored = SamplerParams {
                    sample_start: start,
                    sample_end: end,
                    ..SamplerParams::default()
                };
                let mut edits = Vec::new();
                for place in places {
                    for marker in [SampleMarker::Start, SampleMarker::End] {
                        let mut moved = stored;
                        let rested = moved.move_marker(marker, place, frames).unwrap();
                        assert!(rested <= frames, "{marker:?} rests at {rested}");
                        if marker == SampleMarker::Start && end == 0 {
                            assert_eq!(moved.sample_end, 0, "an open end moved from");
                        }
                        edits.push(moved);
                        let mut set = stored;
                        let native = [(marker, FrameValue::Native(place))];
                        set.apply_frame_controls(native.into_iter().collect(), frames);
                        edits.push(set);
                    }
                    let mut both = stored;
                    let native = [
                        (SampleMarker::Start, FrameValue::Native(place)),
                        (
                            SampleMarker::End,
                            FrameValue::Native(frames - place.min(frames)),
                        ),
                    ];
                    both.apply_frame_controls(native.into_iter().collect(), frames);
                    edits.push(both);
                }
                for edited in edits {
                    let (start, end) = (edited.sample_start, edited.sample_end);
                    let context = format!("{frames} frames: {start}..{end}");
                    let played_end = if end == 0 { frames } else { end };
                    assert!(start < played_end && played_end <= frames, "{context}");
                    let module = ModuleKind::Sampler(SamplerModule {
                        params: edited,
                        ..SamplerModule::default()
                    });
                    assert_eq!(module.clone().check(), Ok(module), "{context}");
                }
            }
        }
    }

    /// What a voice plays of each edit to a loop: a marker moved, or set alone or with its
    /// partner, natively or along its dial.
    #[derive(Clone, Copy, Debug)]
    enum LoopEdit {
        Move(SampleMarker, usize),
        Set(Option<FrameValue>, Option<FrameValue>),
    }

    #[test]
    fn a_loop_edited_on_a_sample_is_stored_as_a_voice_plays_it_on_the_whole_sample() {
        let gap = Loop::MIN_FRAMES;
        let places_along = [0.0, 0.25, 0.5, 1.0, f32::NAN];
        for frames in [1, 2, 3, 4, 10, 1_000] {
            let places = [
                0,
                1,
                2,
                3,
                frames / 2,
                frames - 1,
                frames,
                frames + 1,
                5_000,
                usize::MAX,
            ];
            let natives = places.map(FrameValue::Native);
            let alongs = places_along.map(FrameValue::Normalized);
            let values: Vec<FrameValue> = natives.iter().chain(&alongs).copied().collect();
            let mut edits = Vec::new();
            for place in places {
                edits.push(LoopEdit::Move(SampleMarker::LoopStart, place));
                edits.push(LoopEdit::Move(SampleMarker::LoopEnd, place));
            }
            edits.push(LoopEdit::Set(None, None));
            for &value in &values {
                edits.push(LoopEdit::Set(Some(value), None));
                edits.push(LoopEdit::Set(None, Some(value)));
                for &end in &values {
                    edits.push(LoopEdit::Set(Some(value), Some(end)));
                }
            }
            for (loop_start, loop_end) in places.iter().flat_map(|a| places.map(|b| (*a, b))) {
                let stored = SamplerParams {
                    loop_mode: SampleLoopMode::Forward,
                    loop_start,
                    loop_end,
                    ..SamplerParams::default()
                };
                // The loop a voice plays as it is stored, an end left open kept open.
                let (start, end) =
                    played_loop(0, frames, loop_start, loop_end).unwrap_or((0, frames));
                let kept = if loop_end == 0 { 0 } else { end };
                // The loop's markers sit where a voice plays the loop, and neither reaches
                // past the sample's end.
                for (marker, frame) in [
                    (SampleMarker::LoopStart, start),
                    (SampleMarker::LoopEnd, end),
                ] {
                    let shown = stored.marker(marker, frames).unwrap();
                    let (least, most) = shown.reach();
                    assert_eq!(
                        shown.frame(),
                        frame,
                        "{marker:?} of {loop_start}..{loop_end}"
                    );
                    assert!(
                        least <= most && most <= frames,
                        "{marker:?} reaches {least}..{most}"
                    );
                }
                // The frame a control asks for: along the dial a marker shows, the first
                // frame for a place that is no number.
                let asked = |value: FrameValue| match value {
                    FrameValue::Native(frame) => frame,
                    FrameValue::Normalized(place) if !place.is_finite() => 0,
                    FrameValue::Normalized(place) => {
                        let dial = stored.marker(SampleMarker::LoopStart, frames).unwrap();
                        dial.spec().denormalize(place) as usize
                    }
                    FrameValue::Written => usize::MAX,
                };
                // Whether a pair is one a voice plays as it is, an end at 0 open.
                let fits = |(first, last): (usize, usize)| {
                    let last = if last == 0 { frames } else { last };
                    frames >= gap && first.saturating_add(gap) <= last && last <= frames
                };
                for edit in &edits {
                    let mut edited = stored;
                    // A loop with neither marker set stays as it is stored.
                    if let LoopEdit::Set(None, None) = edit {
                        edited.apply_frame_controls(FrameControls::default(), frames);
                        assert_eq!(edited, stored, "{frames} frames");
                        continue;
                    }
                    // The pair asked for, when a voice plays it as it is, and whether an
                    // end is asked for at the first frame, and not left open.
                    let (asked, early) = match *edit {
                        LoopEdit::Move(marker, frame) => {
                            let rested = edited.move_marker(marker, frame, frames);
                            assert!(rested.is_some_and(|rested| rested <= frames), "{edit:?}");
                            let asked = match marker {
                                SampleMarker::LoopStart => (frame, kept),
                                _ => (start, frame),
                            };
                            // A marker moved to frame 0 is no end left open.
                            let asked = Some(asked).filter(|asked| fits(*asked) && frame > 0);
                            if asked.is_some() {
                                assert_eq!(rested, Some(frame), "{edit:?}");
                            }
                            (asked, false)
                        }
                        LoopEdit::Set(first, last) => {
                            let controls = [
                                (SampleMarker::LoopStart, first),
                                (SampleMarker::LoopEnd, last),
                            ];
                            let controls = controls
                                .into_iter()
                                .filter_map(|(marker, value)| Some((marker, value?)))
                                .collect();
                            edited.apply_frame_controls(controls, frames);
                            // Only an end pinned at 0 is left open.
                            let open = last == Some(FrameValue::Native(0));
                            let early = last.is_some_and(|last| asked(last) == 0) && !open;
                            let asked = (first.map_or(start, asked), last.map_or(kept, asked));
                            (Some(asked).filter(|asked| fits(*asked) && !early), early)
                        }
                    };
                    let after = (edited.loop_start, edited.loop_end);
                    let context = format!("{frames} frames, {loop_start}..{loop_end}, {edit:?}");
                    // Stored as a voice plays it on the whole sample, or open.
                    if frames < gap {
                        assert_eq!(after, (0, 0), "{context}");
                    } else {
                        let played_end = if after.1 == 0 { frames } else { after.1 };
                        assert_eq!(
                            played_loop(0, frames, after.0, after.1),
                            Some((after.0, played_end)),
                            "{context}"
                        );
                    }
                    // An edit the rule did not need to change is stored as asked.
                    if let Some(asked) = asked {
                        assert_eq!(after, asked, "{context}");
                    }
                    // An end asked for at the first frame is as early as an end can be.
                    if early && frames >= gap {
                        assert_eq!(after.1, after.0 + gap, "{context}");
                    }
                    // Holding the module's settings leaves the loop as it is stored.
                    let module = ModuleKind::Sampler(SamplerModule {
                        params: edited,
                        ..SamplerModule::default()
                    });
                    let ModuleKind::Sampler(held) = module.check().unwrap() else {
                        unreachable!()
                    };
                    assert_eq!(held.params, edited, "{context}");
                }
            }
        }
    }

    /// A sample of so many frames of silence, stating `stated`.
    fn sample_stating(frames: usize, stated: SampleMetadata) -> SampleData {
        let silence = vec![0.0; frames].into_boxed_slice();
        let audio = cadence_dsp::sampler_voice::SampleFrames::new(48_000, silence, None);
        SampleData::new(audio.unwrap(), stated).unwrap()
    }

    #[test]
    fn a_sampler_restates_the_loop_a_voice_plays_on_the_whole_sample() {
        // A sample has a frame at least.
        for frames in [1, 2, 3, 4, 10, 1_000] {
            let sample = sample_stating(frames, SampleMetadata::default());
            let places = [
                0,
                1,
                2,
                3,
                frames - 1,
                frames,
                frames + 1,
                5_000,
                usize::MAX,
            ];
            for (loop_start, loop_end) in places.iter().flat_map(|a| places.map(|b| (*a, b))) {
                for mode in SampleLoopMode::ALL {
                    let sampler = SamplerModule {
                        params: SamplerParams {
                            loop_mode: mode,
                            loop_start,
                            loop_end,
                            ..SamplerParams::default()
                        },
                        ..SamplerModule::default()
                    };
                    let looped = sampler.restated(&sample).looped;
                    let played = played_loop(0, frames, loop_start, loop_end);
                    let played = played.filter(|_| mode != SampleLoopMode::Off);
                    let restated =
                        looped.map(|looped| (looped.mode(), looped.start(), looped.end()));
                    assert_eq!(
                        restated,
                        played.map(|(start, end)| (mode, start, end)),
                        "{frames} frames, {mode:?} {loop_start}..{loop_end}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_sampler_takes_the_tuning_its_file_states_off_its_key() {
        let stated = SampleMetadata {
            tuning: Tuning::nearest(MidiNote::new(57), 31.5),
            ..SampleMetadata::default()
        };
        let sample = sample_stating(1_000, stated);
        let mut sampler = SamplerModule::default();
        sampler.load("sample.wav".to_owned(), &sample, 57);
        assert_eq!(
            (sampler.params.root_midi, sampler.params.fine_cents),
            (57, 31.5)
        );
        let tuning = sampler.restated(&sample).tuning;
        assert_eq!((tuning.key(), tuning.cents()), (MidiNote::new(57), 31.5));
    }

    #[test]
    fn a_sampler_restates_the_keys_and_velocities_its_file_states() {
        use crate::instrument::{KeyRange, MidiVelocities};
        let stated = SampleMetadata {
            keys: KeyRange::new(36, 48),
            velocities: MidiVelocities::new(20, 100),
            ..SampleMetadata::default()
        };
        let sample = sample_stating(1_000, stated);
        let mut sampler = SamplerModule::default();
        sampler.load("sample.wav".to_owned(), &sample, 60);
        let restated = sampler.restated(&sample);
        assert_eq!(
            (restated.keys, restated.velocities),
            (KeyRange::new(36, 48), MidiVelocities::new(20, 100))
        );
    }

    #[test]
    fn a_sampler_restates_its_root_and_fine_tune_as_the_key_nearest_their_pitch() {
        let silence = vec![0.0; 1_000].into_boxed_slice();
        let audio = cadence_dsp::sampler_voice::SampleFrames::new(48_000, silence, None);
        let sample = SampleData::new(audio.unwrap(), SampleMetadata::default()).unwrap();
        let mut sampler = SamplerModule::default();
        sampler.load("sample.wav".to_owned(), &sample, 60);
        sampler.params.fine_cents = 75.0;
        let tuning = sampler.restated(&sample).tuning;
        assert_eq!((tuning.key(), tuning.cents()), (MidiNote::new(61), -25.0));
        sampler.params.fine_cents = -20.0;
        let tuning = sampler.restated(&sample).tuning;
        assert_eq!((tuning.key(), tuning.cents()), (MidiNote::new(60), -20.0));
    }

    #[test]
    fn a_marker_nudge_grows_with_the_sample() {
        use cadence_notation::spec::{Direction, Stride};
        let params = SamplerParams::default();
        let short = params.marker(SampleMarker::Start, 1_000).unwrap();
        assert_eq!(short.spec().nudge(0.0, Direction::Up, Stride::Fine), 8.0);
        assert_eq!(short.spec().nudge(0.0, Direction::Up, Stride::Coarse), 64.0);
        let long = params.marker(SampleMarker::Start, 480_000).unwrap();
        assert_eq!(long.spec().nudge(0.0, Direction::Up, Stride::Fine), 1_920.0);
        assert_eq!(
            long.spec().nudge(0.0, Direction::Up, Stride::Coarse),
            19_200.0
        );
    }

    #[test]
    fn a_module_holds_only_the_parameters_of_its_kind() {
        let mut kind = ModuleKind::Sampler(SamplerModule {
            path: Some("drums/kick.wav".into()),
            params: SamplerParams {
                root_midi: 48,
                ..Default::default()
            },
            slices: Slices::default(),
        });
        assert_eq!(kind.param(ModuleParam::RootMidi), Some(48.0));
        assert_eq!(kind.param(ModuleParam::Cutoff), None);
        kind.set_param(ModuleParam::CoarseTune, 7.0).unwrap();
        assert_eq!(kind.param(ModuleParam::CoarseTune), Some(7.0));
        assert_eq!(
            kind.set_param(ModuleParam::Cutoff, 440.0),
            Err(ParamError::Absent)
        );
        assert!(matches!(
            kind.set_param(ModuleParam::CoarseTune, 7.5),
            Err(ParamError::Refused(_))
        ));
        let before = kind.clone();
        kind.set_position(ModuleParam::Cutoff, 0.5);
        assert_eq!(kind, before);
        kind.set_position(ModuleParam::Level, 0.25);
        assert_eq!(kind.param(ModuleParam::Level), Some(0.25));
        assert!(ModuleKindTag::Sampler.spec(ModuleParam::Cutoff).is_none());
    }

    #[test]
    fn a_module_holds_a_value_a_hair_from_a_whole_or_listed_one_as_that_one() {
        let mut tried = 0;
        for &tag in ModuleKindTag::ALL {
            for &param in tag.params() {
                let value = tag.default_kind().param(param).unwrap();
                let beside = [value.next_up(), value.next_down()];
                let held_as_value = |given: &f32| param.spec().check(*given) == Ok(value);
                let Some(given) = beside.into_iter().find(held_as_value) else {
                    continue;
                };
                tried += 1;
                let mut kind = tag.default_kind();
                assert_eq!(kind.set_param(param, given), Ok(()), "{tag:?}.{param:?}");
                assert_eq!(kind.param(param), Some(value), "{tag:?}.{param:?}");
                let mut made = tag.default_kind();
                made.settings_mut().store(param, given);
                let held = made.check().map(|kind| kind.param(param));
                assert_eq!(held, Ok(Some(value)), "{tag:?}.{param:?}");
            }
        }
        assert!(tried > 0);
    }

    /// A module of the kind `S` is the settings of, holding them.
    fn holding<S: ModuleSettings + Settings>(settings: S) -> ModuleKind {
        let mut module = S::KIND.default_kind();
        for &param in S::KIND.params() {
            let value = settings.param(param).unwrap();
            module.settings_mut().store(param, value);
        }
        let given = S::of(&module).unwrap();
        for &param in S::KIND.params() {
            assert_eq!(
                given.param(param),
                settings.param(param),
                "{:?} {param:?}",
                S::KIND
            );
        }
        module
    }

    fn each_kind(check: impl Fn(&dyn Fn(ModuleKindTag) -> bool)) {
        // Every kind is checked, and none twice.
        let seen = std::cell::RefCell::new(Vec::new());
        check(&|kind| {
            seen.borrow_mut().push(kind);
            true
        });
        assert_eq!(seen.into_inner(), ModuleKindTag::ALL);
    }

    macro_rules! for_each_settings {
        ($check:ident) => {
            each_kind(|seen| {
                seen($check::<VcoModule>());
                seen($check::<SamplerParams>());
                seen($check::<NoiseModule>());
                seen($check::<EnvModule>());
                seen($check::<LfoModule>());
                seen($check::<FilterModule>());
                seen($check::<VcaModule>());
                seen($check::<DriveModule>());
                seen($check::<LoFiModule>());
                seen($check::<ResonatorModule>());
                seen($check::<OutModule>());
            })
        };
    }

    #[test]
    fn the_settings_of_a_kind_move_along_a_dial_alone_as_they_do_in_a_module() {
        fn agrees<S: ModuleSettings + Settings + Default>() -> ModuleKindTag {
            for &param in S::KIND.params() {
                let at = |position: f32| {
                    let (mut alone, mut module) = (S::default(), holding(S::default()));
                    alone.set_position(param, position);
                    module.set_position(param, position);
                    assert_eq!(holding(alone), module, "{:?} {param:?}", S::KIND);
                    module
                };
                at(0.25);
                assert_ne!(
                    at(0.0),
                    at(1.0),
                    "{:?} {param:?} is one of its own",
                    S::KIND
                );
            }
            // A parameter of another kind is left alone.
            let other = ModuleParam::ALL.iter();
            let other = other
                .copied()
                .find(|param| !S::KIND.params().contains(param));
            let mut alone = S::default();
            alone.set_position(other.unwrap(), 0.75);
            assert_eq!(holding(alone), holding(S::default()), "{:?}", S::KIND);
            S::KIND
        }
        for_each_settings!(agrees);
    }

    #[test]
    fn a_place_that_is_not_a_number_puts_a_parameter_where_a_new_module_has_it() {
        fn rests<S: ModuleSettings + Settings + Default>() -> ModuleKindTag {
            for &param in S::KIND.params() {
                let dial = S::KIND.spec(param).unwrap();
                let rest = Some(dial.default());
                let far = if dial.normalize(dial.default()) < 0.5 {
                    1.0
                } else {
                    0.0
                };
                let mut alone = S::default();
                alone.set_position(param, far);
                assert_ne!(alone.param(param), rest, "{:?} {param:?}", S::KIND);
                alone.set_position(param, f32::NAN);
                assert_eq!(alone.param(param), rest, "{:?} {param:?}", S::KIND);
                let mut module = S::KIND.default_kind();
                module.set_position(param, far);
                module.set_position(param, f32::INFINITY);
                assert_eq!(module.param(param), rest, "{:?} {param:?}", S::KIND);
            }
            S::KIND
        }
        for_each_settings!(rests);
    }

    #[test]
    fn settings_follow_what_is_written_in_all_that_reaches_a_sounding_voice_at_once() {
        fn follows<S: ModuleSettings + Settings + Default>() -> ModuleKindTag {
            let mut written = S::default();
            for &param in S::KIND.params() {
                let rest = S::default().param(param);
                let far = [0.25, 0.75, 1.0, 0.0].into_iter().find(|&position| {
                    let mut moved = S::default();
                    moved.set_position(param, position);
                    moved.param(param) != rest
                });
                written.set_position(param, far.unwrap());
            }
            let live = |param: &&ModuleParam| param.policy() == UpdatePolicy::Continuous;
            let held = S::KIND.params().iter().find(live).copied();
            let unmoved = S::default();

            let mut sounding = S::default();
            sounding.follow(&written, |param| Some(param) == held);
            for &param in S::KIND.params() {
                let taken = param.policy() == UpdatePolicy::Continuous && Some(param) != held;
                let from = if taken { &written } else { &unmoved };
                assert_eq!(
                    sounding.param(param),
                    from.param(param),
                    "{:?} {param:?}",
                    S::KIND
                );
            }

            sounding.follow(&written, |_| false);
            for &param in S::KIND.params() {
                let taken = param.policy() == UpdatePolicy::Continuous;
                let from = if taken { &written } else { &unmoved };
                assert_eq!(
                    sounding.param(param),
                    from.param(param),
                    "{:?} {param:?}",
                    S::KIND
                );
            }
            S::KIND
        }
        for_each_settings!(follows);
    }

    #[test]
    fn a_cable_amount_takes_its_range_and_unit_from_its_destination() {
        let pitch = cable_amount_spec(ModuleKindTag::Vco, InPort::PitchCv);
        assert_eq!((pitch.span().low, pitch.span().high), (-48.0, 48.0));
        assert_eq!(pitch.default(), 12.0);
        assert_eq!(pitch.write(12.0), "+12.0 st");
        let sweep = cable_amount_spec(ModuleKindTag::Filter, InPort::Cv);
        assert_eq!(sweep.write(sweep.default()), "+2.00 oct");
        let level = cable_amount_spec(ModuleKindTag::Vca, InPort::Cv);
        assert_eq!(level.write(level.default()), "+100%");
        assert_eq!(level.read("50%"), Ok(0.5));
        let width = cable_amount_spec(ModuleKindTag::Vco, InPort::PwCv);
        assert!(width.read("60%").is_err());
    }
}
