//! What an address and what it belongs to are called on screen: badges, labels and names.

/// Closed universal identifier for every addressable domain entity in a Cadence [`crate::material::Project`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntityRef {
    Song,
    Section(u64),
    Instance(u64),
    Node(u64),
    Lane(u64),
    Placement(u64),
    Rack(RackRef),
    Zone { rack: u64, zone: u16 },
    Module { rack: u64, zone: u16, module: u16 },
    Cable { rack: u64, zone: u16, cable: u16 },
    Effect(u64),
    RackMod { rack: RackRef, modulator: u16 },
    RackModLink { rack: RackRef, link: u16 },
    Send { rack: RackRef, target: u64 },
    Duck(u64),
    Modulation(u64),
    Macro(u8),
}

impl EntityRef {
    /// Short uppercase category badge for this entity.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Song => "SONG",
            Self::Section(_) => "SEC",
            Self::Instance(_) => "INST",
            Self::Node(_) => "NODE",
            Self::Lane(_) => "LANE",
            Self::Placement(_) => "PL",
            Self::Rack(_) => "RACK",
            Self::Zone { .. } => "ZONE",
            Self::Module { .. } | Self::RackMod { .. } => "MOD",
            Self::Cable { .. } => "CABLE",
            Self::Effect(_) => "FX",
            Self::RackModLink { .. } => "LINK",
            Self::Send { .. } => "SEND",
            Self::Duck(_) => "DUCK",
            Self::Modulation(_) => "LNK",
            Self::Macro(_) => "MACRO",
        }
    }
}

/// Semantic target category for any [`ParamRef`] (parameter badges, macro target accents,
/// and bind-target prompts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamTargetKind {
    Rack,
    Zone,
    Module,
    Cable,
    Effect,
    Out,
    Send,
    Macro,
    Node,
    Lane,
    Placement,
    Song,
    Section,
}

impl ParamTargetKind {
    /// All parameter target kinds in canonical display order.
    pub const ALL: [Self; 13] = [
        Self::Rack,
        Self::Zone,
        Self::Module,
        Self::Cable,
        Self::Effect,
        Self::Out,
        Self::Send,
        Self::Macro,
        Self::Node,
        Self::Lane,
        Self::Placement,
        Self::Song,
        Self::Section,
    ];

    /// Short uppercase badge label rendered in Macro strips and parameter prompts.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Rack => "RACK",
            Self::Zone => "ZONE",
            Self::Module => "MOD",
            Self::Cable => "CABLE",
            Self::Effect => "FX",
            Self::Out => "OUT",
            Self::Send => "SEND",
            Self::Macro => "MACRO",
            Self::Node => "NODE",
            Self::Lane => "LANE",
            Self::Placement => "PL",
            Self::Song => "SONG",
            Self::Section => "SEC",
        }
    }
}

/// A compiled automation target's normalized value, written the way its parameter is read.
pub fn format_compiled_target_normalized(
    target: CompiledMixerTarget,
    value: f32,
    grooves: &FilterGrooveCatalog,
) -> String {
    match target {
        CompiledMixerTarget::Param(target) => {
            ParamSpec::from_address(ParamRef::from(target), None, None)
                .format_normalized(value, 0, grooves)
        }
        CompiledMixerTarget::OutGainScale { .. } => {
            let sanitized = cadence_dsp::math::sanitize_unit(value);
            format!("{:.0}%", sanitized * 100.0)
        }
    }
}

impl ParamRef {
    /// Short human-readable parameter name without parent entity prefix.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Rack { param, .. } => param.label(),
            Self::Zone { param, .. } => param.label(),
            Self::Module { param, .. } => param.label(),
            Self::Cable { .. } => "Cable Amount",
            Self::Out { param, .. } => param.label(),
            Self::Send { .. } => "Send",
            Self::Effect { param, .. } => param.label(),
            Self::RackMod { param, .. } => param.label(),
            Self::RackModLink { .. } => "Mod Depth",
            Self::Macro { .. } => "Macro",
            Self::Node { param, .. } => param.label(),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => slot.label(),
            Self::Song { slot } | Self::Section { slot, .. } => slot.label(),
        }
    }
}

impl ParamRef {
    /// Owning [`EntityRef`] targeted by this parameter address.
    #[inline]
    pub const fn entity(self) -> EntityRef {
        match self {
            Self::Rack { rack, .. } => EntityRef::Rack(RackRef::Rack(rack)),
            Self::Zone { rack, zone, .. } => EntityRef::Zone { rack, zone },
            Self::Module {
                rack, zone, module, ..
            } => EntityRef::Module { rack, zone, module },
            Self::Cable { rack, zone, cable } => EntityRef::Cable { rack, zone, cable },
            Self::Out { rack, .. } => EntityRef::Rack(rack),
            Self::Send { rack, target } => EntityRef::Send { rack, target },
            Self::Effect { device, .. } => EntityRef::Effect(device),
            Self::RackMod {
                rack, modulator, ..
            } => EntityRef::RackMod { rack, modulator },
            Self::RackModLink { rack, link } => EntityRef::RackModLink { rack, link },
            Self::Macro { index } => EntityRef::Macro(index),
            Self::Node { node, .. } => EntityRef::Node(node),
            Self::Lane { lane, .. } => EntityRef::Lane(lane),
            Self::Placement { placement, .. } => EntityRef::Placement(placement),
            Self::Song { .. } => EntityRef::Song,
            Self::Section { section, .. } => EntityRef::Section(section),
        }
    }
}

impl ParamRef {
    /// Semantic parameter target category for this address.
    #[inline]
    pub const fn target_kind(self) -> ParamTargetKind {
        match self {
            Self::Rack { .. } => ParamTargetKind::Rack,
            Self::Zone { .. } => ParamTargetKind::Zone,
            Self::Module { .. } | Self::RackMod { .. } => ParamTargetKind::Module,
            Self::Cable { .. } | Self::RackModLink { .. } => ParamTargetKind::Cable,
            Self::Effect { .. } => ParamTargetKind::Effect,
            Self::Out { .. } => ParamTargetKind::Out,
            Self::Send { .. } => ParamTargetKind::Send,
            Self::Macro { .. } => ParamTargetKind::Macro,
            Self::Node { .. } => ParamTargetKind::Node,
            Self::Lane { .. } => ParamTargetKind::Lane,
            Self::Placement { .. } => ParamTargetKind::Placement,
            Self::Song { .. } => ParamTargetKind::Song,
            Self::Section { .. } => ParamTargetKind::Section,
        }
    }
}

impl ParamRef {
    /// Short uppercase category badge for this parameter address.
    #[inline]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Out { .. } => "OUT",
            _ => self.entity().badge(),
        }
    }
}

impl Project {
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
}

impl Project {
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
}

impl Project {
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
}

impl Project {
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
}

impl Project {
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
}
