//! Unified live parameter & macro projection evaluator for semantic views.
//!
//! Composes `cadence_core`'s `Project::resolve_param_at` single point of truth with
//! smooth sub-step `ValueMode::Ramp` sampling (`Project::value_at`) so every view
//! mirrors exact compiler precedence:
//! `live value → direct modulation → section value → macro fan-out → written constant`.
//!
//! Direct modulation targeting `ParamAddress::Channel { param: ChannelParam::Gain }`
//! compiles to multiplicative `ChannelGainScale` (scaling the fader trim and ducks
//! rather than replacing them), evaluated via [`App::evaluate_channel_gain_scale_at`].
//!
//! All views share [`App::live_query_time`] so modulated curves and meters track
//! smooth sub-step song position (`song_position_smooth`) across loops and live
//! section jumps without desyncing on raw `absolute_step`.
use crate::App;
use cadence_core::macros::MacroControl;
use cadence_core::material::{Id, NodeBody, TransformOp};
use cadence_core::mixer::{ChannelParam, ChannelRef};
use cadence_core::params::{resolve_control_for_rack, ParamAddress};
use cadence_core::runtime::AudioSnapshot;
use std::collections::HashSet;

/// What a driven parameter is doing at one moment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Driven {
    /// The normalized value in effect (`0.0..=1.0`).
    pub value: f32,
    /// Name of the curve, section, or live override driving the parameter.
    pub curve: String,
    /// True when a live value is heard in place of the curve or written value.
    pub live: bool,
}

impl App {
    /// Smooth song position in steps for projecting live automated curves and meters.
    ///
    /// While playing, uses [`App::song_position_smooth`] so loop regions and live
    /// section jumps stay locked to heard audio; falls back to sub-step solo audition
    /// position or last heard step if `song_position_smooth` returns `None`.
    /// While stopped, projects at the current `arrange_step` cursor.
    pub(crate) fn live_query_time(&self, snapshot: &AudioSnapshot) -> f64 {
        if snapshot.playing {
            self.song_position_smooth(snapshot).unwrap_or_else(|| {
                if self.is_solo_auditioning() {
                    snapshot.absolute_step as f64
                        + f64::from(snapshot.step_fraction.clamp(0.0, 0.9999))
                } else {
                    self.song_step_heard() as f64
                }
            })
        } else {
            self.arrange_ui.step as f64
        }
    }

    /// What drives `target` at `query_time`: its live value if it has one, otherwise its
    /// direct modulation curve or covering section/instance value. `None` when none of those
    /// drive `target` at `query_time`.
    pub(crate) fn driven_value_at(&self, target: ParamAddress, query_time: f64) -> Option<Driven> {
        let project = self.project();
        let step = query_time.max(0.0).floor() as u64;
        let mod_driver = project.driver(target);
        let sec_value = project.section_value_at(target, step);
        let sec_label = project
            .instance_at(step)
            .map(|(_, sec)| format!("§{}", sec.name));

        if let Some(value) = self.live.live_value(target) {
            let curve = mod_driver
                .map(|m| {
                    project
                        .node(m.node)
                        .map_or_else(|| m.name.clone(), |n| n.display_name())
                })
                .or(sec_label)
                .unwrap_or_else(|| "Live".into());
            return Some(Driven {
                value: value.clamp(0.0, 1.0),
                curve,
                live: true,
            });
        }
        if let Some(m) = mod_driver {
            let curve = project
                .node(m.node)
                .map_or_else(|| m.name.clone(), |n| n.display_name());
            let value = project
                .value_at(m.node, query_time)
                .ok()
                .filter(|v| v.is_finite())?
                .clamp(0.0, 1.0);
            return Some(Driven {
                value,
                curve,
                live: false,
            });
        }
        if let Some(native) = sec_value {
            let frames = target.as_instrument().map_or(0, |(inst, ip)| {
                self.total_frames_for_instrument_param(inst, ip)
            });
            let value = project
                .normalize_param_native_with_frames(target, native, frames)?
                .clamp(0.0, 1.0);
            return Some(Driven {
                value,
                curve: sec_label.unwrap_or_else(|| "Section".into()),
                live: false,
            });
        }
        None
    }

    /// What drives Project Macro `index` at `query_time`, if anything dynamic does.
    pub(crate) fn live_macro_modulation_at(&self, index: u8, query_time: f64) -> Option<Driven> {
        self.driven_value_at(ParamAddress::Macro { index }, query_time)
    }

    /// What drives Project Macro `index` at the current smooth transport time.
    pub(crate) fn live_macro_modulation(
        &self,
        index: u8,
        snapshot: &AudioSnapshot,
    ) -> Option<Driven> {
        self.live_macro_modulation_at(index, self.live_query_time(snapshot))
    }

    /// Evaluate the live normalized value (`0.0..=1.0`) of `address` at `query_time`
    /// if actively driven by a live value, direct `Modulation`, covering section/instance
    /// value, or Macro binding.
    ///
    /// Returns `None` when `address` is purely static at `query_time`.
    pub(crate) fn evaluate_live_param_at(
        &self,
        address: ParamAddress,
        query_time: f64,
    ) -> Option<f32> {
        let project = self.project();
        let step = query_time.max(0.0).floor() as u64;
        let live_values = self.live.live_values();

        // Direct channel-gain modulation (and any live value riding it) compiles to
        // multiplicative `ChannelGainScale` via `evaluate_channel_gain_scale_at`.
        // The fader trim itself still follows section values and macro fan-out.
        let direct_gain_scale = address.is_channel_gain() && project.driver(address).is_some();

        if !direct_gain_scale {
            if self.live.live_value(address).is_some() {
                return project.resolve_param_at(address, Some(step), live_values);
            }
            if let Some(m) = project.driver(address) {
                return project
                    .value_at(m.node, query_time)
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(0.0, 1.0));
            }
        }

        if let Some(native) = project.section_value_at(address, step) {
            if direct_gain_scale {
                let frames = address.as_instrument().map_or(0, |(inst, ip)| {
                    self.total_frames_for_instrument_param(inst, ip)
                });
                return project
                    .normalize_param_native_with_frames(address, native, frames)
                    .map(|v| v.clamp(0.0, 1.0));
            }
            return project.resolve_param_at(address, Some(step), live_values);
        }

        if !matches!(address, ParamAddress::Macro { .. }) {
            if let Some((mac, binding)) = project
                .macros
                .iter()
                .filter_map(|mac| {
                    mac.bindings
                        .iter()
                        .find(|b| b.target == address)
                        .map(|b| (mac, b))
                })
                .max_by_key(|(mac, _)| mac.index)
            {
                if let Some(driven) = self.live_macro_modulation_at(mac.index, query_time) {
                    return Some(binding.evaluate(driven.value).clamp(0.0, 1.0));
                }
                if direct_gain_scale {
                    let x = project.resolve_param_at(
                        ParamAddress::Macro { index: mac.index },
                        Some(step),
                        live_values,
                    )?;
                    return Some(binding.evaluate(x).clamp(0.0, 1.0));
                }
                return project.resolve_param_at(address, Some(step), live_values);
            }
        }

        None
    }

    /// Evaluate the live multiplicative gain scale (`0.0..=1.0`) when a direct `Modulation`
    /// targets `ParamAddress::Channel { channel, param: ChannelParam::Gain }` (compiled
    /// internally as `MixerParamTarget::ChannelGainScale`), honoring any active live value.
    pub(crate) fn evaluate_channel_gain_scale_at(
        &self,
        channel: ChannelRef,
        query_time: f64,
    ) -> Option<f32> {
        let addr = ParamAddress::Channel {
            channel,
            param: ChannelParam::Gain,
        };
        self.project().driver(addr)?;
        self.driven_value_at(addr, query_time)
            .map(|driven| driven.value)
    }

    /// Return formatted Macro labels (`"M1 <name>"`) bound to `address`, in ascending macro index order.
    pub(crate) fn macro_modulator_labels(&self, address: ParamAddress) -> Vec<String> {
        let mut ordered: Vec<&MacroControl> = self
            .project()
            .macros
            .iter()
            .filter(|mac| mac.bindings.iter().any(|b| b.target == address))
            .collect();
        ordered.sort_by_key(|m| m.index);
        ordered
            .into_iter()
            .map(|mac| format!("M{} {}", mac.index + 1, mac.name))
            .collect()
    }

    /// Single point of truth for compact driver pills (`LIVE`, `M1`, Mod name, `§Section`, `Ctrl:Lane`)
    /// surfaced on controlled parameter rows across Rack, Channel, Effect, Lane, and Placement decks.
    pub(crate) fn param_driver_pills(&self, address: ParamAddress) -> Vec<String> {
        let project = self.project();
        let mut pills = Vec::new();

        // A live value is what is heard, so it is named first.
        if self.live.live_value(address).is_some() {
            pills.push("LIVE".into());
        }

        let mut ordered_macros: Vec<&MacroControl> = project
            .macros
            .iter()
            .filter(|mac| mac.bindings.iter().any(|b| b.target == address))
            .collect();
        ordered_macros.sort_by_key(|m| m.index);
        for mac in ordered_macros {
            pills.push(format!("M{}", usize::from(mac.index) + 1));
        }

        for m in project.modulations.iter().filter(|m| m.target == address) {
            let label = if m.name.trim().is_empty() {
                project
                    .node(m.node)
                    .map_or_else(|| "Mod".into(), |n| n.display_name())
            } else {
                m.name.clone()
            };
            pills.push(label);
        }

        let mut seen_sections: HashSet<Id> = HashSet::new();
        for section in &project.sections {
            if section.values.iter().any(|(a, _)| *a == address) && seen_sections.insert(section.id)
            {
                pills.push(format!("§{}", section.name));
            }
        }
        for instance in &project.instances {
            if instance.values.iter().any(|(a, _)| *a == address)
                && seen_sections.insert(instance.section)
            {
                let name = project
                    .section(instance.section)
                    .map_or("Section", |s| s.name.as_str());
                pills.push(format!("‡{name}"));
            }
        }

        if let Some((inst_id, inst_param)) = address.as_instrument() {
            if let Some(inst) = project.instrument(inst_id) {
                for lane in project.lanes.iter().filter(|l| l.instrument == inst_id) {
                    let mut pending: Vec<Id> = lane
                        .placements
                        .iter()
                        .map(|p| p.node)
                        .chain(lane.launch.iter().map(|l| l.node))
                        .chain(
                            project
                                .sheet_items()
                                .filter(|item| item.lane() == lane.id)
                                .filter_map(|item| item.as_play().map(|p| p.node)),
                        )
                        .collect();
                    let mut seen = HashSet::new();
                    let mut found = false;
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
                                    if resolve_control_for_rack(target, &inst.rack).ok()
                                        == Some(inst_param)
                                    {
                                        found = true;
                                        break;
                                    }
                                }
                                pending.push(*main);
                                if matches!(
                                    op,
                                    TransformOp::Every { .. }
                                        | TransformOp::Concat
                                        | TransformOp::Stack
                                ) {
                                    pending.extend_from_slice(side);
                                }
                            }
                            NodeBody::Variation { base, .. } => pending.push(*base),
                            _ => {}
                        }
                    }
                    if found {
                        pills.push(format!("Ctrl:{}", lane.name));
                    }
                }
            }
        }

        pills
    }
}
