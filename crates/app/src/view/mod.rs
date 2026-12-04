//! Unidirectional GPU Presentation Contract (`docs/spec/workspace-and-interaction.md` §1):
//! Immutable, serialization-free [`WorkspaceView`] snapshot and [`AudioTelemetry`] inputs.

pub mod lens;
pub mod projector;
pub mod starfield;
pub mod surfaces;

pub use lens::{
    meter_db_scale_ticks, AdsrCurveLensView, BusFeederView, BusInsertBadgeView, BusSendView,
    BusStripMixView, ComposeContinuationView, ComposePetalView, ConductorOrbitLensView,
    DspLensView, LensBodyView, LensFlashBadgeView, LensView, MacroTargetView, MasterAuxSendArcView,
    OrbitPartView, PhraseBloomLensView, PhraseGhostSpanView, PhraseSpanView,
    PolyrhythmMatrixLensView, SoundstageMacroLensView, StandbyPartView, TransformDiffEntryView,
    TransformDiffLensView, WaveformSliceLensView, GROUP_BUS_CONTROLS_HINT,
    MASTER_OUT_CONTROLS_HINT,
};
pub use starfield::{
    param_value_carries_label, ArrangementRibbonView, ArrangementSliverView, ArrangementSpanView,
    CornerMoonCardView, CornerMoonsView, MoonControlView, StarfieldNodeView, StarfieldView,
    StarfieldWireView, TonnetzMoonView,
};

/// Pure display-only enums and UI constants re-exported for `cadence-gui` so
/// the GPU presentation crate never depends on `cadence-core` directly.
pub mod prelude {
    pub use crate::lens::{
        LensKind, LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_DESTINATION,
        LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CLOSE,
        LENS_HANDLE_CORNER_MOON, LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FADER,
        LENS_HANDLE_FILTER_MODE, LENS_HANDLE_HARMONY_OP, LENS_HANDLE_LOOP_REGION,
        LENS_HANDLE_MACRO_TARGET, LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_ORBIT_PART,
        LENS_HANDLE_ORBIT_STANDBY, LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW,
        LENS_HANDLE_SEND_BAR, LENS_HANDLE_SLICE, LENS_HANDLE_ZERO_SNAP,
    };
    pub use crate::sheet::SheetLayout;
    pub use crate::starfield::{CausalRank, MoonCorner, WireRouteKind, WorkspaceMode};
    pub use cadence_core::config::{
        FontFamily, ThemeId, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, MIN_WINDOW_HEIGHT,
        MIN_WINDOW_WIDTH, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN,
    };
    pub use cadence_core::dsp::CHANNEL_GAIN_UNITY_NORM;
    pub use cadence_core::graph::{
        BusRole, ChordVoicing, ClusterEndpoint, NodeId, PortCoercion, SafeTag, SegmentShape,
        SignalKind,
    };
    pub use cadence_core::runtime::{AudioInputStatus, CapturePhase, MidiMessage};
    pub use cadence_core::sampler::SampleLoopMode;
}

use crate::cluster::LayoutRect;
use crate::keys::CompassDir;
use crate::sheet::SheetLayout;
use cadence_core::config::{FontFamily, ThemeId, TopBarMeterMode};
use cadence_core::graph::{
    BusRole, ChordVoicing, ClusterEndpoint, GroupId, NodeId, ParamId, PitchSpec, PortCoercion,
    SafeTag, SegmentShape, SignalKind, WireId,
};
use cadence_core::music::TimeSignature;
use cadence_core::runtime::{AudioHealth, AudioInputTelemetry};
use cadence_core::sampler::SampleLoopMode;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// Shared immutable table of MIDI `0..=127` note labels computed once via `cadence_core::music::note_name`.
pub(crate) fn shared_midi_note_labels() -> Arc<Vec<String>> {
    static LABELS: OnceLock<Arc<Vec<String>>> = OnceLock::new();
    Arc::clone(LABELS.get_or_init(|| {
        Arc::new(
            (0..=127_u8)
                .map(cadence_core::music::note_name)
                .collect::<Vec<_>>(),
        )
    }))
}

/// Normalize a linear peak level into the studio meter `[0.0, 1.0]` scale using `cadence_core::dsp`.
#[inline]
pub(crate) fn meter_level_to_norm(peak: f32) -> f32 {
    if peak.is_finite() {
        cadence_core::dsp::channel_gain_to_norm(peak.max(0.0)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Context-sensitive footer keybind hint derived from the single declarative binding catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHint {
    pub keys: &'static str,
    pub label: &'static str,
}

/// Compact dirty-state confirmation modal projection (`WorkspaceView.confirm`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmView {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub save_and_continue_label: Option<String>,
    pub cancel_label: String,
}

/// Live per-bus audio meter snapshot supplied inside [`AudioTelemetry`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusMeterTelemetry {
    pub input_peak: [f32; 2],
    pub input_peak_hold: [f32; 2],
    pub output_peak: [f32; 2],
    pub output_peak_hold: [f32; 2],
    pub hot: bool,
    pub clipped: bool,
}

/// Live dynamics gain-reduction telemetry for `Compressor` and `Limiter` nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DynamicsMeterTelemetry {
    pub gain_reduction_db: f32,
    pub gr_hold_db: f32,
}

/// Lock-free real-time audio telemetry passed into [`crate::App::workspace_view`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioTelemetry {
    pub playing: bool,
    pub absolute_step: u64,
    pub step_fraction: f32,
    pub sample_rate: u32,
    pub master_peak: [f32; 2],
    pub master_peak_hold: [f32; 2],
    pub master_clipped: bool,
    pub master_waveform: Vec<f32>,
    pub health: AudioHealth,
    pub input: AudioInputTelemetry,
    pub input_waveform: Vec<f32>,
    pub bus_meters: BTreeMap<NodeId, BusMeterTelemetry>,
    pub dynamics_meters: BTreeMap<NodeId, DynamicsMeterTelemetry>,
    pub node_activity: BTreeMap<NodeId, f32>,
    pub wire_activity: BTreeMap<WireId, f32>,
    pub node_waveforms: BTreeMap<NodeId, Vec<f32>>,
    pub sampler_playheads: BTreeMap<NodeId, Vec<usize>>,
    pub audition_active: bool,
}

/// Top-level immutable frame snapshot consumed by `cadence-gui` (`WorkspaceView -> DisplayList -> wgpu`).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceView {
    pub theme: ThemeId,
    pub ui_scale: f32,
    pub font_family: FontFamily,
    pub mode: crate::starfield::WorkspaceMode,
    pub mode_badge: &'static str,
    pub status_banner: Option<String>,
    pub status_toast: Option<String>,
    pub show_key_hints: bool,
    pub footer_hints: Vec<KeyHint>,
    pub chrome: ChromeBarView,
    pub ribbon: ScoreRibbonView,
    pub arrangement_ribbon: ArrangementRibbonView,
    pub starfield: StarfieldView,
    pub moons: CornerMoonsView,
    pub lens: Option<LensView>,
    pub cluster: ClusterGraphView,
    pub drawer: Option<LeafDrawerView>,
    pub jam_hud: Option<JamHudView>,
    pub radial: Option<RadialHaloView>,
    pub sheet: Option<SheetView>,
    pub confirm: Option<ConfirmView>,
}

/// Top status & transport chrome bar (`ChromeBarView`).
#[derive(Clone, Debug, PartialEq)]
pub struct ChromeBarView {
    pub mode: crate::starfield::WorkspaceMode,
    pub title: String,
    pub revision: u64,
    pub dirty: bool,
    pub playing: bool,
    pub playhead_label: String,
    pub bpm: f64,
    pub meter: TimeSignature,
    pub key_scale_label: String,
    pub audio_pill: String,
    pub xrun_warning: bool,
    pub cam_zoom: f32,
    pub active_section_name: String,
    pub active_pass_label: String,
    pub cord_register: Option<String>,
    pub yank_register: Option<String>,
    pub any_solo: bool,
    pub record_armed: bool,
    pub vamp_enabled: bool,
    pub follow_enabled: bool,
    pub audition_node: Option<NodeId>,
    pub midi_learn_badge: Option<String>,
    pub cpu_load: Option<f32>,
    pub master_peak: Option<[f32; 2]>,
    pub master_peak_norm: Option<[f32; 2]>,
    pub master_peak_db_label: Option<String>,
    pub master_hot: bool,
    pub master_clipped: bool,
    pub master_waveform: Vec<f32>,
}

/// One unrolled section block in [`ScoreRibbonView`].
#[derive(Clone, Debug, PartialEq)]
pub struct RibbonSpanView {
    pub section_id: NodeId,
    pub name: String,
    pub pass_label: Option<String>,
    pub start_bar: u32,
    pub bars: u16,
    pub width_fraction: f32,
    pub pickup_steps: i8,
    pub has_loop_back: bool,
    pub is_active: bool,
    pub is_focused_context: bool,
    pub is_cued: bool,
    pub is_vamped: bool,
    /// Exact local playhead progress `[0.0, 1.0)` inside this span when active (exact on mixed meters).
    pub playhead_local_fraction: Option<f32>,
}

/// Derived deterministic Score Ribbon across the top of the workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreRibbonView {
    pub spans: Vec<RibbonSpanView>,
    pub total_bars: u32,
    pub total_steps: u64,
    pub playhead_fraction: f32,
    pub playing: bool,
    pub cued_section: Option<(NodeId, Option<u8>)>,
    pub vamp_enabled: bool,
}

/// Compact read-only parameter summary chip rendered on a [`ClusterCardView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ParamChipView {
    pub param_id: ParamId,
    pub label: String,
    pub value_text: String,
    pub base_norm: f32,
    pub effective_norm: f32,
    pub default_norm: f32,
    pub bipolar: bool,
    pub modulated: bool,
}

/// Node or folded-group card inside [`ClusterGraphView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterCardView {
    pub endpoint: ClusterEndpoint,
    pub sector: Option<CompassDir>,
    pub rect: LayoutRect,
    pub title: String,
    pub kind_label: String,
    /// Curated single-line summary (inline algebraic transform chain, resolved section metrics, or primary param).
    pub summary_line: String,
    pub domain: SignalKind,
    pub muted: bool,
    pub solo: bool,
    pub group_badge: Option<String>,
    pub is_hub: bool,
    pub is_focused: bool,
    pub is_active_context: bool,
    pub is_cord_source: bool,
    pub is_yank_source: bool,
    pub flash_tag: Option<SafeTag>,
    pub params: Vec<ParamChipView>,
    pub activity: f32,
}

/// Bezier `SmartWire` curve rendered across spacious `>= 100 px` corridors.
#[derive(Clone, Debug, PartialEq)]
pub struct SmartWireView {
    pub wire_ids: Vec<WireId>,
    pub primary_wire: WireId,
    pub from: ClusterEndpoint,
    pub to: ClusterEndpoint,
    pub sector: CompassDir,
    pub domain: SignalKind,
    pub coercion: Option<PortCoercion>,
    pub p0: [f32; 2],
    pub ctrl1: [f32; 2],
    pub ctrl2: [f32; 2],
    pub p3: [f32; 2],
    pub midpoint: [f32; 2],
    pub corridor_px: f32,
    pub modifier_pill: Option<String>,
    pub muted: bool,
    pub is_focused: bool,
    pub is_context_cord: bool,
    pub pulse: f32,
}

/// Ghost sector attachment slot (`a` + `h/j/k/l`).
#[derive(Clone, Debug, PartialEq)]
pub struct GhostSlotView {
    pub dir: CompassDir,
    pub rect: LayoutRect,
    pub label: String,
    pub armed: bool,
}

/// Primary Compass Cluster canvas view (`ClusterGraphView`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterGraphView {
    pub hub: ClusterCardView,
    pub north: Vec<ClusterCardView>,
    pub west: Vec<ClusterCardView>,
    pub east: Vec<ClusterCardView>,
    pub south: Vec<ClusterCardView>,
    pub wires: Vec<SmartWireView>,
    pub ghosts: Vec<GhostSlotView>,
    pub drawer_has_focus: bool,
    pub breadcrumb_ctx: String,
    pub breadcrumb_hub: String,
    pub breadcrumb_cursor: Option<String>,
    pub hub_kind_badge: String,
    pub flash_active: bool,
    pub flash_two_hop: bool,
    pub flash_outer: Vec<(SafeTag, String)>,
    pub transport_active: bool,
    pub beat_phase: f32,
}

/// Note cell inside `PianoRollView`.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteCellView {
    pub step: u16,
    pub micro: i8,
    pub midi_pitch: u8,
    pub pitch: PitchSpec,
    pub gate: f32,
    pub velocity: f32,
    pub probability: f32,
    pub ratchet: u8,
    pub slide: bool,
}

/// Step × pitch Piano Roll drawer view (`Notes` & `Euclidean`).
#[derive(Clone, Debug, PartialEq)]
pub struct PianoRollView {
    pub node_id: NodeId,
    pub title: String,
    pub length_steps: u16,
    pub step_div: u8,
    pub beats_per_bar: u8,
    pub cursor_step: u16,
    pub cursor_midi: u8,
    pub cursor_note_name: String,
    pub root_pitch_class: u8,
    pub scale_pitch_classes: [bool; 12],
    pub scale_label: String,
    pub pitch_labels: Arc<Vec<String>>,
    pub notes: Vec<NoteCellView>,
    pub ghost_steps: Vec<(u16, NodeId)>,
    pub playhead_step: Option<f32>,
}

impl PianoRollView {
    /// Pre-formatted note name for any MIDI pitch `0..=127`.
    #[inline]
    pub fn pitch_label(&self, midi: u8) -> &str {
        self.pitch_labels
            .get(usize::from(midi))
            .map_or("", String::as_str)
    }

    /// True when `midi` belongs to the active section's scale.
    #[inline]
    pub fn is_in_scale(&self, midi: u8) -> bool {
        self.scale_pitch_classes[usize::from(midi % 12)]
    }

    /// True when `midi` is the tonic/root pitch class of the active section's scale.
    #[inline]
    pub fn is_scale_root(&self, midi: u8) -> bool {
        (midi % 12) == (self.root_pitch_class % 12)
    }
}

/// One generator row in `EnsembleStaveView`.
#[derive(Clone, Debug, PartialEq)]
pub struct StaveLaneView {
    pub node_id: NodeId,
    pub name: String,
    pub length_steps: u16,
    pub active_steps: Vec<u16>,
    pub selected: bool,
}

/// Section-level synchronized multi-generator Ensemble Phrase Stave.
#[derive(Clone, Debug, PartialEq)]
pub struct EnsembleStaveView {
    pub section_id: NodeId,
    pub section_name: String,
    pub cursor_step: u16,
    pub cursor_lane: usize,
    pub playhead_step: Option<f32>,
    pub lanes: Vec<StaveLaneView>,
}

/// Breakpoint handle in `CurveDrawerView`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePointView {
    pub index: usize,
    pub step_pos: f32,
    pub value: f32,
    pub shape: SegmentShape,
    pub selected: bool,
}

/// Semantic category of an analytical DSP/synth plot rendered in `dsp_plots.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DspPlotKind {
    Eq,
    Filter,
    Compressor,
    Limiter,
    Drive,
    LoFi,
    Delay,
    Reverb,
    Chorus,
    Vco,
    Resonator,
    Noise,
    Env,
    Lfo,
    Generic,
}

impl DspPlotKind {
    /// Authoritative `(x_param_index, y_param_index)` mapping for interactive 2D/1D DSP plot handles.
    ///
    /// For `Eq` (`0: HPF Hz`, `1: Low dB`, `2: Mid dB`, `3: Mid Freq Hz`, `4: Mid Q`, `5: High dB`):
    /// - Handle `0` (`HPF`): `(Some(0), None)` (horizontal `HPF Hz`)
    /// - Handle `1` (`Low Shelf`): `(None, Some(1))` (vertical `Low Gain dB`)
    /// - Handle `2` (`Mid Peak`): `(Some(3), Some(2))` (`Mid Freq Hz` on X, `Mid Gain dB` on Y)
    /// - Handle `3` (`High Shelf`): `(None, Some(5))` (vertical `High Gain dB`)
    #[inline]
    pub const fn drag_param_indices(
        self,
        handle_index: usize,
    ) -> Option<(Option<usize>, Option<usize>)> {
        match self {
            Self::Filter => Some((Some(1), Some(2))),
            Self::Eq => match handle_index {
                0 => Some((Some(0), None)),
                1 => Some((None, Some(1))),
                2 => Some((Some(3), Some(2))),
                3 => Some((None, Some(5))),
                _ => None,
            },
            Self::Drive => Some((Some(1), Some(5))),
            Self::Compressor => Some((Some(0), Some(1))),
            Self::Limiter => Some((Some(1), Some(0))),
            _ => Some((Some(0), Some(1))),
        }
    }
}

/// Analytical handle marker (band, cutoff, knee, mode, stage) inside [`DspPlotView`].
#[derive(Clone, Debug, PartialEq)]
pub struct DspHandleView {
    pub x_norm: f32,
    pub y_norm: f32,
    pub label: String,
    pub selected: bool,
}

/// Live-modulated parameter row inside [`DspPlotView`].
#[derive(Clone, Debug, PartialEq)]
pub struct DspParamRowView {
    pub tag: String,
    pub label: String,
    pub value_label: String,
    pub base_norm: f32,
    pub effective_norm: f32,
    pub default_norm: f32,
    pub bipolar: bool,
    pub modulated: bool,
    pub selected: bool,
}

/// Rich analytical studio visualizer payload for all DSP & synth nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct DspPlotView {
    pub kind: DspPlotKind,
    pub badge: &'static str,
    pub subtitle: String,
    pub x_axis_label: String,
    pub y_axis_label: String,
    pub reference_samples: Vec<[f32; 2]>,
    pub reference_label: Option<String>,
    pub handles: Vec<DspHandleView>,
    pub readouts: Vec<String>,
    pub params: Vec<DspParamRowView>,
    pub gr_db: f32,
    pub gr_hold_db: f32,
    pub show_gr_meter: bool,
    pub show_scope: bool,
    pub scope_label: String,
    pub level_norm: [f32; 2],
    pub level_hold_norm: [f32; 2],
    pub show_level_meter: bool,
}

/// Breakpoint & analytical `cadence_core::dsp::*` transfer curve drawer view.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveDrawerView {
    pub node_id: NodeId,
    pub title: String,
    pub length_steps: u16,
    pub domain_label: String,
    pub curve_samples: Vec<[f32; 2]>,
    pub live_waveform: Vec<f32>,
    pub audition_active: bool,
    pub points: Vec<CurvePointView>,
    pub selected_point: usize,
    pub dsp: Option<DspPlotView>,
}

/// Slice marker inside `WaveformDrawerView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceMarkerView {
    pub index: usize,
    pub frame: usize,
    pub label: Option<String>,
    pub selected: bool,
}

/// `Sampler` stereo waveform & slice editor drawer view.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveformDrawerView {
    pub node_id: NodeId,
    pub title: String,
    pub sample_label: Option<String>,
    pub sample_rate: u32,
    pub total_frames: usize,
    pub view_start: usize,
    pub view_end: usize,
    pub peaks: Vec<(f32, f32)>,
    pub overview_peaks: Vec<(f32, f32)>,
    pub ruler_ticks: Vec<(f32, String)>,
    pub sample_start: usize,
    pub sample_end: usize,
    pub loop_mode: SampleLoopMode,
    pub loop_start: usize,
    pub loop_end: usize,
    pub root_midi: u8,
    pub root_note_name: String,
    pub slices: Vec<SliceMarkerView>,
    pub playheads: Vec<usize>,
    pub input_active: bool,
    pub record_armed: bool,
    pub input_peak_norm: [f32; 2],
    pub input_waveform: Vec<f32>,
}

/// One outgoing `WirePayload::Events(EventRoute)` pad/zone route on a `NodeBody::Split`.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitZoneView {
    pub wire_id: WireId,
    pub target_node: NodeId,
    pub target_name: String,
    pub target_kind: String,
    pub low_midi: u8,
    pub high_midi: u8,
    pub key_range_label: String,
    pub low_vel: f32,
    pub high_vel: f32,
    pub vel_range_label: String,
    pub transpose: i8,
    pub transpose_label: Option<String>,
    pub choke_group: Option<u8>,
    pub muted: bool,
    pub activity: f32,
    pub selected: bool,
}

/// Adaptive zone/pad strip dock for `NodeBody::Split` (`o` on `Split`).
#[derive(Clone, Debug, PartialEq)]
pub struct SplitStripView {
    pub split_id: NodeId,
    pub title: String,
    pub zones: Vec<SplitZoneView>,
    pub selected_zone: usize,
}

/// One console bus strip inside `ConsoleStripView`.
#[derive(Clone, Debug, PartialEq)]
pub struct BusStripView {
    pub node_id: NodeId,
    pub name: String,
    pub role: BusRole,
    pub gain_norm: f32,
    pub gain_label: String,
    pub pan_norm: f32,
    pub width_norm: f32,
    pub muted: bool,
    pub solo: bool,
    pub selected: bool,
    pub input_peak: [f32; 2],
    pub input_peak_norm: [f32; 2],
    pub input_peak_hold_norm: [f32; 2],
    pub output_peak: [f32; 2],
    pub output_peak_norm: [f32; 2],
    pub peak_hold: [f32; 2],
    pub peak_hold_norm: [f32; 2],
    pub hot: bool,
    pub clipped: bool,
    pub gr_db: f32,
    pub gr_hold_db: f32,
}

/// Horizontal Console Meter/Fader Strip drawer view (`g -> b`).
#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleStripView {
    pub strips: Vec<BusStripView>,
    pub selected_bus: usize,
}

/// One macro performance card inside `MacroStripView`.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroStripItemView {
    pub node_id: NodeId,
    pub name: String,
    pub base_norm: f32,
    pub effective_norm: f32,
    pub default_norm: f32,
    pub bipolar: bool,
    pub modulated: bool,
    pub value_label: String,
    pub target_count: usize,
    pub target_summaries: Vec<String>,
    pub selected: bool,
}

/// Persistent multi-macro performance dock (`g -> m`).
#[derive(Clone, Debug, PartialEq)]
pub struct MacroStripView {
    pub macros: Vec<MacroStripItemView>,
    pub selected_macro: usize,
}

/// Docked in-context Leaf Drawer (`LeafDrawerView`).
#[derive(Clone, Debug, PartialEq)]
pub enum LeafDrawerView {
    PianoRoll(PianoRollView),
    EnsembleStave(EnsembleStaveView),
    Curve(CurveDrawerView),
    Waveform(WaveformDrawerView),
    SplitStrip(SplitStripView),
    ConsoleStrip(ConsoleStripView),
    MacroStrip(MacroStripView),
}

/// Translucent bottom Jam Performance Overlay (`JamHudView`).
#[derive(Clone, Debug, PartialEq)]
pub struct JamHudView {
    pub target_node: Option<NodeId>,
    pub target_name: String,
    pub target_is_split: bool,
    pub octave: i8,
    pub base_velocity: f32,
    pub accent_latch: bool,
    pub chord_latch: ChordVoicing,
    pub scale_label: String,
    pub white_key_labels: [String; 8],
    pub held_midi_notes: Vec<u8>,
    pub record_armed: bool,
}

/// One petal rendered on [`RadialHaloView`].
#[derive(Clone, Debug, PartialEq)]
pub struct RadialPetalView {
    pub tag: String,
    pub label: String,
    pub value_label: Option<String>,
    pub norm: Option<f32>,
    pub effective_norm: Option<f32>,
    pub default_norm: Option<f32>,
    pub bipolar: bool,
    pub is_sculpt: bool,
    pub is_selected: bool,
}

/// Spatial origin of a [`RadialHaloView`] overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialAnchor {
    /// Logical cluster-space coordinates `[x, y]` mapped through the cluster viewport transform.
    Cluster([f32; 2]),
    /// Centered inside the docked bottom Leaf Drawer pane.
    Drawer,
}

/// `{h, j, k, l}`-free Radial Halo overlay (`RadialHaloView`).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialHaloView {
    pub title: String,
    pub anchor: RadialAnchor,
    pub petals: Vec<RadialPetalView>,
    pub selected: usize,
    pub value_input: Option<String>,
}

/// Interactive row widget projection inside `SheetBodyView::TaggedForm`.
#[derive(Clone, Debug, PartialEq)]
pub enum FormControlView {
    Toggle(bool),
    SegmentedChoice {
        options: Vec<String>,
        selected: usize,
    },
    ContinuousBar {
        norm: f32,
        default_norm: f32,
        bipolar: bool,
    },
    PopupList {
        options: Vec<String>,
        selected: usize,
    },
    TextPath {
        text: String,
        editing: bool,
    },
    Trigger {
        action_label: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormRowView {
    pub tag: SafeTag,
    pub label: String,
    pub value_label: String,
    pub control: FormControlView,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterItemView {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SheetBodyView {
    TaggedForm {
        rows: Vec<FormRowView>,
        focused_row: usize,
        inline_edit: Option<String>,
    },
    FilterList {
        query: String,
        query_focused: bool,
        scope_tabs: Vec<String>,
        active_scope: usize,
        items: Vec<FilterItemView>,
        selected: usize,
        auto_audition: bool,
        show_audition_badge: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SamplePreviewCard {
    pub name: String,
    pub peaks: Vec<(f32, f32)>,
    pub sample_rate: u32,
    pub channels: u8,
    pub frames: usize,
    pub root_midi: u8,
    pub root_note_name: String,
    pub loop_mode: SampleLoopMode,
    pub slice_count: usize,
    pub auto_audition: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubgraphPreviewCard {
    pub name: String,
    pub category: String,
    pub node_labels: Vec<String>,
    pub wire_count: usize,
    pub group_count: usize,
    pub macro_pins: Vec<(SafeTag, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDiagCard {
    pub out_peak: [f32; 2],
    pub out_peak_norm: [f32; 2],
    pub out_peak_db: [String; 2],
    pub out_hot: [bool; 2],
    pub in_peak: [f32; 2],
    pub in_peak_norm: [f32; 2],
    pub in_peak_db: [String; 2],
    pub in_hot: [bool; 2],
    pub out_waveform: Vec<f32>,
    pub in_waveform: Vec<f32>,
    pub callback_ms: Option<f32>,
    pub round_trip_ms: Option<f32>,
    pub xruns: u64,
    pub status_label: String,
    pub input_status_label: String,
    pub format_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiMonitorCard {
    pub profile: String,
    pub in_port: Option<String>,
    pub out_port: Option<String>,
    pub encoder_mode: String,
    pub pickup: bool,
    pub recent_events: Vec<String>,
    pub bindings: Vec<(u64, String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemePreviewCard {
    pub theme: ThemeId,
    pub show_cpu: bool,
    pub top_bar_meter: TopBarMeterMode,
    pub top_bar_meter_label: String,
    pub default_bpm: f64,
    pub default_scale: String,
    pub sample_dirs_label: String,
    pub preset_dirs_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpDocCard {
    pub chord: String,
    pub scope: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeJournalCard {
    pub name: String,
    pub title: String,
    pub path: String,
    pub event_count: usize,
    pub start_step: u64,
    pub end_step: u64,
    pub duration_steps: u64,
    pub bars: u64,
    pub bpm_label: String,
    pub size_label: String,
    pub event_highlights: Vec<String>,
    pub empty_state: bool,
}

/// Right diagnostic & context preview pane (`45%` width) of [`SheetView`].
#[derive(Clone, Debug, PartialEq)]
pub enum SheetPreviewView {
    Waveform(SamplePreviewCard),
    SubgraphCard(SubgraphPreviewCard),
    AudioDiag(AudioDiagCard),
    MidiMonitor(MidiMonitorCard),
    ThemePreview(ThemePreviewCard),
    HelpDoc(HelpDocCard),
    TakeJournal(TakeJournalCard),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetTabView {
    pub index: usize,
    pub label: String,
    pub active: bool,
}

/// Composable Dual-Pane Floating `Sheet` view (`SheetView`).
#[derive(Clone, Debug, PartialEq)]
pub struct SheetView {
    pub group_id: Option<GroupId>,
    pub title: String,
    pub layout: SheetLayout,
    pub live_preview: bool,
    pub tabs: Vec<SheetTabView>,
    pub body: SheetBodyView,
    pub preview: SheetPreviewView,
}
