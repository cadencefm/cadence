//! Addressing a control inside one rack: which parameter of which zone, module or cable a path names.

/// The most per-note controls one note may carry. Control stages in the material graph are
/// checked against it, a compiled score event holds at most this many locks, and the engine
/// sizes its per-voice lock storage by it.
pub const MAX_NOTE_CONTROLS: usize = 16;
use crate::instrument::types::{RackModule, RackPatch, RackZone};
use crate::instrument::{
    ModuleKindTag, ModuleParam, RackParam, SampleMarker, UpdatePolicy, ZoneParam,
};
use cadence_id::{CableId, ModuleId, ZoneId};
use cadence_notation::choice::normalize_choice_token;
use std::fmt;

/// A parameter on a rack: one of the rack's own, a zone's, a module's, or the
/// amount of a cable. Each has a value and a specification, which the rack
/// answers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InstrumentParam {
    Rack {
        param: RackParam,
    },
    Zone {
        zone: ZoneId,
        param: ZoneParam,
    },
    Module {
        zone: ZoneId,
        module: ModuleId,
        param: ModuleParam,
    },
    Cable {
        zone: ZoneId,
        cable: CableId,
    },
}

impl InstrumentParam {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Rack { param } => param.label(),
            Self::Zone { param, .. } => param.label(),
            Self::Module { param, .. } => param.label(),
            Self::Cable { .. } => "Cable Amt",
        }
    }

    /// When a changed value reaches a voice that is already sounding.
    pub fn policy(self) -> UpdatePolicy {
        match self {
            Self::Rack { param } => param.policy(),
            Self::Zone { param, .. } => param.policy(),
            Self::Module { param, .. } => param.policy(),
            Self::Cable { .. } => UpdatePolicy::Continuous,
        }
    }
}

/// One marker of one sampler on a rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MarkerRef {
    pub zone: ZoneId,
    pub module: ModuleId,
    pub marker: SampleMarker,
}

/// Something on a rack that a panel pin, a macro, a modulation or a note's
/// control can drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Param(InstrumentParam),
    Marker(MarkerRef),
}

impl Control {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Param(param) => param.short_label(),
            Self::Marker(at) => at.marker.label(),
        }
    }

    /// When a changed value reaches a voice that is already sounding.
    pub fn policy(self) -> UpdatePolicy {
        match self {
            Self::Param(param) => param.policy(),
            Self::Marker(at) => at.marker.policy(),
        }
    }
}

impl From<InstrumentParam> for Control {
    fn from(param: InstrumentParam) -> Self {
        Self::Param(param)
    }
}

impl From<MarkerRef> for Control {
    fn from(marker: MarkerRef) -> Self {
        Self::Marker(marker)
    }
}

/// Why nothing may drive a control while a voice sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undrivable {
    /// Nothing on the rack has this address.
    Absent,
    /// A new value takes effect only when the voice is rebuilt.
    Structural,
}

impl fmt::Display for Undrivable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("nothing on the rack has this address"),
            Self::Structural => {
                f.write_str("a new value takes effect only when the voice is rebuilt")
            }
        }
    }
}

impl std::error::Error for Undrivable {}

/// Why a name did not resolve to one control on a rack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlResolveError {
    NotFound,
    Ambiguous(Vec<String>),
}

impl fmt::Display for ControlResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "control target not found on rack"),
            Self::Ambiguous(matches) => {
                write!(
                    f,
                    "ambiguous control target; matches: {}",
                    matches.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for ControlResolveError {}

/// Finds the control a name stands for on one rack.
///
/// A name is tried in this order:
/// 1. the label of a panel pin;
/// 2. a parameter of the rack, or a cable by number (`c3`, `cable3`);
/// 3. a module's parameter or marker, or a zone's parameter, when exactly one
///    module or zone has it;
/// 4. a qualified path: `module.param`, `zone.param`, `zN.param`,
///    `rack.param`, `bus.param`, `zN.cN`, `zN.cable.N`, `zN.module.param`.
///
/// `.` and `:` both separate the parts of a path.
pub struct RackPathResolver<'a> {
    rack: &'a RackPatch,
    require_automatable: bool,
}

impl<'a> RackPathResolver<'a> {
    /// Resolves to any control on `rack`.
    pub fn any(rack: &'a RackPatch) -> Self {
        Self {
            rack,
            require_automatable: false,
        }
    }

    /// Resolves only to controls that can take a new value while a voice sounds.
    pub fn automatable(rack: &'a RackPatch) -> Self {
        Self {
            rack,
            require_automatable: true,
        }
    }

    #[inline]
    fn allows(&self, control: Control) -> bool {
        !self.require_automatable || control.policy().is_automatable()
    }

    /// The control of `module` that `tok` names, with its canonical name: one
    /// of the module's parameters, or on a sampler one of its markers.
    fn module_control(
        zone: &RackZone,
        module: &RackModule,
        tok: &str,
    ) -> Option<(Control, &'static str)> {
        let kind = module.kind.tag();
        if let Some(param) = ModuleParam::parse_for_kind(tok, kind) {
            let target = Control::Param(InstrumentParam::Module {
                zone: zone.id(),
                module: module.id,
                param,
            });
            return Some((target, param.slug()));
        }
        if kind != ModuleKindTag::Sampler {
            return None;
        }
        let marker = SampleMarker::parse(tok)?;
        let target = MarkerRef {
            zone: zone.id(),
            module: module.id,
            marker,
        };
        Some((target.into(), marker.slug()))
    }

    fn finish(matches: Vec<(Control, String)>) -> Result<Control, ControlResolveError> {
        match matches.len() {
            0 => Err(ControlResolveError::NotFound),
            1 => Ok(matches[0].0),
            _ => Err(ControlResolveError::Ambiguous(
                matches.into_iter().map(|(_, label)| label).collect(),
            )),
        }
    }

    fn matching_zones_exact(&self, tok: &str) -> Vec<&'a RackZone> {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        if let Some(explicit_id) = self.rack.explicit_zone_id(trimmed) {
            return self.rack.zone(explicit_id).into_iter().collect();
        }
        let norm = normalize_choice_token(trimmed);
        self.rack
            .zones()
            .iter()
            .filter(|z| {
                z.name().eq_ignore_ascii_case(trimmed) || normalize_choice_token(z.name()) == norm
            })
            .collect()
    }

    fn matching_zones_substring(&self, tok: &str) -> Vec<&'a RackZone> {
        let lower = tok.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Vec::new();
        }
        self.rack
            .zones()
            .iter()
            .filter(|z| z.name().to_ascii_lowercase().contains(&lower))
            .collect()
    }

    fn matching_modules_in_zone(&self, zone: &'a RackZone, tok: &str) -> Vec<&'a RackModule> {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let norm = normalize_choice_token(trimmed);
        let exact: Vec<&'a RackModule> = zone
            .modules()
            .iter()
            .filter(|m| {
                m.name.eq_ignore_ascii_case(trimmed) || normalize_choice_token(&m.name) == norm
            })
            .collect();
        if !exact.is_empty() {
            return exact;
        }
        zone.resolve_module_id(trimmed)
            .and_then(|id| zone.module(id))
            .into_iter()
            .collect()
    }

    fn module_label(&self, zone: &RackZone, module: &RackModule, control: &str) -> String {
        if self.rack.zones().len() == 1 {
            format!("{}.{control}", module.name)
        } else {
            format!("z{}.{}.{control}", zone.id(), module.name)
        }
    }

    fn cable_label(&self, zone: &RackZone, cable_id: CableId) -> String {
        if self.rack.zones().len() == 1 {
            format!("c{cable_id}")
        } else {
            format!("z{}.c{cable_id}", zone.id())
        }
    }

    fn resolve_single(&self, tok: &str) -> Result<Control, ControlResolveError> {
        let norm_key = normalize_choice_token(tok);

        // Tier 1: curated `panel_pins` label (case/separator-insensitive).
        if let Some(pin) = self.rack.panel_pins().iter().find(|pin| {
            (pin.display_label().eq_ignore_ascii_case(tok)
                || normalize_choice_token(pin.display_label()) == norm_key)
                && self.rack.contains(pin.target)
                && self.allows(pin.target)
        }) {
            return Ok(pin.target);
        }

        // Tier 2a: Rack-level parameter name.
        if let Some(param) = RackParam::parse(tok) {
            let target = Control::Param(InstrumentParam::Rack { param });
            if self.allows(target) {
                return Ok(target);
            }
        }

        // Tier 2b: Prefixed cable ID (`cN` / `cableN`).
        let mut cable_matches = Vec::new();
        for zone in self.rack.zones() {
            if let Some(cable_id) = parse_prefixed_cable_token(tok, zone) {
                let target = Control::Param(InstrumentParam::Cable {
                    zone: zone.id(),
                    cable: cable_id,
                });
                if self.allows(target) {
                    cable_matches.push((target, self.cable_label(zone, cable_id)));
                }
            }
        }
        if !cable_matches.is_empty() {
            return Self::finish(cable_matches);
        }

        // Tier 3a: Unique matching `ModuleParam` across all zones/modules.
        let mut mod_matches = Vec::new();
        for zone in self.rack.zones() {
            for module in zone.modules() {
                if let Some((target, name)) = Self::module_control(zone, module, tok) {
                    if self.allows(target) {
                        mod_matches.push((target, self.module_label(zone, module, name)));
                    }
                }
            }
        }
        if !mod_matches.is_empty() {
            return Self::finish(mod_matches);
        }

        // Tier 3b: Matching `ZoneParam` across zones (unambiguous on single-zone racks).
        if let Some(param) = ZoneParam::parse(tok) {
            let mut zone_matches = Vec::new();
            for zone in self.rack.zones() {
                let target = Control::Param(InstrumentParam::Zone {
                    zone: zone.id(),
                    param,
                });
                if self.allows(target) {
                    let label = if self.rack.zones().len() == 1 {
                        param.slug().to_string()
                    } else {
                        format!("z{}.{}", zone.id(), param.slug())
                    };
                    zone_matches.push((target, label));
                }
            }
            if !zone_matches.is_empty() {
                return Self::finish(zone_matches);
            }
        }

        Err(ControlResolveError::NotFound)
    }

    fn resolve_pair(
        &self,
        owner_tok: &str,
        param_tok: &str,
    ) -> Result<Control, ControlResolveError> {
        let mut matches: Vec<(Control, String)> = Vec::new();

        // Explicit 2-part cable (`cable.<id>` / `c.<id>`).
        if owner_tok.eq_ignore_ascii_case("cable") || owner_tok.eq_ignore_ascii_case("c") {
            for zone in self.rack.zones() {
                if let Some(cable_id) = parse_cable_token(param_tok, zone) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push((target, self.cable_label(zone, cable_id)));
                    }
                }
            }
        }

        // `<module>.<param>` across all zones.
        for zone in self.rack.zones() {
            for module in self.matching_modules_in_zone(zone, owner_tok) {
                if let Some((target, name)) = Self::module_control(zone, module, param_tok) {
                    if self.allows(target) {
                        matches.push((target, self.module_label(zone, module, name)));
                    }
                }
            }
        }

        // `<zone>.c<id>` and `<zone>.<zone_param>` on exact zone matches.
        let exact_zones = self.matching_zones_exact(owner_tok);
        let zone_param = ZoneParam::parse(param_tok);
        for zone in &exact_zones {
            if let Some(cable_id) = parse_prefixed_cable_token(param_tok, zone) {
                let target = Control::Param(InstrumentParam::Cable {
                    zone: zone.id(),
                    cable: cable_id,
                });
                if self.allows(target) {
                    matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                }
            }
            if let Some(param) = zone_param {
                let target = Control::Param(InstrumentParam::Zone {
                    zone: zone.id(),
                    param,
                });
                if self.allows(target) {
                    matches.push((target, format!("z{}.{}", zone.id(), param.slug())));
                }
            }
        }

        // `rack.<param>` / `bus.<param>` fallback when no module/zone matched.
        if matches.is_empty()
            && (owner_tok.eq_ignore_ascii_case("rack") || owner_tok.eq_ignore_ascii_case("bus"))
        {
            if let Some(param) = RackParam::parse(param_tok) {
                let target = Control::Param(InstrumentParam::Rack { param });
                if self.allows(target) {
                    return Ok(target);
                }
            }
        }

        // Substring zone fallback when no module, exact zone, or rack/bus matched;
        // collect all matches so ambiguous substrings report `Ambiguous`.
        if matches.is_empty() {
            for zone in self.matching_zones_substring(owner_tok) {
                if let Some(cable_id) = parse_prefixed_cable_token(param_tok, zone) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                    }
                }
                if let Some(param) = zone_param {
                    let target = Control::Param(InstrumentParam::Zone {
                        zone: zone.id(),
                        param,
                    });
                    if self.allows(target) {
                        matches.push((target, format!("z{}.{}", zone.id(), param.slug())));
                    }
                }
            }
        }

        Self::finish(matches)
    }

    fn resolve_triple(
        &self,
        zone_tok: &str,
        mod_tok: &str,
        param_tok: &str,
    ) -> Result<Control, ControlResolveError> {
        let mut zones = self.matching_zones_exact(zone_tok);
        if zones.is_empty() {
            zones = self.matching_zones_substring(zone_tok);
        }
        if zones.is_empty() {
            return Err(ControlResolveError::NotFound);
        }

        let mut matches: Vec<(Control, String)> = Vec::new();
        for zone in zones {
            if mod_tok.eq_ignore_ascii_case("cable") || mod_tok.eq_ignore_ascii_case("c") {
                if let Some(cable_id) = parse_cable_token(param_tok, zone) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                    }
                }
                continue;
            }
            for module in self.matching_modules_in_zone(zone, mod_tok) {
                if let Some((target, name)) = Self::module_control(zone, module, param_tok) {
                    if self.allows(target) {
                        matches.push((target, format!("z{}.{}.{name}", zone.id(), module.name)));
                    }
                }
            }
        }

        Self::finish(matches)
    }

    /// The one control `name` stands for on this rack.
    pub fn resolve(&self, name: &str) -> Result<Control, ControlResolveError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ControlResolveError::NotFound);
        }
        let parts: Vec<&str> = trimmed
            .split(['.', ':'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        match parts.as_slice() {
            [single] => self.resolve_single(single),
            [owner, param] => self.resolve_pair(owner, param),
            [zone, module, param] => self.resolve_triple(zone, module, param),
            _ => Err(ControlResolveError::NotFound),
        }
    }
}

fn parse_cable_token(tok: &str, zone: &crate::instrument::RackZone) -> Option<CableId> {
    let stripped = tok
        .trim()
        .strip_prefix("cable")
        .or_else(|| tok.trim().strip_prefix("CABLE"))
        .or_else(|| tok.trim().strip_prefix('c'))
        .or_else(|| tok.trim().strip_prefix('C'))
        .unwrap_or(tok.trim());
    let id = CableId::new(stripped.parse().ok()?)?;
    zone.cable(id).map(|c| c.id)
}

fn parse_prefixed_cable_token(tok: &str, zone: &crate::instrument::RackZone) -> Option<CableId> {
    let t = tok.trim();
    let lower = t.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("cable")
        .or_else(|| lower.strip_prefix('c'))?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = CableId::new(rest.parse().ok()?)?;
    zone.cable(id).map(|c| c.id)
}

/// The value `frac` of the way from normalized control `a` to `b`. A non-finite input reads
/// as zero and the result stays within `0.0..=1.0`.
#[inline]
pub fn ramp_normalized(a: f32, b: f32, frac: f32) -> f32 {
    let a = cadence_dsp::math::sanitize_unit(a);
    (a + (cadence_dsp::math::sanitize_unit(b) - a) * frac).clamp(0.0, 1.0)
}
