//! Sources and typed parameter addresses for modulation.
use super::{
    push_typed_nodes, Id, ModTargetNode, NodeType, ParamRef, Project, RackRef, RackRole, RefChoice,
    Rows, ValueUnit, WorkflowDraft,
};
use crate::drafts::workflow_view::{format_mod_node, format_mod_param, rack_display_name};
use cadence_core::macros::{MacroControl, MAX_PROJECT_MACROS};
use cadence_core::mixer::OutParam;
use cadence_core::params::{ConductorSlotParam, VoiceSlotParam};
use cadence_core::rack::{RackParam, ZoneParam};

impl WorkflowDraft {
    pub(super) fn values(&self, project: &Project, out: &mut Rows<'_, RefChoice>) {
        push_typed_nodes(
            project,
            NodeType::Values(ValueUnit::Normalized),
            "Values",
            |id, label, detail| {
                out.existing(id, label, detail);
            },
        );
        out.create(
            "New inline Values curve",
            "Unnamed 16-step normalized Ramp curve owned by this modulation",
        );
    }

    pub(super) fn modulation_targets(&self, project: &Project, out: &mut Rows<'_, ModTargetNode>) {
        for r in &project.racks {
            let detail = match r.voice_patch() {
                Some(p) => format!("Sound Rack ({}z) · #{}", p.zones().len(), r.id),
                None => format!("{} Rack · #{}", r.role().label(), r.id),
            };
            out.item(
                Some(r.id),
                r.name.clone(),
                detail,
                ModTargetNode::Rack(r.rack_ref()),
            );
        }
        out.item(
            None,
            "Master".into(),
            "Master Rack".into(),
            ModTargetNode::Rack(RackRef::Master),
        );
        for (owner, dev) in project.all_effects_with_owner() {
            let owner_name = rack_display_name(project, owner);
            out.item(
                Some(dev.id),
                format!("{owner_name} · {}", dev.name),
                format!(
                    "{} FX ({}) · #{}",
                    if owner.is_master() { "Master" } else { "Chain" },
                    dev.kind.short_tag(),
                    dev.id
                ),
                ModTargetNode::Effect(dev.id),
            );
        }
        for idx in 0..MAX_PROJECT_MACROS {
            let index = idx as u8;
            let (label, detail) = match project.macro_control(index) {
                Some(mac) => (
                    format!("M{} · {}", idx + 1, mac.name),
                    format!("Project Macro · {} bindings", mac.bindings.len()),
                ),
                None => (
                    format!("M{} · {}", idx + 1, MacroControl::default_name(index)),
                    "Project Macro · unassigned (auto-creates slot)".into(),
                ),
            };
            out.item(None, label, detail, ModTargetNode::Macro(index));
        }
        // Score targets: transform Nodes, Lanes, Song conductor, and Sections!
        for node in &project.nodes {
            let params = node.body.supported_params();
            if params.is_empty() {
                continue;
            }
            out.item(
                Some(node.id),
                node.display_name(),
                format!(
                    "Score node ({}) · {} param(s) · #{}",
                    node.body.label(),
                    params.len(),
                    node.id
                ),
                ModTargetNode::Node(node.id),
            );
        }
        for lane in &project.lanes {
            let rack_name = project
                .rack(lane.rack)
                .map_or("Missing", |r| r.name.as_str());
            out.item(
                Some(lane.id),
                lane.name.clone(),
                format!(
                    "Score lane ({rack_name}) · Transpose/Dynamics/Feel · #{}",
                    lane.id
                ),
                ModTargetNode::Lane(lane.id),
            );
        }
        out.item(
            None,
            "Song".into(),
            "Score conductor · Tempo / Feel".into(),
            ModTargetNode::Song,
        );
        for sec in &project.sections {
            out.item(
                Some(sec.id),
                sec.name.clone(),
                format!("Score section · Tempo / Feel · #{}", sec.id),
                ModTargetNode::Section(sec.id),
            );
        }
        for lane in &project.lanes {
            for pl in &lane.placements {
                let nname = project
                    .node(pl.node)
                    .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                out.item(
                    Some(pl.id),
                    format!("{} · {} #{}", lane.name, nname, pl.id),
                    "Placement voice · Transpose / Dynamics / Feel".into(),
                    ModTargetNode::Placement(pl.id),
                );
            }
        }
        for item in project.sheet_items() {
            if let Some(pl) = item.as_play() {
                let lname = project
                    .lane(item.lane())
                    .map_or("Lane", |l| l.name.as_str());
                let nname = project
                    .node(pl.node)
                    .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                out.item(
                    Some(pl.id),
                    format!("{lname} · {nname} #{}", pl.id),
                    "Placement voice · Transpose / Dynamics / Feel".into(),
                    ModTargetNode::Placement(pl.id),
                );
            }
        }
    }

    fn voice_parameters(
        &self,
        rack_id: Id,
        patch: &cadence_core::rack::RackPatch,
        out: &mut Rows<'_, ParamRef>,
    ) {
        let multi_zone = patch.zones().len() > 1;
        for p in RackParam::ALL {
            out.item(
                None,
                format!("Rack · {}", p.label()),
                format!("{} · {}", p.module(), p.name()),
                ParamRef::Rack {
                    rack: rack_id,
                    param: p,
                },
            );
        }
        for zone in patch.zones() {
            for zp in ZoneParam::ALL
                .iter()
                .copied()
                .filter(|p| p.is_automatable())
            {
                let label = if multi_zone {
                    format!("z{} {} · {}", zone.id(), zone.name(), zp.label())
                } else {
                    format!("Zone · {}", zp.label())
                };
                out.item(
                    None,
                    label,
                    format!("z{} · {}", zone.id(), zp.name()),
                    ParamRef::Zone {
                        rack: rack_id,
                        zone: zone.id(),
                        param: zp,
                    },
                );
            }
            for m in zone.modules() {
                for &mp in m.kind.tag().params() {
                    if !mp.is_automatable() {
                        continue;
                    }
                    let label = if multi_zone {
                        format!("{}.{} · {}", zone.name(), m.name, mp.label())
                    } else {
                        format!("{} · {}", m.name, mp.label())
                    };
                    out.item(
                        None,
                        label,
                        format!(
                            "z{} m{} · {} · {}",
                            zone.id(),
                            m.id,
                            m.kind.tag().short_badge(),
                            mp.name()
                        ),
                        ParamRef::Module {
                            rack: rack_id,
                            zone: zone.id(),
                            module: m.id,
                            param: mp,
                        },
                    );
                }
            }
            for c in zone.cables() {
                let from = zone
                    .module(c.from_module)
                    .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                let to = zone
                    .module(c.to_module)
                    .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                out.item(
                    None,
                    format!("Cable c{} · {from} → {to}.{}", c.id, c.to_port.slug()),
                    format!("z{} attenuverter", zone.id()),
                    ParamRef::Cable {
                        rack: rack_id,
                        zone: zone.id(),
                        cable: c.id,
                    },
                );
            }
        }
    }

    fn rack_parameters(&self, project: &Project, rack_ref: RackRef, out: &mut Rows<'_, ParamRef>) {
        let Some(rack_obj) = project.rack_ref(rack_ref) else {
            return;
        };
        if let (RackRef::Rack(id), Some(patch)) = (rack_ref, rack_obj.voice_patch()) {
            self.voice_parameters(id, patch, out);
        }
        out.item(
            None,
            "Out · Gain".into(),
            format!(
                "{} output gain scale (multiplies fader & duck)",
                rack_obj.name
            ),
            ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            },
        );
        out.item(
            None,
            "Out · Pan".into(),
            format!("{} stereo balance", rack_obj.name),
            ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Pan,
            },
        );
        if rack_obj.role().can_send() {
            for ret in project
                .racks
                .iter()
                .filter(|r| r.role() == RackRole::Return)
            {
                out.item(
                    Some(ret.id),
                    format!("Send → {}", ret.name),
                    format!("Automate send level to Return #{}", ret.id),
                    ParamRef::Send {
                        rack: rack_ref,
                        target: ret.id,
                    },
                );
            }
        }

        for source in &rack_obj.modulators {
            for &param in source.kind.params() {
                let target = ParamRef::RackMod {
                    rack: rack_ref,
                    modulator: source.id,
                    param,
                };
                out.item(
                    None,
                    format_mod_param(project, target),
                    format!("{} · {}", source.kind.label(), param.name()),
                    target,
                );
            }
        }
        for link in &rack_obj.mod_links {
            let target = ParamRef::RackModLink {
                rack: rack_ref,
                link: link.id(),
            };
            out.item(
                None,
                format_mod_param(project, target),
                format!("Modulation amount · link #{}", link.id()),
                target,
            );
        }
    }

    pub(super) fn modulation_parameters(&self, project: &Project, out: &mut Rows<'_, ParamRef>) {
        if let Some(node) = self.modulation().and_then(|m| m.target_node) {
            match node {
                ModTargetNode::Rack(rack_ref) => self.rack_parameters(project, rack_ref, out),
                ModTargetNode::Effect(dev_id) => {
                    if let Some((_, dev)) = project.device(dev_id) {
                        for &ep in dev.params() {
                            out.item(
                                None,
                                ep.label().into(),
                                format!("{} · {}", dev.name, ep.name()),
                                ParamRef::Effect {
                                    device: dev_id,
                                    param: ep,
                                },
                            );
                        }
                    }
                }
                ModTargetNode::Macro(index) => {
                    if usize::from(index) >= MAX_PROJECT_MACROS {
                        return;
                    }
                    out.item(
                        None,
                        format!("M{} Value", usize::from(index) + 1),
                        "Project Macro position (0..100%)".into(),
                        ParamRef::Macro { index },
                    );
                }
                ModTargetNode::Node(node_id) => {
                    if let Some(target_node) = project.node(node_id) {
                        for &np in target_node.body.supported_params() {
                            out.item(
                                None,
                                np.label().into(),
                                format!(
                                    "Score parameter · {} ({})",
                                    target_node.display_name(),
                                    np.slug()
                                ),
                                ParamRef::Node {
                                    node: node_id,
                                    param: np,
                                },
                            );
                        }
                    }
                }
                ModTargetNode::Lane(lane_id) => {
                    let Some(lane) = project.lane(lane_id) else {
                        return;
                    };
                    let lname = &lane.name;
                    for &slot in VoiceSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Voice slot on '{lname}' ({})", slot.slug()),
                            ParamRef::Lane {
                                lane: lane_id,
                                slot,
                            },
                        );
                    }
                }
                ModTargetNode::Placement(placement_id) => {
                    if project.any_placement(placement_id).is_none() {
                        return;
                    }
                    let pl_label = format_mod_node(project, ModTargetNode::Placement(placement_id));
                    for &slot in VoiceSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Voice slot on placement '{pl_label}' ({})", slot.slug()),
                            ParamRef::Placement {
                                placement: placement_id,
                                slot,
                            },
                        );
                    }
                }
                ModTargetNode::Song => {
                    for &slot in ConductorSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Song conductor ({})", slot.slug()),
                            ParamRef::Song { slot },
                        );
                    }
                }
                ModTargetNode::Section(sec_id) => {
                    let Some(section) = project.section(sec_id) else {
                        return;
                    };
                    let sname = &section.name;
                    for &slot in ConductorSlotParam::ALL {
                        out.item(
                            None,
                            slot.label().into(),
                            format!("Section conductor on '{sname}' ({})", slot.slug()),
                            ParamRef::Section {
                                section: sec_id,
                                slot,
                            },
                        );
                    }
                }
            }
        }
    }
}
