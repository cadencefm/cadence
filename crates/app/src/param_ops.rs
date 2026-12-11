//! Single source of truth for resolving, parsing, formatting, nudging, and mapping
//! `ParamAddress` and parameter text values across controls, typed actions, MIDI,
//! Macros, Rack zones/modules/cables, score parameters (`Node`, `Lane`, `Song`, `Section`),
//! authoring drafts, and value/step editors.
use super::*;
use cadence_core::filter_patterns::FILTER_ENV_PATTERN_COUNT;
use cadence_core::rack::{module_sample_key, Unit};
use std::collections::HashSet;

/// Minimum and maximum step gate length (in 16th-note steps), composing `cadence_core::music`.
pub(crate) const MIN_STEP_GATE: f32 = cadence_core::music::MIN_GATE_STEPS;
pub(crate) const MAX_STEP_GATE: f32 = cadence_core::music::MAX_GATE_STEPS;

/// Maximum addressable Filter rhythmic envelope groove bank slots (`00..=127`).
pub(crate) const FILTER_BANK_COUNT: usize = FILTER_ENV_PATTERN_COUNT;
pub(crate) const FILTER_BANK_MAX_INDEX: u8 = (FILTER_BANK_COUNT - 1) as u8;

/// Parse a finite millisecond duration (`120`, `120ms`, or `0.12s`).
pub(crate) fn parse_ms(value: &str) -> Result<f32> {
    let n = cadence_core::params::parse_ms(value)?;
    ensure!(f32::is_finite(n), "Time must be finite");
    Ok(n)
}

/// Parse a finite decimal or `%`-scaled scalar (`0.5`, `50%`, `-0.5`, `-50%`).
pub(crate) fn parse_amount(raw: &str) -> Result<f32> {
    let trimmed = raw.trim();
    let value = if let Some(percent) = trimmed.strip_suffix('%') {
        percent.trim().parse::<f32>()? / 100.0
    } else {
        trimmed.parse::<f32>()?
    };
    ensure!(value.is_finite(), "Value must be finite");
    Ok(value)
}

/// Parse a normalized `0.0..=1.0` or `0%..=100%` value (used for velocities, amounts,
/// sends, macro levels, and normalized modulation curves).
pub(crate) fn parse_normalized(raw: &str) -> Result<f32> {
    let value = parse_amount(raw)?;
    ensure!(
        (0.0..=1.0).contains(&value),
        "Value must be within 0..1 or 0%..100%"
    );
    Ok(value)
}

/// Unified percentage/unit-decimal parser (`40`, `40%`, or `0.4` → `0.40`, re-exported from `cadence_core::params`).
pub(crate) use cadence_core::params::parse_percent;

/// Unified pan parser accepting `C`/`center`, `L50`/`R50`/`L50%`/`R50%`,
/// `-0.5`/`+0.5`/`0`, and `-50%`/`+50%` (re-exported from `cadence_core::params`).
pub(crate) use cadence_core::params::parse_pan;

impl App {
    /// Total decoded sample frames for a Sampler module `(rack, zone_id, module_id)`,
    /// or `0` if none/unloaded.
    pub(crate) fn module_sample_frames(&self, rack: Id, zone_id: u16, module_id: u16) -> usize {
        self.rack_sample(module_sample_key(rack, zone_id, module_id))
            .map_or(0, |s| s.frames)
    }

    pub(crate) fn total_frames_for_voice_param(&self, rack: Id, target: InstrumentParam) -> usize {
        match target {
            InstrumentParam::Module { zone, module, .. } => {
                self.module_sample_frames(rack, zone, module)
            }
            _ => 0,
        }
    }

    /// Whether any active `TransformOp::Control` transform reachable from a lane naming
    /// `address`'s Voice Rack resolves to `address`.
    pub(crate) fn param_has_note_control(&self, address: ParamAddress) -> bool {
        let Some((rack_id, voice_param)) = address.as_voice() else {
            return false;
        };
        let project = self.doc.project();
        let Some(patch) = project.voice_rack(rack_id).and_then(Rack::voice_patch) else {
            return false;
        };
        let mut target_lanes: Vec<Id> = project
            .lanes
            .iter()
            .filter(|l| l.rack == rack_id)
            .map(|l| l.id)
            .collect();
        if target_lanes.is_empty() {
            return false;
        }
        target_lanes.sort_unstable();
        let mut pending: Vec<Id> = Vec::new();
        for lane in &project.lanes {
            if lane.rack == rack_id {
                pending.extend(lane.placements.iter().map(|p| p.node));
                pending.extend(lane.launch.iter().map(|l| l.node));
            }
        }
        for item in project.sheet_items() {
            if target_lanes.binary_search(&item.lane()).is_ok() {
                if let Some(place) = item.as_play() {
                    pending.push(place.node);
                }
            }
        }
        let mut seen = HashSet::new();
        while let Some(node_id) = pending.pop() {
            if !seen.insert(node_id) {
                continue;
            }
            let Some(node) = project.node(node_id) else {
                continue;
            };
            match &node.body {
                NodeBody::Apply {
                    op,
                    bypassed,
                    main,
                    side,
                } => {
                    if *bypassed && op.can_bypass() {
                        pending.push(*main);
                        continue;
                    }
                    if let TransformOp::Control { target } = op {
                        if cadence_core::params::resolve_control_for_rack(target, patch).ok()
                            == Some(voice_param)
                        {
                            return true;
                        }
                    }
                    pending.push(*main);
                    if matches!(
                        op,
                        TransformOp::Every { .. } | TransformOp::Concat | TransformOp::Stack
                    ) {
                        pending.extend_from_slice(side);
                    }
                }
                NodeBody::Variation { base, .. } => pending.push(*base),
                _ => {}
            }
        }
        false
    }

    /// Check whether `address` is driven by a Modulation, Section/Instance value, Macro binding,
    /// active live value, or per-note `TransformOp::Control` lock.
    pub(crate) fn param_is_controlled(&self, address: ParamAddress) -> bool {
        self.doc.project().is_driven(address)
            || self.live.live_value(address).is_some()
            || self.param_has_note_control(address)
    }

    /// Read the written native-unit value at any `ParamAddress` (all 12 variants).
    /// Optional inherited slots (`Lane { Feel }`, `Section { Tempo | Feel }`) return `None`
    /// when unset.
    pub fn read_param_native(&self, address: ParamAddress) -> Option<f32> {
        self.doc.project().read_param_native(address)
    }

    /// Effective native starting value for nudging `address`, falling back to inherited song
    /// values on unset optional slots (`Lane { Feel }`, `Section { Tempo | Feel }`) and `0.0`
    /// on unconfigured Macro slots.
    fn effective_base_native(&self, address: ParamAddress) -> Option<f32> {
        if let Some(value) = self.read_param_native(address) {
            return Some(value);
        }
        let project = self.doc.project();
        match address {
            ParamAddress::Lane {
                lane,
                slot: VoiceSlotParam::Feel,
            } => project.lane(lane).map(|_| project.feel.unwrap_or(0.0)),
            ParamAddress::Placement {
                placement,
                slot: VoiceSlotParam::Feel,
            } => project.any_placement(placement).map(|(lane_id, _)| {
                project
                    .lane(lane_id)
                    .and_then(|l| l.voice.feel)
                    .or(project.feel)
                    .unwrap_or(0.0)
            }),
            ParamAddress::Section { section, slot } => {
                project.section(section).map(|_| match slot {
                    ConductorSlotParam::Tempo => project.bpm as f32,
                    ConductorSlotParam::Feel => project.feel.unwrap_or(0.0),
                })
            }
            ParamAddress::Macro { index }
                if usize::from(index) < cadence_core::material::MAX_PROJECT_MACROS =>
            {
                Some(0.0)
            }
            _ => None,
        }
    }

    /// Read any `ParamAddress` in normalized `0.0..=1.0` space (all 13 variants, honoring
    /// decoded sample frame counts for frame-based Sampler parameters).
    pub fn read_param_normalized(&self, address: ParamAddress) -> Option<f32> {
        if let Some((rack_id, ip)) = address.as_voice() {
            let patch = self.voice_patch(rack_id)?;
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            return patch.read_param_normalized(ip, frames);
        }
        if let ParamAddress::Effect { device, param } = address {
            return self.effect(device)?.1.read_normalized(param);
        }
        let native = self.read_param_native(address)?;
        self.doc.project().normalize_param_native(address, native)
    }

    /// Format an effect parameter's native value using this session's loaded `FilterGrooveCatalog`.
    pub(crate) fn format_effect_param_native(&self, param: EffectParam, value: f32) -> String {
        param.format_native_with(value, &self.assets.filter_grooves)
    }

    /// Format a native-unit value for any `ParamAddress` (all 13 variants).
    pub(crate) fn format_param(&self, address: ParamAddress, native: f32) -> String {
        if let Some((rack_id, ip)) = address.as_voice() {
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            if let Some(patch) = self.voice_patch(rack_id) {
                let mut voice = patch.clone();
                if voice.write_param_native(ip, native).is_ok() {
                    if let Some(formatted) = voice.format_param(ip, frames) {
                        return formatted;
                    }
                }
            }
            return match ip {
                InstrumentParam::Rack { param } => param.format_normalized(param.normalize(native)),
                InstrumentParam::Zone { param, .. } => {
                    param.format_normalized(param.normalize(native))
                }
                InstrumentParam::Module { param, .. } => {
                    match param.normalize_with_frames(native, frames) {
                        Some(norm) => param.format_normalized(norm, frames),
                        None => param.format_native(native, frames),
                    }
                }
                InstrumentParam::Cable { .. } => format!("{:+.0}%", native * 100.0),
            };
        }
        match address {
            ParamAddress::Effect { param, .. } => self.format_effect_param_native(param, native),
            ParamAddress::Out { param, .. } => match param {
                OutParam::Gain => cadence_core::dsp::format_gain_db(native),
                OutParam::Pan => cadence_core::params::format_pan(native),
            },
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => {
                format!("{:.0}%", native.clamp(0.0, 1.0) * 100.0)
            }
            ParamAddress::RackMod { param, .. } => match param.normalize_with_frames(native, 0) {
                Some(norm) => param.format_normalized(norm, 0),
                None => param.format_native(native, 0),
            },
            ParamAddress::RackModLink { .. } => {
                format!("{:+.0}%", native.clamp(-1.0, 1.0) * 100.0)
            }
            ParamAddress::Node { param, .. } => param.format_native(native),
            ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                slot.format_native(native)
            }
            ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => {
                slot.format_native(native)
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
    }

    /// Format a normalized `0.0..=1.0` value in native display units for any `ParamAddress`
    /// (all 13 variants).
    pub(crate) fn format_param_normalized_value(&self, address: ParamAddress, norm: f32) -> String {
        let n = norm.clamp(0.0, 1.0);
        if let Some((rack_id, ip)) = address.as_voice() {
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            if let Some(patch) = self.voice_patch(rack_id) {
                return patch.format_param_normalized(ip, n, frames);
            }
            return match ip {
                InstrumentParam::Rack { param } => param.format_normalized(n),
                InstrumentParam::Zone { param, .. } => param.format_normalized(n),
                InstrumentParam::Module { param, .. } => param.format_normalized(n, frames),
                InstrumentParam::Cable { .. } => format!("{:+.0}%", (-2.0 + n * 4.0) * 100.0),
            };
        }
        match address {
            ParamAddress::Effect { param, .. } => {
                self.format_effect_param_native(param, param.denormalize(n))
            }
            ParamAddress::Out { param, .. } => match param {
                OutParam::Gain => cadence_core::dsp::format_gain_db(param.denormalize(n)),
                OutParam::Pan => cadence_core::params::format_pan(param.denormalize(n)),
            },
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => format!("{:.0}%", n * 100.0),
            ParamAddress::RackMod { param, .. } => param.format_normalized(n, 0),
            ParamAddress::RackModLink { .. } => format!(
                "{:+.0}%",
                cadence_core::mixer::RackModLink::denormalize_amount(n) * 100.0
            ),
            ParamAddress::Node { param, .. } => param.format_normalized(n),
            ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                slot.format_normalized(n)
            }
            ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => {
                slot.format_normalized(n)
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
    }

    /// Convert a normalized `0.0..=1.0` value into `(native_value, short_name, formatted_value)`
    /// for any `ParamAddress` (all 13 variants).
    pub(crate) fn resolve_param_normalized_display(
        &self,
        address: ParamAddress,
        norm: f32,
    ) -> Result<(f32, String, String)> {
        let norm = norm.clamp(0.0, 1.0);
        if let Some((rack_id, ip)) = address.as_voice() {
            let rack_obj = self.voice_rack(rack_id).context("Voice Rack missing")?;
            let mut voice = rack_obj
                .voice_patch()
                .context("Rack has no voice patch")?
                .clone();
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            ensure!(
                voice.write_param_normalized(ip, norm, frames),
                "Rack '{}' does not contain parameter target",
                rack_obj.name
            );
            let native = voice
                .read_param_native(ip)
                .context("Rack parameter missing after write")?;
            let val_str = voice
                .format_param(ip, frames)
                .unwrap_or_else(|| voice.format_param_normalized(ip, norm, frames));
            return Ok((native, self.param_label(address), val_str));
        }
        let result = match address {
            ParamAddress::Effect { device, param } => {
                let (_, dev) = self.effect(device).context("Effect missing")?;
                ensure!(dev.supports_param(param), "Effect parameter unsupported");
                let native = param.denormalize(norm);
                let val_str = self.format_effect_param_native(param, native);
                (native, format!("{} {}", dev.name, param.label()), val_str)
            }
            ParamAddress::Out { rack, param } => {
                let rack_name = self.rack_name(rack).to_string();
                let native = param.denormalize(norm);
                let val_str = self.format_param(address, native);
                (native, format!("{rack_name} {}", param.label()), val_str)
            }
            ParamAddress::Send { rack, target } => {
                let src_name = self.rack_name(rack).to_string();
                let dst_name = self.rack_name(RackRef::Rack(target)).to_string();
                (
                    norm,
                    format!("{src_name} -> {dst_name}"),
                    format!("{:.0}%", norm * 100.0),
                )
            }
            ParamAddress::RackMod {
                rack,
                modulator,
                param,
            } => {
                let r = self.rack_ref(rack).context("Rack missing")?;
                let mut kind = r
                    .modulator(modulator)
                    .context("Rack modulator missing")?
                    .kind;
                ensure!(
                    kind.write_normalized(param, norm),
                    "Rack modulator does not support parameter {}",
                    param.label()
                );
                let native = kind
                    .read_native(param)
                    .context("Rack modulator parameter missing after write")?;
                let val_str = param.format_normalized(norm, 0);
                (native, self.param_label(address), val_str)
            }
            ParamAddress::RackModLink { rack, link } => {
                let r = self.rack_ref(rack).context("Rack missing")?;
                ensure!(r.mod_link(link).is_some(), "Rack modulation link missing");
                let native = cadence_core::mixer::RackModLink::denormalize_amount(norm);
                (
                    native,
                    self.param_label(address),
                    format!("{:+.0}%", native * 100.0),
                )
            }
            ParamAddress::Macro { index } => {
                ensure!(
                    usize::from(index) < cadence_core::material::MAX_PROJECT_MACROS,
                    "Macro index {} exceeds 0..{}",
                    index,
                    cadence_core::material::MAX_PROJECT_MACROS
                );
                (
                    norm,
                    self.param_label(address),
                    format!("{:.0}%", norm * 100.0),
                )
            }
            ParamAddress::Node { node, param } => {
                let target = self.node(node).context("Node missing")?;
                ensure!(
                    target.body.supported_params().contains(&param),
                    "Node '{}' does not support parameter {}",
                    target.display_name(),
                    param.label()
                );
                let native = param.denormalize(norm);
                (
                    native,
                    self.param_label(address),
                    param.format_native(native),
                )
            }
            ParamAddress::Lane { lane, slot } => {
                ensure!(self.lane(lane).is_some(), "Lane missing");
                let native = slot.denormalize(norm);
                (
                    native,
                    self.param_label(address),
                    slot.format_native(native),
                )
            }
            ParamAddress::Placement { placement, slot } => {
                ensure!(
                    self.doc.project().any_placement(placement).is_some(),
                    "Placement missing"
                );
                let native = slot.denormalize(norm);
                (
                    native,
                    self.param_label(address),
                    slot.format_native(native),
                )
            }
            ParamAddress::Song { slot } => {
                let native = slot.denormalize(norm);
                (
                    native,
                    self.param_label(address),
                    slot.format_native(native),
                )
            }
            ParamAddress::Section { section, slot } => {
                ensure!(
                    self.doc.project().section(section).is_some(),
                    "Section missing"
                );
                let native = slot.denormalize(norm);
                (
                    native,
                    self.param_label(address),
                    slot.format_native(native),
                )
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        };
        Ok(result)
    }

    /// Short uppercase category badge for any `ParamAddress` (all 13 variants).
    pub(crate) const fn param_badge(address: ParamAddress) -> &'static str {
        match address {
            ParamAddress::Rack { .. } => "RACK",
            ParamAddress::Zone { .. } => "ZONE",
            ParamAddress::Module { .. } => "MOD",
            ParamAddress::Cable { .. } => "CABLE",
            ParamAddress::Effect { .. } => "FX",
            ParamAddress::Out { .. } => "OUT",
            ParamAddress::Send { .. } => "SEND",
            ParamAddress::RackMod { .. } => "MOD",
            ParamAddress::RackModLink { .. } => "LINK",
            ParamAddress::Macro { .. } => "MACRO",
            ParamAddress::Node { .. } => "NODE",
            ParamAddress::Lane { .. } => "LANE",
            ParamAddress::Placement { .. } => "PL",
            ParamAddress::Song { .. } => "SONG",
            ParamAddress::Section { .. } => "SEC",
        }
    }

    /// Human-readable target label for any `ParamAddress` (all 13 variants).
    pub fn param_label(&self, address: ParamAddress) -> String {
        match address {
            ParamAddress::Rack { rack, param } => {
                let name = self
                    .rack(rack)
                    .map_or_else(|| format!("Rack #{rack}"), |r| r.name.clone());
                format!("{name} · {}", param.label())
            }
            ParamAddress::Zone { rack, zone, param } => {
                let r = self.rack(rack);
                let rack_name = r.map_or_else(|| format!("Rack #{rack}"), |r| r.name.clone());
                let z_name = r
                    .and_then(Rack::voice_patch)
                    .and_then(|p| p.zone(zone))
                    .map_or_else(|| format!("z{zone}"), |z| z.name.clone());
                format!("{rack_name}.{z_name} · {}", param.label())
            }
            ParamAddress::Module {
                rack,
                zone,
                module,
                param,
            } => {
                let r = self.rack(rack);
                let rack_name = r.map_or_else(|| format!("Rack #{rack}"), |r| r.name.clone());
                let patch = r.and_then(Rack::voice_patch);
                let z = patch.and_then(|p| p.zone(zone));
                let m_name = z
                    .and_then(|z| z.module(module))
                    .map_or_else(|| format!("m{module}"), |m| m.name.clone());
                let multi_zone = patch.is_some_and(|p| p.zones.len() > 1);
                if multi_zone {
                    let z_name = z.map_or_else(|| format!("z{zone}"), |z| z.name.clone());
                    format!("{rack_name}.{z_name}.{m_name} · {}", param.label())
                } else {
                    format!("{rack_name} · {m_name} {}", param.label())
                }
            }
            ParamAddress::Cable { rack, zone, cable } => {
                let r = self.rack(rack);
                let rack_name = r.map_or_else(|| format!("Rack #{rack}"), |r| r.name.clone());
                let detail = r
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
                    .unwrap_or_else(|| format!("c{cable}"));
                format!("{rack_name} · {detail}")
            }
            ParamAddress::Effect { device, param } => {
                let name = self
                    .effect(device)
                    .map_or_else(|| format!("FX #{device}"), |(_, d)| d.name.clone());
                format!("{name} · {}", param.label())
            }
            ParamAddress::Out { rack, param } => {
                format!("{} · {}", self.rack_name(rack), param.label())
            }
            ParamAddress::Send { rack, target } => format!(
                "{} → {}",
                self.rack_name(rack),
                self.rack_name(RackRef::Rack(target))
            ),
            ParamAddress::RackMod {
                rack,
                modulator,
                param,
            } => {
                let m_name = self
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
                format!("{} · {m_name} {}", self.rack_name(rack), param.label())
            }
            ParamAddress::RackModLink { rack, link } => {
                let detail = self
                    .rack_ref(rack)
                    .and_then(|r| {
                        let l = r.mod_link(link)?;
                        let m_name = r
                            .modulator(l.from_mod)
                            .map_or_else(|| format!("Mod #{}", l.from_mod), |m| m.name.clone());
                        Some(format!(
                            "{m_name} → {}",
                            crate::links_ui::format_rack_mod_target(self.project(), rack, l.target)
                        ))
                    })
                    .unwrap_or_else(|| format!("Link #{link}"));
                format!("{} · {detail}", self.rack_name(rack))
            }
            ParamAddress::Macro { index } => {
                let num = usize::from(index) + 1;
                match self.doc.project().macro_control(index) {
                    Some(mac) => format!("M{num} {}", mac.name),
                    None => format!("M{num}"),
                }
            }
            ParamAddress::Node { node, param } => {
                let name = self
                    .node(node)
                    .map_or_else(|| format!("Node #{node}"), |n| n.display_name());
                format!("{name} · {}", param.label())
            }
            ParamAddress::Lane { lane, slot } => {
                let name = self
                    .lane(lane)
                    .map_or_else(|| format!("Lane #{lane}"), |l| l.name.clone());
                format!("{name} · {}", slot.label())
            }
            ParamAddress::Placement { placement, slot } => {
                let name = self.doc.project().any_placement(placement).map_or_else(
                    || format!("Placement #{placement}"),
                    |(_, pl)| format!("{} #{placement}", self.node_name(pl.node)),
                );
                format!("{name} · {}", slot.label())
            }
            ParamAddress::Song { slot } => format!("Song · {}", slot.label()),
            ParamAddress::Section { section, slot } => {
                let name = self
                    .doc
                    .project()
                    .section(section)
                    .map_or_else(|| format!("Section #{section}"), |s| s.name.clone());
                format!("{name} · {}", slot.label())
            }
        }
    }

    /// Resolve `(target_kind, human_readable_label)` for any `ParamAddress` (all 12 variants).
    pub(crate) fn format_macro_target(
        &self,
        address: ParamAddress,
    ) -> (view::MacroTargetKind, String) {
        use view::MacroTargetKind;
        let kind = match address {
            ParamAddress::Rack { .. } => MacroTargetKind::Rack,
            ParamAddress::Zone { .. } => MacroTargetKind::Zone,
            ParamAddress::Module { .. } => MacroTargetKind::Module,
            ParamAddress::Cable { .. } => MacroTargetKind::Cable,
            ParamAddress::Effect { .. } => MacroTargetKind::Effect,
            ParamAddress::Out { .. } => MacroTargetKind::Out,
            ParamAddress::Send { .. } => MacroTargetKind::Send,
            ParamAddress::RackMod { .. } => MacroTargetKind::Module,
            ParamAddress::RackModLink { .. } => MacroTargetKind::Cable,
            ParamAddress::Macro { .. } => MacroTargetKind::Macro,
            ParamAddress::Node { .. } => MacroTargetKind::Node,
            ParamAddress::Lane { .. } => MacroTargetKind::Lane,
            ParamAddress::Placement { .. } => MacroTargetKind::Placement,
            ParamAddress::Song { .. } => MacroTargetKind::Song,
            ParamAddress::Section { .. } => MacroTargetKind::Section,
        };
        (kind, self.param_label(address))
    }

    /// Human-readable status description after setting `address` to native `value`
    /// (all 13 variants).
    pub(crate) fn describe_param(&self, address: ParamAddress, value: f32) -> String {
        if let Some((rack_id, ip)) = address.as_voice() {
            if self.voice_rack(rack_id).is_some() {
                let formatted = self.format_param(address, value);
                let label = self.param_label(address);
                return format!("{label} → {formatted}");
            }
            return format!("{ip:?} → {value:.2}");
        }
        match address {
            ParamAddress::Out { rack, param } => {
                format!(
                    "{} {} → {}",
                    self.rack_name(rack),
                    param.label(),
                    self.format_param(address, value)
                )
            }
            ParamAddress::Send { rack, target } => format!(
                "{} send → {} {:.0}%",
                self.rack_name(rack),
                self.rack_name(RackRef::Rack(target)),
                value.clamp(0.0, 1.0) * 100.0
            ),
            ParamAddress::Effect { param, .. } => {
                format!(
                    "{} → {}",
                    param.label(),
                    self.format_effect_param_native(param, value)
                )
            }
            ParamAddress::RackMod { .. }
            | ParamAddress::RackModLink { .. }
            | ParamAddress::Macro { .. }
            | ParamAddress::Node { .. }
            | ParamAddress::Lane { .. }
            | ParamAddress::Placement { .. }
            | ParamAddress::Song { .. }
            | ParamAddress::Section { .. } => {
                format!(
                    "{} → {}",
                    self.param_label(address),
                    self.format_param(address, value)
                )
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
    }

    /// Parse native text input for any `ParamAddress`, honoring unified pan, cable, `%`,
    /// note-name, and score-parameter forms across all 13 variants.
    pub(crate) fn parse_param_native(&self, address: ParamAddress, raw: &str) -> Result<f32> {
        if let Some((rack_id, ip)) = address.as_voice() {
            if let Some(patch) = self.voice_patch(rack_id) {
                return patch.parse_param_value_native(ip, raw);
            }
            return match ip {
                InstrumentParam::Rack { param } => param.parse_value_native(raw),
                InstrumentParam::Zone { param, .. } => param.parse_value_native(raw),
                InstrumentParam::Module { param, .. } => param.parse_value_native(raw),
                InstrumentParam::Cable { .. } => bail!("Voice Rack #{rack_id} not found"),
            };
        }
        match address {
            ParamAddress::Effect { param, .. } => {
                param.parse_value_native_with(raw, &self.assets.filter_grooves)
            }
            ParamAddress::Out {
                param: OutParam::Gain,
                ..
            } => cadence_core::params::parse_channel_gain(raw),
            ParamAddress::Out {
                param: OutParam::Pan,
                ..
            } => parse_pan(raw),
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => parse_percent(raw),
            ParamAddress::RackMod { param, .. } => param.parse_value_native(raw),
            ParamAddress::RackModLink { .. } => cadence_core::mixer::RackModLink::parse_amount(raw),
            ParamAddress::Node { param, .. } => param.parse_native(raw),
            ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                slot.parse_native(raw)
            }
            ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => {
                slot.parse_native(raw)
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
    }

    /// Human-readable accepted units hint for unified `ValueInput` exact entry
    /// across all 12 `ParamAddress` variants.
    pub(crate) fn param_units_hint(&self, address: ParamAddress) -> &'static str {
        match address {
            ParamAddress::Rack { param, .. } => match param {
                RackParam::Gain => "dB (-24dB..+12dB)",
                RackParam::Pan => "L50 / C / R50, -1..+1, or -100%..+100%",
                RackParam::Tune => "semitones (-24..+24)",
                RackParam::Cutoff => "Hz or kHz (e.g. 1200hz, 1.8khz)",
                RackParam::Resonance => "0..0.92 or 0%..92%",
            },
            ParamAddress::Zone { param, .. } => match param {
                ZoneParam::Gain => "dB (-36dB..+12dB)",
                ZoneParam::Pan => "L50 / C / R50, -1..+1, or -100%..+100%",
                ZoneParam::Glide => "ms or s (e.g. 40ms, 0.2s)",
                ZoneParam::RootMidi => "MIDI 0–127 or note name (e.g. C3, F#4)",
                ZoneParam::VoiceMode
                | ZoneParam::Legato
                | ZoneParam::PitchTracking
                | ZoneParam::PhaseReset => "named mode or on/off",
            },
            ParamAddress::Module { param, .. } | ParamAddress::RackMod { param, .. } => {
                match param.unit() {
                    Unit::Hz => "Hz or kHz (e.g. 1200hz, 1.8khz)",
                    Unit::Ms => "ms or s (e.g. 25ms, 0.4s)",
                    Unit::Db => "dB (e.g. -6db, +3db, 0db)",
                    Unit::Pan => "L50 / C / R50, -1..+1, or -100%..+100%",
                    Unit::Semitones => "semitones (e.g. -12, +7)",
                    Unit::Cents => "cents (e.g. -12, +7.5)",
                    Unit::Degrees => "degrees (0..360)",
                    Unit::Octaves => "octaves (e.g. +2.0)",
                    Unit::Note => "MIDI 0–127 or note name (e.g. C3, F#4)",
                    Unit::Bits => "bits (2..24)",
                    Unit::Percent => "0..1 or 0%..100%",
                    Unit::BipolarPercent => "-1..+1 or -100%..+100%",
                    Unit::Plain => {
                        if param.is_discrete() {
                            "named mode or index"
                        } else {
                            "numeric value or % (e.g. 0.5, 50%)"
                        }
                    }
                }
            }
            ParamAddress::Cable { rack, zone, cable } => {
                if let Some(port) = self
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .and_then(|z| z.cable(cable))
                    .map(|c| c.to_port)
                {
                    match port {
                        InPort::PitchCv => "semitones (e.g. +12st, -24st, 0)",
                        InPort::In => "0..2 or 0%..200% (e.g. 1.0, 100%)",
                        InPort::Cv => "attenuverter (-200%..+200% or octaves)",
                        InPort::FmIn | InPort::PwCv | InPort::TrigIn => {
                            "depth (-100%..+100% or 0..1)"
                        }
                    }
                } else {
                    "cable attenuverter amount (e.g. 100%, +50%, -0.5)"
                }
            }
            ParamAddress::Effect { param, .. } => match param.unit() {
                cadence_core::mixer::ParameterUnit::SixteenthSteps => {
                    "16th-note steps or fractions (e.g. 3, 1.5, 3/16, 1/8)"
                }
                cadence_core::mixer::ParameterUnit::Ratio => "0..1 or 0%..100% (e.g. 0.5, 50%)",
                cadence_core::mixer::ParameterUnit::BipolarRatio => {
                    "-1..+1 or -100%..+100% (e.g. +25%, -0.5, sym)"
                }
                cadence_core::mixer::ParameterUnit::Seconds => "s or ms (e.g. 2.5s, 400ms)",
                cadence_core::mixer::ParameterUnit::Milliseconds => "ms or s (e.g. 25ms, 0.2s)",
                cadence_core::mixer::ParameterUnit::Hertz => "Hz or kHz (e.g. 1200hz, 1.8khz)",
                cadence_core::mixer::ParameterUnit::Decibels => "dB (e.g. -6db, +3db, 0db)",
                cadence_core::mixer::ParameterUnit::FilterMode => {
                    "lp / bp / hp / acid / lp6 (or index)"
                }
                cadence_core::mixer::ParameterUnit::DelayMode => "ping_pong / stereo (or index)",
                cadence_core::mixer::ParameterUnit::DriveMode => {
                    "tape / hard_clip / fold (or index)"
                }
                cadence_core::mixer::ParameterUnit::CompressionRatio => "ratio (e.g. 4, 8:1)",
                cadence_core::mixer::ParameterUnit::Octaves => "octaves (e.g. +2.5, -1.5, off)",
                cadence_core::mixer::ParameterUnit::FilterPattern => {
                    "groove ID 0–127 or groove name"
                }
                cadence_core::mixer::ParameterUnit::QFactor => "Q factor (e.g. 0.7, 2.5, 6.0)",
            },
            ParamAddress::Out {
                param: OutParam::Gain,
                ..
            } => "dB (-inf..+6.0 dB, e.g. 0, -3, -inf) or % (0%..200%)",
            ParamAddress::Out {
                param: OutParam::Pan,
                ..
            } => "L50 / C / R50, -1..+1, or -100%..+100%",
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => "0–100%",
            ParamAddress::RackModLink { .. } => "-100%..+100% or -1..+1 (e.g. +50%, -0.25)",
            ParamAddress::Node { param, .. } => match param {
                NodeParam::Transpose => "semitones (-96..+96, e.g. +12, -5st)",
                NodeParam::Velocity => "0..2 or 0%..200% (e.g. 80%, 1.2)",
                NodeParam::SwingAmount => "0..0.45 or 0%..45% (e.g. 18%)",
                NodeParam::RatchetCount => "1..8 (e.g. 2, ×4)",
                NodeParam::ShiftSteps => "steps (-64..+64, e.g. +1, -4)",
                NodeParam::ChanceProb => "0..1 or 0%..100% (e.g. 50%)",
                NodeParam::ArpRate => "1..4 (e.g. 1, ×2)",
                NodeParam::RangeLow | NodeParam::RangeHigh => {
                    "MIDI 0–127 or note name (e.g. C3, F#4)"
                }
                NodeParam::DegreeOffset => "scale degrees (-63..+63, e.g. -7, +2)",
                NodeParam::NotesVel => "0..1 or 0%..100% (e.g. 80%)",
                NodeParam::NotesGate => "16th-note steps (0.05..64, e.g. 0.75, 2)",
            },
            ParamAddress::Lane { slot, .. } => match slot {
                VoiceSlotParam::Transpose => "semitones (-96..+96, e.g. +12, -5st)",
                VoiceSlotParam::Dynamics => "0..2 or 0%..200% (e.g. 80%, 1.2)",
                VoiceSlotParam::Feel => "0..0.45 or 0%..45% (e.g. 18%) · or 'clear'",
            },
            ParamAddress::Placement { slot, .. } => match slot {
                VoiceSlotParam::Transpose => "semitones (-96..+96, e.g. +12, -5st) · or 'clear'",
                VoiceSlotParam::Dynamics => "0..2 or 0%..200% (e.g. 80%, 1.2) · or 'clear'",
                VoiceSlotParam::Feel => "0..0.45 or 0%..45% (e.g. 18%) · or 'clear'",
            },
            ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => match slot {
                ConductorSlotParam::Tempo => "BPM (20..300, e.g. 128, 128bpm)",
                ConductorSlotParam::Feel => "0..0.45 or 0%..45% (e.g. 18%)",
            },
        }
    }

    /// Step a normalized parameter value (`0.0..=1.0`) by `dir` parameter-native fine/coarse
    /// increments (e.g. ±1 / ±12 st on transpose, ±1 / ±10 BPM on tempo, ±1 / ±3 dB on fader,
    /// integer steps on `RatchetCount`/`ArpRate`) and return the next clamped normalized value.
    pub fn param_native_nudge_normalized(
        &self,
        address: ParamAddress,
        current_norm: f32,
        dir: i32,
        coarse: bool,
    ) -> f32 {
        let mut norm = if current_norm.is_finite() {
            current_norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if dir == 0 {
            return norm;
        }
        let step_dir: i8 = if dir > 0 { 1 } else { -1 };
        let steps = dir.unsigned_abs().min(64);

        if let Some((rack_id, ip)) = address.as_voice() {
            if let Some(patch) = self.voice_patch(rack_id) {
                let mut voice = patch.clone();
                let frames = self.total_frames_for_voice_param(rack_id, ip);
                if voice.write_param_normalized(ip, norm, frames) {
                    for _ in 0..steps {
                        if voice.nudge_param(ip, step_dir, coarse, frames).is_err() {
                            break;
                        }
                    }
                    if let Some(next_norm) = voice.read_param_normalized(ip, frames) {
                        return next_norm.clamp(0.0, 1.0);
                    }
                }
            }
            let delta = if coarse { 0.10 } else { 0.02 };
            return (norm + dir as f32 * delta).clamp(0.0, 1.0);
        }

        for _ in 0..steps {
            norm = match address {
                ParamAddress::Effect { device, param } => {
                    if let Some((_, dev)) = self.effect(device) {
                        let mut scratch = dev.clone();
                        if scratch.write_normalized(param, norm).is_ok() {
                            match scratch.nudge_native_with(
                                param,
                                step_dir,
                                coarse,
                                &self.assets.filter_grooves,
                            ) {
                                Ok(next_native) => param.normalize(next_native),
                                Err(_) => break,
                            }
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                ParamAddress::Out { param, .. } => match param {
                    OutParam::Gain => {
                        let cur = param.denormalize(norm);
                        let delta_db = f32::from(step_dir) * if coarse { 3.0 } else { 1.0 };
                        param.normalize(cadence_core::dsp::nudge_channel_gain_db(cur, delta_db))
                    }
                    OutParam::Pan => {
                        let cur = param.denormalize(norm);
                        let step_pct = if coarse { 10.0 } else { 1.0 };
                        let next = (((cur * 100.0).round() + f32::from(step_dir) * step_pct)
                            / 100.0)
                            .clamp(-1.0, 1.0);
                        param.normalize(next)
                    }
                },
                ParamAddress::Send { .. } | ParamAddress::Macro { .. } => {
                    let step_pct = if coarse { 5.0 } else { 1.0 };
                    (((norm * 100.0).round() + f32::from(step_dir) * step_pct) / 100.0)
                        .clamp(0.0, 1.0)
                }
                ParamAddress::RackMod {
                    rack,
                    modulator,
                    param,
                } => {
                    if let Some(mut kind) = self
                        .rack_ref(rack)
                        .and_then(|r| r.modulator(modulator))
                        .map(|m| m.kind)
                    {
                        if kind.write_normalized(param, norm)
                            && kind.nudge_param(param, step_dir, coarse).is_ok()
                        {
                            kind.read_normalized(param).unwrap_or(norm)
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                ParamAddress::RackModLink { .. } => {
                    let cur = cadence_core::mixer::RackModLink::denormalize_amount(norm);
                    let step_pct = if coarse { 5.0 } else { 1.0 };
                    let next = (((cur * 100.0).round() + f32::from(step_dir) * step_pct) / 100.0)
                        .clamp(-1.0, 1.0);
                    cadence_core::mixer::RackModLink::normalize_amount(next)
                }
                ParamAddress::Node { param, .. } => {
                    let cur = param.denormalize(norm);
                    param.normalize(param.nudge_native(cur, step_dir, coarse))
                }
                ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                    let cur = slot.denormalize(norm);
                    slot.normalize(slot.nudge_native(cur, step_dir, coarse))
                }
                ParamAddress::Song { slot } | ParamAddress::Section { slot, .. } => {
                    let cur = slot.denormalize(norm);
                    slot.normalize(slot.nudge_native(cur, step_dir, coarse))
                }
                ParamAddress::Rack { .. }
                | ParamAddress::Zone { .. }
                | ParamAddress::Module { .. }
                | ParamAddress::Cable { .. } => unreachable!(),
            };
        }
        norm.clamp(0.0, 1.0)
    }

    /// Title, subtitle badge, and current display readout for unified `ValueInput` on `address`.
    pub(crate) fn param_value_input_meta(&self, address: ParamAddress) -> (String, String, String) {
        let full_label = self.param_label(address);
        let badge = Self::param_badge(address).to_string();
        let current = if let Some((rack_id, ip)) = address.as_voice() {
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            self.voice_patch(rack_id)
                .and_then(|p| p.format_param(ip, frames))
                .unwrap_or_else(|| "—".into())
        } else {
            self.read_param_native(address)
                .map(|v| self.format_param(address, v))
                .unwrap_or_else(|| match address {
                    ParamAddress::Lane {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamAddress::Placement {
                        slot: VoiceSlotParam::Feel,
                        ..
                    }
                    | ParamAddress::Section { .. } => "Inherited".into(),
                    _ => "—".into(),
                })
        };
        (full_label, badge, current)
    }

    /// If `address` is bound to one or more Project Macros, return a concise status suffix
    /// naming the driving Macro(s) and the currently effective live value.
    pub(crate) fn macro_override_status_suffix(&self, address: ParamAddress) -> Option<String> {
        let labels = self.macro_modulator_labels(address);
        if labels.is_empty() {
            return None;
        }
        let query_step = if self.live.playing {
            self.song_step_heard()
        } else {
            u64::from(self.arrange_ui.step)
        };
        let live = self
            .doc
            .project()
            .resolve_param_at(address, Some(query_step), self.live.live_values())
            .map(|norm| self.format_param_normalized_value(address, norm));
        let drivers = labels.join(", ");
        Some(match live {
            Some(val) => format!(" · driven by {drivers} ({val}) · G → E → 1 adjusts macro"),
            None => format!(" · driven by {drivers} · G → E → 1 adjusts macro"),
        })
    }

    /// Append Macro-override context to `self.status` after writing a base parameter that is
    /// currently held by one or more Project Macros.
    pub(crate) fn append_macro_override_status(&mut self, address: ParamAddress) {
        if let Some(suffix) = self.macro_override_status_suffix(address) {
            self.status.push_str(&suffix);
        }
    }

    /// Single-point-of-truth normalized (`0.0..=1.0`) parameter write across pointer, MIDI,
    /// and programmatic controllers.
    ///
    /// Validates finiteness, clamps to `0.0..=1.0`, rides live values when `address` is driven
    /// by a direct curve or already ridden live, commits with optional Undo coalescing under
    /// `key` (`Some(k)` coalesces under `k`; `None` creates a distinct Undo step), and appends
    /// Macro-override context to `self.status`.
    pub(crate) fn set_param_normalized_with_key(
        &mut self,
        address: ParamAddress,
        norm: f32,
        key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        ensure!(norm.is_finite(), "Parameter value must be finite");
        if self.param_is_disabled_in_ui(address) {
            self.status = "No sample loaded · assign a WAV first".into();
            return Ok(Outcome::default());
        }
        let clamped = norm.clamp(0.0, 1.0);
        let (native, short_name, _) = self.resolve_param_normalized_display(address, clamped)?;
        if self.driven_target(address).is_some() || self.live.live_value(address).is_some() {
            return self.ride(address, &short_name, clamped);
        }
        let label = self.describe_param(address, native);
        let out = match key {
            Some(k) => self.commit_param_with_key(address, native, label, k, true)?,
            None => self.commit_param(address, native, label, false)?,
        };
        self.append_macro_override_status(address);
        Ok(out)
    }

    /// Single-point-of-truth normalized (`0.0..=1.0`) 2D parameter-pair write (e.g. XY Bode/EQ/ADSR
    /// plot handles), sharing atomic parameter side effects, live-ride precedence, Undo coalescing,
    /// and deduplicated Macro-override status suffixing with [`Self::set_param_normalized_with_key`].
    pub(crate) fn set_param_pair_normalized_with_key(
        &mut self,
        a: (ParamAddress, f32),
        b: (ParamAddress, f32),
        key: document::CoalesceKey,
    ) -> Result<Outcome> {
        let (addr_a, norm_a) = a;
        let (addr_b, norm_b) = b;
        ensure!(
            norm_a.is_finite() && norm_b.is_finite(),
            "Parameter values must be finite"
        );
        let clamped_a = norm_a.clamp(0.0, 1.0);
        let clamped_b = norm_b.clamp(0.0, 1.0);
        if addr_a == addr_b {
            return self.set_param_normalized_with_key(addr_b, clamped_b, Some(key));
        }
        let (native_a, name_a, val_a) = self.resolve_param_normalized_display(addr_a, clamped_a)?;
        let (native_b, name_b, val_b) = self.resolve_param_normalized_display(addr_b, clamped_b)?;

        let driven_a =
            self.driven_target(addr_a).is_some() || self.live.live_value(addr_a).is_some();
        let driven_b =
            self.driven_target(addr_b).is_some() || self.live.live_value(addr_b).is_some();

        let mut out = Outcome::default();
        let mut edits = Vec::with_capacity(2);
        if driven_a {
            out.merge(self.ride(addr_a, &name_a, clamped_a)?);
        } else {
            let (param_edits, _) =
                self.build_param_edits(addr_a, native_a, format!("{name_a} {val_a}"))?;
            edits.extend(param_edits);
        }
        if driven_b {
            out.merge(self.ride(addr_b, &name_b, clamped_b)?);
        } else {
            let (param_edits, _) =
                self.build_param_edits(addr_b, native_b, format!("{name_b} {val_b}"))?;
            edits.extend(param_edits);
        }
        if !edits.is_empty() {
            let short_b = match (name_a.rsplit_once(" · "), name_b.rsplit_once(" · ")) {
                (Some((pa, _)), Some((pb, tail_b))) if pa == pb => tail_b,
                _ => name_b.as_str(),
            };
            let label = format!("{name_a} {val_a} · {short_b} {val_b}");
            let committed = self.commit_coalesced(edits, label, key, true)?;
            let suffix_a = (!driven_a)
                .then(|| self.macro_override_status_suffix(addr_a))
                .flatten();
            let suffix_b = (!driven_b)
                .then(|| self.macro_override_status_suffix(addr_b))
                .flatten();
            if let Some(ref sa) = suffix_a {
                self.status.push_str(sa);
            }
            if let Some(ref sb) = suffix_b {
                if suffix_a.as_deref() != Some(sb.as_str()) {
                    self.status.push_str(sb);
                }
            }
            out.merge(committed);
        }
        Ok(out)
    }

    /// Single-point-of-truth normalized (`0.0..=1.0`) Project Macro (`M1..M8`) write across
    /// pointer dials, keyboard/inline sculpt, and external controllers.
    pub(crate) fn set_macro_normalized_with_key(
        &mut self,
        index: u8,
        value: f32,
        key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        ensure!(value.is_finite(), "Macro value must be finite");
        ensure!(
            usize::from(index) < cadence_core::material::MAX_PROJECT_MACROS,
            "Macro slot must be 1..={}",
            cadence_core::material::MAX_PROJECT_MACROS
        );
        let clamped = value.clamp(0.0, 1.0);
        let target = ParamAddress::Macro { index };
        if self.doc.project().is_driven(target) || self.live.live_value(target).is_some() {
            return self.set_macro_by_hand(index, clamped, true);
        }
        match key {
            Some(k) => self.commit_macro_value_with_key(index, clamped, k, true),
            None => self.commit_macro_value(index, clamped, false),
        }
    }

    /// Nudge any `ParamAddress` (all 12 variants) by one fine/coarse step and commit cleanly.
    pub(crate) fn nudge_param(
        &mut self,
        address: ParamAddress,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        if self.param_is_disabled_in_ui(address) {
            self.status = "No sample loaded · assign a WAV first".into();
            return Ok(Outcome::default());
        }
        // A parameter that a direct curve writes is ridden by hand: its written value is not heard.
        if let Some(target) = self.driven_target(address) {
            let name = self.param_label(address);
            return self.nudge_live_value(target, &name, direction, coarse);
        }
        let out = self.nudge_param_inner(address, direction, coarse, coalesce)?;
        self.append_macro_override_status(address);
        Ok(out)
    }

    fn nudge_param_inner(
        &mut self,
        address: ParamAddress,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        if let Some((rack_id, ip)) = address.as_voice() {
            let mut voice = self
                .voice_patch(rack_id)
                .context("Voice Rack missing")?
                .clone();
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            let next = voice.nudge_param(ip, direction, coarse, frames)?;
            let label = self.describe_param(address, next);
            return self.commit_param(address, next, label, coalesce);
        }
        match address {
            ParamAddress::Effect { device, param } => {
                let dev = self.effect(device).context("Effect missing")?.1;
                let next =
                    dev.nudge_native_with(param, direction, coarse, &self.assets.filter_grooves)?;
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Out { rack, param } => {
                let out = self.out_strip(rack).context("Rack missing")?;
                let next = match param {
                    OutParam::Gain => {
                        let delta_db = f32::from(direction) * if coarse { 3.0 } else { 1.0 };
                        cadence_core::dsp::nudge_channel_gain_db(out.gain, delta_db)
                    }
                    OutParam::Pan => {
                        let step_pct = if coarse { 10.0 } else { 1.0 };
                        (((out.pan * 100.0).round() + f32::from(direction) * step_pct) / 100.0)
                            .clamp(-1.0, 1.0)
                    }
                };
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => {
                let step_pct = if coarse { 5.0 } else { 1.0 };
                let cur = self.effective_base_native(address).unwrap_or(0.0);
                let next = (((cur * 100.0).round() + f32::from(direction) * step_pct) / 100.0)
                    .clamp(0.0, 1.0);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::RackMod {
                rack,
                modulator,
                param,
            } => {
                let mut kind = self
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .context("Rack modulator missing")?
                    .kind;
                let next = kind.nudge_param(param, direction, coarse)?;
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::RackModLink { .. } => {
                let step_pct = if coarse { 5.0 } else { 1.0 };
                let cur = self.effective_base_native(address).unwrap_or(0.0);
                let next = (((cur * 100.0).round() + f32::from(direction) * step_pct) / 100.0)
                    .clamp(-1.0, 1.0);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Node { param, .. } => {
                let cur = self
                    .read_param_native(address)
                    .context("Node or parameter missing")?;
                let next = param.nudge_native(cur, direction, coarse);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Lane { slot, .. } => {
                let cur = self
                    .effective_base_native(address)
                    .context("Lane missing")?;
                let next = slot.nudge_native(cur, direction, coarse);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Placement { slot, .. } => {
                let cur = self
                    .effective_base_native(address)
                    .context("Placement missing")?;
                let next = slot.nudge_native(cur, direction, coarse);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Song { slot } => {
                let cur = self
                    .effective_base_native(address)
                    .unwrap_or_else(|| slot.bounds().0);
                let next = slot.nudge_native(cur, direction, coarse);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Section { slot, .. } => {
                let cur = self
                    .effective_base_native(address)
                    .context("Section missing")?;
                let next = slot.nudge_native(cur, direction, coarse);
                let label = self.describe_param(address, next);
                self.commit_param(address, next, label, coalesce)
            }
            ParamAddress::Rack { .. }
            | ParamAddress::Zone { .. }
            | ParamAddress::Module { .. }
            | ParamAddress::Cable { .. } => unreachable!(),
        }
    }

    /// Authoritative default native value for any `ParamAddress` (all 12 variants), derived
    /// directly from `cadence-core`.
    pub(crate) fn default_param_native(&self, address: ParamAddress) -> Option<f32> {
        match address {
            ParamAddress::Rack { param, .. } => Some(param.default_native()),
            ParamAddress::Zone { param, .. } => Some(param.default_native()),
            ParamAddress::Module {
                rack,
                zone,
                module,
                param,
            } => self
                .voice_patch(rack)?
                .zone(zone)?
                .module(module)?
                .kind
                .tag()
                .default_kind()
                .read_native(param),
            ParamAddress::Cable { rack, zone, cable } => {
                let z = self.voice_patch(rack)?.zone(zone)?;
                let c = z.cable(cable)?;
                let to_kind = z.module(c.to_module)?.kind.tag();
                Some(cadence_core::rack::cable_default_amount(to_kind, c.to_port))
            }
            ParamAddress::Effect { device, param } => {
                let def = self.effect(device)?.1.kind.tag().default_device(0);
                def.read_normalized(param).map(|n| param.denormalize(n))
            }
            ParamAddress::Out { param, .. } => {
                let def = cadence_core::mixer::OutStrip::default();
                Some(match param {
                    OutParam::Gain => def.gain,
                    OutParam::Pan => def.pan,
                })
            }
            ParamAddress::Send { .. } | ParamAddress::Macro { .. } => Some(0.0),
            ParamAddress::RackMod {
                rack,
                modulator,
                param,
            } => self
                .rack_ref(rack)?
                .modulator(modulator)?
                .kind
                .kind_tag()
                .default_kind()
                .read_native(param),
            ParamAddress::RackModLink { .. } => Some(0.0),
            ParamAddress::Node { param, .. } => Some(match param {
                NodeParam::Transpose
                | NodeParam::ShiftSteps
                | NodeParam::DegreeOffset
                | NodeParam::SwingAmount => 0.0,
                NodeParam::Velocity
                | NodeParam::ChanceProb
                | NodeParam::RatchetCount
                | NodeParam::ArpRate => 1.0,
                NodeParam::RangeLow => 36.0,
                NodeParam::RangeHigh => 84.0,
                NodeParam::NotesVel => cadence_core::music::DEFAULT_VELOCITY,
                NodeParam::NotesGate => cadence_core::music::DEFAULT_GATE,
            }),
            ParamAddress::Lane { slot, .. } | ParamAddress::Placement { slot, .. } => {
                Some(match slot {
                    VoiceSlotParam::Transpose => 0.0,
                    VoiceSlotParam::Dynamics => 1.0,
                    VoiceSlotParam::Feel => 0.0,
                })
            }
            ParamAddress::Song { slot } => Some(match slot {
                ConductorSlotParam::Tempo => Project::default().bpm as f32,
                ConductorSlotParam::Feel => 0.0,
            }),
            ParamAddress::Section { slot, .. } => Some(match slot {
                ConductorSlotParam::Tempo => self.doc.project().bpm as f32,
                ConductorSlotParam::Feel => self.doc.project().feel.unwrap_or(0.0),
            }),
        }
    }

    /// The normalized position (`0.0..=1.0`) of `native` on the control at `address`
    /// (all 13 variants, honoring frame-based Sampler modules).
    pub(crate) fn normalized_for_native(&self, address: ParamAddress, native: f32) -> Option<f32> {
        if let Some((rack_id, ip)) = address.as_voice() {
            let mut voice = self.voice_patch(rack_id)?.clone();
            voice.write_param_native(ip, native).ok()?;
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            return voice.read_param_normalized(ip, frames);
        }
        if let ParamAddress::Effect { device, param } = address {
            let mut device = self.effect(device)?.1.clone();
            device.write_native(param, native).ok()?;
            return device.read_normalized(param);
        }
        self.doc.project().normalize_param_native(address, native)
    }

    /// Returns `Some(address)` when a direct modulation curve overwrites `address`'s written
    /// constant, so hand gestures ride its live value instead of writing an unheard constant.
    /// Direct `Out { Gain }` modulations multiply with the fader (`OutGainScale`)
    /// rather than replacing it, so the fader trim remains directly editable.
    pub(crate) fn driven_target(&self, address: ParamAddress) -> Option<ParamAddress> {
        (!address.is_out_gain() && self.doc.project().driver(address).is_some()).then_some(address)
    }

    /// Reset any `ParamAddress` back to its authoritative default value (`0` or `Alt+Click`).
    /// An address holding a live value is released back to its written/driven value instead.
    /// Optional inherited slots (`Lane { Feel }`, `Section { Tempo | Feel }`) clear back to `None`.
    pub(crate) fn reset_param_default(&mut self, address: ParamAddress) -> Result<Outcome> {
        if self.live.live_value(address).is_some() {
            let name = self.param_label(address);
            if let Some(released) = self.release_live_value(address, &name)? {
                return Ok(released);
            }
        }
        match address {
            ParamAddress::Lane {
                lane,
                slot: VoiceSlotParam::Feel,
            } => {
                let mut updated = self.lane(lane).context("Lane missing")?.clone();
                if updated.voice.feel.is_some() {
                    updated.voice.feel = None;
                    let label = format!("{} · Feel → Inherited", updated.name);
                    return self.commit(vec![Edit::PutLane { lane: updated }], label);
                }
                return Ok(Outcome::default());
            }
            ParamAddress::Placement { placement, slot } => {
                let (lane, mut pl) = self.placement(placement).context("Placement missing")?;
                let lane_id = lane.id;
                if pl.voice.get_slot(slot).is_some() {
                    pl.voice.set_slot(slot, None)?;
                    let label = format!("Reset placement {} → default", slot.label());
                    return self.commit(vec![self.put_placement(lane_id, pl)?], label);
                }
                return Ok(Outcome::default());
            }
            ParamAddress::Section { section, slot } => {
                let mut updated = self
                    .doc
                    .project()
                    .section(section)
                    .context("Section missing")?
                    .clone();
                let was_set = updated.conductor.get_slot(slot).is_some();
                if was_set {
                    updated.conductor.set_slot(slot, None)?;
                    let label = format!("{} · {} → Inherited", updated.name, slot.label());
                    return self.commit(vec![Edit::PutSection { section: updated }], label);
                }
                return Ok(Outcome::default());
            }
            _ => {}
        }
        let Some(value) = self.default_param_native(address) else {
            return Ok(Outcome::default());
        };
        let label = format!("Reset {}", self.describe_param(address, value));
        self.commit_param(address, value, label, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_pan_and_normalized_parsers_accept_all_documented_forms() {
        assert_eq!(parse_pan("C").unwrap(), 0.0);
        assert_eq!(parse_pan("center").unwrap(), 0.0);
        assert!((parse_pan("L50").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("R50").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_pan("l25%").unwrap() + 0.25).abs() < 1e-6);
        assert!((parse_pan("-0.5").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("-50%").unwrap() + 0.5).abs() < 1e-6);
        assert!((parse_pan("+75%").unwrap() - 0.75).abs() < 1e-6);
        assert!(parse_pan("1.5").is_err());
        assert!(parse_pan("L150").is_err());

        assert!((parse_normalized("0.5").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_normalized("85%").unwrap() - 0.85).abs() < 1e-6);
        assert!(parse_normalized("1.5").is_err());
        assert!(parse_normalized("-0.1").is_err());
    }

    #[test]
    fn parse_percent_accepts_bare_percentages_explicit_percent_and_unit_decimals() {
        for (raw, expected) in [
            ("0", 0.0),
            ("1", 0.01),
            ("40", 0.40),
            ("100", 1.0),
            ("12.5", 0.125),
            ("100.0", 1.0),
            ("0%", 0.0),
            ("40%", 0.40),
            ("12.5%", 0.125),
            ("0.5%", 0.005),
            ("100%", 1.0),
            ("0.0", 0.0),
            ("0.4", 0.40),
            (".4", 0.40),
            ("1.0", 1.0),
            (" 40 ", 0.40),
        ] {
            let parsed = parse_percent(raw).unwrap_or_else(|e| panic!("'{raw}' failed: {e}"));
            assert!(
                (parsed - expected).abs() < 1e-6,
                "parse_percent({raw:?}) = {parsed}, expected {expected}"
            );
        }

        for invalid in [
            "-1", "-0.1", "-5%", "100.1", "101", "105%", "NaN", "inf", "abc", "",
        ] {
            let err = parse_percent(invalid).expect_err(&format!("'{invalid}' must be rejected"));
            assert!(
                err.to_string().contains("0%..100%"),
                "unexpected error for '{invalid}': {err}"
            );
        }
    }

    #[test]
    fn parse_param_native_delegates_pan_uniformly_across_rack_zone_module_and_out() {
        let app = App::new_in_memory(Project::demo(), "pan-ops.json".into()).unwrap();
        let rack = app.doc.project().voice_racks().next().unwrap();
        let rack_id = rack.id;
        let zone0 = &rack.voice_patch().unwrap().zones[0];
        let out_id = zone0.out_module().unwrap().id;

        for addr in [
            ParamAddress::Rack {
                rack: rack_id,
                param: RackParam::Pan,
            },
            ParamAddress::Zone {
                rack: rack_id,
                zone: zone0.id,
                param: ZoneParam::Pan,
            },
            ParamAddress::Module {
                rack: rack_id,
                zone: zone0.id,
                module: out_id,
                param: ModuleParam::Pan,
            },
            ParamAddress::Out {
                rack: RackRef::Rack(rack_id),
                param: OutParam::Pan,
            },
        ] {
            assert_eq!(app.parse_param_native(addr, "C").unwrap(), 0.0);
            assert!((app.parse_param_native(addr, "L50").unwrap() + 0.5).abs() < 1e-6);
            assert!((app.parse_param_native(addr, "R25%").unwrap() - 0.25).abs() < 1e-6);
            assert!((app.parse_param_native(addr, "-0.5").unwrap() + 0.5).abs() < 1e-6);
        }

        let rack_pan = ParamAddress::Rack {
            rack: rack_id,
            param: RackParam::Pan,
        };
        assert_eq!(app.format_param_normalized_value(rack_pan, 0.5), "Center");
        assert_eq!(app.format_param_normalized_value(rack_pan, 0.25), "L50");
        assert_eq!(app.format_param_normalized_value(rack_pan, 0.75), "R50");
    }

    #[test]
    fn effect_param_units_hint_matches_delay_sixteenth_steps_and_unmaterialized_sends() {
        let mut app = App::new_in_memory(Project::demo(), "units-hint.json".into()).unwrap();
        app.apply(Action::AddEffect {
            rack: RackRef::Master,
            kind: "delay".into(),
        })
        .unwrap();
        let delay_id = app.doc.project().master.chain.last().unwrap().id;
        let delay_time = ParamAddress::Effect {
            device: delay_id,
            param: EffectParam::Time,
        };
        let hint = app.param_units_hint(delay_time);
        assert!(
            hint.contains("16th-note steps") && hint.contains("3/16") && !hint.contains("ms or s"),
            "Delay Time hint must describe sixteenth-note steps/fractions, got: {hint}"
        );
        for valid in ["3", "1.5", "3/16", "1/8"] {
            assert!(
                app.parse_param_native(delay_time, valid).is_ok(),
                "Delay Time must accept '{valid}'"
            );
        }
        assert!(
            app.parse_param_native(delay_time, "25ms").is_err(),
            "Delay Time must reject millisecond literals"
        );

        // Verify valid unmaterialized send reads 0.0 (not None), while Return/Master sources return None.
        app.apply(Action::CreateRack {
            name: "FreshVerb".into(),
            role: RackRole::Return,
            sound: None,
        })
        .unwrap();
        let ret_id = app
            .doc
            .project()
            .racks
            .iter()
            .find(|r| r.name == "FreshVerb")
            .unwrap()
            .id;
        let voice_id = app.doc.project().voice_racks().next().unwrap().id;
        assert_eq!(
            app.read_param_normalized(ParamAddress::Send {
                rack: RackRef::Rack(voice_id),
                target: ret_id,
            }),
            Some(0.0)
        );
        assert_eq!(
            app.read_param_normalized(ParamAddress::Send {
                rack: RackRef::Rack(ret_id),
                target: ret_id,
            }),
            None
        );
        assert_eq!(
            app.read_param_normalized(ParamAddress::Send {
                rack: RackRef::Master,
                target: ret_id,
            }),
            None
        );
    }

    #[test]
    fn out_gain_exact_entry_parses_bare_numbers_as_db_and_reports_accurate_hint() {
        let app = App::new_in_memory(Project::demo(), "gain-ops.json".into()).unwrap();
        let addr = ParamAddress::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        };
        let hint = app.param_units_hint(addr);
        assert!(
            hint.contains("-inf..+6.0 dB") && hint.contains("0%..200%"),
            "expected accurate out gain hint, got: {hint}"
        );
        assert_eq!(app.parse_param_native(addr, "0").unwrap(), 1.0);
        assert!(
            (app.parse_param_native(addr, "-3").unwrap() - cadence_core::dsp::db_to_lin(-3.0))
                .abs()
                < 1e-6
        );
        assert_eq!(app.parse_param_native(addr, "-inf").unwrap(), 0.0);
        assert_eq!(app.parse_param_native(addr, "0%").unwrap(), 0.0);
        assert!((app.parse_param_native(addr, "50%").unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(app.parse_param_native(addr, "200%").unwrap(), 2.0);
        assert!(app.parse_param_native(addr, "+7").is_err());
    }

    #[test]
    fn send_exact_entry_accepts_bare_percent_and_reports_percent_hint() {
        let app = App::new_in_memory(Project::demo(), "send-ops.json".into()).unwrap();
        let voice_id = app.doc.project().voice_racks().next().unwrap().id;
        let ret_id = app
            .doc
            .project()
            .racks
            .iter()
            .find(|r| r.role == RackRole::Return)
            .map_or(voice_id, |r| r.id);
        let addr = ParamAddress::Send {
            rack: RackRef::Rack(voice_id),
            target: ret_id,
        };
        assert_eq!(app.param_units_hint(addr), "0–100%");
        assert!((app.parse_param_native(addr, "60").unwrap() - 0.60).abs() < 1e-6);
        assert!((app.parse_param_native(addr, "60%").unwrap() - 0.60).abs() < 1e-6);
        assert!((app.parse_param_native(addr, "0.6").unwrap() - 0.60).abs() < 1e-6);
        assert!(app.parse_param_native(addr, "-1").is_err());
        assert!(app.parse_param_native(addr, "101").is_err());
    }

    #[test]
    fn score_and_macro_param_ops_roundtrip_and_nudge_natively() {
        let mut app = App::new_in_memory(Project::demo(), "score-param-ops.json".into()).unwrap();
        let lane_id = app.doc.project().lanes[0].id;
        let sec_id = app.doc.project().sections[1].id;
        let node_id = app.doc.project().nodes[4].id; // Bass notes (`NotesFromValues`)

        let lane_tr = ParamAddress::Lane {
            lane: lane_id,
            slot: VoiceSlotParam::Transpose,
        };
        assert_eq!(app.read_param_native(lane_tr), Some(0.0));
        assert_eq!(app.parse_param_native(lane_tr, "+12st").unwrap(), 12.0);
        let n0 = app.read_param_normalized(lane_tr).unwrap();
        let n1 = app.param_native_nudge_normalized(lane_tr, n0, 1, false);
        assert_eq!(VoiceSlotParam::Transpose.denormalize(n1), 1.0);
        let n12 = app.param_native_nudge_normalized(lane_tr, n0, 1, true);
        assert_eq!(VoiceSlotParam::Transpose.denormalize(n12), 12.0);

        let song_tempo = ParamAddress::Song {
            slot: ConductorSlotParam::Tempo,
        };
        let bpm0 = app.read_param_native(song_tempo).unwrap();
        let tn0 = app.read_param_normalized(song_tempo).unwrap();
        let tn1 = app.param_native_nudge_normalized(song_tempo, tn0, 1, false);
        assert!((ConductorSlotParam::Tempo.denormalize(tn1) - (bpm0 + 1.0)).abs() < 1e-4);
        let tn10 = app.param_native_nudge_normalized(song_tempo, tn0, 1, true);
        assert!((ConductorSlotParam::Tempo.denormalize(tn10) - (bpm0 + 10.0)).abs() < 1e-4);

        let sec_feel = ParamAddress::Section {
            section: sec_id,
            slot: ConductorSlotParam::Feel,
        };
        assert_eq!(app.read_param_native(sec_feel), None);
        assert_eq!(app.param_value_input_meta(sec_feel).2, "Inherited");
        app.nudge_param(sec_feel, 1, false, false).unwrap();
        assert!((app.read_param_native(sec_feel).unwrap() - 0.01).abs() < 1e-5);
        app.reset_param_default(sec_feel).unwrap();
        assert_eq!(app.read_param_native(sec_feel), None);

        let deg_addr = ParamAddress::Node {
            node: node_id,
            param: NodeParam::DegreeOffset,
        };
        assert_eq!(app.read_param_native(deg_addr), Some(-14.0));
        assert_eq!(app.format_param(deg_addr, -14.0), "-14 deg");
        let dn0 = app.read_param_normalized(deg_addr).unwrap();
        let dn1 = app.param_native_nudge_normalized(deg_addr, dn0, 1, true);
        assert_eq!(NodeParam::DegreeOffset.denormalize(dn1), -7.0);
    }

    #[test]
    fn nudging_macro_bound_param_appends_driver_and_live_value_to_status() {
        let mut app = App::new_in_memory(Project::demo(), "macro-nudge.json".into()).unwrap();
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        let cutoff_addr = ParamAddress::Rack {
            rack: rack_id,
            param: RackParam::Cutoff,
        };
        let gain_addr = ParamAddress::Rack {
            rack: rack_id,
            param: RackParam::Gain,
        };

        // Unbound parameter nudge reports no macro override hint.
        app.nudge_param(gain_addr, 1, false, false).unwrap();
        assert!(
            !app.status.contains("driven by"),
            "unbound parameter should not report macro driver: {}",
            app.status
        );

        // Bind Cutoff to M1 "Acid Sweep" and set dial to 50%.
        app.apply(Action::RenameMacro {
            index: 0,
            name: "Acid Sweep".into(),
        })
        .unwrap();
        app.apply(Action::BindMacro {
            index: 0,
            target: cutoff_addr,
            min: 0.1,
            max: 0.9,
        })
        .unwrap();
        app.apply(Action::SetMacro {
            index: 0,
            value: 0.5,
        })
        .unwrap();

        let expected_live = app.format_param_normalized_value(
            cutoff_addr,
            app.doc
                .project()
                .resolve_param_at(cutoff_addr, Some(0), app.live.live_values())
                .expect("macro live value"),
        );

        app.nudge_param(cutoff_addr, 1, true, false).unwrap();
        assert!(
            app.status.contains(&format!(
                "driven by M1 Acid Sweep ({expected_live}) · G → E → 1 adjusts macro"
            )),
            "macro-bound nudge must explain overriding macro and live value, got: {}",
            app.status
        );
    }

    #[test]
    fn set_param_normalized_with_key_validates_coalesces_rides_and_reports_macro_override() {
        let mut app = App::new_in_memory(Project::demo(), "norm-write-spot.json".into()).unwrap();
        let rack_id = app.doc.project().voice_racks().next().unwrap().id;
        let rack_ref = RackRef::Rack(rack_id);
        let gain_addr = ParamAddress::Out {
            rack: rack_ref,
            param: OutParam::Gain,
        };
        let initial = app.read_param_normalized(gain_addr).unwrap();

        // Non-finite inputs are rejected cleanly.
        assert!(app
            .set_param_normalized_with_key(gain_addr, f32::NAN, None)
            .is_err());
        assert!(app
            .set_param_normalized_with_key(gain_addr, f32::INFINITY, None)
            .is_err());

        // `Some(key)` coalesces consecutive writes into one Undo transaction.
        let drag_key = document::CoalesceKey::Param(gain_addr);
        for v in [0.25_f32, 0.45, 0.65] {
            app.set_param_normalized_with_key(gain_addr, v, Some(drag_key))
                .unwrap();
        }
        assert!((app.read_param_normalized(gain_addr).unwrap() - 0.65).abs() < 1e-3);
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(gain_addr).unwrap() - initial).abs() < 1e-3);

        // `None` creates distinct Undo transactions for sequential writes.
        app.set_param_normalized_with_key(gain_addr, 0.30, None)
            .unwrap();
        let mid = app.read_param_normalized(gain_addr).unwrap();
        app.set_param_normalized_with_key(gain_addr, 0.70, None)
            .unwrap();
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(gain_addr).unwrap() - mid).abs() < 1e-3);
        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_normalized(gain_addr).unwrap() - initial).abs() < 1e-3);

        // Macro-bound parameter write appends macro override context to status.
        let cutoff_addr = ParamAddress::Rack {
            rack: rack_id,
            param: RackParam::Cutoff,
        };
        app.apply(Action::RenameMacro {
            index: 0,
            name: "Sweep".into(),
        })
        .unwrap();
        app.apply(Action::BindMacro {
            index: 0,
            target: cutoff_addr,
            min: 0.1,
            max: 0.9,
        })
        .unwrap();
        app.set_param_normalized_with_key(cutoff_addr, 0.4, None)
            .unwrap();
        assert!(
            app.status.contains("driven by M1 Sweep"),
            "expected macro override status suffix, got: {}",
            app.status
        );

        // Directly modulated parameter rides its live value without mutating base project.
        let pan_addr = ParamAddress::Out {
            rack: rack_ref,
            param: OutParam::Pan,
        };
        let curve_id = app.doc.project().max_id() + 1;
        app.apply(Action::Edit {
            edit: Edit::PutNode {
                node: Node::named(
                    curve_id,
                    "PanLfo",
                    NodeBody::Values {
                        unit: cadence_core::material::ValueUnit::Normalized,
                        period: 16,
                        mode: cadence_core::params::ValueMode::Ramp,
                        points: vec![
                            cadence_core::material::ValuePoint {
                                step: 0,
                                value: 0.2,
                            },
                            cadence_core::material::ValuePoint {
                                step: 8,
                                value: 0.8,
                            },
                        ],
                    },
                ),
            },
        })
        .unwrap();
        app.apply(Action::Edit {
            edit: Edit::PutModulation {
                modulation: cadence_core::material::Modulation {
                    id: app.doc.project().max_id() + 1,
                    name: "PanMod".into(),
                    node: curve_id,
                    target: pan_addr,
                },
            },
        })
        .unwrap();
        let base_pan_before = app.read_param_native(pan_addr).unwrap();
        app.set_param_normalized_with_key(pan_addr, 0.85, None)
            .unwrap();
        assert!((app.read_param_native(pan_addr).unwrap() - base_pan_before).abs() < 1e-6);
        assert!((app.live.live_value(pan_addr).expect("live ride installed") - 0.85).abs() < 1e-5);
    }

    #[test]
    fn set_param_normalized_enforces_loop_mode_env_pattern_and_feel_invariants() {
        use cadence_core::material::{Node, NodeBody, Project};
        use cadence_core::mixer::{EffectDevice, EffectKind, EffectParam, Rack};
        use cadence_core::params::{ConductorSlotParam, ModuleParam};
        use cadence_core::rack::{ModuleKind, RackPatch};
        use cadence_core::sampler::{SampleData, SampleLoopMode, SampleMetadata};
        use std::sync::Arc;

        let mut p = Project::empty();
        p.feel = Some(0.2);
        let rhythm_id = 10;
        p.nodes.push(Node::named(
            rhythm_id,
            "ForkedTrig",
            NodeBody::Rhythm {
                steps: vec![true, false, true, false],
            },
        ));
        let mut flt = EffectDevice::filter(50);
        if let EffectKind::Filter(fp) = &mut flt.kind {
            fp.env_node_id = Some(rhythm_id);
            fp.env_pattern = 1;
        }
        let mut patch = RackPatch::default_sampler();
        {
            let (_, _, smp) = patch.sampler_modules_mut().next().unwrap();
            smp.loop_mode = SampleLoopMode::Off;
            smp.one_shot = true;
            smp.loop_start = 0;
            smp.loop_end = 0;
        }
        let mut voice_rack = Rack::voice(1, "Smp", patch);
        voice_rack.chain.push(flt);
        p.racks.push(voice_rack);
        let mut app = App::new_in_memory(p, "atomic-param-invariants.json".into()).unwrap();
        let key = cadence_core::rack::module_sample_key(1, 1, 1);
        app.assets.samples.insert(
            key,
            Arc::new(SampleData {
                name: "tone.wav".into(),
                path_label: "tone.wav".into(),
                resolved_path: std::path::PathBuf::from("/virtual/tone.wav"),
                sample_rate: 48_000,
                channels: 1,
                frames: 2_400,
                left: vec![0.2_f32; 2_400].into_boxed_slice(),
                right: None,
                peaks: vec![(0.2_f32, -0.2_f32); 16].into_boxed_slice(),
                meta: SampleMetadata::default(),
            }),
        );

        // 1. LoopMode write clears `one_shot = false` and initializes `loop_end = total_frames`.
        let loop_addr = ParamAddress::Module {
            rack: 1,
            zone: 1,
            module: 1,
            param: ModuleParam::LoopMode,
        };
        app.set_param_normalized_with_key(loop_addr, 0.5, None)
            .unwrap();
        let ModuleKind::Sampler(smp) = &app.voice_patch(1).unwrap().zones[0].modules[0].kind else {
            panic!("expected sampler module");
        };
        assert_eq!(smp.loop_mode, SampleLoopMode::Forward);
        assert!(!smp.one_shot);
        assert_eq!(smp.loop_end, 2_400);

        // 2. EnvPattern scrub unlinks forked `env_node_id = None` and coalesces into 1 Undo step.
        let pat_addr = ParamAddress::Effect {
            device: 50,
            param: EffectParam::EnvPattern,
        };
        let drag_key = document::CoalesceKey::PointerDrag(77);
        let rev_before = app.revision();
        app.set_param_normalized_with_key(pat_addr, 0.25, Some(drag_key))
            .unwrap();
        app.set_param_normalized_with_key(pat_addr, 0.5, Some(drag_key))
            .unwrap();
        let EffectKind::Filter(fp) = &app.effect(50).unwrap().1.kind else {
            panic!("expected filter insert");
        };
        assert_eq!(fp.env_node_id, None);
        app.apply(Action::Undo).unwrap();
        let EffectKind::Filter(fp_undone) = &app.effect(50).unwrap().1.kind else {
            panic!("expected filter insert");
        };
        assert_eq!(fp_undone.env_node_id, Some(rhythm_id));
        let _ = rev_before;

        // 3. Song Feel -> 0% clears `project.feel = None`.
        let feel_addr = ParamAddress::Song {
            slot: ConductorSlotParam::Feel,
        };
        app.set_param_normalized_with_key(feel_addr, 0.0, None)
            .unwrap();
        assert_eq!(app.project().feel, None);
    }
}
