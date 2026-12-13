//! Single source of truth for resolving, parsing, formatting, nudging, and mapping
//! `ParamRef` and parameter text values across controls, typed actions, MIDI,
//! Macros, Rack zones/modules/cables, score parameters (`Node`, `Lane`, `Song`, `Section`),
//! authoring drafts, and value/step editors.
mod score;
use super::*;
use cadence_core::filter_patterns::{FilterGrooveCatalog, FILTER_ENV_PATTERN_COUNT};
use cadence_core::rack::module_sample_key;
pub use score::{PinScope, ScoreControl, ScorePin};

/// Maximum addressable Filter rhythmic envelope groove bank slots (`00..=127`).
pub(crate) const FILTER_BANK_COUNT: usize = FILTER_ENV_PATTERN_COUNT;
pub(crate) const FILTER_BANK_MAX_INDEX: u8 = (FILTER_BANK_COUNT - 1) as u8;

pub(crate) use cadence_core::params::{parse_ms, parse_normalized, parse_percent};

#[cfg(test)]
use cadence_core::params::parse_pan;

/// A parameter descriptor bound to the media and groove bank of this session.
/// Reading and editing a sampler use the same decoded frame count.
#[derive(Clone, Copy)]
pub(crate) struct Parameter<'a> {
    pub(crate) spec: ParamSpec<'a>,
    frames: usize,
    grooves: &'a FilterGrooveCatalog,
}

impl Parameter<'_> {
    pub(crate) fn format(self, native: f32) -> String {
        self.spec.format(native, self.frames, self.grooves)
    }

    pub(crate) fn normalize(self, native: f32) -> Option<f32> {
        self.spec.normalize(native, self.frames)
    }

    pub(crate) fn native_at(self, position: f32) -> Result<f32> {
        ensure!(position.is_finite(), "Parameter value must be finite");
        self.spec
            .denormalize(position.clamp(0.0, 1.0), self.frames)
            .context("Parameter requires loaded sample frames")
    }

    pub(crate) fn nudge(self, current: f32, direction: i8, coarse: bool) -> f32 {
        self.spec
            .nudge_native(current, direction, coarse, self.frames, self.grooves)
    }

    pub(crate) fn nudge_position(self, current: f32, direction: i32, coarse: bool) -> f32 {
        self.spec
            .nudge_normalized(current, direction, coarse, self.frames, self.grooves)
    }
}

use cadence_core::macros::MacroControl;
use cadence_core::mixer::EffectKind;
use cadence_core::rack::SamplerModule;
pub(crate) fn sampler_module(
    project: &Project,
    key: cadence_core::rack::ModuleSampleKey,
) -> Option<&SamplerModule> {
    let module = project
        .voice_patch(key.rack_id)?
        .zone(key.zone_id)?
        .module(key.module_id)?;
    match &module.kind {
        ModuleKind::Sampler(sampler) => Some(sampler),
        _ => None,
    }
}

pub(crate) fn groove_edit(project: &Project, device: Id, pattern: u8) -> Result<Edit> {
    let (_, effect) = project.device(device).context("Effect missing")?;
    let EffectKind::Filter(mut patch) = effect.kind else {
        bail!("Effect #{device} is not a filter");
    };
    patch.env_pattern = pattern;
    patch.env_node_id = None;
    Ok(Edit::UpdateEffect {
        device,
        name: None,
        bypassed: None,
        kind: Some(EffectKind::Filter(patch)),
    })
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

/// The project, performance and loaded media for one parameter query.
#[derive(Clone, Copy)]
pub struct Parameters<'a> {
    project: &'a Project,
    performance: &'a cadence_core::live::Performance,
    assets: &'a AssetCatalogs,
    samples: &'a crate::controller::dispatch::playback::assets::ResolvedSamples,
    query_time: f64,
}

impl<'a> Parameters<'a> {
    pub(crate) fn for_edit(playback: &'a Playback, assets: &'a AssetCatalogs, step: u32) -> Self {
        let query = if playback.playing() {
            playback.song_step_heard()
        } else {
            u64::from(step)
        };
        Self::new(
            playback.document().project(),
            playback.performance(),
            assets,
            query as f64,
        )
    }

    pub(crate) fn for_authored_edit(
        playback: &'a Playback,
        assets: &'a AssetCatalogs,
        step: u32,
    ) -> Self {
        let query = if playback.playing() {
            playback.song_step_heard()
        } else {
            u64::from(step)
        };
        let document = playback.document();
        Self {
            project: document.authored_project(),
            performance: playback.performance(),
            assets,
            samples: document.authored_samples(assets),
            query_time: query as f64,
        }
    }

    pub(crate) fn new(
        project: &'a Project,
        performance: &'a cadence_core::live::Performance,
        assets: &'a AssetCatalogs,
        query_time: f64,
    ) -> Self {
        Self {
            project,
            performance,
            assets,
            samples: assets.resolved(),
            query_time,
        }
    }

    pub(crate) fn project(&self) -> &'a Project {
        self.project
    }
    pub(crate) fn query_step(&self) -> u64 {
        self.query_time.max(0.0).floor() as u64
    }
    pub(crate) fn live_values(&self) -> &[(ParamRef, f32)] {
        self.performance.live_values()
    }
    pub(crate) fn live_value(&self, target: ParamRef) -> Option<f32> {
        self.performance.live_value(target)
    }
}

impl Parameters<'_> {
    fn bind_parameter<'a>(&'a self, spec: ParamSpec<'a>) -> Parameter<'a> {
        Parameter {
            frames: self.total_frames_for_param(spec.address()),
            grooves: self.assets.filter_grooves(),
            spec,
        }
    }

    fn display_parameter(&self, address: ParamRef) -> Parameter<'_> {
        self.bind_parameter(self.project.param_spec_or_fallback(address))
    }

    pub(crate) fn editable_parameter(&self, address: ParamRef) -> Result<Parameter<'_>> {
        let spec = match address {
            // The first change to a valid empty macro slot creates its definition.
            ParamRef::Macro { index } => {
                ensure!(
                    usize::from(index) < cadence_core::material::MAX_PROJECT_MACROS,
                    "Macro index {} exceeds 0..{}",
                    index,
                    cadence_core::material::MAX_PROJECT_MACROS
                );
                self.project.param_spec_or_fallback(address)
            }
            _ => self
                .project
                .param_spec(address)
                .context("Parameter target missing")?,
        };
        Ok(self.bind_parameter(spec))
    }

    pub(crate) fn param_is_disabled_in_ui(&self, address: ParamRef) -> bool {
        match address {
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } if param.is_frame_based() => self.module_sample_frames(rack, zone, module) == 0,
            _ => false,
        }
    }

    /// Total decoded sample frames for a Sampler module `(rack, zone_id, module_id)`,
    /// or `0` if none/unloaded.
    pub(crate) fn module_sample_frames(&self, rack: Id, zone_id: u16, module_id: u16) -> usize {
        self.samples
            .sample(module_sample_key(rack, zone_id, module_id))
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

    pub(crate) fn total_frames_for_param(&self, address: ParamRef) -> usize {
        address
            .as_voice()
            .map_or(0, |(rack, ip)| self.total_frames_for_voice_param(rack, ip))
    }

    /// Whether any active `TransformOp::Control` transform reachable from a lane naming
    /// `address`'s Voice Rack resolves to `address`.
    pub(crate) fn param_has_note_control(&self, address: ParamRef) -> bool {
        self.project.param_has_note_control(address)
    }

    /// Check whether `address` is driven by a Modulation, Section/Instance value, Macro binding,
    /// active live value, or per-note `TransformOp::Control` lock.
    pub(crate) fn param_is_controlled(&self, address: ParamRef) -> bool {
        self.project.is_driven(address)
            || self.performance.live_value(address).is_some()
            || self.param_has_note_control(address)
    }

    /// Read the written native-unit value at any `ParamRef` (all 12 variants).
    /// Optional inherited slots (`Lane { Feel }`, `Section { Tempo | Feel }`) return `None`
    /// when unset.
    pub fn read_param_native(&self, address: ParamRef) -> Option<f32> {
        self.project.read_param_native(address)
    }

    /// Voice feel can inherit from a lane or the song. Other absent values,
    /// including section conductor slots, use the descriptor's native default.
    pub(crate) fn effective_base_native(&self, address: ParamRef) -> Option<f32> {
        if let Some(value) = self.read_param_native(address) {
            return Some(value);
        }
        let project = self.project;
        match address {
            ParamRef::Lane {
                lane,
                slot: VoiceSlotParam::Feel,
            } => project.lane(lane).map(|_| project.feel.unwrap_or(0.0)),
            ParamRef::Placement {
                placement,
                slot: VoiceSlotParam::Feel,
            } => project.any_placement(placement).map(|(lane_id, _)| {
                project
                    .lane(lane_id)
                    .and_then(|l| l.voice.feel)
                    .or(project.feel)
                    .unwrap_or(0.0)
            }),
            _ => None,
        }
    }

    /// Normalize the written value using the same descriptor as hand edits.
    pub fn read_param_normalized(&self, address: ParamRef) -> Option<f32> {
        self.normalized_for_native(address, self.read_param_native(address)?)
    }

    pub(crate) fn parameter_readout(&self, address: ParamRef) -> (String, Option<f32>) {
        let Some(native) = self.read_param_native(address) else {
            return ("—".into(), None);
        };
        let param = self.display_parameter(address);
        (param.format(native), param.normalize(native))
    }

    /// Format an effect parameter's native value using this session's loaded `FilterGrooveCatalog`.
    pub(crate) fn format_effect_param_native(&self, param: EffectParam, value: f32) -> String {
        param.format_native(value, self.assets.filter_grooves())
    }

    pub fn format_param(&self, address: ParamRef, native: f32) -> String {
        self.display_parameter(address).format(native)
    }

    pub(crate) fn format_param_normalized_value(&self, address: ParamRef, norm: f32) -> String {
        let param = self.display_parameter(address);
        param
            .spec
            .format_normalized(norm, param.frames, param.grooves)
    }

    pub fn format_param_compact_dial(&self, address: ParamRef, native: f32) -> String {
        let param = self.display_parameter(address);
        param
            .spec
            .format_compact_dial(native, param.frames, param.grooves)
    }

    pub fn resolve_param_normalized_display(
        &self,
        address: ParamRef,
        norm: f32,
    ) -> Result<(f32, String, String)> {
        let param = self.editable_parameter(address)?;
        let native = param.native_at(norm)?;
        Ok((native, self.param_label(address), param.format(native)))
    }

    /// Human-readable target label for any [`ParamRef`].
    pub fn param_label(&self, address: ParamRef) -> String {
        self.project.param_label(address)
    }

    /// Resolve `(target_kind, human_readable_label)` for any [`ParamRef`].
    pub(crate) fn format_macro_target(
        &self,
        address: ParamRef,
    ) -> (cadence_core::params::ParamTargetKind, String) {
        (address.target_kind(), self.param_label(address))
    }

    /// Human-readable status description after setting `address` to native `value`.
    pub(crate) fn describe_param(&self, address: ParamRef, value: f32) -> String {
        format!(
            "{} → {}",
            self.param_label(address),
            self.format_param(address, value)
        )
    }

    /// Parse native text input for any [`ParamRef`], honoring unified pan, cable, `%`,
    /// note-name, and score-parameter forms.
    pub fn parse_param_native(&self, address: ParamRef, raw: &str) -> Result<f32> {
        let parameter = self.editable_parameter(address)?;
        parameter.spec.parse(raw, parameter.grooves)
    }

    /// Human-readable accepted units hint for unified `ValueInput` exact entry.
    pub(crate) fn param_units_hint(&self, address: ParamRef) -> &'static str {
        self.display_parameter(address).spec.units_hint
    }

    /// Step a normalized parameter value (`0.0..=1.0`) by `dir` parameter-native fine/coarse
    /// increments and return the next clamped normalized value.
    pub fn param_native_nudge_normalized(
        &self,
        address: ParamRef,
        current_norm: f32,
        dir: i32,
        coarse: bool,
    ) -> f32 {
        self.display_parameter(address)
            .nudge_position(current_norm, dir, coarse)
    }

    /// Title, subtitle badge, and current display readout for unified `ValueInput` on `address`.
    pub(crate) fn param_value_input_meta(&self, address: ParamRef) -> (String, String, String) {
        let full_label = self.param_label(address);
        let badge = address.badge().to_string();
        let current = if let Some(live) = self.performance.live_value(address) {
            self.format_param_normalized_value(address, live)
        } else {
            self.read_param_native(address)
                .map(|v| self.format_param(address, v))
                .unwrap_or_else(|| {
                    if address.is_clearable() {
                        "Inherited".into()
                    } else {
                        "—".into()
                    }
                })
        };
        (full_label, badge, current)
    }

    /// If `address` is bound to one or more Project Macros, return a concise status suffix
    /// naming the driving Macro(s) and the currently effective live value.
    pub(crate) fn macro_override_status_suffix(&self, address: ParamRef) -> Option<String> {
        let labels = self.macro_modulator_labels(address);
        if labels.is_empty() {
            return None;
        }
        let query_step = self.query_step();
        let live = self
            .project
            .resolve_param_at(address, Some(query_step), self.performance.live_values())
            .map(|norm| self.format_param_normalized_value(address, norm));
        let drivers = labels.join(", ");
        Some(match live {
            Some(val) => format!(" · driven by {drivers} ({val}) · adjust in Macros"),
            None => format!(" · driven by {drivers} · adjust in Macros"),
        })
    }

    /// Knob pickup, discrete clicks and keyboard adjustments start at the
    /// value owned by this control. A gain curve leaves its fader trim alone.
    pub(crate) fn hand_position(&self, address: ParamRef) -> Option<f32> {
        if let Some(target) = self.driven_target(address) {
            self.ride_position(target)
        } else {
            self.read_param_normalized(address)
        }
    }

    pub(crate) fn ride_position(&self, target: ParamRef) -> Option<f32> {
        self.performance
            .live_value(target)
            .or_else(|| self.driven_now(target).map(|driven| driven.value))
            .or_else(|| self.read_param_normalized(target))
    }

    /// Authoritative default native value for any [`ParamRef`], derived from [`ParamSpec`].
    pub(crate) fn default_param_native(&self, address: ParamRef) -> Option<f32> {
        self.editable_parameter(address)
            .ok()
            .map(|param| param.spec.default_native)
    }

    /// The normalized position (`0.0..=1.0`) of `native` on the control at `address`
    /// (honoring frame-based Sampler modules).
    pub(crate) fn normalized_for_native(&self, address: ParamRef, native: f32) -> Option<f32> {
        self.editable_parameter(address).ok()?.normalize(native)
    }

    /// Hand edits follow active rides and direct curves. Macro gestures also follow
    /// section and instance pins. Gain curves leave the fader trim editable.
    pub(crate) fn driven_target(&self, address: ParamRef) -> Option<ParamRef> {
        let riding = self.performance.live_value(address).is_some();
        let project = self.project;
        let replaced = match address {
            ParamRef::Macro { .. } => project.is_driven(address),
            _ => !address.is_out_gain() && project.driver(address).is_some(),
        };
        (riding || replaced).then_some(address)
    }

    /// Label (`‡Section` for instance override, `§Section` for section default) if a
    /// section or instance value covers `target` at `step`.
    pub(crate) fn active_section_value_label(&self, target: ParamRef, step: u64) -> Option<String> {
        let (inst, sec) = self.project.instance_at(step)?;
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
        let project = self.project;
        let step = query_time.max(0.0).floor() as u64;
        let live = self.performance.live_value(target);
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
            let value =
                project.modulation_at(target, query_time, self.performance.live_values())?;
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

    /// Return formatted Macro labels (`"M1 <name>"`) bound to `address`, in ascending macro index order.
    pub(crate) fn macro_modulator_labels(&self, address: ParamRef) -> Vec<String> {
        let mut ordered: Vec<&MacroControl> = self
            .project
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

    pub(crate) fn driven_now(&self, target: ParamRef) -> Option<Driven> {
        self.driven_value_at(target, self.query_time)
    }

    pub(crate) fn ride_label(&self, target: ParamRef, name: &str, value: f32) -> String {
        let formatted = self.format_param_normalized_value(target, value);
        match self.driven_now(target) {
            Some(driven) => format!("{name} live at {formatted} over {}", driven.driver_label),
            None => format!("{name} live at {formatted}"),
        }
    }

    pub(crate) fn build_param_edits(
        &self,
        address: ParamRef,
        value: f32,
        default_label: String,
    ) -> Result<(Vec<Edit>, String)> {
        let edits = self.param_edits(address, value)?;
        let label = match edits.as_slice() {
            [Edit::SetFeel { amount: None }] => "Song feel is straight".into(),
            _ => default_label,
        };
        Ok((edits, label))
    }

    pub(crate) fn param_edits(&self, address: ParamRef, value: f32) -> Result<Vec<Edit>> {
        if let ParamRef::Macro { index } = address {
            return Ok(vec![Edit::SetMacroValue { index, value }]);
        }
        if let ParamRef::Module {
            rack,
            zone,
            module,
            param: ModuleParam::LoopMode,
        } = address
        {
            let frames = self.module_sample_frames(rack, zone, module);
            let edits = sampler_module(self.project, module_sample_key(rack, zone, module))
                .context("Sampler module missing")?
                .params()
                .loop_mode_changes(value, frames)?
                .map(|(param, value)| Edit::SetParam {
                    address: ParamRef::Module {
                        rack,
                        zone,
                        module,
                        param,
                    },
                    value,
                })
                .collect();
            return Ok(edits);
        }

        if let ParamRef::Effect {
            device,
            param: EffectParam::EnvPattern,
        } = address
        {
            if self.project.device(device).is_some_and(|(_, effect)| matches!(
                effect.kind, cadence_core::mixer::EffectKind::Filter(patch) if patch.env_node_id.is_some()
            )) {
                ensure!(value.is_finite(), "Parameter value must be finite");
                let pattern = value.round().clamp(0.0, f32::from(FILTER_BANK_MAX_INDEX)) as u8;
                return Ok(vec![groove_edit(self.project, device, pattern)?]);
            }
        }
        if let ParamRef::Song {
            slot: cadence_core::params::ConductorSlotParam::Feel,
        } = address
        {
            if value <= 0.0 {
                return Ok(vec![Edit::SetFeel { amount: None }]);
            }
        }

        Ok(vec![Edit::SetParam { address, value }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sampler_kit(zone_count: u16, frames: usize) -> App {
        let mut patch = RackPatch::default_sampler();
        patch.clear_panel_pins();
        let zones = (1..=zone_count)
            .map(|id| {
                let path = if id == zone_count {
                    "tone.wav"
                } else {
                    "missing.wav"
                };
                let mut zone = RackZone::sample_pad(id, format!("Pad {id}"), id as u8 + 35, path);
                zone.update_first_sampler(|smp| {
                    smp.sample_start = 100;
                    smp.sample_end = frames - 100;
                    smp.loop_start = 125;
                    smp.loop_end = frames - 150;
                })
                .unwrap();
                zone
            })
            .collect();
        patch.replace_zones(zones).unwrap();
        let mut project = Project::empty();
        project.racks.push(Rack::voice(1, "Sampler", patch));
        sampler_app(project, frames)
    }

    fn sampler_app(project: Project, frames: usize) -> App {
        let io = Arc::new(MemoryHostIo::new("/virtual"));
        use cadence_core::sampler::{SampleData, SampleMetadata};
        io.insert_sample(
            "/virtual/tone.wav",
            Arc::new(SampleData {
                name: "tone.wav".into(),
                path_label: "tone.wav".into(),
                resolved_path: "/virtual/tone.wav".into(),
                sample_rate: 48_000,
                channels: 1,
                frames,
                left: vec![0.2_f32; frames].into_boxed_slice(),
                right: None,
                peaks: vec![(0.2_f32, -0.2_f32); 16].into_boxed_slice(),
                meta: SampleMetadata::default(),
            }),
        );
        App::new_with_host_io(project, "/virtual/sampler.json".into(), io).unwrap()
    }

    #[test]
    fn sampler_parameters_follow_the_decoded_zone_and_respect_paired_bounds() {
        let app = sampler_kit(32, 4_000);
        let project = app.document().project().clone();
        let at = |zone, param| ParamRef::Module {
            rack: 1,
            zone,
            module: 1,
            param,
        };
        for (start, end, low, high) in [
            (ModuleParam::SampleStart, ModuleParam::SampleEnd, 100, 3900),
            (ModuleParam::LoopStart, ModuleParam::LoopEnd, 125, 3850),
        ] {
            let unloaded = at(1, end);
            assert_eq!(app.parameters().normalized_for_native(unloaded, 0.0), None);
            assert!(app
                .parameters()
                .resolve_param_normalized_display(unloaded, 0.9)
                .is_err());
            let start = at(32, start);
            let end = at(32, end);
            assert_eq!(app.parameters().normalized_for_native(end, 0.0), Some(1.0));
            assert_eq!(app.parameters().format_param(end, 0.0), "4000");
            for (address, norm, bound) in [(start, 1.0, high - 1), (end, 0.0, low + 1)] {
                let (native, _, display) = app
                    .parameters()
                    .resolve_param_normalized_display(address, norm)
                    .unwrap();
                assert_eq!(native, bound as f32);
                assert_eq!(display, bound.to_string());
                assert_eq!(
                    app.parameters().normalized_for_native(address, native),
                    Some(bound as f32 / 4_000.0)
                );
            }
            for (coarse, step) in [(false, 16.0), (true, 160.0)] {
                assert_eq!(
                    app.parameters()
                        .editable_parameter(end)
                        .unwrap()
                        .nudge(0.0, -1, coarse),
                    4_000.0 - step
                );
                assert_eq!(
                    app.parameters()
                        .editable_parameter(start)
                        .unwrap()
                        .nudge(1_000.0, 1, coarse),
                    1_000.0 + step
                );
                assert_eq!(
                    app.parameters()
                        .param_native_nudge_normalized(end, 0.5, -2, coarse),
                    (2_000.0 - 2.0 * step) / 4_000.0
                );
            }
        }
        let mode = at(32, ModuleParam::LoopMode);
        assert_eq!(
            app.parameters()
                .param_native_nudge_normalized(mode, 0.0, -1, false),
            1.0
        );
        assert_eq!(
            app.parameters()
                .param_native_nudge_normalized(mode, 1.0, 1, true),
            0.0
        );
        assert_eq!(app.document().project(), &project);
        assert_eq!(app.document().revision(), 0);
    }

    #[test]
    fn loop_activation_and_another_sampler_control_commit_together_in_either_order() {
        use cadence_core::rack::SampleLoopMode;
        let at = |param| ParamRef::Module {
            rack: 1,
            zone: 1,
            module: 1,
            param,
        };
        let mode = (at(ModuleParam::LoopMode), 0.5);
        let start = (at(ModuleParam::LoopStart), 0.25);
        let end = (at(ModuleParam::LoopEnd), 0.75);
        for (a, b, bounds) in [
            (mode, start, (1_000, 3_850)),
            (start, mode, (1_000, 3_850)),
            (mode, end, (125, 3_000)),
            (end, mode, (125, 3_000)),
        ] {
            let mut app = sampler_kit(1, 4_000);
            if a == end || b == end {
                app.author(crate::ParamOp::SetParam {
                    address: end.0,
                    value: 0.0,
                })
                .unwrap();
            }
            let initial = app.document().revision();
            let original = app.document().project().clone();
            app.author(crate::HandGesture::Pair(a, b)).unwrap();
            let current = crate::param_ops::sampler_module(
                app.document().project(),
                crate::module_sample_key(1, 1, 1),
            )
            .unwrap();
            assert_eq!(current.loop_mode, SampleLoopMode::Forward);
            assert!(!current.one_shot);
            assert_eq!((current.loop_start, current.loop_end), bounds);
            assert_eq!(app.document().revision(), initial + 1);
            let changed = app.document().project().clone();
            app.author(crate::HistoryStep::Undo).unwrap();
            assert_eq!(app.document().project(), &original);
            app.author(crate::HistoryStep::Redo).unwrap();
            assert_eq!(app.document().project(), &changed);
            let revision = app.document().revision();
            assert!(app
                .author(crate::ParamOp::SetParam {
                    address: mode.0,
                    value: 1.5
                })
                .is_err());
            assert_eq!(app.document().revision(), revision);
            assert_eq!(app.document().project(), &changed);
        }
    }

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
        let rack = app.document().project().voice_racks().next().unwrap();
        let rack_id = rack.id;
        let zone0 = rack.voice_patch().unwrap().first_zone();
        let out_id = zone0.out_module().unwrap().id;

        for addr in [
            ParamRef::Rack {
                rack: rack_id,
                param: RackParam::Pan,
            },
            ParamRef::Zone {
                rack: rack_id,
                zone: zone0.id(),
                param: ZoneParam::Pan,
            },
            ParamRef::Module {
                rack: rack_id,
                zone: zone0.id(),
                module: out_id,
                param: ModuleParam::Pan,
            },
            ParamRef::Out {
                rack: RackRef::Rack(rack_id),
                param: OutParam::Pan,
            },
        ] {
            assert_eq!(app.parameters().parse_param_native(addr, "C").unwrap(), 0.0);
            assert!((app.parameters().parse_param_native(addr, "L50").unwrap() + 0.5).abs() < 1e-6);
            assert!(
                (app.parameters().parse_param_native(addr, "R25%").unwrap() - 0.25).abs() < 1e-6
            );
            assert!(
                (app.parameters().parse_param_native(addr, "-0.5").unwrap() + 0.5).abs() < 1e-6
            );
        }

        let rack_pan = ParamRef::Rack {
            rack: rack_id,
            param: RackParam::Pan,
        };
        assert_eq!(
            app.parameters()
                .format_param_normalized_value(rack_pan, 0.5),
            "Center"
        );
        assert_eq!(
            app.parameters()
                .format_param_normalized_value(rack_pan, 0.25),
            "L50"
        );
        assert_eq!(
            app.parameters()
                .format_param_normalized_value(rack_pan, 0.75),
            "R50"
        );
    }

    #[test]
    fn effect_param_units_hint_matches_delay_sixteenth_steps_and_unmaterialized_sends() {
        let mut app = App::new_in_memory(Project::demo(), "units-hint.json".into()).unwrap();
        app.author(crate::RackOp::AddEffect {
            rack: RackRef::Master,
            kind: cadence_core::mixer::EffectKindTag::Delay,
        })
        .unwrap();
        let delay_id = app.document().project().master.chain.last().unwrap().id;
        let delay_time = ParamRef::Effect {
            device: delay_id,
            param: EffectParam::Time,
        };
        let hint = app.parameters().param_units_hint(delay_time);
        assert!(
            hint.contains("16th-note steps") && hint.contains("3/16") && !hint.contains("ms or s"),
            "Delay Time hint must describe sixteenth-note steps/fractions, got: {hint}"
        );
        for valid in ["3", "1.5", "3/16", "1/8"] {
            assert!(
                app.parameters()
                    .parse_param_native(delay_time, valid)
                    .is_ok(),
                "Delay Time must accept '{valid}'"
            );
        }
        assert!(
            app.parameters()
                .parse_param_native(delay_time, "25ms")
                .is_err(),
            "Delay Time must reject millisecond literals"
        );

        // Verify valid unmaterialized send reads 0.0 (not None), while Return/Master sources return None.
        app.author(crate::RackOp::CreateRack {
            name: "FreshVerb".into(),
            role: RackRole::Return,
            sound: None,
        })
        .unwrap();
        let ret_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "FreshVerb")
            .unwrap()
            .id;
        let voice_id = app.document().project().voice_racks().next().unwrap().id;
        assert_eq!(
            app.parameters().read_param_normalized(ParamRef::Send {
                rack: RackRef::Rack(voice_id),
                target: ret_id,
            }),
            Some(0.0)
        );
        assert_eq!(
            app.parameters().read_param_normalized(ParamRef::Send {
                rack: RackRef::Rack(ret_id),
                target: ret_id,
            }),
            None
        );
        assert_eq!(
            app.parameters().read_param_normalized(ParamRef::Send {
                rack: RackRef::Master,
                target: ret_id,
            }),
            None
        );
    }

    #[test]
    fn out_gain_exact_entry_parses_bare_numbers_as_db_and_reports_accurate_hint() {
        let app = App::new_in_memory(Project::demo(), "gain-ops.json".into()).unwrap();
        let addr = ParamRef::Out {
            rack: RackRef::Master,
            param: OutParam::Gain,
        };
        let hint = app.parameters().param_units_hint(addr);
        assert!(
            hint.contains("-inf..+6.0 dB") && hint.contains("0%..200%"),
            "expected accurate out gain hint, got: {hint}"
        );
        assert_eq!(app.parameters().parse_param_native(addr, "0").unwrap(), 1.0);
        assert!(
            (app.parameters().parse_param_native(addr, "-3").unwrap()
                - cadence_core::dsp::db_to_lin(-3.0))
            .abs()
                < 1e-6
        );
        assert_eq!(
            app.parameters().parse_param_native(addr, "-inf").unwrap(),
            0.0
        );
        assert_eq!(
            app.parameters().parse_param_native(addr, "0%").unwrap(),
            0.0
        );
        assert!((app.parameters().parse_param_native(addr, "50%").unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(
            app.parameters().parse_param_native(addr, "200%").unwrap(),
            2.0
        );
        assert!(app.parameters().parse_param_native(addr, "+7").is_err());
    }

    #[test]
    fn send_exact_entry_accepts_bare_percent_and_reports_percent_hint() {
        let app = App::new_in_memory(Project::demo(), "send-ops.json".into()).unwrap();
        let voice_id = app.document().project().voice_racks().next().unwrap().id;
        let ret_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.role() == RackRole::Return)
            .map_or(voice_id, |r| r.id);
        let addr = ParamRef::Send {
            rack: RackRef::Rack(voice_id),
            target: ret_id,
        };
        assert_eq!(app.parameters().param_units_hint(addr), "0–100%");
        assert!((app.parameters().parse_param_native(addr, "60").unwrap() - 0.60).abs() < 1e-6);
        assert!((app.parameters().parse_param_native(addr, "60%").unwrap() - 0.60).abs() < 1e-6);
        assert!((app.parameters().parse_param_native(addr, "0.6").unwrap() - 0.60).abs() < 1e-6);
        assert!(app.parameters().parse_param_native(addr, "-1").is_err());
        assert!(app.parameters().parse_param_native(addr, "101").is_err());
    }

    #[test]
    fn score_and_macro_param_ops_roundtrip_and_nudge_natively() {
        let mut app = App::new_in_memory(Project::demo(), "score-param-ops.json".into()).unwrap();
        let lane_id = app.document().project().lanes[0].id;
        let sec_id = app.document().project().sections[1].id;
        let node_id = app.document().project().nodes[4].id; // Bass notes (`NotesFromValues`)

        let lane_tr = ParamRef::Lane {
            lane: lane_id,
            slot: VoiceSlotParam::Transpose,
        };
        assert_eq!(app.parameters().read_param_native(lane_tr), Some(0.0));
        assert_eq!(
            app.parameters()
                .parse_param_native(lane_tr, "+12st")
                .unwrap(),
            12.0
        );
        let n0 = app.parameters().read_param_normalized(lane_tr).unwrap();
        let n1 = app
            .parameters()
            .param_native_nudge_normalized(lane_tr, n0, 1, false);
        assert_eq!(VoiceSlotParam::Transpose.denormalize(n1), 1.0);
        let n12 = app
            .parameters()
            .param_native_nudge_normalized(lane_tr, n0, 1, true);
        assert_eq!(VoiceSlotParam::Transpose.denormalize(n12), 12.0);

        let song_tempo = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        let bpm0 = app.parameters().read_param_native(song_tempo).unwrap();
        let tn0 = app.parameters().read_param_normalized(song_tempo).unwrap();
        let tn1 = app
            .parameters()
            .param_native_nudge_normalized(song_tempo, tn0, 1, false);
        assert!((ConductorSlotParam::Tempo.denormalize(tn1) - (bpm0 + 1.0)).abs() < 1e-4);
        let tn10 = app
            .parameters()
            .param_native_nudge_normalized(song_tempo, tn0, 1, true);
        assert!((ConductorSlotParam::Tempo.denormalize(tn10) - (bpm0 + 10.0)).abs() < 1e-4);

        let sec_feel = ParamRef::Section {
            section: sec_id,
            slot: ConductorSlotParam::Feel,
        };
        assert_eq!(app.parameters().read_param_native(sec_feel), None);
        assert_eq!(
            app.parameters().param_value_input_meta(sec_feel).2,
            "Inherited"
        );
        app.author(crate::HandGesture::Nudge {
            address: sec_feel,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        assert!((app.parameters().read_param_native(sec_feel).unwrap() - 0.01).abs() < 1e-5);
        app.author(crate::HandGesture::Reset(sec_feel)).unwrap();
        assert_eq!(app.parameters().read_param_native(sec_feel), None);

        let deg_addr = ParamRef::Node {
            node: node_id,
            param: NodeParam::DegreeOffset,
        };
        assert_eq!(app.parameters().read_param_native(deg_addr), Some(-14.0));
        assert_eq!(app.parameters().format_param(deg_addr, -14.0), "-14 deg");
        let dn0 = app.parameters().read_param_normalized(deg_addr).unwrap();
        let dn1 = app
            .parameters()
            .param_native_nudge_normalized(deg_addr, dn0, 1, true);
        assert_eq!(NodeParam::DegreeOffset.denormalize(dn1), -7.0);
    }

    #[test]
    fn keyboard_nudges_and_exact_entry_continue_a_live_ride_without_editing_the_song() {
        let mut app = App::new_in_memory(Project::demo(), "live-entry.json".into()).unwrap();
        let slot = VoiceSlotParam::Transpose;
        let target = ParamRef::Lane {
            lane: app.document().project().lanes[0].id,
            slot,
        };
        let revision = app.document().revision();
        let written = app.parameters().read_param_native(target);
        app.live(crate::LiveOp::LiveValue {
            target,
            value: Some(slot.normalize(12.0)),
        })
        .unwrap();
        app.author(crate::HandGesture::Nudge {
            address: target,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        assert_eq!(
            slot.denormalize(app.playback().performance().live_value(target).unwrap()),
            13.0
        );
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: target })
            .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .current_display,
            "+13 st"
        );
        app.press_keys([KeyStep::text("-5 st"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            slot.denormalize(app.playback().performance().live_value(target).unwrap()),
            -5.0
        );
        assert_eq!(app.parameters().read_param_native(target), written);
        assert_eq!(app.document().revision(), revision);
        app.author(crate::HandGesture::Reset(target)).unwrap();
        assert_eq!(app.playback().performance().live_value(target), None);
        assert_eq!(app.parameters().read_param_native(target), written);
    }

    #[test]
    fn clear_is_advertised_once_and_only_where_accepted() {
        let mut project = Project::demo();
        project.feel = Some(0.2);
        let mut app = App::new_in_memory(project, "feel.json".into()).unwrap();
        let feel = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        assert!(
            app.document()
                .project()
                .param_spec(feel)
                .unwrap()
                .caps
                .clearable
        );
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: feel })
            .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .units_hint
                .matches("clear")
                .count(),
            1
        );
        app.press_keys([KeyStep::text("clear"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!(app.document().project().feel.is_none());
        let tempo = ParamRef::Song {
            slot: ConductorSlotParam::Tempo,
        };
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: tempo })
            .unwrap();
        assert!(!app
            .projection(&Default::default())
            .value_entry()
            .unwrap()
            .units_hint
            .contains("clear"));
        app.press_keys(["Esc"]).unwrap();
        let pin = ScorePin::section(app.document().project().sections[0].id, feel);
        let row = app
            .parameters()
            .all_bindable_macro_targets()
            .iter()
            .position(|(address, _, _)| *address == feel)
            .unwrap();
        app.studio(crate::StudioCommand::PinValue(pin.scope))
            .unwrap();
        app.pointer_overlay(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::ActivateRow(row)),
        )
        .unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .units_hint
                .matches("clear")
                .count(),
            1
        );
    }

    #[test]
    fn nudging_macro_bound_param_appends_driver_and_live_value_to_status() {
        let mut app = App::new_in_memory(Project::demo(), "macro-nudge.json".into()).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let cutoff_addr = ParamRef::Rack {
            rack: rack_id,
            param: RackParam::Cutoff,
        };
        let gain_addr = ParamRef::Rack {
            rack: rack_id,
            param: RackParam::Gain,
        };

        // Unbound parameter nudge reports no macro override hint.
        app.author(crate::HandGesture::Nudge {
            address: gain_addr,
            direction: 1,
            coarse: false,
            repeat: false,
        })
        .unwrap();
        assert!(
            !app.status().contains("driven by"),
            "unbound parameter should not report macro driver: {}",
            app.status()
        );

        // Bind Cutoff to M1 "Acid Sweep" and set dial to 50%.
        app.author(crate::ParamOp::RenameMacro {
            index: 0,
            name: "Acid Sweep".into(),
        })
        .unwrap();
        app.author(crate::ParamOp::BindMacro {
            index: 0,
            target: cutoff_addr,
            min: 0.1,
            max: 0.9,
        })
        .unwrap();
        app.author(crate::ParamOp::SetMacro {
            index: 0,
            value: 0.5,
        })
        .unwrap();

        let expected_live = app.parameters().format_param_normalized_value(
            cutoff_addr,
            app.document()
                .project()
                .resolve_param_at(
                    cutoff_addr,
                    Some(0),
                    app.playback().performance().live_values(),
                )
                .expect("macro live value"),
        );

        app.author(crate::HandGesture::Nudge {
            address: cutoff_addr,
            direction: 1,
            coarse: true,
            repeat: false,
        })
        .unwrap();
        assert!(
            app.status().contains(&format!(
                "driven by M1 Acid Sweep ({expected_live}) · adjust in Macros"
            )),
            "macro-bound nudge must explain overriding macro and live value, got: {}",
            app.status()
        );
    }

    #[test]
    fn set_param_normalized_with_key_validates_coalesces_rides_and_reports_macro_override() {
        let mut app = App::new_in_memory(Project::demo(), "norm-write-spot.json".into()).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let rack_ref = RackRef::Rack(rack_id);
        let gain_addr = ParamRef::Out {
            rack: rack_ref,
            param: OutParam::Gain,
        };
        let initial = app.parameters().read_param_normalized(gain_addr).unwrap();

        // Non-finite inputs are rejected cleanly.
        assert!(app
            .author(crate::HandGesture::Position(gain_addr, f32::NAN))
            .is_err());
        assert!(app
            .author(crate::HandGesture::Position(gain_addr, f32::INFINITY))
            .is_err());

        // `Some(key)` coalesces consecutive writes into one Undo transaction.
        app.begin_drag();
        for v in [0.25_f32, 0.45, 0.65] {
            app.author(crate::HandGesture::Position(gain_addr, v))
                .unwrap();
        }
        app.end_drag();
        assert!((app.parameters().read_param_normalized(gain_addr).unwrap() - 0.65).abs() < 1e-3);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(
            (app.parameters().read_param_normalized(gain_addr).unwrap() - initial).abs() < 1e-3
        );

        // `None` creates distinct Undo transactions for sequential writes.
        app.author(crate::HandGesture::Position(gain_addr, 0.30))
            .unwrap();
        let mid = app.parameters().read_param_normalized(gain_addr).unwrap();
        app.author(crate::HandGesture::Position(gain_addr, 0.70))
            .unwrap();
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!((app.parameters().read_param_normalized(gain_addr).unwrap() - mid).abs() < 1e-3);
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(
            (app.parameters().read_param_normalized(gain_addr).unwrap() - initial).abs() < 1e-3
        );

        // Macro-bound parameter write appends macro override context to status.
        let cutoff_addr = ParamRef::Rack {
            rack: rack_id,
            param: RackParam::Cutoff,
        };
        app.author(crate::ParamOp::RenameMacro {
            index: 0,
            name: "Sweep".into(),
        })
        .unwrap();
        app.author(crate::ParamOp::BindMacro {
            index: 0,
            target: cutoff_addr,
            min: 0.1,
            max: 0.9,
        })
        .unwrap();
        app.author(crate::HandGesture::Position(cutoff_addr, 0.4))
            .unwrap();
        assert!(
            app.status().contains("driven by M1 Sweep"),
            "expected macro override status suffix, got: {}",
            app.status()
        );

        // Directly modulated parameter rides its live value without mutating base project.
        let pan_addr = ParamRef::Out {
            rack: rack_ref,
            param: OutParam::Pan,
        };
        let curve_id = app.document().project().max_id() + 1;
        app.author(crate::MaterialEdit::Edit {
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
        app.author(crate::MaterialEdit::Edit {
            edit: Edit::PutModulation {
                modulation: cadence_core::material::Modulation {
                    id: app.document().project().max_id() + 1,
                    name: "PanMod".into(),
                    node: curve_id,
                    target: pan_addr,
                },
            },
        })
        .unwrap();
        let base_pan_before = app.parameters().read_param_native(pan_addr).unwrap();
        app.author(crate::HandGesture::Position(pan_addr, 0.85))
            .unwrap();
        assert!(
            (app.parameters().read_param_native(pan_addr).unwrap() - base_pan_before).abs() < 1e-6
        );
        assert!(
            (app.playback()
                .performance()
                .live_value(pan_addr)
                .expect("live ride installed")
                - 0.85)
                .abs()
                < 1e-5
        );
    }

    #[test]
    fn set_param_normalized_enforces_loop_mode_env_pattern_and_feel_invariants() {
        use cadence_core::material::{Node, NodeBody, Project};
        use cadence_core::mixer::{EffectDevice, EffectKind, EffectParam, Rack};
        use cadence_core::params::{ConductorSlotParam, ModuleParam};
        use cadence_core::rack::{ModuleKind, RackPatch};
        use cadence_core::sampler::SampleLoopMode;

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
        patch
            .try_edit_zone_at(0, |z| {
                z.update_first_sampler(|smp| {
                    smp.path = Some("tone.wav".into());
                    smp.loop_mode = SampleLoopMode::Off;
                    smp.one_shot = true;
                    smp.loop_start = 0;
                    smp.loop_end = 0;
                })
            })
            .unwrap();
        let mut voice_rack = Rack::voice(1, "Smp", patch);
        voice_rack.chain.push(flt);
        p.racks.push(voice_rack);
        let mut app = sampler_app(p, 2_400);

        // 1. LoopMode write clears `one_shot = false` and initializes `loop_end = total_frames`.
        let loop_addr = ParamRef::Module {
            rack: 1,
            zone: 1,
            module: 1,
            param: ModuleParam::LoopMode,
        };
        app.author(crate::HandGesture::Position(loop_addr, 0.5))
            .unwrap();
        let ModuleKind::Sampler(smp) = &app
            .document()
            .project()
            .voice_patch(1)
            .unwrap()
            .first_zone()
            .modules()[0]
            .kind
        else {
            panic!("expected sampler module");
        };
        assert_eq!(smp.loop_mode, SampleLoopMode::Forward);
        assert!(!smp.one_shot);
        assert_eq!(smp.loop_end, 2_400);

        // 2. EnvPattern scrub unlinks forked `env_node_id = None` and coalesces into 1 Undo step.
        let pat_addr = ParamRef::Effect {
            device: 50,
            param: EffectParam::EnvPattern,
        };
        app.begin_drag();
        app.author(crate::HandGesture::Position(pat_addr, 0.25))
            .unwrap();
        app.author(crate::HandGesture::Position(pat_addr, 0.5))
            .unwrap();
        app.end_drag();
        let EffectKind::Filter(fp) = &app.document().project().device(50).unwrap().1.kind else {
            panic!("expected filter insert");
        };
        assert_eq!(fp.env_node_id, None);
        app.author(crate::HistoryStep::Undo).unwrap();
        let EffectKind::Filter(fp_undone) = &app.document().project().device(50).unwrap().1.kind
        else {
            panic!("expected filter insert");
        };
        assert_eq!(fp_undone.env_node_id, Some(rhythm_id));

        // 3. Song Feel -> 0% clears `project.feel = None`.
        let feel_addr = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        app.author(crate::HandGesture::Position(feel_addr, 0.0))
            .unwrap();
        assert_eq!(app.document().project().feel, None);
    }
}
