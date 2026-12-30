//! Semantic Pattern deck view (sparse NoteEvents, Rhythm, Values, Variation, Apply transforms, smooth multi-use playheads).
use crate::layout::{MaterialEditScope, MaterialRackState, MaterialRackTab};
use crate::workspace::{ClickedNote, PitchWindow};
use crate::{kind_label, App, EditScope};
use cadence_core::material::{
    Boundary, ContextMode, EvalContext, Id, NodeBody, NodeOverrideScope, NodeType, NodeValue,
    Project, StepResolution, TransformOp, ValueTrace, ValueUnit,
};
use cadence_core::mixer::EffectKind;
use cadence_core::music::{
    analyze_chord, key_prefers_flats, note_name_in_key, scale_label, scale_short_label, NoteEvent,
};
use cadence_core::params::{NodeParam, ParamRef, ValueMode};
use cadence_core::playback::{self, PlaybackClock, PlaybackMarker, PlaybackUse};
use cadence_core::runtime::AudioSnapshot;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct PatternDeckView {
    pub empty: bool,
    pub node_id: Option<Id>,
    pub name: String,
    /// Kind and scalar parameters, such as `Chance 30%` (with bypass tag when bypassed).
    pub kind_label: String,
    pub scope_label: String,
    /// True when the node body is a literal editable `Notes`, `Rhythm`, or `Values` definition
    /// (not `Euclidean`, `SeededValues`, `Variation`, or `Apply`).
    pub editable_literal: bool,
    /// True when the node body is `NodeBody::Variation` (steps editable via `SetVariationStep`).
    pub is_variation: bool,
    /// True when the node body is a bypassed `NodeBody::Apply { bypassed: true, .. }`.
    pub bypassed: bool,
    /// Live incoming pointer count for this node across the project.
    pub pointer_count: usize,
    /// True when viewing/editing placement-local exceptions (`EditScope::Placement`).
    pub is_placement_scope: bool,
    pub zoom: f32,
    pub period: usize,
    pub steps_per_bar: usize,
    pub steps_per_beat: usize,
    pub page_start: usize,
    pub page_steps: usize,
    pub cursor: usize,
    pub phrase_bloom_active: bool,
    pub selected_voice: usize,
    pub voice_readout: Option<String>,
    pub focused: bool,
    pub root_note: String,
    pub scale_name: &'static str,
    pub scale_short_name: &'static str,
    pub root_pc: u8,
    pub prefers_flats: bool,
    pub scale_pcs: [bool; 12],
    pub playback_status: String,
    pub playheads: Vec<PatternPlayhead>,
    pub sources: Vec<PatternSourceChip>,
    pub consumers: Vec<PatternConsumerChip>,
    pub selected_step_range: Option<(usize, usize)>,
    pub selected_pitch_range: Option<(u8, u8)>,
    pub selected_notes: Vec<(usize, u8)>,
    pub material_rack: Option<Box<MaterialRackView>>,
    pub transform_stage: Option<Box<TransformStageView>>,
    pub content: PatternContentView,
}

/// Typed musical stream carried between Material Rack stages and Patchbay ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialStreamKind {
    Notes,
    Rhythm,
    Degrees,
    Normalized,
}

impl MaterialStreamKind {
    pub fn from_node_type(ty: NodeType) -> Self {
        match ty {
            NodeType::Notes => Self::Notes,
            NodeType::Rhythm => Self::Rhythm,
            NodeType::Values(ValueUnit::Degrees) => Self::Degrees,
            NodeType::Values(ValueUnit::Normalized) => Self::Normalized,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Notes => "Notes",
            Self::Rhythm => "Rhythm",
            Self::Degrees => "Degrees",
            Self::Normalized => "Values",
        }
    }
}

/// One clickable stage chip in the Material Rack top strip (root source -> transforms -> output).
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialStageChipView {
    pub authored_id: Id,
    pub id: Id,
    pub name: String,
    pub kind_tag: &'static str,
    pub detail: String,
    pub stream_kind: MaterialStreamKind,
    pub bypassed: bool,
    pub can_bypass: bool,
    pub pointer_count: usize,
    pub active: bool,
    pub is_output: bool,
    pub is_side_source: bool,
    pub pinned_monitor: bool,
    pub override_badge: Option<&'static str>,
    pub mini_activity: Vec<f32>,
}

/// One typed side-input pill exposed alongside the focused transform stage in the Material Rack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialSideInputPillView {
    pub side_index: usize,
    pub role_label: &'static str,
    pub authored_id: Id,
    pub id: Id,
    pub name: String,
    pub kind_tag: &'static str,
    pub stream_kind: MaterialStreamKind,
    pub override_badge: Option<&'static str>,
}

/// One stage entry inside the collapsible `Trace step` provenance ribbon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialTraceStageView {
    pub node_id: Id,
    pub name: String,
    pub kind_tag: &'static str,
    pub stage_step: usize,
    pub status_text: String,
    pub muted_here: bool,
    pub active: bool,
}

/// Lens-level live bottom monitor strip (`Placement Out` + up to 2 user-pinned stages).
#[derive(Clone, Debug)]
pub struct MaterialMonitorStripView {
    pub id: Id,
    pub name: String,
    pub badge: &'static str,
    pub kind_label: &'static str,
    pub stream_kind: MaterialStreamKind,
    pub period: usize,
    pub is_output: bool,
    pub kind: SourcePreviewKind,
}

/// One typed input port on a Material Patchbay node card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialPatchbayPortView {
    pub role_label: &'static str,
    pub stream_kind: MaterialStreamKind,
    /// The indexed side slot when repatching is available in this edit scope.
    pub side_index: Option<usize>,
}

/// One node card inside the Material Patchbay DAG view.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPatchbayNodeView {
    pub id: Id,
    pub name: String,
    pub kind_tag: &'static str,
    pub summary: String,
    pub stream_kind: MaterialStreamKind,
    pub col: usize,
    pub row: usize,
    pub pointer_count: usize,
    pub bypassed: bool,
    pub can_bypass: bool,
    pub active: bool,
    pub is_output: bool,
    pub pinned_monitor: bool,
    pub inputs: Vec<MaterialPatchbayPortView>,
    /// Peak reading for this stage at the inspected output step. A missing
    /// reading is distinct from a sampled rest (`Some(0.0)`).
    pub activity: Option<f32>,
}

/// One typed cable connecting two upstream/downstream nodes inside the Material Patchbay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialPatchbayCableView {
    pub from_node: Id,
    pub to_node: Id,
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
    pub to_input_index: usize,
    pub is_side_input: bool,
    pub role_label: &'static str,
    pub stream_kind: MaterialStreamKind,
    pub bypassed: bool,
    pub highlighted: bool,
}

/// Topological left-to-right Patchbay DAG view of the Material Rack's upstream composition graph.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialPatchbayView {
    pub viewport: crate::layout::GraphViewport,
    pub col_count: usize,
    pub nodes: Vec<MaterialPatchbayNodeView>,
    pub cables: Vec<MaterialPatchbayCableView>,
    pub output_node_id: Id,
}

impl MaterialPatchbayView {
    /// Read each participating branch once per distinct source clock. A
    /// shared motif reached at multiple phases shows the strongest onset.
    fn sample(&mut self, project: &Project, ctx: &EvalContext<'_>, step: i64) {
        let mut levels = HashMap::<Id, f32>::with_capacity(self.nodes.len());
        let result = project.visit_material_step(ctx, self.output_node_id, step, |id, value| {
            if let Some(level) = material_level(value) {
                let peak = levels.entry(id).or_default();
                *peak = peak.max(level);
            }
        });
        if result.is_ok() {
            for node in &mut self.nodes {
                node.activity = levels.get(&node.id).copied();
            }
        }
    }
}

fn material_level(value: &NodeValue) -> Option<f32> {
    match value {
        NodeValue::Notes(events) => Some(
            events
                .iter()
                .flat_map(|event| {
                    std::iter::once(event.velocity.as_f32())
                        .chain(event.chord.iter().map(|tone| tone.velocity.as_f32()))
                })
                .fold(0.0, f32::max),
        ),
        NodeValue::Rhythm(hit) => Some(if *hit { 1.0 } else { 0.0 }),
        NodeValue::Value(value) => value.is_finite().then(|| value.abs() / (1.0 + value.abs())),
    }
}

/// Complete Material Rack Lens header, stage chain, provenance trace, live monitors, and Patchbay.
#[derive(Clone, Debug)]
pub struct MaterialRackView {
    pub destination: Option<super::SoundDestination>,
    pub tab: MaterialRackTab,
    pub output_node_id: Id,
    pub output_name: String,
    pub focused_stage_id: Id,
    pub focused_authored_id: Id,
    pub stages: Vec<MaterialStageChipView>,
    pub side_inputs: Vec<MaterialSideInputPillView>,
    pub edit_scope: MaterialEditScope,
    pub available_section: Option<(Id, String)>,
    pub available_visit: Option<(Id, String)>,
    pub available_placement: Option<Id>,
    pub has_active_scope_override: bool,
    pub uses_count: usize,
    pub trace_open: bool,
    pub trace_summary: Option<String>,
    pub trace_ribbon: Vec<MaterialTraceStageView>,
    pub pin_output_monitor: bool,
    pub monitors: Vec<MaterialMonitorStripView>,
    pub patchbay: Option<MaterialPatchbayView>,
}

/// One live rotary control dial exposed inside the Pattern Lens Transform Split View.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformControlView {
    pub param: NodeParam,
    pub address: ParamRef,
    pub label: &'static str,
    pub value_label: String,
    pub base_norm: f32,
    pub effective_norm: Option<f32>,
    pub bipolar: bool,
    pub controlled: bool,
}

/// Compact upstream source visualization paired above live transformed output in Transform Split View.
#[derive(Clone, Debug, PartialEq)]
pub enum TransformUpstreamPreview {
    Notes {
        /// `(step_rel, midi, gate)` evaluated from the upstream source across the visible page.
        notes: Vec<(usize, u8, f32)>,
        pitch_range: (u8, u8),
    },
    Rhythm {
        hits: Vec<bool>,
    },
    Values {
        points: Vec<f32>,
    },
}

/// Structured Transform / Variation split-stage model pairing an Upstream Source mini-roll
/// above live evaluated output with bottom rotary transform dials and toggles.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformStageView {
    pub node_id: Id,
    pub is_apply: bool,
    pub bypassed: bool,
    pub op_label: String,
    pub mode_label: Option<String>,
    pub source_node_id: Id,
    pub source_name: String,
    pub source_kind_label: String,
    pub upstream_preview: TransformUpstreamPreview,
    pub controls: Vec<TransformControlView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternConsumerChip {
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub enum SourcePreviewKind {
    /// Active hits across visible steps `(step_offset, normalized_height 0..1)`.
    Notes(Vec<Option<f32>>),
    /// Rhythm hits across visible steps.
    Rhythm(Vec<bool>),
    /// Normalized value curve `0..=1` across visible steps.
    Values(Vec<f32>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternPlayhead {
    /// Continuous step position inside the node period (smooth at 60/120fps).
    pub position: f64,
    /// Exact source value at this marker, independent of plot resolution.
    pub value: Option<f32>,
    pub kind: PlaybackUse,
    pub local_exception: bool,
}

#[derive(Clone, Debug)]
pub struct PatternSourceChip {
    pub id: Id,
    pub name: String,
    /// Kind and scalar parameters, such as `Time scale ×3`.
    pub kind_label: String,
    pub bypassed: bool,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub enum PatternContentView {
    Empty,
    Notes {
        steps: Vec<PatternNoteStep>,
        /// Sub-step resolved events across the visible page (for subdivided slots, retriggers, Arp, Ratchet, Swing, TimeScale, Stack).
        sub_notes: Vec<SubStepNoteView>,
        /// Concurrent pitched ghost notes from unmuted non-kit sibling lanes.
        ghost_notes: Vec<GhostNoteView>,
        ghosts_visible: bool,
        /// Persistent non-blocking 10-petal `Phrase Bloom` polar continuation ring (`W E R T` / `S D F G` / `A` / `X`).
        compose_halo: Option<ComposeContinuationView>,
        /// True when the `/` rational Tuplet Subdivision Prompt (`÷2..5`) is active.
        tuplet_split_prompt: bool,
        /// Lowest and highest pitch with a row of its own.
        pitch_range: (u8, u8),
        /// The pitch to keep in the middle when the rows are too tall to fit.
        pitch_center: Option<u8>,
        /// Compact `(midi, zone_name)` labels for multi-zone Kit instruments, sorted ascending by MIDI.
        zone_labels: Vec<(u8, String)>,
    },
    Rhythm {
        steps: Vec<PatternRhythmStep>,
    },
    Values {
        unit: ValueUnit,
        mode: ValueMode,
        range: (f32, f32),
        /// Curve vertices across `0..=page_steps`. Holds include both sides of each discontinuity.
        curve: ValueTrace,
        /// Authored breakpoint diamonds `(relative_step, value)` inside the visible page.
        points: Vec<(f64, f32)>,
        cursor_value: f32,
        cursor_authored: bool,
    },
}

impl PatternContentView {
    /// Look up the zone label for `midi` inside a sorted `(midi, label)` slice.
    pub fn zone_label_for(zone_labels: &[(u8, String)], midi: u8) -> Option<&str> {
        zone_labels
            .binary_search_by_key(&midi, |(m, _)| *m)
            .ok()
            .map(|idx| zone_labels[idx].1.as_str())
    }
}

/// Pitched sibling-lane ghost capsule rendered softly behind foreground notes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostNoteView {
    pub step_rel: usize,
    pub offset: f32,
    pub midi: u8,
    pub gate: f32,
    pub lane_id: Id,
}

/// One petal of the 10-petal `Phrase Bloom` polar continuation ring.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposePetalView {
    pub key: char,
    pub angle_deg: f32,
    pub label: &'static str,
    pub degree_delta: Option<i16>,
    pub preview_label: String,
    pub target_pitches: Vec<u8>,
}

/// Persistent note-anchored 10-petal `Phrase Bloom` Compose Halo view.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposeContinuationView {
    pub anchor_step_rel: Option<usize>,
    pub anchor_offset: f32,
    pub anchor_midi: u8,
    pub dur_ticks: u32,
    pub dur_label: String,
    pub dotted: bool,
    pub petals: Vec<ComposePetalView>,
}

/// One resolved note event with fractional sub-step timing `offset ∈ [0.0, 1.0)`.
#[derive(Clone, Debug)]
pub struct SubStepNoteView {
    /// Pitch-sorted index in the owning step. Retriggers share the same authored voice.
    pub voice: usize,
    pub step_rel: usize,
    pub step_index: usize,
    pub offset: f32,
    pub midi: u8,
    pub note_name: String,
    pub velocity: f32,
    pub gate: f32,
    pub primary: bool,
    /// True for any sub-step pill on the current cursor step.
    pub selected: bool,
    /// True strictly for the single focused voice/sub-step pill on the cursor step.
    pub focused_voice: bool,
}

/// One voice in a step's polyphonic note stack, ordered visually lowest-to-highest pitch.
#[derive(Clone, Debug)]
pub struct PatternVoiceView {
    pub midi: u8,
    pub note_name: String,
    pub velocity: f32,
    pub gate: f32,
    pub is_root: bool,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct PatternNoteStep {
    pub step_index: usize,
    pub active: bool,
    pub midi: u8,
    pub note_name: String,
    pub velocity: f32,
    pub gate: f32,
    pub chord: Vec<(u8, f32, f32)>,
    /// All active voices at this step sorted ascending by MIDI pitch (`0` = lowest).
    pub voices: Vec<PatternVoiceView>,
    /// Recognized harmonic chord symbol (`"Cmaj7"`, `"Dm9"`, `"C/E"`) when `voices.len() >= 2` on melodic instruments.
    pub chord_symbol: Option<String>,
    /// True when this step is authored in `Placement.exceptions` or `Variation.changes`.
    pub overridden: bool,
    /// True when viewing a `Placement` exception scope or a `Variation` and this step inherits from base.
    pub inherited: bool,
    pub conditional: bool,
    pub condition_label: String,
    /// Number of authored/evaluated `NoteEvent`s occupying this step (`> 1` for subdivided slots).
    pub event_count: usize,
    /// Lowest probability across events on this step (`< 1.0` when probabilistic).
    pub probability: f32,
    /// Highest retrigger count across events on this step (`> 1` when retriggered).
    pub retrigger: u8,
    /// Compact sub-step/probability/retrigger badge (`×3`, `?60%`, `r4`), if any applies.
    pub event_badge: Option<String>,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PatternRhythmStep {
    pub step_index: usize,
    pub active: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PatternViewTarget<'a> {
    pub state: &'a crate::layout::DeckState,
    pub node_id: Option<Id>,
    pub scope: EditScope,
    pub focused: bool,
    pub pinned: bool,
}

fn format_step_event_badge(
    active: bool,
    event_count: usize,
    probability: f32,
    retrigger: u8,
) -> Option<String> {
    if !active {
        return None;
    }
    let mut parts = Vec::new();
    if event_count > 1 {
        parts.push(format!("×{event_count}"));
    }
    if probability < 0.999 {
        parts.push(format!("?{:.0}%", probability.clamp(0.0, 1.0) * 100.0));
    }
    if retrigger > 1 {
        parts.push(format!("r{retrigger}"));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Project the exact voice order used by the editor. A repeated pitch may name
/// multiple distinct voices within the same step.
fn append_sub_notes(
    sub_notes: &mut Vec<SubStepNoteView>,
    sorted: &[crate::editing::StepVoiceInfo],
    voices: &[PatternVoiceView],
    rel: usize,
    step_index: usize,
    selected: bool,
    expand_retriggers: bool,
) {
    let start = sub_notes.len();
    for (voice, (item, view)) in sorted.iter().zip(voices).enumerate() {
        let offset = item.properties.offset;
        let repeats = if expand_retriggers {
            item.properties.retrigger.max(1)
        } else {
            1
        };
        let span = if repeats > 1 {
            sorted
                .iter()
                .map(|v| v.properties.offset)
                .filter(|&other| other > offset + 1e-6)
                .fold(1.0, f32::min)
                - offset
        } else {
            0.0
        };
        for repeat in 0..repeats {
            let t = offset + span.max(1e-4) * (f32::from(repeat) / f32::from(repeats));
            sub_notes.push(SubStepNoteView {
                voice,
                step_rel: rel,
                step_index,
                offset: t.clamp(0.0, 0.9999),
                midi: view.midi,
                note_name: view.note_name.clone(),
                velocity: view.velocity,
                gate: view.gate,
                primary: matches!(item.slot, crate::editing::StepVoiceSlot::Event(_)),
                selected,
                focused_voice: repeat == 0 && view.selected,
            });
        }
    }
    sub_notes[start..].sort_by(|a, b| a.offset.total_cmp(&b.offset));
}

/// Height of a Notes lens, counted in the smallest rows that can still be read and grabbed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollHeight(f32);

impl RollHeight {
    /// The tallest a zoomed row gets, in smallest rows.
    const TALLEST_ROW: f32 = 9.6;

    pub fn new(smallest_rows: f32) -> Self {
        Self(smallest_rows.max(1.0))
    }

    /// Height of each of `rows`, in smallest rows. They share the lens evenly until zoomed.
    pub fn row(self, rows: usize, v_zoom: f32) -> f32 {
        let even = (self.0 / rows.max(1) as f32).max(1.0);
        if (v_zoom - 1.0).abs() <= 1e-4 {
            even
        } else {
            (even * v_zoom).clamp(1.0, Self::TALLEST_ROW)
        }
    }

    /// How many of `rows` fit from top to bottom.
    pub fn fitting(self, rows: usize, v_zoom: f32) -> usize {
        (self.0 / self.row(rows, v_zoom) + 1e-3).floor().max(1.0) as usize
    }
}

/// The rows of a Notes lens that show, when only some of them fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitchRows {
    /// Lowest and highest pitch with a row, after scrolling beyond the first or last one.
    pub range: (u8, u8),
    pub top_row: usize,
    pub fitting: usize,
    /// Rows scrolled beyond the highest or lowest pitch there is, where the lens stops.
    pub overscroll: isize,
}

impl PitchRows {
    pub fn new((lo, hi): (u8, u8), center: Option<u8>, fitting: usize, scroll: isize) -> Self {
        let rows = usize::from(hi.saturating_sub(lo)) + 1;
        let last_top = rows.saturating_sub(fitting);
        let top = center.map_or(last_top / 2, |midi| {
            let row = usize::from(hi.saturating_sub(midi.clamp(lo, hi)));
            row.saturating_sub(fitting / 2).min(last_top)
        });
        let wanted = (top as isize).saturating_add(scroll);
        let top_row = wanted.clamp(0, last_top as isize);
        // Beyond the first or last row, the whole range moves, up to the pitches there are.
        let beyond = wanted - top_row;
        let shift = beyond.clamp(isize::from(hi) - 127, isize::from(lo));
        let shifted = |midi: u8| (isize::from(midi) - shift) as u8;
        Self {
            range: (shifted(lo), shifted(hi)),
            top_row: top_row as usize,
            fitting,
            overscroll: beyond - shift,
        }
    }

    pub fn top(&self) -> u8 {
        self.range.1.saturating_sub(self.top_row as u8)
    }

    pub fn shows(&self, midi: u8) -> bool {
        let (lo, top) = (self.range.0, self.top());
        (lo..=top).contains(&midi) && usize::from(top - midi) < self.fitting
    }
}

impl App {
    pub(super) fn build_pattern_view(
        &self,
        target: PatternViewTarget<'_>,
        snapshot: &AudioSnapshot,
    ) -> PatternDeckView {
        let PatternViewTarget {
            state,
            node_id,
            scope,
            focused,
            pinned,
        } = target;
        let selection = state.position.selection();
        let cursor = state.position.step();
        let note_voice = state.position.voice();
        let source_cursor = state.position.source();
        let zoom = state.pattern_zoom();
        let step_scroll = state.pattern_step_scroll;
        let free_pan = state.pattern_free_pan;
        let material = state.material;
        let project = self.project();
        let fallback_step = material.occurrence.map_or_else(
            || self.live_query_time(snapshot).max(0.0).floor() as u64,
            |at| u64::from(at.song_step),
        );
        let key_for_step = |step_index: usize| -> (u8, &[i8]) {
            match scope {
                EditScope::Placement(pid) => self
                    .block(pid)
                    .and_then(|block| {
                        let pl = block.as_play()?;
                        let song_step =
                            (i64::from(pl.start_step) + step_index as i64).max(0) as u64;
                        let owner =
                            project.conductor_owner(song_step, pl.context, block.home.instance());
                        Some(project.key_for(song_step, owner))
                    })
                    .unwrap_or_else(|| project.key_at(fallback_step)),
                EditScope::Definition => project.key_at(fallback_step),
            }
        };
        let (key_root, key_scale) = key_for_step(cursor);
        let prefers_flats = key_prefers_flats(key_root, key_scale);
        let root_pc = key_root % 12;
        let mut scale_pcs = [false; 12];
        for &interval in key_scale {
            let pc = (i16::from(key_root) + i16::from(interval)).rem_euclid(12) as usize;
            scale_pcs[pc] = true;
        }
        let meter = self.material_meter(material.occurrence);
        let steps_per_bar = meter.steps_per_bar();
        let steps_per_beat = meter.steps_per_beat();
        let Some(node) = node_id.and_then(|id| self.node(id)) else {
            return PatternDeckView {
                empty: true,
                node_id: None,
                name: "PATTERN".into(),
                kind_label: String::new(),
                scope_label: String::new(),
                editable_literal: false,
                is_variation: false,
                bypassed: false,
                pointer_count: 0,
                is_placement_scope: false,
                zoom,
                period: steps_per_bar,
                steps_per_bar,
                steps_per_beat,
                page_start: 0,
                page_steps: steps_per_bar,
                cursor: 0,
                phrase_bloom_active: false,
                selected_voice: 0,
                voice_readout: None,
                focused,
                root_note: note_name_in_key(key_root, prefers_flats),
                scale_name: scale_label(key_scale),
                scale_short_name: scale_short_label(key_scale),
                root_pc,
                prefers_flats,
                scale_pcs,
                playback_status: String::new(),
                playheads: Vec::new(),
                sources: Vec::new(),
                consumers: Vec::new(),
                selected_step_range: None,
                selected_pitch_range: None,
                selected_notes: Vec::new(),
                material_rack: None,
                transform_stage: None,
                content: PatternContentView::Empty,
            };
        };

        let length = self.length_of(Some(node.id), scope).max(1);
        let (visible_steps, effective_zoom) = Self::pattern_window(length, steps_per_bar, zoom);
        let observed_step = self.observed_transport_step(snapshot);
        let mut request = self.playback_request_of(Some(node.id), scope, observed_step);
        if snapshot.playing {
            if let Some(req) = &mut request {
                match &mut req.clock {
                    PlaybackClock::Song { step } | PlaybackClock::Audition { step, .. } => {
                        *step += f64::from(snapshot.step_fraction.clamp(0.0, 0.9999));
                    }
                    PlaybackClock::PastEnd => {}
                }
            }
        }
        let projection = request.and_then(|req| {
            playback::pattern_playback_live(
                project,
                self.flags(),
                self.live_projection(observed_step),
                req,
            )
            .ok()
        });
        let page = request.zip(projection.as_ref()).and_then(|(req, proj)| {
            self.session()
                .follow()
                .pattern_page_from_projection(req, proj, cursor, visible_steps)
                .ok()
        });
        // Only active Follow may move an unfocused, unpinned tile. Keep its
        // independent scroll origin intact when pinning or suspending Follow.
        let follow_active = self.session().follow().active();
        let local_viewport = if focused {
            !follow_active
                && free_pan
                && Some(node.id) == self.selected_node()
                && scope == self.workspace().pattern_scope()
        } else {
            pinned || !follow_active
        };
        let page_start = if local_viewport {
            step_scroll.min(length.saturating_sub(visible_steps))
        } else {
            page.map_or((cursor / visible_steps) * visible_steps, |p| p.start)
                .min(length.saturating_sub(1))
        };
        let page_steps = visible_steps.min(length.saturating_sub(page_start)).max(1);

        let markers = projection.map(|p| p.markers).unwrap_or_default();

        let values = matches!(project.node_type(node.id), Ok(NodeType::Values(_)));
        let mut value_context = project.definition_context();
        if let Some(PlaybackClock::Song { step }) = request
            .map(|r| r.clock)
            .filter(|_| snapshot.playing && values)
        {
            let song_step = step.floor() as u64;
            value_context.song_step = Some(song_step);
            value_context.override_scope = project.override_scope_at(song_step);
            value_context.live_values = self.live_projection(observed_step).live_values;
        }
        let value_at = |t| project.value_at_in(node.id, t, value_context);
        let playheads: Vec<PatternPlayhead> = markers
            .iter()
            .map(|m| {
                let position = m.position;
                PatternPlayhead {
                    position,
                    value: if values {
                        m.value.or_else(|| value_at(position).ok())
                    } else {
                        None
                    },
                    kind: m.kind,
                    local_exception: m.local_exception,
                }
            })
            .collect();

        let playback_status = self.pattern_playback_status(
            node.id,
            scope,
            request.map(|r| r.clock),
            &markers,
            snapshot.playing,
        );

        let raw_sources = node.body.sources();
        let active_source = source_cursor.min(raw_sources.len().saturating_sub(1));
        let sources: Vec<PatternSourceChip> = raw_sources
            .into_iter()
            .enumerate()
            .map(|(i, id)| {
                let (kind_label, bypassed) = self.node(id).map_or_else(Default::default, |n| {
                    let mut summary = n.body.summary();
                    let bypassed = n.body.is_bypassed();
                    if bypassed {
                        summary.push_str(" (bypassed)");
                    }
                    (summary, bypassed)
                });
                PatternSourceChip {
                    id,
                    name: self.project().node_name(id),
                    kind_label,
                    bypassed,
                    selected: i == active_source,
                }
            })
            .collect();

        let is_variation = matches!(node.body, NodeBody::Variation { .. });
        let is_placement_scope = matches!(scope, EditScope::Placement(_));

        let placement_exceptions: Vec<u32> = match scope {
            EditScope::Placement(pid) => self
                .placement(pid)
                .map(|(_, pl)| pl.exceptions.iter().map(|e| e.step).collect())
                .unwrap_or_default(),
            EditScope::Definition => Vec::new(),
        };
        let variation_changes: Vec<u32> = match &node.body {
            NodeBody::Variation { changes, .. } if !is_placement_scope => {
                changes.iter().map(|c| c.step).collect()
            }
            _ => Vec::new(),
        };

        let content = match &node.body {
            NodeBody::Values {
                unit,
                mode,
                points,
                period,
            } => {
                let (low, high) = if *unit == ValueUnit::Degrees {
                    let mut lo = -7.0_f32;
                    let mut hi = 7.0_f32;
                    for pt in points {
                        lo = lo.min(pt.value - 1.0);
                        hi = hi.max(pt.value + 1.0);
                    }
                    (lo, hi)
                } else {
                    (0.0_f32, 1.0_f32)
                };
                let visible_points: Vec<_> = points
                    .iter()
                    .filter(|p| {
                        let s = p.step as usize;
                        s >= page_start && s < page_start + page_steps
                    })
                    .map(|p| ((p.step as usize - page_start) as f64, p.value))
                    .collect();
                let at = |step: usize| {
                    cadence_core::material::eval_value_points(*period, *mode, points, step as f64)
                        .unwrap_or_default()
                };
                let curve = project
                    .value_trace(
                        node.id,
                        page_start,
                        page_steps,
                        points.len() + 1,
                        project.definition_context(),
                    )
                    .unwrap_or(ValueTrace::DetailLimit);
                let cursor_value = at(cursor);
                let cursor_authored = points.iter().any(|p| p.step as usize == cursor);
                PatternContentView::Values {
                    unit: *unit,
                    mode: *mode,
                    range: (low, high),
                    curve,
                    points: visible_points,
                    cursor_value,
                    cursor_authored,
                }
            }
            _ => match self.value_of(Some(node.id), scope, page_start) {
                Ok(NodeValue::Rhythm(_)) => {
                    let mut steps = Vec::with_capacity(page_steps);
                    for step_index in page_start..page_start + page_steps {
                        let active = matches!(
                            self.value_of(Some(node.id), scope, step_index),
                            Ok(NodeValue::Rhythm(true))
                        );
                        steps.push(PatternRhythmStep {
                            step_index,
                            active,
                            selected: step_index == cursor,
                        });
                    }
                    PatternContentView::Rhythm { steps }
                }
                Ok(NodeValue::Value(_)) => {
                    let unit = match project.node_type(node.id) {
                        Ok(NodeType::Values(u)) => u,
                        _ => ValueUnit::Normalized,
                    };
                    let mode = project.value_mode(node.id).unwrap_or(ValueMode::Hold);
                    const MAX_INTERVALS: usize = 2048;
                    let curve = project
                        .value_trace(
                            node.id,
                            page_start,
                            page_steps,
                            MAX_INTERVALS,
                            value_context,
                        )
                        .unwrap_or(ValueTrace::DetailLimit);
                    let mut points = Vec::new();
                    let (mut lo, mut hi) = if unit == ValueUnit::Degrees {
                        (-7.0_f32, 7.0_f32)
                    } else {
                        (0.0_f32, 1.0_f32)
                    };
                    if unit == ValueUnit::Degrees {
                        let mut include = |v: f32| {
                            lo = lo.min(v - 1.);
                            hi = hi.max(v + 1.);
                        };
                        match &curve {
                            ValueTrace::Path(vertices) => {
                                for &(_, v) in vertices {
                                    include(v);
                                }
                            }
                            ValueTrace::Range { low, high } => {
                                include(*low);
                                include(*high);
                            }
                            ValueTrace::DetailLimit => {}
                        }
                    }
                    // Subtle derived markers are useful only when their columns are distinct.
                    let markers = if page_steps <= 256 && matches!(curve, ValueTrace::Path(_)) {
                        page_steps
                    } else {
                        0
                    };
                    for offset in 0..markers {
                        let step_index = page_start + offset;
                        let v = value_at(step_index as f64).unwrap_or(0.0);
                        if unit == ValueUnit::Degrees {
                            lo = lo.min(v - 1.0);
                            hi = hi.max(v + 1.0);
                        } else {
                            lo = lo.min(v);
                            hi = hi.max(v);
                        }
                        points.push((offset as f64, v));
                    }
                    if (hi - lo).abs() < 1e-4 {
                        hi = lo + 1.0;
                    }
                    let cursor_value = value_at(cursor as f64).unwrap_or(0.0);
                    PatternContentView::Values {
                        unit,
                        mode,
                        range: (lo, hi),
                        curve,
                        points,
                        cursor_value,
                        cursor_authored: false,
                    }
                }
                _ => {
                    let mut steps = Vec::with_capacity(page_steps);
                    let mut sub_notes = Vec::new();
                    let mut has_substep_detail = false;
                    let mut min_midi = 127u8;
                    let mut max_midi = 0u8;
                    let base_period = if is_variation {
                        project
                            .node_period(node.id)
                            .ok()
                            .unwrap_or(length as u64)
                            .max(1)
                    } else {
                        length as u64
                    };

                    for (rel, step_index) in (page_start..page_start + page_steps).enumerate() {
                        let (step_root, step_scale) = key_for_step(step_index);
                        let step_prefers_flats = key_prefers_flats(step_root, step_scale);
                        let events: Vec<NoteEvent> =
                            match self.value_of(Some(node.id), scope, step_index) {
                                Ok(NodeValue::Notes(evs)) => evs,
                                _ => Vec::new(),
                            };
                        let active = !events.is_empty();
                        let sorted_voices = crate::editing::step_voices_sorted_in_key(
                            step_root, step_scale, &events,
                        );
                        let clamped_voice = if sorted_voices.is_empty() {
                            0
                        } else {
                            note_voice.min(sorted_voices.len() - 1)
                        };
                        let voices: Vec<PatternVoiceView> = sorted_voices
                            .iter()
                            .enumerate()
                            .map(|(vi, v)| PatternVoiceView {
                                midi: v.midi,
                                note_name: v.name_in_key(step_prefers_flats),
                                velocity: v.properties.velocity.as_f32(),
                                gate: v.properties.gate.as_f32(),
                                is_root: v.slot.is_root(),
                                selected: step_index == cursor && vi == clamped_voice,
                            })
                            .collect();

                        let mut chord = Vec::new();
                        let (midi, velocity, gate) = if let Some(first) = events.first() {
                            let primary_midi = first.pitch.midi(step_root, step_scale);
                            min_midi = min_midi.min(primary_midi);
                            max_midi = max_midi.max(primary_midi);
                            for tone in &first.chord {
                                let cmidi = tone.pitch.midi(step_root, step_scale);
                                min_midi = min_midi.min(cmidi);
                                max_midi = max_midi.max(cmidi);
                                chord.push((cmidi, tone.velocity.as_f32(), tone.gate.as_f32()));
                            }
                            for extra in events.iter().skip(1) {
                                let emidi = extra.pitch.midi(step_root, step_scale);
                                min_midi = min_midi.min(emidi);
                                max_midi = max_midi.max(emidi);
                                chord.push((emidi, extra.velocity.as_f32(), extra.gate.as_f32()));
                                for tone in &extra.chord {
                                    let cmidi = tone.pitch.midi(step_root, step_scale);
                                    min_midi = min_midi.min(cmidi);
                                    max_midi = max_midi.max(cmidi);
                                    chord.push((cmidi, tone.velocity.as_f32(), tone.gate.as_f32()));
                                }
                            }
                            (primary_midi, first.velocity.as_f32(), first.gate.as_f32())
                        } else {
                            (step_root, 0.8, 1.0)
                        };

                        let first_cond = events.iter().find(|e| !e.condition.is_always());
                        let conditional = first_cond.is_some();
                        let condition_label =
                            first_cond.map_or_else(String::new, |e| e.condition.label());

                        let event_count = events.len();
                        let probability =
                            events.iter().map(|e| e.probability).fold(1.0_f32, f32::min);
                        let retrigger = events.iter().map(|e| e.retrigger).max().unwrap_or(1);
                        let event_badge =
                            format_step_event_badge(active, event_count, probability, retrigger);

                        let (overridden, inherited) = if is_placement_scope {
                            let ov = placement_exceptions.contains(&(step_index as u32));
                            (ov, !ov)
                        } else if is_variation {
                            let wrapped = (step_index as u64 % base_period) as u32;
                            let ov = variation_changes.contains(&wrapped);
                            (ov, !ov)
                        } else {
                            (false, false)
                        };

                        let authored_definition = matches!(scope, EditScope::Definition)
                            && matches!(
                                node.body,
                                NodeBody::Notes { .. } | NodeBody::Variation { .. }
                            );
                        let expand_retriggers =
                            (is_placement_scope && overridden) || authored_definition;
                        has_substep_detail |= events.len() > 1
                            || events.iter().any(|event| {
                                event.offset > 0.001 || (expand_retriggers && event.retrigger > 1)
                            });
                        append_sub_notes(
                            &mut sub_notes,
                            &sorted_voices,
                            &voices,
                            rel,
                            step_index,
                            step_index == cursor,
                            expand_retriggers,
                        );

                        let chord_symbol = if voices.len() >= 2 {
                            let voice_midis: Vec<u8> = voices.iter().map(|v| v.midi).collect();
                            analyze_chord(&voice_midis).map(|c| c.name_in_key(step_prefers_flats))
                        } else {
                            None
                        };

                        steps.push(PatternNoteStep {
                            step_index,
                            active,
                            midi,
                            note_name: note_name_in_key(midi, step_prefers_flats),
                            velocity,
                            gate,
                            chord,
                            voices,
                            chord_symbol,
                            overridden,
                            inherited,
                            conditional,
                            condition_label,
                            event_count,
                            probability,
                            retrigger,
                            event_badge,
                            selected: step_index == cursor,
                        });
                    }
                    if !has_substep_detail {
                        sub_notes.clear();
                    }
                    let node_rack = self.workspace().material_rack_destination(
                        project,
                        node.id,
                        scope,
                        Some(&state.material),
                    );
                    let kit_layout =
                        node_rack.and_then(|id| crate::navigation::kit_zone_layout(project, id));
                    let zone_labels = node_rack
                        .map(|id| crate::navigation::kit_zone_labels(project, id))
                        .unwrap_or_default();
                    if !zone_labels.is_empty() {
                        for st in &mut steps {
                            st.chord_symbol = None;
                        }
                    }
                    let ghost_notes = if state.bloom.ghosts_visible() && zone_labels.is_empty() {
                        self.collect_sibling_ghost_notes(
                            node.id,
                            scope,
                            state.material.occurrence,
                            page_start,
                            page_steps,
                            (&mut min_midi, &mut max_midi),
                        )
                    } else {
                        Vec::new()
                    };
                    let compose_halo = if focused {
                        self.build_pattern_compose_halo(
                            node.id, scope, page_start, page_steps, cursor, length,
                        )
                    } else {
                        None
                    };
                    if let Some(ref halo) = compose_halo {
                        min_midi = min_midi.min(halo.anchor_midi);
                        max_midi = max_midi.max(halo.anchor_midi);
                    }
                    let selected = selected_pitch(&steps);
                    let window = state
                        .position
                        .held_pitches(node.id, scope)
                        .unwrap_or_else(|| PitchWindow {
                            range: resolve_notes_pitch_range(
                                min_midi,
                                max_midi,
                                kit_layout.as_ref(),
                                key_root,
                            ),
                            center: state
                                .position
                                .clicked()
                                .filter(|click| {
                                    (click.node, click.scope, click.step, click.midi)
                                        == (node.id, scope, cursor, selected)
                                })
                                .map_or(
                                    selected.filter(|_| state.pattern_pitch_scroll == 0),
                                    |click| click.center,
                                ),
                        });
                    let tuplet_split_prompt =
                        compose_halo.is_some() && state.bloom.choosing_tuplet();
                    PatternContentView::Notes {
                        steps,
                        sub_notes,
                        ghost_notes,
                        ghosts_visible: state.bloom.ghosts_visible(),
                        compose_halo,
                        tuplet_split_prompt,
                        pitch_range: window.range,
                        pitch_center: window.center,
                        zone_labels,
                    }
                }
            },
        };

        let pointer_counts = project.pointer_counts();
        let pointer_count = pointer_counts.get(&node.id).copied().unwrap_or(0);
        let (selected_voice, voice_readout) = match self.value_of(Some(node.id), scope, cursor) {
            Ok(NodeValue::Notes(evs)) if !evs.is_empty() => {
                let voices = crate::editing::step_voices_sorted_in_key(key_root, key_scale, &evs);
                let idx = if voices.is_empty() {
                    0
                } else {
                    note_voice.min(voices.len() - 1)
                };
                (
                    idx,
                    crate::editing::format_voice_readout(&voices, idx, prefers_flats),
                )
            }
            _ => (0, None),
        };

        let consumers = if matches!(content, PatternContentView::Values { .. }) {
            self.values_node_consumers(node.id)
        } else {
            Vec::new()
        };

        let editable_literal = matches!(
            node.body,
            NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. }
        );
        let bypassed = node.body.is_bypassed();
        let mut kind_summary = node.body.summary();
        if bypassed {
            kind_summary.push_str(" (bypassed)");
        }

        let (selected_step_range, selected_pitch_range, selected_notes) =
            if selection.matches_context(Some(node.id), scope) {
                (
                    selection.step_range,
                    selection.note_box.map(|(_, pr)| pr),
                    selection.selected_notes.iter().copied().collect(),
                )
            } else {
                (None, None, Vec::new())
            };

        let rack = self.build_material_rack_view(
            node.id,
            scope,
            cursor,
            page_start,
            page_steps,
            material,
            &pointer_counts,
            &key_for_step,
            snapshot,
        );
        let named_scope = |label: &str, context: &Option<(Id, String)>| {
            context
                .as_ref()
                .map_or_else(|| label.to_owned(), |(_, name)| format!("{label} · {name}"))
        };
        let scope_label = match rack.edit_scope {
            MaterialEditScope::ThisVisit(_) => named_scope("Visit", &rack.available_visit),
            MaterialEditScope::SharedSection(_) => named_scope("Section", &rack.available_section),
            MaterialEditScope::PlacementLocal(_) => "Local steps".into(),
            MaterialEditScope::SharedSource => match (is_variation, pointer_count >= 2) {
                (true, true) => "SHARED VARIATION",
                (true, false) => "VARIATION",
                (false, true) => "SHARED DEFINITION",
                (false, false) => "DEFINITION",
            }
            .into(),
        };
        let material_rack = Some(Box::new(rack));
        let output_pitch_range = match &content {
            PatternContentView::Notes { pitch_range, .. } => Some(*pitch_range),
            _ => None,
        };
        let transform_stage = self
            .build_transform_stage_view(
                node.id,
                page_start,
                page_steps,
                output_pitch_range,
                &key_for_step,
                snapshot,
            )
            .map(Box::new);

        PatternDeckView {
            empty: false,
            node_id: Some(node.id),
            name: node.display_name(),
            kind_label: kind_summary,
            scope_label,
            editable_literal,
            is_variation,
            bypassed,
            pointer_count,
            is_placement_scope,
            zoom: effective_zoom,
            period: length,
            steps_per_bar,
            steps_per_beat,
            page_start,
            page_steps,
            cursor,
            phrase_bloom_active: focused && self.is_compose_halo_active(),
            selected_voice,
            voice_readout,
            focused,
            root_note: note_name_in_key(key_root, prefers_flats),
            scale_name: scale_label(key_scale),
            scale_short_name: scale_short_label(key_scale),
            root_pc,
            prefers_flats,
            scale_pcs,
            playback_status,
            playheads,
            sources,
            consumers,
            selected_step_range,
            selected_pitch_range,
            selected_notes,
            material_rack,
            transform_stage,
            content,
        }
    }

    /// The pitches the focused Notes lens shows, and the one that is selected.
    fn shown_pitches(&self) -> Option<(PitchWindow, Option<u8>)> {
        let workspace = self.workspace();
        let shown = self.build_pattern_view(
            PatternViewTarget {
                state: workspace.pattern_state(),
                node_id: self.selected_node(),
                scope: workspace.pattern_scope(),
                focused: true,
                pinned: false,
            },
            &AudioSnapshot::default(),
        );
        let PatternContentView::Notes {
            steps,
            pitch_range,
            pitch_center,
            ..
        } = shown.content
        else {
            return None;
        };
        let window = PitchWindow {
            range: pitch_range,
            center: pitch_center,
        };
        Some((window, selected_pitch(&steps)))
    }

    /// Hold the pitches the focused Notes lens shows, so editing a note never moves the rows under
    /// the pointer.
    pub(crate) fn hold_shown_pitches(&mut self) {
        let scope = self.workspace().pattern_scope();
        let Some(node) = self.selected_node().filter(|_| !self.pitches_held()) else {
            return;
        };
        if let Some((window, _)) = self.shown_pitches() {
            self.workspace_mut().hold_pitches(node, scope, window);
        }
    }

    /// Do what a key or controller asks. If that chooses another note and an earlier drag or scroll
    /// has left it out of view, fit the lens to the phrase again.
    pub(crate) fn showing_chosen_note<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.chosen_note();
        let done = act(self);
        let after = self.chosen_note();
        if before != after && after.is_some_and(|note| !note.shown) {
            self.workspace_mut().reset_pitch_viewport();
        }
        done
    }

    /// The selected note, while the Notes lens is held or scrolled.
    fn chosen_note(&self) -> Option<ChosenNote> {
        let node = self.selected_node()?;
        let state = self.workspace().pattern_state();
        let scroll = state.pattern_pitch_scroll;
        if scroll == 0 && !self.pitches_held() {
            return None;
        }
        let (PitchWindow { range, center }, midi) = self.shown_pitches()?;
        let midi = midi?;
        let rows = usize::from(range.1.saturating_sub(range.0)) + 1;
        let height = state
            .roll_height
            .unwrap_or_else(|| RollHeight::new(rows as f32));
        let fitting = height.fitting(rows, state.pattern_v_zoom());
        Some(ChosenNote {
            node,
            step: self.cursor(),
            midi,
            shown: PitchRows::new(range, center, fitting, scroll).shows(midi),
        })
    }

    /// Select notes with the pointer, leaving the rows where they are.
    pub(crate) fn click_notes<T>(&mut self, select: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.shown_pitches();
        let selected = select(self);
        if let (Some(node), Some((window, _)), Some((_, midi))) =
            (self.selected_node(), before, self.shown_pitches())
        {
            let click = ClickedNote {
                node,
                scope: self.workspace().pattern_scope(),
                step: self.cursor(),
                midi,
                center: window.center,
            };
            self.workspace_mut().remember_click(click);
        }
        selected
    }

    #[allow(clippy::too_many_arguments)]
    fn build_material_rack_view<'a>(
        &self,
        focused_id: Id,
        scope: EditScope,
        cursor: usize,
        page_start: usize,
        page_steps: usize,
        material: MaterialRackState,
        pointer_counts: &HashMap<Id, usize>,
        key_for_step: &impl Fn(usize) -> (u8, &'a [i8]),
        snapshot: &AudioSnapshot,
    ) -> MaterialRackView {
        let project = self.project();
        let available_placement = self.available_pattern_placement(focused_id, scope, &material);
        let visit_inst_id = material
            .occurrence
            .and_then(|at| at.visit)
            .filter(|&iid| project.instance(iid).is_some())
            .or_else(|| {
                available_placement
                    .and_then(|pid| self.block(pid))
                    .and_then(|b| b.home.instance())
                    .map(|ia| ia.id)
            })
            .or_else(|| self.section_at_cursor().map(|s| s.instance));

        let available_visit =
            visit_inst_id.and_then(|id| self.song_form().visit_label(id).map(|label| (id, label)));

        let available_section = visit_inst_id
            .and_then(|iid| project.instance(iid))
            .and_then(|inst| project.section(inst.section))
            .map(|sec| (sec.id, sec.name.clone()));

        let edit_scope = match scope {
            EditScope::Placement(pid) => MaterialEditScope::PlacementLocal(pid),
            EditScope::Definition => match material.edit_scope {
                MaterialEditScope::ThisVisit(iid) if project.instance(iid).is_some() => {
                    MaterialEditScope::ThisVisit(iid)
                }
                MaterialEditScope::SharedSection(sid) if project.section(sid).is_some() => {
                    MaterialEditScope::SharedSection(sid)
                }
                _ => MaterialEditScope::SharedSource,
            },
        };

        let override_scope = edit_scope.override_scope();

        let output_node_id = material
            .with_scope(edit_scope)
            .output_for(project, focused_id);
        let output_name = self.project().node_name(output_node_id);

        let (key_root, key_scale) = key_for_step(cursor);
        let query_step = material.occurrence.map_or_else(
            || self.live_query_time(snapshot).max(0.0).floor() as u64,
            |at| u64::from(at.song_step),
        );
        let eval_ctx = EvalContext {
            root_midi: key_root,
            scale: key_scale,
            harmony: 0,
            song_step: Some(query_step),
            context_mode: ContextMode::Follow,
            sheet_owner: None,
            override_scope,
            live_values: self.session().performance().live_values(),
        };

        // Follow every stage allowed by the material graph depth bound.
        let mut chain_rev: Vec<(Id, Id, Option<NodeOverrideScope>)> = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = Some(output_node_id);
        while let Some(authored) = cur {
            if chain_rev.len() >= cadence_core::material::MAX_DEPTH {
                break;
            }
            let (effective, ov_scope) = project.resolve_node_override(override_scope, authored);
            if !seen.insert(effective) {
                break;
            }
            chain_rev.push((authored, effective, ov_scope));
            cur = self.node(effective).and_then(|n| match &n.body {
                NodeBody::Apply { main, .. } => Some(*main),
                NodeBody::Variation { base, .. } => Some(*base),
                _ => None,
            });
        }
        chain_rev.reverse();

        let make_chip = |authored: Id,
                         effective: Id,
                         ov_scope: Option<NodeOverrideScope>,
                         is_output: bool,
                         is_side_source: bool|
         -> MaterialStageChipView {
            let period = self.node_period(effective).max(1);
            let stream_kind = project
                .node_type_in(effective, override_scope)
                .map(MaterialStreamKind::from_node_type)
                .unwrap_or(MaterialStreamKind::Notes);
            let name = project.node_name(effective);
            let (kind_tag, detail, bypassed, can_bypass) = self.node(effective).map_or_else(
                || ("NODE", String::new(), false, false),
                |n| {
                    (
                        stage_kind_tag(&n.body),
                        stage_detail(&n.body, period),
                        n.body.is_bypassed(),
                        matches!(n.body, NodeBody::Apply { .. }),
                    )
                },
            );
            let override_badge = match ov_scope {
                Some(NodeOverrideScope::Instance(_)) => Some("VISIT"),
                Some(NodeOverrideScope::Section(_)) => Some("SEC"),
                None => None,
            };
            let pinned_monitor = material.monitor_pinned(effective, is_output);
            let mini_activity = match material.tab {
                MaterialRackTab::Panel => {
                    self.evaluate_mini_activity(effective, page_start, page_steps, &eval_ctx)
                }
                MaterialRackTab::Patchbay => Vec::new(),
            };
            MaterialStageChipView {
                authored_id: authored,
                id: effective,
                name,
                kind_tag,
                detail,
                stream_kind,
                bypassed,
                can_bypass: can_bypass && edit_scope.local_placement().is_none(),
                pointer_count: pointer_counts.get(&effective).copied().unwrap_or(0),
                active: effective == focused_id || authored == focused_id,
                is_output,
                is_side_source,
                pinned_monitor,
                override_badge,
                mini_activity,
            }
        };

        let mut stages: Vec<MaterialStageChipView> = chain_rev
            .iter()
            .map(|&(authored, effective, ov_scope)| {
                make_chip(
                    authored,
                    effective,
                    ov_scope,
                    authored == output_node_id,
                    false,
                )
            })
            .collect();

        // If the focused stage lives on a side-input branch (e.g. Harmony Degrees or Rhythm Mask),
        // include it as a marked branch chip right next to the primary chain so it stays selectable.
        let mut focused_authored_id = focused_id;
        if let Some(found) = stages.iter().find(|s| s.active) {
            focused_authored_id = found.authored_id;
        } else {
            let (eff, ov) = project.resolve_node_override(override_scope, focused_id);
            stages.insert(0, make_chip(focused_id, eff, ov, false, true));
        }

        // Typed side-input pills for the currently focused transform stage.
        let mut side_inputs = Vec::new();
        if let Some(focused_node) = self.node(focused_id) {
            if matches!(focused_node.body, NodeBody::Apply { .. }) {
                for (side_index, (authored_side, role_label)) in focused_node
                    .body
                    .source_roles()
                    .into_iter()
                    .skip(1)
                    .enumerate()
                {
                    let (eff_side, ov_scope) =
                        project.resolve_node_override(override_scope, authored_side);
                    let stream_kind = project
                        .node_type_in(eff_side, override_scope)
                        .map(MaterialStreamKind::from_node_type)
                        .unwrap_or(MaterialStreamKind::Normalized);
                    let (name, kind_tag) = self.node(eff_side).map_or_else(
                        || ("Missing".into(), "NODE"),
                        |n| (n.display_name(), stage_kind_tag(&n.body)),
                    );
                    let override_badge = match ov_scope {
                        Some(NodeOverrideScope::Instance(_)) => Some("VISIT"),
                        Some(NodeOverrideScope::Section(_)) => Some("SEC"),
                        None => None,
                    };
                    side_inputs.push(MaterialSideInputPillView {
                        side_index,
                        role_label,
                        authored_id: authored_side,
                        id: eff_side,
                        name,
                        kind_tag,
                        stream_kind,
                        override_badge,
                    });
                }
            }
        }

        // Check whether the focused stage currently has a scoped override active in `edit_scope`.
        let has_active_scope_override = match edit_scope {
            MaterialEditScope::ThisVisit(iid) => project.instance(iid).is_some_and(|inst| {
                inst.node_overrides
                    .iter()
                    .any(|&(t, r)| t == focused_authored_id || r == focused_id)
            }),
            MaterialEditScope::SharedSection(sid) => project.section(sid).is_some_and(|sec| {
                sec.node_overrides
                    .iter()
                    .any(|&(t, r)| t == focused_authored_id || r == focused_id)
            }),
            _ => false,
        };

        let uses_count = self.material_uses(focused_id).len();

        // Collapsible `Trace step` provenance ribbon powered by `cadence-core` trace APIs.
        let (trace_summary, trace_ribbon) = if material.trace_open {
            self.build_material_trace_ribbon(
                output_node_id,
                focused_id,
                cursor,
                material,
                &eval_ctx,
                key_for_step,
            )
        } else {
            (None, Vec::new())
        };

        // Lens-level live bottom monitors (`Placement Out` + up to 2 user-pinned stages).
        let mut monitors = Vec::new();
        if material.output_pinned()
            && (material.occurrence.is_some() || output_node_id != focused_id)
        {
            if let Some(at) = material.occurrence {
                if let Some(strip) = self.placement_output_monitor(at, page_steps) {
                    monitors.push(strip);
                }
            } else if let Some(m) = self.build_material_monitor_strip(
                output_node_id,
                "OUT",
                true,
                page_start,
                page_steps,
                &eval_ctx,
                key_for_step,
            ) {
                monitors.push(m);
            }
        }
        for pinned_id in material.pinned_stages() {
            if pinned_id != focused_id
                && pinned_id != output_node_id
                && !monitors.iter().any(|m| m.id == pinned_id)
            {
                if let Some(m) = self.build_material_monitor_strip(
                    pinned_id,
                    "PIN",
                    false,
                    page_start,
                    page_steps,
                    &eval_ctx,
                    key_for_step,
                ) {
                    monitors.push(m);
                }
            }
        }

        // Material Patchbay DAG view (computed lazily only when `tab == Patchbay`).
        let patchbay = (material.tab == MaterialRackTab::Patchbay).then(|| {
            let mut graph = self.build_material_patchbay_view(
                output_node_id,
                focused_id,
                &stages,
                material.with_scope(edit_scope),
                pointer_counts,
                &eval_ctx,
            );
            if let Some((ctx, step)) = self.patchbay_clock(
                output_node_id,
                material.occurrence,
                cursor,
                eval_ctx,
                snapshot,
            ) {
                graph.sample(project, &ctx, step);
            }
            graph
        });

        MaterialRackView {
            destination: material
                .occurrence
                .and_then(|at| super::SoundDestination::for_lane(project, at.lane)),
            tab: material.tab,
            output_node_id,
            output_name,
            focused_stage_id: focused_id,
            focused_authored_id,
            stages,
            side_inputs,
            edit_scope,
            available_section,
            available_visit,
            available_placement,
            has_active_scope_override,
            uses_count,
            trace_open: material.trace_open,
            trace_summary,
            trace_ribbon,
            pin_output_monitor: material.output_pinned(),
            monitors,
            patchbay,
        }
    }

    /// Placement Out follows the audible sheet, even while inspecting the
    /// shared source, an intermediate stage, or a masked passage.
    fn placement_output_monitor(
        &self,
        at: crate::layout::MaterialOccurrence,
        visible_steps: usize,
    ) -> Option<MaterialMonitorStripView> {
        let project = self.project();
        let lane = project.lane(at.lane)?;
        let block = project.block(at.placement, at.visit)?;
        let placement = block.as_play()?;
        let start = placement.start_step.max(0) as u32;
        let end = placement.end_step()?.max(0) as u32;
        // The output is on the occurrence clock. Keep four bars of surrounding
        // context at close zoom, and widen the window with the inspected stage.
        let meter = self.material_meter(Some(at));
        let width = visible_steps.max(meter.steps_per_bar() * 4) as u32;
        let page = start + at.song_step.saturating_sub(start) / width * width;
        let sheets = project.sheets();
        let mut notes = Vec::new();
        let mut pitches = Vec::new();
        for step in page..end.min(page.saturating_add(width)) {
            notes.clear();
            if let Some(played) = sheets
                .at(lane.id, u64::from(step))
                .filter(|p| p.id() == at.placement)
            {
                if let Some(place) = played.as_play() {
                    project
                        .placement_notes_at(
                            lane,
                            place,
                            played.instance,
                            played.from,
                            step,
                            self.session().performance().live_values(),
                            &mut notes,
                        )
                        .ok()?;
                }
            }
            pitches.push(notes.first().map(|n| n.midi));
        }
        let node = project.node(placement.node)?;
        Some(MaterialMonitorStripView {
            id: node.id,
            name: node.display_name(),
            badge: "OUT",
            kind_label: kind_label(&node.body),
            stream_kind: MaterialStreamKind::Notes,
            period: placement.length_steps as usize,
            is_output: true,
            kind: Self::pitch_preview(pitches),
        })
    }

    fn pitch_preview(midis: Vec<Option<u8>>) -> SourcePreviewKind {
        let lo = midis.iter().flatten().min().copied().unwrap_or(0);
        let hi = midis.iter().flatten().max().copied().unwrap_or(lo);
        let span = f32::from(hi.saturating_sub(lo).max(1));
        SourcePreviewKind::Notes(
            midis
                .into_iter()
                .map(|v| v.map(|m| f32::from(m - lo) / span))
                .collect(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_material_monitor_strip<'a>(
        &self,
        node_id: Id,
        badge: &'static str,
        is_output: bool,
        page_start: usize,
        page_steps: usize,
        eval_ctx: &EvalContext<'_>,
        key_for_step: &impl Fn(usize) -> (u8, &'a [i8]),
    ) -> Option<MaterialMonitorStripView> {
        let project = self.project();
        let (eff_id, _) = project.resolve_node_override(eval_ctx.override_scope, node_id);
        let node = self.node(eff_id)?;
        let node_ty = project.node_type_in(eff_id, eval_ctx.override_scope).ok()?;
        let kind =
            self.evaluate_preview_kind(eff_id, page_start, page_steps, eval_ctx, key_for_step)?;
        Some(MaterialMonitorStripView {
            id: eff_id,
            name: node.display_name(),
            badge,
            kind_label: kind_label(&node.body),
            stream_kind: MaterialStreamKind::from_node_type(node_ty),
            period: self.node_period(eff_id).max(1),
            is_output,
            kind,
        })
    }

    fn evaluate_preview_kind<'a>(
        &self,
        node_id: Id,
        page_start: usize,
        page_steps: usize,
        eval_ctx: &EvalContext<'_>,
        key_for_step: &impl Fn(usize) -> (u8, &'a [i8]),
    ) -> Option<SourcePreviewKind> {
        let project = self.project();
        let steps = page_steps.max(1);
        match project
            .node_type_in(node_id, eval_ctx.override_scope)
            .ok()?
        {
            NodeType::Rhythm => {
                let hits = (0..steps)
                    .map(|i| {
                        project
                            .evaluate_node_in(eval_ctx, node_id, (page_start + i) as i64)
                            .is_ok_and(|v| v.active())
                    })
                    .collect();
                Some(SourcePreviewKind::Rhythm(hits))
            }
            NodeType::Values(_) => {
                let raw: Vec<f32> = (0..steps)
                    .map(|i| {
                        match project.evaluate_node_in(eval_ctx, node_id, (page_start + i) as i64) {
                            Ok(NodeValue::Value(v)) => v,
                            _ => 0.0,
                        }
                    })
                    .collect();
                let lo = raw.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = raw.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let span = (hi - lo).max(1e-4);
                let norm = raw
                    .into_iter()
                    .map(|v| ((v - lo) / span).clamp(0.0, 1.0))
                    .collect();
                Some(SourcePreviewKind::Values(norm))
            }
            NodeType::Notes => {
                let mut midis = Vec::with_capacity(steps);
                for i in 0..steps {
                    let (step_root, step_scale) = key_for_step(page_start + i);
                    let m = match project.evaluate_node_in(
                        eval_ctx,
                        node_id,
                        (page_start + i) as i64,
                    ) {
                        Ok(NodeValue::Notes(evs)) => {
                            evs.first().map(|ev| ev.pitch.midi(step_root, step_scale))
                        }
                        _ => None,
                    };
                    midis.push(m);
                }
                Some(Self::pitch_preview(midis))
            }
        }
    }

    fn evaluate_mini_activity(
        &self,
        node_id: Id,
        page_start: usize,
        page_steps: usize,
        eval_ctx: &EvalContext<'_>,
    ) -> Vec<f32> {
        const BARS: usize = 8;
        let count = page_steps.min(BARS);
        (0..count)
            .map(|bar| {
                let step = page_start + bar * page_steps / count;
                self.project()
                    .evaluate_node_in(eval_ctx, node_id, step as i64)
                    .ok()
                    .as_ref()
                    .and_then(material_level)
                    .unwrap_or_default()
            })
            .collect()
    }

    fn build_material_trace_ribbon<'a>(
        &self,
        output_node_id: Id,
        focused_id: Id,
        cursor: usize,
        material: MaterialRackState,
        eval_ctx: &EvalContext<'_>,
        key_for_step: &impl Fn(usize) -> (u8, &'a [i8]),
    ) -> (Option<String>, Vec<MaterialTraceStageView>) {
        let project = self.project();
        let (key_root, key_scale) = key_for_step(cursor);
        let prefers_flats = key_prefers_flats(key_root, key_scale);

        let (summary, stages) = if let Some(at) = material.occurrence {
            let Ok(trace) = project.trace_step(
                at.lane,
                at.song_step,
                self.session().performance().live_values(),
            ) else {
                return (Some("Placement unavailable".into()), Vec::new());
            };
            let resolution = match trace.resolution {
                StepResolution::Sounded => "Sounded",
                StepResolution::MaterialRest => "Rest",
                StepResolution::ExplicitSilence { .. } => "Explicit silence",
                StepResolution::Empty => "Empty",
            };
            let position = project.bar_map().format_pos(u64::from(at.song_step));
            (format!("{position} · {resolution}"), trace.stages)
        } else {
            let Ok(stages) = project.trace_node_chain(eval_ctx, output_node_id, cursor as i64)
            else {
                return (None, Vec::new());
            };
            (format!("Pattern step {}", cursor + 1), stages)
        };
        let ribbon = stages
            .into_iter()
            .map(|stage| {
                let id = stage.effective_node;
                let kind_tag = self.node(id).map_or("NODE", |n| stage_kind_tag(&n.body));
                let muted_here =
                    stage.input.as_ref().is_some_and(|i| i.active()) && !stage.output.active();
                let status_text = if stage.bypassed {
                    "bypassed".into()
                } else {
                    format_trace_node_value(&stage.output, key_root, key_scale, prefers_flats)
                };
                // The ribbon's header uses song time. Stage buttons navigate
                // the editor's local period, including wrapped negative pickups.
                let stage_step = project
                    .editor_step(id, stage.stage_time)
                    .unwrap_or_default();
                MaterialTraceStageView {
                    node_id: id,
                    name: stage.node_name,
                    kind_tag,
                    stage_step,
                    status_text,
                    muted_here,
                    active: id == focused_id,
                }
            })
            .collect();
        (Some(summary), ribbon)
    }

    /// A stopped rack inspects its bound use, or the definition cursor.
    /// During playback only the original visit may drive a held occurrence.
    fn patchbay_clock<'a>(
        &'a self,
        output: Id,
        occurrence: Option<crate::layout::MaterialOccurrence>,
        cursor: usize,
        edit_context: EvalContext<'a>,
        snapshot: &AudioSnapshot,
    ) -> Option<(EvalContext<'a>, i64)> {
        let project = self.project();
        let (lane, placement, song_step, reading) = if snapshot.playing {
            let observed = self.observed_transport_step(snapshot);
            let request =
                self.playback_request_of(Some(output), EditScope::Definition, observed)?;
            let playback = playback::pattern_playback_live(
                project,
                self.flags(),
                self.live_projection(observed),
                request,
            )
            .ok()?;
            let marker = playback.markers.iter().find(|marker| {
                occurrence.is_none_or(|at| {
                    marker.placement == Some(at.placement) && marker.lane == Some(at.lane)
                })
            })?;
            if marker.local_exception {
                return None;
            }
            let time = marker.source_time.floor() as i64;
            let (Some(lane), Some(placement)) = (marker.lane, marker.placement) else {
                return Some((edit_context, time));
            };
            (
                lane,
                placement,
                self.song_position_opt(observed)?,
                Some(time),
            )
        } else if let Some(at) = occurrence {
            (at.lane, at.placement, u64::from(at.song_step), None)
        } else {
            return Some((edit_context, cursor as i64));
        };
        let sheets = project.sheets();
        let played = sheets.at(lane, song_step)?;
        let place = played.as_play()?;
        let visit = played.instance.map(|owner| owner.id).or_else(|| {
            project
                .instance_at(song_step)
                .map(|(instance, _)| instance.id)
        });
        if place.id != placement || occurrence.is_some_and(|at| at.visit != visit) {
            return None;
        }
        let context =
            project.placement_context(place, played.instance, song_step, edit_context.live_values);
        Some((
            context,
            reading.unwrap_or_else(|| place.pattern_time(song_step as i64)),
        ))
    }

    fn build_material_patchbay_view(
        &self,
        output_node_id: Id,
        focused_id: Id,
        stages: &[MaterialStageChipView],
        material: MaterialRackState,
        pointer_counts: &HashMap<Id, usize>,
        eval_ctx: &EvalContext<'_>,
    ) -> MaterialPatchbayView {
        let project = self.project();
        let scope = eval_ctx.override_scope;
        let resolve = |id| project.resolve_node_override(scope, id).0;
        let output = resolve(output_node_id);
        let editable = material.edit_scope.local_placement().is_none();
        let stages: HashMap<_, _> = stages.iter().map(|s| (s.id, s)).collect();

        let mut positions: HashMap<Id, usize> = HashMap::new();
        let mut nodes: Vec<MaterialPatchbayNodeView> = Vec::new();
        let mut cables = Vec::new();
        let rows =
            MaterialRackState::patchbay_columns(project, output, scope, |node, col, row, ports| {
                let id = node.id;
                let bypassed = node.body.is_bypassed();
                let mut inputs = Vec::with_capacity(ports.len());
                for (index, &(source, role_label)) in ports.iter().enumerate() {
                    let Some(&source_index) = positions.get(&source) else {
                        continue;
                    };
                    let from = &nodes[source_index];
                    inputs.push(MaterialPatchbayPortView {
                        role_label,
                        stream_kind: from.stream_kind,
                        side_index: index.checked_sub(1).filter(|_| editable),
                    });
                    cables.push(MaterialPatchbayCableView {
                        from_node: source,
                        to_node: id,
                        from_col: from.col,
                        from_row: from.row,
                        to_col: col,
                        to_row: row,
                        to_input_index: index,
                        is_side_input: index > 0,
                        role_label,
                        stream_kind: from.stream_kind,
                        bypassed,
                        highlighted: source == focused_id || id == focused_id,
                    });
                }

                let stage = stages.get(&id);
                let stream_kind = stage.map_or_else(
                    || {
                        project
                            .node_type_in(id, scope)
                            .map(MaterialStreamKind::from_node_type)
                            .unwrap_or(MaterialStreamKind::Notes)
                    },
                    |s| s.stream_kind,
                );
                let is_output = id == output;
                positions.insert(id, nodes.len());
                nodes.push(MaterialPatchbayNodeView {
                    id,
                    name: node.display_name(),
                    kind_tag: stage_kind_tag(&node.body),
                    summary: node.body.summary(),
                    stream_kind,
                    col,
                    row,
                    pointer_count: pointer_counts.get(&id).copied().unwrap_or(0),
                    bypassed,
                    can_bypass: editable && matches!(node.body, NodeBody::Apply { .. }),
                    active: id == focused_id,
                    is_output,
                    pinned_monitor: material.monitor_pinned(id, is_output),
                    inputs,
                    activity: None,
                });
            });

        MaterialPatchbayView {
            viewport: material.patchbay_viewport(),
            col_count: rows.len(),
            nodes,
            cables,
            output_node_id: output,
        }
    }

    fn build_transform_stage_view<'a>(
        &self,
        node_id: Id,
        page_start: usize,
        page_steps: usize,
        output_pitch_range: Option<(u8, u8)>,
        key_for_step: &impl Fn(usize) -> (u8, &'a [i8]),
        snapshot: &AudioSnapshot,
    ) -> Option<TransformStageView> {
        let project = self.project();
        let node = self.node(node_id)?;
        let (is_apply, bypassed, op_label, mode_label, source_node_id) = match &node.body {
            NodeBody::Apply {
                op, bypassed, main, ..
            } => {
                let (op_lbl, mode_lbl) = match op {
                    TransformOp::Follow => ("Follow".into(), None),
                    TransformOp::Mask => ("Mask".into(), None),
                    TransformOp::Transpose { .. } => ("Transpose".into(), None),
                    TransformOp::Velocity { .. } => ("Velocity".into(), None),
                    TransformOp::Shape => ("Shape".into(), None),
                    TransformOp::Control { target } => (format!("Control · {target}"), None),
                    TransformOp::NotesFromValues { .. } => ("Notes From Values".into(), None),
                    TransformOp::TimeScale { num, den } => {
                        (format!("Time Scale ×{num}/{den}"), None)
                    }
                    TransformOp::Swing { .. } => ("Swing".into(), None),
                    TransformOp::Ratchet { .. } => ("Ratchet".into(), None),
                    TransformOp::Shift { .. } => ("Shift".into(), None),
                    TransformOp::Reverse => ("Reverse".into(), None),
                    TransformOp::Chance { .. } => ("Chance".into(), None),
                    TransformOp::Every { interval } => (format!("Every {interval}"), None),
                    TransformOp::Arp { mode, .. } => ("Arp".into(), Some(mode.label().to_string())),
                    TransformOp::RangeFold { .. } => ("Range Fold".into(), None),
                    TransformOp::Concat => ("Concat".into(), None),
                    TransformOp::Stack => ("Stack".into(), None),
                };
                (true, *bypassed, op_lbl, mode_lbl, *main)
            }
            NodeBody::Variation { base, changes } => (
                false,
                false,
                format!("Variation ({} Δ)", changes.len()),
                None,
                *base,
            ),
            _ => return None,
        };

        let (source_name, source_kind_label) = self.node(source_node_id).map_or_else(
            || ("Source".into(), String::new()),
            |src| (src.display_name(), src.body.summary()),
        );

        let steps = page_steps.max(1);
        let upstream_preview = match project.node_type(source_node_id).ok() {
            Some(NodeType::Rhythm) => {
                let hits = (0..steps)
                    .map(|i| {
                        project
                            .evaluate_node(source_node_id, (page_start + i) as i64)
                            .is_ok_and(|v| v.active())
                    })
                    .collect();
                TransformUpstreamPreview::Rhythm { hits }
            }
            Some(NodeType::Values(_)) => {
                let raw: Vec<f32> = (0..steps)
                    .map(
                        |i| match project.evaluate_node(source_node_id, (page_start + i) as i64) {
                            Ok(NodeValue::Value(v)) => v,
                            _ => 0.0,
                        },
                    )
                    .collect();
                let lo = raw.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = raw.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let span = (hi - lo).max(1e-4);
                let points = raw
                    .into_iter()
                    .map(|v| ((v - lo) / span).clamp(0.0, 1.0))
                    .collect();
                TransformUpstreamPreview::Values { points }
            }
            _ => {
                let mut notes = Vec::new();
                let mut lo = 127u8;
                let mut hi = 0u8;
                for i in 0..steps {
                    let (step_root, step_scale) = key_for_step(page_start + i);
                    if let Ok(NodeValue::Notes(evs)) =
                        project.evaluate_node(source_node_id, (page_start + i) as i64)
                    {
                        for ev in &evs {
                            let m = ev.pitch.midi(step_root, step_scale);
                            lo = lo.min(m);
                            hi = hi.max(m);
                            notes.push((i, m, ev.gate.as_f32()));
                            for ct in &ev.chord {
                                let cm = ct.pitch.midi(step_root, step_scale);
                                lo = lo.min(cm);
                                hi = hi.max(cm);
                                notes.push((i, cm, ct.gate.as_f32()));
                            }
                        }
                    }
                }
                let pitch_range = if let Some((out_lo, out_hi)) = output_pitch_range {
                    if lo <= hi {
                        (lo.min(out_lo), hi.max(out_hi))
                    } else {
                        (out_lo, out_hi)
                    }
                } else if lo <= hi {
                    (lo.saturating_sub(2), hi.saturating_add(2).min(127))
                } else {
                    (48, 72)
                };
                TransformUpstreamPreview::Notes { notes, pitch_range }
            }
        };

        let query_time = self.live_query_time(snapshot);
        let controls = node
            .body
            .supported_params()
            .iter()
            .copied()
            .map(|param| {
                let address = ParamRef::Node {
                    node: node_id,
                    param,
                };
                let base_norm = self.read_param_normalized(address).unwrap_or(0.5);
                let driven = self.driven_value_at(address, query_time);
                let effective_norm = driven.as_ref().map(|d| d.value);
                let controlled = driven.is_some() || self.param_is_controlled(address);
                let (lo, hi) = param.bounds();
                let bipolar = lo < 0.0 && hi > 0.0;
                let value_label = self
                    .format_param_normalized_value(address, effective_norm.unwrap_or(base_norm));
                TransformControlView {
                    param,
                    address,
                    label: param.label(),
                    value_label,
                    base_norm,
                    effective_norm,
                    bipolar,
                    controlled,
                }
            })
            .collect();

        Some(TransformStageView {
            node_id,
            is_apply,
            bypassed,
            op_label,
            mode_label,
            source_node_id,
            source_name,
            source_kind_label,
            upstream_preview,
            controls,
        })
    }

    fn pattern_playback_status(
        &self,
        node_id: Id,
        scope: EditScope,
        clock: Option<PlaybackClock>,
        markers: &[PlaybackMarker],
        playing: bool,
    ) -> String {
        if let Some(first) = markers.first() {
            let mode = if playing { "▶ PLAY" } else { "∥ PAUSED" };
            return format!(
                "{mode} step {}{}{}",
                first.step + 1,
                if markers.len() > 1 {
                    format!(" · {} uses", markers.len())
                } else {
                    String::new()
                },
                if first.local_exception {
                    " · local exception"
                } else {
                    ""
                }
            );
        }
        if self.is_solo_auditioning() {
            return "Audition uses other material".into();
        }
        let project = self.project();
        match scope {
            EditScope::Placement(placement_id) => {
                if matches!(clock, Some(PlaybackClock::PastEnd)) {
                    return "At song end".into();
                }
                let Some((lane, place)) = self.placement(placement_id) else {
                    return "Unused in song".into();
                };
                let end = place.end_step().unwrap_or(place.start_step);
                if let Some(PlaybackClock::Song { step }) = clock {
                    let song_time = step.rem_euclid(project.arrangement_steps().max(1) as f64);
                    if song_time >= f64::from(place.start_step) && song_time < f64::from(end) {
                        if !self.flags().lane_enabled(lane.id) {
                            return "Lane muted".into();
                        }
                        if self.session().performance().lane_state(lane.id).is_some() {
                            return "Lane overridden".into();
                        }
                        return "Placed · idle here".into();
                    }
                }
                format_placed_bars(
                    &[(place.start_step.max(0) as u32, end.max(0) as u32)],
                    &project.bar_map(),
                )
            }
            EditScope::Definition => {
                if project.consumers(node_id).is_empty() {
                    return "Unused in song".into();
                }
                let roots = playback::consuming_nodes(project, node_id);

                // Where it is heard, on any sheet: the song's placements and the blocks of
                // sections and their instances.
                let mut placements: Vec<(Id, u32, u32)> = Vec::new();
                let mut in_lane_bank = false;
                let sheets = project.sheets();
                for lane in &project.lanes {
                    if lane.launch.iter().any(|slot| roots.contains(&slot.node)) {
                        in_lane_bank = true;
                    }
                    for played in sheets.lane(lane.id) {
                        if played.as_play().is_some_and(|p| roots.contains(&p.node)) {
                            placements.push((lane.id, played.from, played.until));
                        }
                    }
                }

                let modulations: Vec<&cadence_core::material::Modulation> = project
                    .modulations
                    .iter()
                    .filter(|m| roots.contains(&m.node))
                    .collect();
                let drives_filter_env = project.all_effects().any(|dev| {
                    matches!(
                        dev.kind,
                        EffectKind::Filter(patch)
                            if patch.env_node_id.is_some_and(|id| roots.contains(&id))
                    )
                });
                let drives_launch_cycle = matches!(
                    project.timing.launch,
                    Boundary::Cycle { node } if roots.contains(&node)
                );
                let drives_song_harmony = project.harmony.is_some_and(|id| roots.contains(&id));
                let drives_section_harmony = project
                    .sections
                    .iter()
                    .any(|s| s.conductor.harmony.is_some_and(|id| roots.contains(&id)))
                    || project
                        .instances
                        .iter()
                        .any(|i| i.conductor.harmony.is_some_and(|id| roots.contains(&id)));

                let macro_index = modulations.iter().find_map(|m| match m.target {
                    ParamRef::Macro { index } => Some(index),
                    _ => None,
                });

                if matches!(clock, Some(PlaybackClock::PastEnd)) {
                    if !placements.is_empty() {
                        return "At song end".into();
                    }
                    if let Some(idx) = macro_index {
                        return format!("At song end · drives M{}", usize::from(idx) + 1);
                    }
                    if !modulations.is_empty() {
                        return "At song end · modulation".into();
                    }
                    if drives_filter_env {
                        return "At song end · Filter Env".into();
                    }
                }

                if let Some(PlaybackClock::Song { step }) = clock {
                    let song_time = step.rem_euclid(project.arrangement_steps().max(1) as f64);
                    let covering: Vec<Id> = placements
                        .iter()
                        .filter(|&&(_, start, end)| {
                            song_time >= f64::from(start) && song_time < f64::from(end)
                        })
                        .map(|&(lane_id, _, _)| lane_id)
                        .collect();
                    if !covering.is_empty() {
                        if covering
                            .iter()
                            .all(|&lane_id| !self.flags().lane_enabled(lane_id))
                        {
                            return "Lane muted".into();
                        }
                        if covering.iter().any(|&lane_id| {
                            self.session().performance().lane_state(lane_id).is_some()
                        }) {
                            return "Lane overridden".into();
                        }
                        if covering
                            .iter()
                            .any(|&lane_id| !self.flags().lane_enabled(lane_id))
                        {
                            return "Lane muted".into();
                        }
                        return "Placed · idle here".into();
                    }
                    if self.session().performance().active().iter().any(|ov| {
                        roots.contains(&ov.entry.node) && !self.flags().lane_enabled(ov.lane)
                    }) {
                        return "Lane muted".into();
                    }
                }

                if !placements.is_empty() {
                    let spans: Vec<(u32, u32)> =
                        placements.iter().map(|&(_, s, e)| (s, e)).collect();
                    return format_placed_bars(&spans, &project.bar_map());
                }
                if let Some(idx) = macro_index {
                    return format!("Drives M{} · idle here", usize::from(idx) + 1);
                }
                if !modulations.is_empty() {
                    return "Modulation · idle here".into();
                }
                if drives_filter_env {
                    return "Filter Env · idle here".into();
                }
                if drives_song_harmony {
                    return "Song harmony".into();
                }
                if drives_section_harmony {
                    return "Section harmony".into();
                }
                if drives_launch_cycle {
                    return "Launch cycle clock".into();
                }
                if in_lane_bank {
                    return "In lane bank · idle".into();
                }
                "Used in song · idle here".into()
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ChosenNote {
    node: Id,
    step: usize,
    midi: u8,
    shown: bool,
}

fn selected_pitch(steps: &[PatternNoteStep]) -> Option<u8> {
    let step = steps.iter().find(|step| step.selected && step.active)?;
    let voice = step.voices.iter().find(|voice| voice.selected);
    Some(voice.map_or(step.midi, |voice| voice.midi))
}

/// The pitches that fit a page of notes, or a place to start when it has none.
fn resolve_notes_pitch_range(
    min_midi: u8,
    max_midi: u8,
    kit_layout: Option<&crate::navigation::KitZoneLayout>,
    key_root: u8,
) -> (u8, u8) {
    if min_midi <= max_midi {
        if let Some(kit) = kit_layout.filter(|k| {
            k.is_compact()
                && min_midi <= k.max_midi.saturating_add(6)
                && max_midi.saturating_add(6) >= k.min_midi
        }) {
            let (kit_lo, kit_hi) = kit.empty_pitch_range();
            (
                min_midi.saturating_sub(1).min(kit_lo),
                max_midi.saturating_add(1).max(kit_hi).min(127),
            )
        } else {
            let mut lo = min_midi.saturating_sub(3);
            let mut hi = max_midi.saturating_add(3).min(127);
            // Maintain a stable >=20-row (19-semitone) melodic frame so painting
            // a first note never triggers sudden vertical auto-zoom jumps.
            let min_span = 19u8;
            if hi.saturating_sub(lo) < min_span {
                let deficit = min_span - hi.saturating_sub(lo);
                let add_lo = deficit / 2;
                let add_hi = deficit - add_lo;
                lo = lo.saturating_sub(add_lo);
                hi = hi.saturating_add(add_hi).min(127);
                if hi.saturating_sub(lo) < min_span {
                    lo = hi.saturating_sub(min_span);
                }
            }
            (lo, hi)
        }
    } else if let Some(kit) = kit_layout {
        kit.empty_pitch_range()
    } else {
        (
            key_root.saturating_sub(5),
            key_root.saturating_add(14).min(127),
        )
    }
}

fn format_placed_bars(spans: &[(u32, u32)], bar_map: &cadence_core::material::BarMap) -> String {
    let mut bars: Vec<(u32, u32)> = spans
        .iter()
        .filter(|&&(s, e)| e > s)
        .map(|&(s, e)| {
            let b0 = (bar_map.bar_at_step(u64::from(s)).bar + 1) as u32;
            let b1 = (bar_map.bars_covering(u64::from(e)) as u32).max(b0);
            (b0, b1)
        })
        .collect();
    if bars.is_empty() {
        return "Placed · idle here".into();
    }
    bars.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(bars.len());
    for (b0, b1) in bars {
        if let Some(last) = merged.last_mut() {
            if b0 <= last.1.saturating_add(1) {
                last.1 = last.1.max(b1);
                continue;
            }
        }
        merged.push((b0, b1));
    }
    if merged.len() == 1 {
        let (b0, b1) = merged[0];
        if b0 == b1 {
            format!("Placed (bar {b0})")
        } else {
            format!("Placed (bars {b0}–{b1})")
        }
    } else {
        "Placed · idle here".into()
    }
}

fn stage_kind_tag(body: &NodeBody) -> &'static str {
    match body {
        NodeBody::Notes { .. } => "NOTES",
        NodeBody::Rhythm { .. } => "RHYTHM",
        NodeBody::Euclidean { .. } => "EUCLID",
        NodeBody::Values {
            unit: ValueUnit::Degrees,
            ..
        } => "DEGREES",
        NodeBody::Values {
            unit: ValueUnit::Normalized,
            ..
        } => "VALUES",
        NodeBody::SeededValues {
            unit: ValueUnit::Degrees,
            ..
        } => "SEED°",
        NodeBody::SeededValues {
            unit: ValueUnit::Normalized,
            ..
        } => "SEEDED",
        NodeBody::Variation { .. } => "VARY",
        NodeBody::Apply { op, .. } => match op {
            TransformOp::Follow => "FOLLOW",
            TransformOp::Mask => "MASK",
            TransformOp::Transpose { .. } => "XPOSE",
            TransformOp::Velocity { .. } => "VEL",
            TransformOp::Shape => "SHAPE",
            TransformOp::Control { .. } => "CTRL",
            TransformOp::NotesFromValues { .. } => "DEG→N",
            TransformOp::TimeScale { .. } => "TIME",
            TransformOp::Swing { .. } => "SWING",
            TransformOp::Ratchet { .. } => "RATCH",
            TransformOp::Shift { .. } => "SHIFT",
            TransformOp::Reverse => "REV",
            TransformOp::Chance { .. } => "CHANCE",
            TransformOp::Every { .. } => "EVERY",
            TransformOp::Arp { .. } => "ARP",
            TransformOp::RangeFold { .. } => "FOLD",
            TransformOp::Concat => "CONCAT",
            TransformOp::Stack => "STACK",
        },
    }
}

fn stage_detail(body: &NodeBody, period: usize) -> String {
    match body {
        NodeBody::Notes { .. } | NodeBody::Rhythm { .. } | NodeBody::Values { .. } => {
            format!("{period} stp")
        }
        NodeBody::Euclidean {
            pulses,
            steps,
            rotation,
        } => {
            if *rotation == 0 {
                format!("{pulses}/{steps}")
            } else {
                format!("{pulses}/{steps} +{rotation}")
            }
        }
        NodeBody::SeededValues { period, .. } => format!("{period} stp"),
        NodeBody::Variation { changes, .. } => format!("{} Δ", changes.len()),
        NodeBody::Apply { op, bypassed, .. } => {
            if *bypassed {
                return "BYP".into();
            }
            match op {
                TransformOp::Transpose { semitones } => {
                    if *semitones >= 0 {
                        format!("+{semitones}st")
                    } else {
                        format!("{semitones}st")
                    }
                }
                TransformOp::Velocity { scale } => format!("{:.0}%", scale * 100.0),
                TransformOp::TimeScale { num, den } => format!("×{num}/{den}"),
                TransformOp::Swing { amount } => format!("{:.0}%", amount * 100.0),
                TransformOp::Ratchet { count } => format!("×{count}"),
                TransformOp::Shift { steps } => {
                    if *steps >= 0 {
                        format!("+{steps}")
                    } else {
                        format!("{steps}")
                    }
                }
                TransformOp::Chance { probability, .. } => format!("{:.0}%", probability * 100.0),
                TransformOp::Every { interval } => format!("q{interval}"),
                TransformOp::Arp { mode, rate } => format!("{} ×{rate}", mode.label()),
                TransformOp::RangeFold {
                    low_midi,
                    high_midi,
                } => format!("{low_midi}..{high_midi}"),
                TransformOp::Control { target } => target.to_string(),
                TransformOp::Follow
                | TransformOp::Mask
                | TransformOp::Shape
                | TransformOp::NotesFromValues { .. }
                | TransformOp::Reverse
                | TransformOp::Concat
                | TransformOp::Stack => format!("{period} stp"),
            }
        }
    }
}

fn format_trace_node_value(
    value: &NodeValue,
    root_midi: u8,
    scale: &[i8],
    prefers_flats: bool,
) -> String {
    match value {
        NodeValue::Notes(evs) => {
            if evs.is_empty() {
                "rest".into()
            } else {
                let mut names = Vec::new();
                for ev in evs.iter().take(2) {
                    names.push(note_name_in_key(
                        ev.pitch.midi(root_midi, scale),
                        prefers_flats,
                    ));
                    for ct in ev.chord.iter().take(2) {
                        names.push(note_name_in_key(
                            ct.pitch.midi(root_midi, scale),
                            prefers_flats,
                        ));
                    }
                }
                names.truncate(3);
                names.join(" ")
            }
        }
        NodeValue::Rhythm(true) => "hit".into(),
        NodeValue::Rhythm(false) => "rest".into(),
        NodeValue::Value(v) => {
            if (v - v.round()).abs() < 0.05 {
                format!("{:+.0}", v)
            } else {
                format!("{v:.2}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_io::MemoryHostIo;
    use crate::view::DeckView;
    use crate::Action;
    use cadence_core::domain::{NoteGate, Velocity};
    use cadence_core::material::{
        Lane, Node, NodeBody, Placement, Project, TransformOp, ValuePoint,
    };
    use cadence_core::music::{NoteEvent, StepChange};
    use cadence_core::rack::{RackPatch, RackZone};
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn open_pattern_view(app: &mut App, name: &str) -> PatternDeckView {
        let node = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some(name))
            .expect("named node")
            .id;
        app.apply(Action::SelectNode { node }).unwrap();
        let snap = AudioSnapshot::default();
        let frame = app.frame_view(&snap, "");
        frame
            .decks
            .into_iter()
            .find_map(|d| match d.view {
                DeckView::Pattern(pv) => Some(pv),
                _ => None,
            })
            .expect("Pattern deck")
    }

    #[test]
    fn the_preview_preserves_the_pan_peak_between_steps() {
        use cadence_core::material::Modulation;
        use cadence_core::mixer::{MixerParamTarget, OutParam, Rack, RackRef};
        let target = MixerParamTarget::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Pan,
        };
        for factor in cadence_core::material::TIME_SCALE_FACTOR {
            let mut p = Project::empty();
            p.racks
                .push(Rack::voice(1, "Lead", RackPatch::default_synth()));
            p.nodes.push(Node::named(
                1,
                "Peak",
                NodeBody::Values {
                    period: 256,
                    mode: ValueMode::Ramp,
                    unit: ValueUnit::Normalized,
                    points: vec![
                        ValuePoint { step: 0, value: 0. },
                        ValuePoint { step: 1, value: 1. },
                        ValuePoint { step: 2, value: 0. },
                    ],
                },
            ));
            p.nodes.push(Node::named(
                2,
                "Faster",
                NodeBody::Apply {
                    main: 1,
                    side: vec![],
                    op: TransformOp::TimeScale {
                        num: factor,
                        den: 1,
                    },
                    bypassed: false,
                },
            ));
            p.modulations.push(Modulation {
                id: 1,
                name: "Pan".into(),
                target: target.into(),
                node: 2,
            });
            let mut app = App::new_in_memory(p, "/virtual/motion.json".into()).unwrap();
            app.apply(Action::SelectNode { node: 2 }).unwrap();
            app.apply(Action::Play { playing: true }).unwrap();
            let peak = 1. / f64::from(factor);
            let snap = AudioSnapshot {
                playing: true,
                step_fraction: 0.125,
                ..Default::default()
            };
            let frame = app.frame_view(&snap, "");
            let view = frame
                .decks
                .into_iter()
                .find_map(|d| match d.view {
                    DeckView::Pattern(v) => Some(v),
                    _ => None,
                })
                .unwrap();
            let PatternContentView::Values {
                curve: ValueTrace::Path(curve),
                ..
            } = view.content
            else {
                panic!("expected pan curve")
            };
            assert!(curve.contains(&(peak, 1.)), "speed {factor}");
            assert_eq!(app.audio_project().resolve_mixer_param(target, peak), 1.);
            if factor == 8 {
                assert!(
                    view.playheads
                        .iter()
                        .any(|p| p.position == peak && p.value == Some(1.)),
                    "{:?}",
                    view.playheads
                );
                let driven = app
                    .driven_value_at(target.into(), app.live_query_time(&snap))
                    .unwrap();
                assert_eq!(driven.value, 1.);
                app.apply(Action::SelectNode { node: 1 }).unwrap();
                let source = app.frame_view(&snap, "");
                assert!(source.decks.iter().any(|d| matches!(&d.view,
                    DeckView::Pattern(v) if v.playheads.iter().any(|p| p.position == 1. && p.value == Some(1.))
                )));
            }
        }
    }

    #[test]
    fn derived_and_seeded_value_curves_span_full_page_steps_width() {
        let mut app = App::new_with_host_io(
            Project::empty(),
            PathBuf::from("/workspace/project.json"),
            Arc::new(MemoryHostIo::new("/workspace")),
        )
        .unwrap();
        app.apply(Action::CreateNode {
            name: Some("Sweep".into()),
            body: NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 8,
                        value: 1.0,
                    },
                    ValuePoint {
                        step: 12,
                        value: 0.5,
                    },
                ],
            },
        })
        .unwrap();
        let sweep_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("Sweep"))
            .unwrap()
            .id;
        app.apply(Action::CreateNode {
            name: Some("ShiftedSweep".into()),
            body: NodeBody::Apply {
                op: TransformOp::Shift { steps: 4 },
                bypassed: false,
                main: sweep_id,
                side: Vec::new(),
            },
        })
        .unwrap();
        app.apply(Action::CreateNode {
            name: Some("RevSweep".into()),
            body: NodeBody::Apply {
                op: TransformOp::Reverse,
                bypassed: false,
                main: sweep_id,
                side: Vec::new(),
            },
        })
        .unwrap();
        app.apply(Action::CreateNode {
            name: Some("SeedNorm".into()),
            body: NodeBody::SeededValues {
                unit: ValueUnit::Normalized,
                period: 16,
                seed: 42,
                min: 0.1,
                max: 0.9,
            },
        })
        .unwrap();
        app.apply(Action::CreateNode {
            name: Some("SeedDeg".into()),
            body: NodeBody::SeededValues {
                unit: ValueUnit::Degrees,
                period: 16,
                seed: 7,
                min: -9.0,
                max: 9.0,
            },
        })
        .unwrap();

        for name in ["ShiftedSweep", "RevSweep", "SeedNorm", "SeedDeg"] {
            let pv = open_pattern_view(&mut app, name);
            assert!(
                !pv.editable_literal,
                "{name} must not report editable_literal"
            );
            let PatternContentView::Values {
                curve,
                points,
                range: (lo, hi),
                cursor_authored,
                ..
            } = pv.content
            else {
                panic!("{name} should render PatternContentView::Values");
            };
            assert!(!cursor_authored, "{name} should not mark cursor authored");
            let ValueTrace::Path(curve) = curve else {
                panic!("expected detailed {name}")
            };
            assert_eq!(curve.first().map(|(x, _)| *x), Some(0.0));
            assert_eq!(curve.last().map(|(x, _)| *x), Some(pv.page_steps as f64));
            assert_eq!(points.len(), pv.page_steps, "{name} integer step markers");
            for &(_, v) in &curve {
                assert!(
                    v >= lo && v <= hi,
                    "{name} value {v} must fall inside range ({lo}, {hi})"
                );
            }
        }

        // Verify derived Ramp sub-step interpolation matches Project::value_at cleanly.
        let pv = open_pattern_view(&mut app, "ShiftedSweep");
        let node_id = pv.node_id.expect("node id");
        let PatternContentView::Values { curve, .. } = pv.content else {
            panic!("expected Values content");
        };
        let ValueTrace::Path(curve) = curve else {
            panic!("expected detailed sweep")
        };
        let (rx, rv) = curve[2];
        let expected = app
            .project()
            .value_at(node_id, pv.page_start as f64 + rx)
            .unwrap();
        assert!(
            (rv - expected).abs() < 1e-6,
            "derived ramp sample at rel={rx}: got {rv}, expected {expected}"
        );
    }

    #[test]
    fn empty_kit_pattern_centers_on_kit_zone_range_and_exposes_zone_labels() {
        let mut project = Project::empty();
        project.root_midi = 62; // D4
        let kit_id = 10;
        let synth_id = 11;
        let zones = [
            (36u8, "Kick"),
            (38, "Snare"),
            (39, "Clap"),
            (42, "CH"),
            (46, "OH"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (midi, name))| {
            let mut z = RackZone::blank_sample((i + 1) as u16, name);
            z.low_midi = midi;
            z.high_midi = midi;
            z.root_midi = midi;
            z
        })
        .collect();
        project.racks.push(cadence_core::mixer::Rack::voice(
            kit_id,
            "TR-909 Synth",
            RackPatch {
                kit_name: "TR-909 Synth".into(),
                zones,
                panel_pins: Vec::new(),
                ..RackPatch::default_synth()
            },
        ));
        project.racks.push(cadence_core::mixer::Rack::voice(
            synth_id,
            "Lead Synth",
            RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            20,
            "Kit Roll",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        project.nodes.push(Node::named(
            21,
            "Synth Roll",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        let mut kit_lane = Lane::new(30, "Kit Lane", kit_id);
        kit_lane.placements.push(Placement::new(40, 20, 0, 16));
        let mut synth_lane = Lane::new(31, "Synth Lane", synth_id);
        synth_lane.placements.push(Placement::new(41, 21, 0, 16));
        project.lanes.push(kit_lane);
        project.lanes.push(synth_lane);

        let mut app = App::new_in_memory(project, "kit-roll-view.json".into()).unwrap();
        let kit_pv = open_pattern_view(&mut app, "Kit Roll");
        assert_eq!(app.note_octave(), 2);
        let PatternContentView::Notes {
            pitch_range: (lo, hi),
            zone_labels,
            ..
        } = kit_pv.content
        else {
            panic!("expected Notes content for Kit Roll");
        };
        assert!(
            lo <= 36 && (46..=52).contains(&hi),
            "Kit Roll must center on C2..C3 drum range (not D4 57..=76), got ({lo}..={hi})"
        );
        assert_eq!(
            PatternContentView::zone_label_for(&zone_labels, 36),
            Some("Kick")
        );
        assert_eq!(
            PatternContentView::zone_label_for(&zone_labels, 38),
            Some("Snare")
        );
        assert_eq!(
            PatternContentView::zone_label_for(&zone_labels, 39),
            Some("Clap")
        );
        assert_eq!(
            PatternContentView::zone_label_for(&zone_labels, 42),
            Some("CH")
        );
        assert_eq!(
            PatternContentView::zone_label_for(&zone_labels, 46),
            Some("OH")
        );
        assert_eq!(PatternContentView::zone_label_for(&zone_labels, 40), None);

        // Single-zone Synth node stays centered on D4 (57..=76) with empty zone_labels.
        let synth_pv = open_pattern_view(&mut app, "Synth Roll");
        let PatternContentView::Notes {
            pitch_range: synth_range,
            zone_labels: synth_labels,
            ..
        } = synth_pv.content
        else {
            panic!("expected Notes content for Synth Roll");
        };
        assert_eq!(synth_range, (57, 76));
        assert!(synth_labels.is_empty());
    }

    #[test]
    fn definition_scope_badge_distinguishes_single_vs_shared_consumers() {
        let mut project = Project::empty();
        let rack_id = 10;
        project.racks.push(cadence_core::mixer::Rack::voice(
            rack_id,
            "Lead",
            RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            20,
            "Unused Node",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        project.nodes.push(Node::named(
            21,
            "Solo Node",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        project.nodes.push(Node::named(
            22,
            "Shared Node",
            NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        ));
        let mut lane_a = Lane::new(30, "Lane A", rack_id);
        lane_a.placements.push(Placement::new(40, 21, 0, 16));
        lane_a.placements.push(Placement::new(41, 22, 16, 16));
        let mut lane_b = Lane::new(31, "Lane B", rack_id);
        lane_b.placements.push(Placement::new(42, 22, 0, 16));
        project.lanes.push(lane_a);
        project.lanes.push(lane_b);

        let mut app = App::new_in_memory(project, "scope-badge.json".into()).unwrap();
        assert_eq!(
            open_pattern_view(&mut app, "Unused Node").scope_label,
            "DEFINITION"
        );
        assert_eq!(
            open_pattern_view(&mut app, "Solo Node").scope_label,
            "DEFINITION"
        );
        assert_eq!(
            open_pattern_view(&mut app, "Shared Node").scope_label,
            "SHARED DEFINITION"
        );
    }

    #[test]
    fn sparse_note_events_surface_substep_probability_retrigger_badges_and_variation_highlights() {
        let mut project = Project::empty();
        let base_id = 10;
        let var_id = 11;
        let byp_id = 12;
        project.nodes.push(Node::named(
            base_id,
            "Phrase",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::degree(0, 1).with_offset(0.0),
                    NoteEvent::degree(0, 3).with_offset(0.5),
                    NoteEvent::degree(1, 5).with_probability(0.6),
                    NoteEvent::degree(2, 7).with_retrigger(4),
                    NoteEvent::degree(3, 8),
                ],
            },
        ));
        project.nodes.push(Node::named(
            var_id,
            "PhraseVar",
            NodeBody::Variation {
                base: base_id,
                changes: vec![
                    StepChange::rest(0),
                    StepChange::events(3, vec![NoteEvent::degree(3, 5)]),
                ],
            },
        ));
        project.nodes.push(Node::named(
            byp_id,
            "BypassedVel",
            NodeBody::Apply {
                op: TransformOp::Velocity { scale: 0.5 },
                bypassed: true,
                main: base_id,
                side: Vec::new(),
            },
        ));

        let mut app = App::new_in_memory(project, "sparse-variation.json".into()).unwrap();
        let pv = open_pattern_view(&mut app, "Phrase");
        assert!(pv.editable_literal);
        let PatternContentView::Notes {
            steps, sub_notes, ..
        } = pv.content
        else {
            panic!("expected Notes content");
        };
        assert_eq!(steps[0].event_count, 2);
        assert_eq!(steps[0].event_badge.as_deref(), Some("×2"));
        assert!((steps[1].probability - 0.6).abs() < 1e-4);
        assert_eq!(steps[1].event_badge.as_deref(), Some("?60%"));
        assert_eq!(steps[2].retrigger, 4);
        assert_eq!(steps[2].event_badge.as_deref(), Some("r4"));
        assert!(steps[3].event_badge.is_none());
        assert!(
            !sub_notes.is_empty(),
            "subdivided/retriggered notes must populate sub_notes"
        );

        let vv = open_pattern_view(&mut app, "PhraseVar");
        assert!(vv.is_variation);
        assert_eq!(vv.scope_label, "VARIATION");
        let PatternContentView::Notes { steps: vsteps, .. } = vv.content else {
            panic!("expected Variation Notes content");
        };
        assert!(vsteps[0].overridden && !vsteps[0].inherited && !vsteps[0].active);
        assert!(!vsteps[1].overridden && vsteps[1].inherited);
        assert!(!vsteps[2].overridden && vsteps[2].inherited);
        assert!(vsteps[3].overridden && !vsteps[3].inherited && vsteps[3].active);

        let bv = open_pattern_view(&mut app, "BypassedVel");
        assert!(bv.bypassed);
        assert!(bv.kind_label.contains("bypassed"));
    }

    #[test]
    fn unfocused_material_follows_transport_only_while_unpinned_and_follow_is_active() {
        let mut app = App::new_in_memory(Project::demo(), "material-follow.json".into()).unwrap();
        // Moving lead plays at song step 83, outside the independently scrolled window.
        use crate::layout::{Deck, DeckKind, Target};
        let mut deck = Deck::new(DeckKind::Pattern, Target::Node(4));
        deck.state.pattern_step_scroll = 7;
        let snap = AudioSnapshot {
            playing: true,
            absolute_step: 83,
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let page = |app: &App, pinned| {
            let tile = crate::layout::Tile::new(app.layout().focus(), deck.clone(), pinned);
            let DeckView::Pattern(pattern) = app.build_deck_view(&tile, false, &snap) else {
                panic!("expected a Material Rack");
            };
            assert!(!pattern.focused);
            pattern.page_start
        };
        app.apply(crate::Action::SetFollow { enabled: true })
            .unwrap();
        assert_eq!(page(&app, false), 80);
        assert_eq!(page(&app, true), 7);
        app.apply(crate::Action::SetFollow { enabled: false })
            .unwrap();
        assert_eq!(page(&app, false), 7);
        assert_eq!(page(&app, true), 7);
    }

    #[test]
    fn placement_pattern_view_resolves_degree_pitches_in_section_override_key() {
        use cadence_core::material::{Key, Section, SectionInstance};
        use cadence_core::music::{ChordTone, Pitch};

        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(2).unwrap();
        project.root_midi = 60; // C4
        project.scale = vec![0, 2, 4, 5, 7, 9, 11]; // Major
        project.racks.push(cadence_core::mixer::Rack::voice(
            10,
            "Lead",
            RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            20,
            "Motif",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::degree(0, 1)
                        .with_offset(0.0)
                        .with_chord(vec![ChordTone {
                            pitch: Pitch::degree(3),
                            velocity: Velocity::new(0.7).unwrap(),
                            gate: NoteGate::new(1.0).unwrap(),
                        }]),
                    NoteEvent::degree(0, 5).with_offset(0.5),
                ],
            },
        ));
        let mut lane = Lane::new(30, "Lead", 10);
        // Placement starts at step 16 (inside Chorus section which overrides key to G4 minor).
        lane.placements.push(Placement::new(40, 20, 16, 16));
        project.lanes.push(lane);

        let mut chorus = Section::new(50, "Chorus", 16);
        chorus.conductor.key = Some(Key {
            root_midi: 67,                     // G4
            scale: vec![0, 2, 3, 5, 7, 8, 10], // Natural minor
        });
        project.sections.push(chorus);
        project.instances.push(SectionInstance::new(60, 50, 16));

        let app = App::new_in_memory(project, "section-key-pattern.json".into()).unwrap();
        let pv = app.build_pattern_view(
            PatternViewTarget {
                state: &crate::layout::DeckState::default(),
                node_id: Some(20),
                scope: EditScope::Placement(40),
                focused: true,
                pinned: false,
            },
            &AudioSnapshot::default(),
        );
        assert_eq!(pv.root_note, "G4");
        let PatternContentView::Notes {
            steps, sub_notes, ..
        } = pv.content
        else {
            panic!("expected Notes content");
        };
        // Degree 1 in G4 minor = G4 (67), degree 3 = Bb4 (70), degree 5 = D5 (74) — NOT C4/E4/G4!
        assert_eq!(steps[0].midi, 67);
        assert_eq!(steps[0].note_name, "G4");
        let chord_midis: Vec<u8> = steps[0].chord.iter().map(|&(m, _, _)| m).collect();
        assert_eq!(chord_midis, vec![70, 74]);
        let voice_midis: Vec<u8> = steps[0].voices.iter().map(|v| v.midi).collect();
        assert_eq!(voice_midis, vec![67, 70, 74]);
        let sub_midis: Vec<u8> = sub_notes
            .iter()
            .filter(|n| n.step_index == 0)
            .map(|n| n.midi)
            .collect();
        assert_eq!(sub_midis, vec![67, 70, 74]);
        assert!(
            pv.voice_readout
                .as_deref()
                .is_some_and(|r| r.contains("G4")),
            "voice readout must resolve in section key, got {:?}",
            pv.voice_readout
        );
    }

    #[test]
    fn patchbay_keeps_deep_chains_and_every_port_of_a_shared_scoped_input() {
        let mut project = Project::empty();
        project.nodes.push(Node::named(
            1,
            "Phrase",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        for id in [2, 28] {
            project.nodes.push(Node::named(
                id,
                format!("Gate {id}"),
                NodeBody::Rhythm {
                    steps: vec![true, false, true, false],
                },
            ));
        }
        for id in 3..=27 {
            project.nodes.push(Node::named(
                id,
                format!("Mask {id}"),
                NodeBody::Apply {
                    op: TransformOp::Mask,
                    bypassed: id == 8,
                    main: if id == 3 { 1 } else { id - 1 },
                    side: vec![2],
                },
            ));
        }
        let mut section = cadence_core::material::Section::new(30, "A", 16);
        section.node_overrides.push((2, 28));
        project.sections.push(section);
        let app = App::new_in_memory(project, "masks.json".into()).unwrap();
        let mut context = app.project().definition_context();
        context.override_scope = Some(NodeOverrideScope::Section(30));
        let counts = app.project().pointer_counts();
        let project_graph = |edit_scope| {
            app.build_material_patchbay_view(
                27,
                8,
                &[],
                MaterialRackState::default().with_scope(edit_scope),
                &counts,
                &context,
            )
        };
        let graph = project_graph(MaterialEditScope::SharedSection(30));
        assert_eq!(graph.nodes.len(), 27);
        assert_eq!(graph.col_count, 26);
        assert_eq!(graph.cables.len(), 50);
        assert_eq!(graph.nodes.iter().filter(|n| n.id == 28).count(), 1);
        assert!(!graph.nodes.iter().any(|n| n.id == 2));
        for cable in &graph.cables {
            assert!(cable.from_col < cable.to_col);
            let destination = graph.nodes.iter().find(|n| n.id == cable.to_node).unwrap();
            let port = &destination.inputs[cable.to_input_index];
            assert_eq!(destination.row, 0);
            assert_eq!(destination.col, cable.to_col);
            assert_eq!(cable.bypassed, destination.id == 8);
            assert_eq!(port.stream_kind, cable.stream_kind);
            assert_eq!(port.side_index, cable.is_side_input.then_some(0));
            if cable.is_side_input {
                assert_eq!(cable.from_node, 28);
                assert_eq!(cable.stream_kind, MaterialStreamKind::Rhythm);
            }
        }
        let local = project_graph(MaterialEditScope::PlacementLocal(101));
        assert_eq!(local.cables, graph.cables);
        assert!(local
            .nodes
            .iter()
            .all(|n| !n.can_bypass && n.inputs.iter().all(|port| port.side_index.is_none())));
    }

    #[test]
    fn patchbay_tracks_only_the_held_visit_and_its_own_phase() {
        use crate::layout::MaterialOccurrence;
        use cadence_core::material::{Item, Section, SectionInstance};
        use cadence_core::mixer::Rack;

        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(2).unwrap();
        project
            .racks
            .push(Rack::voice(1, "Pads", RackPatch::default_synth()));
        project.lanes.push(Lane::new(2, "Chords", 1));
        project.nodes.push(Node::new(
            3,
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::degree(1, 1)],
            },
        ));
        let mut section = Section::new(4, "Verse", 16);
        section.items.push(Item::Play {
            lane: 2,
            placement: Placement::in_section(5, 3, 0, 16),
        });
        project.sections.push(section);
        project.instances = vec![
            SectionInstance::new(6, 4, 0),
            SectionInstance::new(7, 4, 16),
        ];
        let mut app = App::new_in_memory(project, "visits.json".into()).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        let at = MaterialOccurrence {
            visit: Some(7),
            lane: 2,
            placement: 5,
            song_step: 17,
        };
        let context = app.project().definition_context();
        let read = |playing, absolute_step| {
            let snapshot = AudioSnapshot {
                playing,
                absolute_step,
                ..Default::default()
            };
            app.patchbay_clock(3, Some(at), 0, context, &snapshot)
                .map(|(_, step)| step)
        };
        assert_eq!(read(false, 0), Some(1));
        assert_eq!(read(true, 1), None);
        assert_eq!(read(true, 17), Some(1));
        assert_eq!(read(true, 18), Some(2));
    }

    #[test]
    fn patchbay_distinguishes_sampled_rests_from_unselected_concat_inputs() {
        let mut project = Project::empty();
        for (id, steps) in [(1, vec![true, false]), (2, vec![false, true, false])] {
            project
                .nodes
                .push(Node::new(id, NodeBody::Rhythm { steps }));
        }
        project.nodes.push(Node::new(
            3,
            NodeBody::Apply {
                main: 1,
                side: vec![2],
                op: TransformOp::Concat,
                bypassed: false,
            },
        ));
        let app = App::new_in_memory(project, "alternating.json".into()).unwrap();
        let project = app.project();
        let context = project.definition_context();
        let mut graph = app.build_material_patchbay_view(
            3,
            3,
            &[],
            MaterialRackState::default(),
            &project.pointer_counts(),
            &context,
        );
        for (step, expected) in [
            (0, [Some(1.0), None, Some(1.0)]),
            (1, [Some(0.0), None, Some(0.0)]),
            (2, [None, Some(0.0), Some(0.0)]),
            (3, [None, Some(1.0), Some(1.0)]),
        ] {
            graph.sample(project, &context, step);
            assert_eq!(
                graph.nodes.iter().map(|n| n.activity).collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn material_rack_projects_stage_chain_side_inputs_monitors_trace_and_patchbay() {
        use crate::layout::{DeckKind, MaterialEditScope, MaterialRackTab, WorkspacePreset};
        use cadence_core::material::{ArpMode, Node, NodeBody, TransformOp, ValuePoint, ValueUnit};
        use cadence_core::music::NoteEvent;
        use cadence_core::params::ValueMode;

        let mut project = Project::empty();
        let chords_id = 10;
        let harmony_id = 11;
        let follow_id = 12;
        let arp_id = 13;
        project.nodes.push(Node::named(
            chords_id,
            "Chord Cell",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![NoteEvent::degree(0, 1), NoteEvent::degree(4, 5)],
            },
        ));
        project.nodes.push(Node::named(
            harmony_id,
            "Harmony",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                mode: ValueMode::Hold,
                period: 8,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.0,
                    },
                    ValuePoint {
                        step: 4,
                        value: 2.0,
                    },
                ],
            },
        ));
        project.nodes.push(Node::named(
            follow_id,
            "Pad Chords",
            NodeBody::Apply {
                op: TransformOp::Follow,
                bypassed: false,
                main: chords_id,
                side: vec![harmony_id],
            },
        ));
        project.nodes.push(Node::named(
            arp_id,
            "Sparkle Arp",
            NodeBody::Apply {
                op: TransformOp::Arp {
                    mode: ArpMode::Up,
                    rate: 2,
                },
                bypassed: false,
                main: follow_id,
                side: Vec::new(),
            },
        ));

        let mut app = App::new_in_memory(project, "material-rack.json".into()).unwrap();
        app.apply_pointer_op(crate::pointer::WorkspaceOp::ApplyWorkspacePreset(
            WorkspacePreset::Compose,
        ))
        .unwrap();
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply_pointer_op(crate::pointer::MaterialOp::SelectMaterialStage {
            tile,
            node_id: arp_id,
            step: None,
        })
        .unwrap();

        // Step upstream to `Pad Chords` -> `output_node` stays anchored at `Sparkle Arp`,
        // `Placement Out` live monitor appears, and `Harmony` shows as a typed side input!
        app.apply_pointer_op(crate::pointer::MaterialOp::SelectMaterialStage {
            tile,
            node_id: follow_id,
            step: None,
        })
        .unwrap();
        app.apply_pointer_op(crate::pointer::MaterialOp::ToggleMaterialTrace { tile })
            .unwrap();
        app.apply_pointer_op(crate::pointer::MaterialOp::SetMaterialRackTab {
            tile,
            tab: MaterialRackTab::Patchbay,
        })
        .unwrap();

        let fv = app.frame_view(&AudioSnapshot::default(), "");
        let pat = fv
            .decks
            .iter()
            .find(|d| d.id == tile)
            .and_then(|d| match &d.view {
                DeckView::Pattern(p) => Some(p),
                _ => None,
            })
            .expect("Material Rack view");
        let mr = pat.material_rack.as_ref().expect("MaterialRackView");
        assert_eq!(mr.tab, MaterialRackTab::Patchbay);
        assert_eq!(mr.output_node_id, arp_id);
        assert_eq!(mr.focused_stage_id, follow_id);
        assert_eq!(mr.stages.len(), 3);
        assert_eq!(mr.stages[0].id, chords_id);
        assert_eq!(mr.stages[1].id, follow_id);
        assert!(mr.stages[1].active);
        assert_eq!(mr.stages[2].id, arp_id);
        assert!(mr.stages[2].is_output);
        assert_eq!(mr.side_inputs.len(), 1);
        assert_eq!(mr.side_inputs[0].id, harmony_id);
        assert_eq!(mr.side_inputs[0].role_label, "Degrees");
        assert_eq!(mr.monitors.len(), 1);
        assert_eq!(mr.monitors[0].id, arp_id);
        assert!(mr.monitors[0].is_output);
        assert!(mr.trace_open);
        assert_eq!(mr.trace_ribbon.len(), 3);

        let pb = mr.patchbay.as_ref().expect("MaterialPatchbayView");
        assert_eq!(pb.col_count, 3);
        assert_eq!(pb.nodes.len(), 4);
        assert_eq!(pb.cables.len(), 3);
        assert_eq!(mr.edit_scope, MaterialEditScope::SharedSource);
    }
}
