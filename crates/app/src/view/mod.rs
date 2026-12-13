//! Frontend-neutral semantic view model (`FrameView`).
//!
//! `App::frame_view` projects the entire live session and `AudioSnapshot` into
//! pure structured data with smooth sub-step coordinates, zoom factors, live
//! waveforms/meters, and modal overlays. Both `cadence-gui` and pure tests read
//! this layer directly without touching `App` internals or `model::Project`.
mod arrange;
mod bank;
mod composition;
pub mod effect;
mod graph;
mod instrument;
mod interaction;
pub use crate::workspace::WHEEL_ZOOM_BASE_FACTOR;
pub use interaction::{InteractionView, TimelineStamp};
pub(crate) mod live_params;
mod macros;
mod midi;
mod mixer;
mod orbit;
mod overlays;
mod pattern;
pub(crate) use pattern::resolve_notes_pitch_range;
mod sample;
mod take;
mod text;
pub use text::{for_each_wrapped_mono_line, InspectionViewport};
#[cfg(test)]
mod tests;

/// A playable lane and its Sound Rack as seen from the score or a material occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundDestination {
    pub lane: cadence_core::material::Id,
    pub rack: cadence_core::material::Id,
    pub name: String,
}

impl SoundDestination {
    fn for_lane(
        project: &cadence_core::material::Project,
        lane: cadence_core::material::Id,
    ) -> Option<Self> {
        let rack = project.lane(lane)?.rack;
        let name = project.voice_rack(rack)?.name.clone();
        Some(Self { lane, rack, name })
    }
}

pub use crate::workspace::ListZoom;
pub use crate::{DevicesTab, MixerSlot, RackChainFocus, RackTab};
pub use arrange::{
    compute_placement_density_bins, ArrangeBarView, ArrangeDeckView, ArrangeEvalNote,
    ArrangeEvaluatedView, ArrangeLaneRow, ArrangeMark, ArrangeOverrideRow, ArrangePlacementBlock,
    FormSectionCardView, PlacementDensityBins, ScoreCompareOverlay, ScoreInlineBarKind,
    ScoreInlineBarView, SectionBand, SectionConductorBadge, SectionConductorBadgeKind,
    PLACEMENT_DENSITY_BINS,
};
pub use bank::{
    BankCapacity, BankDeckView, BankLaneGroup, BankLaunchEntry, BankLaunchStatus, BankPatternItem,
    BankSectionItem, BankViewportContext,
};
pub use cadence_core::config::{
    FontFamily, ThemeId, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN,
};
pub use cadence_core::domain::{NoteGate, Velocity};
pub use cadence_core::dsp::{
    CHANNEL_GAIN_UNITY_NORM, METER_GRATICULE_DB, METER_GRATICULE_NORMS, METER_MAX_DB, METER_MIN_DB,
    METER_SCALE_MARKS, METER_ZERO_DB_NORM,
};
pub use cadence_core::follow::FollowMode;
pub use cadence_core::macros::MAX_PROJECT_MACROS;
pub use cadence_core::material::{PhaseMode, ValueUnit};
pub use cadence_core::mixer::{
    DelayMode, DriveMode, EffectParam, OutParam, RackModKindTag, RackModTarget, RackRef, RackRole,
};
pub use cadence_core::music::{
    midi_note_str, midi_note_str_in_key, NeoRiemannianOp, MIDI_NOTE_NAMES, MIDI_NOTE_NAMES_FLAT,
    MIDI_NOTE_NAMES_SHARP,
};
pub use cadence_core::params::ParamTargetKind;
pub use cadence_core::params::{NodeParam, ParamRef};
pub use cadence_core::playback::PlaybackUse;
pub use cadence_core::rack::{ModuleKindTag, ModuleParam, SampleLoopMode};
pub use cadence_core::runtime::{
    AudioInputMode, AudioInputStatus, AudioSnapshot, AudioStreamStatus, CapturePhase,
    InputMonitorMode, MidiInputEvent, MidiMessage,
};
pub use composition::{
    CompositionColumn, CompositionDeckView, CompositionEdge, CompositionEdgeKind, CompositionNode,
    CompositionTarget, InlineChainPill,
};
pub use effect::{DelayTapView, EffectDeckView, EffectVisualView, FilterEnvVisual};
pub(crate) use graph::GraphCable;
pub use graph::{GraphColumn, GraphDeckView, GraphEdge, GraphEdgeKind, GraphNode, GraphTarget};
pub(crate) use instrument::rack_quick_fallback_params;
pub use instrument::{
    patchbay_input_port_y, BusRackView, ControlDriverPillKind, ControlPodView, ControlView,
    ModuleVisualView, OutputDeckView, PatchbayCableKind, PatchbayCableView, PatchbayColumnView,
    PatchbayDeckView, PatchbayNodeView, RackInsertCardView, RackLensView, RackLensVisualView,
    RackModCardView, RackModLinkView, RackModulePillView, RackQuickCableView, RackQuickCardView,
    RackZoneSourceKind, RackZoneView, VoiceRackView,
};
pub use macros::{macro_window_start, MacroBindingView, MacroSlotView, MacrosDeckView};
pub use midi::{
    AudioActionTone, AudioDeckRowView, AudioDeckView, AudioDeviceSummary, AudioInputView,
    AudioInspectorGroup, MidiDeckView, MidiDeviceRowKind, MidiDeviceRowView, MidiMacroTileView,
    MidiMappingRowView, MidiPadTileView,
};
pub use mixer::{
    mixer_bank_scroll_window, mixer_detail_scroll_window, visible_gain_reduction_db, MixerCapacity,
    MixerDeckView, MixerRackView, MixerRole,
};
pub use orbit::{ConductorOrbitRing, ConductorOrbitView, OrbitNoteDot};
pub use overlays::{
    FileHubBadgeTone, FileHubRowView, FileHubView, FocusedEntityAnchor, HelpEntry, HelpTab,
    HelpView, OverlayButtonTone, OverlayButtonView, OverlayView, RadialAnchor, RadialHaloView,
    RadialPetalKindView, RadialPetalView, SettingsRowView, SettingsView,
};
pub use pattern::{
    ComposeContinuationView, ComposePetalView, GhostNoteView, MaterialMonitorStripView,
    MaterialPatchbayCableView, MaterialPatchbayNodeView, MaterialPatchbayPortView,
    MaterialPatchbayView, MaterialRackView, MaterialSideInputPillView, MaterialStageChipView,
    MaterialStreamKind, MaterialTraceStageView, PatternConsumerChip, PatternContentView,
    PatternDeckView, PatternNoteStep, PatternPlayhead, PatternRhythmStep, PatternSourceChip,
    PatternVoiceView, SourcePreviewKind, SubStepNoteView, TransformControlView, TransformStageView,
    TransformUpstreamPreview,
};
pub use sample::{SampleDeckView, SampleRecordMonitorView, SampleSliceView};
pub(crate) use take::{take_description, take_length};
pub use take::{TakeBarSummary, TakeDeckView, TakeEventMarker};

/// Shared safe sample rate for visual frequency/time response curves (`>= 8 kHz`, fallback 48 kHz).
#[inline]
pub(crate) fn effective_visual_sr(sample_rate: u32) -> f64 {
    if sample_rate < 8_000 {
        48_000.0
    } else {
        cadence_core::dsp::sanitize_sample_rate(f64::from(sample_rate))
    }
}

/// Shared Nyquist-safe high frequency bound (`2 kHz..=20 kHz`) for Bode/EQ/filter visual curves.
#[inline]
pub(crate) fn visual_freq_high_hz(sr: f64) -> f32 {
    let sr = cadence_core::dsp::sanitize_sample_rate(sr);
    (sr * cadence_core::dsp::NYQUIST_SAFE_RATIO).clamp(2_000.0, 20_000.0) as f32
}

/// Semantic UI modality driving deck border / halo shader styling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiModeKind {
    Normal,
    Compose,
    Jam,
    Overlay,
}

/// Semantic accent tone for the footer mode pill so `cadence-gui` never matches mode strings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChromeModeBadgeTone {
    #[default]
    Focus,
    Edit,
    Jam,
    Stage,
    ValueEntry,
    CommandModal,
}

/// Fixed 6-character placeholder aligned with `format_db_fixed` before levels are observed.
pub const UNOBSERVED_DB_FIXED: &str = "    --";

/// Pre-normalized `[0.0, 1.0]` calibrated `-60..+6 dBFS` stereo meter state for `FrameView`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StereoMeterNorms {
    pub peak_norm: [f32; 2],
    pub rms_norm: Option<[f32; 2]>,
    pub hold_norm: Option<[f32; 2]>,
    pub input_norm: Option<[f32; 2]>,
    pub input_hold_norm: Option<[f32; 2]>,
    pub correlation: Option<f32>,
}

impl StereoMeterNorms {
    #[inline]
    pub fn from_peaks(peaks: [f32; 2]) -> Self {
        use cadence_core::dsp::lin_to_meter_norm;
        Self {
            peak_norm: [lin_to_meter_norm(peaks[0]), lin_to_meter_norm(peaks[1])],
            ..Self::default()
        }
    }

    #[inline]
    pub fn from_peaks_and_holds(peaks: [f32; 2], holds: [f32; 2]) -> Self {
        use cadence_core::dsp::lin_to_meter_norm;
        Self {
            peak_norm: [lin_to_meter_norm(peaks[0]), lin_to_meter_norm(peaks[1])],
            hold_norm: Some([lin_to_meter_norm(holds[0]), lin_to_meter_norm(holds[1])]),
            ..Self::default()
        }
    }

    #[inline]
    pub fn from_rack_meter(m: &cadence_core::runtime::RackMeter) -> Self {
        use cadence_core::dsp::lin_to_meter_norm;
        let corr = if m.stereo_correlation.is_finite() {
            m.stereo_correlation.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        Self {
            peak_norm: [
                lin_to_meter_norm(m.output_peak[0]),
                lin_to_meter_norm(m.output_peak[1]),
            ],
            rms_norm: Some([
                lin_to_meter_norm(m.output_rms[0]),
                lin_to_meter_norm(m.output_rms[1]),
            ]),
            hold_norm: Some([
                lin_to_meter_norm(m.output_peak_hold[0]),
                lin_to_meter_norm(m.output_peak_hold[1]),
            ]),
            input_norm: Some([
                lin_to_meter_norm(m.input_peak[0]),
                lin_to_meter_norm(m.input_peak[1]),
            ]),
            input_hold_norm: Some([
                lin_to_meter_norm(m.input_peak_hold[0]),
                lin_to_meter_norm(m.input_peak_hold[1]),
            ]),
            correlation: Some(corr),
        }
    }
}

/// Pre-normalized logarithmic `[20 Hz .. high_hz]` axis ticks and upper label for frequency response plots.
#[derive(Clone, Debug, PartialEq)]
pub struct FreqAxisView {
    pub high_hz: f32,
    /// `(norm_x, is_major)` for `[50, 100, 500, 1_000, 5_000, 10_000]` Hz (`None` when `>= high_hz * 0.96`).
    pub grid_lines: [Option<(f32, bool)>; 6],
    pub norm_100: f32,
    pub norm_1k: f32,
    pub norm_10k: f32,
    pub right_label: String,
}

impl FreqAxisView {
    pub fn for_high_hz(freq_high_hz: f32) -> Self {
        use cadence_core::dsp::log_to_norm;
        let high_hz = freq_high_hz.clamp(2_000.0, 48_000.0);
        let grid_freqs = [50.0_f32, 100.0, 500.0, 1_000.0, 5_000.0, 10_000.0];
        let mut grid_lines = [None; 6];
        for (slot, hz) in grid_lines.iter_mut().zip(grid_freqs) {
            if hz < high_hz * 0.96 {
                let major = hz == 100.0 || hz == 1_000.0 || hz == 10_000.0;
                *slot = Some((log_to_norm(hz, 20.0, high_hz), major));
            }
        }
        let khz = high_hz / 1_000.0;
        let right_label = if (khz - khz.round()).abs() < 0.05 {
            format!("{:.0}k", khz.round())
        } else {
            format!("{khz:.1}k")
        };
        Self {
            high_hz,
            grid_lines,
            norm_100: log_to_norm(100.0, 20.0, high_hz),
            norm_1k: log_to_norm(1_000.0, 20.0, high_hz),
            norm_10k: log_to_norm(10_000.0, 20.0, high_hz),
            right_label,
        }
    }
}

use crate::layout::{DeckKind, Target, Tile, TileId, TileNode, WorkspacePreset};
use crate::{LANE_KEYS, SECTION_KEYS};
use cadence_core::live::Change;
use cadence_core::music::{scale_label, EndRule};

/// Vertical, pitch-scroll, decoupled viewport pan, and graph zoom factors for scalable decks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckZoomView {
    pub pattern_v: f32,
    pub pattern_pitch_scroll: isize,
    pub sample_v: f32,
    pub take_bar_scroll: Option<usize>,
    pub devices_scroll: Option<usize>,
}

/// Complete semantic snapshot of one Cadence frame.
#[derive(Clone, Debug)]
pub struct FrameView {
    pub interaction: InteractionView,
    pub chrome: ChromeView,
    pub tile_tree: TileNode,
    pub active_preset: Option<WorkspacePreset>,
    pub zoomed: bool,
    pub focused: TileId,
    pub deck_zoom: DeckZoomView,
    pub decks: Vec<DeckSlot>,
    pub jam_hud: Option<JamHudView>,
    pub lane_layer: Option<LaneLayerView>,
    pub overlay: Option<OverlayView>,
    pub overlay_stamp: Option<crate::pointer::OverlayStamp>,
}

/// One key of the live Jam keyboard, projected from `keyboard::NOTE_KEYS` & `midi_note`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JamKeyView {
    pub key: char,
    pub midi: u8,
    pub is_black: bool,
    pub held: bool,
}

/// One lane pill in the live Jam HUD, preserving its actual project lane index for color parity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JamLaneView {
    pub key: char,
    pub name: String,
    pub lane_index: usize,
    pub focused: bool,
    pub overriding: bool,
    pub muted: bool,
    pub solo: bool,
}

/// Live floating Jam keyboard HUD drawer (rendered only while in Jam mode).
#[derive(Clone, Debug)]
pub struct JamHudView {
    pub rack_name: String,
    pub octave: i8,
    pub bank: usize,
    pub bank_count: usize,
    pub keys: Vec<JamKeyView>,
    pub sections: Vec<(char, String, bool, bool)>,
    pub lanes: Vec<JamLaneView>,
}

/// Floating lane-layer HUD card shown after pressing `Alt+q..p` or Jam `q..p`.
#[derive(Clone, Debug)]
pub struct LaneLayerView {
    pub lane_name: String,
    pub lane_index: usize,
    pub key_char: char,
    pub overriding: bool,
    pub launches: Vec<(usize, String, bool, bool)>,
}

/// Top transport bar, trail, mode/hints bar, and status line.
#[derive(Clone, Debug)]
pub struct ChromeView {
    pub theme: cadence_core::config::ThemeId,
    pub font_family: cadence_core::config::FontFamily,
    pub ui_scale: f32,
    pub title: String,
    pub dirty: bool,
    pub audio_status: String,
    pub audio_device: AudioDeviceSummary,
    pub audio_health: cadence_core::runtime::AudioHealth,
    pub ready: bool,
    pub follow_mode: FollowMode,
    pub source_label: &'static str,
    pub section_name: Option<String>,
    pub playing: bool,
    pub bpm: f64,
    pub time_signature: String,
    pub song_step: u64,
    pub song_step_smooth: Option<f64>,
    pub bar: u64,
    pub beat: u64,
    pub substep: u64,
    pub root_note: String,
    pub scale_name: &'static str,
    /// What every lane inherits from the song, such as `follows Harmony · swing 18%`.
    pub song_context: Option<String>,
    pub loop_label: String,
    pub live_timing_label: String,
    pub live_timing_cycle: bool,
    pub live_edits_on_launch: bool,
    pub override_count: usize,
    pub pending_count: usize,
    pub staged_count: Option<usize>,
    pub end_rule_label: Option<&'static str>,
    pub take_armed: bool,
    pub take_recording: Option<usize>,
    pub take_capped: bool,
    pub recording_phase: cadence_core::runtime::CapturePhase,
    pub recording_badge: Option<String>,
    pub audition_badge: Option<String>,
    pub input_active: bool,
    pub input_monitoring: bool,
    pub input_peak: [f32; 2],
    pub input_meter: StereoMeterNorms,
    pub input_clipped: bool,
    pub from_here: bool,
    pub jam_active: bool,
    pub midi_port: Option<String>,
    pub midi_out_port: Option<String>,
    pub midi_learning: bool,
    pub midi_recording: bool,
    pub midi_cc_last_recorded: Option<String>,
    pub midi_last: Option<String>,
    pub active_macro_count: usize,
    pub active_macro_automated: usize,
    /// How many driven parameters have a live value heard in place of their curve.
    pub live_values: usize,
    pub output_observed: bool,
    pub show_compact_meter: bool,
    pub peak_left: f32,
    pub peak_right: f32,
    pub master_meter: StereoMeterNorms,
    pub master_peak_db: String,
    pub master_peak_left_db: String,
    pub master_peak_right_db: String,
    pub master_clipped: bool,
    pub master_hot: bool,
    pub mode_name: &'static str,
    pub mode_kind: UiModeKind,
    pub mode_badge_tone: ChromeModeBadgeTone,
    pub selection_label: String,
    pub search_line: Option<String>,
    pub status: String,
    pub status_alert: bool,
    pub trail: Vec<String>,
}

/// One visible tiled lens placed in the BSP workspace layout.
#[derive(Clone, Debug)]
pub struct DeckSlot {
    pub(crate) lens_source: Option<crate::pointer::LensSource>,
    pub id: TileId,
    pub kind: DeckKind,
    pub pinned: bool,
    pub focused: bool,
    pub show_form: bool,
    pub pattern_v_zoom: f32,
    pub pattern_pitch_scroll: isize,
    pub title: String,
    pub view: DeckView,
}

/// Semantic contents of one deck.
#[derive(Clone, Debug)]
pub enum DeckView {
    Arrange(ArrangeDeckView),
    Pattern(PatternDeckView),
    Orbit(Box<ConductorOrbitView>),
    Sample(SampleDeckView),
    Bank(BankDeckView),
    Mixer(MixerDeckView),
    Take(TakeDeckView),
    Graph(GraphDeckView),
    Composition(CompositionDeckView),
    Midi(MidiDeckView),
    Macros(MacrosDeckView),
    Rack(Box<RackLensView>),
    Effect(EffectDeckView),
    Output(OutputDeckView),
}

impl DeckView {
    /// The trail identifies the lens and object. This second readout describes
    /// the current selection within that object, using the lens's own projection.
    fn selection_label(&self) -> String {
        match self {
            Self::Arrange(score) => score
                .lanes
                .iter()
                .find(|l| Some(l.id) == score.selected_lane)
                .map(|l| {
                    l.placements
                        .iter()
                        .find(|p| {
                            (p.start_step..p.start_step.saturating_add(p.length_steps))
                                .contains(&score.cursor_step)
                        })
                        .map_or_else(
                            || l.name.clone(),
                            |p| format!("{} · {}", l.name, p.node_name),
                        )
                })
                .unwrap_or_default(),
            Self::Pattern(p) => {
                if p.empty {
                    return String::new();
                }
                let scope = &p.scope_label;
                if p.selected_notes.len() > 1 {
                    format!("{} notes selected · {scope}", p.selected_notes.len())
                } else {
                    format!(
                        "{} · {scope} · Step {}/{}",
                        p.kind_label,
                        p.cursor + 1,
                        p.period
                    )
                }
            }
            Self::Rack(r) => r.controls.get(r.control_cursor).map_or_else(
                || r.output_label.clone(),
                |ctrl| format!("{} · {}", ctrl.label, ctrl.display),
            ),
            Self::Effect(fx) => format!("{} · {}", fx.rack_name, fx.kind_label),
            Self::Mixer(m) => m
                .racks
                .get(m.selected_index)
                .map(|r| format!("{} → {} · {}", r.name, r.route_name, r.gain_db))
                .unwrap_or_default(),
            Self::Composition(graph) => graph.selected_summary.clone(),
            Self::Graph(graph) => graph.selected_summary.clone(),
            Self::Bank(b) => format!(
                "{} materials · {} lanes · {} sections",
                b.patterns.len(),
                b.lanes.len(),
                b.sections.len()
            ),
            Self::Macros(m) => format!("{} active · {} bindings", m.active_count, m.total_bindings),
            Self::Sample(s) => s.sample_name.clone(),
            Self::Take(t) if !t.empty => t.position_label(),
            Self::Take(_) | Self::Output(_) => String::new(),
            Self::Midi(d) => match d.active_tab {
                DevicesTab::Audio => "Audio".to_owned(),
                DevicesTab::Midi => d.profile_name.clone(),
            },
            Self::Orbit(o) => o.header.clone(),
        }
    }
}

pub(crate) fn output_observed(snapshot: &AudioSnapshot) -> bool {
    snapshot.sample_rate != 0 || !snapshot.waveform.is_empty() || !snapshot.rack_meters.is_empty()
}

pub(crate) fn format_db(peak: f32) -> String {
    cadence_core::dsp::format_db_value(peak)
}

pub(crate) fn loop_label(
    region: Option<(u32, u32)>,
    end_rule: EndRule,
    bar_map: &cadence_core::material::BarMap,
) -> String {
    match region {
        None => match end_rule {
            EndRule::Loop => "loop song".into(),
            EndRule::Stop | EndRule::Continue => "no loop".into(),
        },
        Some((start_step, end_step)) => {
            let start_span = bar_map.bar_at_step(u64::from(start_step));
            let end_bar = bar_map.bars_covering(u64::from(end_step));
            let aligned_start = u64::from(start_step) == start_span.start_step;
            let aligned_end = u64::from(end_step) == bar_map.bar_start(end_bar);
            if aligned_start && aligned_end && end_bar > start_span.bar {
                format!("loop B{:02}–{:02}", start_span.bar + 1, end_bar)
            } else {
                format!("loop s{}–{}", start_step + 1, end_step)
            }
        }
    }
}

/// Inputs to measuring a visible lens at the window's current scale.
pub enum PaneContent {
    Mixer {
        zoom: ListZoom,
        strips: usize,
    },
    Macros {
        zoom: ListZoom,
        bindings: usize,
    },
    Bank {
        context: BankViewportContext,
        sections: Vec<BankSectionItem>,
        jam: bool,
    },
}

/// Visible list capacities returned by the renderer.
pub enum PaneCapacity {
    Mixer(MixerCapacity),
    Macros { slots: usize, bindings: usize },
    Bank(BankCapacity),
}

/// One read-only projection binds every lens to the same transport observation.
pub struct FrameProjection<'frame> {
    playback: &'frame crate::Playback,
    hardware: &'frame crate::Hardware,
    midi: crate::midi::Surface<'frame>,
    feedback: &'frame crate::feedback::Feedback,
    config_path: String,
    ready: bool,
    focused_lane: Option<crate::Id>,
    jam_rack: Option<crate::Id>,
    bindings: crate::Bindings,
    commands: crate::commands::CommandView<'frame>,
    menu: crate::radial::Menu<'frame>,
    mode_tone: ChromeModeBadgeTone,
    jam: bool,
    parameters: crate::param_ops::Parameters<'frame>,
    bank: crate::commands::performance::PerformanceBank<'frame>,
    workspace: &'frame crate::workspace::Workspace,
    overlays: &'frame crate::state::OverlayStack,
    input: &'frame crate::input::Input,
    assets: &'frame crate::AssetCatalogs,
    capture: &'frame crate::CaptureSession,
    config: &'frame cadence_core::config::UserConfig,
    snapshot: &'frame AudioSnapshot,
    query_time: f64,
}

impl crate::layout::Deck {
    pub(crate) fn label(&self, project: &crate::Project) -> String {
        use crate::layout::Target;
        let name = match self.target {
            Target::Song => None,
            Target::Node(id) => project.node(id).map(crate::Node::display_name),
            Target::Orbit(id) => id.and_then(|id| {
                let section = project.instance(id).map_or(id, |visit| visit.section);
                project.section(section).map(|section| section.name.clone())
            }),
            Target::Sample { rack, zone, .. } => project.rack(rack).map(|rack| {
                if let Some(patch) = rack.voice_patch().filter(|p| p.zones.len() > 1) {
                    let zone = patch.zone(zone).map_or("Zone", |z| z.name.as_str());
                    format!("{} · {zone}", rack.name)
                } else {
                    rack.name.clone()
                }
            }),
            Target::Rack(rack) => project.rack_name(rack).map(str::to_owned),
            Target::Effect(id) => project.device(id).map(|(_, device)| device.name.clone()),
        };
        let kind = self.kind.label();
        name.map_or_else(|| kind.to_owned(), |name| format!("{kind} {name}"))
    }
}

impl<'frame> FrameProjection<'frame> {
    fn controls(&self) -> crate::Controls<'frame> {
        crate::Controls::new(
            self.workspace,
            self.parameters,
            self.playback.document().flags(),
        )
    }

    pub(crate) fn new(
        playback: &'frame crate::Playback,
        editor: &'frame crate::Editor,
        hardware: &'frame crate::Hardware,
        assets: &'frame crate::AssetCatalogs,
        snapshot: &'frame AudioSnapshot,
        feedback: &'frame crate::feedback::Feedback,
        config_path: String,
    ) -> Self {
        let workspace = editor.workspace();
        let query_time = playback.live_query_time(snapshot, workspace.arrange().step);
        let bindings = editor.bindings(playback.document().project(), hardware.capture());
        let mode = bindings.ui_mode(editor.overlays());
        let parameters = crate::param_ops::Parameters::new(
            playback.document().project(),
            playback.performance(),
            assets,
            query_time,
        );
        Self {
            playback,
            hardware,
            midi: crate::midi::Surface::new(editor, playback, hardware, parameters),
            feedback,
            config_path,
            ready: assets.ready(playback.document().compiled()),
            focused_lane: editor.focused_lane(),
            jam_rack: editor
                .is_jam()
                .then(|| editor.jam_rack(playback.document().project()))
                .flatten(),
            bindings,
            commands: crate::commands::CommandView::new(editor, playback, hardware, assets),
            menu: crate::radial::Menu::new(playback, editor, parameters, hardware.capture()),
            mode_tone: editor.mode_badge_tone(mode),
            jam: editor.is_jam(),
            bank: crate::commands::performance::PerformanceBank::new(
                playback.document().project(),
                editor.input(),
            ),
            parameters,
            workspace,
            overlays: editor.overlays(),
            input: editor.input(),
            assets,
            capture: hardware.capture(),
            config: hardware.config(),
            snapshot,
            query_time,
        }
    }
}

impl crate::Playback {
    /// Observed song step at `snapshot` (`snapshot.absolute_step` during solo audition,
    /// otherwise `self.song_position(self.observed_transport_step(snapshot))`).
    pub fn observed_song_step(&self, snapshot: &AudioSnapshot) -> u64 {
        if self.is_solo_auditioning() {
            snapshot.absolute_step
        } else {
            self.song_position(self.observed_transport_step(snapshot))
        }
    }

    /// Active heard tempo (BPM) at `snapshot`, honoring section overrides and live values
    /// without building a full `FrameView`.
    pub fn active_bpm(&self, snapshot: &AudioSnapshot) -> f64 {
        let song_step = self.observed_song_step(snapshot);
        self.document()
            .project()
            .tempo_at(song_step, self.performance().live_values())
    }

    /// Active heard time signature label at `snapshot`, honoring section overrides
    /// without building a full `FrameView`.
    pub fn active_time_signature_label(&self, snapshot: &AudioSnapshot) -> String {
        let song_step = self.observed_song_step(snapshot);
        self.document()
            .project()
            .time_signature_at(song_step)
            .label()
    }
}

impl crate::Bindings {
    fn ui_mode(self, overlays: &crate::state::OverlayStack) -> UiModeKind {
        use crate::input::responder::ResponderId;
        match self.responder() {
            ResponderId::Jam => UiModeKind::Jam,
            ResponderId::Radial
                if overlays.radial().and_then(|r| r.leader())
                    == Some(crate::RadialLeader::Stage) =>
            {
                UiModeKind::Jam
            }
            ResponderId::ActiveDeck if self.composing() => UiModeKind::Compose,
            ResponderId::ActiveDeck => UiModeKind::Normal,
            _ => UiModeKind::Overlay,
        }
    }
}
impl FrameProjection<'_> {
    pub(crate) fn build(&self, audio_status: &str) -> FrameView {
        let snapshot = self.snapshot;
        let layout = self.workspace.layout();
        let focused_id = layout.focus();
        let mut decks = Vec::new();
        for tile in layout.tiles() {
            let focused = tile.id == focused_id;
            let title = tile.deck.label(self.playback.document().project());
            let view = self.build_deck_view(tile, focused);
            let pattern_v_zoom = crate::state::sanitize_zoom(
                tile.deck.state.pattern_v_zoom(),
                crate::state::PATTERN_V_ZOOM_MIN,
                crate::state::PATTERN_V_ZOOM_MAX,
            );
            let pattern_pitch_scroll = tile.deck.state.pattern_pitch_scroll;
            decks.push(DeckSlot {
                lens_source: crate::pointer::LensSource::project(
                    self.playback.document(),
                    self.assets,
                    tile.id,
                    &view,
                ),
                id: tile.id,
                kind: tile.deck.kind,
                pinned: tile.pinned,
                focused,
                show_form: tile.show_form,
                pattern_v_zoom,
                pattern_pitch_scroll,
                title,
                view,
            });
        }
        let selection_label = decks
            .iter()
            .find(|d| d.focused)
            .map(|d| d.view.selection_label())
            .unwrap_or_default();
        let chrome = self.build_chrome_view(audio_status, selection_label);
        let jam_hud = self.jam.then(|| self.build_jam_hud());
        let lane_layer = self.build_lane_layer_hud();
        let overlay = self.build_overlay_view(snapshot);
        let active_pat = self.workspace.pattern_state();
        let deck_zoom = DeckZoomView {
            pattern_v: crate::state::sanitize_zoom(
                active_pat.pattern_v_zoom(),
                crate::state::PATTERN_V_ZOOM_MIN,
                crate::state::PATTERN_V_ZOOM_MAX,
            ),
            pattern_pitch_scroll: active_pat.pattern_pitch_scroll,
            sample_v: self.workspace.sample().v_zoom(),
            take_bar_scroll: self.playback.takes().bar_scroll_offset(),
            devices_scroll: match self.capture.devices().tab {
                crate::DevicesTab::Audio => self.capture.devices().scroll_offset,
                crate::DevicesTab::Midi => self.capture.midi().scroll_offset(),
            },
        };
        FrameView {
            interaction: self.interaction_view(&decks),
            chrome,
            tile_tree: layout.root().clone(),
            active_preset: layout.active_preset(),
            zoomed: layout.zoomed(),
            focused: focused_id,
            deck_zoom,
            decks,
            jam_hud,
            lane_layer,
            overlay,
            overlay_stamp: self.overlays.stamp(
                self.playback.document(),
                self.assets,
                self.config,
                self.workspace.arrange().event,
            ),
        }
    }

    fn build_jam_hud(&self) -> JamHudView {
        let project = self.playback.document().project();
        let bank_count = self.bank.count();
        let bank = self.bank.index();
        let heard_section = self
            .playback
            .document()
            .section_heard_at(self.playback.song_step_heard());
        let queued_section = self
            .playback
            .performance()
            .pending()
            .iter()
            .find_map(|p| match p.change {
                Change::Timeline { segment } => Some(segment.song),
                _ => None,
            })
            .and_then(|start| self.playback.document().section_starting_at(start));
        let sections = self
            .bank
            .sections()
            .enumerate()
            .filter_map(|(i, id)| {
                let s = project.section(id)?;
                Some((
                    SECTION_KEYS[i],
                    s.name.clone(),
                    heard_section == Some(id),
                    queued_section == Some(id),
                ))
            })
            .collect();
        let focused = self.focused_lane;
        let lanes = self
            .bank
            .lanes()
            .enumerate()
            .filter_map(|(i, id)| {
                let lane_index = project.lanes.iter().position(|l| l.id == id)?;
                let lane = &project.lanes[lane_index];
                Some(JamLaneView {
                    key: LANE_KEYS[i],
                    name: lane.name.clone(),
                    lane_index,
                    focused: focused == Some(id),
                    overriding: self.playback.performance().lane_state(id).is_some(),
                    muted: self.playback.document().flags().lane_muted(id),
                    solo: self.playback.document().flags().lane_solo(id),
                })
            })
            .collect();
        let octave = self.input.octave();
        let held = self.capture.held_pitches();
        let keys = crate::input::NOTE_KEYS
            .iter()
            .enumerate()
            .map(|(semi, &key)| {
                let midi = crate::input::midi_note(octave, semi as i16);
                JamKeyView {
                    key,
                    midi,
                    is_black: matches!(semi % 12, 1 | 3 | 6 | 8 | 10),
                    held: held.contains(&midi),
                }
            })
            .collect();
        let rack_name = self
            .jam_rack
            .and_then(|id| self.playback.document().project().rack(id))
            .map_or_else(|| "Preview Rack".into(), |r| r.name.clone());
        JamHudView {
            rack_name,
            octave,
            bank,
            bank_count,
            keys,
            sections,
            lanes,
        }
    }

    fn build_lane_layer_hud(&self) -> Option<LaneLayerView> {
        let lane_id = self.input.lane_layer()?;
        let lane = self.playback.document().project().lane(lane_id)?;
        let lane_index = self.bank.lanes().position(|id| id == lane_id).unwrap_or(0);
        let key_char = LANE_KEYS.get(lane_index).copied().unwrap_or('q');
        let active_ov = self
            .playback
            .performance()
            .lane_state(lane_id)
            .map(|s| s.entry.node);
        let heard = self.playback.song_step_heard();
        let arranged = self
            .playback
            .document()
            .project()
            .sheets()
            .at(lane_id, heard)
            .and_then(|played| played.as_play())
            .map(|p| p.node);
        let parts = lane
            .launch
            .iter()
            .enumerate()
            .take(9)
            .map(|(i, entry)| {
                let name = self
                    .playback
                    .document()
                    .project()
                    .node(entry.node)
                    .map_or_else(|| "?".into(), cadence_core::material::Node::display_name);
                let is_ov = active_ov == Some(entry.node);
                let is_active = is_ov || (active_ov.is_none() && arranged == Some(entry.node));
                (i + 1, name, is_active, is_ov)
            })
            .collect();
        Some(LaneLayerView {
            lane_name: lane.name.clone(),
            lane_index,
            key_char,
            overriding: active_ov.is_some(),
            launches: parts,
        })
    }

    fn build_chrome_view(&self, audio_status: &str, selection_label: String) -> ChromeView {
        let snapshot = self.snapshot;
        let source_label = match self.playback.performance().audition {
            Some(aud) if aud.solo => "PATTERN AUDITION",
            Some(_) if self.playback.playing_loop().is_some() => "LOOP · AUDITION",
            Some(_) => "SONG · AUDITION",
            None if self.playback.playing_loop().is_some() => "LOOP",
            None => "SONG",
        };
        let song_step = self.playback.observed_song_step(snapshot);
        // The transport has one clock. The inspected occurrence belongs
        // to its lens even when it is ahead of a parked playhead.
        let section_name = if self.playback.is_solo_auditioning() {
            None
        } else {
            self.playback
                .document()
                .project()
                .instance_at(song_step)
                .and_then(|(visit, _)| self.playback.document().visit_label(visit.id))
        };
        let observed = output_observed(snapshot);
        let peak = cadence_core::dsp::sanitize_sample(snapshot.peak_left)
            .max(cadence_core::dsp::sanitize_sample(snapshot.peak_right));
        let song_step_smooth = self.playback.song_position_smooth(snapshot);
        let bar_map = self.playback.document().project().bar_map();
        let loop_text = if let Some(aud) = self.playback.performance().audition.filter(|a| a.solo) {
            loop_label(
                Some((0, aud.length as u32)),
                self.playback.end_rule(),
                &bar_map,
            )
        } else {
            loop_label(
                self.playback.playing_loop(),
                self.playback.end_rule(),
                &bar_map,
            )
        };
        let end_rule_label =
            (!self.playback.end_rule().is_loop()).then(|| self.playback.end_rule().label());
        let master_meter = snapshot.rack_meter(RackRef::Master);
        let master_clipped = master_meter.is_some_and(|m| m.clipped);
        let master_hot = master_meter.is_some_and(|m| m.hot);
        let status =
            self.feedback
                .projected_status(self.capture, self.playback.takes(), self.ready);
        let timing = self.playback.document().project().timing;
        let live_timing_label = timing.launch.label(self.playback.document().project());
        let live_timing_cycle = matches!(
            timing.launch,
            cadence_core::material::Boundary::Cycle { .. }
        );
        let live_edits_on_launch = timing.edits == cadence_core::material::EditTiming::Launch;
        let inp = snapshot.input;
        let recording = self.capture.recording_progress(inp);
        let recording_badge = match recording.phase() {
            CapturePhase::Idle => None,
            CapturePhase::Armed => {
                if let Some(req) = self.capture.recording().active_request() {
                    let bar = bar_map.bar_at_step(u64::from(req.punch_in_song_step)).bar + 1;
                    if req.mode == crate::recording::RecordingMode::CountIn {
                        Some(format!("○ ARM · count-in → B{bar:02}"))
                    } else {
                        Some(format!("○ ARM · B{bar:02}"))
                    }
                } else {
                    Some("○ ARM".into())
                }
            }
            CapturePhase::Recording => {
                let secs = recording.elapsed_seconds();
                let range = self.capture.recording().active_request().and_then(|req| {
                    let end = req.punch_out_abs_step?;
                    let start_bar = bar_map.bar_at_step(req.punch_in_abs_step).bar;
                    let end_bar = bar_map.bars_covering(end);
                    let total_bars = end_bar.saturating_sub(start_bar).max(1);
                    let cur_bar = bar_map.bar_at_step(snapshot.absolute_step).bar;
                    let done_bars = (cur_bar.saturating_sub(start_bar) + 1).min(total_bars);
                    Some((done_bars, total_bars))
                });
                Some(match range {
                    Some((done, total)) => format!("● REC {done}/{total}B · {secs:.1}s"),
                    None => format!("● REC · {secs:.1}s"),
                })
            }
            CapturePhase::Finishing => Some("● REC · saving…".into()),
        };

        // The key and meter shown are those at the playhead: a section may set its own.
        let (key_root, key_scale) = self.playback.document().project().key_at(song_step);
        let (bar, beat, substep) = bar_map.step_to_bar_beat_step(song_step);
        ChromeView {
            theme: self.config.theme,
            font_family: self.config.font_family,
            ui_scale: self.config.ui_scale,
            title: self.playback.document().project().title.to_string(),
            dirty: self.playback.document().dirty(),
            audio_status: audio_status.into(),
            audio_device: self.audio_device_summary(),
            audio_health: snapshot.health,
            ready: self.ready,
            follow_mode: self.playback.follow().mode(),
            source_label,
            section_name,
            playing: snapshot.playing,
            bpm: self.playback.active_bpm(snapshot),
            time_signature: self.playback.active_time_signature_label(snapshot),
            song_step,
            song_step_smooth,
            bar: bar as u64,
            beat: beat as u64,
            substep: substep as u64,
            root_note: cadence_core::music::note_name_in_key(
                key_root,
                cadence_core::music::key_prefers_flats(key_root, key_scale),
            ),
            scale_name: scale_label(key_scale),
            song_context: self.playback.song_context_label(song_step),
            loop_label: loop_text,
            live_timing_label,
            live_timing_cycle,
            live_edits_on_launch,
            override_count: self.playback.performance().active().len(),
            pending_count: self.playback.performance().pending().len(),
            staged_count: self.playback.stage().changes().map(<[_]>::len),
            end_rule_label,
            take_armed: self.playback.takes().is_armed(),
            take_recording: self.playback.takes().recording().map(|(_, n)| n),
            take_capped: self.playback.takes().is_capped(),
            recording_phase: recording.phase(),
            recording_badge,
            audition_badge: self.playback.audition_badge(),
            input_active: inp.status == cadence_core::runtime::AudioInputStatus::Running,
            input_monitoring: inp.monitoring,
            input_peak: inp.peak,
            input_meter: StereoMeterNorms::from_peaks(inp.peak),
            input_clipped: inp.clipped,
            from_here: self.playback.is_from_here_armed(),
            jam_active: self.jam,
            midi_port: self.capture.midi().input_port().map(str::to_owned),
            midi_out_port: self.capture.midi().output_port().map(str::to_owned),
            midi_learning: self.capture.midi().learn_target().is_some(),
            midi_recording: self.capture.midi().recording(),
            midi_cc_last_recorded: self
                .capture
                .midi()
                .last_recorded_target()
                .map(str::to_owned),
            midi_last: self.capture.midi().last_message().map(str::to_owned),
            active_macro_count: self.playback.document().project().macros.len(),
            active_macro_automated: self
                .playback
                .document()
                .project()
                .macros
                .iter()
                .filter(|mc| {
                    self.playback
                        .document()
                        .project()
                        .is_driven(cadence_core::params::ParamRef::Macro { index: mc.index })
                })
                .count(),
            live_values: self.playback.performance().live_values().len(),
            output_observed: observed,
            show_compact_meter: match self.config.top_bar_meter {
                cadence_core::config::TopBarMeterMode::Auto => {
                    !self.workspace.layout().displays_kind(DeckKind::Output)
                }
                cadence_core::config::TopBarMeterMode::Always => true,
                cadence_core::config::TopBarMeterMode::Off => false,
            },
            peak_left: snapshot.peak_left,
            peak_right: snapshot.peak_right,
            master_meter: StereoMeterNorms::from_peaks([snapshot.peak_left, snapshot.peak_right]),
            master_peak_db: if observed && peak > 0.0 {
                cadence_core::dsp::format_gain_db(peak)
            } else {
                "-- dB".into()
            },
            master_peak_left_db: if observed {
                cadence_core::dsp::format_db_fixed(snapshot.peak_left)
            } else {
                UNOBSERVED_DB_FIXED.into()
            },
            master_peak_right_db: if observed {
                cadence_core::dsp::format_db_fixed(snapshot.peak_right)
            } else {
                UNOBSERVED_DB_FIXED.into()
            },
            master_clipped,
            master_hot,
            mode_name: self.bindings.mode_name(),
            mode_kind: self.bindings.ui_mode(self.overlays),
            mode_badge_tone: self.mode_tone,
            selection_label,
            search_line: self.overlays.search_query().map(|q| q.as_str().to_owned()),
            status,
            status_alert: !self.ready
                || self.playback.takes().recovery_notice().is_some()
                || self.playback.takes().cleanup_warning().is_some()
                || snapshot.health.overloaded
                || snapshot.health.failed
                || self.capture.active_fault().is_some(),
            trail: self
                .workspace
                .trail_entries()
                .into_iter()
                .map(|(deck, _)| deck.label(self.playback.document().project()))
                .collect(),
        }
    }

    fn build_deck_view(&self, tile: &Tile, focused: bool) -> DeckView {
        let deck = &tile.deck;
        let pinned = tile.pinned;
        let subject = self
            .workspace
            .displayed_target(self.playback.document().project(), deck);
        match deck.kind {
            DeckKind::Arrange => {
                DeckView::Arrange(self.build_arrange_view(&deck.state.score, focused))
            }
            DeckKind::Pattern => {
                let node_id = match subject {
                    Target::Node(id) => Some(id),
                    _ => None,
                };
                let scope = deck.state.material.step_scope();
                DeckView::Pattern(self.build_pattern_view(pattern::PatternViewTarget {
                    state: &deck.state,
                    node_id,
                    scope,
                    focused,
                    pinned,
                }))
            }
            DeckKind::Orbit => {
                let target_inst = match subject {
                    Target::Orbit(inst) => inst,
                    _ => None,
                };
                DeckView::Orbit(Box::new(self.build_orbit_view(target_inst, focused)))
            }
            DeckKind::Sample => {
                let (rack, zone, module) = match subject {
                    Target::Sample { rack, zone, module } => (rack, zone, module),
                    _ => (0, 0, 0),
                };
                DeckView::Sample(self.build_sample_deck_view(
                    rack,
                    zone,
                    module,
                    &deck.state.sample,
                ))
            }
            DeckKind::Bank => DeckView::Bank(self.build_bank_view(&deck.state.bank, focused)),
            DeckKind::Mixer => DeckView::Mixer(self.build_mixer_view(tile)),
            DeckKind::Take => DeckView::Take(self.build_take_view()),
            DeckKind::Graph => {
                let follow_selection = !pinned && !focused;
                match deck.state.graph.mode() {
                    crate::GraphMode::Signal => DeckView::Graph(
                        self.build_graph_view(follow_selection, deck.state.graph.signal()),
                    ),
                    crate::GraphMode::Composition => {
                        DeckView::Composition(self.build_composition_view(
                            follow_selection,
                            deck.state.graph.composition(),
                        ))
                    }
                }
            }
            DeckKind::Midi => DeckView::Midi(self.build_midi_view()),
            DeckKind::Macros => DeckView::Macros(self.build_macros_view(&deck.state.macros)),
            DeckKind::Output => DeckView::Output(self.build_output_view()),
            DeckKind::Rack => {
                let rack_ref = match subject {
                    Target::Rack(r) => r,
                    _ => self.workspace.selection().rack(),
                };
                DeckView::Rack(Box::new(self.build_rack_view_with_ui(
                    rack_ref,
                    &deck.state.rack,
                    deck.state.control_cursor,
                )))
            }
            DeckKind::Effect => {
                let id = match subject {
                    Target::Effect(id) => id,
                    _ => 0,
                };
                DeckView::Effect(self.build_effect_view(id, deck.state.control_cursor))
            }
        }
    }
}
