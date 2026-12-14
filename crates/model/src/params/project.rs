//! Parameter addresses read against a project: whether an address exists, its
//! specification, its written value, and its name.
use crate::material::{Id, Modulation, Node, Project};
use crate::params::{
    ConductorSlotParam, EntityRef, ParamContext, ParamRef, ParamSpec, VoiceSlotParam,
};
use cadence_sound::control::InstrumentParam;
use cadence_sound::mixer::{OutParam, Rack, RackModTarget, RackRef, RackRole};

impl Project {
    /// The modulation driving `target` (the last one written if multiple exist).
    pub fn driver(&self, target: ParamRef) -> Option<&Modulation> {
        self.modulations.iter().rev().find(|m| m.target == target)
    }

    /// True when `target` is driven by a modulation, a section/instance pinned value,
    /// or a macro binding.
    pub fn is_driven(&self, target: ParamRef) -> bool {
        self.driver(target).is_some()
            || self
                .sections
                .iter()
                .any(|s| s.values.iter().any(|(a, _)| *a == target))
            || self
                .instances
                .iter()
                .any(|i| i.values.iter().any(|(a, _)| *a == target))
            || self
                .macros
                .iter()
                .any(|m| m.bindings.iter().any(|b| b.target == target))
    }

    /// Native value pinned for `address` at `song_step` by the covering section instance
    /// (`Instance.values` wins over `Section.values`).
    pub fn section_value_at(&self, address: ParamRef, song_step: u64) -> Option<f32> {
        let (instance, section) = self.instance_at(song_step)?;
        instance
            .values
            .iter()
            .rev()
            .find(|(addr, _)| *addr == address)
            .or_else(|| {
                section
                    .values
                    .iter()
                    .rev()
                    .find(|(addr, _)| *addr == address)
            })
            .map(|(_, value)| *value)
    }

    /// Read the written constant native value at `address`. Optional slots (`Lane.voice.feel`,
    /// `Section.conductor.{tempo,feel}`) return `None` when unset so inheritance falls through.
    pub fn read_param_native(&self, address: ParamRef) -> Option<f32> {
        if let Some((rack_id, param)) = address.as_voice() {
            return self
                .voice_rack(rack_id)?
                .voice_patch()?
                .read_param_native(param);
        }
        match address {
            ParamRef::Out { rack, param } => {
                let out = self.rack_out(rack)?;
                Some(match param {
                    OutParam::Gain => out.gain(),
                    OutParam::Pan => out.pan(),
                })
            }
            ParamRef::Send { rack, target } => {
                let RackRef::Rack(id) = rack else {
                    return None;
                };
                let src = self.rack(id)?;
                if !src.role().can_send() {
                    return None;
                }
                if !self
                    .rack(target)
                    .is_some_and(|r| r.role() == RackRole::Return)
                {
                    return None;
                }
                Some(src.out().send_amount(target).unwrap_or(0.0))
            }
            ParamRef::Effect { device, param } => self.device(device)?.1.native_value(param),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)?
                .modulator(modulator)?
                .kind
                .read_native(param),
            ParamRef::RackModLink { rack, link } => {
                Some(self.rack_ref(rack)?.mod_link(link)?.amount())
            }
            ParamRef::Macro { index } => self.macro_control(index).map(|m| m.value),
            ParamRef::Node { node, param } => self.node(node)?.body.read_param(param),
            ParamRef::Lane { lane, slot } => {
                let l = self.lane(lane)?;
                match slot {
                    VoiceSlotParam::Transpose => Some(f32::from(l.voice.transpose.unwrap_or(0))),
                    VoiceSlotParam::Dynamics => Some(l.voice.dynamics.unwrap_or(1.0)),
                    VoiceSlotParam::Feel => l.voice.feel,
                }
            }
            ParamRef::Placement { placement, slot } => {
                let (_, pl) = self.any_placement(placement)?;
                match slot {
                    VoiceSlotParam::Transpose => Some(f32::from(pl.voice.transpose.unwrap_or(0))),
                    VoiceSlotParam::Dynamics => Some(pl.voice.dynamics.unwrap_or(1.0)),
                    VoiceSlotParam::Feel => pl.voice.feel,
                }
            }
            ParamRef::Song { slot } => Some(match slot {
                ConductorSlotParam::Tempo => self.bpm.as_f32(),
                ConductorSlotParam::Feel => self.feel.unwrap_or(0.0),
            }),
            ParamRef::Section { section, slot } => self.section(section)?.conductor.get_slot(slot),
            ParamRef::Rack { .. }
            | ParamRef::Zone { .. }
            | ParamRef::Module { .. }
            | ParamRef::Cable { .. } => unreachable!(),
        }
    }

    /// True when `address` refers to an existing entity and supported parameter in this project.
    pub fn param_address_exists(&self, address: ParamRef) -> bool {
        match address {
            ParamRef::Rack { rack, .. } => self.voice_rack(rack).is_some(),
            ParamRef::Zone { rack, zone, .. } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .is_some(),
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .and_then(|z| z.module(module))
                .is_some_and(|m| m.kind.supports_param(param)),
            ParamRef::Cable { rack, zone, cable } => self
                .voice_rack(rack)
                .and_then(|r| r.voice_patch()?.zone(zone))
                .and_then(|z| {
                    let c = z.cable(cable)?;
                    z.module(c.to_module)
                })
                .is_some(),
            ParamRef::Out { rack, .. } => self.rack_ref(rack).is_some(),
            ParamRef::Send { rack, target } => {
                let RackRef::Rack(id) = rack else {
                    return false;
                };
                self.rack(id).is_some_and(|src| src.role().can_send())
                    && self
                        .rack(target)
                        .is_some_and(|dst| dst.role() == RackRole::Return)
            }
            ParamRef::Effect { device, param } => self
                .device(device)
                .is_some_and(|(_, dev)| dev.supports_param(param)),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .is_some_and(|m| m.kind.supports_param(param)),
            ParamRef::RackModLink { rack, link } => {
                self.rack_ref(rack).and_then(|r| r.mod_link(link)).is_some()
            }
            ParamRef::Macro { index } => self.macro_control(index).is_some(),
            ParamRef::Node { node, param } => self
                .node(node)
                .and_then(|n| n.body.read_param(param))
                .is_some(),
            ParamRef::Lane { lane, .. } => self.lane(lane).is_some(),
            ParamRef::Placement { placement, .. } => self.any_placement(placement).is_some(),
            ParamRef::Song { .. } => true,
            ParamRef::Section { section, .. } => self.section(section).is_some(),
        }
    }

    /// Resolve the authoritative descriptor for an existing project parameter.
    pub fn param_spec(&self, address: ParamRef) -> Option<ParamSpec<'_>> {
        self.param_address_exists(address)
            .then(|| self.param_spec_or_fallback(address))
    }

    /// Detached addresses may still supply static display labels and hints.
    pub fn param_spec_or_fallback(&self, address: ParamRef) -> ParamSpec<'_> {
        let default_override = match address {
            ParamRef::Cable { rack, zone, cable } => {
                let context = self
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .and_then(|z| {
                        let c = z.cable(cable)?;
                        Some(ParamContext::Cable(
                            z.module(c.to_module)?.kind.tag(),
                            c.to_port,
                        ))
                    });
                return ParamSpec::from_address(address, context, None);
            }
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => {
                let kind = self
                    .voice_patch(rack)
                    .and_then(|patch| patch.zone(zone))
                    .and_then(|zone| zone.module(module))
                    .map(|m| &m.kind);
                let context = match kind {
                    Some(cadence_sound::rack::ModuleKind::Sampler(smp))
                        if param.is_frame_based()
                            || param == cadence_sound::rack::ModuleParam::LoopMode =>
                    {
                        Some(ParamContext::Sampler(smp))
                    }
                    _ => None,
                };
                let default = kind.and_then(|kind| kind.tag().default_kind().read_native(param));
                return ParamSpec::from_address(address, context, default);
            }
            ParamRef::Effect { device, param } => self
                .device(device)
                .and_then(|(_, d)| d.kind.tag().default_device(0).read_normalized(param))
                .map(|n| param.denormalize(n)),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .and_then(|m| m.kind.kind_tag().default_kind().read_native(param)),
            ParamRef::Section { slot, .. } => Some(match slot {
                ConductorSlotParam::Tempo => self.bpm.as_f32(),
                ConductorSlotParam::Feel => self.feel.unwrap_or(0.0),
            }),
            _ => None,
        };
        ParamSpec::from_address(address, None, default_override)
    }

    /// Human-readable display name for any [`EntityRef`] in this project.
    pub fn entity_name(&self, entity: EntityRef) -> String {
        match entity {
            EntityRef::Song => "Song".into(),
            EntityRef::Section(id) => self
                .section(id)
                .map_or_else(|| format!("Section #{id}"), |s| s.name.clone()),
            EntityRef::Instance(id) => self
                .instance(id)
                .and_then(|inst| self.section(inst.section).map(|s| s.name.clone()))
                .unwrap_or_else(|| format!("Instance #{id}")),
            EntityRef::Node(id) => self
                .node(id)
                .map_or_else(|| format!("Node #{id}"), Node::display_name),
            EntityRef::Lane(id) => self
                .lane(id)
                .map_or_else(|| format!("Lane #{id}"), |l| l.name.clone()),
            EntityRef::Placement(id) => self.any_placement(id).map_or_else(
                || format!("Placement #{id}"),
                |(_, pl)| {
                    let nname = self
                        .node(pl.node)
                        .map_or_else(|| format!("Node #{}", pl.node), Node::display_name);
                    format!("{nname} #{id}")
                },
            ),
            EntityRef::Rack(r) => match r {
                RackRef::Master => "Master".into(),
                RackRef::Rack(id) => self
                    .rack(id)
                    .map_or_else(|| format!("Rack #{id}"), |rack| rack.name.clone()),
            },
            EntityRef::Zone { rack, zone } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .map_or_else(|| format!("z{zone}"), |z| z.name().to_string()),
            EntityRef::Module { rack, zone, module } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| z.module(module))
                .map_or_else(|| format!("m{module}"), |m| m.name.clone()),
            EntityRef::Cable { rack, zone, cable } => self
                .voice_rack(rack)
                .and_then(Rack::voice_patch)
                .and_then(|p| p.zone(zone))
                .and_then(|z| {
                    let c = z.cable(cable)?;
                    let from = z
                        .module(c.from_module)
                        .map_or_else(|| format!("m{}", c.from_module), |m| m.name.clone());
                    let to = z
                        .module(c.to_module)
                        .map_or_else(|| format!("m{}", c.to_module), |m| m.name.clone());
                    Some(format!("{from}→{to}.{}", c.to_port.slug()))
                })
                .unwrap_or_else(|| format!("c{cable}")),
            EntityRef::Effect(id) => self
                .device(id)
                .map_or_else(|| format!("FX #{id}"), |(_, d)| d.name.clone()),
            EntityRef::RackMod { rack, modulator } => self
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone()),
            EntityRef::RackModLink { rack, link } => self
                .rack_ref(rack)
                .and_then(|r| {
                    let l = r.mod_link(link)?;
                    let mname = r
                        .modulator(l.from_mod())
                        .map_or_else(|| format!("Mod #{}", l.from_mod()), |m| m.name.clone());
                    Some(format!(
                        "{mname} → {}",
                        self.format_rack_mod_target(rack, l.target())
                    ))
                })
                .unwrap_or_else(|| format!("Link #{link}")),
            EntityRef::Send { rack, target } => format!(
                "{} → {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::Rack(RackRef::Rack(target)))
            ),
            EntityRef::Duck(id) => self
                .ducks
                .iter()
                .find(|d| d.id() == id)
                .map_or_else(|| format!("Duck #{id}"), |d| d.name().to_owned()),
            EntityRef::Modulation(id) => self
                .modulations
                .iter()
                .find(|m| m.id == id)
                .map_or_else(|| format!("Modulation #{id}"), |m| m.name.clone()),
            EntityRef::Macro(index) => {
                let num = usize::from(index) + 1;
                match self.macro_control(index) {
                    Some(mac) => format!("M{num} {}", mac.name),
                    None => format!("M{num}"),
                }
            }
        }
    }

    /// Human-readable short label for a [`RackModTarget`] on `rack`.
    pub fn format_rack_mod_target(&self, rack: RackRef, target: RackModTarget) -> String {
        match target {
            RackModTarget::Out { param } => format!("Out · {}", param.label()),
            RackModTarget::Send { target: dst } => format!(
                "Send → {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(dst)))
            ),
            RackModTarget::Effect { device, param } => {
                let dev_name = self
                    .rack_ref(rack)
                    .and_then(|r| r.chain.iter().find(|d| d.id == device))
                    .map_or_else(|| format!("FX #{device}"), |d| d.name.clone());
                format!("{dev_name} · {}", param.label())
            }
        }
    }

    /// Human-readable short Voice Rack parameter label using zone/module/cable names.
    pub fn format_voice_param_short(&self, rack: Id, param: InstrumentParam) -> String {
        let patch = self.voice_rack(rack).and_then(Rack::voice_patch);
        let multi_zone = patch.is_some_and(|p| p.zones().len() > 1);
        match param {
            InstrumentParam::Rack { param } => format!("Rack {}", param.label()),
            InstrumentParam::Zone { zone, param } => {
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{zname} {}", param.label())
                } else {
                    format!("Zone {}", param.label())
                }
            }
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => {
                let mname = self.entity_name(EntityRef::Module { rack, zone, module });
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{zname}.{mname} {}", param.label())
                } else {
                    format!("{mname} {}", param.label())
                }
            }
            InstrumentParam::Cable { zone, cable } => {
                if patch
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.cable(cable))
                    .is_some()
                {
                    self.entity_name(EntityRef::Cable { rack, zone, cable })
                } else {
                    format!("Cable c{cable}")
                }
            }
        }
    }

    /// Canonical human-readable label for any [`ParamRef`] (controls, status messages,
    /// ValueInput headers, and Macro bindings).
    pub fn param_label(&self, address: ParamRef) -> String {
        match address {
            ParamRef::Rack { rack, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                    param.label()
                )
            }
            ParamRef::Zone { rack, zone, param } => format!(
                "{}.{} · {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                self.entity_name(EntityRef::Zone { rack, zone }),
                param.label()
            ),
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } => {
                let rname = self.entity_name(EntityRef::Rack(RackRef::Rack(rack)));
                let mname = self.entity_name(EntityRef::Module { rack, zone, module });
                let multi_zone = self
                    .voice_rack(rack)
                    .and_then(Rack::voice_patch)
                    .is_some_and(|p| p.zones().len() > 1);
                if multi_zone {
                    let zname = self.entity_name(EntityRef::Zone { rack, zone });
                    format!("{rname}.{zname}.{mname} · {}", param.label())
                } else {
                    format!("{rname} · {mname} {}", param.label())
                }
            }
            ParamRef::Cable { rack, zone, cable } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Rack(RackRef::Rack(rack))),
                self.entity_name(EntityRef::Cable { rack, zone, cable })
            ),
            ParamRef::Effect { device, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Effect(device)),
                    param.label()
                )
            }
            ParamRef::Out { rack, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Rack(rack)),
                    param.label()
                )
            }
            ParamRef::Send { rack, target } => self.entity_name(EntityRef::Send { rack, target }),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => format!(
                "{} · {} {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackMod { rack, modulator }),
                param.label()
            ),
            ParamRef::RackModLink { rack, link } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackModLink { rack, link })
            ),
            ParamRef::Macro { index } => self.entity_name(EntityRef::Macro(index)),
            ParamRef::Node { node, param } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Node(node)),
                    param.label()
                )
            }
            ParamRef::Lane { lane, slot } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Lane(lane)),
                    slot.label()
                )
            }
            ParamRef::Placement { placement, slot } => format!(
                "{} · {}",
                self.entity_name(EntityRef::Placement(placement)),
                slot.label()
            ),
            ParamRef::Song { slot } => format!("Song · {}", slot.label()),
            ParamRef::Section { section, slot } => {
                format!(
                    "{} · {}",
                    self.entity_name(EntityRef::Section(section)),
                    slot.label()
                )
            }
        }
    }

    /// Context-qualified target label for modulation/links rows and consumer chips (includes
    /// owning Rack prefix for inserts and owning Lane prefix for placements).
    pub fn param_target_label(&self, target: ParamRef) -> String {
        if let Some((rack, vp)) = target.as_voice() {
            let rname = self.entity_name(EntityRef::Rack(RackRef::Rack(rack)));
            return format!("{rname} · {}", self.format_voice_param_short(rack, vp));
        }
        match target {
            ParamRef::Macro { index } => {
                let mname = self.macro_control(index).map_or_else(
                    || crate::macros::MacroControl::default_name(index),
                    |m| m.name.clone(),
                );
                format!("M{} {mname}", usize::from(index) + 1)
            }
            ParamRef::Effect { device, param } => {
                let dev_lbl = self.device(device).map_or_else(
                    || format!("FX #{device}"),
                    |(owner, d)| {
                        format!("{} · {}", self.entity_name(EntityRef::Rack(owner)), d.name)
                    },
                );
                format!("{dev_lbl} · {}", param.label())
            }
            ParamRef::Send { rack, target } => format!(
                "{} · Send → {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::Rack(RackRef::Rack(target)))
            ),
            ParamRef::RackMod {
                rack,
                modulator,
                param,
            } => format!(
                "{} · {} · {}",
                self.entity_name(EntityRef::Rack(rack)),
                self.entity_name(EntityRef::RackMod { rack, modulator }),
                param.label()
            ),
            ParamRef::Placement { placement, slot } => {
                let label = self.any_placement(placement).map_or_else(
                    || format!("Placement #{placement}"),
                    |(lane_id, pl)| {
                        format!(
                            "{} · {} #{placement}",
                            self.entity_name(EntityRef::Lane(lane_id)),
                            self.entity_name(EntityRef::Node(pl.node))
                        )
                    },
                );
                format!("{label} · {}", slot.label())
            }
            other => self.param_label(other),
        }
    }

    /// Normalize a native-unit `value` for `address` into `0.0..=1.0`.
    pub fn normalize_param_native(&self, address: ParamRef, native: f32) -> Option<f32> {
        self.normalize_param_native_with_frames(address, native, 0)
    }

    /// Normalize a native-unit value into `0.0..=1.0` for `address`, supplying `total_frames`
    /// for frame-based `Sampler` parameters.
    pub fn normalize_param_native_with_frames(
        &self,
        address: ParamRef,
        native: f32,
        total_frames: usize,
    ) -> Option<f32> {
        self.param_spec(address)?.normalize(native, total_frames)
    }

    /// Denormalize a normalized `0.0..=1.0` value into native units for `address`.
    pub fn denormalize_param(&self, address: ParamRef, norm: f32) -> Option<f32> {
        self.denormalize_param_with_frames(address, norm, 0)
    }

    /// Denormalize a normalized `0.0..=1.0` value into native units for `address`, supplying
    /// `total_frames` for frame-based `Sampler` parameters.
    pub fn denormalize_param_with_frames(
        &self,
        address: ParamRef,
        norm: f32,
        total_frames: usize,
    ) -> Option<f32> {
        self.param_spec(address)?.denormalize(norm, total_frames)
    }

    /// The last binding in macro application order determines this address.
    pub fn controlling_macro(
        &self,
        address: ParamRef,
    ) -> Option<(&crate::macros::MacroControl, &crate::macros::MacroBinding)> {
        if matches!(address, ParamRef::Macro { .. }) {
            return None;
        }
        self.macros
            .iter()
            .filter_map(|control| {
                let binding = control
                    .bindings
                    .iter()
                    .find(|binding| binding.target == address)?;
                Some((control, binding))
            })
            .max_by_key(|(control, _)| control.index)
    }
}
