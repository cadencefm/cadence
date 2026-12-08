//! Unified parameter addressing (`InstrumentParam`, `ParamAddress`), score parameter domains
//! (`NodeParam`, `VoiceSlotParam`, `ConductorSlotParam`), normalization (`0.0..=1.0`),
//! Rack path & Control resolution, and value interpolation modes.

use crate::dsp::{MAX_CHANNEL_GAIN, MAX_CHANNEL_GAIN_CEILING_DB};
use crate::material::{
    ARP_RATE, CHANCE_PROBABILITY, DEGREE_OFFSET, RATCHET_COUNT, SHIFT_STEPS, SWING_AMOUNT,
    TEMPO_BPM, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
use crate::mixer::{ChannelParam, ChannelRef, EffectParam};
use crate::music::{note_name, parse_root_midi, MAX_GATE_STEPS, MIN_GATE_STEPS};
pub use crate::rack::{ModuleParam, RackParam, RackPatch, ZoneParam};
use crate::rack::{RackModule, RackZone};
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Unified parameter metadata shared by instrument Rack and Sample views.
#[derive(Clone, Debug)]
pub struct ParamDescriptor {
    pub id: usize,
    pub module: &'static str,
    pub name: &'static str,
    pub display: String,
    /// `0.0..=1.0` normalized value for rendering sliders/gauges.
    pub normalized: f32,
}

/// Validate a human-authored entity name: non-empty after trimming, bounded total character
/// length (`1..=max_chars`, preventing unbounded whitespace-padding payloads), and free of
/// control characters.
pub fn validate_entity_name(name: &str, max_chars: usize, kind: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= max_chars
            && !name.chars().any(char::is_control),
        "{kind} name must be 1..={max_chars} printable characters"
    );
    Ok(())
}

/// Normalize a user-entered choice or parameter token for case- and separator-insensitive matching.
pub fn normalize_choice_token(input: &str) -> String {
    input
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '/'], "_")
}

/// Shared contract for closed discrete choice enums (filter modes, drive circuits,
/// oscillator waveforms, routing topologies, UI tabs, etc.) with canonical slugs,
/// human-readable labels, clamping index conversion, case-insensitive parsing,
/// and wrapping cycle navigation.
pub trait ChoiceEnum: Copy + Eq + Sized + 'static {
    const ALL: &'static [Self];

    fn slug(self) -> &'static str;
    fn label(self) -> &'static str;

    #[inline]
    fn to_index(self) -> usize {
        Self::ALL.iter().position(|&v| v == self).unwrap_or(0)
    }

    #[inline]
    fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }

    fn parse(s: &str) -> Option<Self>;

    #[inline]
    fn cycle(self, delta: i32) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = self.to_index() as isize;
        Self::ALL[(idx + delta as isize).rem_euclid(len) as usize]
    }
}

/// Define a closed `#[repr(u8)]` choice enum with `serde(rename_all = "snake_case")`,
/// a [`crate::params::ChoiceEnum`] implementation, and idiomatic inherent methods
/// (`ALL`, `slug`, `label`, `to_index`, `from_index`, `parse`, `cycle`).
///
/// Use `enum Name { ... }` for `pub const ALL: &'static [Self]`, or
/// `enum Name [array] { ... }` for a fixed-size `pub const ALL: [Self; N]` array.
#[macro_export]
macro_rules! define_choice_enum {
    // Internal helper: emit the enum declaration itself.
    (@enum
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident
            ),+
        }
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[repr(u8)]
        $(#[$enum_meta])*
        $vis enum $name {
            $(
                $(#[$var_meta])*
                $variant,
            )+
        }
    };

    // Internal helper: emit inherent convenience wrappers delegating to `ChoiceEnum`.
    (@inherent) => {
        #[inline]
        pub fn slug(self) -> &'static str {
            <Self as $crate::params::ChoiceEnum>::slug(self)
        }

        #[inline]
        pub fn label(self) -> &'static str {
            <Self as $crate::params::ChoiceEnum>::label(self)
        }

        #[inline]
        pub fn to_index(self) -> usize {
            <Self as $crate::params::ChoiceEnum>::to_index(self)
        }

        #[inline]
        pub fn from_index(index: usize) -> Self {
            <Self as $crate::params::ChoiceEnum>::from_index(index)
        }

        pub fn parse(input: &str) -> Option<Self> {
            <Self as $crate::params::ChoiceEnum>::parse(input)
        }

        #[inline]
        pub fn cycle(self, delta: i32) -> Self {
            <Self as $crate::params::ChoiceEnum>::cycle(self, delta)
        }
    };

    // Internal helper: emit `ChoiceEnum` trait method bodies.
    (@trait_body {
        $(
            $variant:ident => ($slug:literal, $label:literal, [ $($alias:literal),* ])
        ),+
    }) => {
        #[inline]
        fn slug(self) -> &'static str {
            match self {
                $( Self::$variant => $slug, )+
            }
        }

        #[inline]
        fn label(self) -> &'static str {
            match self {
                $( Self::$variant => $label, )+
            }
        }

        #[inline]
        fn to_index(self) -> usize {
            self as usize
        }

        fn parse(input: &str) -> Option<Self> {
            let key = $crate::params::normalize_choice_token(input);
            match key.as_str() {
                $(
                    $slug $( | $alias )* => Some(Self::$variant),
                )+
                _ => <Self as $crate::params::ChoiceEnum>::ALL
                    .iter()
                    .copied()
                    .find(|v| $crate::params::normalize_choice_token(v.label()) == key),
            }
        }
    };

    // Fixed-size array form: `pub const ALL: [Self; N]`.
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident [array] {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: [Self; [ $( Self::$variant ),+ ].len()] = [ $( Self::$variant ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::params::ChoiceEnum for $name {
            const ALL: &'static [Self] = &Self::ALL;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };

    // Default slice form: `pub const ALL: &'static [Self]`.
    (
        $(#[$enum_meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$var_meta:meta])*
                $variant:ident => ($slug:literal, $label:literal $(, [ $($alias:literal),* $(,)? ])? )
            ),+ $(,)?
        }
    ) => {
        $crate::define_choice_enum! {
            @enum
            $(#[$enum_meta])*
            $vis enum $name {
                $(
                    $(#[$var_meta])*
                    $variant
                ),+
            }
        }

        impl $name {
            pub const ALL: &'static [Self] = &[ $( Self::$variant ),+ ];
            $crate::define_choice_enum!(@inherent);
        }

        impl $crate::params::ChoiceEnum for $name {
            const ALL: &'static [Self] = Self::ALL;
            $crate::define_choice_enum! {
                @trait_body {
                    $(
                        $variant => ($slug, $label, [ $( $($alias),* )? ])
                    ),+
                }
            }
        }
    };
}

/// Authored parameter target for instruments (controls, modulations, macros, and panel pins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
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
/// [`RackPatch::explicit_zone_id`] and [`RackZone::resolve_module_id`].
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
            .zones
            .iter()
            .filter(|z| {
                z.name.eq_ignore_ascii_case(trimmed) || normalize_choice_token(&z.name) == norm
            })
            .collect()
    }

    fn matching_zones_substring(&self, tok: &str) -> Vec<&'a RackZone> {
        let lower = tok.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Vec::new();
        }
        self.rack
            .zones
            .iter()
            .filter(|z| z.name.to_ascii_lowercase().contains(&lower))
            .collect()
    }

    fn matching_modules_in_zone(&self, zone: &'a RackZone, tok: &str) -> Vec<&'a RackModule> {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let norm = normalize_choice_token(trimmed);
        let exact: Vec<&'a RackModule> = zone
            .modules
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
        if self.rack.zones.len() == 1 {
            format!("{}.{}", module.name, param.name())
        } else {
            format!("z{}.{}.{}", zone.id, module.name, param.name())
        }
    }

    fn cable_label(&self, zone: &RackZone, cable_id: u16) -> String {
        if self.rack.zones.len() == 1 {
            format!("c{cable_id}")
        } else {
            format!("z{}.c{cable_id}", zone.id)
        }
    }

    fn resolve_single(
        &self,
        tok: &str,
    ) -> std::result::Result<InstrumentParam, ControlResolveError> {
        let norm_key = normalize_choice_token(tok);

        // Tier 1: curated `panel_pins` label (case/separator-insensitive).
        if let Some(pin) = self.rack.panel_pins.iter().find(|pin| {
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
        for zone in &self.rack.zones {
            if let Some(cable_id) = parse_prefixed_cable_token(tok, zone) {
                let target = InstrumentParam::Cable {
                    zone: zone.id,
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
        for zone in &self.rack.zones {
            for module in &zone.modules {
                if let Some(param) = ModuleParam::parse_for_kind(tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id,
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
            for zone in &self.rack.zones {
                let target = InstrumentParam::Zone {
                    zone: zone.id,
                    param,
                };
                if self.allows(target) {
                    let label = if self.rack.zones.len() == 1 {
                        param.name().to_string()
                    } else {
                        format!("z{}.{}", zone.id, param.name())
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
            for zone in &self.rack.zones {
                if let Some(cable_id) = parse_cable_token(param_tok, zone) {
                    let target = InstrumentParam::Cable {
                        zone: zone.id,
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, self.cable_label(zone, cable_id)));
                    }
                }
            }
        }

        // `<module>.<param>` across all zones.
        for zone in &self.rack.zones {
            for module in self.matching_modules_in_zone(zone, owner_tok) {
                if let Some(param) = ModuleParam::parse_for_kind(param_tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id,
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
                    zone: zone.id,
                    cable: cable_id,
                };
                if self.allows(target) {
                    matches.push((target, format!("z{}.c{cable_id}", zone.id)));
                }
            }
            if let Some(param) = zone_param {
                let target = InstrumentParam::Zone {
                    zone: zone.id,
                    param,
                };
                if self.allows(target) {
                    matches.push((target, format!("z{}.{}", zone.id, param.name())));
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
                        zone: zone.id,
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id)));
                    }
                }
                if let Some(param) = zone_param {
                    let target = InstrumentParam::Zone {
                        zone: zone.id,
                        param,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.{}", zone.id, param.name())));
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
                        zone: zone.id,
                        cable: cable_id,
                    };
                    if self.allows(target) {
                        matches.push((target, format!("z{}.c{cable_id}", zone.id)));
                    }
                }
                continue;
            }
            for module in self.matching_modules_in_zone(zone, mod_tok) {
                if let Some(param) = ModuleParam::parse_for_kind(param_tok, module.kind.tag()) {
                    let target = InstrumentParam::Module {
                        zone: zone.id,
                        module: module.id,
                        param,
                    };
                    if self.allows(target) {
                        matches.push((
                            target,
                            format!("z{}.{}.{}", zone.id, module.name, param.name()),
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

/// Dispatch and persistence class of a [`ParamAddress`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressClass {
    /// Sound-only parameter (rack, mixer, effect): heard at once without score recompilation.
    Sound,
    /// Score-level parameter (node transform parameter, lane voice slot, conductor tempo/feel):
    /// alters evaluated events and recompiles on the edit boundary.
    Score,
    /// Structural parameter (changes voice topology, node period, or node type): edit-only.
    Structural,
}

crate::define_choice_enum! {
    /// Addressable scalar parameters on musical transform [`crate::material::Node`]s.
    pub enum NodeParam {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Velocity => ("velocity", "Velocity", ["vel", "scale", "velocity_scale"]),
        SwingAmount => ("swing_amount", "Swing", ["swing", "amount"]),
        RatchetCount => ("ratchet_count", "Ratchet", ["ratchet", "count"]),
        ShiftSteps => ("shift_steps", "Shift", ["shift", "steps"]),
        ChanceProb => ("chance_prob", "Chance", ["chance", "probability", "prob"]),
        ArpRate => ("arp_rate", "Arp Rate", ["arp", "rate"]),
        RangeLow => ("range_low", "Range Low", ["low", "low_midi"]),
        RangeHigh => ("range_high", "Range High", ["high", "high_midi"]),
        DegreeOffset => ("degree_offset", "Degree Offset", ["degree", "offset"]),
        NotesVel => ("notes_vel", "Notes Velocity", ["note_vel", "notes_velocity"]),
        NotesGate => ("notes_gate", "Notes Gate", ["note_gate", "gate"]),
    }
}

impl NodeParam {
    pub fn bounds(self) -> (f32, f32) {
        match self {
            Self::Transpose => (
                f32::from(*TRANSPOSE_SEMITONES.start()),
                f32::from(*TRANSPOSE_SEMITONES.end()),
            ),
            Self::Velocity => (*VELOCITY_SCALE.start(), *VELOCITY_SCALE.end()),
            Self::SwingAmount => (*SWING_AMOUNT.start(), *SWING_AMOUNT.end()),
            Self::RatchetCount => (
                f32::from(*RATCHET_COUNT.start()),
                f32::from(*RATCHET_COUNT.end()),
            ),
            Self::ShiftSteps => (*SHIFT_STEPS.start() as f32, *SHIFT_STEPS.end() as f32),
            Self::ChanceProb => (*CHANCE_PROBABILITY.start(), *CHANCE_PROBABILITY.end()),
            Self::ArpRate => (f32::from(*ARP_RATE.start()), f32::from(*ARP_RATE.end())),
            Self::RangeLow | Self::RangeHigh => (0.0, 127.0),
            Self::DegreeOffset => (
                f32::from(*DEGREE_OFFSET.start()),
                f32::from(*DEGREE_OFFSET.end()),
            ),
            Self::NotesVel => (0.0, 1.0),
            Self::NotesGate => (MIN_GATE_STEPS, MAX_GATE_STEPS),
        }
    }

    #[inline]
    pub fn is_integer(self) -> bool {
        matches!(
            self,
            Self::Transpose
                | Self::RatchetCount
                | Self::ShiftSteps
                | Self::ArpRate
                | Self::RangeLow
                | Self::RangeHigh
                | Self::DegreeOffset
        )
    }

    pub fn normalize(self, native: f32) -> f32 {
        if !native.is_finite() {
            return 0.0;
        }
        let (lo, hi) = self.bounds();
        if self == Self::NotesGate {
            log_to_norm(native, lo, hi)
        } else {
            ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
        }
    }

    pub fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.bounds();
        if self == Self::NotesGate {
            return norm_to_log(n, lo, hi);
        }
        let raw = lo + n * (hi - lo);
        if self.is_integer() {
            raw.round().clamp(lo, hi)
        } else {
            raw.clamp(lo, hi)
        }
    }

    pub fn validate_native(self, value: f32) -> Result<()> {
        let (lo, hi) = self.bounds();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "{} must be finite and within {lo}..={hi}",
            self.label()
        );
        if self.is_integer() {
            ensure!(
                (value - value.round()).abs() < 1e-4,
                "{} expects a whole value",
                self.label()
            );
        }
        Ok(())
    }

    pub fn format_native(self, native: f32) -> String {
        match self {
            Self::Transpose => format!("{:+} st", native.round() as i32),
            Self::Velocity | Self::SwingAmount | Self::ChanceProb | Self::NotesVel => {
                format!("{:.0}%", native * 100.0)
            }
            Self::RatchetCount | Self::ArpRate => {
                let (lo, hi) = self.bounds();
                format!("×{}", native.round().clamp(lo, hi) as u8)
            }
            Self::ShiftSteps => format!("{:+}", native.round() as i32),
            Self::RangeLow | Self::RangeHigh => {
                let midi = native.round().clamp(0.0, 127.0) as u8;
                format!("{} ({midi})", note_name(midi))
            }
            Self::DegreeOffset => format!("{:+} deg", native.round() as i32),
            Self::NotesGate => {
                if native >= 10.0 {
                    format!("{native:.1} steps")
                } else {
                    format!("{native:.2} steps")
                }
            }
        }
    }

    pub fn format_normalized(self, norm: f32) -> String {
        self.format_native(self.denormalize(norm))
    }

    pub fn parse_native(self, raw: &str) -> Result<f32> {
        let trimmed = raw.trim();
        ensure!(
            !trimmed.is_empty(),
            "{} value cannot be empty",
            self.label()
        );
        let lower = trimmed.to_ascii_lowercase();
        let value = match self {
            Self::Transpose => strip_any_suffix(&lower, &["semitones", "semi", "st"])
                .parse::<f32>()
                .with_context(|| format!("Invalid {} value '{raw}'", self.label()))?,
            Self::Velocity | Self::SwingAmount | Self::ChanceProb | Self::NotesVel => {
                parse_percent_or_unit(trimmed)?
            }
            Self::RatchetCount | Self::ArpRate => trimmed
                .trim_start_matches(['×', 'x', 'X'])
                .trim()
                .parse::<f32>()
                .with_context(|| format!("Invalid {} value '{raw}'", self.label()))?,
            Self::ShiftSteps => strip_any_suffix(&lower, &["steps", "step"])
                .parse::<f32>()
                .with_context(|| format!("Invalid {} value '{raw}'", self.label()))?,
            Self::RangeLow | Self::RangeHigh => parse_midi_or_note(trimmed)?,
            Self::DegreeOffset => strip_any_suffix(&lower, &["degrees", "degree", "deg"])
                .parse::<f32>()
                .with_context(|| format!("Invalid {} value '{raw}'", self.label()))?,
            Self::NotesGate => strip_any_suffix(&lower, &["steps", "step", "stp"])
                .parse::<f32>()
                .with_context(|| format!("Invalid {} value '{raw}'", self.label()))?,
        };
        self.validate_native(value)?;
        Ok(if self.is_integer() {
            value.round()
        } else {
            value
        })
    }

    pub fn nudge_native(self, current: f32, dir: i8, coarse: bool) -> f32 {
        let (lo, hi) = self.bounds();
        let next = match self {
            Self::Transpose => nudge_quantized(current, dir, 1.0, 1.0, 12.0, coarse),
            Self::Velocity => nudge_quantized(current, dir, 100.0, 5.0, 20.0, coarse),
            Self::SwingAmount => nudge_quantized(current, dir, 100.0, 1.0, 5.0, coarse),
            Self::RatchetCount => nudge_quantized(current, dir, 1.0, 1.0, 2.0, coarse),
            Self::ShiftSteps => nudge_quantized(current, dir, 1.0, 1.0, 4.0, coarse),
            Self::ChanceProb | Self::NotesVel => {
                nudge_quantized(current, dir, 100.0, 5.0, 15.0, coarse)
            }
            Self::ArpRate => nudge_quantized(current, dir, 1.0, 1.0, 1.0, coarse),
            Self::RangeLow | Self::RangeHigh => {
                nudge_quantized(current, dir, 1.0, 1.0, 12.0, coarse)
            }
            Self::DegreeOffset => nudge_quantized(current, dir, 1.0, 1.0, 7.0, coarse),
            Self::NotesGate => nudge_log(current, dir, 1.15, 1.5, coarse),
        };
        next.clamp(lo, hi)
    }
}

crate::define_choice_enum! {
    /// Addressable voice-level context slots on a [`crate::material::Lane`] (or placement).
    pub enum VoiceSlotParam {
        Transpose => ("transpose", "Transpose", ["semitones", "semi", "st"]),
        Dynamics => ("dynamics", "Dynamics", ["dyn", "velocity", "vel", "scale", "velocity_scale"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

impl VoiceSlotParam {
    pub fn bounds(self) -> (f32, f32) {
        match self {
            Self::Transpose => (
                f32::from(*TRANSPOSE_SEMITONES.start()),
                f32::from(*TRANSPOSE_SEMITONES.end()),
            ),
            Self::Dynamics => (*VELOCITY_SCALE.start(), *VELOCITY_SCALE.end()),
            Self::Feel => (*SWING_AMOUNT.start(), *SWING_AMOUNT.end()),
        }
    }

    #[inline]
    pub fn is_integer(self) -> bool {
        matches!(self, Self::Transpose)
    }

    pub fn normalize(self, native: f32) -> f32 {
        if !native.is_finite() {
            return 0.0;
        }
        let (lo, hi) = self.bounds();
        ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    pub fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.bounds();
        let raw = lo + n * (hi - lo);
        if self.is_integer() {
            raw.round().clamp(lo, hi)
        } else {
            raw.clamp(lo, hi)
        }
    }

    pub fn validate_native(self, value: f32) -> Result<()> {
        let (lo, hi) = self.bounds();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "Voice {} must be finite and within {lo}..={hi}",
            self.label()
        );
        if self.is_integer() {
            ensure!(
                (value - value.round()).abs() < 1e-4,
                "Voice {} expects a whole value",
                self.label()
            );
        }
        Ok(())
    }

    pub fn format_native(self, native: f32) -> String {
        match self {
            Self::Transpose => format!("{:+} st", native.round() as i32),
            Self::Dynamics | Self::Feel => format!("{:.0}%", native * 100.0),
        }
    }

    pub fn format_normalized(self, norm: f32) -> String {
        self.format_native(self.denormalize(norm))
    }

    pub fn parse_native(self, raw: &str) -> Result<f32> {
        let trimmed = raw.trim();
        ensure!(
            !trimmed.is_empty(),
            "Voice {} value cannot be empty",
            self.label()
        );
        let lower = trimmed.to_ascii_lowercase();
        let value = match self {
            Self::Transpose => strip_any_suffix(&lower, &["semitones", "semi", "st"])
                .parse::<f32>()
                .with_context(|| format!("Invalid Voice {} value '{raw}'", self.label()))?,
            Self::Dynamics | Self::Feel => parse_percent_or_unit(trimmed)?,
        };
        self.validate_native(value)?;
        Ok(if self.is_integer() {
            value.round()
        } else {
            value
        })
    }

    pub fn nudge_native(self, current: f32, dir: i8, coarse: bool) -> f32 {
        let (lo, hi) = self.bounds();
        let next = match self {
            Self::Transpose => nudge_quantized(current, dir, 1.0, 1.0, 12.0, coarse),
            Self::Dynamics => nudge_quantized(current, dir, 100.0, 5.0, 20.0, coarse),
            Self::Feel => nudge_quantized(current, dir, 100.0, 1.0, 5.0, coarse),
        };
        next.clamp(lo, hi)
    }
}

crate::define_choice_enum! {
    /// Addressable conductor-level context slots on the Song or a [`crate::material::Section`].
    pub enum ConductorSlotParam {
        Tempo => ("tempo", "Tempo", ["bpm"]),
        Feel => ("feel", "Feel", ["swing"]),
    }
}

impl ConductorSlotParam {
    pub fn bounds(self) -> (f32, f32) {
        match self {
            Self::Tempo => (*TEMPO_BPM.start() as f32, *TEMPO_BPM.end() as f32),
            Self::Feel => (*SWING_AMOUNT.start(), *SWING_AMOUNT.end()),
        }
    }

    pub fn normalize(self, native: f32) -> f32 {
        if !native.is_finite() {
            return 0.0;
        }
        let (lo, hi) = self.bounds();
        ((native - lo) / (hi - lo)).clamp(0.0, 1.0)
    }

    pub fn denormalize(self, norm: f32) -> f32 {
        let n = if norm.is_finite() {
            norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (lo, hi) = self.bounds();
        (lo + n * (hi - lo)).clamp(lo, hi)
    }

    pub fn validate_native(self, value: f32) -> Result<()> {
        let (lo, hi) = self.bounds();
        ensure!(
            value.is_finite() && (lo..=hi).contains(&value),
            "Conductor {} must be finite and within {lo}..={hi}",
            self.label()
        );
        Ok(())
    }

    pub fn format_native(self, native: f32) -> String {
        match self {
            Self::Tempo => {
                if (native - native.round()).abs() < 0.05 {
                    format!("{:.0} BPM", native.round())
                } else {
                    format!("{native:.1} BPM")
                }
            }
            Self::Feel => format!("{:.0}%", native * 100.0),
        }
    }

    pub fn format_normalized(self, norm: f32) -> String {
        self.format_native(self.denormalize(norm))
    }

    pub fn parse_native(self, raw: &str) -> Result<f32> {
        let trimmed = raw.trim();
        ensure!(
            !trimmed.is_empty(),
            "Conductor {} value cannot be empty",
            self.label()
        );
        let lower = trimmed.to_ascii_lowercase();
        let value = match self {
            Self::Tempo => lower
                .strip_suffix("bpm")
                .unwrap_or(&lower)
                .trim()
                .parse::<f32>()
                .with_context(|| format!("Invalid Tempo value '{raw}'"))?,
            Self::Feel => parse_percent_or_unit(trimmed)?,
        };
        self.validate_native(value)?;
        Ok(value)
    }

    pub fn nudge_native(self, current: f32, dir: i8, coarse: bool) -> f32 {
        let (lo, hi) = self.bounds();
        let next = match self {
            Self::Tempo => nudge_quantized(current, dir, 1.0, 1.0, 10.0, coarse),
            Self::Feel => nudge_quantized(current, dir, 100.0, 1.0, 5.0, coarse),
        };
        next.clamp(lo, hi)
    }
}

fn strip_any_suffix<'a>(lower: &'a str, suffixes: &[&str]) -> &'a str {
    for suffix in suffixes {
        if let Some(rest) = lower.strip_suffix(suffix) {
            return rest.trim();
        }
    }
    lower
}

pub(crate) fn parse_midi_or_note(raw: &str) -> Result<f32> {
    let trimmed = raw.trim();
    if let Ok(midi) = trimmed.parse::<u8>() {
        ensure!(midi <= 127, "MIDI note must be within 0..=127");
        Ok(f32::from(midi))
    } else {
        let midi =
            parse_root_midi(trimmed).context("Expected a note name such as C4 or MIDI 0..127")?;
        Ok(f32::from(midi))
    }
}

/// Unified native-value parameter address for `Edit::SetParam`, `Modulation`s,
/// Macros, section values, MIDI Learn, live values, and UI controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParamAddress {
    Rack {
        instrument: u64,
        param: RackParam,
    },
    Zone {
        instrument: u64,
        zone: u16,
        param: ZoneParam,
    },
    Module {
        instrument: u64,
        zone: u16,
        module: u16,
        param: ModuleParam,
    },
    Cable {
        instrument: u64,
        zone: u16,
        cable: u16,
    },
    Channel {
        channel: ChannelRef,
        param: ChannelParam,
    },
    Send {
        channel: ChannelRef,
        target: u64,
    },
    Effect {
        device: u64,
        param: EffectParam,
    },
    Macro {
        index: u8,
    },
    Node {
        node: u64,
        param: NodeParam,
    },
    Lane {
        lane: u64,
        slot: VoiceSlotParam,
    },
    Placement {
        placement: u64,
        slot: VoiceSlotParam,
    },
    Song {
        slot: ConductorSlotParam,
    },
    Section {
        section: u64,
        slot: ConductorSlotParam,
    },
}

impl ParamAddress {
    #[inline]
    pub fn from_instrument(instrument: u64, param: InstrumentParam) -> Self {
        match param {
            InstrumentParam::Rack { param } => Self::Rack { instrument, param },
            InstrumentParam::Zone { zone, param } => Self::Zone {
                instrument,
                zone,
                param,
            },
            InstrumentParam::Module {
                zone,
                module,
                param,
            } => Self::Module {
                instrument,
                zone,
                module,
                param,
            },
            InstrumentParam::Cable { zone, cable } => Self::Cable {
                instrument,
                zone,
                cable,
            },
        }
    }

    #[inline]
    pub fn as_instrument(self) -> Option<(u64, InstrumentParam)> {
        match self {
            Self::Rack { instrument, param } => Some((instrument, InstrumentParam::Rack { param })),
            Self::Zone {
                instrument,
                zone,
                param,
            } => Some((instrument, InstrumentParam::Zone { zone, param })),
            Self::Module {
                instrument,
                zone,
                module,
                param,
            } => Some((
                instrument,
                InstrumentParam::Module {
                    zone,
                    module,
                    param,
                },
            )),
            Self::Cable {
                instrument,
                zone,
                cable,
            } => Some((instrument, InstrumentParam::Cable { zone, cable })),
            Self::Channel { .. }
            | Self::Send { .. }
            | Self::Effect { .. }
            | Self::Macro { .. }
            | Self::Node { .. }
            | Self::Lane { .. }
            | Self::Placement { .. }
            | Self::Song { .. }
            | Self::Section { .. } => None,
        }
    }

    /// Static dispatch class of this address without inspecting macro bindings.
    /// For `ParamAddress::Macro`, call `Project::address_class` so macros bound to
    /// score addresses classify as `AddressClass::Score`.
    #[inline]
    pub fn static_class(self) -> AddressClass {
        match self {
            Self::Rack { .. } | Self::Zone { .. } | Self::Module { .. } | Self::Cable { .. } => {
                if self.is_automatable() {
                    AddressClass::Sound
                } else {
                    AddressClass::Structural
                }
            }
            Self::Channel { .. } | Self::Send { .. } | Self::Effect { .. } | Self::Macro { .. } => {
                AddressClass::Sound
            }
            Self::Node { .. }
            | Self::Lane { .. }
            | Self::Placement { .. }
            | Self::Song { .. }
            | Self::Section { .. } => AddressClass::Score,
        }
    }

    /// True for `ParamAddress::Channel { param: ChannelParam::Gain, .. }`.
    /// Direct modulations targeting channel gain multiply with the fader and duck
    /// (`MixerParamTarget::ChannelGainScale`) rather than replacing the fader trim.
    #[inline]
    pub fn is_channel_gain(self) -> bool {
        matches!(
            self,
            Self::Channel {
                param: ChannelParam::Gain,
                ..
            }
        )
    }

    /// Whether this parameter can be modulated, bound to Macros, or recorded via MIDI CC/Learn.
    pub fn is_automatable(self) -> bool {
        match self.as_instrument() {
            Some((_, p)) => p.is_automatable(),
            None => true,
        }
    }

    /// Short human-readable parameter name without parent entity prefix.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Rack { param, .. } => param.label(),
            Self::Zone { param, .. } => param.label(),
            Self::Module { param, .. } => param.label(),
            Self::Cable { .. } => "Cable Amount",
            Self::Channel { param, .. } => param.label(),
            Self::Send { .. } => "Send",
            Self::Effect { param, .. } => param.label(),
            Self::Macro { .. } => "Macro",
            Self::Node { param, .. } => param.label(),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => slot.label(),
            Self::Song { slot } | Self::Section { slot, .. } => slot.label(),
        }
    }

    /// True when this parameter quantizes to discrete integer/choice/boolean/division steps.
    pub fn is_discrete(self) -> bool {
        match self {
            Self::Rack { .. } => false,
            Self::Zone { param, .. } => param.is_discrete(),
            Self::Module { param, .. } => param.is_discrete(),
            Self::Cable { .. }
            | Self::Channel { .. }
            | Self::Send { .. }
            | Self::Macro { .. }
            | Self::Song { .. }
            | Self::Section { .. } => false,
            Self::Effect { param, .. } => param.is_discrete(),
            Self::Node { param, .. } => param.is_integer(),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => slot.is_integer(),
        }
    }

    /// True when this parameter's domain is sample-frame-indexed (`SampleStart`, `SampleEnd`, `LoopStart`, `LoopEnd`).
    pub fn is_frame_based(self) -> bool {
        matches!(self, Self::Module { param, .. } if param.is_frame_based())
    }

    /// True when this parameter's domain is symmetric around `0.0` (`norm == 0.5`),
    /// such as stereo pan, bipolar cable attenuverter, transpose, fine tune, asymmetry, or EQ band gain.
    pub fn is_bipolar(self) -> bool {
        let is_sym = |(lo, hi): (f32, f32)| lo < 0.0 && (lo + hi).abs() < 1e-4;
        match self {
            Self::Rack { param, .. } => is_sym(param.range()),
            Self::Zone { param, .. } => is_sym(param.range()),
            Self::Module { param, .. } => !param.is_frame_based() && is_sym(param.range()),
            Self::Cable { .. } => true,
            Self::Channel { param, .. } => matches!(param, ChannelParam::Pan),
            Self::Send { .. } | Self::Macro { .. } => false,
            Self::Effect { param, .. } => !param.is_discrete() && is_sym(param.range()),
            Self::Node { param, .. } => is_sym(param.bounds()),
            Self::Lane { slot, .. } | Self::Placement { slot, .. } => is_sym(slot.bounds()),
            Self::Song { slot } | Self::Section { slot, .. } => is_sym(slot.bounds()),
        }
    }
}

crate::define_choice_enum! {
    /// Interpolation mode for `Values` nodes and compiled automation/modulation lanes:
    /// `Hold` latches each breakpoint until the next; `Ramp` interpolates linearly in
    /// normalized space across audio control blocks.
    #[derive(Default)]
    pub enum ValueMode {
        #[default]
        Hold => ("hold", "HOLD"),
        Ramp => ("ramp", "RAMP"),
    }
}

impl ValueMode {
    pub fn toggle(self) -> Self {
        self.cycle(1)
    }
}

pub use crate::dsp::{db_to_lin, lin_to_db, log_to_norm, norm_to_log};

pub fn format_pan(pan: f32) -> String {
    if pan.abs() < 0.02 {
        "Center".into()
    } else if pan < 0.0 {
        format!("L{:.0}", -pan * 100.0)
    } else {
        format!("R{:.0}", pan * 100.0)
    }
}

/// Parse a stereo pan value (`-1.0..=1.0`) from center, L/R, percentage, or decimal text.
pub fn parse_pan(raw: &str) -> Result<f32> {
    const ERR: &str = "Pan must be within -1.0..1.0, -100%..100%, or L100..C..R100";
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "{ERR}");
    let lower = trimmed.to_ascii_lowercase();
    let v = if matches!(lower.as_str(), "c" | "center") {
        0.0
    } else if let Some(rest) = lower.strip_prefix('l') {
        let num = rest.trim().strip_suffix('%').unwrap_or(rest.trim()).trim();
        let mag: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
        ensure!(mag.is_finite() && (0.0..=100.0).contains(&mag), "{ERR}");
        -(mag / 100.0)
    } else if let Some(rest) = lower.strip_prefix('r') {
        let num = rest.trim().strip_suffix('%').unwrap_or(rest.trim()).trim();
        let mag: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
        ensure!(mag.is_finite() && (0.0..=100.0).contains(&mag), "{ERR}");
        mag / 100.0
    } else if let Some(pct) = trimmed.strip_suffix('%') {
        pct.trim().parse::<f32>().map_err(|_| anyhow!("{ERR}"))? / 100.0
    } else {
        trimmed.parse::<f32>().map_err(|_| anyhow!("{ERR}"))?
    };
    ensure!(v.is_finite() && (-1.0..=1.0).contains(&v), "{ERR}");
    Ok(if v == 0.0 { 0.0 } else { v })
}

/// Parse a native channel strip gain (`0.0..=MAX_CHANNEL_GAIN`) from decibels (bare or `dB`)
/// or linear percentage (`0%..200%`).
pub fn parse_channel_gain(raw: &str) -> Result<f32> {
    const ERR: &str = "Channel gain must be within -inf..+6.0 dB (or 0%..200%)";
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "{ERR}");
    if let Some(pct) = trimmed.strip_suffix('%') {
        let n: f32 = pct.trim().parse().map_err(|_| anyhow!("{ERR}"))?;
        let lin = n / 100.0;
        ensure!(
            n.is_finite() && lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
            "{ERR}"
        );
        return Ok(if lin == 0.0 { 0.0 } else { lin });
    }
    let lower = trimmed.to_ascii_lowercase();
    let num = lower.strip_suffix("db").unwrap_or(&lower).trim();
    if num == "-inf" {
        return Ok(0.0);
    }
    let db: f32 = num.parse().map_err(|_| anyhow!("{ERR}"))?;
    ensure!(db.is_finite() && db <= MAX_CHANNEL_GAIN_CEILING_DB, "{ERR}");
    let lin = if db == 0.0 { 1.0 } else { db_to_lin(db) };
    ensure!(
        lin.is_finite() && (0.0..=MAX_CHANNEL_GAIN).contains(&lin),
        "{ERR}"
    );
    Ok(if lin == 0.0 { 0.0 } else { lin })
}

pub fn format_hz(hz: f32) -> String {
    let abs = hz.abs();
    if abs >= 999.5 {
        format!("{:.2} kHz", hz / 1_000.0)
    } else if abs < 9.995 {
        format!("{hz:.2} Hz")
    } else if abs < 99.95 && (hz - hz.round()).abs() >= 0.05 {
        format!("{hz:.1} Hz")
    } else {
        format!("{hz:.0} Hz")
    }
}

pub fn format_db(v: f32) -> String {
    if v.abs() < 0.05 {
        "0.0 dB".into()
    } else {
        format!("{v:+.1} dB")
    }
}

pub fn format_ms(v: f32) -> String {
    if v >= 1_000.0 {
        format!("{:.2} s", v / 1_000.0)
    } else {
        format!("{v:.1} ms")
    }
}

pub fn parse_db(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = lower
        .strip_suffix("db")
        .unwrap_or(&lower)
        .trim()
        .parse::<f32>()
        .with_context(|| format!("Invalid dB value '{raw}'"))?;
    ensure!(val.is_finite(), "Invalid dB value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

pub fn parse_hz(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = if let Some(v) = lower.strip_suffix("khz") {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid Hz value '{raw}'"))?
            * 1000.0
    } else {
        lower
            .strip_suffix("hz")
            .unwrap_or(&lower)
            .trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid Hz value '{raw}'"))?
    };
    ensure!(val.is_finite(), "Invalid Hz value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

pub fn parse_ms(raw: &str) -> Result<f32> {
    let lower = raw.trim().to_ascii_lowercase();
    let val = if let Some(v) = lower.strip_suffix("ms") {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
    } else if let Some(v) = lower.strip_suffix('s') {
        v.trim()
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
            * 1000.0
    } else {
        lower
            .parse::<f32>()
            .with_context(|| format!("Invalid ms value '{raw}'"))?
    };
    ensure!(val.is_finite(), "Invalid ms value '{raw}'");
    Ok(if val == 0.0 { 0.0 } else { val })
}

/// Parse a percentage or unit-decimal scalar for `0%..100%` fields (`40`, `40%`, or `0.4` → `0.40`).
///
/// - Explicit `%` suffix: `0%..=100%` scaled to `0.0..=1.0` (e.g. `40%` → `0.40`, `12.5%` → `0.125`).
/// - Unit decimals containing a decimal point in `0.0..=1.0`: kept as-is (e.g. `0.4` → `0.40`, `1.0` → `1.0`).
/// - Bare percentages `0..=100`: scaled to `0.0..=1.0` (e.g. `0` → `0.0`, `1` → `0.01`, `40` → `0.40`, `100` → `1.0`, `12.5` → `0.125`).
pub fn parse_percent(raw: &str) -> Result<f32> {
    const MSG: &str = "Value must be 0%..100% (e.g. 40, 40%, or 0.4)";
    let trimmed = raw.trim();
    let normalized = if let Some(percent) = trimmed.strip_suffix('%') {
        let value = percent.trim().parse::<f32>().context(MSG)?;
        ensure!(value.is_finite() && (0.0..=100.0).contains(&value), "{MSG}");
        value / 100.0
    } else {
        let value = trimmed.parse::<f32>().context(MSG)?;
        ensure!(value.is_finite() && (0.0..=100.0).contains(&value), "{MSG}");
        if trimmed.contains('.') && value <= 1.0 {
            value
        } else {
            value / 100.0
        }
    };
    Ok(if normalized == 0.0 { 0.0 } else { normalized })
}

/// Parse a signed or extended-range percentage / unit-decimal ratio (`40`, `40%`, `0.4`, `150%`,
/// `150`, `1.5`, `-50`, `-50%`, `-0.5`).
///
/// - Explicit `%` suffix: always divides by `100.0`.
/// - Decimals with `.` and `|v| <= 2.0`: kept in unit space (`0.4` → `0.4`, `1.5` → `1.5`, `-0.5` → `-0.5`).
/// - Bare percentages (integers or `|v| > 2.0`, e.g. `40`, `100`, `12.5`, `-50`, `150`): divides by `100.0`.
pub fn parse_percent_or_unit(raw: &str) -> Result<f32> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let v = if let Some(pct) = lower.strip_suffix('%') {
        pct.trim().parse::<f32>()? / 100.0
    } else {
        let parsed = lower.parse::<f32>()?;
        if trimmed.contains('.') && parsed.abs() <= 2.0 {
            parsed
        } else if !trimmed.contains('.') && parsed == 0.0 {
            0.0
        } else {
            parsed / 100.0
        }
    };
    ensure!(v.is_finite(), "Value must be finite");
    Ok(if v == 0.0 { 0.0 } else { v })
}

/// Format a numeric choice index as the matching [`ChoiceEnum`] variant label.
#[inline]
pub(crate) fn format_choice_index<T: ChoiceEnum>(value: f32) -> &'static str {
    T::from_index(value.round().max(0.0) as usize).label()
}

/// Parse a [`ChoiceEnum`] token into its `f32` discriminant index.
#[inline]
pub(crate) fn parse_choice_index<T: ChoiceEnum>(raw: &str, err: &'static str) -> Result<f32> {
    T::parse(raw).map(|m| m.to_index() as f32).context(err)
}

/// Snap `current` onto a `1/scale` grid and step by `fine_units` or `coarse_units` grid cells.
#[inline]
pub(crate) fn nudge_quantized(
    current: f32,
    dir: i8,
    scale: f32,
    fine_units: f32,
    coarse_units: f32,
    coarse: bool,
) -> f32 {
    let step = if coarse { coarse_units } else { fine_units };
    ((current * scale).round() + f32::from(dir) * step) / scale
}

/// Step a positive log-domain parameter multiplicatively by `fine_factor` or `coarse_factor`.
#[inline]
pub(crate) fn nudge_log(
    current: f32,
    dir: i8,
    fine_factor: f32,
    coarse_factor: f32,
    coarse: bool,
) -> f32 {
    let factor = if coarse { coarse_factor } else { fine_factor };
    if dir >= 0 {
        current * factor
    } else {
        current / factor
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_for_rack_resolves_explicit_paths_cables_pins_and_shorthand() {
        let synth = RackPatch::default_synth();
        let acid = RackPatch::acid_303();
        let sampler = RackPatch::default_sampler();

        // 1. Unambiguous single-zone shorthand resolves cleanly.
        assert_eq!(
            InstrumentParam::parse_for_rack("cutoff", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("res", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Resonance
            })
        );
        // `decay` resolves to Amp Env (#4) via PanelPin / lifetime_envs.
        assert_eq!(
            InstrumentParam::parse_for_rack("decay", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 4,
                param: ModuleParam::Decay
            })
        );
        // Curated cable pin label (`env_mod`) resolves straight to cable #5!
        assert_eq!(
            InstrumentParam::parse_for_rack("env_mod", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        // Explicit cable ref (`c5`, `z1.c5`, `z1.cable.5`) resolves cleanly.
        assert_eq!(
            InstrumentParam::parse_for_rack("c5", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("z1.cable.5", &acid, true),
            Some(InstrumentParam::Cable { zone: 1, cable: 5 })
        );
        // Explicit 2-part `<module>.<param>` and 3-part `<zone>.<module>.<param>`.
        assert_eq!(
            InstrumentParam::parse_for_rack("filter_env.decay", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Decay
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("z1.filter.cutoff", &synth, true),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("rack.cutoff", &synth, true),
            Some(InstrumentParam::Rack {
                param: RackParam::Cutoff
            })
        );

        // 2. Non-automatable structural parameters are rejected when `require_automatable = true`,
        //    and accepted when `require_automatable = false`.
        assert_eq!(
            InstrumentParam::parse_for_rack("voice_mode", &synth, true),
            None
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("voice_mode", &synth, false),
            Some(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::VoiceMode
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("sampler.loop_mode", &sampler, true),
            None
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("sampler.loop_mode", &sampler, false),
            Some(InstrumentParam::Module {
                zone: 1,
                module: 1,
                param: ModuleParam::LoopMode
            })
        );

        // 3. ParamAddress roundtrip & automatability parity.
        let addr = ParamAddress::from_instrument(7, InstrumentParam::Cable { zone: 1, cable: 5 });
        assert_eq!(
            addr.as_instrument(),
            Some((7, InstrumentParam::Cable { zone: 1, cable: 5 }))
        );
        assert!(addr.is_automatable());
        assert!(!ParamAddress::Zone {
            instrument: 7,
            zone: 1,
            param: ZoneParam::VoiceMode,
        }
        .is_automatable());
    }

    #[test]
    fn parse_channel_gain_accepts_db_percent_and_rejects_out_of_range() {
        assert_eq!(parse_channel_gain("-inf").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("-infdb").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("-INF dB").unwrap(), 0.0);
        assert_eq!(parse_channel_gain("0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("0.0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("+0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("-0.0").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("0dB").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("+0.0 dB").unwrap(), 1.0);
        assert_eq!(parse_channel_gain("-0.0 dB").unwrap(), 1.0);
        assert!((parse_channel_gain("-3").unwrap() - db_to_lin(-3.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-6").unwrap() - db_to_lin(-6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-60").unwrap() - 0.001).abs() < 1e-6);
        assert!((parse_channel_gain("+3.5").unwrap() - db_to_lin(3.5)).abs() < 1e-6);
        assert!((parse_channel_gain("+6").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("6.0").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("+6dB").unwrap() - db_to_lin(6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("+6.02 dB").unwrap() - db_to_lin(6.02)).abs() < 1e-6);
        assert!((parse_channel_gain("+6.0206 dB").unwrap() - MAX_CHANNEL_GAIN).abs() < 1e-6);
        assert!((parse_channel_gain("+3.5 dB").unwrap() - db_to_lin(3.5)).abs() < 1e-6);
        assert!((parse_channel_gain("-6dB").unwrap() - db_to_lin(-6.0)).abs() < 1e-6);
        assert!((parse_channel_gain("-60 dB").unwrap() - 0.001).abs() < 1e-6);
        assert_eq!(parse_channel_gain("0%").unwrap(), 0.0);
        assert!((parse_channel_gain("50%").unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(parse_channel_gain("100%").unwrap(), 1.0);
        assert!((parse_channel_gain("150%").unwrap() - 1.5).abs() < 1e-6);
        assert_eq!(parse_channel_gain("200%").unwrap(), 2.0);

        for bad in [
            "", "abc", "db", "6.021", "+6.1", "+6.1dB", "+6.5 dB", "+7", "+7dB", "-5%", "201%",
            "NaN", "inf", "+inf", "inf dB", "NaN dB", "NaN%", "-inf%",
        ] {
            let err = parse_channel_gain(bad).unwrap_err().to_string();
            assert!(
                err.contains("-inf..+6.0 dB"),
                "expected clear range error for '{bad}', got: {err}"
            );
        }
    }

    #[test]
    fn parse_pan_accepts_center_lr_percent_and_decimal_and_rejects_invalid() {
        assert_eq!(parse_pan("C").unwrap(), 0.0);
        assert_eq!(parse_pan("center").unwrap(), 0.0);
        assert_eq!(parse_pan("CENTER").unwrap(), 0.0);
        assert_eq!(parse_pan("L0").unwrap(), 0.0);
        assert_eq!(parse_pan("R0%").unwrap(), 0.0);
        assert_eq!(parse_pan("0").unwrap(), 0.0);
        assert_eq!(parse_pan("-0.0").unwrap(), 0.0);
        assert!((parse_pan("L50").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("R50").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_pan("l25%").unwrap() + 0.25).abs() < 1e-6);
        assert!((parse_pan("R100%").unwrap() - 1.0).abs() < 1e-6);
        assert!((parse_pan("-0.5").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("+0.5").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_pan("-50%").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("+75%").unwrap() - 0.75).abs() < 1e-6);

        for bad in [
            "", "abc", "1.5", "-1.1", "105%", "-101%", "L150", "R120%", "L-10", "R-5", "NaN",
            "inf", "-inf", "LNaN", "Rinf",
        ] {
            assert!(
                parse_pan(bad).is_err(),
                "expected parse_pan to reject '{bad}'"
            );
        }
    }

    #[test]
    fn choice_enum_contract_covers_slug_label_aliases_clamping_and_wrapping_cycle() {
        fn assert_choice_contract<T: ChoiceEnum + std::fmt::Debug>() {
            let n = T::ALL.len();
            assert!(n > 0);
            for (i, &v) in T::ALL.iter().enumerate() {
                assert_eq!(v.to_index(), i);
                assert_eq!(T::from_index(i), v);
                assert_eq!(T::parse(v.slug()), Some(v));
                assert_eq!(T::parse(&v.slug().to_ascii_uppercase()), Some(v));
                assert_eq!(T::parse(v.label()), Some(v));
                assert_eq!(v.cycle(n as i32), v);
                assert_eq!(v.cycle(-(n as i32)), v);
                assert_eq!(v.cycle(1).cycle(-1), v);
            }
            // Clamping semantics on out-of-range index.
            assert_eq!(T::from_index(n + 99), T::ALL[n - 1]);
            // Wrapping semantics at boundaries.
            assert_eq!(T::ALL[0].cycle(-1), T::ALL[n - 1]);
            assert_eq!(T::ALL[n - 1].cycle(1), T::ALL[0]);
            assert_eq!(T::parse("___nonexistent_choice___"), None);
        }

        assert_choice_contract::<ValueMode>();
        assert_choice_contract::<NodeParam>();
        assert_choice_contract::<VoiceSlotParam>();
        assert_choice_contract::<ConductorSlotParam>();
        assert_choice_contract::<crate::mixer::ChannelKind>();
        assert_choice_contract::<crate::mixer::ChannelParam>();
        assert_choice_contract::<crate::mixer::DelayMode>();
        assert_choice_contract::<crate::mixer::DriveMode>();
        assert_choice_contract::<crate::mixer::EffectKindTag>();
        assert_choice_contract::<crate::rack::Waveform>();
        assert_choice_contract::<crate::rack::FilterMode>();
        assert_choice_contract::<crate::rack::ResonatorMode>();
        assert_choice_contract::<crate::rack::LfoShape>();
        assert_choice_contract::<crate::rack::VoiceMode>();
        assert_choice_contract::<crate::rack::PitchTracking>();
        assert_choice_contract::<crate::rack::TriggerMode>();
        assert_choice_contract::<crate::rack::NoiseColor>();
        assert_choice_contract::<crate::rack::RackTemplate>();
        assert_choice_contract::<crate::rack::InPort>();
        assert_choice_contract::<crate::rack::OutPort>();
        assert_eq!(ValueMode::Hold.toggle(), ValueMode::Ramp);
        assert_eq!(ValueMode::Ramp.toggle(), ValueMode::Hold);
        assert_eq!(serde_json::to_string(&ValueMode::Hold).unwrap(), "\"hold\"");
        assert_eq!(serde_json::to_string(&ValueMode::Ramp).unwrap(), "\"ramp\"");
        // Verify serde wire format matches slug() on every ChoiceEnum.
        for &mode in crate::rack::FilterMode::ALL {
            assert_eq!(
                serde_json::to_string(&mode).unwrap(),
                format!("\"{}\"", mode.slug())
            );
        }
        for &mode in &crate::mixer::DelayMode::ALL {
            assert_eq!(
                serde_json::to_string(&mode).unwrap(),
                format!("\"{}\"", mode.slug())
            );
        }
        for &mode in &crate::mixer::DriveMode::ALL {
            assert_eq!(
                serde_json::to_string(&mode).unwrap(),
                format!("\"{}\"", mode.slug())
            );
        }
    }

    #[test]
    fn score_param_domains_normalize_format_and_parse_cleanly() {
        for &param in NodeParam::ALL {
            let (lo, hi) = param.bounds();
            assert!((param.normalize(lo) - 0.0).abs() < 1e-6);
            assert!((param.normalize(hi) - 1.0).abs() < 1e-6);
            let mid = param.denormalize(0.5);
            assert!(mid >= lo && mid <= hi);
            assert!(param.validate_native(mid).is_ok());
            assert!(!param.format_native(mid).is_empty());
        }
        assert_eq!(NodeParam::Transpose.parse_native("+12 st").unwrap(), 12.0);
        assert_eq!(NodeParam::Velocity.parse_native("150%").unwrap(), 1.5);
        assert_eq!(NodeParam::SwingAmount.parse_native("20%").unwrap(), 0.2);
        assert_eq!(NodeParam::RatchetCount.parse_native("×4").unwrap(), 4.0);
        assert_eq!(NodeParam::ShiftSteps.parse_native("-8").unwrap(), -8.0);
        assert_eq!(NodeParam::ChanceProb.parse_native("75%").unwrap(), 0.75);
        assert_eq!(NodeParam::ArpRate.parse_native("x2").unwrap(), 2.0);
        assert_eq!(NodeParam::RangeLow.parse_native("C2").unwrap(), 36.0);
        assert_eq!(NodeParam::RangeHigh.parse_native("72").unwrap(), 72.0);
        assert_eq!(
            NodeParam::DegreeOffset.parse_native("-3 deg").unwrap(),
            -3.0
        );
        assert_eq!(NodeParam::NotesVel.parse_native("80%").unwrap(), 0.8);
        assert_eq!(NodeParam::NotesGate.parse_native("1.5 steps").unwrap(), 1.5);
        assert!(NodeParam::SwingAmount.parse_native("60%").is_err());
        assert!(NodeParam::ArpRate.parse_native("5").is_err());

        assert_eq!(
            VoiceSlotParam::Transpose.parse_native("-5 st").unwrap(),
            -5.0
        );
        assert_eq!(VoiceSlotParam::Dynamics.parse_native("80%").unwrap(), 0.8);
        assert_eq!(VoiceSlotParam::Feel.parse_native("18%").unwrap(), 0.18);
        assert_eq!(
            ConductorSlotParam::Tempo.parse_native("128 bpm").unwrap(),
            128.0
        );
        assert_eq!(ConductorSlotParam::Tempo.format_native(128.0), "128 BPM");
        assert_eq!(ConductorSlotParam::Tempo.format_native(124.5), "124.5 BPM");
        assert_eq!(ConductorSlotParam::Feel.parse_native("0%").unwrap(), 0.0);
        assert!(ConductorSlotParam::Tempo.parse_native("350").is_err());

        // ParamAddress classification & multiplicative channel gain helper.
        assert_eq!(
            ParamAddress::Node {
                node: 1,
                param: NodeParam::ArpRate,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamAddress::Lane {
                lane: 2,
                slot: VoiceSlotParam::Dynamics,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamAddress::Song {
                slot: ConductorSlotParam::Tempo,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamAddress::Section {
                section: 3,
                slot: ConductorSlotParam::Feel,
            }
            .static_class(),
            AddressClass::Score
        );
        assert_eq!(
            ParamAddress::Macro { index: 0 }.static_class(),
            AddressClass::Sound
        );
        assert_eq!(
            ParamAddress::Zone {
                instrument: 1,
                zone: 1,
                param: ZoneParam::VoiceMode,
            }
            .static_class(),
            AddressClass::Structural
        );
        let ch_gain = ParamAddress::Channel {
            channel: ChannelRef::Master,
            param: ChannelParam::Gain,
        };
        assert!(ch_gain.is_channel_gain());
        assert!(!ParamAddress::Channel {
            channel: ChannelRef::Master,
            param: ChannelParam::Pan,
        }
        .is_channel_gain());
    }

    #[test]
    fn resolve_control_for_rack_enforces_four_tier_precedence_and_ambiguity() {
        let synth = RackPatch::default_synth();
        let kit = RackPatch::default_kit();

        // Tier 1: matching panel_pins label (case/separator-insensitive).
        assert_eq!(
            resolve_control_for_rack("cutoff", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("env_mod", &synth),
            Ok(InstrumentParam::Cable { zone: 1, cable: 5 })
        );

        // Tier 2: RackParam when no panel_pin shadows it.
        assert_eq!(
            resolve_control_for_rack("cutoff", &kit),
            Ok(InstrumentParam::Rack {
                param: RackParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("tune", &synth),
            Ok(InstrumentParam::Rack {
                param: RackParam::Tune,
            })
        );

        // Tier 3: unique automatable ModuleParam across all zones; >1 returns Ambiguous.
        assert_eq!(
            resolve_control_for_rack("pulse_width", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 1,
                param: ModuleParam::PulseWidth,
            })
        );
        assert_eq!(
            resolve_control_for_rack("hold", &synth),
            Err(ControlResolveError::Ambiguous(vec![
                "Amp Env.hold".into(),
                "Filter Env.hold".into(),
            ]))
        );

        // Tier 4: qualified "ModuleName.param" and "zN.ModuleName.param".
        assert_eq!(
            resolve_control_for_rack("Filter Env.hold", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Hold,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z1.filter_env.decay", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 5,
                param: ModuleParam::Decay,
            })
        );

        // Multi-zone ambiguity resolved with zN prefix.
        let mut two_zone = RackPatch::default_kit();
        two_zone
            .zones
            .push(crate::rack::RackZone::blank_sample(2, "Zone 2"));
        assert!(matches!(
            resolve_control_for_rack("Sampler.coarse", &two_zone),
            Err(ControlResolveError::Ambiguous(ref m)) if m.len() == 2
        ));
        assert_eq!(
            resolve_control_for_rack("z2.Sampler.coarse", &two_zone),
            Ok(InstrumentParam::Module {
                zone: 2,
                module: 1,
                param: ModuleParam::CoarseTune,
            })
        );

        // Structural (non-automatable) and unknown targets return NotFound.
        assert_eq!(
            resolve_control_for_rack("loop_mode", &kit),
            Err(ControlResolveError::NotFound)
        );
        assert_eq!(
            resolve_control_for_rack("nonexistent", &synth),
            Err(ControlResolveError::NotFound)
        );

        // 2-part `<zone>.<zone_param>` (by zone name or `zN`), respecting automatability,
        // alongside `rack.<param>` / `bus.<param>` and module-vs-zone ambiguity.
        let mut kit_rack = RackPatch::default_kit();
        kit_rack.zones[0].name = "BD".into();
        let mut rs_zone = crate::rack::RackZone::blank_sample(9, "RS");
        rs_zone.id = 9;
        kit_rack.zones.push(rs_zone);
        kit_rack
            .zones
            .push(crate::rack::RackZone::blank_sample(3, "Tom Low"));
        kit_rack
            .zones
            .push(crate::rack::RackZone::blank_sample(4, "Tom High"));

        assert_eq!(
            resolve_control_for_rack("RS.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 9,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z9.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 9,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("BD.gain", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Gain,
            })
        );
        assert_eq!(
            resolve_control_for_rack("rack.pan", &kit_rack),
            Ok(InstrumentParam::Rack {
                param: RackParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("bus.gain", &kit_rack),
            Ok(InstrumentParam::Rack {
                param: RackParam::Gain,
            })
        );
        // Non-automatable structural ZoneParam is rejected.
        assert_eq!(
            resolve_control_for_rack("BD.voice_mode", &kit_rack),
            Err(ControlResolveError::NotFound)
        );
        assert_eq!(
            resolve_control_for_rack("z9.legato", &kit_rack),
            Err(ControlResolveError::NotFound)
        );
        // Ambiguous substring across two zones returns Ambiguous with disambiguating `zN` labels.
        assert_eq!(
            resolve_control_for_rack("Tom.pan", &kit_rack),
            Err(ControlResolveError::Ambiguous(vec![
                "z3.pan".into(),
                "z4.pan".into(),
            ]))
        );
        assert_eq!(
            resolve_control_for_rack("Tom Low.pan", &kit_rack),
            Ok(InstrumentParam::Zone {
                zone: 3,
                param: ZoneParam::Pan,
            })
        );
        // Module-vs-zone collision on the same 2-part token returns Ambiguous cleanly.
        let mut colliding = RackPatch::default_synth();
        colliding.zones[0].name = "Out".into();
        assert_eq!(
            resolve_control_for_rack("Out.pan", &colliding),
            Err(ControlResolveError::Ambiguous(vec![
                "Out.pan".into(),
                "z1.pan".into(),
            ]))
        );
        assert_eq!(
            resolve_control_for_rack("z1.pan", &colliding),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Pan,
            })
        );
        assert_eq!(
            resolve_control_for_rack("z1.Out.pan", &colliding),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 6,
                param: ModuleParam::Pan,
            })
        );
    }

    #[test]
    fn rack_path_resolver_parity_cable_formatting_and_non_finite_parser_guards() {
        let synth = RackPatch::default_synth();
        let acid = RackPatch::acid_303();

        // Colon and dot separators resolve identically across parse_for_rack and resolve_control_for_rack.
        assert_eq!(
            resolve_control_for_rack("z1:filter:cutoff", &synth),
            Ok(InstrumentParam::Module {
                zone: 1,
                module: 2,
                param: ModuleParam::Cutoff,
            })
        );
        assert_eq!(
            resolve_control_for_rack("glide", &synth),
            Ok(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Glide,
            })
        );
        assert_eq!(
            InstrumentParam::parse_for_rack("glide", &synth, true),
            Some(InstrumentParam::Zone {
                zone: 1,
                param: ZoneParam::Glide,
            })
        );

        // Cable formatting resolves destination port physical units (`±6.00 oct` for Acid Filter Cv).
        let env_mod = InstrumentParam::Cable { zone: 1, cable: 5 };
        assert_eq!(env_mod.format_normalized(&acid, 1.0, 0), "+6.00 oct");

        // Numeric parsers reject non-finite inputs cleanly.
        for bad in ["nan", "NaN", "inf", "-inf", "+inf", "1e38khz", "1e38s"] {
            assert!(parse_db(bad).is_err(), "parse_db must reject {bad}");
            assert!(parse_hz(bad).is_err(), "parse_hz must reject {bad}");
            assert!(parse_ms(bad).is_err(), "parse_ms must reject {bad}");
        }

        // EffectParam and EffectDevice explicit-groove APIs work independently of process globals.
        let groove = crate::filter_patterns::FilterEnvPreset {
            id: 9,
            name: "09 Acid Pulse".into(),
            category: "Test".into(),
            resolution: 16,
            length: 4,
            smooth_attack: false,
            steps: vec![127, 0, 100, 0],
        };
        let cat = crate::filter_patterns::FilterGrooveCatalog::from_grooves(vec![groove]).unwrap();
        assert_eq!(
            EffectParam::EnvPattern.format_native_with(9.0, &cat),
            "09 Acid Pulse"
        );
        assert_eq!(
            EffectParam::EnvPattern
                .parse_value_native_with("acid pulse", &cat)
                .unwrap(),
            9.0
        );
        assert!(EffectParam::Cutoff.normalize(f32::NAN).is_finite());
        assert!(EffectParam::Cutoff.denormalize(f32::NAN).is_finite());

        // Sub-10 Hz rates preserve 2-decimal precision across all Hz formatters.
        assert_eq!(format_hz(0.35), "0.35 Hz");
        assert_eq!(format_hz(2.6667), "2.67 Hz");
        assert_eq!(format_hz(12.5), "12.5 Hz");
        assert_eq!(format_hz(20.0), "20 Hz");
        assert_eq!(format_hz(840.0), "840 Hz");
        assert_eq!(format_hz(1_430.0), "1.43 kHz");
        assert_eq!(EffectParam::Rate.format_native(0.35), "0.35 Hz");
        assert_eq!(ModuleParam::LfoRate.format_native(0.35, 0), "0.35 Hz");
    }
}
