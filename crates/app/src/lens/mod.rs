//! Full-Stage Graphic Lenses covering all 25 [`cadence_core::graph::NodeBody`] kinds
//! with strict input isolation, cached waveform peak windows, and unified Bus / Section Orbit
//! target discovery.

pub mod dsp_eval;
pub mod flash;
pub mod input;
pub mod phrase_ops;

pub use flash::{allocate_flash_tags, build_lens_flash_badges, collect_lens_flash_targets};
pub use input::{handle_lens_key, is_lens_global_passthrough, LensKeyOutcome};
pub use phrase_ops::{
    apply_phrase_plr_extended, apply_phrase_tie_merge, apply_phrase_tuplet_split,
    apply_phrase_voicing_op, build_compose_continuation_view, expand_note_span_midi_pitches,
    find_focused_span_index, PhraseVoicingOp, COMPOSE_PETAL_SPECS,
};

use crate::action::Action;
use crate::starfield::MoonCorner;
use cadence_core::dsp::compute_waveform_peaks_window;
use cadence_core::graph::{
    ActivationSpec, BusRole, BusSpec, InPort, NodeBody, NodeId, OutPort, ParamId, Project,
    ResolvedSection, WireId, WirePayload, TICKS_PER_BEAT, TICKS_PER_STEP,
    WIRE_PARAM_AMOUNT as CORE_WIRE_PARAM_AMOUNT,
};
use cadence_core::sampler::{SampleData, PEAK_BINS};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};

/// Typed interactive handle inside Full-Stage Graphic Lenses shared across controller,
/// Lens-local `f`-Flash targeting, element-anchored Radials, and immediate-mode GUI hit-testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LensHandle {
    Close,
    /// Lens header `[e] Sculpt` capsule button.
    Sculpt,
    /// Interactive 2D curve / Bode / EQ / ADSR / Euclidean / Transform point handle (`index`).
    Point2d(usize),
    /// 1D calibrated fader / Macro dial handle (`index`).
    Fader(usize),
    /// Aux FX Send bar handle (`index`).
    SendBar(usize),
    /// Active `ConductorOrbit` part ring (`index`).
    OrbitPart(usize),
    /// Draggable circular window-start arc handle on `ConductorOrbit` ring (`index`).
    OrbitArcStart(usize),
    /// Draggable circular window-end arc handle on `ConductorOrbit` ring (`index`).
    OrbitArcEnd(usize),
    /// Inspectable `Section` parameter Pin chip in `ConductorOrbit` (`index`).
    OrbitPin(usize),
    /// Standby part activation card in `ConductorOrbit` (`index`).
    OrbitStandby(usize),
    /// `PhraseBloom` note/chord span (`index`).
    NoteEvent(usize),
    /// `PhraseBloom` note right-edge gate resize handle (`index`).
    NoteGate(usize),
    /// `WaveformSlice` transient/grid slice marker (`index`).
    Slice(usize),
    /// `WaveformSlice` Zero-Snap toggle pill.
    ZeroSnap,
    /// `WaveformSlice` loop region bar / overlay.
    LoopRegion,
    /// `WaveformSlice` `"Loop Off / Loop Fwd / Loop PingPong"` mode cycle pill.
    SamplerLoopMode,
    /// `PolyrhythmMatrix` step cell / vertex (`index`).
    EuclidStep(usize),
    /// `SoundstageMacro::Split` pad zone card (`index`).
    PadZone(usize),
    /// `SoundstageMacro::Macro` fan-out target card (`index`).
    MacroTarget(usize),
    /// Harmony / Neo-Riemannian operation pill (`index`).
    HarmonyOp(usize),
    /// `Master Out` console bus medallion / strip (`strip_index`).
    BusStrip(usize),
    /// Inline FX insert card: `strip: Some(strip_idx)` inside `Master Out` (with `strip_idx == n_buses`
    /// for Master's own inserts), or `strip: None` inside a `Group`/`Return` Bus.
    BusInsert {
        strip: Option<usize>,
        insert: usize,
    },
    /// `Group`/`Return` Bus feeder strip (`index`).
    BusFeeder(usize),
    /// Focused Bus core hub.
    BusCore,
    /// `Group`/`Return` Bus destination jump pill.
    BusDestination,
    /// Discrete Filter / Drive mode selector pill (`index`).
    FilterMode(usize),
    /// Corner Moon anchor badge (`1..4` Flash / moon radial).
    CornerMoon(MoonCorner),
    /// `PhraseBloom` toolbar `[B] Ghosts: ON/OFF` toggle pill.
    PhraseGhosts,
    /// `PhraseBloom` toolbar `[a] Compose` / `[Esc] Exit Compose` toggle pill.
    PhraseCompose,
    /// `AdsrCurve` (`Curve`) top-bar breakpoint selector pill (`index`).
    CurvePointPill(usize),
    /// `PhraseBloom` `/` Tuplet Subdivision Prompt option capsule (`Some(2..=5)` or `None` for `Esc`).
    TupletOption(Option<u8>),
    /// `PhraseBloom` `/` Tuplet Subdivision Prompt bar backdrop.
    TupletBackdrop,
}

/// Canonical `BusSpec` Gain parameter slot (`BusSpec::PARAM_GAIN`).
pub const BUS_PARAM_GAIN: ParamId = BusSpec::PARAM_GAIN;
/// Canonical `BusSpec` Pan parameter slot (`BusSpec::PARAM_PAN`).
pub const BUS_PARAM_PAN: ParamId = BusSpec::PARAM_PAN;
/// Canonical `BusSpec` Width parameter slot (`BusSpec::PARAM_WIDTH`).
pub const BUS_PARAM_WIDTH: ParamId = BusSpec::PARAM_WIDTH;
/// Canonical `SmartWire` signal amount / trim parameter slot (`WIRE_PARAM_AMOUNT`).
pub const WIRE_PARAM_AMOUNT: ParamId = CORE_WIRE_PARAM_AMOUNT;
/// Maximum upstream hops traversed when discovering console buses feeding `Master Out`.
const MAX_BUS_TRAVERSAL_HOPS: usize = 32;
/// Maximum downstream hops searched when resolving inline post-bus FX inserts.
pub const MAX_BUS_INSERT_CHAIN_HOPS: usize = 4;
/// Maximum downstream hops walked when locating a `Group`/`Return` Bus's destination Bus.
const MAX_BUS_DESTINATION_HOPS: usize = 8;

/// Default rational 960 PPQ grid division inside `PhraseBloom` (16th note = 240 ticks).
pub const DEFAULT_PHRASE_GRID_TICKS: u32 = TICKS_PER_STEP;
/// Rational tick stride for quarter-note (`1/4`) duration inside `PhraseBloom` (`960 ticks`).
pub const PHRASE_DUR_QUARTER_TICKS: u32 = TICKS_PER_BEAT;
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

/// Cached zoomed waveform window and full-sample overview peaks returned by
/// [`LensController::compute_waveform_window_at`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaveformWindow {
    pub view_start: usize,
    pub view_end: usize,
    pub peaks: Vec<(f32, f32)>,
    pub overview_peaks: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
struct WaveformPeaksCache {
    node_id: NodeId,
    sample_ptr: usize,
    sample_frames: usize,
    view_start: usize,
    view_end: usize,
    peaks: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
struct OverviewPeaksCache {
    node_id: NodeId,
    sample_ptr: usize,
    sample_frames: usize,
    peaks: Vec<(f32, f32)>,
}

/// Exhaustive Graphic Lens taxonomy covering every [`NodeBody`] variant.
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

/// Authoritative SPOT mapping every one of the 26 [`NodeBody`] variants to its [`LensKind`].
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
        NodeBody::Transform(_) | NodeBody::Variation(_) => LensKind::TransformDiff,
        NodeBody::Bus(_) | NodeBody::Macro(_) | NodeBody::Split(_) => LensKind::SoundstageMacro,
    }
}

/// Interactive per-lens cursor, selection, subdivision, Flash, COMPOSE, radial-anchor,
/// and 60 Hz waveform peak cache state.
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
    /// True when `PhraseBloom` is in note-head `COMPOSE` continuation mode (`a` -> `uiopymnbr`).
    pub compose_mode: bool,
    /// Base write duration in ticks (`240`, `480`, `320`, `960`) inside `PhraseBloom` `COMPOSE` mode.
    pub compose_base_dur_ticks: u32,
    /// Dotted duration modifier (`× 3 / 2`) inside `PhraseBloom` `COMPOSE` mode.
    pub compose_dotted: bool,
    /// True when `/` rational tuplet subdivision prompt (`2..5`) is armed in `PhraseBloom`.
    pub tuplet_split_prompt: bool,
    /// True when sibling `Notes` ghost spans are overlaid in `PhraseBloom` (`b` / `B`).
    pub phrase_ghosts_visible: bool,
    /// True when Lens-local `f`-Flash badges are open over the active Lens.
    pub flash_open: bool,
    /// Active first character of a 2-char Lens-local `f`-Flash tag (`s`, `q`, `z`).
    pub flash_prefix: Option<char>,
    /// True when the leading character of a 2-char Lens-local `f`-Flash tag was typed with `Shift` (Dive).
    pub flash_dive: bool,
    /// Element-anchored [`LensHandle`] inside the active Lens while a Radial is open.
    pub active_radial_target: Option<LensHandle>,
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
    /// Selected parameter index across DSP/Synth/Transform/Polyrhythm lenses.
    pub selected_param: usize,
    /// Selected zone index inside `SoundstageMacro` (`Split`).
    pub selected_zone: usize,
    /// Selected mixing slot index inside `SoundstageMacro` (`Bus` / `Macro`).
    pub selected_send: usize,
    peaks_cache: RefCell<Option<WaveformPeaksCache>>,
    overview_cache: RefCell<Option<OverviewPeaksCache>>,
    waveform_cache_recomputes: Cell<u64>,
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
            compose_mode: false,
            compose_base_dur_ticks: PHRASE_GRID_DUPLET_TICKS,
            compose_dotted: false,
            tuplet_split_prompt: false,
            phrase_ghosts_visible: true,
            flash_open: false,
            flash_prefix: None,
            flash_dive: false,
            active_radial_target: None,
            zero_snap: true,
            selected_slice: 0,
            waveform_zoom_power: 0,
            waveform_pan: 0.0,
            orbit_selected_part: 0,
            selected_breakpoint: 0,
            selected_param: 0,
            selected_zone: 0,
            selected_send: 0,
            peaks_cache: RefCell::new(None),
            overview_cache: RefCell::new(None),
            waveform_cache_recomputes: Cell::new(0),
        }
    }

    /// Number of full-window PCM peak recomputations performed (for cache verification).
    #[inline]
    pub fn waveform_cache_recomputes(&self) -> u64 {
        self.waveform_cache_recomputes.get()
    }

    /// Clear transient Lens overlays (`f`-Flash, `/` tuplet prompt, and radial target anchor).
    #[inline]
    pub fn clear_transient_overlays(&mut self) {
        self.flash_open = false;
        self.flash_prefix = None;
        self.flash_dive = false;
        self.tuplet_split_prompt = false;
        self.active_radial_target = None;
    }

    /// Close Lens-local `f`-Flash cleanly.
    #[inline]
    pub fn close_flash(&mut self) {
        self.flash_open = false;
        self.flash_prefix = None;
        self.flash_dive = false;
    }

    /// Effective write duration in ticks inside `PhraseBloom` `COMPOSE` mode (applying `.` dotted `× 3 / 2`).
    #[inline]
    pub const fn compose_effective_dur_ticks(&self) -> u32 {
        let base = if self.compose_base_dur_ticks == 0 {
            PHRASE_GRID_DUPLET_TICKS
        } else {
            self.compose_base_dur_ticks
        };
        if self.compose_dotted {
            (base * 3) / 2
        } else {
            base
        }
    }

    /// Reset transient per-lens selection cursors cleanly when entering a node's Graphic Lens.
    pub fn on_enter_node(&mut self, project: &Project, node_id: NodeId) {
        self.selected_param = 0;
        self.selected_breakpoint = 0;
        self.selected_zone = 0;
        self.selected_send = 0;
        self.selected_slice = 0;
        self.orbit_selected_part = 0;
        self.phrase_velocity_lane = false;
        self.compose_mode = false;
        self.clear_transient_overlays();
        if matches!(
            project.graph.node(node_id).map(|n| &n.body),
            Some(NodeBody::Notes(_))
        ) {
            self.phrase_ghosts_visible = has_sibling_notes_in_project(project, node_id);
        }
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

    /// Compute zoomed waveform window `(view_start, view_end, peaks, overview_peaks)`
    /// using an interior cache keyed by `(node_id, sample_ptr, sample_frames, view_start, view_end)`
    /// so steady-state 60 Hz redraws perform zero full-PCM recomputation.
    pub fn compute_waveform_window(
        &self,
        node_id: NodeId,
        sample: Option<&SampleData>,
    ) -> WaveformWindow {
        self.compute_waveform_window_at(
            node_id,
            sample,
            self.waveform_zoom_power,
            self.waveform_pan,
        )
    }

    /// Compute zoomed waveform window for explicit `(zoom_power, waveform_pan)` view parameters.
    pub fn compute_waveform_window_at(
        &self,
        node_id: NodeId,
        sample: Option<&SampleData>,
        zoom_power: u8,
        waveform_pan: f32,
    ) -> WaveformWindow {
        let Some(data) = sample.filter(|d| d.frames > 0) else {
            return WaveformWindow::default();
        };
        let sample_ptr = std::ptr::from_ref(data) as usize;
        let div = 1_usize << zoom_power.min(WAVEFORM_MAX_ZOOM_POWER);
        let span = (data.frames / div).max(16).min(data.frames);
        let max_start = data.frames.saturating_sub(span);
        let view_start = ((max_start as f32) * waveform_pan.clamp(0.0, 1.0)).round() as usize;
        let view_end = view_start.saturating_add(span).min(data.frames);

        let overview_peaks = {
            let mut ov = self.overview_cache.borrow_mut();
            if let Some(hit) = ov.as_ref().filter(|c| {
                c.node_id == node_id && c.sample_ptr == sample_ptr && c.sample_frames == data.frames
            }) {
                hit.peaks.clone()
            } else {
                let peaks = if !data.peaks.is_empty() {
                    data.peaks.to_vec()
                } else {
                    compute_waveform_peaks_window(
                        &data.left,
                        data.right.as_deref(),
                        0,
                        data.frames,
                        PEAK_BINS,
                    )
                };
                *ov = Some(OverviewPeaksCache {
                    node_id,
                    sample_ptr,
                    sample_frames: data.frames,
                    peaks: peaks.clone(),
                });
                peaks
            }
        };

        let window_peaks = {
            let mut cache = self.peaks_cache.borrow_mut();
            if let Some(hit) = cache.as_ref().filter(|c| {
                c.node_id == node_id
                    && c.sample_ptr == sample_ptr
                    && c.sample_frames == data.frames
                    && c.view_start == view_start
                    && c.view_end == view_end
            }) {
                hit.peaks.clone()
            } else {
                self.waveform_cache_recomputes
                    .set(self.waveform_cache_recomputes.get().saturating_add(1));
                let peaks =
                    if view_start == 0 && view_end == data.frames && !overview_peaks.is_empty() {
                        overview_peaks.clone()
                    } else {
                        compute_waveform_peaks_window(
                            &data.left,
                            data.right.as_deref(),
                            view_start,
                            view_end,
                            PEAK_BINS,
                        )
                    };
                *cache = Some(WaveformPeaksCache {
                    node_id,
                    sample_ptr,
                    sample_frames: data.frames,
                    view_start,
                    view_end,
                    peaks: peaks.clone(),
                });
                peaks
            }
        };

        WaveformWindow {
            view_start,
            view_end,
            peaks: window_peaks,
            overview_peaks,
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

    /// Human-readable subdivision badge (e.g. `"/4 16th"`, `"/3 Triplet"`, `"/5 Quintuplet"`).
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

/// Return outgoing `Split` zone wires sorted by `(low_midi, high_midi, wire_id)`.
pub fn ordered_split_zones(project: &Project, split_id: NodeId) -> Vec<WireId> {
    let mut zones: Vec<(u8, u8, WireId)> = project
        .graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            if w.from.0 != split_id {
                return None;
            }
            let WirePayload::Events(route) = &w.payload else {
                return None;
            };
            Some((route.low_midi, route.high_midi, wid))
        })
        .collect();
    zones.sort_by_key(|&(lo, hi, wid)| (lo, hi, wid));
    zones.into_iter().map(|(_, _, wid)| wid).collect()
}

/// Collect sibling `Notes` and `Euclidean` active hits in `active_section` for `PolyrhythmMatrix` ghost markers.
pub fn ghost_reference_hits(
    project: &Project,
    active_section: NodeId,
    current_node: NodeId,
    length_steps: u16,
) -> Vec<(u16, NodeId)> {
    let mut ghosts = Vec::new();
    let Ok(resolved) = project.resolve_section(active_section) else {
        return ghosts;
    };
    for sib in resolved.active_nodes {
        if sib == current_node {
            continue;
        }
        match project.graph.node(sib).map(|n| &n.body) {
            Some(NodeBody::Notes(ns)) => {
                for ev in &ns.events {
                    let st = ev.step_index();
                    if st < length_steps {
                        ghosts.push((st, sib));
                    }
                }
            }
            Some(NodeBody::Euclidean(eu)) => {
                for st in 0..length_steps {
                    if eu.hit(i64::from(st)) {
                        ghosts.push((st, sib));
                    }
                }
            }
            _ => {}
        }
    }
    ghosts
}

/// Authoritative Section Orbit active / suppressed / standby part discovery shared across
/// `ConductorOrbit` keyboard, Flash, Radial, Pointer, and View projection.
#[derive(Clone, Debug, Default)]
pub struct SectionOrbitParts {
    /// Ordered ring part IDs (`active_nodes ∪ suppressed_ids`).
    pub orbit_part_ids: Vec<NodeId>,
    /// Nodes locally suppressed via an `ActivationSpec { suppress: true }` wire on this section.
    pub suppressed_ids: BTreeSet<NodeId>,
    /// Unactivated project Material parts (`Notes`, `Euclidean`, `Transform`, `Curve`) not in `orbit_part_ids`.
    pub standby_ids: Vec<NodeId>,
    /// Resolved section orchestration (when valid).
    pub resolved: Option<ResolvedSection>,
}

/// Discover ordered Orbit Ring parts (`active ∪ suppressed`) and Standby parts for `section_id`.
pub fn resolve_section_orbit_parts(project: &Project, section_id: NodeId) -> SectionOrbitParts {
    let resolved = project.resolve_section(section_id).ok();
    let suppressed_ids: BTreeSet<NodeId> = project
        .graph
        .wires()
        .values()
        .filter_map(|w| match w.payload {
            WirePayload::Activate(spec)
                if !w.muted
                    && w.from == (section_id, OutPort::Activate)
                    && w.to.1 == InPort::ScoreActivate
                    && spec.pass.is_none()
                    && spec.suppress =>
            {
                Some(w.to.0)
            }
            _ => None,
        })
        .collect();

    let mut orbit_set: BTreeSet<NodeId> = resolved
        .as_ref()
        .map(|r| r.active_nodes.clone())
        .unwrap_or_default();
    orbit_set.extend(&suppressed_ids);
    let orbit_part_ids: Vec<NodeId> = orbit_set.iter().copied().collect();

    let mut standby_ids = Vec::new();
    for (&nid, n) in project.graph.nodes() {
        if orbit_set.contains(&nid) {
            continue;
        }
        if matches!(
            n.body,
            NodeBody::Notes(_)
                | NodeBody::Euclidean(_)
                | NodeBody::Transform(_)
                | NodeBody::Variation(_)
                | NodeBody::Curve(_)
        ) {
            standby_ids.push(nid);
        }
    }

    SectionOrbitParts {
        orbit_part_ids,
        suppressed_ids,
        standby_ids,
        resolved,
    }
}

/// Read the effective [`ActivationSpec`] for `(section, part, pass)` (local wire if present,
/// otherwise inherited orchestration fields from `resolve_section_for_pass`).
pub fn effective_section_activation(
    project: &Project,
    section: NodeId,
    part: NodeId,
    pass: Option<u8>,
) -> ActivationSpec {
    if let Some(wid) = project.graph.find_activation_wire(section, part, pass) {
        if let Some(WirePayload::Activate(spec)) = project.graph.wire(wid).map(|w| w.payload) {
            return spec;
        }
    }
    if let Ok(res) = project.resolve_section_for_pass(section, pass) {
        return ActivationSpec {
            window: res.active_windows.get(&part).copied(),
            phase_offset_steps: res.phase_offsets.get(&part).copied().unwrap_or(0),
            transpose_semitones: res.transposes.get(&part).copied().unwrap_or(0),
            pass,
            suppress: false,
        };
    }
    ActivationSpec {
        pass,
        ..ActivationSpec::full()
    }
}

/// Return `true` when `section` inherits an active `part` from its `base_section` chain.
pub fn section_inherits_active_part(project: &Project, section: NodeId, part: NodeId) -> bool {
    let Some(NodeBody::Section(sec)) = project.graph.node(section).map(|n| &n.body) else {
        return false;
    };
    sec.base_section.is_some_and(|base| {
        project
            .resolve_section(base)
            .is_ok_and(|r| r.active_nodes.contains(&part))
    })
}

/// Build the canonical [`Action`] activating `part` inside `section` (clearing a local suppress
/// wire when `part` is inherited from `base_section`, otherwise upserting an active `Activate` wire).
pub fn activate_orbit_part_action(project: &Project, section: NodeId, part: NodeId) -> Action {
    if let Some(wid) = project.graph.find_activation_wire(section, part, None) {
        if let Some(WirePayload::Activate(spec)) = project.graph.wire(wid).map(|w| w.payload) {
            if spec.suppress && section_inherits_active_part(project, section, part) {
                return Action::SetSectionActivation {
                    section,
                    target: part,
                    pass: None,
                    activation: None,
                };
            }
        }
    }
    Action::SetSectionActivation {
        section,
        target: part,
        pass: None,
        activation: Some(ActivationSpec::full()),
    }
}

/// Walk downstream from `bus_id` (across up to 8 inline post-bus FX insert hops) to locate its
/// actual destination `Bus` (`Group`, `Return`, or `Master`), falling back to `master_bus_id()`.
pub fn resolve_bus_destination_node(project: &Project, bus_id: NodeId) -> Option<NodeId> {
    let graph = &project.graph;
    let role = match graph.node(bus_id).map(|n| &n.body) {
        Some(NodeBody::Bus(b)) => b.role,
        _ => return None,
    };
    if role == BusRole::Master {
        return None;
    }

    let inserts = collect_bus_inline_insert_ids(project, bus_id, role);
    let start = inserts.last().copied().unwrap_or(bus_id);
    let mut visited = BTreeSet::from([bus_id, start]);
    let mut frontier = vec![start];

    for _ in 0..MAX_BUS_DESTINATION_HOPS {
        let mut next = Vec::new();
        for cur in frontier {
            for w in graph.wires().values() {
                if w.muted
                    || w.from != (cur, OutPort::Out)
                    || !matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                {
                    continue;
                }
                let dst_id = w.to.0;
                if dst_id == bus_id {
                    continue;
                }
                if let Some(NodeBody::Bus(dst_bus)) = graph.node(dst_id).map(|n| &n.body) {
                    // Skip Return Bus aux sends when tracing primary post-fader audio destination on a Group Bus.
                    if cur == bus_id && role == BusRole::Group && dst_bus.role == BusRole::Return {
                        continue;
                    }
                    return Some(dst_id);
                }
                if visited.insert(dst_id) {
                    next.push(dst_id);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }

    graph.master_bus_id().filter(|&m| m != bus_id)
}

/// True when the project contains at least one sibling `Notes` node distinct from `node_id`.
pub fn has_sibling_notes_in_project(project: &Project, node_id: NodeId) -> bool {
    project
        .graph
        .nodes()
        .iter()
        .any(|(&nid, n)| nid != node_id && matches!(n.body, NodeBody::Notes(_)))
}

/// Selectable mixing slot cycled via `h`/`l` inside the `Master Out` `SoundstageMacro` Lens:
/// `[UpstreamBuses..., UpstreamInserts..., MasterInserts..., MasterSelf]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterMixTarget {
    /// Upstream `Group` or `Return` Bus strip/medallion (`strip_index` in `0..n_buses`).
    UpstreamBus { bus_id: NodeId, strip_index: usize },
    /// Inline FX insert node chained after an upstream bus (`strip_index` in `0..n_buses`)
    /// or directly preceding `Master Out` (`strip_index == n_buses`).
    InlineInsert {
        bus_id: NodeId,
        insert_id: NodeId,
        strip_index: usize,
        insert_index: usize,
    },
    /// The `Master Out` core stage itself (`strip_index == n_buses`).
    MasterSelf {
        master_id: NodeId,
        strip_index: usize,
    },
}

/// Selectable mixing lane cycled via `h`/`l` inside a `Group` or `Return` `Bus` `SoundstageMacro` Lens:
/// `[Feeders..., BusSelf, InlineInserts..., AuxSends...]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusMixTarget {
    /// Upstream voice or node pouring audio directly into this Bus (`InPort::AudioIn` / `MainIn`).
    Feeder {
        wire_id: WireId,
        source_node: NodeId,
    },
    /// The Bus's own output stage (`Gain`, `Pan`, `Width`, `Mute`, `Solo`).
    BusSelf(NodeId),
    /// Downstream inline FX insert node chained after this Bus (`Synth Duck`, `Hall Reverb`, etc.).
    InlineInsert { insert_id: NodeId, index: usize },
    /// Outgoing Aux FX send wire targeting a `Reverb`, `Delay`, `Chorus`, or `Return` Bus.
    AuxSend {
        wire_id: WireId,
        target_node: NodeId,
    },
}

/// Authoritative predicate identifying inline FX insert nodes for a `Bus` role.
#[inline]
pub fn is_inline_insert_body(body: &NodeBody, role: BusRole) -> bool {
    match role {
        BusRole::Return => matches!(
            body,
            NodeBody::Reverb(_)
                | NodeBody::Delay(_)
                | NodeBody::Chorus(_)
                | NodeBody::Eq(_)
                | NodeBody::Compressor(_)
                | NodeBody::Limiter(_)
                | NodeBody::Drive(_)
                | NodeBody::Filter(_)
                | NodeBody::LoFi(_)
        ),
        BusRole::Group | BusRole::Master => matches!(
            body,
            NodeBody::Eq(_)
                | NodeBody::Compressor(_)
                | NodeBody::Limiter(_)
                | NodeBody::Drive(_)
                | NodeBody::Filter(_)
                | NodeBody::LoFi(_)
        ),
    }
}

/// Authoritative SPOT collecting owned `BusSpec::inserts` plus single-feeder inline FX insert
/// node IDs for `bus_id` in signal-chain order (never allowing upstream buses to claim shared or
/// other-bus-owned Master inserts).
pub fn collect_bus_inline_insert_ids(
    project: &Project,
    bus_id: NodeId,
    role: BusRole,
) -> Vec<NodeId> {
    let mut inserts = Vec::new();
    let mut visited = BTreeSet::new();
    visited.insert(bus_id);

    // 1. Owned `BusSpec::inserts` chain in exact authored order.
    if let Some(NodeBody::Bus(bus)) = project.graph.node(bus_id).map(|n| &n.body) {
        for &ins_id in &bus.inserts {
            if visited.insert(ins_id) && project.graph.node(ins_id).is_some() {
                inserts.push(ins_id);
            }
        }
    }

    if role == BusRole::Master {
        // Walk full multi-hop upstream Master chain (stopping at fan-in buses or inserts owned by another bus).
        let mut chain = Vec::new();
        let mut cur = bus_id;
        let mut chain_seen = BTreeSet::from([bus_id]);
        for _ in 0..MAX_BUS_INSERT_CHAIN_HOPS {
            let incoming: Vec<NodeId> = project
                .graph
                .wires()
                .values()
                .filter(|w| {
                    !w.muted && w.to.0 == cur && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                })
                .map(|w| w.from.0)
                .collect();
            if incoming.len() != 1 {
                break;
            }
            let src_id = incoming[0];
            if !chain_seen.insert(src_id) || visited.contains(&src_id) {
                break;
            }
            let Some(src) = project.graph.node(src_id) else {
                break;
            };
            if !is_inline_insert_body(&src.body, BusRole::Master) {
                break;
            }
            if project
                .graph
                .bus_owner_of_insert(src_id)
                .is_some_and(|owner| owner != bus_id)
            {
                break;
            }
            let single_non_master_bus_feeder = {
                let feeders: Vec<NodeId> = project
                    .graph
                    .wires()
                    .values()
                    .filter(|iw| {
                        !iw.muted
                            && iw.to.0 == src_id
                            && matches!(iw.to.1, InPort::AudioIn | InPort::MainIn)
                    })
                    .map(|iw| iw.from.0)
                    .collect();
                feeders.len() == 1
                    && matches!(
                        project.graph.node(feeders[0]).map(|n| &n.body),
                        Some(NodeBody::Bus(b)) if b.role != BusRole::Master
                    )
            };
            if single_non_master_bus_feeder {
                break;
            }
            chain.push(src_id);
            cur = src_id;
        }
        chain.reverse();
        for src_id in chain {
            if visited.insert(src_id) {
                inserts.push(src_id);
            }
        }
        return inserts;
    }

    // Group / Return bus: walk forward strictly across single-feeder inline FX not owned by another bus.
    let mut frontier = vec![bus_id];
    for _ in 0..MAX_BUS_INSERT_CHAIN_HOPS {
        let mut next_frontier = Vec::new();
        for cur in frontier {
            for w in project.graph.wires().values() {
                if w.muted || w.from.0 != cur || !matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                {
                    continue;
                }
                let dst_id = w.to.0;
                if !visited.insert(dst_id) {
                    continue;
                }
                let Some(dst) = project.graph.node(dst_id) else {
                    continue;
                };
                if !is_inline_insert_body(&dst.body, role) {
                    continue;
                }
                if project
                    .graph
                    .bus_owner_of_insert(dst_id)
                    .is_some_and(|owner| owner != bus_id)
                {
                    continue;
                }
                let in_count = project
                    .graph
                    .wires()
                    .values()
                    .filter(|iw| {
                        !iw.muted
                            && iw.to.0 == dst_id
                            && matches!(iw.to.1, InPort::AudioIn | InPort::MainIn)
                    })
                    .count();
                if in_count > 1 {
                    continue;
                }
                inserts.push(dst_id);
                next_frontier.push(dst_id);
            }
        }
        if next_frontier.is_empty() {
            break;
        }
        frontier = next_frontier;
    }
    inserts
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
            .filter(|w| {
                w.to.0 == cur
                    && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                    && w.from.1 == OutPort::Out
            })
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

/// Collect focusable mixing slots inside `Master Out` in deterministic order:
/// `[UpstreamBuses..., UpstreamInserts..., MasterInserts..., MasterSelf]`.
pub fn collect_master_mix_targets(project: &Project, master_id: NodeId) -> Vec<MasterMixTarget> {
    let buses = collect_master_console_buses(project, master_id);
    if buses.is_empty() {
        return Vec::new();
    }
    let upstream: Vec<NodeId> = buses.into_iter().filter(|&b| b != master_id).collect();
    let n_buses = upstream.len();
    let mut out = Vec::new();

    for (strip_index, &bus_id) in upstream.iter().enumerate() {
        out.push(MasterMixTarget::UpstreamBus {
            bus_id,
            strip_index,
        });
    }
    for (strip_index, &bus_id) in upstream.iter().enumerate() {
        let Some(NodeBody::Bus(bspec)) = project.graph.node(bus_id).map(|n| &n.body) else {
            continue;
        };
        for (insert_index, insert_id) in collect_bus_inline_insert_ids(project, bus_id, bspec.role)
            .into_iter()
            .enumerate()
        {
            out.push(MasterMixTarget::InlineInsert {
                bus_id,
                insert_id,
                strip_index,
                insert_index,
            });
        }
    }
    for (insert_index, insert_id) in
        collect_bus_inline_insert_ids(project, master_id, BusRole::Master)
            .into_iter()
            .enumerate()
    {
        out.push(MasterMixTarget::InlineInsert {
            bus_id: master_id,
            insert_id,
            strip_index: n_buses,
            insert_index,
        });
    }
    out.push(MasterMixTarget::MasterSelf {
        master_id,
        strip_index: n_buses,
    });
    out
}

/// True when `target` is a valid Aux FX Send destination for a Bus of `role`.
#[inline]
pub fn is_bus_aux_send_destination(target_body: &NodeBody, role: BusRole) -> bool {
    match role {
        BusRole::Master => false,
        BusRole::Return => matches!(
            target_body,
            NodeBody::Bus(BusSpec {
                role: BusRole::Return,
                ..
            })
        ),
        BusRole::Group => matches!(
            target_body,
            NodeBody::Reverb(_)
                | NodeBody::Delay(_)
                | NodeBody::Chorus(_)
                | NodeBody::Bus(BusSpec {
                    role: BusRole::Return,
                    ..
                })
        ),
    }
}

/// Collect selectable mixing lanes for a `Group` or `Return` Bus in deterministic left-to-right
/// confluence order: `[Feeders..., BusSelf, InlineInserts..., AuxSends...]`.
pub fn collect_bus_mix_targets(project: &Project, bus_id: NodeId) -> Vec<BusMixTarget> {
    let graph = &project.graph;
    let Some(NodeBody::Bus(bus)) = graph.node(bus_id).map(|n| &n.body) else {
        return Vec::new();
    };

    let mut feeders: Vec<(NodeId, WireId)> = graph
        .wires()
        .iter()
        .filter_map(|(&wid, w)| {
            if w.to.0 == bus_id
                && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                && graph.node(w.from.0).is_some()
            {
                Some((w.from.0, wid))
            } else {
                None
            }
        })
        .collect();
    feeders.sort_by_key(|&(nid, wid)| (nid, wid));

    let mut out = Vec::new();
    for &(source_node, wire_id) in &feeders {
        out.push(BusMixTarget::Feeder {
            wire_id,
            source_node,
        });
    }

    out.push(BusMixTarget::BusSelf(bus_id));

    for (index, insert_id) in collect_bus_inline_insert_ids(project, bus_id, bus.role)
        .into_iter()
        .enumerate()
    {
        out.push(BusMixTarget::InlineInsert { insert_id, index });
    }

    let mut seen_send_wires = BTreeSet::new();
    for (&wid, w) in graph.wires() {
        if w.from.0 != bus_id {
            continue;
        }
        let Some(target) = graph.node(w.to.0) else {
            continue;
        };
        if is_bus_aux_send_destination(&target.body, bus.role) && seen_send_wires.insert(wid) {
            out.push(BusMixTarget::AuxSend {
                wire_id: wid,
                target_node: w.to.0,
            });
        }
    }

    out
}
