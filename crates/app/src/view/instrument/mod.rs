//! Semantic Instrument, Object, and Output deck views with pre-sampled GPU plot curves.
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
use cadence_core::mixer::ChannelRef;
use cadence_core::music::{NoteEvent, MAX_GATE_STEPS, MAX_RETRIGGER, MIN_GATE_STEPS};
use cadence_core::params::{format_hz, format_pan, InstrumentParam, ParamAddress, VoiceSlotParam};
use cadence_core::playback::{self, PlaybackUse};
use cadence_core::rack::{InPort, ModuleKind, ModuleKindTag, PitchTracking, RackModule};
use cadence_core::runtime::AudioSnapshot;
use cadence_core::sampler::SampleLoopMode;
use std::borrow::Cow;

mod patchbay;
mod visuals;
mod zones;

pub(in crate::view) const RACK_ENV_POINTS: usize = 40;

#[derive(Clone, Debug)]
pub struct ControlView {
    pub module: &'static str,
    pub label: String,
    pub display: String,
    pub normalized: Option<f32>,
    pub address: Option<ParamAddress>,
    pub controlled: bool,
    pub driver_pills: Vec<String>,
    pub pinned: bool,
    pub selected: bool,
    pub midi_badge: Option<String>,
    pub midi_learning: bool,
}

#[derive(Clone, Debug)]
pub struct InstrumentDeckView {
    pub id: Id,
    pub name: String,
    pub channel_name: String,
    pub controls: Vec<ControlView>,
    pub control_cursor: usize,
    pub visual: InstrumentVisualView,
}

#[derive(Clone, Debug)]
pub enum InstrumentVisualView {
    Rack(Box<RackDeckView>),
    Missing,
}

/// Unified Eurorack Modular Instrument Deck view model (`Panel` / `Patchbay` / `Zones`).
#[derive(Clone, Debug)]
pub struct RackDeckView {
    pub kit_name: String,
    pub active_tab: RackTab,
    pub tabs: Vec<(&'static str, bool)>,
    pub active_zone_id: u16,
    pub active_zone_name: String,
    pub zone_count: usize,
    pub modules: Vec<RackModulePillView>,
    pub visual: ModuleVisualView,
    pub patchbay: PatchbayDeckView,
    pub zones: Vec<RackZoneView>,
    pub selected_zone_summary: String,
    pub live_waveform: Vec<f32>,
}

/// One horizontal module pill on the Instrument `Panel` tab strip (including optional `Quick` pins).
#[derive(Clone, Debug)]
pub struct RackModulePillView {
    pub module_id: Option<u16>,
    pub kind: Option<ModuleKindTag>,
    pub label: String,
    pub tag: &'static str,
    pub column: u8,
    pub active: bool,
}

/// Pre-sampled DSP visualization for the active `Panel` module (or `Quick` pinned overview).
#[derive(Clone, Debug)]
pub enum ModuleVisualView {
    PinnedOverview {
        pin_count: usize,
        osc_label: Option<String>,
        osc_curve: Vec<f32>,
        filter_label: Option<String>,
        filter_curve: Vec<f32>,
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
        highpass_hz: f32,
        lowpass_hz: f32,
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
        /// Log-frequency filter response in dB clamped to `[-48.0, 18.0]` via `filter_mix_magnitude_db`.
        curve: Vec<f32>,
        cutoff_norm: f32,
        mod_cutoff_norm: Option<f32>,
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
        mix: f32,
        /// Quantizer transfer staircase for `x in [-1.0, 1.0]` via `lofi_transfer_sample`.
        transfer_curve: Vec<f32>,
        live_waveform: Vec<f32>,
    },
    Resonator {
        module_id: u16,
        name: String,
        mode_label: &'static str,
        base_hz: f32,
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
    /// True when an audio module exceeds 0 dBFS (`> 1.0`) internal float headroom.
    pub hot: bool,
    pub selected: bool,
    pub in_path: bool,
    pub incoming_ports: Vec<InPort>,
    pub has_output: bool,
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

#[derive(Clone, Debug)]
pub struct RackZoneView {
    pub id: u16,
    pub name: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub root_midi: u8,
    pub low_vel: f32,
    pub high_vel: f32,
    pub note_range: String,
    pub vel_range: String,
    pub voice_summary: String,
    pub sample_label: Option<String>,
    pub module_count: usize,
    pub cable_count: usize,
    pub has_sampler: bool,
    pub source_tag: &'static str,
    pub choke_group: Option<u8>,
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

/// Live evaluated mini piano-roll preview shown beside Placement and Lane controls.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectPreviewView {
    pub header: String,
    pub total_steps: u32,
    pub min_midi: u8,
    pub max_midi: u8,
    pub notes: Vec<ObjectPreviewNote>,
    pub playhead_step: Option<f32>,
    pub is_silence: bool,
    pub empty_hint: String,
}

#[derive(Clone, Debug)]
pub struct ObjectDeckView {
    pub kind: DeckKind,
    pub title: String,
    pub controls: Vec<ControlView>,
    pub control_cursor: usize,
    pub preview: Option<ObjectPreviewView>,
    /// Active `TransformOp::Control` chain warnings relevant to this lane/placement.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct OutputDeckView {
    pub title: &'static str,
    pub waveform: Vec<f32>,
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
                    let addr = ParamAddress::Macro { index };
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
                            let addr = ParamAddress::Node {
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
            ControlView {
                module: c.group,
                label: c.label.clone(),
                display,
                normalized,
                address,
                controlled: c.controlled || live_active,
                driver_pills,
                pinned: false,
                selected: i == selected,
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
                format!("{} · {:.2}Hz", l.shape.label(), l.rate_hz)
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

/// Evaluate placement-local exception events on one step using `cadence_core`'s exact
/// `EvalContext`, `det_hash`, retrigger spacing, `MIN_GATE_STEPS..=MAX_GATE_STEPS` clamp,
/// harmony shift, and Voice transpose/dynamics rules.
#[allow(clippy::too_many_arguments)]
fn eval_exception_notes(
    project: &Project,
    lane: &Lane,
    placement: &Placement,
    owner: Option<InstanceAt>,
    inherits: cadence_core::material::Inheritance,
    song_step: u32,
    exc_events: &[NoteEvent],
    live_values: &[(ParamAddress, f32)],
    out: &mut Vec<cadence_core::material::SoundingNote>,
) -> f64 {
    out.clear();
    let conductor_owner = project.conductor_owner(u64::from(song_step), placement.context, owner);
    let ctx = project.context_for(u64::from(song_step), conductor_owner, inherits, live_values);
    let feel = f64::from(project.feel_for(
        u64::from(song_step),
        conductor_owner,
        lane,
        &placement.voice,
        inherits,
        live_values,
    ));
    if exc_events.is_empty() {
        return feel;
    }

    let lane_transpose = project
        .resolve_param_native_at(
            ParamAddress::Lane {
                lane: lane.id,
                slot: VoiceSlotParam::Transpose,
            },
            Some(u64::from(song_step)),
            live_values,
        )
        .map_or(0, |v| v.round() as i16);
    let total_transpose = lane_transpose.saturating_add(placement.voice.transpose.unwrap_or(0));
    let lane_dynamics = project
        .resolve_param_native_at(
            ParamAddress::Lane {
                lane: lane.id,
                slot: VoiceSlotParam::Dynamics,
            },
            Some(u64::from(song_step)),
            live_values,
        )
        .unwrap_or(1.0);
    let total_dynamics = lane_dynamics * placement.voice.dynamics.unwrap_or(1.0);

    let mut sorted: Vec<&NoteEvent> = exc_events.iter().collect();
    if sorted.len() > 1 {
        sorted.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    }
    let time = placement.pattern_time(i64::from(song_step));
    let resolve_midi = |pitch: cadence_core::music::Pitch| {
        let shifted = pitch.shifted_degrees(ctx.harmony);
        let transposed = if total_transpose != 0 {
            shifted.transposed(i32::from(total_transpose), ctx.root_midi, ctx.scale)
        } else {
            shifted
        };
        ctx.midi_of(transposed)
    };

    for (idx, ev) in sorted.iter().enumerate() {
        if ev.probability < 1.0
            && (ev.probability <= 0.0
                || cadence_core::evaluate::det_hash(0, placement.node, time, idx as u32)
                    >= ev.probability)
        {
            continue;
        }
        let n = ev.retrigger.clamp(1, MAX_RETRIGGER);
        let next_offset = sorted[idx + 1..]
            .iter()
            .find(|other| other.offset > ev.offset + 1e-6)
            .map_or(1.0_f32, |other| other.offset);
        let span = (next_offset - ev.offset).max(1e-4);
        let step_span = span / f32::from(n);
        let gate_div = f32::from(n);
        for k in 0..n {
            let offset = (ev.offset + f32::from(k) * step_span).clamp(0.0, 0.9999);
            let gate = if n > 1 {
                (ev.gate / gate_div).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS)
            } else {
                ev.gate
            };
            out.push(cadence_core::material::SoundingNote {
                offset,
                midi: resolve_midi(ev.pitch),
                velocity: (ev.velocity * total_dynamics).clamp(0.0, 1.0),
                gate,
            });
            for tone in &ev.chord {
                let tone_gate = if n > 1 {
                    (tone.gate / gate_div).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS)
                } else {
                    tone.gate
                };
                out.push(cadence_core::material::SoundingNote {
                    offset,
                    midi: resolve_midi(tone.pitch),
                    velocity: (tone.velocity * total_dynamics).clamp(0.0, 1.0),
                    gate: tone_gate,
                });
            }
        }
    }
    feel
}

/// Evaluate a placement preview window using `cadence_core::material::Project::node_notes_at`
/// as the authoritative compiler SPOT for chain evaluation, retrigger, harmony, voice, and feel.
fn evaluate_placement_window(
    project: &Project,
    lane: &Lane,
    placement: &Placement,
    window: PlacementPreviewWindow,
    live_values: &[(ParamAddress, f32)],
    out: &mut Vec<ObjectPreviewNote>,
) {
    let inherits = project.inheritance(placement.node);
    let mut exc_buf = Vec::with_capacity(8);

    for rel in 0..window.steps {
        let song_step = window.start + rel;
        let local_step = (i64::from(song_step) - i64::from(placement.start_step)) as u32;
        let cur_exc = placement.exceptions.iter().find(|o| o.step == local_step);
        let prev_exc = if song_step.is_multiple_of(2) && song_step > window.audible_from {
            placement
                .exceptions
                .iter()
                .find(|o| o.step == local_step - 1)
        } else {
            None
        };

        if cur_exc.is_none() && prev_exc.is_none() {
            let time = placement.pattern_time(i64::from(song_step));
            let time_before = (song_step > window.audible_from)
                .then(|| placement.pattern_time(i64::from(song_step - 1)));
            if let Ok(sounding) = project.node_notes_at(
                lane,
                placement.node,
                &placement.voice,
                placement.context,
                window.owner,
                u64::from(song_step),
                time,
                time_before,
                live_values,
            ) {
                for note in sounding {
                    out.push(ObjectPreviewNote {
                        step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                        gate: note.gate,
                        midi: note.midi,
                        velocity: note.velocity,
                        local_exception: false,
                    });
                }
            }
            continue;
        }

        if song_step % 2 == 1 {
            if let Some(exc) = cur_exc {
                let feel = eval_exception_notes(
                    project,
                    lane,
                    placement,
                    window.owner,
                    inherits,
                    song_step,
                    &exc.events,
                    live_values,
                    &mut exc_buf,
                );
                for note in &exc_buf {
                    let late = f64::from(note.offset) + feel;
                    if late < 1.0 {
                        out.push(ObjectPreviewNote {
                            step: rel as f32 + (late as f32).clamp(0.0, 0.9999),
                            gate: note.gate,
                            midi: note.midi,
                            velocity: note.velocity,
                            local_exception: true,
                        });
                    }
                }
            }
        } else {
            if let Some(pe) = prev_exc {
                let prev_feel = eval_exception_notes(
                    project,
                    lane,
                    placement,
                    window.owner,
                    inherits,
                    song_step - 1,
                    &pe.events,
                    live_values,
                    &mut exc_buf,
                );
                if prev_feel > 0.0 {
                    for note in &exc_buf {
                        let late = f64::from(note.offset) + prev_feel;
                        if late >= 1.0 {
                            out.push(ObjectPreviewNote {
                                step: rel as f32 + ((late - 1.0) as f32).clamp(0.0, 0.9999),
                                gate: note.gate,
                                midi: note.midi,
                                velocity: note.velocity,
                                local_exception: true,
                            });
                        }
                    }
                }
            } else if song_step > window.audible_from && cur_exc.is_some() {
                // Previous odd step was non-exception: compute its carried-over notes via core `node_notes_at`
                // by subtracting the unswung step's own notes (only needed when swing feel > 0).
                let prev_step = u64::from(song_step - 1);
                let prev_owner =
                    project.conductor_owner(prev_step, placement.context, window.owner);
                let prev_feel = f64::from(project.feel_for(
                    prev_step,
                    prev_owner,
                    lane,
                    &placement.voice,
                    inherits,
                    live_values,
                ));
                if prev_feel > 0.0 {
                    let cur_time = placement.pattern_time(i64::from(song_step));
                    let prev_time = placement.pattern_time(i64::from(song_step - 1));
                    let carry_and_now = project
                        .node_notes_at(
                            lane,
                            placement.node,
                            &placement.voice,
                            placement.context,
                            window.owner,
                            u64::from(song_step),
                            cur_time,
                            Some(prev_time),
                            live_values,
                        )
                        .unwrap_or_default();
                    let now_only_len = project
                        .node_notes_at(
                            lane,
                            placement.node,
                            &placement.voice,
                            placement.context,
                            window.owner,
                            u64::from(song_step),
                            cur_time,
                            None,
                            live_values,
                        )
                        .map_or(0, |v| v.len());
                    let carry_len = carry_and_now.len().saturating_sub(now_only_len);
                    for note in &carry_and_now[..carry_len] {
                        out.push(ObjectPreviewNote {
                            step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                            gate: note.gate,
                            midi: note.midi,
                            velocity: note.velocity,
                            local_exception: false,
                        });
                    }
                }
            }

            if let Some(exc) = cur_exc {
                let _ = eval_exception_notes(
                    project,
                    lane,
                    placement,
                    window.owner,
                    inherits,
                    song_step,
                    &exc.events,
                    live_values,
                    &mut exc_buf,
                );
                for note in &exc_buf {
                    out.push(ObjectPreviewNote {
                        step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                        gate: note.gate,
                        midi: note.midi,
                        velocity: note.velocity,
                        local_exception: true,
                    });
                }
            } else {
                let time = placement.pattern_time(i64::from(song_step));
                if let Ok(sounding) = project.node_notes_at(
                    lane,
                    placement.node,
                    &placement.voice,
                    placement.context,
                    window.owner,
                    u64::from(song_step),
                    time,
                    None,
                    live_values,
                ) {
                    for note in sounding {
                        out.push(ObjectPreviewNote {
                            step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                            gate: note.gate,
                            midi: note.midi,
                            velocity: note.velocity,
                            local_exception: false,
                        });
                    }
                }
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
        inst_id: Id,
        target: InstrumentParam,
        query_time: f64,
        live_cache: &mut LiveParamCache,
    ) -> Option<f32> {
        let addr = ParamAddress::from_instrument(inst_id, target);
        self.evaluate_live_param_cached(addr, query_time, live_cache)
    }

    /// Borrow `module` directly when unmodulated, or clone only that single `RackModule`
    /// and apply live normalized values via `ModuleKind::write_normalized` (zero `RackPatch` clone).
    pub(super) fn live_effective_module<'a>(
        &self,
        inst_id: Id,
        zone_id: u16,
        module: &'a RackModule,
        query_time: f64,
        live_cache: &mut LiveParamCache,
    ) -> (Cow<'a, RackModule>, bool) {
        let frames = self.module_sample_frames(inst_id, zone_id, module.id);
        let mut eff_mod: Option<RackModule> = None;
        let mut any_mod = false;
        for &param in module.kind.tag().params() {
            let target = InstrumentParam::Module {
                zone: zone_id,
                module: module.id,
                param,
            };
            if let Some(norm) =
                self.resolve_live_rack_param(inst_id, target, query_time, live_cache)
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

    pub(in crate::view) fn build_instrument_view(
        &self,
        id: Id,
        cursor: usize,
        snapshot: &AudioSnapshot,
    ) -> InstrumentDeckView {
        let query_time = self.live_query_time(snapshot);
        let mut live_cache = LiveParamCache::default();
        let raw_controls = self.control_descriptors_for(Detail::Instrument(id));
        let (mut controls, control_cursor) = map_controls_with_cache(
            self,
            &raw_controls,
            cursor,
            Some(query_time),
            &mut live_cache,
        );
        let live_waveform = sanitize_wave(snapshot.track_waveform(id));

        let Some(inst) = self.instrument(id) else {
            return InstrumentDeckView {
                id,
                name: format!("Instrument {id}"),
                channel_name: String::new(),
                controls,
                control_cursor,
                visual: InstrumentVisualView::Missing,
            };
        };

        let channel_name = self
            .channel_name(ChannelRef::Channel(inst.channel))
            .to_string();
        let rack = &inst.rack;
        let active_tab = self.rack_ui.tab;
        let selected_zone = rack.clamp_zone_index(self.rack_ui.zone_cursor);
        let tabs: Vec<(&'static str, bool)> = RackTab::ALL
            .iter()
            .map(|&t| (t.label(), t == active_tab))
            .collect();
        let zone_views = if active_tab == RackTab::Zones {
            zones::build_rack_zone_views(rack, selected_zone)
        } else {
            Vec::new()
        };

        let (active_zone_id, active_zone_name, modules, visual, patchbay, selected_zone_summary) =
            if let Some(zone) = rack.zones.get(selected_zone) {
                let (modules, visual) = if active_tab == RackTab::Panel {
                    let (modules, active_module_id) =
                        zones::build_rack_module_pills(rack, zone, self.rack_ui.panel_slot);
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
                    (modules, visual)
                } else {
                    (Vec::new(), visuals::empty_pinned_overview(Vec::new()))
                };
                let patchbay = if active_tab == RackTab::Patchbay {
                    self.build_patchbay_view(
                        id,
                        zone,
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
                    patchbay::empty_patchbay_view(if active_tab == RackTab::Patchbay {
                        live_waveform.clone()
                    } else {
                        Vec::new()
                    }),
                    "No zones · press a to add a zone".into(),
                )
            };

        let kit_name = if rack.kit_name.is_empty() {
            inst.name.clone()
        } else {
            rack.kit_name.clone()
        };
        for (cv, raw) in controls.iter_mut().zip(&raw_controls) {
            if raw.group != "QUICK" {
                if let crate::ControlTarget::Param(addr) = raw.target {
                    cv.pinned = addr.as_instrument().is_some_and(|(inst_id, target)| {
                        inst_id == id && rack.panel_pins.iter().any(|p| p.target == target)
                    });
                }
            }
        }

        InstrumentDeckView {
            id,
            name: inst.name.clone(),
            channel_name,
            controls,
            control_cursor,
            visual: InstrumentVisualView::Rack(Box::new(RackDeckView {
                kit_name,
                active_tab,
                tabs,
                active_zone_id,
                active_zone_name,
                zone_count: rack.zones.len(),
                modules,
                visual,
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
            Detail::Channel(_) | Detail::Lane(_) | Detail::Placement(_)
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

        let (title, preview, warnings) = match detail {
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
                    (title, preview, warnings)
                }
                None => (format!("PLACEMENT {id}"), None, Vec::new()),
            },
            Detail::Lane(id) => match self.lane(id) {
                Some(lane) => {
                    let inst_name = self
                        .instrument(lane.instrument)
                        .map_or("?", |i| i.name.as_str());
                    (
                        format!("LANE {} · {inst_name}", lane.name),
                        Some(self.build_lane_preview(lane, snapshot)),
                        lane_warnings(id),
                    )
                }
                None => (format!("LANE {id}"), None, Vec::new()),
            },
            Detail::Channel(ch) => (
                format!("CHANNEL {}", self.channel_name(ch)),
                None,
                Vec::new(),
            ),
            _ => (kind.label().into(), None, Vec::new()),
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
                    }
                }
            }
        }

        ObjectDeckView {
            kind,
            title,
            controls,
            control_cursor,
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
        let BlockKind::Play { placement, .. } = &block.kind else {
            let length_steps = block.length_steps();
            return ObjectPreviewView {
                header: format!("SILENCE · {length_steps} steps · blocks lower sheets"),
                total_steps: length_steps.max(1),
                min_midi: 48,
                max_midi: 72,
                notes: Vec::new(),
                playhead_step: None,
                is_silence: true,
                empty_hint: format!("Blocks lower sheets on {lane_name}"),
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
            let fallback_root = project.key_at(u64::from(self.arrange_ui.step)).0;
            let (min_midi, max_midi) = preview_pitch_range(&[], fallback_root);
            return ObjectPreviewView {
                header: format!("LIVE PREVIEW · {total_steps} steps · 0 notes"),
                total_steps,
                min_midi,
                max_midi,
                notes: Vec::new(),
                playhead_step: None,
                is_silence: false,
                empty_hint: "Outside song horizon".into(),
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
                    self.live.live_values(),
                    &mut notes,
                );
            }
        }

        let playhead_step = if snapshot.playing
            && self.flags().lane_enabled(block.lane)
            && self.live.lane_state(block.lane).is_none()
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
        let fallback_root = project.key_for(u64::from(window_start), conductor_owner).0;
        let (min_midi, max_midi) = preview_pitch_range(&notes, fallback_root);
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

        ObjectPreviewView {
            header,
            total_steps: window_steps,
            min_midi,
            max_midi,
            notes,
            playhead_step,
            is_silence: false,
            empty_hint,
        }
    }

    fn build_lane_preview(&self, lane: &Lane, snapshot: &AudioSnapshot) -> ObjectPreviewView {
        let project = self.project();
        let Some((_, node_id)) = self.lane_representative_chain(lane.id) else {
            let fallback_root = project.key_at(u64::from(self.arrange_ui.step)).0;
            let (min_midi, max_midi) = preview_pitch_range(&[], fallback_root);
            return ObjectPreviewView {
                header: "LIVE PREVIEW · no material yet".into(),
                total_steps: OBJECT_PREVIEW_MIN_STEPS,
                min_midi,
                max_midi,
                notes: Vec::new(),
                playhead_step: None,
                is_silence: false,
                empty_hint: "Add a placement or launch slot to preview".into(),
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
        let live_values = self.live.live_values();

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
                                && self.live.audition.is_some_and(|a| a.node == node_id));
                        matches_lane.then(|| {
                            (m.source_time + sub_frac).rem_euclid(f64::from(total_steps)) as f32
                        })
                    })
                })
        } else {
            None
        };

        let fallback_root = project.key_at(song_origin).0;
        let (min_midi, max_midi) = preview_pitch_range(&notes, fallback_root);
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

        ObjectPreviewView {
            header,
            total_steps,
            min_midi,
            max_midi,
            notes,
            playhead_step,
            is_silence: false,
            empty_hint,
        }
    }

    pub(in crate::view) fn build_output_view(&self, snapshot: &AudioSnapshot) -> OutputDeckView {
        let master = snapshot.channel_meter(ChannelRef::Master);
        let (master_gr_db, master_gr_hold_db, master_gr_tag) = if self.is_solo_auditioning() {
            (0.0, 0.0, None)
        } else {
            super::mixer::strip_dynamics_gr(&self.project().mixer.master.inserts, snapshot)
        };
        OutputDeckView {
            title: if self.is_solo_auditioning() {
                "AUDITION OUTPUT · 32-bit float"
            } else {
                "MASTER OUTPUT · 32-bit float"
            },
            waveform: sanitize_wave(&snapshot.waveform),
            input_left: master.map(|m| m.input_peak[0]),
            input_right: master.map(|m| m.input_peak[1]),
            input_hold_left: master.map(|m| m.input_peak_hold[0]),
            input_hold_right: master.map(|m| m.input_peak_hold[1]),
            peak_left: snapshot.peak_left,
            peak_right: snapshot.peak_right,
            rms_left: master.map_or(0.0, |m| sanitize_sample(m.output_rms[0]).max(0.0)),
            rms_right: master.map_or(0.0, |m| sanitize_sample(m.output_rms[1]).max(0.0)),
            stereo_correlation: master.map_or(1.0, |m| {
                if m.stereo_correlation.is_finite() {
                    m.stereo_correlation.clamp(-1.0, 1.0)
                } else {
                    1.0
                }
            }),
            hold_left: master.map(|m| m.output_peak_hold[0]),
            hold_right: master.map(|m| m.output_peak_hold[1]),
            hot: master.is_some_and(|m| m.hot),
            clipped: master.is_some_and(|m| m.clipped),
            master_gr_db,
            master_gr_hold_db,
            master_gr_tag,
            observed: output_observed(snapshot),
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
    fn instrument_pins_quick_tab_projects_live_dry_waveform_to_pinned_overview() {
        let mut project = Project::demo();
        let inst = &mut project.instruments[0];
        let inst_id = inst.id;
        let zone_id = inst.rack.zones[0].id;
        let filter_mod_id = inst.rack.zones[0]
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
            .expect("demo filter module")
            .id;
        inst.rack.panel_pins = vec![PanelPin {
            target: InstrumentParam::Module {
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Cutoff,
            },
            label: "Cutoff".into(),
        }];

        let mut app = App::new_in_memory(project, "rack-pins-scope.json".into()).unwrap();
        app.open_instrument(inst_id).unwrap();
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
        snap.track_ids[0] = inst_id;

        let frame = app.frame_view(&snap, "live");
        let inst_view = frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Instrument(v) if v.id == inst_id => Some(v),
                _ => None,
            })
            .expect("instrument deck open");
        let InstrumentVisualView::Rack(rack) = &inst_view.visual else {
            panic!("expected Rack visual");
        };
        assert_eq!(rack.modules[0].tag, "PINS");
        assert_eq!(rack.modules[0].label, "Quick");
        assert!(rack.modules[0].active);

        let ModuleVisualView::PinnedOverview {
            pin_count,
            live_waveform,
            ..
        } = &rack.visual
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
        assert_eq!(rack.live_waveform, *live_waveform);

        // Switching to Patchbay projects the same sanitized waveform onto `patchbay.live_waveform`.
        app.set_rack_tab(RackTab::Patchbay);
        let pb_frame = app.frame_view(&snap, "live");
        let pb_inst = pb_frame
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Instrument(v) if v.id == inst_id => Some(v),
                _ => None,
            })
            .expect("instrument deck open on Patchbay");
        let InstrumentVisualView::Rack(pb_rack) = &pb_inst.visual else {
            panic!("expected Rack visual on Patchbay");
        };
        assert_eq!(pb_rack.patchbay.live_waveform, *live_waveform);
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
            .any(|c| c.module == "LANE" && c.label == "Instrument"));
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
    fn placement_detail_handles_play_exceptions_context_chain_warnings_silence_and_channel() {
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

        // 3. Channel detail omits the piano-roll preview.
        let ch_view = app.build_object_view(
            DeckKind::Channel,
            Detail::Channel(ChannelRef::Master),
            0,
            &stopped,
        );
        assert!(ch_view.preview.is_none());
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
