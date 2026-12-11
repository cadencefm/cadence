//! Semantic Sound Rack, Object, and Output lens views with pre-sampled GPU plot curves.
use super::live_params::LiveParamCache;
use super::output_observed;
use crate::layout::DeckKind;
use crate::rack::RackTab;
use crate::{App, Control, Detail, EditScope};
use cadence_core::dsp::sanitize_sample;
use cadence_core::material::{
    Block, BlockKind, ContextMode, Home, Id, InstanceAt, Lane, Node, NodeBody, Placement, Project,
    TransformOp, VoiceSlots,
};
use cadence_core::mixer::{RackRef, RackRole};
use cadence_core::params::{format_hz, format_pan, ConductorSlotParam, InstrumentParam, ParamRef};
use cadence_core::playback::{self, PlaybackUse};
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

/// One evaluated note bar rendered inside an Object deck's live mini piano-roll preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectPreviewNote {
    pub step: f32,
    pub gate: f32,
    pub midi: u8,
    pub velocity: f32,
    pub local_exception: bool,
}

/// Live evaluated mini piano-roll preview shown on Placement, Section, and Lane decks.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectPreviewView {
    pub header: String,
    pub total_steps: u32,
    pub steps_per_bar: u8,
    pub steps_per_beat: u8,
    pub min_midi: u8,
    pub max_midi: u8,
    pub min_note: &'static str,
    pub mid_note: &'static str,
    pub max_note: &'static str,
    pub notes: Vec<ObjectPreviewNote>,
    pub playhead_step: Option<f32>,
    pub is_silence: bool,
    pub empty_hint: String,
    pub placement_id: Option<Id>,
    /// `(0-based bar_offset, exception_step_count)` for clickable Bar-Exception pills in `Roll` view.
    pub exception_bars: Vec<(u32, usize)>,
}

/// Semantic category of an [`ObjectChainPillView`] for pure `FrameView` styling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectChainPillKind {
    Source,
    #[default]
    Stage,
    Link,
    Effect,
    Duck,
    Modulation,
    Macro,
    Control,
}

/// One clickable stage pill in an Object deck's horizontal Signal / Transform / Insert Chain Ribbon.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectChainPillView {
    pub control_index: usize,
    pub kind: ObjectChainPillKind,
    pub tag: String,
    pub label: String,
    pub detail: String,
    pub bypassed: bool,
    pub shared_badge: Option<String>,
    pub warning: bool,
    pub selected: bool,
}

/// One evaluated note/hit constellation marker along a concentric [`ConductorOrbitRing`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitNoteDot {
    /// Normalized angular position `[0.0, 1.0)` around the ring (`0.0` = `12 o'clock`, clockwise).
    pub angle_norm: f32,
    /// Normalized gate arc span `[0.0, 1.0]` around the ring.
    pub gate_norm: f32,
    pub midi: u8,
    /// Normalized pitch `[0.0, 1.0]` within this ring's pitch span for subtle radial contouring.
    pub pitch_norm: f32,
    pub velocity: f32,
    pub local_exception: bool,
}

/// One concentric loop ring inside the polyrhythmic [`ConductorOrbitView`] stage.
#[derive(Clone, Debug, PartialEq)]
pub struct ConductorOrbitRing {
    pub lane_id: Id,
    pub placement_id: Id,
    pub start_step: u32,
    pub color_index: usize,
    pub lane_name: String,
    pub node_name: String,
    pub rack_name: String,
    pub cycle_steps: u32,
    pub cycle_badge: String,
    pub phase_label: &'static str,
    pub offset_steps: i32,
    /// Normalized angular phase handle `[0.0, 1.0)` for `offset_steps` (`0.0` = `12 o'clock`).
    pub phase_angle_norm: f32,
    pub is_hero: bool,
    pub muted: bool,
    pub notes: Vec<OrbitNoteDot>,
    pub playhead_angle_norm: Option<f32>,
}

/// Polyrhythmic concentric phase-ring visualizer shown on `Section` and `Placement` stages.
#[derive(Clone, Debug, PartialEq)]
pub struct ConductorOrbitView {
    pub header: String,
    pub section_name: Option<String>,
    pub span_steps: u32,
    pub steps_per_bar: u8,
    pub steps_per_beat: u8,
    pub master_playhead_norm: Option<f32>,
    pub rings: Vec<ConductorOrbitRing>,
}

#[derive(Clone, Debug)]
pub struct ObjectDeckView {
    pub kind: DeckKind,
    pub title: String,
    pub controls: Vec<ControlView>,
    pub control_cursor: usize,
    pub stage_mode: crate::ObjectStageMode,
    pub chain_pills: Vec<ObjectChainPillView>,
    pub can_wrap_chain: bool,
    pub wrap_button_label: &'static str,
    pub orbit: Option<ConductorOrbitView>,
    pub preview: Option<ObjectPreviewView>,
    /// Active `TransformOp::Control` chain warnings relevant to this lane/placement.
    pub warnings: Vec<String>,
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

pub(in crate::view) fn map_controls(
    app: &App,
    controls: &[Control],
    cursor: usize,
    query_time: Option<f64>,
) -> (Vec<ControlView>, usize) {
    let mut cache = LiveParamCache::default();
    map_controls_with_cache(app, controls, cursor, query_time, &mut cache)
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
                        let live_str = app.format_param_normalized_value(addr, live_norm);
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
                    crate::ControlTarget::PlacementStart(_)
                        | crate::ControlTarget::PlacementLength(_)
                        | crate::ControlTarget::PlacementOffset(_)
                        | crate::ControlTarget::PlacementPhase(_)
                        | crate::ControlTarget::PlacementContext(_)
                        | crate::ControlTarget::PlacementScope(_)
                        | crate::ControlTarget::SectionLength(_)
                        | crate::ControlTarget::SectionRepeat { .. }
                        | crate::ControlTarget::SectionTimeSignature(_)
                        | crate::ControlTarget::SectionKey(_)
                        | crate::ControlTarget::SectionValue { .. }
                        | crate::ControlTarget::InstanceValue { .. }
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
            ControlView {
                control_index: i,
                module: c.group,
                label: c.label.clone(),
                display,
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

const OBJECT_PREVIEW_MIN_STEPS: u32 = 16;
const OBJECT_PREVIEW_MAX_STEPS: u32 = 512;

fn format_note_count(count: usize) -> String {
    if count == 1 {
        "1 note".into()
    } else {
        format!("{count} notes")
    }
}

fn preview_pitch_range(notes: &[ObjectPreviewNote], fallback_root: u8) -> (u8, u8) {
    let Some(first) = notes.first() else {
        let center = fallback_root.clamp(24, 96);
        return (
            center.saturating_sub(12),
            center.saturating_add(12).min(127),
        );
    };
    let mut lo = first.midi;
    let mut hi = first.midi;
    for note in &notes[1..] {
        lo = lo.min(note.midi);
        hi = hi.max(note.midi);
    }
    let mut min_m = lo.saturating_sub(2);
    let mut max_m = hi.saturating_add(2).min(127);
    if max_m.saturating_sub(min_m) < 12 {
        let center = ((u16::from(min_m) + u16::from(max_m)) / 2) as u8;
        min_m = center.saturating_sub(6);
        max_m = min_m.saturating_add(12).min(127);
        if max_m.saturating_sub(min_m) < 12 {
            min_m = max_m.saturating_sub(12);
        }
    }
    (min_m, max_m)
}

#[derive(Clone, Copy)]
struct PlacementPreviewWindow {
    owner: Option<InstanceAt>,
    audible_from: u32,
    start: u32,
    steps: u32,
}

/// Evaluate a placement preview window using `cadence_core::material::Project::placement_notes_at`
/// as the authoritative compiler SPOT for chain evaluation, local step exceptions, retrigger,
/// harmony, voice, and feel.
fn evaluate_placement_window(
    project: &Project,
    lane: &Lane,
    placement: &Placement,
    window: PlacementPreviewWindow,
    live_values: &[(ParamRef, f32)],
    out: &mut Vec<ObjectPreviewNote>,
) {
    let mut sounding = Vec::with_capacity(8);
    for rel in 0..window.steps {
        let song_step = window.start + rel;
        sounding.clear();
        if project
            .placement_notes_at(
                lane,
                placement,
                window.owner,
                window.audible_from,
                song_step,
                live_values,
                &mut sounding,
            )
            .is_ok()
        {
            for note in &sounding {
                out.push(ObjectPreviewNote {
                    step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                    gate: note.gate,
                    midi: note.midi,
                    velocity: note.velocity,
                    local_exception: note.local_exception,
                });
            }
        }
    }
}

fn first_note_outside_placement_window(
    project: &Project,
    placement: &Placement,
    audible_from: u32,
    audible_until: u32,
    window_start: u32,
    window_end: u32,
) -> Option<u32> {
    let mut ev_buf = Vec::with_capacity(4);
    let mut step_has_note = |song_step: u32| -> bool {
        let local_step = (i64::from(song_step) - i64::from(placement.start_step)) as u32;
        if let Some(exc) = placement.exceptions.iter().find(|o| o.step == local_step) {
            return !exc.events.is_empty();
        }
        ev_buf.clear();
        let time = placement.pattern_time(i64::from(song_step));
        cadence_core::evaluate::evaluate_notes_into(project, placement.node, time, &mut ev_buf)
            .is_ok()
            && !ev_buf.is_empty()
    };
    (audible_from..window_start)
        .chain(window_end..audible_until)
        .find(|&s| step_has_note(s))
}

fn first_note_after_node_window(
    project: &Project,
    node_id: Id,
    window_steps: u32,
    period: u64,
) -> Option<u32> {
    let mut ev_buf = Vec::with_capacity(4);
    let end = period.min(u64::from(u32::MAX)) as u32;
    (window_steps..end).find(|&local_step| {
        ev_buf.clear();
        cadence_core::evaluate::evaluate_notes_into(
            project,
            node_id,
            i64::from(local_step),
            &mut ev_buf,
        )
        .is_ok()
            && !ev_buf.is_empty()
    })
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
        let mut any_mod = false;
        for &param in module.kind.tag().params() {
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
                any_mod = true;
            }
        }
        match eff_mod {
            Some(m) => (Cow::Owned(m), any_mod),
            None => (Cow::Borrowed(module), false),
        }
    }

    pub(in crate::view) fn build_rack_view(
        &self,
        rack_ref: RackRef,
        cursor: usize,
        snapshot: &AudioSnapshot,
    ) -> RackLensView {
        let query_time = self.live_query_time(snapshot);
        let mut live_cache = LiveParamCache::default();
        let raw_controls = self.control_descriptors_for(Detail::Rack(rack_ref));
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
                controls,
                control_cursor,
                chain_effects: Vec::new(),
                chain_modulators: Vec::new(),
                focused_effect: None,
                focused_modulator: None,
                visual: RackLensVisualView::Missing,
            };
        };

        let role = rack_obj.role;
        let output_label = if rack_ref.is_master() {
            "DAC / WAV".to_string()
        } else {
            self.rack_name(rack_obj.out.output).to_string()
        };
        let muted = self.flags().rack_muted(rack_ref);
        let solo = self.flags().rack_solo(rack_ref);
        let chain_focus = self.rack_chain_focus(rack_ref);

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

        let (RackRef::Rack(id), Some(rack)) = (rack_ref, rack_obj.voice.as_ref()) else {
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
                .map(|r| (r.name.clone(), r.role))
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

        let rack_ui = self.rack_ui_for(id);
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
                "No zones · Click + or press C to add a zone".into(),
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
            controls,
            control_cursor,
            chain_effects,
            chain_modulators,
            focused_effect,
            focused_modulator,
            visual: RackLensVisualView::Voice(Box::new(VoiceRackView {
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

    pub(in crate::view) fn build_object_view(
        &self,
        kind: DeckKind,
        detail: Detail,
        cursor: usize,
        snapshot: &AudioSnapshot,
    ) -> ObjectDeckView {
        let query_time = matches!(
            detail,
            Detail::Lane(_) | Detail::Placement(_) | Detail::Section(_)
        )
        .then(|| self.live_query_time(snapshot));
        let raw_controls = self.control_descriptors_for(detail);
        let (mut controls, control_cursor) = map_controls(self, &raw_controls, cursor, query_time);

        let project = self.project();
        let lane_warnings = |lane_id: Id| -> Vec<String> {
            project
                .check_control_warnings()
                .into_iter()
                .filter(|w| w.lane_id == lane_id)
                .map(|w| w.message)
                .collect()
        };

        let (title, preview, orbit, warnings) = match detail {
            Detail::Placement(id) => match self.block(id) {
                Some(block) => {
                    let lane_name = self.lane(block.lane).map_or("?", |l| l.name.as_str());
                    let start = block.start_step();
                    let bar_map = project.bar_map();
                    let (bar, beat, sub, rem) = if start >= 0 {
                        let span = bar_map.bar_at_step(start as u64);
                        let (b, bt, s) = bar_map.step_to_bar_beat_step(start as u64);
                        (
                            b as i32,
                            bt as i32,
                            s as i32,
                            (start as u64 - span.start_step) as i32,
                        )
                    } else {
                        let spb = project.time_signature.steps_per_bar() as i32;
                        let spbt = project.time_signature.steps_per_beat() as i32;
                        let r = start.rem_euclid(spb);
                        (start.div_euclid(spb) + 1, r / spbt + 1, r % spbt + 1, r)
                    };
                    let location = match self.placed_section_of(block.home) {
                        Some(placed) => {
                            let scope = if matches!(block.home, Home::Instance(_)) {
                                format!("this {}'s own", placed.name)
                            } else {
                                format!("every {}", placed.name)
                            };
                            let local = i64::from(start) - i64::from(placed.start_step);
                            if local < 0 {
                                let bar_pos = if rem == 0 {
                                    format!("B{bar:02}")
                                } else if sub == 1 {
                                    format!("B{bar:02}.{beat}")
                                } else {
                                    format!("B{bar:02}.{beat}.{sub}")
                                };
                                format!("{bar_pos} (pickup {local}s · {scope})")
                            } else {
                                format!("B{bar:02} · {scope}")
                            }
                        }
                        None => format!("B{bar:02}"),
                    };
                    let title = match &block.kind {
                        BlockKind::Play { placement, .. } => format!(
                            "PLACEMENT {} · {} · {location}",
                            self.node(placement.node)
                                .map_or_else(|| "?".into(), Node::display_name),
                            lane_name,
                        ),
                        BlockKind::Silence { .. } => {
                            format!("SILENCE · {lane_name} · {location}")
                        }
                    };
                    let warnings = if matches!(block.kind, BlockKind::Play { .. }) {
                        lane_warnings(block.lane)
                    } else {
                        Vec::new()
                    };
                    let preview = Some(self.build_placement_preview(&block, snapshot));
                    let orbit = Some(self.build_placement_orbit(&block, snapshot));
                    (title, preview, orbit, warnings)
                }
                None => (format!("PLACEMENT {id}"), None, None, Vec::new()),
            },
            Detail::Section(id) => match self.resolve_placed_section_for_id(id) {
                Some(placed) => {
                    let bar_map = project.bar_map();
                    let bars_lbl = placed.bars_label(&bar_map);
                    let title = format!("SECTION ~{} · {bars_lbl}", placed.name);
                    let preview = Some(self.build_section_preview(&placed, snapshot));
                    let orbit = Some(self.build_section_orbit(&placed, snapshot));
                    (title, preview, orbit, Vec::new())
                }
                None => (format!("SECTION {id}"), None, None, Vec::new()),
            },
            Detail::Lane(id) => match self.lane(id) {
                Some(lane) => {
                    let rack_name = self.rack(lane.rack).map_or("?", |r| r.name.as_str());
                    (
                        format!("LANE {} · {rack_name}", lane.name),
                        Some(self.build_lane_preview(lane, snapshot)),
                        None,
                        lane_warnings(id),
                    )
                }
                None => (format!("LANE {id}"), None, None, Vec::new()),
            },
            _ => (kind.label().into(), None, None, Vec::new()),
        };

        // Attach a `⚠ CTRL` warning pill on any active `TransformOp::Control` chain row flagged
        // by `check_control_warnings()` (unresolved, ambiguous, duplicate-target, or over-limit).
        if !warnings.is_empty() {
            for (cv, raw) in controls.iter_mut().zip(&raw_controls) {
                let crate::ControlTarget::Chain { node: node_id, .. } = raw.target else {
                    continue;
                };
                let Some(node) = project.node(node_id) else {
                    continue;
                };
                if let NodeBody::Apply {
                    op: TransformOp::Control { target },
                    bypassed: false,
                    ..
                } = &node.body
                {
                    let node_name = node.display_name();
                    let matched = warnings.iter().any(|w| {
                        (w.contains(&format!("node '{node_name}'"))
                            && w.contains(&format!("control '{target}'")))
                            || w.contains("exceeds maximum")
                    });
                    if matched && !cv.driver_pills.iter().any(|p| p == "⚠ CTRL") {
                        cv.driver_pills.push("⚠ CTRL".into());
                        cv.driver_pill_kinds.push(ControlDriverPillKind::Warning);
                    }
                }
            }
        }

        let mut chain_pills = Vec::new();
        for (cv, raw) in controls.iter().zip(&raw_controls) {
            if !cv.is_chain_item {
                continue;
            }
            let (pill_kind, tag, label, detail_str) = match &raw.target {
                crate::ControlTarget::Chain { node: node_id, .. } => {
                    let (pill_kind, kind_tag) =
                        project
                            .node(*node_id)
                            .map_or((ObjectChainPillKind::Stage, "STAGE"), |n| match &n.body {
                                NodeBody::Notes { .. } => (ObjectChainPillKind::Source, "NOTES"),
                                NodeBody::Rhythm { .. } => (ObjectChainPillKind::Source, "RHYTHM"),
                                NodeBody::Values { .. } | NodeBody::SeededValues { .. } => {
                                    (ObjectChainPillKind::Stage, "VALUES")
                                }
                                NodeBody::Euclidean { .. } => {
                                    (ObjectChainPillKind::Stage, "EUCLID")
                                }
                                NodeBody::Variation { .. } => (ObjectChainPillKind::Stage, "VARY"),
                                NodeBody::Apply { op, .. } => {
                                    (ObjectChainPillKind::Stage, op.label())
                                }
                            });
                    let concise = cv
                        .display
                        .strip_prefix(kind_tag)
                        .map(str::trim_start)
                        .unwrap_or(cv.display.as_str())
                        .to_string();
                    (
                        pill_kind,
                        kind_tag.to_uppercase(),
                        cv.label.clone(),
                        concise,
                    )
                }
                crate::ControlTarget::Effect(dev_id) => {
                    let bypassed = self.effect(*dev_id).is_some_and(|(_, d)| d.bypassed);
                    chain_pills.push(ObjectChainPillView {
                        control_index: cv.control_index,
                        kind: ObjectChainPillKind::Effect,
                        tag: "FX".into(),
                        label: cv.label.clone(),
                        detail: cv.display.clone(),
                        bypassed,
                        shared_badge: None,
                        warning: false,
                        selected: cv.selected,
                    });
                    continue;
                }
                crate::ControlTarget::Duck(_) => (
                    ObjectChainPillKind::Duck,
                    "DUCK".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::ModulationLink { .. } => (
                    ObjectChainPillKind::Modulation,
                    "MOD".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::MacroBinding { .. } => (
                    ObjectChainPillKind::Macro,
                    "MACRO".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::ControlStage { .. } => (
                    ObjectChainPillKind::Control,
                    "CTRL".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::SongHarmony(_)
                | crate::ControlTarget::Param(ParamRef::Song {
                    slot: ConductorSlotParam::Feel,
                }) => (
                    ObjectChainPillKind::Link,
                    "SONG".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::Lane(_) => (
                    ObjectChainPillKind::Link,
                    "LANE".into(),
                    cv.display.clone(),
                    String::new(),
                ),
                crate::ControlTarget::Node(_) => (
                    ObjectChainPillKind::Link,
                    "NODE".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                crate::ControlTarget::Placement(_) => (
                    ObjectChainPillKind::Link,
                    "EXC".into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
                _ => (
                    ObjectChainPillKind::Stage,
                    cv.module.into(),
                    cv.label.clone(),
                    cv.display.clone(),
                ),
            };
            let shared_badge = cv.driver_pills.iter().find(|p| p.starts_with('×')).cloned();
            let warning = cv
                .driver_pill_kinds
                .contains(&ControlDriverPillKind::Warning);
            chain_pills.push(ObjectChainPillView {
                control_index: cv.control_index,
                kind: pill_kind,
                tag,
                label,
                detail: detail_str,
                bypassed: cv.driver_bypassed,
                shared_badge,
                warning,
                selected: cv.selected,
            });
        }
        let (can_wrap_chain, wrap_button_label) = match detail {
            Detail::Placement(id) => (
                self.block(id).and_then(|b| b.as_play().cloned()).is_some(),
                "+ Wrap",
            ),
            Detail::Lane(id) => (self.lane_representative_chain(id).is_some(), "+ Wrap"),
            _ => (false, ""),
        };

        ObjectDeckView {
            kind,
            title,
            controls,
            control_cursor,
            stage_mode: self.view_state.object_stage_mode,
            chain_pills,
            can_wrap_chain,
            wrap_button_label,
            orbit,
            preview,
            warnings,
        }
    }

    fn build_placement_preview(
        &self,
        block: &Block,
        snapshot: &AudioSnapshot,
    ) -> ObjectPreviewView {
        let project = self.project();
        let lane_name = self.lane(block.lane).map_or("lane", |l| l.name.as_str());
        let block_meter = project.time_signature_at(block.start_step().max(0) as u64);
        let BlockKind::Play { placement, .. } = &block.kind else {
            let length_steps = block.length_steps();
            let (kr, ks) = project.key_at(block.start_step().max(0) as u64);
            let pf = cadence_core::music::key_prefers_flats(kr, ks);
            return ObjectPreviewView {
                header: format!("SILENCE · {length_steps} steps · blocks lower sheets"),
                total_steps: length_steps.max(1),
                steps_per_bar: block_meter.steps_per_bar() as u8,
                steps_per_beat: block_meter.steps_per_beat() as u8,
                min_midi: 48,
                max_midi: 72,
                min_note: cadence_core::music::midi_note_str_in_key(48, pf),
                mid_note: cadence_core::music::midi_note_str_in_key(60, pf),
                max_note: cadence_core::music::midi_note_str_in_key(72, pf),
                notes: Vec::new(),
                playhead_step: None,
                is_silence: true,
                empty_hint: format!("Blocks lower sheets on {lane_name}"),
                placement_id: Some(block.id()),
                exception_bars: Vec::new(),
            };
        };

        let song_steps = project.arrangement_steps() as i64;
        let raw_start = i64::from(placement.start_step);
        let raw_end = raw_start + i64::from(placement.length_steps);
        let audible_from = raw_start.max(0).min(song_steps);
        let audible_until = raw_end.max(0).min(song_steps);
        let owner = block.home.instance();

        if audible_until <= audible_from {
            let total_steps = placement.length_steps.clamp(1, OBJECT_PREVIEW_MAX_STEPS);
            let (fallback_root, fallback_scale) = project.key_at(u64::from(self.arrange_ui.step));
            let pf = cadence_core::music::key_prefers_flats(fallback_root, fallback_scale);
            let kit_center = project
                .lane(block.lane)
                .and_then(|l| crate::navigation::kit_zone_layout(project, l.rack))
                .map(|k| k.center_midi);
            let (min_midi, max_midi) =
                preview_pitch_range(&[], kit_center.unwrap_or(fallback_root));
            let hi = max_midi.max(min_midi.saturating_add(1));
            let mid = ((u16::from(min_midi) + u16::from(hi)) / 2) as u8;
            return ObjectPreviewView {
                header: format!("LIVE PREVIEW · {total_steps} steps · 0 notes"),
                total_steps,
                steps_per_bar: block_meter.steps_per_bar() as u8,
                steps_per_beat: block_meter.steps_per_beat() as u8,
                min_midi,
                max_midi,
                min_note: cadence_core::music::midi_note_str_in_key(min_midi, pf),
                mid_note: cadence_core::music::midi_note_str_in_key(mid, pf),
                max_note: cadence_core::music::midi_note_str_in_key(hi, pf),
                notes: Vec::new(),
                playhead_step: None,
                is_silence: false,
                empty_hint: "Outside song horizon".into(),
                placement_id: Some(placement.id),
                exception_bars: Vec::new(),
            };
        }

        let bar_map = project.bar_map();
        let audible_len = (audible_until - audible_from) as u32;
        let (window_start, window_steps) = if audible_len <= OBJECT_PREVIEW_MAX_STEPS {
            (audible_from as u32, audible_len)
        } else {
            let cursor_step = i64::from(self.arrange_ui.step);
            let rel_offset = if (audible_from..audible_until).contains(&cursor_step) {
                let snapped = bar_map.snap_bar_down(cursor_step as u64) as i64;
                let rel = (snapped - audible_from).max(0) as u32;
                rel.min(audible_len - OBJECT_PREVIEW_MAX_STEPS)
            } else {
                0
            };
            (audible_from as u32 + rel_offset, OBJECT_PREVIEW_MAX_STEPS)
        };
        let window_end = window_start + window_steps;

        let sheets = project.sheets();
        let mut covered_until = window_start;
        if self.flags().lane_enabled(block.lane) {
            for played in sheets.lane(block.lane) {
                if played.until <= covered_until {
                    continue;
                }
                if played.from > covered_until {
                    break;
                }
                if played.id() == placement.id && played.instance == owner {
                    covered_until = covered_until.max(played.until.min(window_end));
                    if covered_until >= window_end {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let fully_in_compiled = covered_until >= window_end;

        let mut notes = Vec::new();
        let mut used_compiled = false;
        if fully_in_compiled {
            if let Ok(proj) =
                self.arrangement_projection(window_start, window_steps as usize, Some(block.lane))
            {
                used_compiled = true;
                for n in proj.notes {
                    if n.key.placement != placement.id
                        || n.key.song_step < window_start
                        || n.key.song_step >= window_end
                    {
                        continue;
                    }
                    notes.push(ObjectPreviewNote {
                        step: (n.key.song_step - window_start) as f32 + n.offset.clamp(0.0, 0.9999),
                        gate: n.gate,
                        midi: n.midi,
                        velocity: n.velocity,
                        local_exception: n.local_exception,
                    });
                }
            }
        }
        if !used_compiled {
            if let Some(lane) = project.lane(block.lane) {
                evaluate_placement_window(
                    project,
                    lane,
                    placement,
                    PlacementPreviewWindow {
                        owner,
                        audible_from: audible_from as u32,
                        start: window_start,
                        steps: window_steps,
                    },
                    self.session.perf.live_values(),
                    &mut notes,
                );
            }
        }

        let playhead_step = if snapshot.playing
            && self.flags().lane_enabled(block.lane)
            && self.session.perf.lane_state(block.lane).is_none()
        {
            self.song_position_smooth(snapshot).and_then(|song_pos| {
                if song_pos < f64::from(window_start) || song_pos >= f64::from(window_end) {
                    return None;
                }
                let active_here = sheets
                    .at(block.lane, song_pos.floor() as u64)
                    .is_some_and(|played| played.id() == placement.id && played.instance == owner);
                active_here.then_some((song_pos - f64::from(window_start)) as f32)
            })
        } else {
            None
        };

        let conductor_owner =
            project.conductor_owner(u64::from(window_start), placement.context, owner);
        let (fallback_root, fallback_scale) =
            project.key_for(u64::from(window_start), conductor_owner);
        let pf = cadence_core::music::key_prefers_flats(fallback_root, fallback_scale);
        let kit_center = project
            .lane(block.lane)
            .and_then(|l| crate::navigation::kit_zone_layout(project, l.rack))
            .map(|k| k.center_midi);
        let (min_midi, max_midi) = preview_pitch_range(&notes, kit_center.unwrap_or(fallback_root));
        let note_label = format_note_count(notes.len());
        let header = if window_steps < audible_len {
            let bar = bar_map.bar_at_step(u64::from(window_start)).bar + 1;
            format!("LIVE PREVIEW · B{bar:02} · {window_steps}/{audible_len} steps · {note_label}")
        } else {
            format!("LIVE PREVIEW · {window_steps} steps · {note_label}")
        };

        let empty_hint = if notes.is_empty() && window_steps < audible_len {
            if let Some(outside_step) = first_note_outside_placement_window(
                project,
                placement,
                audible_from as u32,
                audible_until as u32,
                window_start,
                window_end,
            ) {
                let bar = bar_map.bar_at_step(u64::from(outside_step)).bar + 1;
                format!("No notes in window · notes exist outside (bar {bar})")
            } else {
                "No notes in span".into()
            }
        } else {
            "No notes in span".into()
        };

        let window_meter = project.time_signature_at(u64::from(window_start));
        let spb_u32 = window_meter.steps_per_bar().max(1) as u32;
        let mut exception_bars: Vec<(u32, usize)> = Vec::new();
        for exc in &placement.exceptions {
            let bar_off = exc.step / spb_u32;
            if let Some(entry) = exception_bars.iter_mut().find(|(b, _)| *b == bar_off) {
                entry.1 += 1;
            } else {
                exception_bars.push((bar_off, 1));
            }
        }
        exception_bars.sort_by_key(|&(b, _)| b);
        let hi = max_midi.max(min_midi.saturating_add(1));
        let mid = ((u16::from(min_midi) + u16::from(hi)) / 2) as u8;
        ObjectPreviewView {
            header,
            total_steps: window_steps,
            steps_per_bar: window_meter.steps_per_bar() as u8,
            steps_per_beat: window_meter.steps_per_beat() as u8,
            min_midi,
            max_midi,
            min_note: cadence_core::music::midi_note_str_in_key(min_midi, pf),
            mid_note: cadence_core::music::midi_note_str_in_key(mid, pf),
            max_note: cadence_core::music::midi_note_str_in_key(hi, pf),
            notes,
            playhead_step,
            is_silence: false,
            empty_hint,
            placement_id: Some(placement.id),
            exception_bars,
        }
    }

    fn build_lane_preview(&self, lane: &Lane, snapshot: &AudioSnapshot) -> ObjectPreviewView {
        let project = self.project();
        let Some((_, node_id)) = self.lane_representative_chain(lane.id) else {
            let fallback_root = crate::navigation::kit_zone_layout(project, lane.rack).map_or_else(
                || project.key_at(u64::from(self.arrange_ui.step)).0,
                |k| k.center_midi,
            );
            let meter = project.time_signature_at(u64::from(self.arrange_ui.step));
            let (min_midi, max_midi) = preview_pitch_range(&[], fallback_root);
            let hi = max_midi.max(min_midi.saturating_add(1));
            let mid = ((u16::from(min_midi) + u16::from(hi)) / 2) as u8;
            return ObjectPreviewView {
                header: "LIVE PREVIEW · no material yet".into(),
                total_steps: OBJECT_PREVIEW_MIN_STEPS,
                steps_per_bar: meter.steps_per_bar() as u8,
                steps_per_beat: meter.steps_per_beat() as u8,
                min_midi,
                max_midi,
                min_note: cadence_core::music::midi_note_str(min_midi),
                mid_note: cadence_core::music::midi_note_str(mid),
                max_note: cadence_core::music::midi_note_str(hi),
                notes: Vec::new(),
                playhead_step: None,
                is_silence: false,
                empty_hint: "Add a placement or launch slot to preview".into(),
                placement_id: None,
                exception_bars: Vec::new(),
            };
        };
        let period = project.node_period(node_id).ok().unwrap_or(16).max(1);
        let total_steps = period.clamp(
            u64::from(OBJECT_PREVIEW_MIN_STEPS),
            u64::from(OBJECT_PREVIEW_MAX_STEPS),
        ) as u32;
        let bar_map = project.bar_map();
        let song_origin = bar_map.snap_bar_down(u64::from(self.arrange_ui.step));
        let empty_voice = VoiceSlots::default();
        let live_values = self.session.perf.live_values();

        let mut notes = Vec::new();
        for local_step in 0..total_steps {
            let song_step = song_origin + u64::from(local_step);
            let time = i64::from(local_step);
            let time_before = (local_step > 0).then_some(time - 1);
            let Ok(sounding) = project.node_notes_at(
                lane,
                node_id,
                &empty_voice,
                ContextMode::Follow,
                None,
                song_step,
                time,
                time_before,
                live_values,
            ) else {
                continue;
            };
            for note in sounding {
                notes.push(ObjectPreviewNote {
                    step: local_step as f32 + note.offset.clamp(0.0, 0.9999),
                    gate: note.gate,
                    midi: note.midi,
                    velocity: note.velocity,
                    local_exception: false,
                });
            }
        }

        let playhead_step = if snapshot.playing {
            let observed_step = self.observed_transport_step(snapshot);
            let sub_frac = f64::from(snapshot.step_fraction.clamp(0.0, 0.9999));
            self.playback_request_of(Some(node_id), EditScope::Definition, observed_step)
                .and_then(|req| {
                    playback::pattern_playback_live(
                        project,
                        self.flags(),
                        self.live_projection(observed_step),
                        req,
                    )
                    .ok()
                })
                .and_then(|proj| {
                    proj.markers.into_iter().find_map(|m| {
                        let matches_lane = (m.lane == Some(lane.id)
                            && matches!(m.kind, PlaybackUse::Placement | PlaybackUse::Override))
                            || (m.kind == PlaybackUse::Audition
                                && self
                                    .session
                                    .perf
                                    .audition
                                    .is_some_and(|a| a.node == node_id));
                        matches_lane.then(|| {
                            (m.source_time + sub_frac).rem_euclid(f64::from(total_steps)) as f32
                        })
                    })
                })
        } else {
            None
        };

        let (fallback_root, fallback_scale) = project.key_at(song_origin);
        let pf = cadence_core::music::key_prefers_flats(fallback_root, fallback_scale);
        let kit_center =
            crate::navigation::kit_zone_layout(project, lane.rack).map(|k| k.center_midi);
        let (min_midi, max_midi) = preview_pitch_range(&notes, kit_center.unwrap_or(fallback_root));
        let note_label = format_note_count(notes.len());
        let header = if period > u64::from(OBJECT_PREVIEW_MAX_STEPS) {
            format!("LIVE PREVIEW · {total_steps}/{period} steps · {note_label}")
        } else {
            format!("LIVE PREVIEW · {total_steps} steps · {note_label}")
        };

        let empty_hint = if notes.is_empty() && period > u64::from(OBJECT_PREVIEW_MAX_STEPS) {
            if let Some(outside_step) =
                first_note_after_node_window(project, node_id, total_steps, period)
            {
                let spb = project.time_signature_at(song_origin).steps_per_bar() as u32;
                let bar = outside_step / spb + 1;
                format!("No notes in window · notes exist outside (bar {bar})")
            } else {
                "No notes in span".into()
            }
        } else {
            "No notes in span".into()
        };

        let origin_meter = project.time_signature_at(song_origin);
        let hi = max_midi.max(min_midi.saturating_add(1));
        let mid = ((u16::from(min_midi) + u16::from(hi)) / 2) as u8;
        ObjectPreviewView {
            header,
            total_steps,
            steps_per_bar: origin_meter.steps_per_bar() as u8,
            steps_per_beat: origin_meter.steps_per_beat() as u8,
            min_midi,
            max_midi,
            min_note: cadence_core::music::midi_note_str_in_key(min_midi, pf),
            mid_note: cadence_core::music::midi_note_str_in_key(mid, pf),
            max_note: cadence_core::music::midi_note_str_in_key(hi, pf),
            notes,
            playhead_step,
            is_silence: false,
            empty_hint,
            placement_id: None,
            exception_bars: Vec::new(),
        }
    }

    fn build_section_preview(
        &self,
        placed: &crate::sections::PlacedSection,
        snapshot: &AudioSnapshot,
    ) -> ObjectPreviewView {
        let project = self.project();
        let window_start = placed.start_step;
        let window_steps = placed.length_steps.clamp(1, OBJECT_PREVIEW_MAX_STEPS);
        let window_end = window_start + window_steps;
        let meter = project.time_signature_at(u64::from(window_start));

        let mut notes = Vec::new();
        if let Ok(proj) = self.arrangement_projection(window_start, window_steps as usize, None) {
            for n in proj.notes {
                if n.key.song_step < window_start || n.key.song_step >= window_end {
                    continue;
                }
                notes.push(ObjectPreviewNote {
                    step: (n.key.song_step - window_start) as f32 + n.offset.clamp(0.0, 0.9999),
                    gate: n.gate,
                    midi: n.midi,
                    velocity: n.velocity,
                    local_exception: n.local_exception,
                });
            }
        }
        let playhead_step = if snapshot.playing {
            self.song_position_smooth(snapshot).and_then(|song_pos| {
                (song_pos >= f64::from(window_start) && song_pos < f64::from(window_end))
                    .then_some((song_pos - f64::from(window_start)) as f32)
            })
        } else {
            None
        };
        let (fallback_root, fallback_scale) = project.key_at(u64::from(window_start));
        let pf = cadence_core::music::key_prefers_flats(fallback_root, fallback_scale);
        let (min_midi, max_midi) = preview_pitch_range(&notes, fallback_root);
        let hi = max_midi.max(min_midi.saturating_add(1));
        let mid = ((u16::from(min_midi) + u16::from(hi)) / 2) as u8;
        let note_label = format_note_count(notes.len());
        ObjectPreviewView {
            header: format!(
                "SECTION ROLL · ~{} · {window_steps} steps · {note_label}",
                placed.name
            ),
            total_steps: window_steps,
            steps_per_bar: meter.steps_per_bar() as u8,
            steps_per_beat: meter.steps_per_beat() as u8,
            min_midi,
            max_midi,
            min_note: cadence_core::music::midi_note_str_in_key(min_midi, pf),
            mid_note: cadence_core::music::midi_note_str_in_key(mid, pf),
            max_note: cadence_core::music::midi_note_str_in_key(hi, pf),
            notes,
            playhead_step,
            is_silence: false,
            empty_hint: "No active placements inside this section".into(),
            placement_id: None,
            exception_bars: Vec::new(),
        }
    }

    fn build_placement_orbit(
        &self,
        hero_block: &Block,
        snapshot: &AudioSnapshot,
    ) -> ConductorOrbitView {
        let placed = self.placed_section_of(hero_block.home);
        let (window_start, span_steps, section_name) = match &placed {
            Some(sec) => (
                sec.start_step,
                sec.length_steps.max(1),
                Some(sec.name.clone()),
            ),
            None => (
                hero_block.start_step().max(0) as u32,
                hero_block.length_steps().max(1),
                None,
            ),
        };
        self.build_orbit_for_window(
            window_start,
            span_steps,
            section_name,
            Some(hero_block),
            snapshot,
        )
    }

    fn build_section_orbit(
        &self,
        placed: &crate::sections::PlacedSection,
        snapshot: &AudioSnapshot,
    ) -> ConductorOrbitView {
        self.build_orbit_for_window(
            placed.start_step,
            placed.length_steps.max(1),
            Some(placed.name.clone()),
            None,
            snapshot,
        )
    }

    fn build_orbit_for_window(
        &self,
        window_start: u32,
        span_steps: u32,
        section_name: Option<String>,
        hero_block: Option<&Block>,
        snapshot: &AudioSnapshot,
    ) -> ConductorOrbitView {
        const MAX_ORBIT_RINGS: usize = 6;
        const MAX_ORBIT_CYCLE_STEPS: u32 = 256;

        let project = self.project();
        let window_end = window_start.saturating_add(span_steps);
        let meter = project.time_signature_at(u64::from(window_start));
        let spb = meter.steps_per_bar().max(1) as u32;
        let spbt = meter.steps_per_beat().max(1) as u8;
        let sheets = project.sheets();
        let live_values = self.session.perf.live_values();

        let smooth_pos = snapshot
            .playing
            .then(|| self.song_position_smooth(snapshot))
            .flatten();
        let master_playhead_norm = smooth_pos.and_then(|pos| {
            (pos >= f64::from(window_start) && pos < f64::from(window_end)).then(|| {
                ((pos - f64::from(window_start)) / f64::from(span_steps.max(1))).rem_euclid(1.0)
                    as f32
            })
        });

        let mut candidate_blocks: Vec<(Block, bool)> = Vec::new();
        if let Some(hero) = hero_block {
            if matches!(hero.kind, BlockKind::Play { .. }) {
                candidate_blocks.push((hero.clone(), true));
            }
        }
        for lane in &project.lanes {
            if candidate_blocks.len() >= MAX_ORBIT_RINGS {
                break;
            }
            if candidate_blocks.iter().any(|(b, _)| b.lane == lane.id) {
                continue;
            }
            for played in sheets.lane(lane.id) {
                if played.until <= window_start {
                    continue;
                }
                if played.from >= window_end {
                    break;
                }
                if let Some(block) = project.block(played.id(), played.instance.map(|inst| inst.id))
                {
                    if matches!(block.kind, BlockKind::Play { .. }) {
                        let is_hero = hero_block.is_some_and(|h| h.id() == block.id());
                        candidate_blocks.push((block, is_hero));
                        break;
                    }
                }
            }
        }

        let mut rings = Vec::with_capacity(candidate_blocks.len());
        for (block, is_hero) in candidate_blocks {
            let BlockKind::Play {
                placement,
                phase,
                offset_steps,
            } = &block.kind
            else {
                continue;
            };
            let Some(lane) = project.lane(block.lane) else {
                continue;
            };
            let period = project
                .node_period(placement.node)
                .ok()
                .unwrap_or(u64::from(placement.length_steps.max(1)))
                .max(1);
            let cycle_steps = (period.min(u64::from(span_steps.max(placement.length_steps).max(1)))
                as u32)
                .clamp(1, MAX_ORBIT_CYCLE_STEPS);
            let cycle_badge = if cycle_steps.is_multiple_of(spb) {
                format!("{}b", cycle_steps / spb)
            } else {
                format!("{cycle_steps}st")
            };

            let audible_from = block.start_step().max(0) as u32;
            let eval_start = audible_from;
            let mut raw_notes = Vec::new();
            evaluate_placement_window(
                project,
                lane,
                placement,
                PlacementPreviewWindow {
                    owner: block.home.instance(),
                    audible_from,
                    start: eval_start,
                    steps: cycle_steps,
                },
                live_values,
                &mut raw_notes,
            );
            let min_midi = raw_notes.iter().map(|n| n.midi).min().unwrap_or(60);
            let max_midi = raw_notes.iter().map(|n| n.midi).max().unwrap_or(min_midi);
            let midi_span = f32::from(max_midi.saturating_sub(min_midi).max(1));
            let cycle_f = cycle_steps as f32;
            let cycle_f64 = f64::from(cycle_steps);
            let eval_offset_from_window = f64::from(eval_start) - f64::from(window_start);
            let notes: Vec<OrbitNoteDot> = raw_notes
                .into_iter()
                .map(|n| OrbitNoteDot {
                    angle_norm: ((eval_offset_from_window + f64::from(n.step)) / cycle_f64)
                        .rem_euclid(1.0) as f32,
                    gate_norm: (n.gate / cycle_f).clamp(1.0 / (cycle_f * 4.0), 0.98),
                    midi: n.midi,
                    pitch_norm: if max_midi == min_midi {
                        0.5
                    } else {
                        (f32::from(n.midi - min_midi) / midi_span).clamp(0.0, 1.0)
                    },
                    velocity: n.velocity.clamp(0.05, 1.0),
                    local_exception: n.local_exception,
                })
                .collect();

            let playhead_angle_norm = smooth_pos.and_then(|pos| {
                if !self.flags().lane_enabled(lane.id) {
                    return None;
                }
                let active_here = sheets
                    .at(lane.id, pos.floor() as u64)
                    .is_some_and(|p| p.id() == placement.id);
                active_here
                    .then(|| ((pos - f64::from(window_start)) / cycle_f64).rem_euclid(1.0) as f32)
            });

            let phase_angle_norm = (*offset_steps as f32 / cycle_f).rem_euclid(1.0);
            let node_name = self
                .node(placement.node)
                .map_or_else(|| "?".into(), Node::display_name);
            let rack_name = self
                .rack(lane.rack)
                .map_or_else(|| "?".into(), |r| r.name.clone());

            let color_index = project
                .lanes
                .iter()
                .position(|l| l.id == lane.id)
                .unwrap_or(0);

            rings.push(ConductorOrbitRing {
                lane_id: lane.id,
                placement_id: placement.id,
                start_step: audible_from,
                color_index,
                lane_name: lane.name.clone(),
                node_name,
                rack_name,
                cycle_steps,
                cycle_badge,
                phase_label: phase.label(),
                offset_steps: *offset_steps,
                phase_angle_norm,
                is_hero,
                muted: !self.flags().lane_enabled(lane.id),
                notes,
                playhead_angle_norm,
            });
        }

        rings.sort_by_key(|r| r.color_index);

        let bars = span_steps / spb;
        let span_lbl = if span_steps.is_multiple_of(spb) && bars > 0 {
            format!("{bars} bar{}", if bars == 1 { "" } else { "s" })
        } else {
            format!("{span_steps} steps")
        };
        let header = match &section_name {
            Some(sec) => format!(
                "CONDUCTOR ORBIT · ~{sec} · {span_lbl} · {} ring{}",
                rings.len(),
                if rings.len() == 1 { "" } else { "s" }
            ),
            None => format!(
                "CONDUCTOR ORBIT · {span_lbl} · {} ring{}",
                rings.len(),
                if rings.len() == 1 { "" } else { "s" }
            ),
        };

        ConductorOrbitView {
            header,
            section_name,
            span_steps,
            steps_per_bar: spb.min(255) as u8,
            steps_per_beat: spbt,
            master_playhead_norm,
            rings,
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
    use cadence_core::music::NoteEvent;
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
        let patch = rack.voice.as_mut().expect("voice patch");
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
        assert_eq!(app.rack_ui.tab, RackTab::Panel);
        assert_eq!(app.rack_ui.panel_slot, 0);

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

    #[test]
    fn lane_detail_preview_evaluates_chain_and_tracks_transpose_nudges() {
        let mut project = Project::demo();
        let lane_id = project.lanes[0].id;
        let base_node = project.lanes[0].placements[0].node;
        let transpose_id = project.max_id() + 1;
        project.nodes.push(Node::named(
            transpose_id,
            "ShiftUp",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 0 },
                bypassed: false,
                main: base_node,
                side: Vec::new(),
            },
        ));
        project.lanes[0].placements[0].node = transpose_id;
        project.lanes[0].launch[0].node = transpose_id;

        let mut app = App::new_in_memory(project, "lane-preview.json".into()).unwrap();
        app.open_lane(lane_id).unwrap();

        let stopped = AudioSnapshot::default();
        let before = app.build_object_view(DeckKind::Lane, Detail::Lane(lane_id), 0, &stopped);
        assert!(before.title.starts_with("LANE Lead"));
        assert!(before
            .controls
            .iter()
            .any(|c| c.module == "LANE" && c.label == "Rack"));
        assert!(before
            .controls
            .iter()
            .any(|c| c.module == "VOICE" && c.label == "Transpose"));
        assert!(before
            .controls
            .iter()
            .any(|c| c.module == "VOICE" && c.label == "Dynamics"));
        assert!(before
            .controls
            .iter()
            .any(|c| c.module == "VOICE" && c.label == "Feel"));
        assert!(before.controls.iter().any(|c| c.module == "LAUNCH"));

        let before_preview = before.preview.expect("Detail::Lane must include preview");
        assert!(!before_preview.is_silence);
        assert!(!before_preview.notes.is_empty());
        assert!(before_preview.total_steps >= OBJECT_PREVIEW_MIN_STEPS);
        assert!(before_preview.playhead_step.is_none());
        let before_midis: Vec<u8> = before_preview.notes.iter().map(|n| n.midi).collect();

        // Select the Transpose row inside `CHAIN` and nudge it up by +1 semitone.
        let chain_idx = app
            .control_descriptors_for(Detail::Lane(lane_id))
            .iter()
            .position(|c| {
                matches!(
                    c.target,
                    crate::ControlTarget::Chain { node, .. } if node == transpose_id
                )
            })
            .expect("Transpose transform must appear in Detail::Lane CHAIN controls");
        app.control_cursor = chain_idx;
        app.nudge_control(1, false, false).unwrap();

        let after =
            app.build_object_view(DeckKind::Lane, Detail::Lane(lane_id), chain_idx, &stopped);
        let after_preview = after.preview.expect("Detail::Lane preview after nudge");
        let after_midis: Vec<u8> = after_preview.notes.iter().map(|n| n.midi).collect();
        assert_eq!(after_midis.len(), before_midis.len());
        for (&old_m, &new_m) in before_midis.iter().zip(&after_midis) {
            assert_eq!(
                new_m,
                old_m.saturating_add(1).min(127),
                "nudging Transpose chain row must immediately shift evaluated preview pitches"
            );
        }

        // Playing while the lane sounds populates a live playhead within `[0, total_steps)`.
        let playing = AudioSnapshot {
            playing: true,
            absolute_step: 4,
            step_fraction: 0.25,
            ..AudioSnapshot::default()
        };
        let live = app.build_object_view(DeckKind::Lane, Detail::Lane(lane_id), 0, &playing);
        let live_preview = live.preview.expect("live Lane preview");
        let ph = live_preview
            .playhead_step
            .expect("playing Lane preview must report live playhead");
        assert!(
            ph >= 0.0 && ph < live_preview.total_steps as f32,
            "playhead {ph} must lie inside 0..{}",
            live_preview.total_steps
        );
    }

    #[test]
    fn placement_detail_handles_play_exceptions_context_chain_warnings_and_silence() {
        use cadence_core::material::{Item, Section, SectionInstance, ValuePoint, ValueUnit};
        use cadence_core::music::StepChange;
        use cadence_core::params::ValueMode;

        let mut project = Project::demo();
        project.sections.clear();
        project.instances.clear();
        let lane_id = project.lanes[0].id;
        let lane_name = project.lanes[0].name.clone();
        let base_node = project.lanes[0].placements[0].node;
        let base_id = project.max_id() + 1;
        let section_id = base_id;
        let instance_id = base_id + 1;
        let play_id = base_id + 2;
        let silence_id = base_id + 3;
        let curve_id = base_id + 4;
        let vel_id = base_id + 5;
        let bad_ctrl_id = base_id + 6;

        project.nodes.push(Node::named(
            curve_id,
            "Sweep",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.5,
                }],
            },
        ));
        // Bypassed Velocity transform + active unresolved Control transform to verify chain badges/warnings.
        project.nodes.push(Node::named(
            vel_id,
            "VelDip",
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.75 },
                bypassed: true,
                main: base_node,
                side: Vec::new(),
            },
        ));
        project.nodes.push(Node::named(
            bad_ctrl_id,
            "BadCtrl",
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "nonexistent_param".into(),
                },
                bypassed: false,
                main: vel_id,
                side: vec![curve_id],
            },
        ));

        let mut play_placement = Placement::new(play_id, bad_ctrl_id, -4, 24);
        play_placement.context = ContextMode::Own;
        play_placement.exceptions.push(StepChange {
            step: 6,
            events: vec![NoteEvent::midi(0, 74).with_velocity(0.9).with_gate(1.0)],
        });

        let mut section = Section::new(section_id, "Chorus", 32);
        section.items.push(Item::Play {
            lane: lane_id,
            placement: play_placement,
        });
        section.items.push(Item::Silence {
            id: silence_id,
            lane: lane_id,
            start_step: 20,
            length_steps: 12,
        });
        project.sections.push(section);
        project
            .instances
            .push(SectionInstance::new(instance_id, section_id, 0));

        let mut app = App::new_in_memory(project, "placement-preview.json".into()).unwrap();
        let stopped = AudioSnapshot::default();

        // 1. Play block with negative pickup (`start_step = -4` => `B00`), ContextMode::Own,
        //    bypassed Velocity row, unresolved Control warning pill + ObjectDeckView.warnings, and exception.
        let play_view =
            app.build_object_view(DeckKind::Placement, Detail::Placement(play_id), 0, &stopped);
        assert!(
            play_view.title.contains("B00") && play_view.title.contains("every Chorus"),
            "negative pickup must format 1-based bar via div_euclid (`B00`) and section scope, got: {}",
            play_view.title
        );
        assert!(
            play_view
                .controls
                .iter()
                .any(|c| c.module == "CONTEXT" && c.display.contains("Own")),
            "Detail::Placement must expose ContextMode"
        );
        assert!(
            play_view.controls.iter().any(|c| c.module == "VOICE"),
            "Detail::Placement must expose VoiceSlots"
        );
        let vel_row = play_view
            .controls
            .iter()
            .find(|c| c.module == "CHAIN" && c.label == "VelDip")
            .expect("VelDip chain row");
        assert!(
            !vel_row.display.contains("bypassed"),
            "BYP pill renders bypass status without duplicating it in display text"
        );
        assert!(vel_row.driver_pills.iter().any(|p| p == "BYP"));
        let ctrl_row = play_view
            .controls
            .iter()
            .find(|c| c.module == "CHAIN" && c.label == "BadCtrl")
            .expect("BadCtrl chain row");
        assert!(ctrl_row.driver_pills.iter().any(|p| p == "⚠ CTRL"));
        assert!(
            !play_view.warnings.is_empty(),
            "unresolved Control transform must surface warnings on ObjectDeckView"
        );

        let play_preview = play_view
            .preview
            .expect("Detail::Placement(Play) must include preview");
        assert!(!play_preview.is_silence);
        assert_eq!(play_preview.total_steps, 20);
        assert!(
            play_preview
                .notes
                .iter()
                .any(|n| n.local_exception && n.midi == 74),
            "placement preview must surface local exceptions with resolved MIDI"
        );
        assert!(play_preview.playhead_step.is_none());

        // Playing inside the placement's audible span sets `playhead_step`.
        let playing = AudioSnapshot {
            playing: true,
            absolute_step: 5,
            step_fraction: 0.5,
            ..AudioSnapshot::default()
        };
        let play_live =
            app.build_object_view(DeckKind::Placement, Detail::Placement(play_id), 0, &playing);
        let ph = play_live
            .preview
            .expect("live placement preview")
            .playhead_step
            .expect("playhead inside placement span");
        assert!((ph - 5.5).abs() < 1e-3, "expected playhead ~5.5, got {ph}");

        // Muting the lane still preserves evaluated placement notes via the direct evaluator.
        app.apply(crate::Action::SetLaneMuted {
            lane: lane_id,
            muted: true,
        })
        .unwrap();
        let muted_play =
            app.build_object_view(DeckKind::Placement, Detail::Placement(play_id), 0, &stopped);
        let muted_preview = muted_play.preview.expect("muted placement preview");
        assert!(
            muted_preview
                .notes
                .iter()
                .any(|n| n.local_exception && n.midi == 74),
            "muted lane placement preview must still evaluate notes and exceptions"
        );

        // 2. Silence block renders `SILENCE · {lane} · B.. · every Chorus` and `is_silence: true`.
        let silence_view = app.build_object_view(
            DeckKind::Placement,
            Detail::Placement(silence_id),
            0,
            &stopped,
        );
        assert!(
            silence_view
                .title
                .starts_with(&format!("SILENCE · {lane_name} · B02 · every Chorus")),
            "expected clean silence title, got: {}",
            silence_view.title
        );
        let silence_preview = silence_view
            .preview
            .expect("Detail::Placement(Silence) must include silence preview");
        assert!(silence_preview.is_silence);
        assert!(silence_preview.notes.is_empty());
        assert!(silence_preview.header.contains("SILENCE"));
        assert!(silence_preview.empty_hint.contains(&lane_name));
    }

    #[test]
    fn long_placement_preview_renders_320_step_notes_and_hints_beyond_512_steps() {
        let mut project = Project::demo();
        project.bars = 48; // 768 steps
        project.sections.clear();
        project.instances.clear();
        project.lanes[0].placements.clear();
        let lane_id = project.lanes[0].id;
        let base_id = project.max_id() + 1;

        // 1. 320-step (20-bar) placement: bars 1..=8 silent (0..128), notes in bars 9..=16 (128..256).
        let node_320_id = base_id;
        let place_320_id = base_id + 1;
        let events_320: Vec<NoteEvent> = (128..256)
            .step_by(16)
            .map(|s| {
                NoteEvent::midi(s as u32, 60)
                    .with_velocity(0.85)
                    .with_gate(1.0)
            })
            .collect();
        project.nodes.push(Node::named(
            node_320_id,
            "Neuro Outro",
            NodeBody::Notes {
                length_steps: 320,
                events: events_320,
            },
        ));
        project.lanes[0]
            .placements
            .push(Placement::new(place_320_id, node_320_id, 0, 320));

        // 2. 640-step (40-bar) placement: bars 1..=32 silent (0..512), notes enter at bar 35 (step 544).
        let node_640_id = base_id + 2;
        let place_640_id = base_id + 3;
        project.nodes.push(Node::named(
            node_640_id,
            "Ultra Long",
            NodeBody::Notes {
                length_steps: 640,
                events: vec![NoteEvent::midi(544, 64).with_velocity(0.9).with_gate(2.0)],
            },
        ));
        let lane_2 = project.lanes[1].id;
        project.lanes[1].placements.clear();
        project.lanes[1]
            .placements
            .push(Placement::new(place_640_id, node_640_id, 0, 640));

        let mut app = App::new_in_memory(project, "long-placement-preview.json".into()).unwrap();
        let stopped = AudioSnapshot::default();
        app.selected_lane = Some(lane_id);
        app.arrange_ui.step = 0;

        let view_320 = app.build_object_view(
            DeckKind::Placement,
            Detail::Placement(place_320_id),
            0,
            &stopped,
        );
        let prev_320 = view_320.preview.expect("320-step placement preview");
        assert_eq!(prev_320.total_steps, 320);
        assert_eq!(
            prev_320.notes.len(),
            8,
            "all 8 notes in bars 9–16 (steps 128..256) must render in LIVE PREVIEW"
        );
        assert!(prev_320.notes.iter().any(|n| (n.step - 128.0).abs() < 1e-3));
        assert!(prev_320.header.contains("320 steps · 8 notes"));

        // 640-step placement viewed from bar 1 shows 512/640 steps and hints that notes exist at bar 35.
        app.selected_lane = Some(lane_2);
        app.arrange_ui.step = 0;
        let view_640 = app.build_object_view(
            DeckKind::Placement,
            Detail::Placement(place_640_id),
            0,
            &stopped,
        );
        let prev_640 = view_640.preview.expect("640-step placement preview");
        assert_eq!(prev_640.total_steps, 512);
        assert!(prev_640.notes.is_empty());
        assert!(prev_640.header.contains("512/640 steps · 0 notes"));
        assert!(
            prev_640.empty_hint.contains("outside") && prev_640.empty_hint.contains("bar 35"),
            "expected out-of-window note hint referencing bar 35, got: {}",
            prev_640.empty_hint
        );
    }
}
