//! One effect of a strip's chain: the kernel that makes its sound, and its settings
//! as lanes and modulation move them.

use super::value::{Driven, Reading};
use cadence_dsp::biquad::Eq;
use cadence_dsp::chorus::Chorus;
use cadence_dsp::delay::Delay;
use cadence_dsp::dynamics::{Compressor, Limiter};
use cadence_dsp::effect::StereoEffect;
use cadence_dsp::env::CompiledFilterPattern;
use cadence_dsp::filter::RhythmicFilter;
use cadence_dsp::reverb::Reverb;
use cadence_dsp::saturate::Drive;
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_id::EffectId;
use cadence_playback::sound::Sound;
use cadence_sound::mixer::{EffectDevice, EffectKind, EffectParam, MixerParam, ModTarget, Strip};

/// The running state of one effect, of the kind its settings are.
enum Kernel {
    Delay(Box<Delay>),
    Reverb(Box<Reverb>),
    Eq(Box<Eq>),
    Chorus(Box<Chorus>),
    Drive(Box<Drive>),
    Filter(Box<RhythmicFilter>),
    Compressor(Box<Compressor>),
    Limiter(Box<Limiter>),
}

/// The same call on whichever kernel this is.
macro_rules! each_kernel {
    ($kernel:expr, $fx:ident => $body:expr) => {
        match $kernel {
            Kernel::Delay($fx) => $body,
            Kernel::Reverb($fx) => $body,
            Kernel::Eq($fx) => $body,
            Kernel::Chorus($fx) => $body,
            Kernel::Drive($fx) => $body,
            Kernel::Filter($fx) => $body,
            Kernel::Compressor($fx) => $body,
            Kernel::Limiter($fx) => $body,
        }
    };
}

impl Kernel {
    /// A silent kernel for settings of this kind.
    fn new(kind: &EffectKind, sample_rate: f64) -> Self {
        match kind {
            EffectKind::Delay(_) => Self::Delay(Box::new(Delay::new(sample_rate))),
            EffectKind::Reverb(_) => Self::Reverb(Box::new(Reverb::new(sample_rate))),
            EffectKind::Eq(_) => Self::Eq(Box::new(Eq::new(sample_rate))),
            EffectKind::Chorus(_) => Self::Chorus(Box::new(Chorus::new(sample_rate))),
            EffectKind::Drive(_) => Self::Drive(Box::new(Drive::new(sample_rate))),
            EffectKind::Filter(_) => Self::Filter(Box::new(RhythmicFilter::new(sample_rate))),
            EffectKind::Compressor(_) => Self::Compressor(Box::new(Compressor::new(sample_rate))),
            EffectKind::Limiter(_) => Self::Limiter(Box::new(Limiter::new(sample_rate))),
        }
    }

    /// Snaps the kernel's continuous parameters immediately to `kind` and marks it
    /// initialized without touching rhythmic envelope clock synchronization.
    fn snap(&mut self, kind: &EffectKind, bpm: Bpm) {
        match (self, kind) {
            (Self::Delay(fx), EffectKind::Delay(patch)) => fx.snap_parameters(*patch, bpm),
            (Self::Reverb(fx), EffectKind::Reverb(patch)) => fx.snap_parameters(*patch),
            (Self::Eq(fx), EffectKind::Eq(patch)) => fx.snap_parameters(*patch),
            (Self::Chorus(fx), EffectKind::Chorus(patch)) => fx.snap_parameters(*patch),
            (Self::Drive(fx), EffectKind::Drive(patch)) => fx.snap_parameters(*patch),
            (Self::Filter(fx), EffectKind::Filter(filter)) => fx.snap_parameters(filter.patch),
            (Self::Compressor(fx), EffectKind::Compressor(patch)) => fx.snap_parameters(*patch),
            (Self::Limiter(fx), EffectKind::Limiter(patch)) => fx.snap_parameters(*patch),
            _ => {}
        }
    }

    /// Gives the kernel its settings at `pace`. Settings of another kind than the kernel
    /// was made for are not taken, which the one who holds both sees to.
    fn set(&mut self, kind: &EffectKind, clock: &Clock, pace: Pace) {
        match (self, kind) {
            (Self::Delay(fx), EffectKind::Delay(patch)) => {
                fx.set_parameters_paced(*patch, clock.bpm, pace);
            }
            (Self::Reverb(fx), EffectKind::Reverb(patch)) => fx.set_parameters_paced(*patch, pace),
            (Self::Eq(fx), EffectKind::Eq(patch)) => fx.set_parameters_paced(*patch, pace),
            (Self::Chorus(fx), EffectKind::Chorus(patch)) => fx.set_parameters_paced(*patch, pace),
            (Self::Drive(fx), EffectKind::Drive(patch)) => fx.set_parameters_paced(*patch, pace),
            (Self::Filter(fx), EffectKind::Filter(filter)) => fx.set_parameters_with_clock_paced(
                filter.patch,
                clock.pattern,
                clock.position,
                clock.bpm,
                pace,
            ),
            (Self::Compressor(fx), EffectKind::Compressor(patch)) => {
                fx.set_parameters_paced(*patch, pace);
            }
            (Self::Limiter(fx), EffectKind::Limiter(patch)) => {
                fx.set_parameters_paced(*patch, pace);
            }
            _ => {}
        }
    }

    fn process(&mut self, sound: &mut [[f32; 2]], bypassed: bool) {
        each_kernel!(self, fx => fx.process_block(sound, bypassed));
    }

    fn pass_silence(&mut self, frames: usize, bypassed: bool) {
        each_kernel!(self, fx => fx.advance_silent_frames(frames, bypassed));
    }

    fn is_quiet(&self, bypassed: bool) -> bool {
        each_kernel!(self, fx => fx.is_quiet(bypassed))
    }

    fn latency(&self) -> usize {
        each_kernel!(self, fx => StereoEffect::latency_frames(fx.as_ref()))
    }
}

/// What an effect that follows time is set against.
struct Clock {
    bpm: Bpm,
    /// Where the transport is, in steps.
    position: f64,
    /// The pattern a filter's envelope plays.
    pattern: CompiledFilterPattern,
}

/// The moment a block is mixed at.
#[derive(Clone, Copy)]
pub(super) struct Moment<'a> {
    pub reading: Reading<'a>,
    /// Where the transport is, in steps.
    pub position: f64,
    pub bpm: Bpm,
}

/// One parameter of an effect that a lane or a link can move.
struct Moved {
    param: EffectParam,
    driven: Driven,
}

/// One effect in a chain.
pub(super) struct Insert {
    id: EffectId,
    /// Its settings as written.
    rest: EffectKind,
    bypassed: bool,
    kernel: Kernel,
    /// Its parameters that a lane moves or a link reaches.
    moved: Box<[Moved]>,
    /// Whether any strip modulation link targets a parameter of this effect.
    modulated: bool,
    /// The tempo its kernel was last set at, once it has been set.
    set_at: Option<Bpm>,
}

impl Insert {
    /// The effects of `strip` in `sound`, in order, each silent, at `sample_rate`.
    pub fn chain(sound: &Sound, strip: &Strip, sample_rate: f64) -> Box<[Self]> {
        let links = strip.links();
        let insert = |effect: &EffectDevice| {
            let device = effect.id();
            let target = |param| ModTarget::Effect { device, param };
            let linked = |param| links.iter().any(|link| link.target() == target(param));
            Self::new(sound, effect, sample_rate, linked)
        };
        strip.chain().iter().map(insert).collect()
    }

    /// The effect `device` of `sound`, silent, at `sample_rate`. `linked` says which
    /// of its parameters a modulation link of its strip reaches.
    fn new(
        sound: &Sound,
        device: &EffectDevice,
        sample_rate: f64,
        linked: impl Fn(EffectParam) -> bool,
    ) -> Self {
        let rest = *device.kind();
        let id = device.id();
        let mut modulated = false;
        let driven = |param: EffectParam| {
            let value = rest.param(param)?;
            let driven = Driven::new(sound, MixerParam::Effect { device: id, param }, value);
            let is_linked = linked(param);
            modulated |= is_linked;
            (driven.is_driven() || is_linked).then_some(Moved { param, driven })
        };
        let moved: Box<[Moved]> = rest.params().iter().copied().filter_map(driven).collect();
        Self {
            id,
            rest,
            bypassed: device.bypassed(),
            kernel: Kernel::new(&rest, sample_rate),
            moved,
            modulated,
            set_at: None,
        }
    }

    pub const fn id(&self) -> EffectId {
        self.id
    }

    /// Whether any strip modulation link targets a parameter of this effect.
    pub const fn is_modulated(&self) -> bool {
        self.modulated
    }

    /// Whether any lane drives a parameter of this effect.
    pub fn is_lane_driven(&self) -> bool {
        self.moved.iter().any(|moved| moved.driven.is_driven())
    }

    /// Whether `other` holds the same kind of effect kernel.
    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(&self.kernel) == std::mem::discriminant(&other.kernel)
    }

    /// Takes `previous`'s running kernel in place of our silent one when both represent
    /// the same effect identity and kind, leaving the replaced silent kernel inside
    /// `previous` to be dropped off the audio thread. Returns whether the kernel was
    /// inherited.
    pub fn inherit_kernel(&mut self, previous: &mut Self) -> bool {
        if self.id == previous.id && self.same_kind(previous) {
            std::mem::swap(&mut self.kernel, &mut previous.kernel);
            self.set_at = None;
            true
        } else {
            false
        }
    }

    /// How many frames late its sound comes out.
    pub fn latency(&self) -> usize {
        self.kernel.latency()
    }

    /// Whether it keeps time with the transport, and so is set again for every block.
    fn keeps_time(&self) -> bool {
        matches!(self.rest, EffectKind::Filter(_))
    }

    /// Builds the effect's settings for `reading` and `pushed`.
    fn kind_for(&self, reading: &Reading<'_>, pushed: impl Fn(EffectParam) -> f32) -> EffectKind {
        let mut kind = self.rest;
        for moved in &self.moved {
            let spec = moved.param.spec();
            let pushed = pushed(moved.param);
            if let Some(position) = moved.driven.position(reading, pushed, spec) {
                kind.set_position(moved.param, position);
            }
        }
        kind
    }

    /// Snaps the kernel's continuous parameters to `reading` before arming a fresh ramp.
    pub fn snap(&mut self, reading: &Reading<'_>, bpm: Bpm, pushed: impl Fn(EffectParam) -> f32) {
        let kind = self.kind_for(reading, pushed);
        self.kernel.snap(&kind, bpm);
        self.set_at = Some(bpm);
    }

    /// Gives the kernel its settings for this moment at `pace`, when they can have
    /// changed since it last had them. `pushed` says how far modulation pushes a
    /// parameter along its dial.
    pub fn settle(&mut self, moment: &Moment<'_>, pace: Pace, pushed: impl Fn(EffectParam) -> f32) {
        let moves = !self.moved.is_empty() || self.keeps_time();
        if !moves && self.set_at == Some(moment.bpm) {
            return;
        }
        let kind = self.kind_for(&moment.reading, pushed);
        let sound = moment.reading.sound;
        let pattern = match &kind {
            EffectKind::Filter(filter) => sound.pattern(self.id, filter),
            _ => CompiledFilterPattern::neutral(),
        };
        let clock = Clock {
            bpm: moment.bpm,
            position: moment.position,
            pattern,
        };
        self.kernel.set(&kind, &clock, pace);
        self.set_at = Some(moment.bpm);
    }

    /// Runs `sound` through it.
    pub fn process(&mut self, sound: &mut [[f32; 2]]) {
        self.kernel.process(sound, self.bypassed);
    }

    /// Lets `frames` frames pass with nothing going through it.
    pub fn pass_silence(&mut self, frames: usize) {
        self.kernel.pass_silence(frames, self.bypassed);
    }

    /// Whether silence in gives silence out.
    pub fn is_quiet(&self) -> bool {
        self.kernel.is_quiet(self.bypassed)
    }
}
