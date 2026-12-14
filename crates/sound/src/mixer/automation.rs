//! Addresses of the parameters a mixer holds, and automation compiled against them.

use super::{EffectParam, StripParam, StripRef};
use crate::instrument::ModuleParam;
use cadence_id::{EffectId, LinkId, ModulatorId, RackId};

/// One parameter somewhere in a [`super::Mixer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerParam {
    /// The fader or pan of a strip.
    Strip { strip: StripRef, param: StripParam },
    /// How much of `rack`'s sound is sent to `target`.
    Send { rack: RackId, target: RackId },
    /// A parameter of an effect, wherever its strip is.
    Effect {
        device: EffectId,
        param: EffectParam,
    },
    /// A parameter of one of a strip's modulators.
    Modulator {
        strip: StripRef,
        modulator: ModulatorId,
        param: ModuleParam,
    },
    /// The depth of one of a strip's modulation links.
    ModLink { strip: StripRef, link: LinkId },
}

impl MixerParam {
    pub fn label(self) -> String {
        match self {
            Self::Strip { strip, param } => format!("{strip} {}", param.label()),
            Self::Send { rack, target } => format!("rack:{rack} send → rack:{target}"),
            Self::Effect { device, param } => format!("device:{device} {}", param.label()),
            Self::Modulator {
                strip,
                modulator,
                param,
            } => format!("{strip} mod:{modulator} {}", param.label()),
            Self::ModLink { strip, link } => format!("{strip} mod-link:{link} depth"),
        }
    }
}

/// What a lane of compiled automation drives: a parameter, or a strip's level shape,
/// which only a compiled score has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompiledMixerTarget {
    Param(MixerParam),
    /// Internal multiplicative level-shape envelope (`0.0..=1.0`) driven by a direct
    /// modulation (or live ride) of a strip's gain.
    GainScale {
        strip: StripRef,
    },
}

impl From<MixerParam> for CompiledMixerTarget {
    #[inline]
    fn from(target: MixerParam) -> Self {
        Self::Param(target)
    }
}

impl PartialEq<MixerParam> for CompiledMixerTarget {
    #[inline]
    fn eq(&self, other: &MixerParam) -> bool {
        matches!(self, Self::Param(p) if p == other)
    }
}

impl CompiledMixerTarget {
    pub fn label(self) -> String {
        match self {
            Self::Param(target) => target.label(),
            Self::GainScale { strip } => format!("{strip} Level Shape"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerBreakpoint {
    pub step: u32,
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MixerAutomation {
    pub target: CompiledMixerTarget,
    pub mode: ValueMode,
    pub points: Vec<MixerBreakpoint>,
}

cadence_notation::define_choice_enum! {
    /// Interpolation mode for `Values` nodes and compiled automation/modulation lanes:
    /// `Hold` latches each breakpoint until the next; `Ramp` interpolates linearly in
    /// normalized space across audio control blocks.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "HOLD"),
        Ramp => ("ramp", "RAMP"),
    }
}

impl ValueMode {
    pub fn toggle(self) -> Self {
        self.cycle(1)
    }
}

/// Cyclic song automation; the final Ramp point interpolates to the first.
pub fn resolve_automation(lane: &MixerAutomation, song_step: f64, song_steps: u32) -> f32 {
    let Some(first) = lane.points.first() else {
        return 0.0;
    };
    if lane.points.len() == 1 {
        return first.value;
    }
    let length = f64::from(song_steps.max(1));
    let position = if song_step.is_finite() {
        song_step.rem_euclid(length)
    } else {
        0.0
    };
    let next = lane
        .points
        .partition_point(|p| f64::from(p.step) <= position);
    let next = if next == lane.points.len() { 0 } else { next };
    let previous = if next == 0 {
        lane.points.len() - 1
    } else {
        next - 1
    };
    let a = lane.points[previous];
    if lane.mode == ValueMode::Hold {
        return a.value;
    }
    let b = lane.points[next];
    let span = (f64::from(b.step) - f64::from(a.step)).rem_euclid(length);
    if span == 0.0 {
        return a.value;
    }
    let elapsed = (position - f64::from(a.step)).rem_euclid(length);
    a.value + (b.value - a.value) * (elapsed / span) as f32
}
