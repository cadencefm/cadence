//! Addressing a control inside one rack: which parameter of which zone, module or cable a path names.

use crate::instrument::{Graph, Instrument, Module, Zone};
use crate::instrument::{
    ModuleKindTag, ModuleParam, RackParam, SampleMarker, UpdatePolicy, ZoneParam,
};
use cadence_id::{CableId, ModuleId, ZoneId};
use cadence_notation::name::{called, Called};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::mem;

/// The most per-note controls one note may carry. Control stages in the material graph are
/// checked against it, a compiled score event holds at most this many locks, and the engine
/// sizes its per-voice lock storage by it.
pub const MAX_NOTE_CONTROLS: usize = 16;

/// A parameter on a rack: one of the rack's own, a zone's, a module's, or the
/// amount of a cable. Each has a value and a specification, which the rack
/// answers for.
#[derive(Clone, Copy, Debug, Eq, PartialOrd, Ord)]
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
    /// Whether it is `other`: the same parameter of the same zone, module or cable. It
    /// is what `==` asks, in a form a constant can call.
    pub(crate) const fn is(self, other: Self) -> bool {
        match self {
            Self::Rack { param } => {
                matches!(other, Self::Rack { param: other } if other as usize == param as usize)
            }
            Self::Zone { zone, param } => matches!(
                other,
                Self::Zone { zone: other_zone, param: other_param }
                    if other_zone.get() == zone.get() && other_param as usize == param as usize
            ),
            Self::Module {
                zone,
                module,
                param,
            } => matches!(
                other,
                Self::Module { zone: other_zone, module: other_module, param: other_param }
                    if other_zone.get() == zone.get()
                        && other_module.get() == module.get()
                        && other_param as usize == param as usize
            ),
            Self::Cable { zone, cable } => matches!(
                other,
                Self::Cable { zone: other_zone, cable: other_cable }
                    if other_zone.get() == zone.get() && other_cable.get() == cable.get()
            ),
        }
    }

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

impl PartialEq for InstrumentParam {
    fn eq(&self, other: &Self) -> bool {
        self.is(*other)
    }
}

impl Hash for InstrumentParam {
    fn hash<H: Hasher>(&self, state: &mut H) {
        mem::discriminant(self).hash(state);
        match *self {
            Self::Rack { param } => param.hash(state),
            Self::Zone { zone, param } => (zone, param).hash(state),
            Self::Module {
                zone,
                module,
                param,
            } => (zone, module, param).hash(state),
            Self::Cable { zone, cable } => (zone, cable).hash(state),
        }
    }
}

/// One marker of one sampler on a rack.
#[derive(Clone, Copy, Debug, Eq)]
pub struct MarkerRef {
    pub zone: ZoneId,
    pub module: ModuleId,
    pub marker: SampleMarker,
}

impl MarkerRef {
    /// Whether it is `other`: the same marker of the same sampler. It is what `==`
    /// asks, in a form a constant can call.
    pub(crate) const fn is(self, other: Self) -> bool {
        let Self {
            zone,
            module,
            marker,
        } = self;
        other.zone.get() == zone.get()
            && other.module.get() == module.get()
            && other.marker as usize == marker as usize
    }
}

impl PartialEq for MarkerRef {
    fn eq(&self, other: &Self) -> bool {
        self.is(*other)
    }
}

impl Hash for MarkerRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let Self {
            zone,
            module,
            marker,
        } = *self;
        (zone, module, marker).hash(state);
    }
}

/// Something on a rack that a panel pin, a macro, a modulation or a note's
/// control can drive.
#[derive(Clone, Copy, Debug, Eq)]
pub enum Control {
    Param(InstrumentParam),
    Marker(MarkerRef),
}

impl Control {
    /// One of the rack's own parameters.
    pub(crate) const fn rack(param: RackParam) -> Self {
        Self::Param(InstrumentParam::Rack { param })
    }

    /// A parameter of a zone.
    pub(crate) const fn zone(zone: ZoneId, param: ZoneParam) -> Self {
        Self::Param(InstrumentParam::Zone { zone, param })
    }

    /// A parameter of a module in a zone.
    pub(crate) const fn module(zone: ZoneId, module: ModuleId, param: ModuleParam) -> Self {
        Self::Param(InstrumentParam::Module {
            zone,
            module,
            param,
        })
    }

    /// The amount of a cable in a zone.
    pub(crate) const fn cable(zone: ZoneId, cable: CableId) -> Self {
        Self::Param(InstrumentParam::Cable { zone, cable })
    }

    /// A marker of a sampler in a zone.
    pub(crate) const fn marker(zone: ZoneId, module: ModuleId, marker: SampleMarker) -> Self {
        Self::Marker(MarkerRef {
            zone,
            module,
            marker,
        })
    }

    /// Whether it is `other`. It is what `==` asks, in a form a constant can call.
    pub(crate) const fn is(self, other: Self) -> bool {
        match self {
            Self::Param(param) => matches!(other, Self::Param(other) if other.is(param)),
            Self::Marker(at) => matches!(other, Self::Marker(other) if other.is(at)),
        }
    }

    /// The zone it points into, and in that zone the module and the cable it names,
    /// each when it names one. One of the rack's own parameters points into no zone.
    pub(crate) const fn places(self) -> (Option<ZoneId>, Option<ModuleId>, Option<CableId>) {
        match self {
            Self::Param(InstrumentParam::Rack { .. }) => (None, None, None),
            Self::Param(InstrumentParam::Zone { zone, .. }) => (Some(zone), None, None),
            Self::Param(InstrumentParam::Module { zone, module, .. }) => {
                (Some(zone), Some(module), None)
            }
            Self::Param(InstrumentParam::Cable { zone, cable }) => (Some(zone), None, Some(cable)),
            Self::Marker(at) => (Some(at.zone), Some(at.module), None),
        }
    }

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

impl PartialEq for Control {
    fn eq(&self, other: &Self) -> bool {
        self.is(*other)
    }
}

impl Hash for Control {
    fn hash<H: Hasher>(&self, state: &mut H) {
        mem::discriminant(self).hash(state);
        match self {
            Self::Param(param) => param.hash(state),
            Self::Marker(at) => at.hash(state),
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
    /// The name fits no control of the rack.
    NotFound,
    /// The name fits each of these controls, in the order they stand on the rack.
    Ambiguous(Vec<Control>),
}

impl fmt::Display for ControlResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("the name fits no control of the rack"),
            Self::Ambiguous(fits) => write!(f, "the name fits {} controls of the rack", fits.len()),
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
    rack: &'a Instrument,
    require_automatable: bool,
}

impl<'a> RackPathResolver<'a> {
    /// Resolves to any control on `rack`.
    pub fn any(rack: &'a Instrument) -> Self {
        Self {
            rack,
            require_automatable: false,
        }
    }

    /// Resolves only to controls that can take a new value while a voice sounds.
    pub fn automatable(rack: &'a Instrument) -> Self {
        Self {
            rack,
            require_automatable: true,
        }
    }

    #[inline]
    fn allows(&self, control: Control) -> bool {
        !self.require_automatable || control.policy().is_automatable()
    }

    /// The control of `module` that `tok` names: one of the module's parameters, or on
    /// a sampler one of its markers.
    fn module_control(zone: ZoneId, module: &Module, tok: &str) -> Option<Control> {
        let kind = module.kind.tag();
        if let Some(param) = ModuleParam::parse_for_kind(tok, kind) {
            let target = Control::Param(InstrumentParam::Module {
                zone,
                module: module.id,
                param,
            });
            return Some(target);
        }
        if kind != ModuleKindTag::Sampler {
            return None;
        }
        let marker = SampleMarker::parse(tok)?;
        let target = MarkerRef {
            zone,
            module: module.id,
            marker,
        };
        Some(target.into())
    }

    /// The one control among `fits`, each counted once however many ways the name
    /// fitted it.
    fn finish(mut fits: Vec<Control>) -> Result<Control, ControlResolveError> {
        let mut seen = Vec::with_capacity(fits.len());
        fits.retain(|control| {
            let new = !seen.contains(control);
            seen.push(*control);
            new
        });
        match fits.as_slice() {
            [] => Err(ControlResolveError::NotFound),
            [one] => Ok(*one),
            _ => Err(ControlResolveError::Ambiguous(fits)),
        }
    }

    /// The zones, each with which it is.
    fn zones(&self) -> impl Iterator<Item = (ZoneId, &'a Zone)> + 'a {
        self.rack.zones().iter().map(|(id, zone)| (*id, zone))
    }

    /// The zone a number names, bare or after a `z`, when there is such a zone.
    fn numbered_zone(&self, trimmed: &str) -> Option<(ZoneId, &'a Zone)> {
        let digits = trimmed.strip_prefix(['z', 'Z']).unwrap_or(trimmed);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id = ZoneId::new(digits.parse().ok()?)?;
        Some((id, self.rack.zone(id)?))
    }

    fn matching_zones_exact(&self, tok: &str) -> Vec<(ZoneId, &'a Zone)> {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        if let Some(numbered) = self.numbered_zone(trimmed) {
            return vec![numbered];
        }
        self.zones()
            .filter(|(_, z)| called(z.name(), trimmed) == Called::Wholly)
            .collect()
    }

    fn matching_zones_substring(&self, tok: &str) -> Vec<(ZoneId, &'a Zone)> {
        self.zones()
            .filter(|(_, z)| called(z.name(), tok) >= Called::Within)
            .collect()
    }

    fn matching_modules_in_zone(&self, zone: &'a Zone, tok: &str) -> Vec<&'a Module> {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let graph = zone.graph();
        let exact: Vec<&'a Module> = graph
            .modules()
            .iter()
            .filter(|m| called(&m.name, trimmed) == Called::Wholly)
            .collect();
        if !exact.is_empty() {
            return exact;
        }
        module_otherwise_named(graph, trimmed)
            .and_then(|id| graph.module(id))
            .into_iter()
            .collect()
    }

    fn resolve_single(&self, tok: &str) -> Result<Control, ControlResolveError> {
        // Tier 1: curated `panel_pins` label, as a name is called.
        if let Some(pin) = self.rack.panel_pins().iter().find(|pin| {
            called(pin.display_label(), tok) == Called::Wholly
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
        for (id, zone) in self.zones() {
            if let Some(cable_id) = cable_named(zone.graph(), tok, false) {
                let target = Control::Param(InstrumentParam::Cable {
                    zone: id,
                    cable: cable_id,
                });
                if self.allows(target) {
                    cable_matches.push(target);
                }
            }
        }
        if !cable_matches.is_empty() {
            return Self::finish(cable_matches);
        }

        // Tier 3a: Unique matching `ModuleParam` across all zones/modules.
        let mut mod_matches = Vec::new();
        for (id, zone) in self.zones() {
            for module in zone.graph().modules() {
                if let Some(target) = Self::module_control(id, module, tok) {
                    if self.allows(target) {
                        mod_matches.push(target);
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
            for (id, _) in self.zones() {
                let target = Control::Param(InstrumentParam::Zone { zone: id, param });
                if self.allows(target) {
                    zone_matches.push(target);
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
        let mut matches: Vec<Control> = Vec::new();

        // Explicit 2-part cable (`cable.<id>` / `c.<id>`).
        if owner_tok.eq_ignore_ascii_case("cable") || owner_tok.eq_ignore_ascii_case("c") {
            for (id, zone) in self.zones() {
                if let Some(cable_id) = cable_named(zone.graph(), param_tok, true) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: id,
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push(target);
                    }
                }
            }
        }

        // `<module>.<param>` across all zones.
        for (id, zone) in self.zones() {
            for module in self.matching_modules_in_zone(zone, owner_tok) {
                if let Some(target) = Self::module_control(id, module, param_tok) {
                    if self.allows(target) {
                        matches.push(target);
                    }
                }
            }
        }

        // `<zone>.c<id>` and `<zone>.<zone_param>` on exact zone matches.
        let exact_zones = self.matching_zones_exact(owner_tok);
        let zone_param = ZoneParam::parse(param_tok);
        for &(id, zone) in &exact_zones {
            if let Some(cable_id) = cable_named(zone.graph(), param_tok, false) {
                let target = Control::Param(InstrumentParam::Cable {
                    zone: id,
                    cable: cable_id,
                });
                if self.allows(target) {
                    matches.push(target);
                }
            }
            if let Some(param) = zone_param {
                let target = Control::Param(InstrumentParam::Zone { zone: id, param });
                if self.allows(target) {
                    matches.push(target);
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
            for (id, zone) in self.matching_zones_substring(owner_tok) {
                if let Some(cable_id) = cable_named(zone.graph(), param_tok, false) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: id,
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push(target);
                    }
                }
                if let Some(param) = zone_param {
                    let target = Control::Param(InstrumentParam::Zone { zone: id, param });
                    if self.allows(target) {
                        matches.push(target);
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

        let mut matches: Vec<Control> = Vec::new();
        for (id, zone) in zones {
            if mod_tok.eq_ignore_ascii_case("cable") || mod_tok.eq_ignore_ascii_case("c") {
                if let Some(cable_id) = cable_named(zone.graph(), param_tok, true) {
                    let target = Control::Param(InstrumentParam::Cable {
                        zone: id,
                        cable: cable_id,
                    });
                    if self.allows(target) {
                        matches.push(target);
                    }
                }
                continue;
            }
            for module in self.matching_modules_in_zone(zone, mod_tok) {
                if let Some(target) = Self::module_control(id, module, param_tok) {
                    if self.allows(target) {
                        matches.push(target);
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

impl Instrument {
    /// The control a note locks when a control stage names `name`: the one control of
    /// this rack the name stands for among those that take a new value while a voice
    /// sounds.
    pub fn note_control(&self, name: &str) -> Result<Control, ControlResolveError> {
        RackPathResolver::automatable(self).resolve(name)
    }
}

/// The cable of `graph` a word names: `c3` or `cable3`, in any case, and a bare `3`
/// where `bare` says the word before it already said a cable is meant.
fn cable_named(graph: &Graph, word: &str, bare: bool) -> Option<CableId> {
    let lower = word.trim().to_ascii_lowercase();
    let prefixed = lower
        .strip_prefix("cable")
        .or_else(|| lower.strip_prefix('c'));
    let digits = match prefixed {
        Some(digits) => digits,
        None if bare => lower.as_str(),
        None => return None,
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = CableId::new(digits.parse().ok()?)?;
    graph.cable(id).map(|c| c.id)
}

/// The module of `graph` that `token` names when it is no module's name: by number
/// (`m3`, `3`), by its kind when it is the only one of that kind (`filter`, `out`), or
/// by the start of its name when no other starts so.
fn module_otherwise_named(graph: &Graph, token: &str) -> Option<ModuleId> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let modules = graph.modules();
    let digits = trimmed.strip_prefix(['m', 'M']).unwrap_or(trimmed);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        if let Some(id) = digits.parse().ok().and_then(ModuleId::new) {
            if graph.module(id).is_some() {
                return Some(id);
            }
        }
    }
    let only = |matches: &mut dyn Iterator<Item = &Module>| {
        let first = matches.next()?;
        matches.next().is_none().then_some(first.id)
    };
    if let Some(tag) = ModuleKindTag::parse(trimmed) {
        if let Some(id) = only(&mut modules.iter().filter(|m| m.kind.tag() == tag)) {
            return Some(id);
        }
    }
    only(
        &mut modules
            .iter()
            .filter(|m| called(&m.name, trimmed) >= Called::AtStart),
    )
}

/// The value `frac` of the way from normalized control `a` to `b`, landing bit-exact
/// on `a` at `0.0` and on `b` at `1.0`. A non-finite input reads as zero and the result
/// stays within `0.0..=1.0`.
#[inline]
pub fn ramp_normalized(a: f32, b: f32, frac: f32) -> f32 {
    let a = cadence_dsp::finite::sanitize_unit(a);
    let b = cadence_dsp::finite::sanitize_unit(b);
    let f = cadence_dsp::finite::sanitize_unit(frac);
    if f == 0.0 {
        a
    } else if f == 1.0 {
        b
    } else {
        (a + (b - a) * f).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::{
        Cable, FilterModule, InPort, LoFiModule, ModuleKind, OutModule, PanelPin, PartName,
        SamplerModule, VcoModule,
    };
    use cadence_id::id;
    use cadence_notation::name;

    const FIRST: ZoneId = id!(ZoneId(1));
    const SECOND: ZoneId = id!(ZoneId(2));
    const OSC: ModuleId = id!(ModuleId(1));
    const FILTER_A: ModuleId = id!(ModuleId(2));
    /// The filter each zone has under a name of its own.
    const OWN_FILTER: ModuleId = id!(ModuleId(3));
    const OUT: ModuleId = id!(ModuleId(4));
    const CRUSHER: ModuleId = id!(ModuleId(5));
    const SAMPLER: ModuleId = id!(ModuleId(6));
    const INTO_FILTER: CableId = id!(CableId(1));
    const INTO_OUT: CableId = id!(CableId(2));

    #[test]
    fn a_control_is_another_only_where_both_name_one_thing() {
        // Each differs from the one before it in one field, or in what it is.
        let controls = [
            Control::rack(RackParam::Gain),
            Control::rack(RackParam::Pan),
            Control::zone(FIRST, ZoneParam::Gain),
            Control::zone(SECOND, ZoneParam::Gain),
            Control::zone(FIRST, ZoneParam::Pan),
            Control::module(FIRST, OSC, ModuleParam::Level),
            Control::module(SECOND, OSC, ModuleParam::Level),
            Control::module(FIRST, FILTER_A, ModuleParam::Level),
            Control::module(FIRST, OSC, ModuleParam::Tune),
            Control::cable(FIRST, INTO_FILTER),
            Control::cable(SECOND, INTO_FILTER),
            Control::cable(FIRST, INTO_OUT),
            Control::marker(FIRST, SAMPLER, SampleMarker::Start),
            Control::marker(SECOND, SAMPLER, SampleMarker::Start),
            Control::marker(FIRST, OSC, SampleMarker::Start),
            Control::marker(FIRST, SAMPLER, SampleMarker::End),
        ];
        for (at, control) in controls.iter().enumerate() {
            for (other_at, other) in controls.iter().enumerate() {
                assert_eq!(control == other, at == other_at, "{control:?} {other:?}");
            }
        }
        // A set of them, each given twice, holds each once.
        let twice = controls.iter().chain(controls.iter()).copied();
        let set: std::collections::HashSet<Control> = twice.collect();
        assert_eq!(set.len(), controls.len());
    }

    /// An oscillator through "Filter A" to the output, beside a second filter under
    /// `own_filter`, and with `more` after them.
    fn zone(name: PartName, own_filter: PartName, more: Vec<Module>) -> Zone {
        let filter = || ModuleKind::Filter(FilterModule::default());
        let mut modules = vec![
            Module::new(OSC, name!("Osc A"), ModuleKind::Vco(VcoModule::default())),
            Module::new(FILTER_A, name!("Filter A"), filter()),
            Module::new(OWN_FILTER, own_filter, filter()),
            Module::new(OUT, name!("Out"), ModuleKind::Out(OutModule::default())),
        ];
        modules.extend(more);
        let cables = vec![
            Cable::new(INTO_FILTER, OSC, FILTER_A, InPort::In, 1.0),
            Cable::new(INTO_OUT, FILTER_A, OUT, InPort::In, 1.0),
        ];
        Zone::new(name, Graph::new(modules, cables).unwrap())
    }

    /// Two zones with an oscillator, a "Filter A" and the same two cables each. The
    /// first has "Filter B" beside them, a crusher and a sampler; the second has
    /// "Filter C". Nothing is on the panel.
    fn two_zones() -> Instrument {
        let more = vec![
            Module::new(
                CRUSHER,
                name!("LoFi"),
                ModuleKind::LoFi(LoFiModule::default()),
            ),
            Module::new(
                SAMPLER,
                name!("Samp"),
                ModuleKind::Sampler(SamplerModule::default()),
            ),
        ];
        Instrument::new(
            None,
            vec![
                (FIRST, zone(name!("Zone 1"), name!("Filter B"), more)),
                (SECOND, zone(name!("Zone 2"), name!("Filter C"), Vec::new())),
            ],
        )
        .unwrap()
    }

    /// [`two_zones`] with two pins on the panel: "Cutoff" on the cutoff of the first
    /// zone's "Filter B", and "LoopPin" on how its sampler loops, which no sounding
    /// voice takes up.
    fn pinned() -> Instrument {
        let mut rack = two_zones();
        let pins = vec![
            PanelPin::module(
                FIRST,
                OWN_FILTER,
                ModuleParam::Cutoff,
                Some(name!("Cutoff")),
            ),
            PanelPin::module(
                FIRST,
                SAMPLER,
                ModuleParam::LoopMode,
                Some(name!("LoopPin")),
            ),
        ];
        assert_eq!(rack.set_pins(pins), Ok(Vec::new()));
        rack
    }

    fn of_module(
        zone: ZoneId,
        module: ModuleId,
        param: ModuleParam,
    ) -> Result<Control, ControlResolveError> {
        Ok(InstrumentParam::Module {
            zone,
            module,
            param,
        }
        .into())
    }

    fn of_rack(param: RackParam) -> Result<Control, ControlResolveError> {
        Ok(InstrumentParam::Rack { param }.into())
    }

    fn of_cable(zone: ZoneId, cable: CableId) -> Result<Control, ControlResolveError> {
        Ok(InstrumentParam::Cable { zone, cable }.into())
    }

    /// A name that fits each of these, which are given as what each alone resolves to.
    fn ambiguous<const N: usize>(
        fits: [Result<Control, ControlResolveError>; N],
    ) -> Result<Control, ControlResolveError> {
        Err(ControlResolveError::Ambiguous(
            fits.map(Result::unwrap).to_vec(),
        ))
    }

    #[test]
    fn a_name_is_first_the_label_of_a_pin_on_the_panel() {
        // Four filters have a cutoff and so has the rack: the pin is the one meant.
        let rack = pinned();
        let pin = of_module(FIRST, OWN_FILTER, ModuleParam::Cutoff);
        assert_eq!(rack.note_control("cutoff"), pin);
        assert_eq!(rack.note_control("CUTOFF"), pin);
        assert_eq!(
            two_zones().note_control("cutoff"),
            of_rack(RackParam::Cutoff)
        );
    }

    #[test]
    fn a_zone_a_module_and_a_pin_are_called_by_name_in_capitals_or_small_letters() {
        let named = |text: &str| PartName::new(text).unwrap();
        let mut rack = Instrument::new(
            None,
            vec![
                (FIRST, zone(named("Ölberg"), named("Фильтр Б"), Vec::new())),
                (SECOND, zone(named("Zone 2"), named("Filter C"), Vec::new())),
            ],
        )
        .unwrap();
        let own = of_module(FIRST, OWN_FILTER, ModuleParam::Cutoff);
        let first = of_module(FIRST, FILTER_A, ModuleParam::Cutoff);
        // A module by its name, wholly or by its start alone.
        assert_eq!(rack.note_control("ФИЛЬТР Б.cutoff"), own);
        assert_eq!(rack.note_control("фильтр_б.cutoff"), own);
        assert_eq!(rack.note_control("ФИЛ.cutoff"), own);
        // A zone by its name, wholly or by part of it.
        assert_eq!(rack.note_control("ÖLBERG.Filter A.cutoff"), first);
        assert_eq!(rack.note_control("LBER.Filter A.cutoff"), first);
        // A pin by its label.
        let pins = vec![PanelPin::module(
            FIRST,
            OWN_FILTER,
            ModuleParam::Cutoff,
            Some(named("Яркость")),
        )];
        assert_eq!(rack.set_pins(pins), Ok(Vec::new()));
        assert_eq!(rack.note_control("ЯРКОСТЬ"), own);
        // A pin is called by its whole label, not by its start.
        assert_eq!(rack.note_control("ЯРК"), Err(ControlResolveError::NotFound));
    }

    #[test]
    fn a_pin_on_what_no_sounding_voice_takes_up_is_no_name_for_a_notes_control() {
        assert_eq!(
            pinned().note_control("LoopPin"),
            Err(ControlResolveError::NotFound)
        );
    }

    #[test]
    fn a_name_the_rack_has_for_a_parameter_of_its_own_is_that_parameter() {
        // The filters have a resonance and the output a gain as well.
        let rack = pinned();
        assert_eq!(
            rack.note_control("resonance"),
            of_rack(RackParam::Resonance)
        );
        assert_eq!(rack.note_control("gain"), of_rack(RackParam::Gain));
    }

    #[test]
    fn a_parameter_one_module_alone_has_goes_by_its_bare_name() {
        assert_eq!(
            pinned().note_control("bits"),
            of_module(FIRST, CRUSHER, ModuleParam::Bits)
        );
    }

    #[test]
    fn a_parameter_several_modules_have_is_ambiguous_and_each_is_listed() {
        assert_eq!(
            pinned().note_control("drive"),
            ambiguous([
                of_module(FIRST, FILTER_A, ModuleParam::Drive),
                of_module(FIRST, OWN_FILTER, ModuleParam::Drive),
                of_module(SECOND, FILTER_A, ModuleParam::Drive),
                of_module(SECOND, OWN_FILTER, ModuleParam::Drive),
            ])
        );
    }

    #[test]
    fn a_module_and_a_parameter_name_a_control_of_the_one_module_so_called() {
        // The pin on the bare name does not stand in the way of the path.
        let rack = pinned();
        assert_eq!(
            rack.note_control("Filter B.cutoff"),
            of_module(FIRST, OWN_FILTER, ModuleParam::Cutoff)
        );
        assert_eq!(
            rack.note_control("Filter C.drive"),
            of_module(SECOND, OWN_FILTER, ModuleParam::Drive)
        );
    }

    #[test]
    fn a_module_name_two_zones_share_is_ambiguous_until_the_zone_is_named() {
        let rack = pinned();
        assert_eq!(
            rack.note_control("Osc A.detune"),
            ambiguous([
                of_module(FIRST, OSC, ModuleParam::UnisonDetune),
                of_module(SECOND, OSC, ModuleParam::UnisonDetune),
            ])
        );
        assert_eq!(
            rack.note_control("z2.Osc A.detune"),
            of_module(SECOND, OSC, ModuleParam::UnisonDetune)
        );
        for zone in [FIRST, SECOND] {
            assert_eq!(
                rack.note_control(&format!("z{zone}.Filter A.cutoff")),
                of_module(zone, FILTER_A, ModuleParam::Cutoff)
            );
        }
    }

    #[test]
    fn a_path_to_what_no_sounding_voice_takes_up_and_a_name_of_nothing_are_not_found() {
        let rack = pinned();
        for name in ["Samp.loop", "no_such_target", "   "] {
            assert_eq!(
                rack.note_control(name),
                Err(ControlResolveError::NotFound),
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_cable_goes_by_its_number_alone_where_there_is_one_zone() {
        let synth = Instrument::default_synth();
        let (zone, first) = synth.first();
        let cable = first.graph().cables()[0].id;
        assert_eq!(
            synth.note_control(&format!("c{cable}")),
            of_cable(zone, cable)
        );
    }

    #[test]
    fn a_cable_number_two_zones_have_is_ambiguous_until_the_zone_is_named() {
        let rack = pinned();
        let either = [FIRST, SECOND].map(|zone| of_cable(zone, INTO_FILTER));
        assert_eq!(rack.note_control("c1"), ambiguous(either));
        assert_eq!(rack.note_control("z1.c1"), of_cable(FIRST, INTO_FILTER));
        // After a word that says a cable is meant, the number alone will do, and the
        // word for a cable is read in any case.
        for name in [
            "z1.cable.1",
            "z1.c.1",
            "z1.cable.Cable1",
            "z1.CABLE1",
            "Z1.C1",
        ] {
            assert_eq!(
                rack.note_control(name),
                of_cable(FIRST, INTO_FILTER),
                "{name}"
            );
        }
        assert_eq!(
            rack.note_control("z1.1"),
            Err(ControlResolveError::NotFound)
        );
    }
}
