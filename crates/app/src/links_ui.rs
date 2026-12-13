//! Parameter labels, binding candidates and downstream Values consumers.
use super::*;
use crate::view::PatternConsumerChip;
use cadence_core::mixer::EffectKind;
use cadence_core::params::resolve_control_for_rack;

/// Single source of truth for human-readable short Voice Rack parameter labels
/// using actual zone/module/cable names instead of raw IDs.
pub(crate) fn format_voice_param_short(
    project: &Project,
    rack: Id,
    param: InstrumentParam,
) -> String {
    project.format_voice_param_short(rack, param)
}

/// Pick the shortest unambiguous `TransformOp::Control { target }` string for `param` on `rack`
/// that round-trips cleanly through `resolve_control_for_rack`.
pub(crate) fn canonical_control_target_name(rack: &RackPatch, param: InstrumentParam) -> String {
    if let Some(pin) = rack.panel_pins().iter().find(|p| p.target == param) {
        let label = pin.display_label();
        if resolve_control_for_rack(label, rack).ok() == Some(param) {
            return label.to_string();
        }
    }
    match param {
        InstrumentParam::Rack { param } => param.name().to_string(),
        InstrumentParam::Module {
            zone,
            module,
            param: mp,
        } => {
            if resolve_control_for_rack(mp.name(), rack).ok() == Some(param) {
                return mp.name().to_string();
            }
            if let Some(z) = rack.zone(zone) {
                if let Some(m) = z.module(module) {
                    let mod_qual = format!("{}.{}", m.name, mp.name());
                    if resolve_control_for_rack(&mod_qual, rack).ok() == Some(param) {
                        return mod_qual;
                    }
                    return format!("z{zone}.{}.{}", m.name, mp.name());
                }
            }
            mp.name().to_string()
        }
        InstrumentParam::Zone { zone, param: zp } => {
            if let Some(z) = rack.zone(zone) {
                let named = format!("{}.{}", z.name(), zp.name());
                if resolve_control_for_rack(&named, rack).ok() == Some(param) {
                    return named;
                }
            }
            format!("z{zone}.{}", zp.name())
        }
        InstrumentParam::Cable { zone, cable } => {
            if rack.zones().len() == 1 {
                format!("c{cable}")
            } else {
                format!("z{zone}.c{cable}")
            }
        }
    }
}

/// Human-readable short label for a [`cadence_core::mixer::RackModTarget`] on `rack`.
pub(crate) fn format_rack_mod_target(
    project: &Project,
    rack: RackRef,
    target: cadence_core::mixer::RackModTarget,
) -> String {
    project.format_rack_mod_target(rack, target)
}

/// Single source of truth for human-readable `ParamRef` target labels across
/// links menus, node consumer chips, action palette, and modulation workflows.
pub(crate) fn format_modulation_target(project: &Project, target: ParamRef) -> String {
    project.param_target_label(target)
}

/// Downstream consumer chips rendered on `Values` nodes in the Pattern deck.
pub(crate) fn values_node_consumers(project: &Project, node_id: Id) -> Vec<PatternConsumerChip> {
    let mut chips = Vec::new();
    for m in project.modulations.iter().filter(|m| m.node == node_id) {
        let label = format!("Drives {}", format_modulation_target(project, m.target));
        chips.push(PatternConsumerChip {
            label,
            detail: m.name.clone(),
        });
    }
    if project.harmony == Some(node_id) {
        chips.push(PatternConsumerChip {
            label: "Song Harmony".into(),
            detail: "Conductor".into(),
        });
    }
    for sec in &project.sections {
        if sec.conductor.harmony == Some(node_id) {
            chips.push(PatternConsumerChip {
                label: format!("Section {} Harmony", sec.name),
                detail: "Conductor".into(),
            });
        }
    }
    for (owner, dev) in project.all_effects_with_owner() {
        if matches!(dev.kind, EffectKind::Filter(fp) if fp.env_node_id == Some(node_id)) {
            chips.push(PatternConsumerChip {
                label: format!("Filter Env · {}", dev.name),
                detail: project.entity_name(EntityRef::Rack(owner)),
            });
        }
    }
    for n in &project.nodes {
        if n.body.sources().contains(&node_id) {
            let label = match &n.body {
                NodeBody::Apply {
                    op: TransformOp::Control { target },
                    ..
                } => format!("Control {target}"),
                _ => format!("Feeds {}", n.display_name()),
            };
            chips.push(PatternConsumerChip {
                label,
                detail: kind_label(&n.body).into(),
            });
        }
    }
    chips
}

impl Parameters<'_> {
    /// Enumerate every automatable `ParamRef` across Sound and Score addresses
    /// (`Rack`, `Zone`, `Module`, `Cable`, `Out`, `Send`, `Effect`, `Node`, `Lane`, `Song`,
    /// `Section`) for fuzzy Macro/Section-Value binding pickers.
    pub(crate) fn all_bindable_macro_targets(&self) -> Vec<(ParamRef, String, String)> {
        let project = self.project();
        let mut out = Vec::new();
        let mut push_addr = |addr: ParamRef| {
            if !cadence_core::macros::MacroBinding::accepts(addr) {
                return;
            }
            let (kind, label) = self.format_macro_target(addr);
            let cur = self
                .read_param_normalized(addr)
                .map(|n| self.format_param_normalized_value(addr, n))
                .unwrap_or_else(|| match addr {
                    ParamRef::Lane {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamRef::Placement {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamRef::Section { .. } => "Inherited".into(),
                    _ => "0%".into(),
                });
            out.push((addr, format!("[{}] {label}", kind.badge()), cur));
        };

        // 1–4. Rack, Zone, Module, Cable parameters across every Voice Rack.
        for r in project.voice_racks() {
            let Some(patch) = r.voice_patch() else {
                continue;
            };
            for p in RackParam::ALL {
                if p.is_automatable() {
                    push_addr(ParamRef::Rack {
                        rack: r.id,
                        param: p,
                    });
                }
            }
            for zone in patch.zones() {
                for zp in ZoneParam::ALL
                    .iter()
                    .copied()
                    .filter(|p| p.is_automatable())
                {
                    push_addr(ParamRef::Zone {
                        rack: r.id,
                        zone: zone.id(),
                        param: zp,
                    });
                }
                for m in zone.modules() {
                    for &mp in m.kind.tag().params() {
                        if mp.is_automatable() {
                            push_addr(ParamRef::Module {
                                rack: r.id,
                                zone: zone.id(),
                                module: m.id,
                                param: mp,
                            });
                        }
                    }
                }
                for c in zone.cables() {
                    push_addr(ParamRef::Cable {
                        rack: r.id,
                        zone: zone.id(),
                        cable: c.id,
                    });
                }
            }
        }

        // 5. Out Gain & Pan across all Racks + Master.
        for rack_ref in workspace::mixer::strips(project).map(|r| r.rack_ref()) {
            push_addr(ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Gain,
            });
            push_addr(ParamRef::Out {
                rack: rack_ref,
                param: OutParam::Pan,
            });
        }

        // 6. Rack → Return Sends (all valid Voice/Bus source × Return target pairs).
        let returns: Vec<Id> = project
            .racks
            .iter()
            .filter(|r| r.role() == RackRole::Return)
            .map(|r| r.id)
            .collect();
        for r in &project.racks {
            if r.role().can_send() {
                for &ret_id in &returns {
                    push_addr(ParamRef::Send {
                        rack: r.rack_ref(),
                        target: ret_id,
                    });
                }
            }
        }

        // 7. Effect parameters across all Rack chains + Master chain.
        for dev in project.all_effects() {
            for &ep in dev.params() {
                if dev.read_normalized(ep).is_some() {
                    push_addr(ParamRef::Effect {
                        device: dev.id,
                        param: ep,
                    });
                }
            }
        }

        // 7b. Rack-level modulator parameters & modulation link depths.
        for r in project.racks.iter().chain(std::iter::once(&project.master)) {
            let rref = r.rack_ref();
            for m in &r.modulators {
                for &param in m.kind.params() {
                    if m.kind.read_normalized(param).is_some() {
                        push_addr(ParamRef::RackMod {
                            rack: rref,
                            modulator: m.id,
                            param,
                        });
                    }
                }
            }
            for link in &r.mod_links {
                push_addr(ParamRef::RackModLink {
                    rack: rref,
                    link: link.id(),
                });
            }
        }

        // 8. Score-level Node parameters across transform nodes.
        for node in &project.nodes {
            for &param in node.body.supported_params() {
                push_addr(ParamRef::Node {
                    node: node.id,
                    param,
                });
            }
        }

        // 9. Lane & Placement voice slots (Transpose, Dynamics, Feel).
        for lane in &project.lanes {
            for &slot in VoiceSlotParam::ALL {
                push_addr(ParamRef::Lane {
                    lane: lane.id,
                    slot,
                });
            }
            for pl in &lane.placements {
                for &slot in VoiceSlotParam::ALL {
                    push_addr(ParamRef::Placement {
                        placement: pl.id,
                        slot,
                    });
                }
            }
        }
        for item in project.sheet_items() {
            if let Some(pl) = item.as_play() {
                for &slot in VoiceSlotParam::ALL {
                    push_addr(ParamRef::Placement {
                        placement: pl.id,
                        slot,
                    });
                }
            }
        }

        // 10. Song & Section conductor slots (Tempo, Feel).
        for &slot in ConductorSlotParam::ALL {
            push_addr(ParamRef::Song { slot });
        }
        for sec in &project.sections {
            for &slot in ConductorSlotParam::ALL {
                push_addr(ParamRef::Section {
                    section: sec.id,
                    slot,
                });
            }
        }

        out
    }
}
