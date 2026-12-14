//! Addressing a control inside one rack: which parameter of which zone, module or cable a path names.
use cadence_dsp::math::sanitize_clamp_f32;

/// The most per-note controls one note may carry. Control stages in the material graph are
/// checked against it, a compiled score event holds at most this many locks, and the engine
/// sizes its per-voice lock storage by it.
pub const MAX_NOTE_CONTROLS: usize = 16;
use crate::rack::types::{RackModule, RackPatch, RackZone};
use crate::rack::{ModuleParam, RackParam, ZoneParam};
use cadence_notation::choice::normalize_choice_token;
use std::fmt;

/// Authored parameter target for instruments (controls, modulations, macros, and panel pins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InstrumentParam {
    Rack {
        param: RackParam,
    },
    Zone {
        zone: u16,
        param: ZoneParam,
    },
    Module {
        zone: u16,
        module: u16,
        param: ModuleParam,
    },
    Cable {
        zone: u16,
        cable: u16,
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

    pub fn is_automatable(self) -> bool {
        match self {
            Self::Rack { param } => param.is_automatable(),
            Self::Zone { param, .. } => param.is_automatable(),
            Self::Module { param, .. } => param.is_automatable(),
            Self::Cable { .. } => true,
        }
    }

    pub fn is_frame_based(self) -> bool {
        matches!(self, Self::Module { param, .. } if param.is_frame_based())
    }

    /// Format a normalized `0.0..=1.0` value for this parameter in the context of `rack`
    /// so cable targets use their destination port's physical unit and range.
    pub fn format_normalized(self, rack: &RackPatch, norm: f32, total_frames: usize) -> String {
        rack.format_param_normalized(self, norm, total_frames)
    }

    /// Unified parameter resolver for a [`RackPatch`].
    ///
    /// Delegates to [`RackPathResolver`] so shorthand, qualified paths, cables, panel pins,
    /// zone parameters, and rack parameters share one canonical resolution order and syntax
    /// (`'.'` or `':'` separators) across commands and `TransformOp::Control`.
    pub fn parse_for_rack(name: &str, rack: &RackPatch, require_automatable: bool) -> Option<Self> {
        RackPathResolver::new(rack, require_automatable)
            .resolve(name)
            .ok()
    }

    /// Resolve a `TransformOp::Control { target }` name deterministically against `rack`
    /// using [`RackPathResolver`] with automatable-only filtering and explicit ambiguity reporting.
    pub fn resolve_control_for_rack(
        name: &str,
        rack: &RackPatch,
    ) -> std::result::Result<Self, ControlResolveError> {
        resolve_control_for_rack(name, rack)
    }
}

/// Resolution failure for a `TransformOp::Control { target }` control name on a [`RackPatch`].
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

/// Single authoritative path/control resolver over a [`RackPatch`].
///
/// Unifies [`InstrumentParam::parse_for_rack`] and [`resolve_control_for_rack`] across both
/// `'.'` and `':'` path separators, delegating zone ID and module lookup to
/// `RackPatch::explicit_zone_id` and [`RackZone::resolve_module_id`].
pub struct RackPathResolver<'a> {
    rack: &'a RackPatch,
    require_automatable: bool,
}

impl<'a> RackPathResolver<'a> {
    pub fn new(rack: &'a RackPatch, require_automatable: bool) -> Self {
        Self {
            rack,
            require_automatable,
        }
    }

    #[inline]
    fn allows(&self, param: InstrumentParam) -> bool {
        !self.require_automatable || param.is_automatable()
    }

    fn finish(
        matches: Vec<(InstrumentParam, String)>,
    ) -> std::result::Result<InstrumentParam, ControlResolveError> {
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

    fn module_label(&self, zone: &RackZone, module: &RackModule, param: ModuleParam) -> String {
        if self.rack.zones().len() == 1 {
            format!("{}.{}", module.name, param.name())
        } else {
            format!("z{}.{}.{}", zone.id(), module.name, param.name())
        }
    }

    fn cable_label(&self, zone: &RackZone, cable_id: u16) -> String {
        if self.rack.zones().len() == 1 {
            format!("c{cable_id}")
        } else {
            format!("z{}.c{cable_id}", zone.id())
        }
    }

    fn resolve_single(
        &self,
        tok: &str,
    ) -> std::result::Result<InstrumentParam, ControlResolveError> {
        let norm_key = normalize_choice_token(tok);

        // Tier 1: curated `panel_pins` label (case/separator-insensitive).
        if let Some(pin) = self.rack.panel_pins().iter().find(|pin| {
            (pin.display_label().eq_ignore_ascii_case(tok)
                || normalize_choice_token(pin.display_label()) == norm_key)
                && self.rack.contains_param(pin.target)
                && self.allows(pin.target)
        }) {
            return Ok(pin.target);
        }

        // Tier 2a: Rack-level parameter name.
        if let Some(param) = RackParam::parse(tok) {
            let target = InstrumentParam::Rack { param };
            if self.allows(target) {
                return Ok(target);
            }
        }

        // Tier 2b: Prefixed cable ID (`cN` / `cableN`).
        let mut cable_matches = Vec::new();
        for zone in self.rack.zones() {
            if let Some(cable_id) = parse_prefixed_cable_token(tok, zone) {
                let target = InstrumentParam::Cable {
                    zone: zone.id(),
                    cable: cable_id,
                };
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
                if let Some(param) = ModuleParam::parse_for_kind(tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id(),
                        module: module.id,
                        param,
                    };
                    if self.allows(target) {
                        mod_matches.push((target, self.module_label(zone, module, param)));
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
                let target = InstrumentParam::Zone {
                    zone: zone.id(),
                    param,
                };
                if self.allows(target) {
                    let label = if self.rack.zones().len() == 1 {
                        param.name().to_string()
                    } else {
                        format!("z{}.{}", zone.id(), param.name())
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
    ) -> std::result::Result<InstrumentParam, ControlResolveError> {
        let mut matches: Vec<(InstrumentParam, String)> = Vec::new();

        // Explicit 2-part cable (`cable.<id>` / `c.<id>`).
        if owner_tok.eq_ignore_ascii_case("cable") || owner_tok.eq_ignore_ascii_case("c") {
            for zone in self.rack.zones() {
                if let Some(cable_id) = parse_cable_token(param_tok, zone) {
                    let target = InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, self.cable_label(zone, cable_id)));
                    }
                }
            }
        }

        // `<module>.<param>` across all zones.
        for zone in self.rack.zones() {
            for module in self.matching_modules_in_zone(zone, owner_tok) {
                if let Some(param) = ModuleParam::parse_for_kind(param_tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id(),
                        module: module.id,
                        param,
                    };
                    if self.allows(target) {
                        matches.push((target, self.module_label(zone, module, param)));
                    }
                }
            }
        }

        // `<zone>.c<id>` and `<zone>.<zone_param>` on exact zone matches.
        let exact_zones = self.matching_zones_exact(owner_tok);
        let zone_param = ZoneParam::parse(param_tok);
        for zone in &exact_zones {
            if let Some(cable_id) = parse_prefixed_cable_token(param_tok, zone) {
                let target = InstrumentParam::Cable {
                    zone: zone.id(),
                    cable: cable_id,
                };
                if self.allows(target) {
                    matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                }
            }
            if let Some(param) = zone_param {
                let target = InstrumentParam::Zone {
                    zone: zone.id(),
                    param,
                };
                if self.allows(target) {
                    matches.push((target, format!("z{}.{}", zone.id(), param.name())));
                }
            }
        }

        // `rack.<param>` / `bus.<param>` fallback when no module/zone matched.
        if matches.is_empty()
            && (owner_tok.eq_ignore_ascii_case("rack") || owner_tok.eq_ignore_ascii_case("bus"))
        {
            if let Some(param) = RackParam::parse(param_tok) {
                let target = InstrumentParam::Rack { param };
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
                    let target = InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                    }
                }
                if let Some(param) = zone_param {
                    let target = InstrumentParam::Zone {
                        zone: zone.id(),
                        param,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.{}", zone.id(), param.name())));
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
    ) -> std::result::Result<InstrumentParam, ControlResolveError> {
        let mut zones = self.matching_zones_exact(zone_tok);
        if zones.is_empty() {
            zones = self.matching_zones_substring(zone_tok);
        }
        if zones.is_empty() {
            return Err(ControlResolveError::NotFound);
        }

        let mut matches: Vec<(InstrumentParam, String)> = Vec::new();
        for zone in zones {
            if mod_tok.eq_ignore_ascii_case("cable") || mod_tok.eq_ignore_ascii_case("c") {
                if let Some(cable_id) = parse_cable_token(param_tok, zone) {
                    let target = InstrumentParam::Cable {
                        zone: zone.id(),
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id())));
                    }
                }
                continue;
            }
            for module in self.matching_modules_in_zone(zone, mod_tok) {
                if let Some(param) = ModuleParam::parse_for_kind(param_tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id(),
                        module: module.id,
                        param,
                    };
                    if self.allows(target) {
                        matches.push((
                            target,
                            format!("z{}.{}.{}", zone.id(), module.name, param.name()),
                        ));
                    }
                }
            }
        }

        Self::finish(matches)
    }

    /// Resolve a parameter path or control shorthand against this rack.
    pub fn resolve(&self, name: &str) -> std::result::Result<InstrumentParam, ControlResolveError> {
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

/// Deterministically resolve a `TransformOp::Control` target name against `rack` in strict
/// 4-tier precedence order:
/// 1. Matching `rack.panel_pins` label (case-insensitive, automatable only)
/// 2. `RackParam::parse(name)` or prefixed cable ID (`cN`/`cableN`)
/// 3. Unique matching automatable `ModuleParam` or `ZoneParam` across `rack.zones` (`Ambiguous` if >1)
/// 4. Qualified `"ModuleName.param"`, `"ZoneName.param"` / `"zN.param"`, `"rack.param"` /
///    `"bus.param"`, `"zN.cN"` / `"zN.cable.N"`, or `"zN.ModuleName.param"` (supports `'.'` and `':'`).
pub fn resolve_control_for_rack(
    name: &str,
    rack: &RackPatch,
) -> std::result::Result<InstrumentParam, ControlResolveError> {
    RackPathResolver::new(rack, true).resolve(name)
}

fn parse_cable_token(tok: &str, zone: &crate::rack::RackZone) -> Option<u16> {
    let stripped = tok
        .trim()
        .strip_prefix("cable")
        .or_else(|| tok.trim().strip_prefix("CABLE"))
        .or_else(|| tok.trim().strip_prefix('c'))
        .or_else(|| tok.trim().strip_prefix('C'))
        .unwrap_or(tok.trim());
    let id = stripped.parse::<u16>().ok()?;
    zone.cable(id).map(|c| c.id)
}

fn parse_prefixed_cable_token(tok: &str, zone: &crate::rack::RackZone) -> Option<u16> {
    let t = tok.trim();
    let lower = t.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("cable")
        .or_else(|| lower.strip_prefix('c'))?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = rest.parse::<u16>().ok()?;
    zone.cable(id).map(|c| c.id)
}

/// Apply a resolved normalized Rack modulation onto a working [`RackPatch`].
pub fn apply_rack_modulation(
    rack: &mut RackPatch,
    param: InstrumentParam,
    norm: f32,
    total_frames: usize,
) -> bool {
    rack.write_param_normalized(param, norm, total_frames)
}

/// The value `frac` of the way from normalized control `a` to `b`. A non-finite input reads
/// as zero and the result stays within `0.0..=1.0`.
#[inline]
pub fn ramp_normalized(a: f32, b: f32, frac: f32) -> f32 {
    let a = sanitize_clamp_f32(a, 0.0, 1.0, 0.0);
    (a + (sanitize_clamp_f32(b, 0.0, 1.0, 0.0) - a) * frac).clamp(0.0, 1.0)
}
