//! The edits that turn one project into another.
use crate::material::{Edit, Id, Project};
use crate::params::ParamRef;
use cadence_sound::mixer::{OutParam, RackRef};

/// Compute minimal changed-object [`Edit`] deltas transforming `before` into `after`,
/// so undo/redo journal entries store compact edits instead of full-project snapshots.
pub fn diff_project_edits(before: &Project, after: &Project) -> Vec<Edit> {
    let mut edits = Vec::new();
    if before.title != after.title {
        edits.push(Edit::RenameProject {
            title: after.title.to_string(),
        });
    }
    if (before.bpm.as_f64() - after.bpm.as_f64()).abs() > f64::EPSILON {
        edits.push(Edit::SetTempo {
            bpm: after.bpm.as_f64(),
        });
    }
    if before.time_signature != after.time_signature {
        edits.push(Edit::SetTimeSignature {
            time_signature: after.time_signature,
        });
    }
    if before.root_midi != after.root_midi || before.scale != after.scale {
        edits.push(Edit::SetKey {
            root_midi: after.root_midi,
            scale: after.scale.clone(),
        });
    }
    if before.feel != after.feel {
        edits.push(Edit::SetFeel { amount: after.feel });
    }
    if before.bars != after.bars {
        edits.push(Edit::SetBars {
            bars: after.bars.get(),
        });
    }
    if before.end != after.end {
        edits.push(Edit::SetEndRule { end: after.end });
    }

    // Additions & modifications first (in reference order).
    // 1. Racks: create new Racks (with empty chain so moved effects settle cleanly),
    //    update existing Rack metadata/voice, and diff Out strip gain/pan via `Edit::SetParam`.
    for rack in &after.racks {
        match before.rack(rack.id) {
            None => {
                let mut created = rack.clone();
                created.chain.clear();
                created.modulators.clear();
                created.mod_links.clear();
                edits.push(Edit::CreateRack { rack: created });
            }
            Some(prev) => {
                let name = (prev.name != rack.name).then(|| rack.name.clone());
                let output =
                    (prev.out().output() != rack.out().output()).then_some(rack.out().output());
                let sends =
                    (prev.out().sends() != rack.out().sends()).then(|| rack.out().sends().to_vec());
                if name.is_some() || output.is_some() || sends.is_some() {
                    edits.push(Edit::UpdateRackMeta {
                        id: rack.id,
                        name,
                        output,
                        sends,
                    });
                }
                if prev.voice_patch() != rack.voice_patch() {
                    if let Some(voice) = rack.voice_patch() {
                        edits.push(Edit::UpdateRackVoice {
                            id: rack.id,
                            voice: voice.clone(),
                        });
                    }
                }
                if prev.out().gain() != rack.out().gain() {
                    edits.push(Edit::SetParam {
                        address: ParamRef::Out {
                            rack: RackRef::Rack(rack.id),
                            param: OutParam::Gain,
                        },
                        value: rack.out().gain(),
                    });
                }
                if prev.out().pan() != rack.out().pan() {
                    edits.push(Edit::SetParam {
                        address: ParamRef::Out {
                            rack: RackRef::Rack(rack.id),
                            param: OutParam::Pan,
                        },
                        value: rack.out().pan(),
                    });
                }
            }
        }
    }
    if before.master.out().gain() != after.master.out().gain() {
        edits.push(Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Gain,
            },
            value: after.master.out().gain(),
        });
    }
    if before.master.out().pan() != after.master.out().pan() {
        edits.push(Edit::SetParam {
            address: ParamRef::Out {
                rack: RackRef::Master,
                param: OutParam::Pan,
            },
            value: after.master.out().pan(),
        });
    }

    // 2. Effects across all Racks + Master: remove deleted devices, then add/move/update
    //    chains in exact target slot order.
    let mut sim_racks: std::collections::HashMap<RackRef, Vec<Id>> =
        std::collections::HashMap::new();
    for rack in &before.racks {
        let mut ids = Vec::with_capacity(rack.chain.len());
        for dev in &rack.chain {
            if after.device(dev.id).is_none() {
                edits.push(Edit::RemoveEffect { device: dev.id });
            } else {
                ids.push(dev.id);
            }
        }
        sim_racks.insert(RackRef::Rack(rack.id), ids);
    }
    let mut master_ids = Vec::with_capacity(before.master.chain.len());
    for dev in &before.master.chain {
        if after.device(dev.id).is_none() {
            edits.push(Edit::RemoveEffect { device: dev.id });
        } else {
            master_ids.push(dev.id);
        }
    }
    sim_racks.insert(RackRef::Master, master_ids);
    for rack in &after.racks {
        sim_racks.entry(RackRef::Rack(rack.id)).or_default();
    }

    let target_chains = after
        .racks
        .iter()
        .map(|r| (RackRef::Rack(r.id), r.chain.as_slice()))
        .chain(std::iter::once((
            RackRef::Master,
            after.master.chain.as_slice(),
        )));
    for (rack_ref, chain) in target_chains {
        for (slot, dev) in chain.iter().enumerate() {
            match before.device(dev.id) {
                None => {
                    let cur_len = sim_racks.get(&rack_ref).map_or(0, Vec::len);
                    let index = if slot == cur_len { None } else { Some(slot) };
                    edits.push(Edit::AddEffect {
                        rack: rack_ref,
                        device: dev.clone(),
                        index,
                    });
                    sim_racks.entry(rack_ref).or_default().insert(slot, dev.id);
                }
                Some((_, prev_dev)) => {
                    let already_in_place = sim_racks
                        .get(&rack_ref)
                        .and_then(|v| v.get(slot))
                        .is_some_and(|&id| id == dev.id);
                    if !already_in_place {
                        edits.push(Edit::MoveEffect {
                            device: dev.id,
                            target_rack: rack_ref,
                            target_slot: Some(slot),
                        });
                        for list in sim_racks.values_mut() {
                            list.retain(|&id| id != dev.id);
                        }
                        sim_racks.entry(rack_ref).or_default().insert(slot, dev.id);
                    }
                    let name = (prev_dev.name != dev.name).then(|| dev.name.clone());
                    let bypassed = (prev_dev.bypassed != dev.bypassed).then_some(dev.bypassed);
                    let kind = (prev_dev.kind != dev.kind).then_some(dev.kind);
                    if name.is_some() || bypassed.is_some() || kind.is_some() {
                        edits.push(Edit::UpdateEffect {
                            device: dev.id,
                            name,
                            bypassed,
                            kind,
                        });
                    }
                }
            }
        }
    }

    // 2b. Rack-level modulators and links across all Racks + Master.
    let after_racks = after
        .racks
        .iter()
        .map(|r| (RackRef::Rack(r.id), r))
        .chain(std::iter::once((RackRef::Master, &after.master)));
    for (rack_ref, after_rack) in after_racks {
        let prev_rack = before.rack_ref(rack_ref);
        if let Some(prev) = prev_rack {
            for prev_link in &prev.mod_links {
                let keep = after_rack.mod_link(prev_link.id()).is_some_and(|al| {
                    al.from_mod() == prev_link.from_mod() && al.target() == prev_link.target()
                });
                if !keep {
                    edits.push(Edit::RemoveRackModLink {
                        rack: rack_ref,
                        link: prev_link.id(),
                    });
                }
            }
            for prev_mod in &prev.modulators {
                let keep = after_rack
                    .modulator(prev_mod.id)
                    .is_some_and(|am| am.kind.tag() == prev_mod.kind.tag());
                if !keep {
                    edits.push(Edit::RemoveRackModulator {
                        rack: rack_ref,
                        modulator: prev_mod.id,
                    });
                }
            }
        }
        for m in &after_rack.modulators {
            let prev_mod = prev_rack
                .and_then(|pr| pr.modulator(m.id))
                .filter(|pm| pm.kind.tag() == m.kind.tag());
            match prev_mod {
                None => edits.push(Edit::AddRackModulator {
                    rack: rack_ref,
                    modulator: m.clone(),
                }),
                Some(pm) => {
                    let name = (pm.name != m.name).then(|| m.name.clone());
                    let bypassed = (pm.bypassed != m.bypassed).then_some(m.bypassed);
                    let trigger_lane =
                        (pm.trigger_lane != m.trigger_lane).then_some(m.trigger_lane);
                    if name.is_some() || bypassed.is_some() || trigger_lane.is_some() {
                        edits.push(Edit::UpdateRackModulator {
                            rack: rack_ref,
                            modulator: m.id,
                            name,
                            bypassed,
                            trigger_lane,
                        });
                    }
                    if pm.kind != m.kind {
                        for &param in m.kind.params() {
                            if let Some(val) = m.kind.read_native(param) {
                                if pm.kind.read_native(param) != Some(val) {
                                    edits.push(Edit::SetParam {
                                        address: ParamRef::RackMod {
                                            rack: rack_ref,
                                            modulator: m.id,
                                            param,
                                        },
                                        value: val,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        for link in &after_rack.mod_links {
            let prev_link = prev_rack
                .and_then(|pr| pr.mod_link(link.id()))
                .filter(|pl| pl.from_mod() == link.from_mod() && pl.target() == link.target());
            match prev_link {
                None => edits.push(Edit::AddRackModLink {
                    rack: rack_ref,
                    link: *link,
                }),
                Some(pl) if pl.amount() != link.amount() => {
                    edits.push(Edit::SetParam {
                        address: ParamRef::RackModLink {
                            rack: rack_ref,
                            link: link.id(),
                        },
                        value: link.amount(),
                    });
                }
                Some(_) => {}
            }
        }
    }
    for node in &after.nodes {
        if before.nodes.iter().find(|b| b.id == node.id) != Some(node) {
            edits.push(Edit::PutNode { node: node.clone() });
        }
    }
    if before.harmony != after.harmony {
        edits.push(Edit::SetHarmony {
            node: after.harmony,
        });
    }
    if before.timing != after.timing {
        edits.push(Edit::SetLiveTiming {
            timing: after.timing,
        });
    }
    for lane in &after.lanes {
        if before.lanes.iter().find(|b| b.id == lane.id) != Some(lane) {
            edits.push(Edit::PutLane { lane: lane.clone() });
        }
    }
    for sec in &after.sections {
        if before.sections.iter().find(|b| b.id == sec.id) != Some(sec) {
            edits.push(Edit::PutSection {
                section: sec.clone(),
            });
        }
    }
    for instance in &after.instances {
        if before.instances.iter().find(|b| b.id == instance.id) != Some(instance) {
            edits.push(Edit::PutInstance {
                instance: instance.clone(),
            });
        }
    }
    for m in &after.modulations {
        if before.modulations.iter().find(|b| b.id == m.id) != Some(m) {
            edits.push(Edit::PutModulation {
                modulation: m.clone(),
            });
        }
    }
    for d in &after.ducks {
        if before.ducks.iter().find(|b| b.id() == d.id()) != Some(d) {
            edits.push(Edit::PutDuck { duck: d.clone() });
        }
    }
    for mc in &after.macros {
        if before.macros.iter().find(|b| b.index == mc.index) != Some(mc) {
            edits.push(Edit::PutMacro {
                macro_control: mc.clone(),
            });
        }
    }

    // Removals second (in reverse dependency order: modulations before macros/targets).
    for d in &before.ducks {
        if !after.ducks.iter().any(|a| a.id() == d.id()) {
            edits.push(Edit::RemoveDuck { id: d.id() });
        }
    }
    for m in &before.modulations {
        if !after.modulations.iter().any(|a| a.id == m.id) {
            edits.push(Edit::RemoveModulation { id: m.id });
        }
    }
    for mc in &before.macros {
        if !after.macros.iter().any(|a| a.index == mc.index) {
            edits.push(Edit::RemoveMacro { index: mc.index });
        }
    }
    for instance in &before.instances {
        if !after.instances.iter().any(|a| a.id == instance.id) {
            edits.push(Edit::RemoveInstance { id: instance.id });
        }
    }
    for sec in &before.sections {
        if !after.sections.iter().any(|a| a.id == sec.id) {
            edits.push(Edit::RemoveSection { id: sec.id });
        }
    }
    for lane in &before.lanes {
        if !after.lanes.iter().any(|a| a.id == lane.id) {
            edits.push(Edit::RemoveLane { id: lane.id });
        }
    }
    let mut cur_lane_ids: Vec<Id> = before
        .lanes
        .iter()
        .filter(|l| after.lanes.iter().any(|a| a.id == l.id))
        .map(|l| l.id)
        .collect();
    for lane in &after.lanes {
        if !cur_lane_ids.contains(&lane.id) {
            cur_lane_ids.push(lane.id);
        }
    }
    for (target_index, lane) in after.lanes.iter().enumerate() {
        if cur_lane_ids.get(target_index) != Some(&lane.id) {
            if let Some(pos) = cur_lane_ids.iter().position(|&id| id == lane.id) {
                cur_lane_ids.remove(pos);
                cur_lane_ids.insert(target_index, lane.id);
                edits.push(Edit::ReorderLane {
                    lane: lane.id,
                    target_index,
                });
            }
        }
    }
    for node in &before.nodes {
        if !after.nodes.iter().any(|a| a.id == node.id) {
            edits.push(Edit::RemoveNode { id: node.id });
        }
    }
    for rack in &before.racks {
        if !after.racks.iter().any(|a| a.id == rack.id) {
            edits.push(Edit::RemoveRack { id: rack.id });
        }
    }
    edits
}
