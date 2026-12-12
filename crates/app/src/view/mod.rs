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
pub use interaction::InteractionView;
pub(crate) mod live_params;
mod macros;
mod midi;
mod mixer;
mod orbit;
mod overlays;
mod pattern;
mod sample;
mod take;
#[cfg(test)]
mod tests;

pub use crate::{DevicesTab, MixerSlot, RackChainFocus, RackTab};
pub use arrange::{
    compute_placement_density_bins, ArrangeBarView, ArrangeDeckView, ArrangeEvalNote,
    ArrangeEvaluatedView, ArrangeLaneRow, ArrangeMark, ArrangeOverrideRow, ArrangePlacementBlock,
    FormSectionCardView, PlacementDensityBins, ScoreCompareOverlay, ScoreInlineBarKind,
    ScoreInlineBarView, SectionBand, SectionConductorBadge, SectionConductorBadgeKind,
    PLACEMENT_DENSITY_BINS,
};
pub use bank::{
    BankDeckView, BankLaneGroup, BankLaunchEntry, BankLaunchStatus, BankPatternItem,
    BankSectionItem,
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
    InputMonitorMode, MidiMessage,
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
pub(crate) use live_params::Driven;
pub use macros::{MacroBindingView, MacroSlotView, MacrosDeckView};
pub use midi::{
    AudioActionTone, AudioDeckRowView, AudioDeckView, AudioDeviceSummary, AudioInputView,
    AudioInspectorGroup, MidiDeckView, MidiDeviceRowKind, MidiDeviceRowView, MidiMacroTileView,
    MidiMappingRowView, MidiPadTileView,
};
pub use mixer::{
    mixer_bank_capacity_for_width, mixer_bank_scroll_window, mixer_detail_scroll_window,
    mixer_detail_visible_rows_for_height, MixerDeckView, MixerRackView, MixerRole,
};
pub use orbit::{ConductorOrbitRing, ConductorOrbitView, OrbitNoteDot};
pub use overlays::{
    FileHubBadgeTone, FileHubRowView, FileHubView, FocusedEntityAnchor, HelpEntry, HelpTab,
    HelpView, OverlayView, RadialAnchor, RadialHaloView, RadialPetalKindView, RadialPetalView,
    SettingsRowView, SettingsView, HELP_ENTRIES,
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

use crate::layout::{Deck, DeckKind, Target, TileId, TileNode, WorkspacePreset};
use crate::{App, EditScope, LANE_KEYS, SECTION_KEYS};
use cadence_core::live::Change;
use cadence_core::music::{scale_label, EndRule};

/// Vertical, pitch-scroll, decoupled viewport pan, and graph zoom factors for scalable decks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckZoomView {
    pub pattern_v: f32,
    pub pattern_pitch_scroll: isize,
    pub sample_v: f32,
    pub patchbay_h: f32,
    pub patchbay_v: f32,
    pub patchbay_col_scroll: Option<usize>,
    pub patchbay_row_scroll: Option<usize>,
    pub rack_strip_scroll: usize,
    pub mixer_bank_follow_selection: bool,
    pub mixer_detail_follow_selection: bool,
    pub mixer_hovered_chip_scroll: Option<(RackRef, usize)>,
    pub macro_strip_scroll: Option<usize>,
    pub macro_binding_scroll: Option<usize>,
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
}

/// Live floating Jam keyboard HUD drawer (rendered only while in Jam mode).
#[derive(Clone, Debug)]
pub struct JamHudView {
    pub rack_name: String,
    pub octave: i8,
    pub bank: usize,
    pub bank_count: usize,
    pub held_midi: Vec<u8>,
    pub sections: Vec<(char, String, bool, bool)>,
    pub lanes: Vec<(char, String, bool, bool, bool, bool)>,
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
    pub pending_key_count: Option<usize>,
    pub selection_label: String,
    pub search_line: Option<String>,
    pub status: String,
    pub status_alert: bool,
    pub trail: Vec<String>,
}

/// One visible tiled lens placed in the BSP workspace layout.
#[derive(Clone, Debug)]
pub struct DeckSlot {
    pub id: TileId,
    pub kind: DeckKind,
    pub pinned: bool,
    pub focused: bool,
    pub show_form: bool,
    pub pattern_v_zoom: f32,
    pub pattern_pitch_scroll: isize,
    pub rack_strip_scroll: usize,
    pub patchbay_h: f32,
    pub patchbay_v: f32,
    pub patchbay_col_scroll: Option<usize>,
    pub patchbay_row_scroll: Option<usize>,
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
            Self::Take(t) if !t.empty => format!("Bar {} of {}", t.cursor_bar + 1, t.total_bars),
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

impl App {
    /// Build a complete, frontend-neutral semantic snapshot of the current frame.
    pub fn frame_view(&self, snapshot: &AudioSnapshot, audio_status: &str) -> FrameView {
        let layout = self.layout();
        let focused_id = layout.focus();
        let mut decks = Vec::new();
        for tile in layout.tiles() {
            let focused = tile.id == focused_id;
            let title = self.deck_label(&tile.deck);
            let view = self.build_deck_view(&tile.deck, focused, tile.pinned, snapshot);
            let pattern_v_zoom = crate::state::sanitize_zoom(
                tile.deck.state.pattern_v_zoom(),
                crate::state::PATTERN_V_ZOOM_MIN,
                crate::state::PATTERN_V_ZOOM_MAX,
            );
            let pattern_pitch_scroll = tile.deck.state.pattern_pitch_scroll;
            let tile_rack_ui = &tile.deck.state.rack;
            decks.push(DeckSlot {
                id: tile.id,
                kind: tile.deck.kind,
                pinned: tile.pinned,
                focused,
                show_form: tile.show_form,
                pattern_v_zoom,
                pattern_pitch_scroll,
                rack_strip_scroll: tile_rack_ui.strip_scroll,
                patchbay_h: crate::state::sanitize_zoom(
                    tile_rack_ui.patchbay_zoom,
                    crate::state::GRAPH_ZOOM_MIN,
                    crate::state::GRAPH_ZOOM_MAX,
                ),
                patchbay_v: crate::state::sanitize_zoom(
                    tile_rack_ui.patchbay_v_zoom,
                    crate::state::GRAPH_V_ZOOM_MIN,
                    crate::state::GRAPH_V_ZOOM_MAX,
                ),
                patchbay_col_scroll: tile_rack_ui.patchbay_col_scroll,
                patchbay_row_scroll: tile_rack_ui.patchbay_row_scroll,
                title,
                view,
            });
        }
        let selection_label = decks
            .iter()
            .find(|d| d.focused)
            .map(|d| d.view.selection_label())
            .unwrap_or_default();
        let chrome = self.build_chrome_view(snapshot, audio_status, selection_label);
        let jam_hud = self.is_jam().then(|| self.build_jam_hud());
        let lane_layer = self.build_lane_layer_hud();
        let overlay = self.build_overlay_view(snapshot);
        let active_pat = self.workspace.pattern_state();
        let active_rack = self.workspace.rack_ui();
        let deck_zoom = DeckZoomView {
            pattern_v: crate::state::sanitize_zoom(
                active_pat.pattern_v_zoom(),
                crate::state::PATTERN_V_ZOOM_MIN,
                crate::state::PATTERN_V_ZOOM_MAX,
            ),
            pattern_pitch_scroll: active_pat.pattern_pitch_scroll,
            sample_v: crate::state::sanitize_zoom(
                self.workspace.sample().v_zoom,
                crate::state::SAMPLE_V_ZOOM_MIN,
                crate::state::SAMPLE_V_ZOOM_MAX,
            ),
            patchbay_h: crate::state::sanitize_zoom(
                active_rack.patchbay_zoom,
                crate::state::GRAPH_ZOOM_MIN,
                crate::state::GRAPH_ZOOM_MAX,
            ),
            patchbay_v: crate::state::sanitize_zoom(
                active_rack.patchbay_v_zoom,
                crate::state::GRAPH_V_ZOOM_MIN,
                crate::state::GRAPH_V_ZOOM_MAX,
            ),
            patchbay_col_scroll: active_rack.patchbay_col_scroll,
            patchbay_row_scroll: active_rack.patchbay_row_scroll,
            rack_strip_scroll: active_rack.strip_scroll,
            mixer_bank_follow_selection: self.workspace.view().mixer_bank_follow_selection,
            mixer_detail_follow_selection: self.workspace.view().mixer_detail_follow_selection,
            mixer_hovered_chip_scroll: self.workspace.view().mixer_hovered_chip_scroll,
            macro_strip_scroll: self.workspace.view().macro_strip_scroll,
            macro_binding_scroll: self.workspace.view().macro_binding_scroll,
            take_bar_scroll: self.session.takes().bar_scroll_offset,
            devices_scroll: match self.capture.devices().tab {
                crate::DevicesTab::Audio => self.capture.devices().scroll_offset,
                crate::DevicesTab::Midi => self.midi().scroll_offset(),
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
        }
    }

    /// Total Jam banks needed to address all lanes (`q..p`) and sections (`1..0`) in groups of 10.
    pub(crate) fn jam_bank_count(&self) -> usize {
        let project = self.project();
        let lanes = project.lanes.len().div_ceil(LANE_KEYS.len());
        let sections = project.sections.len().div_ceil(SECTION_KEYS.len());
        lanes.max(sections).max(1)
    }

    fn build_jam_hud(&self) -> JamHudView {
        let project = self.project();
        let bank_count = self.jam_bank_count();
        let bank = self.clamped_bank();
        let heard_section = self.section_heard_at(self.song_step_heard());
        let queued_section = self
            .session
            .performance()
            .pending
            .iter()
            .find_map(|p| match p.change {
                Change::Timeline { segment } => Some(segment.song),
                _ => None,
            })
            .and_then(|start| self.section_starting_at(start));
        let sections = self
            .effective_bank_sections()
            .into_iter()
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
        let focused = self.focused_lane();
        let lanes = self
            .play_bank_lanes()
            .into_iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let lane = self.lane(id)?;
                Some((
                    LANE_KEYS[i],
                    lane.name.clone(),
                    focused == Some(id),
                    self.session.performance().lane_state(id).is_some(),
                    self.flags().lane_muted(id),
                    self.flags().lane_solo(id),
                ))
            })
            .collect();
        let rack_name = self
            .jam_rack()
            .and_then(|id| self.rack(id))
            .map_or_else(|| "Preview Rack".into(), |r| r.name.clone());
        JamHudView {
            rack_name,
            octave: self.note_octave(),
            bank,
            bank_count,
            held_midi: self.held_midi_notes(),
            sections,
            lanes,
        }
    }

    fn build_lane_layer_hud(&self) -> Option<LaneLayerView> {
        let lane_id = self.lane_layer()?;
        let lane = self.lane(lane_id)?;
        let bank_lanes = self.play_bank_lanes();
        let lane_index = bank_lanes.iter().position(|&id| id == lane_id).unwrap_or(0);
        let key_char = LANE_KEYS.get(lane_index).copied().unwrap_or('q');
        let active_ov = self
            .session
            .performance()
            .lane_state(lane_id)
            .map(|s| s.entry.node);
        let heard = self.song_step_heard();
        let arranged = self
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
        self.project()
            .tempo_at(song_step, self.session.performance().live_values())
    }

    /// Active heard time signature label at `snapshot`, honoring section overrides
    /// without building a full `FrameView`.
    pub fn active_time_signature_label(&self, snapshot: &AudioSnapshot) -> String {
        let song_step = self.observed_song_step(snapshot);
        self.project().time_signature_at(song_step).label()
    }

    fn build_chrome_view(
        &self,
        snapshot: &AudioSnapshot,
        audio_status: &str,
        selection_label: String,
    ) -> ChromeView {
        let source_label = match self.audition() {
            Some(aud) if aud.solo => "PATTERN AUDITION",
            Some(_) if self.playing_loop().is_some() => "LOOP · AUDITION",
            Some(_) => "SONG · AUDITION",
            None if self.playing_loop().is_some() => "LOOP",
            None => "SONG",
        };
        let song_step = self.observed_song_step(snapshot);
        // The transport has one clock. The inspected occurrence belongs
        // to its lens even when it is ahead of a parked playhead.
        let section_name = if self.is_solo_auditioning() {
            None
        } else {
            self.project()
                .instance_at(song_step)
                .and_then(|(visit, _)| self.visit_label(visit.id))
        };
        let observed = output_observed(snapshot);
        let peak = cadence_core::dsp::sanitize_sample(snapshot.peak_left)
            .max(cadence_core::dsp::sanitize_sample(snapshot.peak_right));
        let song_step_smooth = self.song_position_smooth(snapshot);
        let bar_map = self.project().bar_map();
        let loop_text = if let Some(aud) = self.audition().filter(|a| a.solo) {
            loop_label(Some((0, aud.length as u32)), self.end_rule(), &bar_map)
        } else {
            loop_label(self.playing_loop(), self.end_rule(), &bar_map)
        };
        let end_rule_label = (!self.end_rule().is_loop()).then(|| self.end_rule().label());
        let master_meter = snapshot.rack_meter(RackRef::Master);
        let master_clipped = master_meter.is_some_and(|m| m.clipped);
        let master_hot = master_meter.is_some_and(|m| m.hot);
        let status = if !self.ready() {
            format!("REQUIRED SAMPLE UNAVAILABLE · {}", self.status)
        } else {
            self.status.clone()
        };
        let timing = self.project().timing;
        let live_timing_label = timing.launch.label(self.project());
        let live_timing_cycle = matches!(
            timing.launch,
            cadence_core::material::Boundary::Cycle { .. }
        );
        let live_edits_on_launch = timing.edits == cadence_core::material::EditTiming::Launch;
        let inp = snapshot.input;
        let rec_phase =
            if self.capture.recording().phase != cadence_core::runtime::CapturePhase::Idle {
                self.capture.recording().phase
            } else {
                inp.capture_phase
            };
        let recording_badge = match rec_phase {
            cadence_core::runtime::CapturePhase::Idle => None,
            cadence_core::runtime::CapturePhase::Armed => {
                if let Some(req) = &self.capture.recording().active_request {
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
            cadence_core::runtime::CapturePhase::Recording => {
                let sr = inp
                    .sample_rate
                    .max(self.capture.recording().input_sample_rate)
                    .max(snapshot.sample_rate)
                    .max(48_000);
                let frames = self
                    .capture
                    .recording()
                    .captured_frames
                    .max(inp.captured_frames);
                let secs = frames as f32 / sr as f32;
                if let Some(req) = &self.capture.recording().active_request {
                    if let Some(end) = req.punch_out_abs_step {
                        let bar_map = self.project().bar_map();
                        let start_bar = bar_map.bar_at_step(req.punch_in_abs_step).bar;
                        let end_bar = bar_map.bars_covering(end);
                        let total_bars = end_bar.saturating_sub(start_bar).max(1);
                        let cur_bar = bar_map.bar_at_step(snapshot.absolute_step).bar;
                        let done_bars = (cur_bar.saturating_sub(start_bar) + 1).min(total_bars);
                        Some(format!("● REC {done_bars}/{total_bars}B · {secs:.1}s"))
                    } else {
                        Some(format!("● REC · {secs:.1}s"))
                    }
                } else {
                    Some(format!("● REC · {secs:.1}s"))
                }
            }
            cadence_core::runtime::CapturePhase::Finishing => Some("● REC · saving…".into()),
        };

        // The key and meter shown are those at the playhead: a section may set its own.
        let (key_root, key_scale) = self.project().key_at(song_step);
        let (bar, beat, substep) = bar_map.step_to_bar_beat_step(song_step);
        ChromeView {
            theme: self.config.theme,
            font_family: self.config.font_family,
            ui_scale: self.config.ui_scale,
            title: self.project().title.to_string(),
            dirty: self.dirty(),
            audio_status: audio_status.into(),
            audio_device: self.audio_device_summary(snapshot),
            audio_health: snapshot.health,
            ready: self.ready(),
            follow_mode: self.follow_mode(),
            source_label,
            section_name,
            playing: snapshot.playing,
            bpm: self.active_bpm(snapshot),
            time_signature: self.active_time_signature_label(snapshot),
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
            song_context: self.song_context_label(song_step),
            loop_label: loop_text,
            live_timing_label,
            live_timing_cycle,
            live_edits_on_launch,
            override_count: self.session.performance().active().len(),
            pending_count: self.session.performance().pending.len(),
            staged_count: self.staging().map(<[_]>::len),
            end_rule_label,
            take_armed: self.session.takes().armed,
            take_recording: self.take_recording().map(|(_, n)| n),
            take_capped: self.take_capped(),
            recording_phase: rec_phase,
            recording_badge,
            audition_badge: self.audition_badge(),
            input_active: inp.status == cadence_core::runtime::AudioInputStatus::Running,
            input_monitoring: inp.monitoring,
            input_peak: inp.peak,
            input_meter: StereoMeterNorms::from_peaks(inp.peak),
            input_clipped: inp.clipped,
            from_here: self.session.is_from_here_armed(),
            jam_active: self.is_jam(),
            midi_port: self.midi().input_port().map(str::to_owned),
            midi_out_port: self.midi().output_port().map(str::to_owned),
            midi_learning: self.midi().learn_target().is_some(),
            midi_recording: self.midi().recording(),
            midi_cc_last_recorded: self.midi_cc_last_recorded().map(str::to_owned),
            midi_last: self.midi().last_message().map(str::to_owned),
            active_macro_count: self.project().macros.len(),
            active_macro_automated: self
                .project()
                .macros
                .iter()
                .filter(|mc| {
                    self.project()
                        .is_driven(cadence_core::params::ParamRef::Macro { index: mc.index })
                })
                .count(),
            live_values: self.session.performance().live_values().len(),
            output_observed: observed,
            show_compact_meter: match self.config.top_bar_meter {
                cadence_core::config::TopBarMeterMode::Auto => {
                    !self.layout().displays_kind(DeckKind::Output)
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
            mode_name: self.mode_name(),
            mode_kind: self.ui_mode_kind(),
            mode_badge_tone: self.mode_badge_tone(),
            pending_key_count: self.pending_count(),
            selection_label,
            search_line: self.search_line().map(str::to_owned),
            status,
            status_alert: !self.ready() || snapshot.health.overloaded || snapshot.health.failed,
            trail: self.trail(),
        }
    }

    fn build_deck_view(
        &self,
        deck: &Deck,
        focused: bool,
        pinned: bool,
        snapshot: &AudioSnapshot,
    ) -> DeckView {
        let subject = self.displayed_target(deck);
        match deck.kind {
            DeckKind::Arrange => {
                DeckView::Arrange(self.build_arrange_view(&deck.state.score, focused, snapshot))
            }
            DeckKind::Pattern => {
                let node_id = match subject {
                    Target::Node(id) => Some(id),
                    _ => None,
                };
                let scope = deck
                    .state
                    .material
                    .edit_scope
                    .local_placement()
                    .filter(|p| self.placement(*p).is_some())
                    .map_or(EditScope::Definition, EditScope::Placement);
                DeckView::Pattern(self.build_pattern_view(
                    pattern::PatternViewTarget {
                        selection: deck.state.pattern_selection(),
                        node_id,
                        scope,
                        cursor: deck.state.cursor,
                        note_voice: deck.state.note_voice,
                        source_cursor: deck.state.source_cursor,
                        focused,
                        pinned,
                        zoom: deck.state.pattern_zoom(),
                        step_scroll: deck.state.pattern_step_scroll,
                        free_pan: deck.state.pattern_free_pan,
                        material: deck.state.material,
                    },
                    snapshot,
                ))
            }
            DeckKind::Orbit => {
                let target_inst = match subject {
                    Target::Orbit(inst) => inst,
                    _ => None,
                };
                DeckView::Orbit(Box::new(self.build_orbit_view(
                    target_inst,
                    focused,
                    snapshot,
                )))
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
                    snapshot,
                ))
            }
            DeckKind::Bank => DeckView::Bank(self.build_bank_view()),
            DeckKind::Mixer => DeckView::Mixer(self.build_mixer_view(snapshot)),
            DeckKind::Take => DeckView::Take(self.build_take_view()),
            DeckKind::Graph => {
                let follow_selection = !pinned && !focused;
                match deck.state.graph.mode() {
                    crate::GraphMode::Signal => DeckView::Graph(self.build_graph_view(
                        snapshot,
                        follow_selection,
                        deck.state.graph.signal(),
                    )),
                    crate::GraphMode::Composition => {
                        DeckView::Composition(self.build_composition_view(
                            follow_selection,
                            deck.state.graph.composition(),
                        ))
                    }
                }
            }
            DeckKind::Midi => DeckView::Midi(self.build_midi_view(snapshot)),
            DeckKind::Macros => DeckView::Macros(self.build_macros_view(snapshot)),
            DeckKind::Output => DeckView::Output(self.build_output_view(snapshot)),
            DeckKind::Rack => {
                let rack_ref = match subject {
                    Target::Rack(r) => r,
                    _ => self.selected_rack(),
                };
                DeckView::Rack(Box::new(self.build_rack_view_with_ui(
                    rack_ref,
                    &deck.state.rack,
                    deck.state.control_cursor,
                    snapshot,
                )))
            }
            DeckKind::Effect => {
                let id = match subject {
                    Target::Effect(id) => id,
                    _ => 0,
                };
                DeckView::Effect(self.build_effect_view(id, deck.state.control_cursor, snapshot))
            }
        }
    }
}
