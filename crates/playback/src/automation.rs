//! Automation compiled against a mixer: what each lane drives, its points, and how the
//! value at a step is read from them.

use anyhow::{ensure, Result};
use cadence_music::curve::ValueMode;
use cadence_sound::mixer::{Mixer, MixerParam, StripRef};
use std::collections::HashSet;

pub const MAX_MIXER_AUTOMATIONS: usize = 256;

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

/// Checks automation compiled for `mixer`.
pub fn check(mixer: &Mixer, automations: &[MixerAutomation], song_steps: u32) -> Result<()> {
    ensure!(
        automations.len() <= MAX_MIXER_AUTOMATIONS,
        "At most {MAX_MIXER_AUTOMATIONS} mixer automation lanes are supported"
    );

    let mut targets = HashSet::with_capacity(automations.len());
    for lane in automations {
        ensure!(
            targets.insert(lane.target),
            "Duplicate mixer automation target"
        );
        ensure!(
            !lane.points.is_empty(),
            "Mixer automation needs at least one point"
        );
        let mut previous = None;
        for point in &lane.points {
            ensure!(
                point.step < song_steps,
                "Mixer automation point outside song"
            );
            ensure!(
                previous.is_none_or(|step| point.step > step),
                "Mixer automation points must be unique and sorted"
            );
            ensure!(
                point.value.is_finite() && (0.0..=1.0).contains(&point.value),
                "Mixer automation value must be within 0..1"
            );
            previous = Some(point.step);
        }
        match lane.target {
            CompiledMixerTarget::GainScale { strip } => ensure!(
                mixer.strip(strip).is_some(),
                "Mixer automation shapes the level of {strip}, which is not there"
            ),
            // Nothing is made while the song plays, so automation cannot raise a send.
            CompiledMixerTarget::Param(param) => ensure!(
                mixer.drivable(param),
                "Mixer automation drives nothing: {param:?}"
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::{id, EffectId, RackId};
    use cadence_sound::mixer::{
        EffectDevice, EffectKindTag, EffectParam, MixerName, Rack, Strip, StripParam,
    };

    const LEAD: RackId = id!(RackId(1));
    const ROOM: RackId = id!(RackId(2));
    const NOWHERE: RackId = id!(RackId(99));
    const ECHO: EffectId = id!(EffectId(7));

    /// A lead with a delay on its strip, and a reverb beside it.
    fn mixer() -> Mixer {
        let named = |text| MixerName::new(text).unwrap();
        let racks = vec![
            Rack::empty(LEAD, named("Lead")),
            Rack::empty(ROOM, named("Verb")),
        ];
        let mut mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
        let echo = EffectDevice::of(ECHO, named("Echo"), EffectKindTag::Delay);
        mixer.add_effect(StripRef::Rack(LEAD), echo, None).unwrap();
        mixer
    }

    #[test]
    fn automation_is_checked_against_what_the_mixer_holds() {
        let mut mixer = mixer();
        let lane = |target: CompiledMixerTarget| MixerAutomation {
            target,
            mode: ValueMode::Hold,
            points: vec![MixerBreakpoint {
                step: 0,
                value: 0.5,
            }],
        };
        let pan = MixerParam::Strip {
            strip: StripRef::Rack(LEAD),
            param: StripParam::Pan,
        };
        let threshold = MixerParam::Effect {
            device: ECHO,
            param: EffectParam::Threshold,
        };
        let send = MixerParam::Send {
            rack: LEAD,
            target: ROOM,
        };
        let shape = |strip| CompiledMixerTarget::GainScale { strip };
        check(&mixer, &[lane(pan.into())], 16).unwrap();
        check(&mixer, &[lane(shape(StripRef::Rack(LEAD)))], 16).unwrap();
        assert!(check(&mixer, &[lane(shape(StripRef::Rack(NOWHERE)))], 16).is_err());
        assert!(check(&mixer, &[lane(threshold.into())], 16).is_err());
        assert!(check(&mixer, &[lane(pan.into()), lane(pan.into())], 16).is_err());

        // A send has to have been raised before automation may move it.
        assert!(check(&mixer, &[lane(send.into())], 16).is_err());
        mixer.set_param(send, 0.2).unwrap();
        check(&mixer, &[lane(send.into())], 16).unwrap();
    }
}
