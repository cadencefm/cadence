//! Full-Stage Option A Graphic Lenses covering all 25 [`cadence_core::graph::NodeBody`] kinds
//! with strict input isolation so background Map pan/zoom/roam keys never bleed through.

pub mod input;

pub use input::{handle_lens_key, is_lens_global_passthrough, LensKeyOutcome};

use cadence_core::graph::{
    BusRole, BusSpec, InPort, NodeBody, NodeId, OutPort, ParamId, Project, WireId, TICKS_PER_BEAT,
    TICKS_PER_STEP,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, VecDeque};

/// Canonical `BusSpec` Gain parameter slot (`ParamId(0)`, console dB taper).
pub const BUS_PARAM_GAIN: ParamId = ParamId(0);
/// Canonical `BusSpec` Pan parameter slot (`ParamId(1)`, bipolar stereo balance).
pub const BUS_PARAM_PAN: ParamId = ParamId(1);
/// Canonical `BusSpec` Width parameter slot (`ParamId(2)`, `0.0..=2.0x` stereo width).
pub const BUS_PARAM_WIDTH: ParamId = ParamId(2);
/// Canonical `SmartWire` signal amount / trim parameter slot (`ParamId(0)`).
pub const WIRE_PARAM_AMOUNT: ParamId = ParamId(0);
/// Maximum upstream hops traversed when discovering console buses feeding `Master Out`.
const MAX_BUS_TRAVERSAL_HOPS: usize = 32;

/// Default rational 960 PPQ grid division inside `PhraseBloom` (16th note = 240 ticks).
pub const DEFAULT_PHRASE_GRID_TICKS: u32 = TICKS_PER_STEP;
/// Rational tick stride for 8th-note (`/2`) subdivision inside `PhraseBloom` (`480 ticks`).
pub const PHRASE_GRID_DUPLET_TICKS: u32 = TICKS_PER_BEAT / 2;
/// Rational tick stride for triplet (`/3`) subdivision inside `PhraseBloom` (`320 ticks`).
pub const PHRASE_GRID_TRIPLET_TICKS: u32 = TICKS_PER_BEAT / 3;
/// Rational tick stride for 16th-note (`/4`) subdivision inside `PhraseBloom` (`240 ticks`).
pub const PHRASE_GRID_SIXTEENTH_TICKS: u32 = TICKS_PER_BEAT / 4;
/// Rational tick stride for quintuplet (`/5`) subdivision inside `PhraseBloom` (`192 ticks`).
pub const PHRASE_GRID_QUINTUPLET_TICKS: u32 = TICKS_PER_BEAT / 5;
/// Default MIDI pitch cursor (`C4 = 60`) inside `PhraseBloom`.
pub const DEFAULT_PHRASE_CURSOR_MIDI: u8 = 60;
/// Velocity step increment/decrement when sculpting inside the `PhraseBloom` velocity lane.
pub const PHRASE_VELOCITY_STEP: f32 = 0.08;
/// Coarse velocity step increment/decrement (`Shift+k/j`) inside `PhraseBloom`.
pub const PHRASE_VELOCITY_COARSE_STEP: f32 = 0.20;
/// Maximum waveform horizontal zoom power (`2^6 = 64×`) inside `WaveformSlice`.
pub const WAVEFORM_MAX_ZOOM_POWER: u8 = 6;
/// Horizontal pan step (`12%` of span) inside `WaveformSlice`.
pub const WAVEFORM_PAN_STEP: f32 = 0.12;
/// Default transient detection sensitivity for `WaveformSlice` quick slice (`s`).
pub const WAVEFORM_TRANSIENT_SENSITIVITY: f32 = 0.55;
/// Default transient minimum gap in ms for `WaveformSlice` quick slice (`s`).
pub const WAVEFORM_TRANSIENT_MIN_GAP_MS: f32 = 50.0;
/// Default maximum transient slices for `WaveformSlice` quick slice (`s`).
pub const WAVEFORM_TRANSIENT_MAX_SLICES: usize = 16;
/// Default grid slice divisions for `WaveformSlice` grid slice (`S`).
pub const WAVEFORM_GRID_SLICE_DIVISIONS: usize = 8;

/// Exhaustive Option A Graphic Lens taxonomy covering every [`NodeBody`] variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LensKind {
    /// `Section` — Circular orchestration wheel, deltas, capo, and nonlinear roadmap markers.
    ConductorOrbit,
    /// `Notes` — Rational 960 PPQ polyphonic chord, tuplet, tie, velocity, and P/L/R phrase canvas.
    PhraseBloom,
    /// `Sampler` — Stereo peak waveform, zoom/pan, slices, `Z`/`Shift+Z` Zero-Snap, and buffer ops.
    WaveformSlice,
    /// `Euclidean` — Circular Bjorklund step polygon with pulse/step/rotation sculpting.
    PolyrhythmMatrix,
    /// `Filter`, `Eq` — 2D analytical Bode magnitude plot and modulation sweep corridor.
    BodeEq,
    /// `Env`, `Curve`, `Lfo` — Breakpoint/ADSR/LFO modulation contour stage.
    AdsrCurve,
    /// `Vco`, `Noise`, `AudioIn` — Trigger-locked isolated dry Oscilloscope & input stage.
    Oscilloscope,
    /// `Drive`, `LoFi`, `Compressor`, `Limiter`, `Vca` — 1:1 transfer curve & dynamics GR meter.
    TransferGr,
    /// `Delay`, `Reverb`, `Chorus`, `Resonator` — Space/tap/quadrature/32-mode modal field.
    SpaceTapModal,
    /// `Transform` — Live incoming -> transformed rational event stream diff lens.
    TransformDiff,
    /// `Bus` (`Master`/`Group`/`Return`), `Macro`, `Split` — Soundstage console, macro fan-out, and pad zone matrix.
    SoundstageMacro,
}

impl LensKind {
    #[inline]
    pub const fn title(self) -> &'static str {
        match self {
            Self::ConductorOrbit => "Conductor Orbit",
            Self::PhraseBloom => "Phrase Bloom",
            Self::WaveformSlice => "Waveform & Slice",
            Self::PolyrhythmMatrix => "Polyrhythm Matrix",
            Self::BodeEq => "2D Bode & EQ",
            Self::AdsrCurve => "ADSR & Contour",
            Self::Oscilloscope => "Oscilloscope",
            Self::TransferGr => "Transfer & Dynamics",
            Self::SpaceTapModal => "Space / Tap / Modal",
            Self::TransformDiff => "Transform Diff",
            Self::SoundstageMacro => "Soundstage & Macros",
        }
    }

    /// True when opening this lens triggers BL Corner Moon Downstream Voice Auto-Follow.
    #[inline]
    pub const fn enables_downstream_auto_follow(self) -> bool {
        matches!(self, Self::PhraseBloom | Self::WaveformSlice)
    }
}

/// Authoritative SPOT mapping every one of the 25 [`NodeBody`] variants to its Option A [`LensKind`].
#[inline]
pub const fn lens_kind_for_body(body: &NodeBody) -> LensKind {
    match body {
        NodeBody::Section(_) => LensKind::ConductorOrbit,
        NodeBody::Notes(_) => LensKind::PhraseBloom,
        NodeBody::Sampler(_) => LensKind::WaveformSlice,
        NodeBody::Euclidean(_) => LensKind::PolyrhythmMatrix,
        NodeBody::Filter(_) | NodeBody::Eq(_) => LensKind::BodeEq,
        NodeBody::Env(_) | NodeBody::Curve(_) | NodeBody::Lfo(_) => LensKind::AdsrCurve,
        NodeBody::Vco(_) | NodeBody::Noise(_) | NodeBody::AudioIn(_) => LensKind::Oscilloscope,
        NodeBody::Drive(_)
        | NodeBody::LoFi(_)
        | NodeBody::Compressor(_)
        | NodeBody::Limiter(_)
        | NodeBody::Vca(_) => LensKind::TransferGr,
        NodeBody::Delay(_) | NodeBody::Reverb(_) | NodeBody::Chorus(_) | NodeBody::Resonator(_) => {
            LensKind::SpaceTapModal
        }
        NodeBody::Transform(_) => LensKind::TransformDiff,
        NodeBody::Bus(_) | NodeBody::Macro(_) | NodeBody::Split(_) => LensKind::SoundstageMacro,
    }
}

/// Interactive per-lens cursor, selection, subdivision, and toggle state owned by [`crate::App`].
#[derive(Clone, Debug)]
pub struct LensController {
    /// Rational 960 PPQ horizontal cursor position inside `PhraseBloom`.
    pub phrase_cursor_tick: u32,
    /// Rational 960 PPQ subdivision stride (`480`, `320`, `240`, `192`).
    pub phrase_grid_ticks: u32,
    /// Active MIDI pitch row cursor inside `PhraseBloom`.
    pub phrase_cursor_midi: u8,
    /// Optional active tuplet ratio `(actual, normal)` applied to newly inserted notes.
    pub phrase_tuplet_ratio: Option<(u8, u8)>,
    /// True when `k`/`j` in `PhraseBloom` sculpts the velocity lane instead of moving pitch.
    pub phrase_velocity_lane: bool,
    /// Sampler Zero-Snap toggle (`Z` / `Shift+Z` inside `WaveformSlice`, never lowercase `z`).
    pub zero_snap: bool,
    /// Selected slice index inside `WaveformSlice`.
    pub selected_slice: usize,
    /// Horizontal waveform zoom power (`0..=WAVEFORM_MAX_ZOOM_POWER`).
    pub waveform_zoom_power: u8,
    /// Normalized waveform pan offset (`0.0..=1.0`).
    pub waveform_pan: f32,
    /// Selected orchestration part index inside `ConductorOrbit`.
    pub orbit_selected_part: usize,
    /// Selected breakpoint index inside `AdsrCurve` (`Curve`).
    pub selected_breakpoint: usize,
    /// Selected parameter index across DSP/Synth/Transform lenses.
    pub selected_param: usize,
    /// Selected zone index inside `SoundstageMacro` (`Split`).
    pub selected_zone: usize,
    /// Selected send route index inside `SoundstageMacro` (`Bus`).
    pub selected_send: usize,
}

impl Default for LensController {
    fn default() -> Self {
        Self::new()
    }
}

impl LensController {
    pub const fn new() -> Self {
        Self {
            phrase_cursor_tick: 0,
            phrase_grid_ticks: DEFAULT_PHRASE_GRID_TICKS,
            phrase_cursor_midi: DEFAULT_PHRASE_CURSOR_MIDI,
            phrase_tuplet_ratio: None,
            phrase_velocity_lane: false,
            zero_snap: true,
            selected_slice: 0,
            waveform_zoom_power: 0,
            waveform_pan: 0.0,
            orbit_selected_part: 0,
            selected_breakpoint: 0,
            selected_param: 0,
            selected_zone: 0,
            selected_send: 0,
        }
    }

    /// Reset transient per-lens selection cursors cleanly when entering a node's Option A Lens.
    pub fn on_enter_node(&mut self, _project: &Project, _node_id: NodeId) {
        self.selected_param = 0;
        self.selected_breakpoint = 0;
        self.selected_zone = 0;
        self.selected_send = 0;
        self.selected_slice = 0;
        self.orbit_selected_part = 0;
        self.phrase_velocity_lane = false;
    }

    #[inline]
    pub fn toggle_zero_snap(&mut self) -> bool {
        self.zero_snap = !self.zero_snap;
        self.zero_snap
    }

    #[inline]
    pub fn pan_waveform(&mut self, delta: f32) {
        if delta.is_finite() {
            self.waveform_pan = (self.waveform_pan + delta).clamp(0.0, 1.0);
        }
    }

    #[inline]
    pub fn set_phrase_subdivision(&mut self, divisor: u8) {
        match divisor {
            2 => {
                self.phrase_grid_ticks = PHRASE_GRID_DUPLET_TICKS;
                self.phrase_tuplet_ratio = Some((2, 3));
            }
            3 => {
                self.phrase_grid_ticks = PHRASE_GRID_TRIPLET_TICKS;
                self.phrase_tuplet_ratio = Some((3, 2));
            }
            4 => {
                self.phrase_grid_ticks = PHRASE_GRID_SIXTEENTH_TICKS;
                self.phrase_tuplet_ratio = None;
            }
            5 => {
                self.phrase_grid_ticks = PHRASE_GRID_QUINTUPLET_TICKS;
                self.phrase_tuplet_ratio = Some((5, 4));
            }
            _ => {}
        }
    }

    #[inline]
    pub fn phrase_step_index(&self) -> u16 {
        (self.phrase_cursor_tick / TICKS_PER_STEP) as u16
    }

    /// Human-readable subdivision badge (e.g. `"/4 (16th)"`, `"/3 (Triplet)"`, `"/5 (Quintuplet)"`).
    #[inline]
    pub const fn phrase_grid_label(&self) -> &'static str {
        match self.phrase_grid_ticks {
            PHRASE_GRID_DUPLET_TICKS => "/2 Duplet",
            PHRASE_GRID_TRIPLET_TICKS => "/3 Triplet",
            PHRASE_GRID_QUINTUPLET_TICKS => "/5 Quintuplet",
            _ => "/4 16th",
        }
    }
}

/// Selectable mixing lane cycled via `h`/`l` inside a `Group` or `Return` `Bus` `SoundstageMacro` Lens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusMixTarget {
    /// Upstream voice or node pouring audio directly into this Bus (`InPort::AudioIn`).
    Feeder {
        wire_id: WireId,
        source_node: NodeId,
    },
    /// The Bus's own output stage (`Gain`, `Pan`, `Width`, `Mute`, `Solo`).
    BusSelf(NodeId),
    /// Outgoing Aux FX send wire targeting a `Reverb`, `Delay`, `Chorus`, or `Return` Bus.
    AuxSend {
        wire_id: WireId,
        target_node: NodeId,
    },
}

/// Collect all upstream `Group` and `Return` buses feeding `master_id` (directly or through
/// inline insert chains such as `Group -> Compressor -> Master` or `Return -> Reverb -> Master`),
/// followed by `master_id` itself, in deterministic console-strip order.
pub fn collect_master_console_buses(project: &Project, master_id: NodeId) -> Vec<NodeId> {
    let graph = &project.graph;
    if graph.node(master_id).is_none() {
        return Vec::new();
    }

    let mut visited: BTreeSet<NodeId> = BTreeSet::new();
    let mut queue: VecDeque<(NodeId, usize)> = VecDeque::new();
    let mut group_buses: Vec<NodeId> = Vec::new();
    let mut return_buses: Vec<NodeId> = Vec::new();

    visited.insert(master_id);
    queue.push_back((master_id, 0));

    while let Some((cur, depth)) = queue.pop_front() {
        if cur != master_id {
            if let Some(NodeBody::Bus(bus)) = graph.node(cur).map(|n| &n.body) {
                match bus.role {
                    BusRole::Group => group_buses.push(cur),
                    BusRole::Return => return_buses.push(cur),
                    BusRole::Master => {}
                }
            }
        }
        if depth >= MAX_BUS_TRAVERSAL_HOPS {
            continue;
        }
        let mut upstream: Vec<NodeId> = graph
            .wires()
            .values()
            .filter(|w| w.to == (cur, InPort::AudioIn) && w.from.1 == OutPort::Out)
            .map(|w| w.from.0)
            .collect();
        upstream.sort_unstable();
        upstream.dedup();
        for src in upstream {
            if visited.insert(src) {
                queue.push_back((src, depth + 1));
            }
        }
    }

    group_buses.sort_unstable();
    group_buses.dedup();
    return_buses.sort_unstable();
    return_buses.dedup();

    let mut out = Vec::with_capacity(group_buses.len() + return_buses.len() + 1);
    out.extend(group_buses);
    out.extend(return_buses);
    out.push(master_id);
    out
}

/// Collect selectable mixing lanes for a `Group` or `Return` Bus in deterministic left-to-right
/// confluence order: upstream audio feeders, the Bus output itself, then outgoing Aux FX sends.
pub fn collect_bus_mix_targets(project: &Project, bus_id: NodeId) -> Vec<BusMixTarget> {
    let graph = &project.graph;
    if graph.node(bus_id).is_none() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (&wid, w) in graph.wires() {
        if w.to == (bus_id, InPort::AudioIn) && graph.node(w.from.0).is_some() {
            out.push(BusMixTarget::Feeder {
                wire_id: wid,
                source_node: w.from.0,
            });
        }
    }

    out.push(BusMixTarget::BusSelf(bus_id));

    for (&wid, w) in graph.wires() {
        if w.from.0 != bus_id {
            continue;
        }
        let Some(target) = graph.node(w.to.0) else {
            continue;
        };
        let is_fx_or_return = matches!(
            &target.body,
            NodeBody::Reverb(_)
                | NodeBody::Delay(_)
                | NodeBody::Chorus(_)
                | NodeBody::Bus(BusSpec {
                    role: BusRole::Return,
                    ..
                })
        );
        if is_fx_or_return {
            out.push(BusMixTarget::AuxSend {
                wire_id: wid,
                target_node: w.to.0,
            });
        }
    }

    out
}
