//! What makes a mixer whole, stated once.

use super::routing;
use super::{
    CompiledMixerTarget, Mixer, MixerAutomation, MAX_DUCKS, MAX_EFFECT_DEVICES, MAX_INSTRUMENTS,
    MAX_MIXER_AUTOMATIONS, MAX_MIXER_NAME_LEN, MAX_RACKS,
};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;

pub(super) fn validate_name(name: &str, kind: &str) -> Result<()> {
    cadence_notation::name::validate_entity_name(name, MAX_MIXER_NAME_LEN, kind)
}

/// Checks a mixer whole: every strip and rack in itself, then what only the mixer
/// can see across them.
pub(super) fn whole(mixer: &Mixer) -> Result<()> {
    let (master, racks, ducks) = (&mixer.master, &mixer.racks, &mixer.ducks);
    master.check().context("Master")?;
    master.check_send_links(&[]).context("Master")?;

    ensure!(
        racks.len() <= MAX_RACKS,
        "At most {MAX_RACKS} racks are supported"
    );
    let instruments = racks.iter().filter(|r| r.instrument.is_some()).count();
    ensure!(
        instruments <= MAX_INSTRUMENTS,
        "At most {MAX_INSTRUMENTS} racks with an instrument are supported"
    );
    let mut ids = HashSet::with_capacity(racks.len());
    for rack in racks {
        rack.check()?;
        ensure!(ids.insert(rack.id), "Duplicate rack ID {}", rack.id);
    }
    for rack in racks {
        for target in rack.feeds() {
            ensure!(
                ids.contains(&target),
                "Rack '{}' feeds rack:{target}, which is not there",
                rack.name()
            );
        }
    }
    ensure!(
        routing::order(racks).is_some(),
        "Racks feed one another in a loop"
    );

    let mut effects = HashSet::new();
    for (_, strip) in mixer.strips() {
        for effect in strip.chain() {
            ensure!(
                effects.insert(effect.id()),
                "Duplicate effect device ID {}",
                effect.id()
            );
        }
    }
    ensure!(
        effects.len() <= MAX_EFFECT_DEVICES,
        "At most {MAX_EFFECT_DEVICES} effect devices are supported"
    );

    ensure!(
        ducks.len() <= MAX_DUCKS,
        "At most {MAX_DUCKS} ducks are supported"
    );
    let mut duck_ids = HashSet::with_capacity(ducks.len());
    for duck in ducks {
        ensure!(
            duck_ids.insert(duck.id()),
            "Duplicate duck ID {}",
            duck.id()
        );
        ensure!(
            mixer.strip(duck.target()).is_some(),
            "Duck '{}' presses on {}, which is not there",
            duck.name(),
            duck.target()
        );
    }
    Ok(())
}

/// Checks automation compiled for `mixer`.
pub(super) fn automations(
    mixer: &Mixer,
    automations: &[MixerAutomation],
    song_steps: u32,
) -> Result<()> {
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
                "Mixer automation drives nothing: {}",
                param.label()
            ),
        }
    }
    Ok(())
}
