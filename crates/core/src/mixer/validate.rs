//! Sound Rack topology, acyclic bus routing, send/chain, duck, and automation validation.

use super::{
    CompiledMixerTarget, Duck, EffectDevice, MixerAutomation, MixerParamTarget, Rack,
    RackModTarget, RackRef, RackRole, RackSend, MAX_BUS_RACKS, MAX_CHAIN_EFFECTS, MAX_DUCKS,
    MAX_EFFECT_DEVICES, MAX_MIXER_AUTOMATIONS, MAX_RACK_MODULATORS, MAX_RACK_MOD_LINKS,
    MAX_RETURN_RACKS, MAX_SENDS, MAX_VOICE_RACKS,
};
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashSet;

pub(super) fn validate_name(name: &str, kind: &str) -> Result<()> {
    crate::params::validate_entity_name(name, 80, kind)
}

/// Returns true if routing Bus `start_id` to `first_hop` forms a Bus routing cycle.
fn has_bus_cycle(racks: &[&Rack], start_id: u64, first_hop: RackRef) -> bool {
    let mut visited = HashSet::new();
    visited.insert(start_id);
    let mut cur = first_hop;
    while let RackRef::Rack(next_id) = cur {
        if !visited.insert(next_id) {
            return true;
        }
        let Some(next_rack) = racks.iter().find(|r| r.id == next_id) else {
            break;
        };
        if next_rack.role != RackRole::Bus {
            break;
        }
        cur = next_rack.out.output;
    }
    false
}

/// Validate the Sound Rack graph (`master` + `racks` + `ducks`) without cloning.
pub fn validate_rack_graph(master: &Rack, racks: &[&Rack], ducks: &[Duck]) -> Result<()> {
    ensure!(
        master.id == 0 && master.role == RackRole::Master,
        "Master rack must have id 0 and role Master"
    );
    validate_name(&master.name, "Master rack")?;
    ensure!(
        master.voice.is_none(),
        "Master rack cannot carry a voice patch"
    );
    ensure!(
        master.out.output == RackRef::Master,
        "Master rack must output to Master"
    );
    ensure!(
        master.out.sends.is_empty(),
        "Master rack cannot hold outgoing sends"
    );
    master.out.validate()?;

    let voice_count = racks.iter().filter(|r| r.role == RackRole::Voice).count();
    let bus_count = racks.iter().filter(|r| r.role == RackRole::Bus).count();
    let return_count = racks.iter().filter(|r| r.role == RackRole::Return).count();
    ensure!(
        voice_count <= MAX_VOICE_RACKS,
        "At most {MAX_VOICE_RACKS} Voice Racks are supported"
    );
    ensure!(
        bus_count <= MAX_BUS_RACKS,
        "At most {MAX_BUS_RACKS} Bus Racks are supported"
    );
    ensure!(
        return_count <= MAX_RETURN_RACKS,
        "At most {MAX_RETURN_RACKS} Return Racks are supported"
    );

    let find_rack = |id: u64| racks.iter().copied().find(|r| r.id == id);

    let mut rack_ids = HashSet::with_capacity(racks.len());
    for &rack in racks {
        ensure!(rack.id > 0, "Rack ID must be nonzero");
        ensure!(rack_ids.insert(rack.id), "Duplicate rack ID {}", rack.id);
        ensure!(
            rack.role != RackRole::Master,
            "Only the dedicated master field may carry role Master"
        );
        validate_name(&rack.name, "Rack")?;
        rack.out.validate()?;
        match rack.role {
            RackRole::Voice => {
                let voice = rack.voice.as_ref().with_context(|| {
                    format!("Voice Rack '{}' must have a voice patch", rack.name)
                })?;
                voice
                    .validate()
                    .with_context(|| format!("Voice Rack '{}'", rack.name))?;
            }
            RackRole::Bus | RackRole::Return => {
                ensure!(
                    rack.voice.is_none(),
                    "{} Rack '{}' cannot have a voice patch",
                    rack.role.label(),
                    rack.name
                );
            }
            RackRole::Master => unreachable!(),
        }
        ensure!(
            rack.role.can_send() || rack.out.sends.is_empty(),
            "Return Rack '{}' cannot send to other racks",
            rack.name
        );
        match (rack.role, rack.out.output) {
            (_, RackRef::Master) => {}
            (RackRole::Voice, RackRef::Rack(id)) => ensure!(
                find_rack(id).is_some_and(|r| r.role == RackRole::Bus),
                "Voice Rack '{}' may output only to Master or a Bus Rack",
                rack.name
            ),
            (RackRole::Bus, RackRef::Rack(id)) => {
                ensure!(id != rack.id, "Bus '{}' cannot output to itself", rack.name);
                ensure!(
                    find_rack(id).is_some_and(|r| r.role == RackRole::Bus),
                    "Bus Rack '{}' may output only to Master or another Bus Rack",
                    rack.name
                );
            }
            (RackRole::Return, RackRef::Rack(_)) => {
                bail!("Return Racks output to Master; routing a Return to another rack is unsupported");
            }
            (RackRole::Master, _) => unreachable!(),
        }
    }

    // Reject any Bus -> ... -> Bus routing cycle via explicit walk.
    for &rack in racks {
        if rack.role == RackRole::Bus {
            ensure!(
                !has_bus_cycle(racks, rack.id, rack.out.output),
                "Bus routing cycle detected involving bus '{}' (#{})",
                rack.name,
                rack.id
            );
        }
    }

    let mut device_ids = HashSet::new();
    validate_chain(&master.chain, &mut device_ids)?;
    validate_rack_modulators(master)?;
    for &rack in racks {
        validate_chain(&rack.chain, &mut device_ids)?;
        validate_sends(racks, &rack.out.sends)?;
        validate_rack_modulators(rack)?;
    }
    ensure!(
        device_ids.len() <= MAX_EFFECT_DEVICES,
        "At most {MAX_EFFECT_DEVICES} effect devices are supported"
    );

    ensure!(
        ducks.len() <= MAX_DUCKS,
        "At most {MAX_DUCKS} ducks are supported"
    );
    let mut duck_ids = HashSet::with_capacity(ducks.len());
    for duck in ducks {
        ensure!(duck.id > 0, "Duck ID must be nonzero");
        duck.validate()?;
        ensure!(duck_ids.insert(duck.id), "Duplicate duck ID {}", duck.id);
        if let RackRef::Rack(id) = duck.target {
            ensure!(find_rack(id).is_some(), "Duck target rack is missing");
        }
    }
    Ok(())
}

/// Validate compiled runtime mixer automations against a validated Rack graph.
pub fn validate_mixer_automations(
    master: &Rack,
    racks: &[&Rack],
    automations: &[MixerAutomation],
    song_steps: u32,
) -> Result<()> {
    ensure!(
        automations.len() <= MAX_MIXER_AUTOMATIONS,
        "At most {MAX_MIXER_AUTOMATIONS} mixer automation lanes are supported"
    );
    let find_rack = |id: u64| racks.iter().copied().find(|r| r.id == id);
    let has_rack = |r: RackRef| match r {
        RackRef::Master => true,
        RackRef::Rack(id) => find_rack(id).is_some(),
    };
    let find_device = |device_id: u64| {
        racks
            .iter()
            .flat_map(|r| r.chain.iter())
            .chain(master.chain.iter())
            .find(|d| d.id == device_id)
    };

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
            CompiledMixerTarget::Param(MixerParamTarget::Out { rack, .. })
            | CompiledMixerTarget::OutGainScale { rack } => {
                ensure!(has_rack(rack), "Mixer automation rack is missing");
            }
            CompiledMixerTarget::Param(MixerParamTarget::Device { device_id, param }) => {
                let device =
                    find_device(device_id).context("Mixer automation device is missing")?;
                ensure!(
                    device.supports_param(param),
                    "Mixer automation parameter is unsupported by its device"
                );
            }
            CompiledMixerTarget::Param(MixerParamTarget::Send { rack, target }) => {
                let sends = match rack {
                    RackRef::Master => None,
                    RackRef::Rack(id) => find_rack(id).map(|r| r.out.sends.as_slice()),
                };
                ensure!(
                    sends.is_some_and(|s| s.iter().any(|send| send.target == target)),
                    "Mixer automation send is missing"
                );
            }
            CompiledMixerTarget::Param(MixerParamTarget::RackMod {
                rack,
                modulator,
                param,
            }) => {
                let target_rack = match rack {
                    RackRef::Master => Some(master),
                    RackRef::Rack(id) => find_rack(id),
                };
                let m = target_rack
                    .and_then(|r| r.modulator(modulator))
                    .context("Mixer automation rack modulator is missing")?;
                ensure!(
                    m.kind.supports_param(param),
                    "Mixer automation parameter is unsupported by rack modulator '{}'",
                    m.name
                );
            }
            CompiledMixerTarget::Param(MixerParamTarget::RackModLink { rack, link }) => {
                let target_rack = match rack {
                    RackRef::Master => Some(master),
                    RackRef::Rack(id) => find_rack(id),
                };
                ensure!(
                    target_rack.is_some_and(|r| r.mod_link(link).is_some()),
                    "Mixer automation rack mod link is missing"
                );
            }
        }
    }
    Ok(())
}

fn validate_chain(chain: &[EffectDevice], ids: &mut HashSet<u64>) -> Result<()> {
    ensure!(
        chain.len() <= MAX_CHAIN_EFFECTS,
        "At most {MAX_CHAIN_EFFECTS} effects per rack are supported"
    );
    for device in chain {
        ensure!(device.id > 0, "Effect device ID must be nonzero");
        ensure!(
            ids.insert(device.id),
            "Duplicate effect device ID {}",
            device.id
        );
        device.validate()?;
    }
    Ok(())
}

fn validate_rack_modulators(rack: &Rack) -> Result<()> {
    ensure!(
        rack.modulators.len() <= MAX_RACK_MODULATORS,
        "At most {MAX_RACK_MODULATORS} rack modulators per rack are supported"
    );
    let mut mod_ids = HashSet::with_capacity(rack.modulators.len());
    for m in &rack.modulators {
        ensure!(m.id > 0, "Rack modulator ID must be nonzero");
        ensure!(
            mod_ids.insert(m.id),
            "Duplicate rack modulator ID {} on '{}'",
            m.id,
            rack.name
        );
        validate_name(&m.name, "Rack modulator")?;
        m.kind
            .validate()
            .with_context(|| format!("Rack '{}' modulator '{}'", rack.name, m.name))?;
    }

    ensure!(
        rack.mod_links.len() <= MAX_RACK_MOD_LINKS,
        "At most {MAX_RACK_MOD_LINKS} modulation links per rack are supported"
    );
    let mut link_ids = HashSet::with_capacity(rack.mod_links.len());
    let mut seen_pairs = HashSet::with_capacity(rack.mod_links.len());
    for link in &rack.mod_links {
        ensure!(link.id > 0, "Rack mod link ID must be nonzero");
        ensure!(
            link_ids.insert(link.id),
            "Duplicate rack mod link ID {} on '{}'",
            link.id,
            rack.name
        );
        ensure!(
            mod_ids.contains(&link.from_mod),
            "Rack mod link {} on '{}' references missing modulator {}",
            link.id,
            rack.name,
            link.from_mod
        );
        ensure!(
            link.amount.is_finite() && (-1.0..=1.0).contains(&link.amount),
            "Rack mod link {} depth must be finite and within -1..=1",
            link.id
        );
        ensure!(
            seen_pairs.insert((link.from_mod, link.target)),
            "Duplicate modulation link from modulator {} to {} on '{}'",
            link.from_mod,
            link.target.label(),
            rack.name
        );
        match link.target {
            RackModTarget::Out { .. } => {}
            RackModTarget::Send { target } => {
                ensure!(
                    rack.out.sends.iter().any(|s| s.target == target),
                    "Rack mod link {} on '{}' targets missing send -> rack:{target}",
                    link.id,
                    rack.name
                );
            }
            RackModTarget::Effect { device, param } => {
                let dev = rack
                    .chain
                    .iter()
                    .find(|d| d.id == device)
                    .with_context(|| {
                        format!(
                            "Rack mod link {} on '{}' targets missing effect #{device}",
                            link.id, rack.name
                        )
                    })?;
                ensure!(
                    dev.supports_param(param),
                    "Rack mod link {} on '{}' targets unsupported param {} on effect '{}'",
                    link.id,
                    rack.name,
                    param.label(),
                    dev.name
                );
            }
        }
    }
    Ok(())
}

fn validate_sends(racks: &[&Rack], sends: &[RackSend]) -> Result<()> {
    ensure!(
        sends.len() <= MAX_SENDS,
        "At most {MAX_SENDS} sends per rack are supported"
    );
    let mut targets = HashSet::with_capacity(sends.len());
    for send in sends {
        ensure!(targets.insert(send.target), "Duplicate send destination");
        ensure!(
            racks
                .iter()
                .any(|r| r.id == send.target && r.role == RackRole::Return),
            "Send target must be an existing Return Rack"
        );
        ensure!(
            send.amount.is_finite() && (0.0..=1.0).contains(&send.amount),
            "Send amount must be within 0..1"
        );
    }
    Ok(())
}

/// Return all valid, acyclic [`RackRef`] output destinations for `source_id`
/// (`Master` first, followed by every valid non-cyclic `Bus` Rack in order).
///
/// Single source of truth shared by UI output cyclers and validation tests.
pub fn valid_output_targets(racks: &[Rack], source_id: u64) -> Vec<RackRef> {
    let Some(source) = racks.iter().find(|r| r.id == source_id) else {
        return vec![RackRef::Master];
    };
    let refs: Vec<&Rack> = racks.iter().collect();
    let mut out = vec![RackRef::Master];
    match source.role {
        RackRole::Return | RackRole::Master => out,
        RackRole::Voice => {
            for r in racks {
                if r.role == RackRole::Bus {
                    out.push(RackRef::Rack(r.id));
                }
            }
            out
        }
        RackRole::Bus => {
            for r in racks {
                if r.role != RackRole::Bus || r.id == source_id {
                    continue;
                }
                if !has_bus_cycle(&refs, source_id, RackRef::Rack(r.id)) {
                    out.push(RackRef::Rack(r.id));
                }
            }
            out
        }
    }
}
