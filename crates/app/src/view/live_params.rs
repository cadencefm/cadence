//! Unified live parameter & macro projection evaluator for semantic views.
//!
//! Composes `cadence_core`'s `Project::resolve_param_at` single point of truth with
//! smooth sub-step `ValueMode::Ramp` sampling (`Project::modulation_at`) so every view
//! mirrors exact compiler precedence:
//! `live value → direct modulation → section value → macro fan-out → written constant`.
//!
//! Direct modulation targeting `ParamRef::Out { param: OutParam::Gain }`
//! compiles to multiplicative `OutGainScale` (scaling the fader trim and ducks
//! rather than replacing them), evaluated via [`App::evaluate_rack_gain_scale_at`].
//!
//! All views share [`App::live_query_time`] so modulated curves and meters track
//! smooth sub-step song position (`song_position_smooth`) across loops and live
//! section jumps without desyncing on raw `absolute_step`.
use crate::App;
use cadence_core::dsp::MAX_CHANNEL_GAIN;
use cadence_core::macros::MacroControl;
use cadence_core::material::{Id, PhaseMode};
use cadence_core::mixer::{OutParam, RackModKind, RackModLink, RackModulator, RackRef};
use cadence_core::params::{resolve_control_for_rack, InstrumentParam, ParamRef};
use cadence_core::rack::{module_sample_key, ModuleSampleKey, SamplerParams};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::score::{FrameControls, FrameValue};
use std::collections::{HashMap, HashSet};

/// Per-frame precomputed lookup cache eliminating repeated `sheets()` builds and
/// node-graph walks across multiple controls, module visuals, and patchbay cables.
#[derive(Default)]
pub(crate) struct LiveParamCache<'frame> {
    active_snapshot: Option<&'frame AudioSnapshot>,
    rack_ctrl_pills: HashMap<Id, HashMap<InstrumentParam, Vec<String>>>,
    rack_active_controls: HashMap<Id, HashMap<InstrumentParam, f32>>,
    sampler_frames: HashMap<ModuleSampleKey, Option<LiveFrames>>,
    active_query_bits: Option<u64>,
}

impl<'frame> LiveParamCache<'frame> {
    pub(crate) fn for_snapshot(snapshot: &'frame AudioSnapshot) -> Self {
        Self {
            active_snapshot: (snapshot.playing || snapshot.audition_active).then_some(snapshot),
            ..Self::default()
        }
    }

    fn ensure_query_time(&mut self, query_time: f64) {
        let bits = query_time.to_bits();
        if self.active_query_bits != Some(bits) {
            self.rack_active_controls.clear();
            self.sampler_frames.clear();
            self.active_query_bits = Some(bits);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct LiveFrames {
    pub controls: FrameControls,
    pub params: SamplerParams,
}

/// What a driven parameter is doing at one moment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Driven {
    /// The normalized value in effect (`0.0..=1.0`).
    pub value: f32,
    /// What plays when no live override is held.
    pub driver_label: String,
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
            self.workspace().arrange().step as f64
        }
    }

    /// Label (`‡Section` for instance override, `§Section` for section default) if a
    /// section or instance value covers `target` at `step`.
    pub(crate) fn active_section_value_label(&self, target: ParamRef, step: u64) -> Option<String> {
        let (inst, sec) = self.project().instance_at(step)?;
        if inst.values.iter().any(|(a, _)| *a == target) {
            Some(format!("‡{}", sec.name))
        } else if sec.values.iter().any(|(a, _)| *a == target) {
            Some(format!("§{}", sec.name))
        } else {
            None
        }
    }

    /// What drives `target` at `query_time`: its live value if it has one, otherwise its
    /// direct modulation curve or covering section/instance value. `None` when none of those
    /// drive `target` at `query_time`.
    pub(crate) fn driven_value_at(&self, target: ParamRef, query_time: f64) -> Option<Driven> {
        let project = self.project();
        let step = query_time.max(0.0).floor() as u64;
        let live = self.session().performance().live_value(target);
        let driver = project.driver(target);
        let curve_name = driver.map(|m| {
            project
                .node(m.node)
                .map_or_else(|| m.name.clone(), |n| n.display_name())
        });

        if let Some(value) = live {
            let driver_label = curve_name
                .or_else(|| self.active_section_value_label(target, step))
                .or_else(|| {
                    project
                        .controlling_macro(target)
                        .map(|(mac, _)| format!("M{} {}", mac.index + 1, mac.name))
                })
                .unwrap_or_else(|| {
                    self.read_param_native(target).map_or_else(
                        || "inherited value".to_owned(),
                        |base| format!("Base {}", self.format_param(target, base)),
                    )
                });
            return Some(Driven {
                value: value.clamp(0.0, 1.0),
                driver_label,
                live: true,
            });
        }
        if let Some(driver_label) = curve_name {
            let value = project.modulation_at(
                target,
                query_time,
                self.session().performance().live_values(),
            )?;
            return Some(Driven {
                value,
                driver_label,
                live: false,
            });
        }
        if let Some(native) = project.section_value_at(target, step) {
            let frames = target
                .as_voice()
                .map_or(0, |(rack, ip)| self.total_frames_for_voice_param(rack, ip));
            let value = project
                .normalize_param_native_with_frames(target, native, frames)?
                .clamp(0.0, 1.0);
            return Some(Driven {
                value,
                driver_label: self.active_section_value_label(target, step)?,
                live: false,
            });
        }
        None
    }

    /// What drives Project Macro `index` at `query_time`, if anything dynamic does.
    pub(crate) fn live_macro_modulation_at(&self, index: u8, query_time: f64) -> Option<Driven> {
        self.driven_value_at(ParamRef::Macro { index }, query_time)
    }

    /// Collect active `TransformOp::Control` curve values targeting Voice Rack `rack_id` at
    /// `query_time`, strictly respecting enabled lane flags, active live overrides, solo audition,
    /// and arranged sheet placement bounds (`[played.from, played.until)`).
    ///
    /// Outermost non-bypassed `TransformOp::Control` wins per target, matching compiler order.
    fn collect_active_rack_controls(
        &self,
        rack_id: Id,
        query_time: f64,
    ) -> HashMap<InstrumentParam, f32> {
        let mut out = HashMap::new();
        let project = self.project();
        let Some(patch) = project.voice_patch(rack_id) else {
            return out;
        };
        let step = query_time.max(0.0).floor() as u64;
        let frac = (query_time - query_time.floor()).clamp(0.0, 0.9999);

        let mut active_roots: Vec<(Id, f64)> = Vec::new();
        if let Some(aud) = self.session().performance().audition {
            if aud.rack == rack_id {
                active_roots.push((aud.node, query_time));
            }
            if aud.solo {
                // While solo auditioning, arranged lanes are silent.
                self.collect_chain_control_values(patch, &active_roots, &mut out);
                return out;
            }
        }

        let has_matching_lanes = project
            .lanes
            .iter()
            .any(|l| l.rack == rack_id && self.flags().lane_enabled(l.id));
        if has_matching_lanes {
            let sheets = project.sheets();
            for lane in project.lanes.iter().filter(|l| l.rack == rack_id) {
                if !self.flags().lane_enabled(lane.id) {
                    continue;
                }
                if let (Some(state), Some(from_step)) = (
                    self.session().performance().lane_state(lane.id),
                    self.override_from(lane.id),
                ) {
                    if step >= from_step {
                        let pat_step = match state.entry.phase {
                            PhaseMode::Song => step as i64 + i64::from(state.entry.offset_steps),
                            PhaseMode::Section => {
                                let origin = project
                                    .instance_at(step)
                                    .map_or(0i64, |(si, _)| i64::from(si.start_step));
                                (step as i64 - origin) + i64::from(state.entry.offset_steps)
                            }
                            PhaseMode::Restart => {
                                (step.saturating_sub(from_step)) as i64
                                    + i64::from(state.entry.offset_steps)
                            }
                        };
                        active_roots.push((state.entry.node, pat_step as f64 + frac));
                        continue;
                    }
                }
                if let Some(played) = sheets.at(lane.id, step) {
                    if let Some(place) = played.as_play() {
                        let pat_time = place.pattern_time(step as i64) as f64 + frac;
                        active_roots.push((place.node, pat_time));
                    }
                }
            }
        }

        self.collect_chain_control_values(patch, &active_roots, &mut out);
        out
    }

    fn collect_chain_control_values(
        &self,
        rack: &cadence_core::rack::RackPatch,
        active_roots: &[(Id, f64)],
        out: &mut HashMap<InstrumentParam, f32>,
    ) {
        if active_roots.is_empty() {
            return;
        }
        let project = self.project();
        for &(root_id, pat_time) in active_roots {
            crate::controls::walk_chain_control_stages(
                project,
                std::iter::once(root_id),
                false,
                |_stage_id, target, curve_id, _bypassed| {
                    if let Ok(param) = resolve_control_for_rack(target, rack) {
                        if let std::collections::hash_map::Entry::Vacant(e) = out.entry(param) {
                            if let Some(val) = project
                                .value_at(curve_id, pat_time)
                                .ok()
                                .filter(|v| v.is_finite())
                                .map(|v| v.clamp(0.0, 1.0))
                            {
                                e.insert(val);
                            }
                        }
                    }
                },
            );
        }
    }

    fn collect_rack_control_pills(&self, rack_id: Id) -> HashMap<InstrumentParam, Vec<String>> {
        let mut out: HashMap<InstrumentParam, Vec<String>> = HashMap::new();
        let project = self.project();
        let Some(patch) = project.voice_patch(rack_id) else {
            return out;
        };
        for lane in project.lanes.iter().filter(|l| l.rack == rack_id) {
            let roots = lane
                .placements
                .iter()
                .map(|p| p.node)
                .chain(lane.launch.iter().map(|l| l.node))
                .chain(
                    project
                        .sheet_items()
                        .filter(|item| item.lane() == lane.id)
                        .filter_map(|item| item.as_play().map(|p| p.node)),
                );
            let mut lane_targets: HashSet<InstrumentParam> = HashSet::new();
            crate::controls::walk_chain_control_stages(
                project,
                roots,
                false,
                |_stage_id, target, _curve_id, _bypassed| {
                    if let Ok(param) = resolve_control_for_rack(target, patch) {
                        lane_targets.insert(param);
                    }
                },
            );
            if !lane_targets.is_empty() {
                let pill = format!("Ctrl:{}", lane.name);
                for param in lane_targets {
                    out.entry(param).or_default().push(pill.clone());
                }
            }
        }
        out
    }

    /// Resolve both sampler regions once per module and playback instant.
    pub(super) fn live_sampler_frames(
        &self,
        key: ModuleSampleKey,
        time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<LiveFrames> {
        cache.ensure_query_time(time);
        *cache.sampler_frames.entry(key).or_insert_with(|| {
            let decoded = self.rack_sample(key)?.frames;
            if decoded == 0 {
                return None;
            }
            let controls = self.project().sampler_controls_at(
                key.rack_id,
                key.zone_id,
                key.module_id,
                time,
                self.session().performance().live_values(),
            );
            if controls == FrameControls::default() {
                return None;
            }
            let mut params = self
                .sampler_module_at(key.rack_id, key.zone_id, key.module_id)?
                .params();
            params.apply_frame_controls(controls, decoded);
            Some(LiveFrames { controls, params })
        })
    }

    pub(super) fn live_frame_readout(
        &self,
        address: ParamRef,
        time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<(usize, f32)> {
        let ParamRef::Module {
            rack,
            zone,
            module,
            param,
        } = address
        else {
            return None;
        };
        if !param.is_frame_based() {
            return None;
        }
        let key = module_sample_key(rack, zone, module);
        let resolved = self.live_sampler_frames(key, time, cache)?;
        if resolved.controls.get(param) == FrameValue::Written {
            return None;
        }
        resolved
            .params
            .frame_readout(param, self.rack_sample(key)?.frames)
    }

    /// Evaluate the live normalized value (`0.0..=1.0`) of `address` at `query_time`
    /// if actively driven by a live value, direct `Modulation`, covering section/instance
    /// value, Macro binding, or active `TransformOp::Control` curve.
    ///
    /// Returns `None` when `address` is purely static at `query_time`.
    pub(crate) fn evaluate_live_param_cached(
        &self,
        address: ParamRef,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<f32> {
        if address.is_frame_based() {
            if self.total_frames_for_param(address) == 0 {
                return None;
            }
            if let Some((_, value)) = self.live_frame_readout(address, query_time, cache) {
                return Some(value);
            }
        }
        let base_live = self.evaluate_base_live_param_inner(address, query_time, cache);
        if let Some(delta) = self.rack_mod_delta_at(address, query_time, cache) {
            let base = base_live.or_else(|| self.read_param_normalized(address))?;
            return Some((base + delta).clamp(0.0, 1.0));
        }

        base_live
    }

    fn evaluate_base_live_param_inner(
        &self,
        address: ParamRef,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<f32> {
        let project = self.project();
        let step = query_time.max(0.0).floor() as u64;
        let live_values = self.session().performance().live_values();

        // Direct out-gain modulation (and any live value riding it) compiles to
        // multiplicative `OutGainScale` via `evaluate_rack_gain_scale_at`.
        // The fader trim itself still follows section values and macro fan-out.
        let direct_gain_scale = address.is_out_gain() && project.driver(address).is_some();

        if !direct_gain_scale {
            if self.session().performance().live_value(address).is_some() {
                return project.resolve_param_at(address, Some(step), live_values);
            }
            if let Some(value) = project.modulation_at(address, query_time, live_values) {
                return Some(value);
            }
        }

        if let Some(native) = project.section_value_at(address, step) {
            if direct_gain_scale {
                let frames = address
                    .as_voice()
                    .map_or(0, |(rack, ip)| self.total_frames_for_voice_param(rack, ip));
                return project
                    .normalize_param_native_with_frames(address, native, frames)
                    .map(|v| v.clamp(0.0, 1.0));
            }
            return project.resolve_param_at(address, Some(step), live_values);
        }

        if let Some((mac, binding)) = project.controlling_macro(address) {
            if let Some(driven) = self.live_macro_modulation_at(mac.index, query_time) {
                return Some(binding.evaluate(driven.value).clamp(0.0, 1.0));
            }
            if direct_gain_scale {
                let x = project.resolve_param_at(
                    ParamRef::Macro { index: mac.index },
                    Some(step),
                    live_values,
                )?;
                return Some(binding.evaluate(x).clamp(0.0, 1.0));
            }
            return project.resolve_param_at(address, Some(step), live_values);
        }

        if let Some((rack_id, inst_param)) = address.as_voice() {
            cache.ensure_query_time(query_time);
            let map = cache
                .rack_active_controls
                .entry(rack_id)
                .or_insert_with(|| self.collect_active_rack_controls(rack_id, query_time));
            return map.get(&inst_param).copied();
        }

        None
    }

    /// Effective module controls shared by the signal preview and the Rack card's curve.
    pub(super) fn effective_rack_mod_kind(
        &self,
        rack: RackRef,
        source: &RackModulator,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> RackModKind {
        let mut kind = source.kind;
        for &param in source.kind.params() {
            let address = ParamRef::RackMod {
                rack,
                modulator: source.id,
                param,
            };
            if let Some(norm) = self.evaluate_base_live_param_inner(address, query_time, cache) {
                kind.write_normalized(param, norm);
            }
        }
        kind
    }

    /// Read the actual signed rack output during playback or audition. Stateful envelopes,
    /// retriggered LFOs and sample-and-hold values cannot be reconstructed from song time.
    /// With transport stopped, only the analytical LFO curve has a cursor preview.
    fn rack_mod_signal(
        &self,
        rack: RackRef,
        source: &RackModulator,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<f32> {
        if source.bypassed {
            return None;
        }
        if let Some(snapshot) = cache.active_snapshot {
            return snapshot.rack_mod_output(rack, source.id);
        }
        let kind = self.effective_rack_mod_kind(rack, source, query_time, cache);
        let RackModKind::Lfo(lfo) = kind else {
            return None;
        };
        let bpm = self.project().tempo_at(
            query_time.max(0.0).floor() as u64,
            self.session().performance().live_values(),
        );
        Some(lfo.eval_at_steps(query_time, bpm) as f32)
    }

    fn rack_mod_delta_at(
        &self,
        address: ParamRef,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> Option<f32> {
        let (rack_ref, target) = self.rack_mod_target(address)?;
        let rack = self.project().rack_ref(rack_ref)?;
        rack.mod_links
            .iter()
            .filter(|link| link.target == target)
            .filter_map(|link| {
                let source = rack.modulator(link.from_mod)?;
                let signal = self.rack_mod_signal(rack_ref, source, query_time, cache)?;
                let amount_addr = ParamRef::RackModLink {
                    rack: rack_ref,
                    link: link.id,
                };
                let amount = self
                    .evaluate_base_live_param_inner(amount_addr, query_time, cache)
                    .map(RackModLink::denormalize_amount)
                    .unwrap_or(link.amount);
                let delta = signal * amount;
                delta.is_finite().then_some(delta)
            })
            .reduce(|sum, delta| sum + delta)
    }

    /// Collect names of non-bypassed rack-level modulators (`Lfo` or `Env`) linked to `address`.
    fn rack_mod_source_labels(&self, address: ParamRef) -> Vec<String> {
        let Some((rack_ref, target)) = self.rack_mod_target(address) else {
            return Vec::new();
        };
        let Some(rack) = self.rack_ref(rack_ref) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for link in &rack.mod_links {
            if link.target == target {
                if let Some(m) = rack.modulator(link.from_mod) {
                    if !m.bypassed && !out.contains(&m.name) {
                        out.push(m.name.clone());
                    }
                }
            }
        }
        out
    }

    /// Evaluate the live multiplicative gain scale (`0.0..=1.0`) when a direct `Modulation`
    /// targets `ParamRef::Out { rack, param: OutParam::Gain }` (compiled
    /// internally as `MixerParamTarget::OutGainScale`), honoring any active live value.
    pub(crate) fn evaluate_rack_gain_scale_at(
        &self,
        rack: RackRef,
        query_time: f64,
    ) -> Option<f32> {
        let addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        self.project().driver(addr)?;
        self.driven_value_at(addr, query_time)
            .map(|driven| driven.value)
    }

    /// Single point of truth for effective live linear Rack Out gain (`0.0..=MAX_CHANNEL_GAIN`),
    /// composing static `base_gain`, any live/section/macro fader trim (`evaluate_live_param_cached`),
    /// and any multiplicative `OutGainScale` modulation (`evaluate_rack_gain_scale_at`).
    ///
    /// Returns `(effective_gain, automated_gain_scale, is_dynamic)`.
    pub(crate) fn evaluate_effective_rack_gain_at(
        &self,
        rack: RackRef,
        base_gain: f32,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> (f32, Option<f32>, bool) {
        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        let trim_gain = self
            .evaluate_live_param_cached(gain_addr, query_time, cache)
            .map(|v| OutParam::Gain.denormalize(v));
        let scale = self.evaluate_rack_gain_scale_at(rack, query_time);
        match (trim_gain, scale) {
            (Some(tg), Some(sc)) => ((tg * sc).clamp(0.0, MAX_CHANNEL_GAIN), Some(sc), true),
            (Some(tg), None) => (tg.clamp(0.0, MAX_CHANNEL_GAIN), None, true),
            (None, Some(sc)) => (
                (base_gain * sc).clamp(0.0, MAX_CHANNEL_GAIN),
                Some(sc),
                true,
            ),
            (None, None) => (base_gain.clamp(0.0, MAX_CHANNEL_GAIN), None, false),
        }
    }

    /// Unified live modulator / driver label list for a Mixer Rack parameter (`Gain` or `Pan`),
    /// surfacing `LIVE`, direct modulation curves, covering `§Section` / `‡Instance` values via
    /// [`App::driven_value_at`], and bound Project Macro labels (`M1 <name>`).
    pub(crate) fn rack_modulator_labels(&self, address: ParamRef, query_time: f64) -> Vec<String> {
        let project = self.project();
        let step = query_time.max(0.0).floor() as u64;
        let driven = self.driven_value_at(address, query_time);
        let mut labels = Vec::new();
        let mut push_unique = |label: String| {
            if !labels.iter().any(|existing| existing == &label) {
                labels.push(label);
            }
        };

        if driven.as_ref().is_some_and(|d| d.live) {
            push_unique("LIVE".into());
        }

        for m in project.modulations.iter().filter(|m| m.target == address) {
            let name = project
                .node(m.node)
                .map_or_else(|| "missing".into(), |n| n.display_name());
            push_unique(name);
        }

        if let Some(sec_label) = self.active_section_value_label(address, step) {
            push_unique(sec_label);
        }

        for mac_label in self.macro_modulator_labels(address) {
            push_unique(mac_label);
        }

        for rmod_label in self.rack_mod_source_labels(address) {
            push_unique(rmod_label);
        }

        labels
    }

    /// Return formatted Macro labels (`"M1 <name>"`) bound to `address`, in ascending macro index order.
    pub(crate) fn macro_modulator_labels(&self, address: ParamRef) -> Vec<String> {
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

    /// Single point of truth for compact driver pills (`LIVE`, `M1`, Mod name, `§Section`, `‡Section`, `Ctrl:Lane`)
    /// surfaced on controlled parameter rows across Rack, Channel, Effect, Lane, and Placement decks,
    /// caching per-instrument node graph walks across rows in `cache`.
    pub(crate) fn param_driver_pills_cached(
        &self,
        address: ParamRef,
        cache: &mut LiveParamCache,
    ) -> Vec<String> {
        let project = self.project();
        let mut pills = Vec::new();

        // A live value is what is heard, so it is named first.
        if self.session().performance().live_value(address).is_some() {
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

        if let Some((rack_id, inst_param)) = address.as_voice() {
            let map = cache
                .rack_ctrl_pills
                .entry(rack_id)
                .or_insert_with(|| self.collect_rack_control_pills(rack_id));
            if let Some(ctrl_pills) = map.get(&inst_param) {
                pills.extend(ctrl_pills.iter().cloned());
            }
        }

        for rmod_label in self.rack_mod_source_labels(address) {
            if !pills.contains(&rmod_label) {
                pills.push(rmod_label);
            }
        }

        pills
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;
    use cadence_core::mixer::{Rack, RackModTarget};
    use cadence_core::rack::{LfoModule, LfoShape};
    use cadence_core::runtime::{RackMeter, RackModOutput};

    #[test]
    fn playing_and_audition_use_signed_modulator_outputs_while_stopped_previews_only_the_lfo() {
        let mut project = Project::empty();
        let mut rack = Rack::bus(9, "Bus");
        let owner = RackRef::Rack(rack.id);
        let mut lfo = RackModulator::lfo(15, "Shimmer");
        lfo.kind = RackModKind::Lfo(LfoModule {
            shape: LfoShape::Sine,
            sync: true,
            division_steps: 4.,
            bipolar: true,
            retrigger: true,
            ..LfoModule::default()
        });
        rack.modulators = vec![lfo, RackModulator::env(3, "Accent")];
        let target = RackModTarget::Out {
            param: OutParam::Pan,
        };
        rack.mod_links = vec![
            RackModLink::new(1, 15, target, 0.2),
            RackModLink::new(2, 3, target, 0.1),
        ];
        project.racks.push(rack);
        let app = App::new_in_memory(project, "modulation.json".into()).unwrap();
        let mut meter = RackMeter {
            rack: owner,
            ..Default::default()
        };
        meter.modulators[2] = RackModOutput::new(15, -1.);
        meter.modulators[5] = RackModOutput::new(3, 1.);
        let mut snapshot = AudioSnapshot {
            playing: true,
            rack_meters: vec![meter],
            ..Default::default()
        };
        let projected = |snapshot: &AudioSnapshot| {
            let mut cache = LiveParamCache::for_snapshot(snapshot);
            app.evaluate_live_param_cached(
                ParamRef::Out {
                    rack: owner,
                    param: OutParam::Pan,
                },
                1.,
                &mut cache,
            )
        };
        assert!((projected(&snapshot).unwrap() - 0.4).abs() < 1e-5);
        snapshot.rack_meters[0].modulators[5] = RackModOutput::new(3, 0.);
        assert!((projected(&snapshot).unwrap() - 0.3).abs() < 1e-5);
        snapshot.playing = false;
        snapshot.audition_active = true;
        assert!((projected(&snapshot).unwrap() - 0.3).abs() < 1e-5);
        snapshot.audition_active = false;
        assert!((projected(&snapshot).unwrap() - 0.7).abs() < 1e-5);
        snapshot.playing = true;
        snapshot.rack_meters.clear();
        assert_eq!(projected(&snapshot), None);
    }
}
