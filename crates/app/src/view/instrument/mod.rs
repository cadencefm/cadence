//! Semantic Sound Rack and Output lens views with pre-sampled GPU plot curves.
use super::live_params::LiveParamCache;
use super::output_observed;
use crate::rack::RackTab;
use crate::rack_item::RackItem;
use crate::{App, Control, Detail};
use cadence_core::dsp::sanitize_sample;
use cadence_core::material::Id;
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::params::{format_hz, format_pan, ConductorSlotParam, InstrumentParam, ParamRef};
use cadence_core::rack::{InPort, ModuleKind, ModuleKindTag, PitchTracking, RackModule};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLoopMode;
use std::borrow::Cow;

mod patchbay;
pub(in crate::view) mod pods;
mod visuals;
mod zones;

pub use patchbay::patchbay_input_port_y;
pub(crate) use pods::rack_quick_fallback_params;
pub use pods::{
    ControlPodView, RackInsertCardView, RackModCardView, RackModLinkView, RackQuickCableView,
    RackQuickCardView,
};

pub(in crate::view) const RACK_ENV_POINTS: usize = 40;

/// Semantic category for a `ControlView` driver/status pill so `cadence-gui` never parses strings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlDriverPillKind {
    #[default]
    Driver,
    Bypassed,
    PointerCount,
    Warning,
}

impl ControlDriverPillKind {
    #[inline]
    pub fn classify(pill: &str) -> Self {
        if pill == "BYP" {
            Self::Bypassed
        } else if pill.starts_with('×') {
            Self::PointerCount
        } else if pill.starts_with('⚠') {
            Self::Warning
        } else {
            Self::Driver
        }
    }
}

#[derive(Clone, Debug)]
pub struct ControlView {
    pub control_index: usize,
    pub module: &'static str,
    pub label: String,
    pub display: String,
    pub compact_dial: String,
    pub normalized: Option<f32>,
    pub base_normalized: Option<f32>,
    pub default_normalized: Option<f32>,
    pub bipolar: bool,
    pub discrete: bool,
    pub steppable: bool,
    pub is_chain_item: bool,
    pub disabled: bool,
    pub address: Option<ParamRef>,
    pub controlled: bool,
    pub driver_pills: Vec<String>,
    pub driver_pill_kinds: Vec<ControlDriverPillKind>,
    pub driver_bypassed: bool,
    pub pinned: bool,
    pub selected: bool,
    pub active_edit: bool,
    pub midi_badge: Option<String>,
    pub midi_learning: bool,
}

/// Unified Sound Rack Lens view model (`Voice`, `Bus`, `Return`, and `Master`).
#[derive(Clone, Debug)]
pub struct RackLensView {
    pub rack_ref: RackRef,
    pub name: String,
    pub role: RackRole,
    pub output_label: String,
    pub muted: bool,
    pub solo: bool,
    pub chain_focus: crate::RackChainFocus,
    /// The menu for what this tile has selected.
    pub menu: crate::RadialTarget,
    pub controls: Vec<ControlView>,
    pub control_cursor: usize,
    pub chain_effects: Vec<RackInsertCardView>,
    pub chain_modulators: Vec<RackModCardView>,
    pub focused_effect: Option<Box<super::EffectDeckView>>,
    pub focused_modulator: Option<Box<RackModCardView>>,
    pub visual: RackLensVisualView,
}

#[derive(Clone, Debug)]
pub enum RackLensVisualView {
    Voice(Box<VoiceRackView>),
    Bus(Box<BusRackView>),
    Missing,
}

/// Polyphonic Voice Rack view model (`Panel` / `Patchbay` / `Zones`).
#[derive(Clone, Debug)]
pub struct VoiceRackView {
    pub strip_scroll: usize,
    pub kit_name: String,
    pub active_tab: RackTab,
    pub tabs: Vec<(RackTab, &'static str, bool)>,
    pub active_zone_id: u16,
    pub active_zone_name: String,
    pub zone_count: usize,
    pub modules: Vec<RackModulePillView>,
    pub visual: ModuleVisualView,
    pub quick_cards: Vec<RackQuickCardView>,
    pub quick_cables: Vec<RackQuickCableView>,
    pub quick_out_controls: Vec<ControlView>,
    pub kit_grid: bool,
    pub core_pods: Vec<ControlPodView>,
    pub routing_pod: Option<ControlPodView>,
    pub bus_out_control: Option<ControlView>,
    pub zone_pods: Vec<ControlPodView>,
    pub patchbay: PatchbayDeckView,
    pub zones: Vec<RackZoneView>,
    pub selected_zone_summary: String,
    pub live_waveform: Vec<f32>,
}

/// Stereo Bus / Return / Master Sound Rack view model (incoming sources → FX chain → Out strip).
#[derive(Clone, Debug)]
pub struct BusRackView {
    pub incoming_sources: Vec<(String, RackRole)>,
    pub out_controls: Vec<ControlView>,
    pub send_controls: Vec<ControlView>,
    pub duck_controls: Vec<ControlView>,
    pub link_controls: Vec<ControlView>,
    pub meter: Option<cadence_core::runtime::RackMeter>,
    pub meter_norms: Option<super::StereoMeterNorms>,
    pub gr_db: f32,
    pub gr_hold_db: f32,
    pub gr_tag: Option<&'static str>,
    pub live_waveform: Vec<f32>,
    pub peak_db_label: String,
    pub observed: bool,
}

/// One horizontal module pill on the Sound Rack `Panel` tab strip (including optional `Quick` pins).
#[derive(Clone, Debug)]
pub struct RackModulePillView {
    pub module_id: Option<u16>,
    pub kind: Option<ModuleKindTag>,
    pub label: String,
    pub tag: &'static str,
    pub column: u8,
    pub active: bool,
    pub bypassed: bool,
}

/// Pre-sampled DSP visualization for the active `Panel` module (or `Quick` pinned overview).
#[derive(Clone, Debug)]
pub enum ModuleVisualView {
    PinnedOverview {
        pin_count: usize,
        freq_high_hz: f32,
        freq_axis: super::FreqAxisView,
        osc_label: Option<String>,
        osc_curve: Vec<f32>,
        filter_label: Option<String>,
        filter_curve: Vec<f32>,
        filter_base_curve: Vec<f32>,
        filter_cutoff_norm: f32,
        filter_mod_cutoff_norm: Option<f32>,
        env_label: Option<String>,
        env_curve: Vec<(f32, f32)>,
        live_waveform: Vec<f32>,
    },
    Vco {
        module_id: u16,
        name: String,
        label: String,
        waveform_label: &'static str,
        /// Two cycles (or extended sub-harmonic ratio window under FM) sampled in `[-1.2, 1.2]`.
        curve: Vec<f32>,
        fm_active: bool,
        unison_voices: u8,
        active: bool,
        live_waveform: Vec<f32>,
    },
    Sampler {
        module_id: u16,
        name: String,
        sample_name: Option<String>,
        duration_sec: f64,
        peaks: Vec<(f32, f32)>,
        frames: usize,
        sample_start: f32,
        sample_end: f32,
        loop_mode: SampleLoopMode,
        loop_start: f32,
        loop_end: f32,
        live_waveform: Vec<f32>,
    },
    Noise {
        module_id: u16,
        name: String,
        color_label: &'static str,
        freq_high_hz: f32,
        freq_axis: super::FreqAxisView,
        highpass_hz: f32,
        lowpass_hz: f32,
        band_summary: String,
        /// Log-frequency band-shaping curve in dB clamped to `[-48.0, 12.0]`.
        band_curve: Vec<f32>,
        highpass_norm: f32,
        lowpass_norm: f32,
        live_waveform: Vec<f32>,
    },
    Env {
        module_id: u16,
        name: String,
        label: String,
        mode_label: &'static str,
        /// Normalized `(x in 0..=1, y in 0..=1)` breakpoints strictly via `eval_modular_env_curve`.
        curve: Vec<(f32, f32)>,
        /// Floating readout callout pills aligned to the extracted envelope stage breakpoints.
        stage_callouts: Vec<String>,
        bursts: u8,
        live_waveform: Vec<f32>,
    },
    Lfo {
        module_id: u16,
        name: String,
        shape_label: &'static str,
        bipolar: bool,
        sync: bool,
        rate_label: String,
        /// Two cycles in `[-1.0, 1.0]` (bipolar) or `[0.0, 1.0]` (unipolar).
        curve: Vec<f32>,
        live_waveform: Vec<f32>,
    },
    Filter {
        module_id: u16,
        name: String,
        label: String,
        mode_label: &'static str,
        freq_high_hz: f32,
        freq_axis: super::FreqAxisView,
        /// Unmodulated static filter response in dB clamped to `[-48.0, 18.0]` via `filter_mix_magnitude_db`.
        base_curve: Vec<f32>,
        /// Effective (live-modulated) log-frequency filter response in dB clamped to `[-48.0, 18.0]`.
        curve: Vec<f32>,
        cutoff_norm: f32,
        mod_cutoff_norm: Option<f32>,
        handle_callout: String,
        mix: f32,
        live_waveform: Vec<f32>,
    },
    Vca {
        module_id: u16,
        name: String,
        gain: f32,
        bias: f32,
        cv_patched: bool,
        ring_mod: bool,
        /// Gain/ring-mod transfer across normalized CV sweep.
        transfer_curve: Vec<f32>,
        live_waveform: Vec<f32>,
    },
    Drive {
        module_id: u16,
        name: String,
        label: String,
        mode: cadence_core::mixer::DriveMode,
        mode_label: &'static str,
        /// Waveshaper transfer curve for `x in [-1.0, 1.0]` via `drive_transfer_sample`.
        transfer_curve: Vec<f32>,
        live_waveform: Vec<f32>,
    },
    LoFi {
        module_id: u16,
        name: String,
        bits: f32,
        rate_hz: f32,
        rate_label: String,
        mix: f32,
        /// Quantizer transfer staircase for `x in [-1.0, 1.0]` via `lofi_transfer_sample`.
        transfer_curve: Vec<f32>,
        live_waveform: Vec<f32>,
    },
    Resonator {
        module_id: u16,
        name: String,
        mode_label: &'static str,
        freq_high_hz: f32,
        freq_axis: super::FreqAxisView,
        base_hz: f32,
        base_freq_label: String,
        decay_ms: f32,
        brightness: f32,
        position: f32,
        mix: f32,
        /// `(freq_norm, amp_norm, decay_norm)` stems derived strictly via `resonator_mode_descriptors`.
        modes: Vec<(f32, f32, f32)>,
        live_waveform: Vec<f32>,
    },
    Out {
        module_id: u16,
        name: String,
        gain_db: f32,
        pan: f32,
        pan_label: String,
        spread: f32,
        voice_summary: String,
        live_waveform: Vec<f32>,
    },
}

/// Semantic signal category for color-coding Patchbay cables in `cable_graph.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchbayCableKind {
    Audio,
    Cv,
    Pitch,
    Fm,
    Gate,
}

impl PatchbayCableKind {
    pub const fn from_port(port: InPort) -> Self {
        match port {
            InPort::In => Self::Audio,
            InPort::Cv | InPort::PwCv => Self::Cv,
            InPort::PitchCv => Self::Pitch,
            InPort::FmIn => Self::Fm,
            InPort::TrigIn => Self::Gate,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PatchbayNodeView {
    pub module_id: u16,
    pub col: usize,
    pub row: usize,
    pub name: String,
    pub badge: &'static str,
    pub detail: String,
    pub kind: ModuleKindTag,
    /// Live peak output level from `AudioSnapshot::rack_activity` (linear audio peak for
    /// audio modules; `0.0..=1.0` magnitude for CV/Env/LFO modules).
    pub activity: f32,
    /// Pre-normalized `[0.0, 1.0]` activity bar fill (`lin_to_meter_norm` for audio, clamped for CV).
    pub activity_norm: f32,
    /// True when an audio module exceeds 0 dBFS (`> 1.0`) internal float headroom.
    pub hot: bool,
    pub selected: bool,
    pub bypassed: bool,
    pub in_path: bool,
    pub incoming_ports: Vec<InPort>,
    pub has_output: bool,
    pub output_cable_kind: Option<PatchbayCableKind>,
}

#[derive(Clone, Debug)]
pub struct PatchbayColumnView {
    pub title: &'static str,
    pub nodes: Vec<PatchbayNodeView>,
}

#[derive(Clone, Debug)]
pub struct PatchbayCableView {
    pub cable_id: u16,
    pub from_module: u16,
    pub to_module: u16,
    pub to_port: InPort,
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
    pub to_port_y: f32,
    pub kind: PatchbayCableKind,
    pub amount: f32,
    /// Live peak signal magnitude carried on this cable (`AudioSnapshot::rack_activity`).
    /// Linear audio peak for `PatchbayCableKind::Audio`; `0.0..=1.0` for modulation cables.
    pub activity: f32,
    /// Pre-normalized `[0.0, 1.0]` activity bar fill (`lin_to_meter_norm` for audio, clamped for CV).
    pub activity_norm: f32,
    /// Formatted attenuverter label; feedback edges use strictly ASCII `"z-1"` badge.
    pub label: String,
    pub feedback: bool,
    pub selected: bool,
    pub highlighted: bool,
}

#[derive(Clone, Debug)]
pub struct PatchbayDeckView {
    pub viewport: crate::layout::GraphViewport,
    pub columns: Vec<PatchbayColumnView>,
    pub nodes: Vec<PatchbayNodeView>,
    pub cables: Vec<PatchbayCableView>,
    pub selected_col: usize,
    pub selected_row: usize,
    pub selected_module: Option<u16>,
    pub selected_cable: Option<u16>,
    pub selected_summary: String,
    pub has_feedback: bool,
    /// ASCII-safe badge string (`"z-1"`) for JetBrains Mono glyph compatibility.
    pub feedback_badge: &'static str,
    pub live_waveform: Vec<f32>,
}

/// Primary sound-generator family of a `RackZoneView` for badge accenting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RackZoneSourceKind {
    Sampler,
    #[default]
    Synth,
    Noise,
    Modular,
}

#[derive(Clone, Debug)]
pub struct RackZoneView {
    pub id: u16,
    pub name: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub root_midi: u8,
    pub root_note: &'static str,
    pub low_vel: f32,
    pub high_vel: f32,
    pub note_range: String,
    pub vel_range: String,
    pub voice_summary: String,
    pub sample_label: Option<String>,
    pub module_count: usize,
    pub cable_count: usize,
    pub has_sampler: bool,
    pub source_kind: RackZoneSourceKind,
    pub source_tag: &'static str,
    pub choke_group: Option<u8>,
    pub muted: bool,
    pub solo: bool,
    pub audible: bool,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct OutputDeckView {
    pub title: &'static str,
    pub waveform: Vec<f32>,
    pub meter: super::StereoMeterNorms,
    pub peak_left_db: String,
    pub peak_right_db: String,
    pub hold_summary: Option<String>,
    pub input_left: Option<f32>,
    pub input_right: Option<f32>,
    pub input_hold_left: Option<f32>,
    pub input_hold_right: Option<f32>,
    pub peak_left: f32,
    pub peak_right: f32,
    pub rms_left: f32,
    pub rms_right: f32,
    pub stereo_correlation: f32,
    pub hold_left: Option<f32>,
    pub hold_right: Option<f32>,
    pub hot: bool,
    pub clipped: bool,
    pub master_gr_db: f32,
    pub master_gr_hold_db: f32,
    pub master_gr_tag: Option<&'static str>,
    pub observed: bool,
}

pub(in crate::view) fn map_controls_with_cache(
    app: &App,
    controls: &[Control],
    cursor: usize,
    query_time: Option<f64>,
    live_cache: &mut LiveParamCache,
) -> (Vec<ControlView>, usize) {
    let selected = if controls.is_empty() {
        0
    } else {
        cursor.min(controls.len() - 1)
    };
    let project = app.project();
    let pointer_counts = controls
        .iter()
        .any(|c| matches!(c.target, crate::ControlTarget::Chain { .. }))
        .then(|| project.pointer_counts());
    let mapped = controls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut live_frame_position = None;
            let (
                address,
                midi_badge,
                midi_learning,
                driver_pills,
                display,
                normalized,
                live_active,
            ) = match c.target {
                crate::ControlTarget::Param(addr) => {
                    let badge = app.midi_badge_for_param(addr);
                    let learning = app.is_param_learning(addr);
                    let drivers = app.param_driver_pills_cached(addr, live_cache);
                    if let Some(live_norm) = query_time
                        .and_then(|qt| app.evaluate_live_param_cached(addr, qt, live_cache))
                    {
                        live_frame_position = query_time
                            .and_then(|time| app.live_frame_readout(addr, time, live_cache))
                            .map(|(position, _)| position);
                        let live_str = live_frame_position.map_or_else(
                            || app.format_param_normalized_value(addr, live_norm),
                            |position| position.to_string(),
                        );
                        let disp = if live_str != c.display {
                            format!("{} → {live_str}", c.display)
                        } else {
                            c.display.clone()
                        };
                        (
                            Some(addr),
                            badge,
                            learning,
                            drivers,
                            disp,
                            Some(live_norm),
                            true,
                        )
                    } else {
                        (
                            Some(addr),
                            badge,
                            learning,
                            drivers,
                            c.display.clone(),
                            c.normalized,
                            false,
                        )
                    }
                }
                crate::ControlTarget::Macro(index) => {
                    let addr = ParamRef::Macro { index };
                    let badge = app.midi_badge_for_param(addr);
                    let learning = app.is_param_learning(addr);
                    let drivers = app.param_driver_pills_cached(addr, live_cache);
                    (
                        Some(addr),
                        badge,
                        learning,
                        drivers,
                        c.display.clone(),
                        c.normalized,
                        false,
                    )
                }
                crate::ControlTarget::Chain { node: node_id, .. } => {
                    let mut pills: Vec<String> = Vec::new();
                    let mut address = None;
                    let mut badge = None;
                    let mut learning = false;
                    let mut disp = c.display.clone();
                    let mut norm = c.normalized;
                    let mut live_active = false;
                    if let Some(node) = project.node(node_id) {
                        if node.body.is_bypassed() {
                            pills.push("BYP".into());
                            disp = disp.replace(" · bypassed", "");
                        }
                        if let Some(ptrs) = pointer_counts
                            .as_ref()
                            .and_then(|counts| counts.get(&node_id).copied())
                            .filter(|&count| count >= 2)
                        {
                            pills.push(format!("×{ptrs}"));
                            disp = disp.replace(&format!(" · {ptrs} pointers"), "");
                        }
                        if let Some(param) = node.body.primary_node_param() {
                            let addr = ParamRef::Node {
                                node: node_id,
                                param,
                            };
                            address = Some(addr);
                            badge = app.midi_badge_for_param(addr);
                            learning = app.is_param_learning(addr);
                            pills.extend(app.param_driver_pills_cached(addr, live_cache));
                            if let Some(live_norm) = query_time
                                .and_then(|qt| app.evaluate_live_param_cached(addr, qt, live_cache))
                            {
                                let live_str = app.format_param_normalized_value(addr, live_norm);
                                if !disp.contains(&live_str) {
                                    disp = format!("{disp} → {live_str}");
                                }
                                norm = Some(live_norm);
                                live_active = true;
                            }
                        }
                    }
                    (address, badge, learning, pills, disp, norm, live_active)
                }
                crate::ControlTarget::DuckDepth(duck_id) => {
                    let norm = project
                        .ducks
                        .iter()
                        .find(|d| d.id == duck_id)
                        .map(|d| d.depth.clamp(0.0, 1.0));
                    (
                        None,
                        None,
                        false,
                        Vec::new(),
                        c.display.clone(),
                        norm,
                        false,
                    )
                }
                crate::ControlTarget::DuckRecovery(duck_id) => {
                    let norm = project.ducks.iter().find(|d| d.id == duck_id).map(|d| {
                        ((d.recovery_ms - cadence_core::mixer::DUCK_RECOVERY_MIN_MS)
                            / (cadence_core::mixer::DUCK_RECOVERY_MAX_MS
                                - cadence_core::mixer::DUCK_RECOVERY_MIN_MS))
                            .clamp(0.0, 1.0)
                    });
                    (
                        None,
                        None,
                        false,
                        Vec::new(),
                        c.display.clone(),
                        norm,
                        false,
                    )
                }
                _ => (
                    None,
                    None,
                    false,
                    Vec::new(),
                    c.display.clone(),
                    c.normalized,
                    false,
                ),
            };
            let base_norm = c
                .normalized
                .or(if !live_active { normalized } else { None });
            let default_normalized = address.and_then(|addr| {
                app.default_param_native(addr)
                    .and_then(|v| app.normalized_for_native(addr, v))
            });
            let bipolar = address.is_some_and(ParamRef::is_bipolar);
            let discrete = address.is_some_and(ParamRef::is_discrete);
            let steppable = address.is_some()
                || matches!(
                    c.target,
                    crate::ControlTarget::Score(_)
                        | crate::ControlTarget::Mute(_)
                        | crate::ControlTarget::Solo(_)
                        | crate::ControlTarget::LaneMute(_)
                        | crate::ControlTarget::LaneSolo(_)
                        | crate::ControlTarget::Bypass(_)
                        | crate::ControlTarget::FilterEnvSource(_)
                        | crate::ControlTarget::RackOutput(_)
                        | crate::ControlTarget::EffectRack(_)
                        | crate::ControlTarget::EffectSlot(_)
                        | crate::ControlTarget::DuckDepth(_)
                        | crate::ControlTarget::DuckRecovery(_)
                )
                || matches!(
                    c.target,
                    crate::ControlTarget::Zone { field, .. }
                        if !matches!(
                            field,
                            crate::ZoneControl::Name | crate::ZoneControl::SamplePath
                        )
                );
            let is_chain_item = matches!(
                c.target,
                crate::ControlTarget::Chain { .. }
                    | crate::ControlTarget::ControlStage { .. }
                    | crate::ControlTarget::Effect(_)
                    | crate::ControlTarget::Duck(_)
                    | crate::ControlTarget::ModulationLink { .. }
                    | crate::ControlTarget::MacroBinding { .. }
                    | crate::ControlTarget::Node(_)
                    | crate::ControlTarget::Lane(_)
                    | crate::ControlTarget::SongHarmony(_)
                    | crate::ControlTarget::Param(ParamRef::Song {
                        slot: ConductorSlotParam::Feel,
                    })
                    | crate::ControlTarget::Placement(_)
            );
            let disabled = address.is_some_and(|addr| app.param_is_disabled_in_ui(addr));
            let driver_pill_kinds: Vec<ControlDriverPillKind> = driver_pills
                .iter()
                .map(|p| ControlDriverPillKind::classify(p))
                .collect();
            let driver_bypassed = driver_pill_kinds.contains(&ControlDriverPillKind::Bypassed);
            let compact_dial = address
                .and_then(|addr| {
                    let native = if let Some(position) = live_frame_position {
                        Some(position as f32)
                    } else if live_active {
                        project.denormalize_param_with_frames(
                            addr,
                            normalized?,
                            app.total_frames_for_param(addr),
                        )
                    } else {
                        project.read_param_native(addr)
                    }?;
                    Some(app.format_param_compact_dial(addr, native))
                })
                .unwrap_or_else(|| display.clone());
            ControlView {
                control_index: i,
                module: c.group,
                label: c.label.clone(),
                display,
                compact_dial,
                normalized,
                base_normalized: base_norm,
                default_normalized,
                bipolar,
                discrete,
                steppable,
                is_chain_item,
                disabled,
                address,
                controlled: c.controlled || live_active,
                driver_pills,
                driver_pill_kinds,
                driver_bypassed,
                pinned: false,
                selected: i == selected,
                active_edit: app.value_input_matches_control(&c.target),
                midi_badge,
                midi_learning,
            }
        })
        .collect();
    (mapped, selected)
}

pub(super) fn sanitize_wave(samples: &[f32]) -> Vec<f32> {
    samples
        .iter()
        .map(|&s| sanitize_sample(s).clamp(-1.0, 1.0))
        .collect()
}

pub(super) fn module_card_detail(module: &RackModule) -> String {
    match &module.kind {
        ModuleKind::Vco(v) => format!("{} · {:+.0}st", v.waveform.label(), v.tune_semitones),
        ModuleKind::Sampler(s) => s
            .path
            .as_deref()
            .and_then(|p| p.rsplit('/').next())
            .unwrap_or("(no sample)")
            .to_string(),
        ModuleKind::Noise(n) => format!("{} · {:.0}%", n.color.label(), n.level * 100.0),
        ModuleKind::Env(e) => format!(
            "{} · {:.0}/{:.0}ms",
            e.mode.label(),
            e.attack_ms,
            e.decay_ms
        ),
        ModuleKind::Lfo(l) => {
            if l.sync {
                format!("{} · {:.0}st", l.shape.label(), l.division_steps)
            } else {
                format!("{} · {}", l.shape.label(), format_hz(l.rate_hz))
            }
        }
        ModuleKind::Filter(f) => format!("{} · {}", f.mode.label(), format_hz(f.cutoff_hz)),
        ModuleKind::Vca(v) => format!("gain {:.0}% · bias {:.0}%", v.gain * 100.0, v.bias * 100.0),
        ModuleKind::Drive(d) => format!("{} · {:.0}%", d.mode.label(), d.drive * 100.0),
        ModuleKind::LoFi(l) => format!("{:.0}b · {}", l.bits, format_hz(l.rate_hz)),
        ModuleKind::Resonator(r) => {
            if r.pitch_tracking == PitchTracking::Fixed {
                format!("{} · {}", r.mode.label(), format_hz(r.fixed_hz))
            } else {
                format!("{} · {:.0}ms", r.mode.label(), r.decay_ms)
            }
        }
        ModuleKind::Out(o) => format!("{:+.1} dB · {}", o.gain_db, format_pan(o.pan)),
    }
}

impl App {
    /// Resolve live modulated/controlled normalized value for any Rack `InstrumentParam`
    /// exclusively through `view/live_params.rs` (including active `TransformOp::Control` curves).
    pub(super) fn resolve_live_rack_param(
        &self,
        rack_id: Id,
        target: InstrumentParam,
        query_time: f64,
        live_cache: &mut LiveParamCache,
    ) -> Option<f32> {
        let addr = ParamRef::from_voice(rack_id, target);
        self.evaluate_live_param_cached(addr, query_time, live_cache)
    }

    /// Borrow `module` directly when unmodulated, or clone only that single `RackModule`
    /// and apply live normalized values via `ModuleKind::write_normalized` (zero `RackPatch` clone).
    pub(super) fn live_effective_module<'a>(
        &self,
        rack_id: Id,
        zone_id: u16,
        module: &'a RackModule,
        query_time: f64,
        live_cache: &mut LiveParamCache,
    ) -> (Cow<'a, RackModule>, bool) {
        let frames = self.module_sample_frames(rack_id, zone_id, module.id);
        let mut eff_mod: Option<RackModule> = None;
        let mut markers = cadence_core::score::FrameControls::default();
        if frames != 0 && matches!(module.kind, ModuleKind::Sampler(_)) {
            let key = cadence_core::rack::module_sample_key(rack_id, zone_id, module.id);
            if let Some(state) = self.live_sampler_frames(key, query_time, live_cache) {
                let mut effective = module.clone();
                if let ModuleKind::Sampler(sampler) = &mut effective.kind {
                    sampler.apply_params(state.params);
                }
                eff_mod = Some(effective);
                markers = state.controls;
            }
        }
        for &param in module.kind.tag().params() {
            if markers.get(param) != cadence_core::score::FrameValue::Written {
                continue;
            }
            let target = InstrumentParam::Module {
                zone: zone_id,
                module: module.id,
                param,
            };
            if let Some(norm) =
                self.resolve_live_rack_param(rack_id, target, query_time, live_cache)
            {
                let m = eff_mod.get_or_insert_with(|| module.clone());
                let _ = m.kind.write_normalized(param, norm, frames);
            }
        }
        match eff_mod {
            Some(m) => (Cow::Owned(m), true),
            None => (Cow::Borrowed(module), false),
        }
    }

    #[cfg(test)]
    pub(in crate::view) fn build_rack_view(
        &self,
        rack_ref: RackRef,
        cursor: usize,
        snapshot: &AudioSnapshot,
    ) -> RackLensView {
        let rack_ui = self
            .workspace()
            .rack_ui_for_target(rack_ref)
            .copied()
            .unwrap_or_default();
        self.build_rack_view_with_ui(rack_ref, &rack_ui, cursor, snapshot)
    }

    pub(in crate::view) fn build_rack_view_with_ui(
        &self,
        rack_ref: RackRef,
        rack_ui: &crate::RackUiState,
        cursor: usize,
        snapshot: &AudioSnapshot,
    ) -> RackLensView {
        let query_time = self.live_query_time(snapshot);
        let mut live_cache = LiveParamCache::for_snapshot(snapshot);
        let raw_controls =
            self.control_descriptors_with_rack_ui(Detail::Rack(rack_ref), Some(rack_ui));
        let (mut controls, control_cursor) = map_controls_with_cache(
            self,
            &raw_controls,
            cursor,
            Some(query_time),
            &mut live_cache,
        );
        let live_waveform = match rack_ref {
            RackRef::Master => sanitize_wave(&snapshot.waveform),
            RackRef::Rack(id) => sanitize_wave(snapshot.track_waveform(id)),
        };

        let Some(rack_obj) = self.project().rack_ref(rack_ref) else {
            return RackLensView {
                rack_ref,
                name: match rack_ref {
                    RackRef::Master => "Master".into(),
                    RackRef::Rack(id) => format!("Rack {id}"),
                },
                role: RackRole::Voice,
                output_label: String::new(),
                muted: false,
                solo: false,
                chain_focus: crate::RackChainFocus::Overview,
                menu: crate::RadialTarget::DeckGeneric {
                    deck: crate::DeckKind::Rack,
                },
                controls,
                control_cursor,
                chain_effects: Vec::new(),
                chain_modulators: Vec::new(),
                focused_effect: None,
                focused_modulator: None,
                visual: RackLensVisualView::Missing,
            };
        };
        let row = raw_controls.get(control_cursor).map(|c| &c.target);
        let menu = RackItem::selected(self.project(), rack_ref, rack_ui, row)
            .map_or(crate::RadialTarget::MixerRack { rack: rack_ref }, |item| {
                crate::RadialTarget::in_sound_rack(self.project(), item)
            });

        let role = rack_obj.role();
        let output_label = if rack_ref.is_master() {
            "DAC / WAV".to_string()
        } else {
            self.rack_name(rack_obj.out.output).to_string()
        };
        let muted = self.flags().rack_muted(rack_ref);
        let solo = self.flags().rack_solo(rack_ref);
        let chain_focus = rack_ui.chain_focus();

        let chain_effects: Vec<RackInsertCardView> = rack_obj
            .chain
            .iter()
            .map(|d| {
                let hero_raw: Vec<Control> = super::effect::curated_effect_hero_params(&d.kind)
                    .iter()
                    .filter_map(|&param| {
                        let norm = d.read_normalized(param)?;
                        let native = param.denormalize(norm);
                        let addr = ParamRef::Effect {
                            device: d.id,
                            param,
                        };
                        Some(Control {
                            group: d.kind.short_tag(),
                            label: param.label().into(),
                            display: self.format_effect_param_native(param, native),
                            normalized: Some(norm),
                            target: crate::ControlTarget::Param(addr),
                            controlled: self.param_is_controlled(addr),
                        })
                    })
                    .collect();
                let (hero_controls, _) =
                    map_controls_with_cache(self, &hero_raw, 0, Some(query_time), &mut live_cache);
                RackInsertCardView {
                    device_id: d.id,
                    name: d.name.clone(),
                    kind_badge: d.kind.label(),
                    bypassed: d.bypassed,
                    active: chain_focus == crate::RackChainFocus::Effect(d.id),
                    gr_db: snapshot.effect_gain_reduction_db(d.id),
                    visual: self.build_effect_visual_for(
                        d.id,
                        query_time,
                        snapshot,
                        &mut live_cache,
                    ),
                    hero_controls,
                }
            })
            .collect();

        let chain_modulators: Vec<RackModCardView> = rack_obj
            .modulators
            .iter()
            .map(|m| {
                let is_lfo = matches!(m.kind, cadence_core::mixer::RackModKind::Lfo(_));
                let tag = m.kind.tag().short_badge();
                let active = chain_focus == crate::RackChainFocus::Modulator(m.id);
                let mut raw_mod_controls = Vec::new();
                self.push_rack_modulator_controls(rack_ref, m.id, &mut raw_mod_controls);
                let (all_mod_controls, _) = map_controls_with_cache(
                    self,
                    &raw_mod_controls,
                    if active { cursor } else { 0 },
                    Some(query_time),
                    &mut live_cache,
                );
                let hero_params = pods::curated_hero_params(m.kind.tag());
                let hero_controls: Vec<ControlView> = hero_params
                    .iter()
                    .filter_map(|&hp| {
                        let target_addr = ParamRef::RackMod {
                            rack: rack_ref,
                            modulator: m.id,
                            param: hp,
                        };
                        all_mod_controls
                            .iter()
                            .find(|cv| cv.address == Some(target_addr))
                            .cloned()
                    })
                    .collect();
                let pods = pods::build_rack_mod_pods(is_lfo, &all_mod_controls);
                let links: Vec<RackModLinkView> = rack_obj
                    .mod_links
                    .iter()
                    .filter(|l| l.from_mod == m.id)
                    .filter_map(|l| {
                        let link_addr = ParamRef::RackModLink {
                            rack: rack_ref,
                            link: l.id,
                        };
                        let mut amount_control = all_mod_controls
                            .iter()
                            .find(|cv| cv.address == Some(link_addr))?
                            .clone();
                        amount_control.label = "Depth".into();
                        Some(RackModLinkView {
                            link_id: l.id,
                            target_label: crate::links_ui::format_rack_mod_target(
                                self.project(),
                                rack_ref,
                                l.target,
                            ),
                            amount_control,
                        })
                    })
                    .collect();
                let trigger_lane_label = m
                    .trigger_lane
                    .and_then(|lid| self.lane(lid).map(|l| l.name.clone()))
                    .unwrap_or_else(|| "Any Incoming".into());
                let visual = self.build_rack_mod_visual(
                    rack_ref,
                    m,
                    query_time,
                    if active {
                        live_waveform.clone()
                    } else {
                        Vec::new()
                    },
                    &mut live_cache,
                );
                RackModCardView {
                    mod_id: m.id,
                    name: m.name.clone(),
                    is_lfo,
                    tag,
                    bypassed: m.bypassed,
                    active,
                    trigger_lane_label,
                    visual,
                    hero_controls,
                    pods,
                    links,
                }
            })
            .collect();

        let focused_effect = match chain_focus {
            crate::RackChainFocus::Effect(dev_id) => {
                Some(Box::new(self.build_effect_view_with_cache(
                    dev_id,
                    cursor,
                    query_time,
                    snapshot,
                    &mut live_cache,
                )))
            }
            _ => None,
        };
        let focused_modulator = match chain_focus {
            crate::RackChainFocus::Modulator(mod_id) => chain_modulators
                .iter()
                .find(|m| m.mod_id == mod_id)
                .cloned()
                .map(Box::new),
            _ => None,
        };

        let (RackRef::Rack(id), Some(rack)) = (rack_ref, rack_obj.voice_patch()) else {
            let project = self.project();
            let incoming_sources: Vec<(String, RackRole)> = project
                .racks
                .iter()
                .filter(|r| {
                    r.out.output == rack_ref
                        || rack_ref
                            .id()
                            .is_some_and(|tid| r.out.sends.iter().any(|s| s.target == tid))
                })
                .map(|r| (r.name.clone(), r.role()))
                .collect();
            let mut out_controls = Vec::new();
            let mut send_controls = Vec::new();
            let mut duck_controls = Vec::new();
            let mut link_controls = Vec::new();
            for cv in &controls {
                match cv.module {
                    "OUT" | "ROUTING" => out_controls.push(cv.clone()),
                    "SENDS" => send_controls.push(cv.clone()),
                    "DUCK" => duck_controls.push(cv.clone()),
                    "LINKS" => link_controls.push(cv.clone()),
                    _ => {}
                }
            }
            let meter = snapshot.rack_meter(rack_ref).copied();
            let meter_norms = meter.as_ref().map(super::StereoMeterNorms::from_rack_meter);
            let (gr_db, gr_hold_db, gr_tag) =
                super::mixer::strip_dynamics_gr(&rack_obj.chain, snapshot);
            let peak_db_label = if let Some(m) = meter {
                let pk = m.output_peak[0].max(m.output_peak[1]);
                format!("{} dB", cadence_core::dsp::format_db_fixed(pk).trim())
            } else {
                "-- dB".into()
            };
            return RackLensView {
                rack_ref,
                name: rack_obj.name.clone(),
                role,
                output_label,
                muted,
                solo,
                chain_focus,
                menu,
                controls,
                control_cursor,
                chain_effects,
                chain_modulators,
                focused_effect,
                focused_modulator,
                visual: RackLensVisualView::Bus(Box::new(BusRackView {
                    incoming_sources,
                    out_controls,
                    send_controls,
                    duck_controls,
                    link_controls,
                    meter,
                    meter_norms,
                    gr_db,
                    gr_hold_db,
                    gr_tag,
                    live_waveform,
                    peak_db_label,
                    observed: output_observed(snapshot),
                })),
            };
        };

        let active_tab = rack_ui.tab;
        let selected_zone = rack.clamp_zone_index(rack_ui.zone_cursor);
        let tabs: Vec<(RackTab, &'static str, bool)> = RackTab::ALL
            .iter()
            .map(|&t| (t, t.label(), t == active_tab))
            .collect();
        let zone_views = if active_tab == RackTab::Zones || rack.zones.len() > 1 {
            zones::build_rack_zone_views(rack, selected_zone)
        } else {
            Vec::new()
        };

        for (cv, raw) in controls.iter_mut().zip(&raw_controls) {
            if raw.group != "QUICK" && raw.group != "CARD" {
                if let crate::ControlTarget::Param(addr) = raw.target {
                    cv.pinned = addr.as_voice().is_some_and(|(rack_id, target)| {
                        rack_id == id && rack.panel_pins.iter().any(|p| p.target == target)
                    });
                }
            }
        }

        let (
            active_zone_id,
            active_zone_name,
            modules,
            visual,
            quick_cards,
            quick_cables,
            quick_out_controls,
            core_pods,
            routing_pod,
            bus_out_control,
            patchbay,
            selected_zone_summary,
        ) = if let Some(zone) = rack.zones.get(selected_zone) {
            let (
                modules,
                visual,
                quick_cards,
                quick_cables,
                quick_out_controls,
                core_pods,
                routing_pod,
                bus_out_control,
            ) = if active_tab == RackTab::Panel {
                let (modules, active_module_id) =
                    zones::build_rack_module_pills(rack, zone, rack_ui.panel_slot);
                let visual = self.build_module_visual(
                    id,
                    rack,
                    zone,
                    active_module_id,
                    snapshot,
                    query_time,
                    live_waveform.clone(),
                    &mut live_cache,
                );
                if let Some(mod_id) = active_module_id {
                    let (cp, rp, bo) = zone
                        .module(mod_id)
                        .map(|m| pods::build_focused_module_pods(zone, m, &controls))
                        .unwrap_or_default();
                    (
                        modules,
                        visual,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        cp,
                        rp,
                        bo,
                    )
                } else {
                    let (qc, qo) = pods::build_quick_cards_and_out(
                        self,
                        id,
                        rack,
                        zone,
                        &modules,
                        &controls,
                        snapshot,
                        query_time,
                        &live_waveform,
                        &mut live_cache,
                    );
                    let cables = pods::build_quick_cables(zone, &qc);
                    (modules, visual, qc, cables, qo, Vec::new(), None, None)
                }
            } else {
                (
                    Vec::new(),
                    visuals::empty_pinned_overview(Vec::new()),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    None,
                    None,
                )
            };
            let patchbay = if active_tab == RackTab::Patchbay {
                self.build_patchbay_view(
                    id,
                    zone,
                    rack_ui,
                    live_waveform.clone(),
                    snapshot,
                    query_time,
                    &mut live_cache,
                )
            } else {
                patchbay::empty_patchbay_view(Vec::new())
            };
            let summary = if active_tab == RackTab::Zones {
                zones::format_selected_zone_summary(zone, selected_zone, rack.zones.len())
            } else {
                String::new()
            };
            (
                zone.id,
                zone.name.clone(),
                modules,
                visual,
                quick_cards,
                quick_cables,
                quick_out_controls,
                core_pods,
                routing_pod,
                bus_out_control,
                patchbay,
                summary,
            )
        } else {
            (
                0,
                String::new(),
                Vec::new(),
                visuals::empty_pinned_overview(if active_tab == RackTab::Panel {
                    live_waveform.clone()
                } else {
                    Vec::new()
                }),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                None,
                None,
                patchbay::empty_patchbay_view(if active_tab == RackTab::Patchbay {
                    live_waveform.clone()
                } else {
                    Vec::new()
                }),
                "No zones · choose + to add a zone".into(),
            )
        };

        let zone_pods = if active_tab == RackTab::Zones {
            pods::build_zone_pods(&controls)
        } else {
            Vec::new()
        };

        let kit_name = if rack.kit_name.is_empty() {
            rack_obj.name.clone()
        } else {
            rack.kit_name.clone()
        };

        RackLensView {
            rack_ref,
            name: rack_obj.name.clone(),
            role,
            output_label,
            muted,
            solo,
            chain_focus,
            menu,
            controls,
            control_cursor,
            chain_effects,
            chain_modulators,
            focused_effect,
            focused_modulator,
            visual: RackLensVisualView::Voice(Box::new(VoiceRackView {
                strip_scroll: rack_ui.strip_scroll,
                kit_name,
                active_tab,
                tabs,
                active_zone_id,
                active_zone_name,
                zone_count: rack.zones.len(),
                modules,
                visual,
                quick_cards,
                quick_cables,
                quick_out_controls,
                kit_grid: rack_ui.kit_grid && rack.zones.len() > 1,
                core_pods,
                routing_pod,
                bus_out_control,
                zone_pods,
                patchbay,
                zones: zone_views,
                selected_zone_summary,
                live_waveform,
            })),
        }
    }

    pub(in crate::view) fn build_output_view(&self, snapshot: &AudioSnapshot) -> OutputDeckView {
        use cadence_core::dsp::{format_db_fixed, lin_to_meter_norm};
        let master = snapshot.rack_meter(RackRef::Master);
        let (master_gr_db, master_gr_hold_db, master_gr_tag) = if self.is_solo_auditioning() {
            (0.0, 0.0, None)
        } else {
            super::mixer::strip_dynamics_gr(&self.project().master.chain, snapshot)
        };
        let observed = output_observed(snapshot);
        let rms_left = master.map_or(0.0, |m| sanitize_sample(m.output_rms[0]).max(0.0));
        let rms_right = master.map_or(0.0, |m| sanitize_sample(m.output_rms[1]).max(0.0));
        let stereo_correlation = master.map_or(0.0, |m| {
            if m.stereo_correlation.is_finite() {
                m.stereo_correlation.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });
        let meter = super::StereoMeterNorms {
            peak_norm: [
                lin_to_meter_norm(snapshot.peak_left),
                lin_to_meter_norm(snapshot.peak_right),
            ],
            rms_norm: Some([lin_to_meter_norm(rms_left), lin_to_meter_norm(rms_right)]),
            hold_norm: master.map(|m| {
                [
                    lin_to_meter_norm(m.output_peak_hold[0]),
                    lin_to_meter_norm(m.output_peak_hold[1]),
                ]
            }),
            input_norm: master.map(|m| {
                [
                    lin_to_meter_norm(m.input_peak[0]),
                    lin_to_meter_norm(m.input_peak[1]),
                ]
            }),
            input_hold_norm: master.map(|m| {
                [
                    lin_to_meter_norm(m.input_peak_hold[0]),
                    lin_to_meter_norm(m.input_peak_hold[1]),
                ]
            }),
            correlation: Some(stereo_correlation),
        };
        let peak_left_db = if observed {
            format!("{} dB", format_db_fixed(snapshot.peak_left))
        } else {
            format!("{} dB", super::UNOBSERVED_DB_FIXED)
        };
        let peak_right_db = if observed {
            format!("{} dB", format_db_fixed(snapshot.peak_right))
        } else {
            format!("{} dB", super::UNOBSERVED_DB_FIXED)
        };
        let hold_summary = observed.then(|| match master {
            Some(m) => {
                let pre = format!(
                    " · Pre {}",
                    format_db_fixed(m.input_peak_hold[0].max(m.input_peak_hold[1]))
                );
                format!(
                    "Hold L {} R {}{pre}",
                    format_db_fixed(m.output_peak_hold[0]),
                    format_db_fixed(m.output_peak_hold[1]),
                )
            }
            None => format!(
                "Hold L {} R {}",
                super::UNOBSERVED_DB_FIXED,
                super::UNOBSERVED_DB_FIXED
            ),
        });
        OutputDeckView {
            title: if self.is_solo_auditioning() {
                "AUDITION OUTPUT · 32-bit float"
            } else {
                "MASTER OUTPUT · 32-bit float"
            },
            waveform: sanitize_wave(&snapshot.waveform),
            meter,
            peak_left_db,
            peak_right_db,
            hold_summary,
            input_left: master.map(|m| m.input_peak[0]),
            input_right: master.map(|m| m.input_peak[1]),
            input_hold_left: master.map(|m| m.input_peak_hold[0]),
            input_hold_right: master.map(|m| m.input_peak_hold[1]),
            peak_left: snapshot.peak_left,
            peak_right: snapshot.peak_right,
            rms_left,
            rms_right,
            stereo_correlation,
            hold_left: master.map(|m| m.output_peak_hold[0]),
            hold_right: master.map(|m| m.output_peak_hold[1]),
            hot: master.is_some_and(|m| m.hot),
            clipped: master.is_some_and(|m| m.clipped),
            master_gr_db,
            master_gr_hold_db,
            master_gr_tag,
            observed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::DeckView;
    use cadence_core::material::Project;
    use cadence_core::rack::{ModuleParam, PanelPin};

    #[test]
    fn rack_pins_quick_tab_projects_live_dry_waveform_to_pinned_overview() {
        let mut project = Project::demo();
        let rack = project
            .racks
            .iter_mut()
            .find(|r| r.is_voice())
            .expect("demo voice rack");
        let rack_id = rack.id;
        let patch = rack.voice_patch_mut().expect("voice patch");
        let zone_id = patch.zones[0].id;
        let filter_mod_id = patch.zones[0]
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
            .expect("demo filter module")
            .id;
        patch.panel_pins = vec![PanelPin {
            target: InstrumentParam::Module {
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Cutoff,
            },
            label: "Cutoff".into(),
        }];

        let mut app = App::new_in_memory(project, "rack-pins-scope.json".into()).unwrap();
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        assert_eq!(app.workspace().rack_ui().tab, RackTab::Panel);
        assert_eq!(app.workspace().rack_ui().panel_slot, 0);

        let wave: Vec<f32> = (0..256)
            .map(|i| ((i as f32 / 256.0) * std::f32::consts::TAU * 3.0).sin() * 0.72)
            .collect();
        let mut snap = AudioSnapshot {
            playing: true,
            sample_rate: 48_000,
            track_count: 1,
            track_waveforms: vec![wave.clone()],
            ..AudioSnapshot::default()
        };
        snap.track_ids[0] = rack_id;

        let frame = app.frame_view(&snap, "live");
        let rack_view = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(v) if v.rack_ref == RackRef::Rack(rack_id) => Some(v.as_ref()),
                _ => None,
            })
            .expect("rack deck open");
        let RackLensVisualView::Voice(voice) = &rack_view.visual else {
            panic!("expected Voice visual");
        };
        assert_eq!(voice.modules[0].tag, "PINS");
        assert_eq!(voice.modules[0].label, "Quick");
        assert!(voice.modules[0].active);

        let ModuleVisualView::PinnedOverview {
            pin_count,
            live_waveform,
            ..
        } = &voice.visual
        else {
            panic!("expected PinnedOverview on PINS Quick tab");
        };
        assert_eq!(*pin_count, 1);
        assert_eq!(live_waveform.len(), wave.len());
        let peak = live_waveform
            .iter()
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.70,
            "PINS Quick DRY SCOPE must carry non-zero live_waveform samples, got peak={peak}"
        );
        assert_eq!(voice.live_waveform, *live_waveform);

        // Switching to Patchbay projects the same sanitized waveform onto `patchbay.live_waveform`.
        app.set_rack_tab(RackTab::Patchbay);
        let pb_frame = app.frame_view(&snap, "live");
        let pb_rack = pb_frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Rack(v) if v.rack_ref == RackRef::Rack(rack_id) => Some(v.as_ref()),
                _ => None,
            })
            .expect("rack deck open on Patchbay");
        let RackLensVisualView::Voice(pb_voice) = &pb_rack.visual else {
            panic!("expected Voice visual on Patchbay");
        };
        assert_eq!(pb_voice.patchbay.live_waveform, *live_waveform);
    }

    #[test]
    fn rack_lens_projects_voice_bus_return_and_master_uniformly() {
        let mut project = Project::demo();
        let bus_id = project.max_id() + 1;
        let ret_id = bus_id + 1;
        project
            .racks
            .push(cadence_core::mixer::Rack::bus(bus_id, "Drum Bus"));
        project
            .racks
            .push(cadence_core::mixer::Rack::return_rack(ret_id, "Hall"));
        let voice_id = project.racks.iter().find(|r| r.is_voice()).unwrap().id;
        project.rack_mut(voice_id).unwrap().out.output = RackRef::Rack(bus_id);
        project
            .rack_mut(voice_id)
            .unwrap()
            .out
            .sends
            .push(cadence_core::mixer::RackSend {
                target: ret_id,
                amount: 0.35,
            });

        let mut app = App::new_in_memory(project, "rack-roles.json".into()).unwrap();
        let snap = AudioSnapshot::default();

        // Voice Rack -> Voice visual
        let voice_view = app.build_rack_view(RackRef::Rack(voice_id), 0, &snap);
        assert_eq!(voice_view.role, RackRole::Voice);
        assert_eq!(voice_view.output_label, "Drum Bus");
        assert!(matches!(voice_view.visual, RackLensVisualView::Voice(_)));

        // Bus Rack -> Bus visual with incoming source
        let bus_view = app.build_rack_view(RackRef::Rack(bus_id), 0, &snap);
        assert_eq!(bus_view.role, RackRole::Bus);
        assert_eq!(bus_view.output_label, "Master");
        let RackLensVisualView::Bus(bus) = &bus_view.visual else {
            panic!("expected Bus visual for Bus rack");
        };
        assert_eq!(bus.incoming_sources.len(), 1);
        assert!(!bus.out_controls.is_empty());

        // Return Rack -> Bus visual receiving send source
        let ret_view = app.build_rack_view(RackRef::Rack(ret_id), 0, &snap);
        assert_eq!(ret_view.role, RackRole::Return);
        let RackLensVisualView::Bus(ret) = &ret_view.visual else {
            panic!("expected Bus visual for Return rack");
        };
        assert_eq!(ret.incoming_sources.len(), 1);

        // Master Rack -> Bus visual with DAC / WAV output
        app.open_rack(RackRef::Master).unwrap();
        let master_view = app.build_rack_view(RackRef::Master, 0, &snap);
        assert_eq!(master_view.role, RackRole::Master);
        assert_eq!(master_view.output_label, "DAC / WAV");
        assert!(matches!(master_view.visual, RackLensVisualView::Bus(_)));
    }
}
