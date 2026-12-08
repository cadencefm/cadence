//! Typed pointer controller layer (`PointerOp`, `PointerDragSession`, `App::apply_pointer_op`)
//! and deck scroll dispatch with single-gesture coalesced Undo.
//!
//! Frontends translate hit-tested clicks, drags, double-clicks, wheel scrolls, and pinch gestures
//! into pure [`PointerOp`] values and route every mutation through [`App::apply_pointer_op`],
//! reusing the exact same validation, follow, staging, live-riding, and Undo invariants as
//! keyboard and MIDI actions.
use crate::document::CoalesceKey;
use crate::editing::{format_voice_readout, step_voices_sorted_in_key, StepVoiceSlot};
use crate::layout::{DeckKind, Spot};
use crate::sample_deck::{
    effective_sampler_bounds, format_sample_time, sample_deck_window, SAMPLE_MIN_VISIBLE_FRAMES,
};
use crate::*;
use cadence_core::macros::MAX_PROJECT_MACROS;
use cadence_core::music::{DEFAULT_GATE, DEFAULT_VELOCITY, MAX_CHORD_TONES};
use cadence_core::rack::{cable_default_amount, SampleLoopMode};
use cadence_core::sampler::normalize_slices;

/// Tracks an active continuous pointer drag gesture so every mouse-move frame collapses into
/// a single Undo transaction while consecutive separate drags remain distinct Undo steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerDragSession {
    /// True while a drag gesture opened by [`App::begin_pointer_drag`] is in progress.
    pub active: bool,
    /// Monotonic gesture generation incremented on every [`App::begin_pointer_drag`].
    pub gesture_id: u64,
    /// Number of document edits committed during the current active gesture.
    pub edits_committed: usize,
}

/// Typed, frontend-neutral pointer operation covering workspace chrome, every deck, and overlays.
#[derive(Clone, Debug, PartialEq)]
pub enum PointerOp {
    // ── Chrome & Focus ──
    TogglePlay,
    ClearClips,
    CycleFollow,
    FocusSpot(Spot),
    OpenDeck(DeckKind),
    ActivateTrailCrumb(usize),
    DismissOverlay,

    // ── Arrange ──
    SeekArrangeStep {
        step: u32,
    },
    SelectArrangeSection {
        instance_id: Id,
    },
    SelectArrangeLane {
        lane_id: Id,
    },
    ToggleLaneMute {
        lane_id: Id,
    },
    ToggleLaneSolo {
        lane_id: Id,
    },
    SelectArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    OpenArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    MoveArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_start_step: u32,
    },
    ResizeArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        new_length_steps: u32,
    },

    // ── Pattern ──
    SelectPatternStep {
        step: usize,
    },
    TogglePatternNote {
        step: usize,
        midi: u8,
    },
    SetPatternNoteGate {
        step: usize,
        voice: usize,
        gate: f32,
    },
    SetPatternNoteVelocity {
        step: usize,
        voice: usize,
        velocity: f32,
    },
    ToggleRhythmStep {
        step: usize,
    },
    SetValuePoint {
        index: usize,
        value: f32,
    },
    OpenSourceNode {
        node_id: Id,
    },

    // ── Rack & Effect ──
    SelectRackTab(RackTab),
    SelectRackModule(usize),
    SelectRackZone(usize),
    SelectRackCable(u16),
    SelectPatchbayNode {
        col: usize,
        row: usize,
        open: bool,
    },
    ConnectRackCable {
        from_module: u16,
        to_module: u16,
    },
    DisconnectRackCable {
        cable_id: u16,
    },
    SelectControlRow(usize),
    SetParamNormalized {
        address: ParamAddress,
        norm: f32,
    },
    SetParamPairNormalized {
        a: (ParamAddress, f32),
        b: (ParamAddress, f32),
    },
    ToggleFocusedEffectBypass,

    // ── Mixer ──
    SelectMixerChannel(ChannelRef),
    SelectMixerSlot(MixerSlot),
    SetChannelFader {
        channel: ChannelRef,
        norm: f32,
    },
    SetChannelPan {
        channel: ChannelRef,
        norm: f32,
    },
    ToggleChannelMute(ChannelRef),
    ToggleChannelSolo(ChannelRef),
    OpenChannelInsert {
        channel: ChannelRef,
        slot: usize,
    },

    // ── Sample ──
    SetSampleCursor {
        frame: usize,
    },
    SetSampleCrop {
        start: Option<usize>,
        end: Option<usize>,
    },
    SetSampleLoop {
        start: Option<usize>,
        end: Option<usize>,
    },
    SelectSampleSlice {
        index: usize,
    },
    MoveSampleSlice {
        index: usize,
        frame: usize,
    },
    SelectSampleToolbar(usize),

    // ── Bank, Macros, Graphs, Devices, Overlays ──
    LaunchBankSection {
        index: usize,
    },
    LaunchBankSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    SelectBankMaterial {
        index: usize,
        open: bool,
    },
    SelectMacro {
        index: u8,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    SelectMacroBinding {
        index: u8,
        binding: usize,
    },
    SelectGraphNode {
        col: usize,
        row: usize,
        open: bool,
    },
    SelectSignalCable {
        index: usize,
    },
    SelectCompositionNode {
        col: usize,
        row: usize,
        open: bool,
    },
    SelectDevicesTab(DevicesTab),
    SelectDevicesRow {
        row: usize,
        activate: bool,
    },
    SelectOverlayRow {
        row: usize,
        activate: bool,
    },
    SelectOverlayTab(usize),
    ActivateOverlayButton {
        index: usize,
    },
    FocusOverlaySearch,

    // ── Capsule Radial & In-Place Stage Mode ──
    OpenRadial {
        target: RadialTarget,
        anchor_x: f32,
        anchor_y: f32,
    },
    HoverRadialPetal {
        index: usize,
    },
    ActivateRadialPetal {
        index: usize,
    },
    ScrubRadialPetal {
        index: usize,
        norm: f32,
    },
    PopRadial,
    CloseRadial,
    ToggleEditMode,

    // ── Scroll & Zoom ──
    ScrollDeck {
        deck: DeckKind,
        delta_x: f32,
        delta_y: f32,
    },
    ZoomDeckHorizontal {
        deck: DeckKind,
        factor: f32,
    },
    ZoomDeckVertical {
        deck: DeckKind,
        factor: f32,
    },
    ResetDeckZoom {
        deck: DeckKind,
    },
}

fn is_coalesced_drag_op(op: &PointerOp) -> bool {
    matches!(
        op,
        PointerOp::MoveArrangePlacement { .. }
            | PointerOp::ResizeArrangePlacement { .. }
            | PointerOp::SetPatternNoteGate { .. }
            | PointerOp::SetPatternNoteVelocity { .. }
            | PointerOp::SetValuePoint { .. }
            | PointerOp::SetParamNormalized { .. }
            | PointerOp::SetParamPairNormalized { .. }
            | PointerOp::SetChannelFader { .. }
            | PointerOp::SetChannelPan { .. }
            | PointerOp::SetSampleCrop { .. }
            | PointerOp::SetSampleLoop { .. }
            | PointerOp::MoveSampleSlice { .. }
            | PointerOp::SetMacroValue { .. }
            | PointerOp::ScrubRadialPetal { .. }
    )
}

fn scroll_steps(delta: f32) -> isize {
    if !delta.is_finite() || delta.abs() < 1e-4 {
        0
    } else if delta > 0.0 {
        delta.round().max(1.0) as isize
    } else {
        delta.round().min(-1.0) as isize
    }
}

fn step_clamped(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let max = len.saturating_sub(1);
    if delta < 0 {
        cur.saturating_sub(delta.unsigned_abs())
    } else {
        cur.saturating_add(delta as usize).min(max)
    }
}

impl App {
    /// Inspect the current pointer drag session state.
    pub fn pointer_drag_session(&self) -> PointerDragSession {
        self.pointer_drag
    }

    /// Begin a continuous pointer drag gesture. Every coalescable pointer mutation applied
    /// before [`Self::end_pointer_drag`] collapses into a single Undo transaction.
    pub fn begin_pointer_drag(&mut self) {
        self.pointer_drag.gesture_id = self.pointer_drag.gesture_id.wrapping_add(1).max(1);
        self.pointer_drag.active = true;
        self.pointer_drag.edits_committed = 0;
        self.doc.break_coalesce();
    }

    /// End the active pointer drag gesture and close its Undo coalescing boundary so the next
    /// drag or edit starts a distinct Undo entry.
    pub fn end_pointer_drag(&mut self) {
        self.pointer_drag.active = false;
        self.pointer_drag.edits_committed = 0;
        self.doc.break_coalesce();
    }

    fn pointer_coalesce_key(&self, fallback: CoalesceKey) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerDrag(self.pointer_drag.gesture_id)
        } else {
            fallback
        }
    }

    fn pointer_param_coalesce_key(&self, address: ParamAddress) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerParamDrag {
                gesture_id: self.pointer_drag.gesture_id,
                address,
            }
        } else {
            CoalesceKey::Param(address)
        }
    }

    fn pointer_param_pair_coalesce_key(&self, a: ParamAddress, b: ParamAddress) -> CoalesceKey {
        if self.pointer_drag.active {
            CoalesceKey::PointerParamPairDrag {
                gesture_id: self.pointer_drag.gesture_id,
                a,
                b,
            }
        } else {
            CoalesceKey::ParamPair(a, b)
        }
    }

    /// True whenever an exclusive modal sheet, value prompt, confirm dialog, or capsule radial
    /// is open and must absorb wheel/pinch gestures without leaking into background decks.
    pub fn has_blocking_overlay(&self) -> bool {
        !self.overlays.is_empty()
    }

    fn record_pointer_drag_edit(&mut self, out: &Outcome) {
        if self.pointer_drag.active && out.changed {
            self.pointer_drag.edits_committed = self.pointer_drag.edits_committed.saturating_add(1);
        }
    }

    /// Smoothly scroll the active modal overlay (when open) or the specified `deck` along
    /// horizontal (`delta_x`) and vertical (`delta_y`) axes.
    pub fn scroll_deck(&mut self, deck: DeckKind, delta_x: f32, delta_y: f32) {
        let dx = scroll_steps(delta_x);
        let dy = scroll_steps(delta_y);
        if dx == 0 && dy == 0 {
            return;
        }
        if self.scroll_active_overlay(dx, dy) || self.has_blocking_overlay() {
            return;
        }
        match deck {
            DeckKind::Arrange => {
                self.suspend_follow();
                if dx != 0 {
                    let project = self.doc.project();
                    let max_step = project.arrangement_steps().saturating_sub(1) as u32;
                    if self.arrange_ui.view == ArrangeView::Placements {
                        let bar_map = project.bar_map();
                        let cur_bar = bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar;
                        let target_bar = step_clamped(cur_bar, dx, project.bars.max(1));
                        self.arrange_ui.step = (bar_map.bar_start(target_bar) as u32).min(max_step);
                    } else {
                        let step_delta = dx.saturating_mul(4);
                        self.arrange_ui.step = step_clamped(
                            self.arrange_ui.step as usize,
                            step_delta,
                            max_step as usize + 1,
                        ) as u32;
                    }
                }
                if dy != 0 {
                    let groups = self.arrange_visible_groups();
                    if !groups.is_empty() {
                        let cur = self
                            .selected_lane
                            .and_then(|sel| groups.iter().position(|g| g.lane_ids.contains(&sel)))
                            .unwrap_or(0);
                        let next = step_clamped(cur, dy, groups.len());
                        self.selected_lane = Some(groups[next].primary_lane_id);
                    }
                }
                self.select_at_cursor();
            }
            DeckKind::Pattern => {
                self.suspend_follow();
                let len = self.current_length();
                if dx != 0 && len > 0 {
                    self.cursor = step_clamped(self.cursor, dx, len);
                    self.clamp_note_voice();
                }
                if dy != 0 {
                    let is_notes = self
                        .selected_node
                        .and_then(|id| self.doc.project().node_type(id).ok())
                        .is_some_and(|t| t == cadence_core::material::NodeType::Notes);
                    if is_notes && self.view_state.pattern_v_zoom > 1.0001 {
                        self.view_state.pattern_pitch_scroll =
                            (self.view_state.pattern_pitch_scroll + dy).clamp(-127, 127);
                    } else {
                        let voices = self.current_step_voices();
                        if voices.len() > 1 {
                            self.step_note_voice(-dy, false);
                        } else if dx == 0 && len > 0 {
                            self.cursor = step_clamped(self.cursor, dy, len);
                            self.clamp_note_voice();
                        }
                    }
                }
            }
            DeckKind::Sample => {
                let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return;
                };
                let Some(sample) = self.loaded_sample_for(inst, zone, module) else {
                    return;
                };
                let frames = sample.frames;
                if frames == 0 {
                    return;
                }
                let pan = if delta_x.is_finite() && delta_x.abs() >= 1e-4 {
                    delta_x
                } else if delta_y.is_finite() {
                    delta_y
                } else {
                    0.0
                };
                if pan.abs() < 1e-4 {
                    return;
                }
                let zoom = self.sample_ui.zoom.clamp(
                    crate::sample_deck::SAMPLE_ZOOM_MIN,
                    crate::sample_deck::SAMPLE_ZOOM_MAX,
                );
                let min_vis = SAMPLE_MIN_VISIBLE_FRAMES.min(frames);
                let vis = ((frames as f64) / f64::from(zoom))
                    .round()
                    .clamp(min_vis as f64, frames as f64) as usize;
                let max_start = frames.saturating_sub(vis);
                if max_start == 0 {
                    let delta_frames = ((frames as f32 * 0.05 * pan).round() as isize)
                        .max(if pan > 0.0 { 1 } else { isize::MIN });
                    let step = if pan < 0.0 {
                        delta_frames.min(-1)
                    } else {
                        delta_frames.max(1)
                    };
                    self.sample_ui.cursor_frame =
                        step_clamped(self.sample_ui.cursor_frame, step, frames);
                    self.update_sample_deck_status(inst, zone, module);
                    return;
                }
                let raw_pan = (vis as f32 * 0.1 * pan).round() as isize;
                let pan_frames = if pan > 0.0 {
                    raw_pan.max(1)
                } else {
                    raw_pan.min(-1)
                };
                let cur_start = self.sample_ui.view_start_frame.min(max_start);
                let new_start = step_clamped(cur_start, pan_frames, max_start + 1);
                self.sample_ui.view_start_frame = new_start;
                let margin = (vis / 10).min(vis / 3);
                let safe_lo = new_start.saturating_add(margin).min(frames - 1);
                let safe_hi = new_start
                    .saturating_add(vis)
                    .saturating_sub(margin.saturating_add(1))
                    .max(safe_lo)
                    .min(frames - 1);
                if self.sample_ui.cursor_frame < safe_lo || self.sample_ui.cursor_frame > safe_hi {
                    self.sample_ui.cursor_frame =
                        self.sample_ui.cursor_frame.clamp(safe_lo, safe_hi);
                }
                self.update_sample_deck_status(inst, zone, module);
            }
            DeckKind::Mixer => {
                if dx != 0 {
                    let channels = self.channels();
                    if !channels.is_empty() {
                        let cur = channels
                            .iter()
                            .position(|&ch| ch == self.selected_channel)
                            .unwrap_or(0);
                        let next = step_clamped(cur, dx, channels.len());
                        self.selected_channel = channels[next];
                        self.clamp_mixer_slot();
                        self.follow_deck();
                    }
                }
                if dy != 0 {
                    self.step_mixer_slot(dy, false);
                }
            }
            DeckKind::Bank => match self.view_state.bank_mode {
                BankMode::Launch => {
                    if dy != 0 {
                        let steps = dy.unsigned_abs();
                        let dir = if dy > 0 { 1 } else { -1 };
                        for _ in 0..steps {
                            self.bank_parts_step_lane(dir);
                        }
                    }
                    if dx != 0 {
                        let steps = dx.unsigned_abs();
                        let dir = if dx > 0 { 1 } else { -1 };
                        for _ in 0..steps {
                            self.bank_parts_step_part(dir);
                        }
                    }
                }
                BankMode::Material => {
                    let delta = if dy != 0 { dy } else { dx };
                    let ids: Vec<Id> = self.visible_nodes().iter().map(|n| n.id).collect();
                    if !ids.is_empty() {
                        let cur = self
                            .selected_node
                            .and_then(|sel| ids.iter().position(|&id| id == sel))
                            .unwrap_or(0);
                        let next = step_clamped(cur, delta, ids.len());
                        self.select_library_node(Some(ids[next]));
                        self.follow_deck();
                    }
                }
            },
            DeckKind::Graph => {
                self.graph_move_cursor(dx, dy);
            }
            DeckKind::Instrument => {
                let inst_id = self.detail_instrument().or(self.selected_instrument);
                match self.rack_ui.tab {
                    RackTab::Patchbay => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.rack_patchbay_move_col(id, dx);
                            }
                            if dy != 0 {
                                self.rack_patchbay_move_row(id, dy);
                            }
                        }
                    }
                    RackTab::Panel => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.step_rack_panel_pill(id, dx);
                            }
                        }
                        if dy != 0 {
                            let count = self.control_descriptors().len();
                            if count > 0 {
                                self.control_cursor = step_clamped(self.control_cursor, dy, count);
                            }
                        }
                    }
                    RackTab::Zones => {
                        if let Some(id) = inst_id {
                            if dx != 0 {
                                self.rack_zones_step(id, dx);
                            }
                        }
                        if dy != 0 {
                            let count = self.control_descriptors().len();
                            if count > 0 {
                                self.control_cursor = step_clamped(self.control_cursor, dy, count);
                            }
                        }
                    }
                }
            }
            DeckKind::Effect | DeckKind::Placement | DeckKind::Lane | DeckKind::Channel => {
                let delta = if dy != 0 { dy } else { dx };
                let count = self.control_descriptors().len();
                if count > 0 {
                    self.control_cursor = step_clamped(self.control_cursor, delta, count);
                }
            }
            DeckKind::Macros => {
                if dx != 0 {
                    self.step_macro_slot(dx);
                }
                if dy != 0 {
                    self.step_macro_vertical(dy, false);
                }
            }
            DeckKind::Take => {
                let delta = if dx != 0 { dx } else { dy };
                self.take_step_bar(delta);
            }
            DeckKind::Midi => {
                let delta = if dy != 0 { dy } else { dx };
                match self.devices.tab {
                    DevicesTab::Audio => self.step_audio_deck_cursor(delta),
                    DevicesTab::Midi => self.step_midi_deck_cursor(delta),
                }
            }
            DeckKind::Output => {}
        }
    }

    fn scroll_active_overlay(&mut self, dx: isize, dy: isize) -> bool {
        let Some(top) = self.overlays.top() else {
            return false;
        };
        let delta = if dy != 0 { dy } else { dx };
        match top {
            ActiveOverlay::Help => {
                let count = self.help_entry_count();
                self.help_ui.overlay_scroll =
                    step_clamped(self.help_ui.overlay_scroll, delta, count);
            }
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let count = self.inspect_overlay_lines().len();
                self.help_ui.overlay_scroll =
                    step_clamped(self.help_ui.overlay_scroll, delta, count);
            }
            ActiveOverlay::Settings => {
                let count = self.settings_row_targets().len();
                self.settings_ui.cursor = step_clamped(self.settings_ui.cursor, delta, count);
            }
            ActiveOverlay::SongProperties(_) => {
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = step_clamped(sp.cursor, delta, SongPropRow::ALL.len());
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(mut hub) = self.overlays.take_file_hub() {
                    let count = hub.row_count();
                    hub.cursor = step_clamped(hub.cursor, delta, count);
                    if hub.tab.is_list_tab() {
                        self.warm_file_hub_preview(&mut hub);
                    }
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                }
            }
            ActiveOverlay::Browser(_) => {
                let _ = self.browser_move(delta);
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let count = pb.visible_indices().len();
                    pb.cursor = step_clamped(pb.cursor, delta, count);
                }
                let _ = self.apply_preset_browser_preview();
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    let count = gb.visible_indices().len();
                    gb.cursor = step_clamped(gb.cursor, delta, count);
                }
                let _ = self.apply_groove_browser_preview();
            }
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays.picker_mut() {
                    picker.step_cursor(delta);
                }
            }
            ActiveOverlay::Palette(_) => {
                self.move_palette_cursor(delta);
            }
            ActiveOverlay::Radial(_) => {
                self.radial_step_cursor(delta);
            }
            ActiveOverlay::Create { .. } => {
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = step_clamped(*c, delta, drafts::CREATE_CHOICES.len());
                }
            }
            ActiveOverlay::Tutorial => {
                self.help_ui.tutorial_step =
                    step_clamped(self.help_ui.tutorial_step, delta, TUTORIAL.len());
            }
            ActiveOverlay::ArrangementInspect => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                self.arrange_ui.source_cursor =
                    step_clamped(self.arrange_ui.source_cursor, delta, count);
            }
            ActiveOverlay::Authoring { .. } => {
                let project = self.doc.project().clone();
                if let Some(draft) = self.overlays.authoring_mut() {
                    draft.step_candidate(&project, delta);
                }
            }
            ActiveOverlay::Workflow { .. } => {
                let project = self.doc.project().clone();
                if let Some(draft) = self.overlays.workflow_mut() {
                    draft.step_candidate(&project, delta);
                }
            }
            ActiveOverlay::Confirm(_)
            | ActiveOverlay::ValueInput(_)
            | ActiveOverlay::Search { .. } => {}
        }
        true
    }

    /// Apply one typed [`PointerOp`] through the session's authoritative controller paths.
    pub fn apply_pointer_op(&mut self, op: PointerOp) -> Result<Outcome> {
        let res = self.apply_pointer_op_inner(op);
        self.sync_viewports();
        res
    }

    fn apply_pointer_op_inner(&mut self, op: PointerOp) -> Result<Outcome> {
        if !is_coalesced_drag_op(&op) && !self.pointer_drag.active {
            self.doc.break_coalesce();
        }
        match op {
            // ── Chrome & Focus ──
            PointerOp::TogglePlay => self.toggle_play_or_stop_preview(),
            PointerOp::ClearClips => self.apply(Action::ClearMeters { channel: None }),
            PointerOp::CycleFollow => self.apply(Action::ToggleFollow),
            PointerOp::FocusSpot(spot) => {
                if self.layout.deck(spot).is_some_and(|d| d.kind.focusable()) {
                    let prev = self.layout.focus();
                    self.stash_focused();
                    if self.layout.set_focus(spot) {
                        if spot != prev
                            && matches!(
                                self.input.workspace_mode,
                                state::WorkspaceMode::Edit | state::WorkspaceMode::Insert
                            )
                        {
                            self.input.workspace_mode = state::WorkspaceMode::Normal;
                        }
                        self.load_focused();
                        if spot != prev {
                            self.reset_midi_pickup();
                        }
                        self.sync_view();
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::OpenDeck(kind) => self.pointer_open_deck(kind),
            PointerOp::ActivateTrailCrumb(index) => {
                self.activate_trail_crumb(index);
                Ok(Outcome::default())
            }
            PointerOp::DismissOverlay => self.dismiss_active_overlay(),

            // ── Arrange ──
            PointerOp::SeekArrangeStep { step } => {
                let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
                let clamped = step.min(max_step);
                self.set_arrange_cursor(None, clamped);
                self.apply(Action::CueSong {
                    step: clamped as usize,
                    play: self.live.playing,
                })
            }
            PointerOp::SelectArrangeSection { instance_id } => {
                if let Some((start_step, name)) = self
                    .doc
                    .project()
                    .instances
                    .iter()
                    .find(|inst| inst.id == instance_id)
                    .map(|inst| {
                        let name = self
                            .doc
                            .project()
                            .section(inst.section)
                            .map_or_else(|| "Section".to_string(), |s| s.name.clone());
                        (inst.start_step, name)
                    })
                {
                    self.set_arrange_cursor(None, start_step);
                    let bar = self
                        .doc
                        .project()
                        .bar_map()
                        .bar_at_step(u64::from(start_step))
                        .bar
                        + 1;
                    self.status = format!("Section '{name}' · bar {bar}");
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectArrangeLane { lane_id } => {
                if self.lane(lane_id).is_some() {
                    self.suspend_follow();
                    self.selected_lane = Some(lane_id);
                    self.select_at_cursor();
                }
                Ok(Outcome::default())
            }
            PointerOp::ToggleLaneMute { lane_id } => self.apply(Action::SetLaneMuted {
                lane: lane_id,
                muted: !self.effective_lane_muted(lane_id),
            }),
            PointerOp::ToggleLaneSolo { lane_id } => self.apply(Action::SetLaneSolo {
                lane: lane_id,
                solo: !self.effective_lane_solo(lane_id),
            }),
            PointerOp::SelectArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                self.select_arrange_placement(lane_id, placement_id, start_step);
                Ok(Outcome::default())
            }
            PointerOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                self.select_arrange_placement(lane_id, placement_id, start_step);
                if let Some(block) = self.block(placement_id) {
                    match block.kind {
                        BlockKind::Play { placement, .. } => {
                            self.select_node(placement.node)?;
                        }
                        BlockKind::Silence { .. } => {
                            self.select_placement(placement_id)?;
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::MoveArrangePlacement {
                lane_id,
                placement_id,
                new_start_step,
            } => {
                let block = self.block(placement_id).context("Placement missing")?;
                let key = self.pointer_coalesce_key(CoalesceKey::PlacementShape(placement_id));
                let out = self.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(new_start_step),
                    i64::from(block.length_steps()),
                    true,
                    false,
                    key,
                    true,
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::ResizeArrangePlacement {
                lane_id,
                placement_id,
                new_length_steps,
            } => {
                let block = self.block(placement_id).context("Placement missing")?;
                let min_len = block
                    .as_play()
                    .and_then(|p| p.exceptions.iter().map(|e| e.step.saturating_add(1)).max())
                    .unwrap_or(4)
                    .max(4);
                let length = new_length_steps.max(min_len);
                let key = self.pointer_coalesce_key(CoalesceKey::PlacementShape(placement_id));
                let out = self.set_placement_span_with_lane_and_key(
                    placement_id,
                    Some(lane_id),
                    i64::from(block.start_step()),
                    i64::from(length),
                    false,
                    false,
                    key,
                    true,
                )?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }

            // ── Pattern ──
            PointerOp::SelectPatternStep { step } => {
                self.suspend_follow();
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                self.clamp_note_voice();
                Ok(Outcome::default())
            }
            PointerOp::TogglePatternNote { step, midi } => {
                self.pointer_toggle_pattern_note(step, midi)
            }
            PointerOp::SetPatternNoteGate { step, voice, gate } => {
                self.pointer_set_pattern_note_gate(step, voice, gate)
            }
            PointerOp::SetPatternNoteVelocity {
                step,
                voice,
                velocity,
            } => self.pointer_set_pattern_note_velocity(step, voice, velocity),
            PointerOp::ToggleRhythmStep { step } => {
                self.suspend_follow();
                let Some(id) = self.selected_node else {
                    return Ok(Outcome::default());
                };
                if let Some(NodeBody::Rhythm { steps }) = self.node(id).map(|n| &n.body).cloned() {
                    if steps.is_empty() {
                        return Ok(Outcome::default());
                    }
                    let idx = step % steps.len();
                    self.cursor = idx;
                    return self.apply(Action::Edit {
                        edit: Edit::SetRhythm {
                            node: id,
                            step: idx,
                            active: !steps[idx],
                        },
                    });
                }
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                Ok(Outcome::default())
            }
            PointerOp::SetValuePoint { index, value } => self.pointer_set_value_point(index, value),
            PointerOp::OpenSourceNode { node_id } => {
                if self.node(node_id).is_some() {
                    self.select_node(node_id)?;
                }
                Ok(Outcome::default())
            }

            // ── Rack & Effect ──
            PointerOp::SelectRackTab(tab) => {
                self.set_rack_tab(tab);
                self.rack_ui.patchbay_cable_id = None;
                if tab == RackTab::Patchbay {
                    if let Some(inst_id) = self.detail_instrument().or(self.selected_instrument) {
                        if let Some(zone) = self.active_rack_zone(inst_id).cloned() {
                            self.clamp_patchbay_state(&zone);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectRackModule(slot) => {
                self.set_rack_panel_slot(slot);
                Ok(Outcome::default())
            }
            PointerOp::SelectRackZone(index) => {
                if let Some(inst_id) = self.detail_instrument().or(self.selected_instrument) {
                    if let Some(rack) = self.instrument(inst_id).map(|i| i.rack.clone()) {
                        self.rack_ui.zone_cursor = rack.clamp_zone_index(index);
                        self.rack_ui.panel_slot = 0;
                        self.rack_ui.patchbay_cable_id = None;
                        self.clamp_rack_state(&rack);
                        let len = self.control_descriptors().len();
                        self.control_cursor = self.control_cursor.min(len.saturating_sub(1));
                        self.update_zone_tab_status(inst_id);
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectRackCable(cable_id) => {
                if let Some(inst_id) = self.detail_instrument().or(self.selected_instrument) {
                    if let Some(zone) = self.active_rack_zone(inst_id).cloned() {
                        if zone.cable(cable_id).is_some() {
                            self.rack_ui.patchbay_cable_id = Some(cable_id);
                            self.status = self.describe_patchbay_cable(&zone, cable_id);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectPatchbayNode { col, row, open } => {
                self.rack_ui.patchbay_col = col.min(3);
                self.rack_ui.patchbay_row = row;
                self.rack_ui.patchbay_cable_id = None;
                if let Some(inst_id) = self.detail_instrument().or(self.selected_instrument) {
                    if let Some(zone) = self.active_rack_zone(inst_id).cloned() {
                        let focused_mod = self.clamp_patchbay_state(&zone);
                        if open {
                            if let Some(mod_id) = focused_mod {
                                self.focus_rack_module_panel(inst_id, mod_id);
                            }
                        } else {
                            self.update_patchbay_status(&zone);
                        }
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::ConnectRackCable {
                from_module,
                to_module,
            } => self.pointer_connect_rack_cable(from_module, to_module),
            PointerOp::DisconnectRackCable { cable_id } => {
                let inst_id = self
                    .detail_instrument()
                    .or(self.selected_instrument)
                    .context("Select an instrument")?;
                let zone_id = self
                    .active_rack_zone(inst_id)
                    .context("Active rack zone missing")?
                    .id;
                if self.rack_ui.patchbay_cable_id == Some(cable_id) {
                    self.rack_ui.patchbay_cable_id = None;
                }
                self.apply(Action::RackDisconnectCable {
                    instrument: inst_id,
                    zone: zone_id,
                    cable: cable_id,
                })
            }
            PointerOp::SelectControlRow(row) => {
                self.select_control(row);
                Ok(Outcome::default())
            }
            PointerOp::SetParamNormalized { address, norm } => {
                self.pointer_set_param_normalized(address, norm)
            }
            PointerOp::SetParamPairNormalized { a, b } => {
                self.pointer_set_param_pair_normalized(a, b)
            }
            PointerOp::ToggleFocusedEffectBypass => {
                if let Detail::Effect(device) = self.detail {
                    return self.toggle_effect_bypass(device);
                }
                if self.mixer_canvas_focused() {
                    self.clamp_mixer_slot();
                    if let MixerSlot::Insert(idx) = self.view_state.mixer_slot {
                        if let Some(device) = self.mixer_focused_insert(idx) {
                            return self.toggle_effect_bypass(device);
                        }
                    }
                }
                Ok(Outcome::default())
            }

            // ── Mixer ──
            PointerOp::SelectMixerChannel(channel) => {
                if self.strip(channel).is_some() {
                    self.selected_channel = channel;
                    self.clamp_mixer_slot();
                    self.follow_deck();
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectMixerSlot(slot) => {
                self.set_mixer_slot(slot);
                Ok(Outcome::default())
            }
            PointerOp::SetChannelFader { channel, norm } => {
                if self.strip(channel).is_some() {
                    self.selected_channel = channel;
                    self.clamp_mixer_slot();
                }
                self.pointer_set_param_normalized(
                    ParamAddress::Channel {
                        channel,
                        param: ChannelParam::Gain,
                    },
                    norm,
                )
            }
            PointerOp::SetChannelPan { channel, norm } => {
                if self.strip(channel).is_some() {
                    self.selected_channel = channel;
                    self.clamp_mixer_slot();
                }
                self.pointer_set_param_normalized(
                    ParamAddress::Channel {
                        channel,
                        param: ChannelParam::Pan,
                    },
                    norm,
                )
            }
            PointerOp::ToggleChannelMute(channel) => self.apply(Action::SetChannelMuted {
                channel,
                muted: !self.doc.flags().channel_muted(channel),
            }),
            PointerOp::ToggleChannelSolo(channel) => {
                if channel == ChannelRef::Master {
                    self.status = "Master cannot be soloed".into();
                    return Ok(Outcome::default());
                }
                self.apply(Action::SetChannelSolo {
                    channel,
                    solo: !self.doc.flags().channel_solo(channel),
                })
            }
            PointerOp::OpenChannelInsert { channel, slot } => {
                if let Some(device) = self.channel_inserts(channel).get(slot).map(|d| d.id) {
                    self.open_effect(device)?;
                }
                Ok(Outcome::default())
            }

            // ── Sample ──
            PointerOp::SetSampleCursor { frame } => {
                if let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                {
                    if let Some(sample) = self.loaded_sample_for(inst, zone, module) {
                        if sample.frames > 0 {
                            let clamped = frame.min(sample.frames - 1);
                            self.sample_ui.cursor_frame = clamped;
                            let (vs, _) = sample_deck_window(
                                clamped,
                                sample.frames,
                                self.sample_ui.zoom,
                                self.sample_ui.view_start_frame,
                            );
                            self.sample_ui.view_start_frame = vs;
                            self.update_sample_deck_status(inst, zone, module);
                            return Ok(Outcome::default());
                        }
                    }
                }
                self.sample_ui.cursor_frame = frame;
                Ok(Outcome::default())
            }
            PointerOp::SetSampleCrop { start, end } => self.pointer_set_sample_crop(start, end),
            PointerOp::SetSampleLoop { start, end } => self.pointer_set_sample_loop(start, end),
            PointerOp::SelectSampleSlice { index } => {
                let Some((inst, zone, module)) = self
                    .focused_sample_target()
                    .or_else(|| self.resolve_sample_deck_target())
                else {
                    return Ok(Outcome::default());
                };
                let Some(slice_frame) = self
                    .sampler_module_at(inst, zone, module)
                    .and_then(|s| s.slices.get(index))
                    .map(|s| s.frame)
                else {
                    return Ok(Outcome::default());
                };
                let frames = self
                    .loaded_sample_for(inst, zone, module)
                    .map_or(0, |s| s.frames);
                let clamped = if frames > 0 {
                    slice_frame.min(frames - 1)
                } else {
                    slice_frame
                };
                self.sample_ui.cursor_frame = clamped;
                if frames > 0 {
                    let (vs, _) = sample_deck_window(
                        clamped,
                        frames,
                        self.sample_ui.zoom,
                        self.sample_ui.view_start_frame,
                    );
                    self.sample_ui.view_start_frame = vs;
                }
                self.update_sample_deck_status(inst, zone, module);
                Ok(Outcome::default())
            }
            PointerOp::MoveSampleSlice { index, frame } => {
                self.pointer_move_sample_slice(index, frame)
            }
            PointerOp::SelectSampleToolbar(index) => {
                if let Some(&field) = SampleToolbarField::ALL.get(index) {
                    self.sample_ui.toolbar_field = field;
                    self.status = format!("Sample toolbar · {}", field.label());
                }
                Ok(Outcome::default())
            }

            // ── Bank, Macros, Graphs, Devices, Overlays ──
            PointerOp::LaunchBankSection { index } => {
                if let Some(section_id) = self.effective_bank_sections().get(index).copied() {
                    let key_hint = self.section_key_char(section_id);
                    return self.trigger_section_jump_by_id(section_id, key_hint);
                }
                Ok(Outcome::default())
            }
            PointerOp::LaunchBankSlot { lane_idx, slot_idx } => {
                let Some((lane_id, entry)) = self
                    .doc
                    .project()
                    .lanes
                    .get(lane_idx)
                    .map(|lane| (lane.id, lane.launch.get(slot_idx).copied()))
                else {
                    return Ok(Outcome::default());
                };
                self.view_state.bank_lane_idx = lane_idx;
                self.view_state.bank_launch_idx = slot_idx;
                self.sync_bank_part_selection();
                if let Some(entry) = entry {
                    return self.apply(Action::Launch {
                        lane: lane_id,
                        entry,
                        at: None,
                    });
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectBankMaterial { index, open } => {
                if let Some(node_id) = self.visible_nodes().get(index).map(|n| n.id) {
                    if open {
                        self.select_node(node_id)?;
                    } else {
                        self.select_library_node(Some(node_id));
                        self.follow_deck();
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectMacro { index } => {
                self.set_macro_slot(usize::from(index));
                Ok(Outcome::default())
            }
            PointerOp::SetMacroValue { index, value } => {
                ensure!(value.is_finite(), "Macro value must be finite");
                ensure!(
                    usize::from(index) < MAX_PROJECT_MACROS,
                    "Macro slot must be 1..={MAX_PROJECT_MACROS}"
                );
                let clamped = value.clamp(0.0, 1.0);
                self.view_state.macro_cursor = usize::from(index);
                let target = ParamAddress::Macro { index };
                if self.doc.project().is_driven(target) || self.live.live_value(target).is_some() {
                    return self.set_macro_by_hand(index, clamped, true);
                }
                let key = self.pointer_param_coalesce_key(target);
                let out = self.commit_macro_value_with_key(index, clamped, key, true)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::SelectMacroBinding { index, binding } => {
                let slot = usize::from(index).min(MAX_PROJECT_MACROS - 1);
                self.view_state.macro_cursor = slot;
                let count = self
                    .doc
                    .project()
                    .macro_control(slot as u8)
                    .map_or(0, |m| m.bindings.len());
                self.view_state.macro_binding_cursor = (count > 0).then(|| binding.min(count - 1));
                Ok(Outcome::default())
            }
            PointerOp::SelectGraphNode { col, row, open } => {
                self.view_state.graph_mode = GraphMode::Signal;
                let cols = self.graph_target_columns();
                if !cols.is_empty() {
                    let c = col.min(cols.len() - 1);
                    let r = row.min(cols[c].len().saturating_sub(1));
                    self.view_state.graph_col = c;
                    self.view_state.graph_row = r;
                    if open {
                        return self
                            .signal_graph_open_target()
                            .unwrap_or_else(|| Ok(Outcome::default()));
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectSignalCable { index } => {
                self.select_signal_graph_cable(index);
                Ok(Outcome::default())
            }
            PointerOp::SelectCompositionNode { col, row, open } => {
                self.view_state.graph_mode = GraphMode::Composition;
                let cols = self.composition_columns();
                if !cols.is_empty() {
                    let c = col.min(cols.len() - 1);
                    let r = row.min(cols[c].len().saturating_sub(1));
                    self.view_state.composition_col = c;
                    self.view_state.composition_row = r;
                    if open {
                        return self
                            .comp_graph_open_target()
                            .unwrap_or_else(|| Ok(Outcome::default()));
                    }
                }
                Ok(Outcome::default())
            }
            PointerOp::SelectDevicesTab(tab) => {
                self.devices.tab = tab;
                self.status = match tab {
                    DevicesTab::Audio => {
                        "Devices · Audio · H/L tab · j/k row · w/b group · e edit · Enter pick/run · r rescan"
                            .into()
                    }
                    DevicesTab::Midi => {
                        "Devices · MIDI · H/L tab · j/k row · w/b group · e edit · Enter pick/learn · a add · r rescan"
                            .into()
                    }
                };
                Ok(Outcome::default())
            }
            PointerOp::SelectDevicesRow { row, activate } => match self.devices.tab {
                DevicesTab::Audio => {
                    let total = AudioDeckRow::ALL.len();
                    self.devices.cursor = row.min(total.saturating_sub(1));
                    if activate {
                        self.activate_audio_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
                DevicesTab::Midi => {
                    let total =
                        crate::midi::MidiDeckRow::COUNT + self.effective_midi_mappings().len();
                    self.midi.cursor = row.min(total.saturating_sub(1));
                    if activate {
                        self.activate_midi_deck_row()
                    } else {
                        Ok(Outcome::default())
                    }
                }
            },
            PointerOp::SelectOverlayRow { row, activate } => {
                self.pointer_select_overlay_row(row, activate)
            }
            PointerOp::SelectOverlayTab(tab) => self.pointer_select_overlay_tab(tab),
            PointerOp::ActivateOverlayButton { index } => {
                self.pointer_activate_overlay_button(index)
            }
            PointerOp::FocusOverlaySearch => self.pointer_focus_overlay_search(),

            // ── Capsule Radial & In-Place Stage Mode ──
            PointerOp::OpenRadial {
                target,
                anchor_x,
                anchor_y,
            } => {
                self.open_radial(
                    target,
                    RadialOrigin::Pointer {
                        x: anchor_x,
                        y: anchor_y,
                    },
                );
                Ok(Outcome::default())
            }
            PointerOp::HoverRadialPetal { index } => {
                self.radial_hover_petal(index);
                Ok(Outcome::default())
            }
            PointerOp::ActivateRadialPetal { index } => self.activate_radial_petal(index),
            PointerOp::ScrubRadialPetal { index, norm } => {
                let addr = self
                    .radial()
                    .and_then(crate::radial::RadialMenuState::active_ring)
                    .and_then(|r| r.petals.get(index))
                    .and_then(|p| match p.kind {
                        crate::radial::RadialPetalKind::Sculpt { address, .. } => Some(address),
                        _ => None,
                    });
                let key = match addr {
                    Some(address) => self.pointer_param_coalesce_key(address),
                    None => self.pointer_coalesce_key(CoalesceKey::PointerDrag(
                        self.pointer_drag.gesture_id.max(1),
                    )),
                };
                let out = self.scrub_radial_petal_norm(index, norm, key)?;
                self.record_pointer_drag_edit(&out);
                Ok(out)
            }
            PointerOp::PopRadial => {
                self.radial_pop_or_close();
                Ok(Outcome::default())
            }
            PointerOp::CloseRadial => {
                self.close_radial();
                Ok(Outcome::default())
            }
            PointerOp::ToggleEditMode => {
                if !self.overlays.is_empty() {
                    return Ok(Outcome::default());
                }
                if self.is_edit() || self.is_insert() {
                    self.input.workspace_mode = state::WorkspaceMode::Normal;
                    self.status = "Normal mode".into();
                    Ok(self.release_held())
                } else if self.is_normal() {
                    self.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }

            // ── Scroll & Zoom ──
            PointerOp::ScrollDeck {
                deck,
                delta_x,
                delta_y,
            } => {
                self.scroll_deck(deck, delta_x, delta_y);
                Ok(Outcome::default())
            }
            PointerOp::ZoomDeckHorizontal { deck, factor } => {
                if !self.has_blocking_overlay() {
                    self.zoom_deck_horizontal(deck, factor);
                }
                Ok(Outcome::default())
            }
            PointerOp::ZoomDeckVertical { deck, factor } => {
                if !self.has_blocking_overlay() {
                    self.zoom_deck_vertical(deck, factor);
                }
                Ok(Outcome::default())
            }
            PointerOp::ResetDeckZoom { deck } => {
                self.reset_deck_zoom(deck);
                Ok(Outcome::default())
            }
        }
    }

    // ── Private PointerOp Helpers ──

    fn pointer_open_deck(&mut self, kind: DeckKind) -> Result<Outcome> {
        if matches!(
            self.input.workspace_mode,
            state::WorkspaceMode::Edit | state::WorkspaceMode::Insert
        ) {
            self.input.workspace_mode = state::WorkspaceMode::Normal;
        }
        match kind {
            DeckKind::Lane => {
                if let Some(id) = self.selected_lane {
                    self.open_lane(id)?;
                }
                Ok(Outcome::default())
            }
            DeckKind::Placement => {
                if let Some(id) = self.selected_placement {
                    self.open_placement(id)?;
                }
                Ok(Outcome::default())
            }
            DeckKind::Channel => {
                self.open_channel(self.selected_channel)?;
                Ok(Outcome::default())
            }
            DeckKind::Effect => {
                let device = match self.detail {
                    Detail::Effect(id) => Some(id),
                    _ => self
                        .channel_inserts(self.selected_channel)
                        .first()
                        .map(|d| d.id),
                };
                if let Some(id) = device {
                    self.open_effect(id)?;
                }
                Ok(Outcome::default())
            }
            other => self.open_deck(other),
        }
    }

    fn activate_trail_crumb(&mut self, index: usize) {
        let entries = self.trail_entries();
        let Some(back_idx) = entries.get(index).and_then(|(_, idx)| *idx) else {
            return;
        };
        if let Some(nav) = self.back.get(back_idx).cloned() {
            self.back.truncate(back_idx);
            self.restore_navigation(nav);
        }
    }

    fn dismiss_active_overlay(&mut self) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::PresetBrowser(_) | ActiveOverlay::GrooveBrowser(_) => {
                self.cancel_active_preview_browser()
            }
            ActiveOverlay::Browser(_) => Ok(self.close_browser()),
            ActiveOverlay::Create { .. }
            | ActiveOverlay::Workflow { .. }
            | ActiveOverlay::Authoring { .. } => {
                self.cancel_workflow_origin();
                Ok(Outcome::default())
            }
            ActiveOverlay::Search { .. } => {
                if let Some((_, Some(origin))) = self.overlays.take_search() {
                    self.restore_navigation(origin);
                } else {
                    self.overlays.take_search();
                    self.query.clear();
                }
                Ok(Outcome::default())
            }
            ActiveOverlay::ValueInput(_) => {
                self.overlays.take_value_input();
                Ok(Outcome::default())
            }
            ActiveOverlay::Picker(_) => {
                self.overlays.take_picker();
                if self.is_any_auditioning() {
                    self.stop_audition()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => {
                self.overlays.take_palette();
                Ok(Outcome::default())
            }
            ActiveOverlay::Radial(_) => {
                self.close_radial();
                Ok(Outcome::default())
            }
            ActiveOverlay::FileHub(_) | ActiveOverlay::SongProperties(_) => {
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Help
            | ActiveOverlay::Inspect
            | ActiveOverlay::Assets
            | ActiveOverlay::Tutorial => {
                self.help_ui.searching = false;
                self.help_ui.query.clear();
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Settings => {
                self.settings_ui.editing = None;
                self.settings_ui.editing_values = false;
                self.overlays.pop();
                Ok(Outcome::default())
            }
            ActiveOverlay::Confirm(_) | ActiveOverlay::ArrangementInspect => {
                self.overlays.pop();
                Ok(self.release_held())
            }
        }
    }

    fn select_arrange_placement(&mut self, lane_id: Id, placement_id: Id, start_step: u32) {
        self.suspend_follow();
        if self.lane(lane_id).is_some() {
            self.selected_lane = Some(lane_id);
        }
        let max_step = self.doc.project().arrangement_steps().saturating_sub(1) as u32;
        self.arrange_ui.step = start_step.min(max_step);
        self.select_at_cursor();
        if let Some(block) = self.block(placement_id) {
            self.selected_placement = Some(placement_id);
            if let Some(lane) = self.lane(block.lane) {
                self.selected_instrument = Some(lane.instrument);
            }
            if let Some(play) = block.as_play() {
                self.selected_node = Some(play.node);
            }
            self.follow_deck();
        }
    }

    fn pointer_toggle_pattern_note(&mut self, step: usize, midi: u8) -> Result<Outcome> {
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            self.clamp_note_voice();
            self.status = "Derived material is read-only · open a source or freeze to edit".into();
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        if let Some(pos) = voices.iter().position(|v| v.midi == midi) {
            self.note_voice = pos;
            let vel = voices[pos].velocity;
            if let Some(readout) = format_voice_readout(&voices, pos) {
                self.status = format!("Step {} · {readout}", self.cursor + 1);
            }
            let mut out = Outcome::default();
            self.attach_note_audition(&mut out, midi, vel);
            return Ok(out);
        }
        let pitch = self.pitch_for_midi(midi);
        let step_u32 = self.cursor as u32;
        let target_slot = if events.is_empty() {
            events.push(
                NoteEvent::note(step_u32, pitch)
                    .with_velocity(DEFAULT_VELOCITY)
                    .with_gate(DEFAULT_GATE),
            );
            StepVoiceSlot::Event(0)
        } else {
            ensure!(
                events[0].chord.len() < MAX_CHORD_TONES,
                "Event already has maximum {} chord voices",
                MAX_CHORD_TONES + 1
            );
            events[0].chord.push(ChordTone {
                pitch,
                velocity: DEFAULT_VELOCITY,
                gate: DEFAULT_GATE,
            });
            StepVoiceSlot::Chord {
                event: 0,
                tone: events[0].chord.len() - 1,
            }
        };
        let edit = self.edits_for_current_notes(events.clone())?;
        let mut out = self.apply(Action::Edit { edit })?;
        self.attach_note_audition(&mut out, midi, DEFAULT_VELOCITY);
        self.retrack_slot(&events, target_slot);
        Ok(out)
    }

    fn pointer_set_pattern_note_gate(
        &mut self,
        step: usize,
        voice: usize,
        gate: f32,
    ) -> Result<Outcome> {
        ensure!(gate.is_finite(), "Gate must be finite");
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        let Some(&target_voice) = voices.get(voice) else {
            return Ok(Outcome::default());
        };
        self.note_voice = voice;
        let next_gate = ((gate * 100.0).round() / 100.0)
            .clamp(param_ops::MIN_STEP_GATE, param_ops::MAX_STEP_GATE);
        match target_voice.slot {
            StepVoiceSlot::Event(idx) => {
                let ev = events.get_mut(idx).context("Event missing")?;
                ev.gate = next_gate;
            }
            StepVoiceSlot::Chord { event, tone } => {
                let c = events
                    .get_mut(event)
                    .and_then(|ev| ev.chord.get_mut(tone))
                    .context("Chord voice missing")?;
                c.gate = next_gate;
            }
        }
        let node = self.selected_node.unwrap_or(0);
        let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
            node,
            scope: self.scope,
            step: self.cursor,
        });
        let out = self.commit_step_coalesced_with_key(events.clone(), key, true)?;
        self.record_pointer_drag_edit(&out);
        self.retrack_slot(&events, target_voice.slot);
        Ok(out)
    }

    fn pointer_set_pattern_note_velocity(
        &mut self,
        step: usize,
        voice: usize,
        velocity: f32,
    ) -> Result<Outcome> {
        ensure!(velocity.is_finite(), "Velocity must be finite");
        self.suspend_follow();
        let max_step = self.current_length().saturating_sub(1);
        self.cursor = step.min(max_step);
        if !self.can_edit_current_node_notes() {
            return Ok(Outcome::default());
        }
        let mut events = self.current_notes()?;
        let (root_midi, scale) = self.editing_key();
        let voices = step_voices_sorted_in_key(root_midi, scale, &events);
        let Some(&target_voice) = voices.get(voice) else {
            return Ok(Outcome::default());
        };
        self.note_voice = voice;
        let next_vel = ((velocity * 100.0).round() / 100.0).clamp(0.05, 1.0);
        match target_voice.slot {
            StepVoiceSlot::Event(idx) => {
                let ev = events.get_mut(idx).context("Event missing")?;
                ev.velocity = next_vel;
            }
            StepVoiceSlot::Chord { event, tone } => {
                let c = events
                    .get_mut(event)
                    .and_then(|ev| ev.chord.get_mut(tone))
                    .context("Chord voice missing")?;
                c.velocity = next_vel;
            }
        }
        let node = self.selected_node.unwrap_or(0);
        let key = self.pointer_coalesce_key(CoalesceKey::NodeStep {
            node,
            scope: self.scope,
            step: self.cursor,
        });
        let out = self.commit_step_coalesced_with_key(events.clone(), key, true)?;
        self.record_pointer_drag_edit(&out);
        self.retrack_slot(&events, target_voice.slot);
        Ok(out)
    }

    fn pointer_set_value_point(&mut self, index: usize, value: f32) -> Result<Outcome> {
        ensure!(value.is_finite(), "Value must be finite");
        self.suspend_follow();
        let Some(node_id) = self.selected_node else {
            return Ok(Outcome::default());
        };
        let Some((unit, period)) = self.node(node_id).and_then(|n| match &n.body {
            NodeBody::Values { unit, period, .. } => Some((*unit, *period as usize)),
            _ => None,
        }) else {
            return Ok(Outcome::default());
        };
        let step = index.min(period.saturating_sub(1));
        self.cursor = step;
        let clamped = match unit {
            ValueUnit::Normalized => value.clamp(0.0, 1.0),
            ValueUnit::Degrees => value.round().clamp(-63.0, 63.0),
        };
        let key = self.pointer_coalesce_key(CoalesceKey::NodeValue {
            node: node_id,
            step,
        });
        let label = format!("Step {} value → {clamped:.2}", step + 1);
        let out = self.commit_coalesced(
            vec![Edit::SetValue {
                node: node_id,
                step: step as u32,
                value: Some(clamped),
            }],
            label,
            key,
            true,
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_connect_rack_cable(&mut self, from_module: u16, to_module: u16) -> Result<Outcome> {
        ensure!(from_module != to_module, "Cannot patch a module to itself");
        let inst_id = self
            .detail_instrument()
            .or(self.selected_instrument)
            .context("Select an instrument")?;
        let zone = self
            .active_rack_zone(inst_id)
            .context("Active rack zone missing")?
            .clone();
        let from_kind = zone
            .module(from_module)
            .with_context(|| format!("Source module m{from_module} missing"))?
            .kind
            .tag();
        let to_kind = zone
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?
            .kind
            .tag();
        ensure!(
            from_kind.has_output(),
            "Module '{}' has no patchable output",
            from_kind.label()
        );
        let to_port = to_kind.default_in_port(from_kind).with_context(|| {
            format!("Module '{}' has no patchable input ports", to_kind.label())
        })?;
        let amount = cable_default_amount(to_kind, to_port);
        self.apply(Action::RackConnectCable {
            instrument: inst_id,
            zone: zone.id,
            from_module,
            to_module,
            to_port,
            amount,
        })
    }

    fn pointer_set_param_normalized(
        &mut self,
        address: ParamAddress,
        norm: f32,
    ) -> Result<Outcome> {
        let key = self.pointer_param_coalesce_key(address);
        let out = self.set_param_normalized_with_key(address, norm, Some(key))?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_param_pair_normalized(
        &mut self,
        a: (ParamAddress, f32),
        b: (ParamAddress, f32),
    ) -> Result<Outcome> {
        let (addr_a, norm_a) = a;
        let (addr_b, norm_b) = b;
        ensure!(
            norm_a.is_finite() && norm_b.is_finite(),
            "Parameter values must be finite"
        );
        let clamped_a = norm_a.clamp(0.0, 1.0);
        let clamped_b = norm_b.clamp(0.0, 1.0);
        if addr_a == addr_b {
            return self.pointer_set_param_normalized(addr_b, clamped_b);
        }
        let (native_a, name_a, val_a) = self.resolve_param_normalized_display(addr_a, clamped_a)?;
        let (native_b, name_b, val_b) = self.resolve_param_normalized_display(addr_b, clamped_b)?;

        let driven_a =
            self.driven_target(addr_a).is_some() || self.live.live_value(addr_a).is_some();
        let driven_b =
            self.driven_target(addr_b).is_some() || self.live.live_value(addr_b).is_some();

        let mut out = Outcome::default();
        let mut edits = Vec::with_capacity(2);
        if driven_a {
            out.merge(self.ride(addr_a, &name_a, clamped_a)?);
        } else {
            edits.push(Edit::SetParam {
                address: addr_a,
                value: native_a,
            });
        }
        if driven_b {
            out.merge(self.ride(addr_b, &name_b, clamped_b)?);
        } else {
            edits.push(Edit::SetParam {
                address: addr_b,
                value: native_b,
            });
        }
        if !edits.is_empty() {
            let label = format!("{name_a} {val_a} · {name_b} {val_b}");
            let key = self.pointer_param_pair_coalesce_key(addr_a, addr_b);
            let committed = self.commit_coalesced(edits, label, key, true)?;
            self.record_pointer_drag_edit(&committed);
            let suffix_a = (!driven_a)
                .then(|| self.macro_override_status_suffix(addr_a))
                .flatten();
            let suffix_b = (!driven_b)
                .then(|| self.macro_override_status_suffix(addr_b))
                .flatten();
            if let Some(ref sa) = suffix_a {
                self.status.push_str(sa);
            }
            if let Some(ref sb) = suffix_b {
                if suffix_a.as_deref() != Some(sb.as_str()) {
                    self.status.push_str(sb);
                }
            }
            out.merge(committed);
        }
        Ok(out)
    }

    fn pointer_set_sample_crop(
        &mut self,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let (cur_start, cur_end) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, smp.sample_end)
        };
        let min_span = if frames > 16 { 16 } else { 1 };
        let new_start = start.map(|s| {
            if frames > 0 {
                let max_s = cur_end.saturating_sub(min_span);
                let clamped = s.min(max_s);
                if !self.pointer_drag.active {
                    sample
                        .as_ref()
                        .map_or(clamped, |buf| self.maybe_snap_frame(buf, clamped, 0, max_s))
                } else {
                    clamped
                }
            } else {
                s
            }
        });
        let eff_start = new_start.unwrap_or(cur_start);
        let new_end = end.map(|e| {
            if frames > 0 {
                let min_e = eff_start.saturating_add(min_span).min(frames);
                let raw = e.clamp(min_e, frames);
                let snapped = if !self.pointer_drag.active {
                    sample
                        .as_ref()
                        .map_or(raw, |buf| self.maybe_snap_frame(buf, raw, min_e, frames))
                } else {
                    raw
                };
                if snapped >= frames {
                    0
                } else {
                    snapped
                }
            } else {
                e
            }
        });
        let key = self.pointer_coalesce_key(CoalesceKey::SampleRegion {
            instrument: inst,
            zone,
            module,
        });
        let out = self.set_sampler_region_with_coalesce(
            inst,
            zone,
            module,
            new_start,
            new_end,
            None,
            None,
            None,
            None,
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_set_sample_loop(
        &mut self,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let (start_b, end_b) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, smp.sample_end)
        };
        let min_span = if frames > 16 { 16 } else { 1 };
        let cur_ls = if frames > 0 {
            smp.loop_start
                .clamp(start_b, end_b.saturating_sub(min_span))
        } else {
            smp.loop_start
        };
        let cur_le = if frames > 0 {
            if smp.loop_end == 0 {
                end_b
            } else {
                smp.loop_end
                    .clamp(cur_ls.saturating_add(min_span).min(end_b), end_b)
            }
        } else {
            smp.loop_end
        };
        let new_ls = start.map(|s| {
            if frames > 0 {
                let max_ls = cur_le.saturating_sub(min_span).max(start_b);
                let clamped = s.clamp(start_b, max_ls);
                if !self.pointer_drag.active {
                    sample.as_ref().map_or(clamped, |buf| {
                        self.maybe_snap_frame(buf, clamped, start_b, max_ls)
                    })
                } else {
                    clamped
                }
            } else {
                s
            }
        });
        let eff_ls = new_ls.unwrap_or(cur_ls);
        let new_le = end.map(|e| {
            if frames > 0 {
                let min_le = eff_ls.saturating_add(min_span).min(end_b);
                let clamped = e.clamp(min_le, end_b);
                if !self.pointer_drag.active {
                    sample.as_ref().map_or(clamped, |buf| {
                        self.maybe_snap_frame(buf, clamped, min_le, end_b)
                    })
                } else {
                    clamped
                }
            } else {
                e
            }
        });
        let enable_mode = (smp.loop_mode == SampleLoopMode::Off).then_some(SampleLoopMode::Forward);
        let key = self.pointer_coalesce_key(CoalesceKey::SampleRegion {
            instrument: inst,
            zone,
            module,
        });
        let out = self.set_sampler_region_with_coalesce(
            inst,
            zone,
            module,
            None,
            None,
            enable_mode,
            new_ls,
            new_le.or_else(|| {
                (smp.loop_end == 0 && new_ls.is_some() && frames > 0).then_some(cur_le)
            }),
            None,
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_move_sample_slice(&mut self, index: usize, frame: usize) -> Result<Outcome> {
        let (inst, zone, module) = self
            .focused_sample_target()
            .or_else(|| self.resolve_sample_deck_target())
            .context("No active Sampler target")?;
        let smp = self
            .sampler_module_at(inst, zone, module)
            .context("Sampler module missing")?
            .clone();
        if index >= smp.slices.len() {
            return Ok(Outcome::default());
        }
        let sample = self.loaded_sample_for(inst, zone, module);
        let frames = sample.as_ref().map_or(0, |s| s.frames);
        let sr = sample.as_ref().map_or(0, |s| s.sample_rate);
        let (start, end) = if frames > 0 {
            effective_sampler_bounds(&smp, frames)
        } else {
            (smp.sample_start, usize::MAX)
        };
        let min_f = if index == 0 {
            start
        } else {
            smp.slices[index - 1].frame.saturating_add(16)
        };
        let max_f = if index + 1 < smp.slices.len() {
            smp.slices[index + 1].frame.saturating_sub(16)
        } else if frames > 0 {
            end.saturating_sub(16)
        } else {
            usize::MAX
        };
        if min_f > max_f {
            return Ok(Outcome::default());
        }
        let raw_next = frame.clamp(min_f, max_f);
        let next_frame = if !self.pointer_drag.active {
            sample.as_ref().map_or(raw_next, |buf| {
                self.maybe_snap_frame(buf, raw_next, min_f, max_f)
            })
        } else {
            raw_next
        };
        self.sample_ui.cursor_frame = next_frame;
        if frames > 0 {
            let (nvs, _) = sample_deck_window(
                next_frame,
                frames,
                self.sample_ui.zoom,
                self.sample_ui.view_start_frame,
            );
            self.sample_ui.view_start_frame = nvs;
        }
        let time_str = format_sample_time(next_frame, sr);
        let key = self.pointer_coalesce_key(CoalesceKey::SampleSliceMove {
            instrument: inst,
            zone,
            module,
            index,
        });
        let frames_opt = (frames > 0).then_some(frames);
        let out = self.commit_sampler_edit(
            inst,
            zone,
            module,
            |s| {
                if let Some(sl) = s.slices.get_mut(index) {
                    sl.frame = next_frame;
                }
                normalize_slices(&mut s.slices, frames_opt);
            },
            format!("Moved slice {} → {time_str} (f{next_frame})", index + 1),
            Some((key, true)),
        )?;
        self.record_pointer_drag_edit(&out);
        Ok(out)
    }

    fn pointer_select_overlay_row(&mut self, row: usize, activate: bool) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Picker(_) => {
                if let Some(picker) = self.overlays.picker_mut() {
                    picker.set_cursor(row);
                }
                if activate {
                    self.choose_picked(None)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Palette(_) => {
                let count = self
                    .overlays
                    .palette()
                    .map_or(0, |p| self.filtered_palette_count(p));
                if let Some(p) = self.overlays.palette_mut() {
                    p.cursor = row.min(count.saturating_sub(1));
                }
                if activate {
                    self.activate_palette_selection()
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Browser(_) => {
                let count = self.assets.library.filtered_count();
                self.assets.library.cursor = row.min(count.saturating_sub(1));
                self.refresh_browser_selection(false)?;
                if activate {
                    self.accept_browser_selection()
                } else {
                    Ok(self.stop_preview_audition_silent())
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    let count = pb.visible_indices().len();
                    pb.cursor = row.min(count.saturating_sub(1));
                }
                if activate {
                    self.commit_preset_browser()
                } else {
                    self.apply_preset_browser_preview()
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    let count = gb.visible_indices().len();
                    gb.cursor = row.min(count.saturating_sub(1));
                }
                if activate {
                    self.commit_groove_browser()
                } else {
                    self.apply_groove_browser_preview()
                }
            }
            ActiveOverlay::Settings => {
                let targets = self.settings_row_targets();
                if targets.is_empty() {
                    return Ok(Outcome::default());
                }
                let clamped = row.min(targets.len() - 1);
                self.settings_ui.cursor = clamped;
                if activate {
                    self.activate_settings_row(targets[clamped])
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::SongProperties(_) => {
                let clamped = row.min(SongPropRow::ALL.len() - 1);
                if let Some(sp) = self.overlays.song_props_mut() {
                    sp.cursor = clamped;
                }
                if activate {
                    self.activate_song_property(SongPropRow::from_index(clamped))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(mut hub) = self.overlays.take_file_hub() {
                    let max_row = hub.row_count().saturating_sub(1);
                    hub.cursor = row.min(max_row);
                    if hub.tab.is_list_tab() {
                        self.warm_file_hub_preview(&mut hub);
                    }
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                }
                if activate {
                    self.handle_file_hub(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Create { .. } => {
                let max = drafts::CREATE_CHOICES.len().saturating_sub(1);
                if let Some(c) = self.overlays.create_cursor_mut() {
                    *c = row.min(max);
                }
                if activate {
                    self.handle_create(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Help => {
                let max = self.help_entry_count().saturating_sub(1);
                self.help_ui.overlay_scroll = row.min(max);
                Ok(Outcome::default())
            }
            ActiveOverlay::Inspect | ActiveOverlay::Assets => {
                let max = self.inspect_overlay_lines().len().saturating_sub(1);
                self.help_ui.overlay_scroll = row.min(max);
                Ok(Outcome::default())
            }
            ActiveOverlay::Tutorial => {
                self.help_ui.tutorial_step = row.min(TUTORIAL.len().saturating_sub(1));
                Ok(Outcome::default())
            }
            ActiveOverlay::ArrangementInspect => {
                let count = self
                    .arrangement_inspection()
                    .map_or(0, |view| view.sources.len());
                if count > 0 {
                    self.arrange_ui.source_cursor = row.min(count - 1);
                    if activate {
                        return self.handle_arrangement_inspection(KeyEvent::new(
                            KeyCode::Enter,
                            KeyModifiers::NONE,
                        ));
                    }
                }
                Ok(Outcome::default())
            }
            ActiveOverlay::Authoring { .. } => {
                let project = self.doc.project().clone();
                let selected = self
                    .overlays
                    .authoring_mut()
                    .is_some_and(|draft| draft.select_candidate_row(&project, row));
                if selected && activate {
                    self.handle_authoring(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Workflow { .. } => {
                let project = self.doc.project().clone();
                let selected = self
                    .overlays
                    .workflow_mut()
                    .is_some_and(|draft| draft.select_candidate_row(&project, row));
                if selected && activate {
                    self.handle_workflow(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Radial(_) => {
                self.radial_hover_petal(row);
                if activate {
                    self.activate_radial_petal(row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::Confirm(_) => {
                if activate {
                    self.pointer_activate_overlay_button(row)
                } else {
                    Ok(Outcome::default())
                }
            }
            ActiveOverlay::ValueInput(_) | ActiveOverlay::Search { .. } => Ok(Outcome::default()),
        }
    }

    fn pointer_focus_overlay_search(&mut self) -> Result<Outcome> {
        let Some(top) = self.overlays.top() else {
            return Ok(Outcome::default());
        };
        match top {
            ActiveOverlay::Browser(_) => {
                if let Some(b) = self.overlays.browser_mut() {
                    b.searching = true;
                }
            }
            ActiveOverlay::PresetBrowser(_) => {
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.searching = true;
                }
            }
            ActiveOverlay::GrooveBrowser(_) => {
                if let Some(gb) = self.overlays.groove_browser_mut() {
                    gb.searching = true;
                }
            }
            ActiveOverlay::Picker(_) => {
                let _ = self.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
            }
            ActiveOverlay::Help => {
                self.help_ui.searching = true;
            }
            ActiveOverlay::FileHub(_) => {
                if let Some(hub) = self.overlays.file_hub_mut() {
                    if hub.tab.is_list_tab() {
                        hub.searching = true;
                    }
                }
            }
            ActiveOverlay::Authoring { .. } => {
                if let Some(draft) = self.overlays.authoring_mut() {
                    let _ = draft.focus_search();
                }
            }
            ActiveOverlay::Workflow { .. } => {
                if let Some(draft) = self.overlays.workflow_mut() {
                    let _ = draft.focus_search();
                }
            }
            _ => {}
        }
        Ok(Outcome::default())
    }

    fn pointer_activate_overlay_button(&mut self, index: usize) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Confirm(action)) => {
                let act = action.clone();
                if index == 0 {
                    self.handle_confirm_overlay(
                        act,
                        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                    )
                } else {
                    self.dismiss_active_overlay()
                }
            }
            Some(ActiveOverlay::FileHub(_)) if index == 0 => {
                if let Some(hub) = self.overlays.take_file_hub() {
                    let out = self.request_file_hub_dialog(&hub);
                    self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                    return Ok(out);
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn pointer_select_overlay_tab(&mut self, tab: usize) -> Result<Outcome> {
        match self.overlays.top() {
            Some(ActiveOverlay::Help) => {
                let max = crate::view::HelpTab::ALL.len().saturating_sub(1);
                self.help_ui.tab = tab.min(max);
                self.help_ui.overlay_scroll = 0;
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::FileHub(_)) => {
                if let Some(&target_tab) = FileHubTab::ALL.get(tab) {
                    if let Some(mut hub) = self.overlays.take_file_hub() {
                        self.switch_file_hub_tab(&mut hub, target_tab);
                        self.open_sheet_overlay(ActiveOverlay::FileHub(hub));
                    }
                }
                Ok(Outcome::default())
            }
            Some(ActiveOverlay::PresetBrowser(_)) => {
                let max = preset_browser::PRESET_CATEGORIES.len().saturating_sub(1);
                if let Some(pb) = self.overlays.preset_browser_mut() {
                    pb.category_idx = tab.min(max);
                    pb.cursor = 0;
                    pb.clamp_cursor();
                }
                self.apply_preset_browser_preview()
            }
            _ => Ok(Outcome::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{NodeBody, Project, ValuePoint, ValueUnit};
    use cadence_core::rack::{InPort, ModuleKindTag, RackPatch, RackTemplate};
    use cadence_core::runtime::AudioSnapshot;
    use cadence_core::sampler::SampleSlice;

    fn demo_app() -> App {
        App::new_in_memory(Project::demo(), PathBuf::from("pointer_test.json")).unwrap()
    }

    #[test]
    fn horizontal_and_vertical_zoom_bounds_frame_view_projection_and_reset() {
        let mut app = demo_app();

        // Arrange H & V zoom
        app.zoom_deck_horizontal(DeckKind::Arrange, 2.0);
        assert!(app.arrange_ui.zoom > 1.5);
        app.zoom_deck_vertical(DeckKind::Arrange, 10.0);
        assert!((app.arrange_ui.v_zoom - crate::state::ARRANGE_V_ZOOM_MAX).abs() < 1e-6);
        app.zoom_deck_vertical(DeckKind::Arrange, 0.01);
        assert!((app.arrange_ui.v_zoom - crate::state::ARRANGE_V_ZOOM_MIN).abs() < 1e-6);

        // Pattern H & V zoom (select a >=16-step node so horizontal zoom range is >1x)
        let long_node = app
            .project()
            .nodes
            .iter()
            .find(|n| app.node_period(n.id) >= 16)
            .expect("demo node with >= 16 steps")
            .id;
        app.apply(Action::SelectNode { node: long_node }).unwrap();
        app.zoom_deck_horizontal(DeckKind::Pattern, 2.0);
        assert!((app.view_state.pattern_zoom - 2.0).abs() < 1e-4);
        app.zoom_deck_vertical(DeckKind::Pattern, 10.0);
        assert!((app.view_state.pattern_v_zoom - crate::state::PATTERN_V_ZOOM_MAX).abs() < 1e-6);
        app.zoom_deck_vertical(DeckKind::Pattern, 0.01);
        assert!((app.view_state.pattern_v_zoom - crate::state::PATTERN_V_ZOOM_MIN).abs() < 1e-6);

        // Sample H & V zoom
        app.zoom_deck_horizontal(DeckKind::Sample, 500.0);
        assert!((app.sample_ui.zoom - crate::sample_deck::SAMPLE_ZOOM_MAX).abs() < 1e-6);
        app.zoom_deck_vertical(DeckKind::Sample, 20.0);
        assert!((app.sample_ui.v_zoom - crate::state::SAMPLE_V_ZOOM_MAX).abs() < 1e-6);
        app.zoom_deck_vertical(DeckKind::Sample, 0.01);
        assert!((app.sample_ui.v_zoom - crate::state::SAMPLE_V_ZOOM_MIN).abs() < 1e-6);

        // Graph H & V zoom
        app.zoom_deck_horizontal(DeckKind::Graph, 10.0);
        assert!((app.view_state.graph_zoom - crate::state::GRAPH_ZOOM_MAX).abs() < 1e-6);
        app.zoom_deck_horizontal(DeckKind::Graph, 0.01);
        assert!((app.view_state.graph_zoom - crate::state::GRAPH_ZOOM_MIN).abs() < 1e-6);
        app.zoom_deck_vertical(DeckKind::Graph, 10.0);
        assert!((app.view_state.graph_v_zoom - crate::state::GRAPH_V_ZOOM_MAX).abs() < 1e-6);

        // FrameView exposes DeckZoomView cleanly
        let fv = app.frame_view(&AudioSnapshot::default(), "ready");
        assert!((fv.deck_zoom.arrange_v - crate::state::ARRANGE_V_ZOOM_MIN).abs() < 1e-6);
        assert!((fv.deck_zoom.pattern_v - crate::state::PATTERN_V_ZOOM_MIN).abs() < 1e-6);
        assert!((fv.deck_zoom.sample_v - crate::state::SAMPLE_V_ZOOM_MIN).abs() < 1e-6);
        assert!((fv.deck_zoom.graph_h - crate::state::GRAPH_ZOOM_MIN).abs() < 1e-6);
        assert!((fv.deck_zoom.graph_v - crate::state::GRAPH_V_ZOOM_MAX).abs() < 1e-6);

        // Reset restores both H and V to 1.0 on every scalable deck
        for deck in [
            DeckKind::Arrange,
            DeckKind::Pattern,
            DeckKind::Sample,
            DeckKind::Graph,
        ] {
            app.apply_pointer_op(PointerOp::ResetDeckZoom { deck })
                .unwrap();
        }
        let fv_reset = app.frame_view(&AudioSnapshot::default(), "ready");
        assert!((app.arrange_ui.zoom - 1.0).abs() < 1e-6);
        assert!((app.view_state.pattern_zoom - 1.0).abs() < 1e-6);
        assert!((app.sample_ui.zoom - 1.0).abs() < 1e-6);
        assert!((fv_reset.deck_zoom.arrange_v - 1.0).abs() < 1e-6);
        assert!((fv_reset.deck_zoom.pattern_v - 1.0).abs() < 1e-6);
        assert!((fv_reset.deck_zoom.sample_v - 1.0).abs() < 1e-6);
        assert!((fv_reset.deck_zoom.graph_h - 1.0).abs() < 1e-6);
        assert!((fv_reset.deck_zoom.graph_v - 1.0).abs() < 1e-6);
    }

    #[test]
    fn coalesced_fader_and_param_pair_drags_collapse_into_single_undo_steps() {
        let mut app = demo_app();
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        let initial_gain = app.strip(ch).unwrap().gain;

        // 1. Explicit drag session: 10 fader moves -> 1 Undo
        app.begin_pointer_drag();
        for i in 1..=10 {
            let norm = (i as f32) * 0.08;
            app.apply_pointer_op(PointerOp::SetChannelFader { channel: ch, norm })
                .unwrap();
        }
        assert_eq!(app.pointer_drag_session().edits_committed, 10);
        app.end_pointer_drag();
        assert!(!app.pointer_drag_session().active);
        let after_drag1 = app.strip(ch).unwrap().gain;
        assert!((after_drag1 - initial_gain).abs() > 1e-3);

        // 2. Second independent drag session on same fader -> separate Undo step
        app.begin_pointer_drag();
        for i in 1..=5 {
            let norm = 0.2 + (i as f32) * 0.05;
            app.apply_pointer_op(PointerOp::SetChannelFader { channel: ch, norm })
                .unwrap();
        }
        app.end_pointer_drag();

        // First Undo restores end of drag #1; second Undo restores original gain.
        app.apply(Action::Undo).unwrap();
        assert!((app.strip(ch).unwrap().gain - after_drag1).abs() < 1e-5);
        app.apply(Action::Undo).unwrap();
        assert!((app.strip(ch).unwrap().gain - initial_gain).abs() < 1e-5);

        // 3. 10 sequential SetParamPairNormalized ops (2D Bode/EQ handle drag) -> 1 Undo
        app.apply(Action::AddEffect {
            channel: ch,
            kind: "eq".into(),
        })
        .unwrap();
        let eq_id = app.channel_inserts(ch).last().unwrap().id;
        let addr_freq = ParamAddress::Effect {
            device: eq_id,
            param: EffectParam::MidFreq,
        };
        let addr_gain = ParamAddress::Effect {
            device: eq_id,
            param: EffectParam::Mid,
        };
        let freq_before = app.read_param_native(addr_freq).unwrap();
        let gain_before = app.read_param_native(addr_gain).unwrap();

        for i in 1..=10 {
            let t = i as f32 / 10.0;
            app.apply_pointer_op(PointerOp::SetParamPairNormalized {
                a: (addr_freq, 0.2 + t * 0.6),
                b: (addr_gain, 0.2 + t * 0.6),
            })
            .unwrap();
        }
        assert!((app.read_param_native(addr_freq).unwrap() - freq_before).abs() > 1.0);
        assert!((app.read_param_native(addr_gain).unwrap() - gain_before).abs() > 0.5);

        app.apply(Action::Undo).unwrap();
        assert!((app.read_param_native(addr_freq).unwrap() - freq_before).abs() < 1e-4);
        assert!((app.read_param_native(addr_gain).unwrap() - gain_before).abs() < 1e-4);
    }

    #[test]
    fn chrome_focus_trail_and_arrange_pointer_ops() {
        let mut app = demo_app();

        // Play toggle, follow cycle, clear clips
        let out_play = app.apply_pointer_op(PointerOp::TogglePlay).unwrap();
        assert!(app.playing());
        assert!(out_play
            .transport
            .contains(&TransportIntent::Play { playing: true }));
        app.apply_pointer_op(PointerOp::TogglePlay).unwrap();
        assert!(!app.playing());

        let out_clear = app.apply_pointer_op(PointerOp::ClearClips).unwrap();
        assert_eq!(out_clear.clear_mixer_meters, Some(None));

        let follow_before = app.follow_mode();
        app.apply_pointer_op(PointerOp::CycleFollow).unwrap();
        assert_ne!(app.follow_mode(), follow_before);

        // OpenDeck & trail breadcrumb navigation (Arrange -> Pattern -> Mixer -> Macros)
        let first_node = app.project().nodes[0].id;
        app.apply(Action::SelectNode { node: first_node }).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
        app.apply_pointer_op(PointerOp::OpenDeck(DeckKind::Mixer))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
        app.apply_pointer_op(PointerOp::OpenDeck(DeckKind::Macros))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Macros));
        let trail = app.trail();
        assert_eq!(trail.len(), 4);
        assert_eq!(trail[0], "ARRANGE");
        app.apply_pointer_op(PointerOp::ActivateTrailCrumb(2))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Mixer));
        app.apply_pointer_op(PointerOp::ActivateTrailCrumb(0))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

        // FocusSpot switches between visible pinned decks cleanly
        app.apply_pointer_op(PointerOp::FocusSpot(Spot::Pinned(1)))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Bank));
        app.apply_pointer_op(PointerOp::FocusSpot(Spot::Pinned(0)))
            .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Arrange));

        // Arrange seek, section select, lane select, mute/solo
        let seek_out = app
            .apply_pointer_op(PointerOp::SeekArrangeStep { step: 32 })
            .unwrap();
        assert_eq!(app.arrange_ui.step, 32);
        assert!(seek_out
            .transport
            .iter()
            .any(|t| matches!(t, TransportIntent::Seek { .. })));

        if let Some((inst_id, inst_start)) = app
            .project()
            .instances
            .first()
            .map(|inst| (inst.id, inst.start_step))
        {
            app.apply_pointer_op(PointerOp::SelectArrangeSection {
                instance_id: inst_id,
            })
            .unwrap();
            assert_eq!(app.arrange_ui.step, inst_start);
        }

        let lane_id = app.project().lanes[0].id;
        app.apply_pointer_op(PointerOp::SelectArrangeLane { lane_id })
            .unwrap();
        assert_eq!(app.selected_lane, Some(lane_id));
        app.apply_pointer_op(PointerOp::ToggleLaneMute { lane_id })
            .unwrap();
        assert!(app.flags().lane_muted(lane_id));
        app.apply_pointer_op(PointerOp::ToggleLaneSolo { lane_id })
            .unwrap();
        assert!(app.flags().lane_solo(lane_id));

        // Placement select, move (coalesced), resize (coalesced), and double-click open
        let (pl_lane, pl_id, pl_start, pl_len) = app
            .project()
            .lanes
            .iter()
            .find_map(|l| {
                l.placements
                    .iter()
                    .max_by_key(|p| p.start_step + p.length_steps as i32)
                    .map(|p| (l.id, p.id, p.start_step as u32, p.length_steps))
            })
            .expect("demo song placement");
        app.apply_pointer_op(PointerOp::SelectArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            start_step: pl_start,
        })
        .unwrap();
        assert_eq!(app.selected_placement, Some(pl_id));

        app.begin_pointer_drag();
        for delta in [4u32, 8, 12, 16] {
            app.apply_pointer_op(PointerOp::MoveArrangePlacement {
                lane_id: pl_lane,
                placement_id: pl_id,
                new_start_step: pl_start + delta,
            })
            .unwrap();
        }
        app.end_pointer_drag();
        assert_eq!(
            app.block(pl_id).unwrap().start_step(),
            (pl_start + 16) as i32
        );
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.block(pl_id).unwrap().start_step(), pl_start as i32);

        app.begin_pointer_drag();
        for extra in [4u32, 8, 12] {
            app.apply_pointer_op(PointerOp::ResizeArrangePlacement {
                lane_id: pl_lane,
                placement_id: pl_id,
                new_length_steps: pl_len + extra,
            })
            .unwrap();
        }
        app.end_pointer_drag();
        assert_eq!(app.block(pl_id).unwrap().length_steps(), pl_len + 12);
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.block(pl_id).unwrap().length_steps(), pl_len);

        app.apply_pointer_op(PointerOp::OpenArrangePlacement {
            lane_id: pl_lane,
            placement_id: pl_id,
            start_step: pl_start,
        })
        .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
    }

    #[test]
    fn pattern_notes_rhythm_values_and_source_pointer_ops() {
        let mut app = demo_app();

        // Create a literal Notes node and open it
        app.apply(Action::CreateNode {
            name: Some("PointerNotes".into()),
            body: NodeBody::Notes {
                length_steps: 16,
                events: Vec::new(),
            },
        })
        .unwrap();
        let notes_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("PointerNotes"))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: notes_id }).unwrap();

        // Select step, add two chord voices, focus existing voice without removing it
        app.apply_pointer_op(PointerOp::SelectPatternStep { step: 2 })
            .unwrap();
        assert_eq!(app.cursor, 2);
        app.apply_pointer_op(PointerOp::TogglePatternNote { step: 2, midi: 60 })
            .unwrap();
        app.apply_pointer_op(PointerOp::TogglePatternNote { step: 2, midi: 67 })
            .unwrap();
        assert_eq!(app.current_step_voices().len(), 2);
        app.apply_pointer_op(PointerOp::TogglePatternNote { step: 2, midi: 60 })
            .unwrap();
        assert_eq!(app.note_voice, 0);
        assert_eq!(app.current_step_voices().len(), 2);

        // Coalesced gate & velocity drags
        app.begin_pointer_drag();
        for g in [1.0f32, 1.5, 2.0, 2.5] {
            app.apply_pointer_op(PointerOp::SetPatternNoteGate {
                step: 2,
                voice: 0,
                gate: g,
            })
            .unwrap();
        }
        app.end_pointer_drag();
        assert!((app.current_step_voices()[0].gate - 2.5).abs() < 1e-4);
        app.apply(Action::Undo).unwrap();
        assert!((app.current_step_voices()[0].gate - DEFAULT_GATE).abs() < 1e-4);

        app.begin_pointer_drag();
        for v in [0.4f32, 0.6, 0.95] {
            app.apply_pointer_op(PointerOp::SetPatternNoteVelocity {
                step: 2,
                voice: 1,
                velocity: v,
            })
            .unwrap();
        }
        app.end_pointer_drag();
        assert!((app.current_step_voices()[1].velocity - 0.95).abs() < 1e-4);
        app.apply(Action::Undo).unwrap();
        assert!((app.current_step_voices()[1].velocity - DEFAULT_VELOCITY).abs() < 1e-4);

        // Rhythm toggle
        app.apply(Action::CreateNode {
            name: Some("PointerRhythm".into()),
            body: NodeBody::Rhythm {
                steps: vec![false; 8],
            },
        })
        .unwrap();
        let rhythm_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("PointerRhythm"))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: rhythm_id }).unwrap();
        app.apply_pointer_op(PointerOp::ToggleRhythmStep { step: 3 })
            .unwrap();
        let NodeBody::Rhythm { steps } = &app.node(rhythm_id).unwrap().body else {
            panic!("expected rhythm");
        };
        assert!(steps[3]);

        // Values point drag (coalesced) + Degrees rounding validation
        app.apply(Action::CreateNode {
            name: Some("PointerCurve".into()),
            body: NodeBody::Values {
                period: 16,
                unit: ValueUnit::Normalized,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.25,
                }],
            },
        })
        .unwrap();
        let curve_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("PointerCurve"))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: curve_id }).unwrap();
        app.begin_pointer_drag();
        for v in [0.4f32, 0.6, 0.85] {
            app.apply_pointer_op(PointerOp::SetValuePoint { index: 4, value: v })
                .unwrap();
        }
        app.end_pointer_drag();
        assert!((app.project().value_at(curve_id, 4.0).unwrap() - 0.85).abs() < 1e-4);
        app.apply(Action::Undo).unwrap();
        assert!((app.project().value_at(curve_id, 4.0).unwrap() - 0.25).abs() < 1e-4);

        // Degrees value curve rounds fractional pointer coordinates to valid integral degrees
        app.apply(Action::CreateNode {
            name: Some("PointerDegrees".into()),
            body: NodeBody::Values {
                period: 8,
                unit: ValueUnit::Degrees,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        })
        .unwrap();
        let deg_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("PointerDegrees"))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: deg_id }).unwrap();
        app.apply_pointer_op(PointerOp::SetValuePoint {
            index: 2,
            value: 3.7,
        })
        .unwrap();
        assert!((app.project().value_at(deg_id, 2.0).unwrap() - 4.0).abs() < 1e-4);

        // OpenSourceNode switches Pattern target cleanly
        app.apply_pointer_op(PointerOp::OpenSourceNode { node_id: notes_id })
            .unwrap();
        assert_eq!(app.selected_node, Some(notes_id));
    }

    #[test]
    fn rack_patchbay_cable_connect_disconnect_mixer_and_effect_ops() {
        let mut app = demo_app();
        let inst_id = app.project().instruments[0].id;
        app.open_instrument(inst_id).unwrap();

        // Tabs, modules, zones, control rows
        app.apply_pointer_op(PointerOp::SelectRackTab(RackTab::Patchbay))
            .unwrap();
        assert_eq!(app.rack_ui.tab, RackTab::Patchbay);
        app.apply_pointer_op(PointerOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: false,
        })
        .unwrap();
        assert_eq!(app.rack_ui.patchbay_col, 0);
        app.apply_pointer_op(PointerOp::SelectPatchbayNode {
            col: 0,
            row: 0,
            open: true,
        })
        .unwrap();
        assert_eq!(app.rack_ui.tab, RackTab::Panel);
        app.apply_pointer_op(PointerOp::SelectRackTab(RackTab::Patchbay))
            .unwrap();

        // Ensure an LFO and Filter exist in active zone to test intelligent InPort selection
        let zone_id = app.active_rack_zone(inst_id).unwrap().id;
        app.apply(Action::RackAddModule {
            instrument: inst_id,
            zone: zone_id,
            kind: ModuleKindTag::Lfo,
            name: Some("TestLfo".into()),
        })
        .unwrap();
        let lfo_id = app
            .active_rack_zone(inst_id)
            .unwrap()
            .modules
            .iter()
            .find(|m| m.name == "TestLfo")
            .unwrap()
            .id;
        let filter_id = app
            .active_rack_zone(inst_id)
            .unwrap()
            .modules
            .iter()
            .find(|m| m.kind.tag() == ModuleKindTag::Filter)
            .unwrap()
            .id;

        let cables_before = app.active_rack_zone(inst_id).unwrap().cables.len();
        app.apply_pointer_op(PointerOp::ConnectRackCable {
            from_module: lfo_id,
            to_module: filter_id,
        })
        .unwrap();
        let new_cable = app
            .active_rack_zone(inst_id)
            .unwrap()
            .cables
            .last()
            .copied()
            .unwrap();
        assert_eq!(new_cable.from_module, lfo_id);
        assert_eq!(new_cable.to_module, filter_id);
        assert_eq!(
            new_cable.to_port,
            InPort::Cv,
            "LFO -> Filter must choose CV port automatically"
        );

        app.apply_pointer_op(PointerOp::SelectRackCable(new_cable.id))
            .unwrap();
        assert_eq!(app.rack_ui.patchbay_cable_id, Some(new_cable.id));
        app.apply_pointer_op(PointerOp::DisconnectRackCable {
            cable_id: new_cable.id,
        })
        .unwrap();
        assert_eq!(
            app.active_rack_zone(inst_id).unwrap().cables.len(),
            cables_before
        );

        app.apply_pointer_op(PointerOp::SelectRackTab(RackTab::Panel))
            .unwrap();
        app.apply_pointer_op(PointerOp::SelectRackModule(1))
            .unwrap();
        assert_eq!(app.rack_ui.panel_slot, 1);
        app.apply_pointer_op(PointerOp::SelectControlRow(2))
            .unwrap();
        app.apply_pointer_op(PointerOp::SelectRackZone(0)).unwrap();

        // Mixer channel select, pan, mute, solo, insert open, and effect bypass
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        app.apply_pointer_op(PointerOp::SelectMixerChannel(ch))
            .unwrap();
        assert_eq!(app.selected_channel, ch);
        app.apply_pointer_op(PointerOp::SelectMixerSlot(MixerSlot::Pan))
            .unwrap();
        assert_eq!(app.view_state.mixer_slot, MixerSlot::Pan);
        app.apply_pointer_op(PointerOp::SetChannelPan {
            channel: ch,
            norm: 0.75,
        })
        .unwrap();
        assert!((app.strip(ch).unwrap().pan - 0.5).abs() < 1e-4);

        app.apply_pointer_op(PointerOp::ToggleChannelMute(ch))
            .unwrap();
        assert!(app.flags().channel_muted(ch));
        app.apply_pointer_op(PointerOp::ToggleChannelSolo(ch))
            .unwrap();
        assert!(app.flags().channel_solo(ch));

        app.apply(Action::AddEffect {
            channel: ch,
            kind: "filter".into(),
        })
        .unwrap();
        let slot_idx = app.channel_inserts(ch).len() - 1;
        let dev_id = app.channel_inserts(ch)[slot_idx].id;
        app.apply_pointer_op(PointerOp::OpenChannelInsert {
            channel: ch,
            slot: slot_idx,
        })
        .unwrap();
        assert_eq!(app.detail, Detail::Effect(dev_id));
        app.apply_pointer_op(PointerOp::ToggleFocusedEffectBypass)
            .unwrap();
        assert!(app.effect(dev_id).unwrap().1.bypassed);
    }

    #[test]
    fn sample_deck_pointer_ops_and_coalesced_region_slice_drags() {
        let mut app = demo_app();
        // Put a sampler template onto the first instrument and bind synthetic slices/crop
        let inst_id = app.project().instruments[0].id;
        app.apply(Action::SetRack {
            instrument: inst_id,
            rack: RackPatch::from_template(RackTemplate::Sampler),
        })
        .unwrap();
        app.selected_instrument = Some(inst_id);
        app.open_deck(DeckKind::Sample).unwrap();
        let (inst, zone, module) = app.focused_sample_target().expect("sample target");

        app.apply_pointer_op(PointerOp::SetSampleCursor { frame: 512 })
            .unwrap();
        assert_eq!(app.sample_ui.cursor_frame, 512);

        app.apply_pointer_op(PointerOp::SelectSampleToolbar(2))
            .unwrap();
        assert_eq!(app.sample_ui.toolbar_field, SampleToolbarField::MinGap);

        // Coalesced crop & loop drags collapse cleanly
        app.begin_pointer_drag();
        for start in [100usize, 200, 300] {
            app.apply_pointer_op(PointerOp::SetSampleCrop {
                start: Some(start),
                end: Some(2000),
            })
            .unwrap();
        }
        app.end_pointer_drag();
        let smp = app.sampler_module_at(inst, zone, module).unwrap();
        assert_eq!(smp.sample_start, 300);
        assert_eq!(smp.sample_end, 2000);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.sampler_module_at(inst, zone, module)
                .unwrap()
                .sample_start,
            0
        );

        app.begin_pointer_drag();
        for ls in [120usize, 240, 360] {
            app.apply_pointer_op(PointerOp::SetSampleLoop {
                start: Some(ls),
                end: Some(1500),
            })
            .unwrap();
        }
        app.end_pointer_drag();
        let smp_loop = app.sampler_module_at(inst, zone, module).unwrap();
        assert_eq!(smp_loop.loop_mode, SampleLoopMode::Forward);
        assert_eq!(smp_loop.loop_start, 360);
        assert_eq!(smp_loop.loop_end, 1500);
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.sampler_module_at(inst, zone, module).unwrap().loop_mode,
            SampleLoopMode::Off
        );

        // Slice select & coalesced move
        app.apply(Action::SetSamplerSlices {
            instrument: inst,
            zone,
            module,
            slices: vec![SampleSlice::new(0, None), SampleSlice::new(400, None)],
        })
        .unwrap();
        app.apply_pointer_op(PointerOp::SelectSampleSlice { index: 1 })
            .unwrap();
        assert_eq!(app.sample_ui.cursor_frame, 400);

        app.begin_pointer_drag();
        for f in [450usize, 520, 600] {
            app.apply_pointer_op(PointerOp::MoveSampleSlice { index: 1, frame: f })
                .unwrap();
        }
        app.end_pointer_drag();
        assert_eq!(
            app.sampler_module_at(inst, zone, module).unwrap().slices[1].frame,
            600
        );
        app.apply(Action::Undo).unwrap();
        assert_eq!(
            app.sampler_module_at(inst, zone, module).unwrap().slices[1].frame,
            400
        );
    }

    #[test]
    fn bank_macros_graphs_devices_overlays_and_scroll_deck() {
        let mut app = demo_app();

        // Bank section launch, slot launch, material select & open
        app.apply_pointer_op(PointerOp::LaunchBankSection { index: 0 })
            .unwrap();
        app.apply_pointer_op(PointerOp::LaunchBankSlot {
            lane_idx: 0,
            slot_idx: 0,
        })
        .unwrap();
        assert_eq!(app.view_state.bank_lane_idx, 0);
        app.apply_pointer_op(PointerOp::SelectBankMaterial {
            index: 0,
            open: true,
        })
        .unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));

        // Macros select, coalesced dial drag, binding select
        let ch_gain = ParamAddress::Channel {
            channel: ChannelRef::Master,
            param: ChannelParam::Gain,
        };
        app.apply(Action::BindMacro {
            index: 1,
            target: ch_gain,
            min: 0.2,
            max: 0.8,
        })
        .unwrap();
        app.apply_pointer_op(PointerOp::SelectMacro { index: 1 })
            .unwrap();
        assert_eq!(app.view_state.macro_cursor, 1);
        app.begin_pointer_drag();
        for v in [0.2f32, 0.5, 0.9] {
            app.apply_pointer_op(PointerOp::SetMacroValue { index: 1, value: v })
                .unwrap();
        }
        app.end_pointer_drag();
        assert!((app.project().macro_control(1).unwrap().value - 0.9).abs() < 1e-4);
        app.apply(Action::Undo).unwrap();
        assert!(app.project().macro_control(1).unwrap().value < 0.01);
        app.apply_pointer_op(PointerOp::SelectMacroBinding {
            index: 1,
            binding: 0,
        })
        .unwrap();
        assert_eq!(app.view_state.macro_binding_cursor, Some(0));

        // Signal & Composition Graphs select, cable select, & open
        app.apply_pointer_op(PointerOp::SelectGraphNode {
            col: 2,
            row: 0,
            open: false,
        })
        .unwrap();
        assert_eq!(app.view_state.graph_mode, GraphMode::Signal);
        assert_eq!(app.view_state.graph_col, 2);
        app.apply_pointer_op(PointerOp::SelectSignalCable { index: 0 })
            .unwrap();
        assert!(app.status.contains("cable"));
        app.apply_pointer_op(PointerOp::SelectCompositionNode {
            col: 0,
            row: 0,
            open: true,
        })
        .unwrap();
        assert_eq!(app.view_state.graph_mode, GraphMode::Composition);

        // Devices tabs & rows
        app.open_deck(DeckKind::Midi).unwrap();
        app.apply_pointer_op(PointerOp::SelectDevicesTab(DevicesTab::Audio))
            .unwrap();
        assert_eq!(app.devices.tab, DevicesTab::Audio);
        app.apply_pointer_op(PointerOp::SelectDevicesRow {
            row: 3,
            activate: false,
        })
        .unwrap();
        assert_eq!(app.devices.cursor, 3);
        app.apply_pointer_op(PointerOp::SelectDevicesTab(DevicesTab::Midi))
            .unwrap();
        app.apply_pointer_op(PointerOp::SelectDevicesRow {
            row: 4,
            activate: true,
        })
        .unwrap();
        assert_eq!(app.midi.cursor, 4);

        // Overlays: Help tabs + scroll + dismiss, Settings row select + dismiss
        app.open_help_view(None, 0);
        app.apply_pointer_op(PointerOp::SelectOverlayTab(2))
            .unwrap();
        assert_eq!(app.help_ui.tab, 2);
        app.apply_pointer_op(PointerOp::ScrollDeck {
            deck: DeckKind::Arrange,
            delta_x: 0.0,
            delta_y: 3.0,
        })
        .unwrap();
        assert!(app.help_ui.overlay_scroll > 0);
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(!app.show_help());

        app.open_settings_view();
        app.apply_pointer_op(PointerOp::SelectOverlayRow {
            row: 4,
            activate: false,
        })
        .unwrap();
        assert_eq!(app.settings_ui.cursor, 4);
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(!app.show_settings());

        // FileHub tabs, Native Finder ActionButton(0), & dismiss
        app.open_file_hub(FileHubTab::Quick);
        let dlg_out = app
            .apply_pointer_op(PointerOp::ActivateOverlayButton { index: 0 })
            .unwrap();
        assert_eq!(dlg_out.file_dialog, Some(FileDialogRequest::OpenProject));
        app.apply_pointer_op(PointerOp::SelectOverlayTab(2))
            .unwrap();
        assert_eq!(
            app.overlays.file_hub().map(|h| h.tab),
            Some(FileHubTab::Save)
        );
        app.apply_pointer_op(PointerOp::SelectOverlayRow {
            row: 1,
            activate: false,
        })
        .unwrap();
        assert_eq!(app.overlays.file_hub().map(|h| h.cursor), Some(1));
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(app.overlays.file_hub().is_none());

        // PresetBrowser category tabs & dismiss
        let inst0 = app.project().instruments[0].id;
        app.open_instrument(inst0).unwrap();
        app.open_preset_browser_view().unwrap();
        app.apply_pointer_op(PointerOp::SelectOverlayTab(1))
            .unwrap();
        assert_eq!(
            app.preset_browser_view().map(|v| v.active_category),
            Some("Synth")
        );
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(app.preset_browser_view().is_none());

        // Confirm dialog ActionButton(1) cancels and ActionButton(0) confirms
        app.overlays.open_confirm(ConfirmAction::Quit);
        let cancel_out = app
            .apply_pointer_op(PointerOp::ActivateOverlayButton { index: 1 })
            .unwrap();
        assert!(!cancel_out.quit);
        assert!(!app.in_confirm_mode());
        app.overlays.open_confirm(ConfirmAction::Quit);
        let confirm_out = app
            .apply_pointer_op(PointerOp::ActivateOverlayButton { index: 0 })
            .unwrap();
        assert!(confirm_out.quit);
        assert!(!app.in_confirm_mode());

        // Palette row selection + dismiss
        app.open_palette_view("mix");
        app.apply_pointer_op(PointerOp::SelectOverlayRow {
            row: 0,
            activate: false,
        })
        .unwrap();
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert!(app.command_line().is_none());

        // ScrollDeck on Arrange, Mixer, Graph
        app.apply_pointer_op(PointerOp::ScrollDeck {
            deck: DeckKind::Arrange,
            delta_x: 2.0,
            delta_y: 1.0,
        })
        .unwrap();
        assert!(app.arrange_ui.step > 0);
        app.apply_pointer_op(PointerOp::ScrollDeck {
            deck: DeckKind::Mixer,
            delta_x: 1.0,
            delta_y: 1.0,
        })
        .unwrap();
        assert_eq!(app.view_state.mixer_slot, MixerSlot::Pan);
        app.apply_pointer_op(PointerOp::ScrollDeck {
            deck: DeckKind::Graph,
            delta_x: 1.0,
            delta_y: 0.0,
        })
        .unwrap();
    }

    #[test]
    fn sample_end_clamping_bank_two_lanes_modal_barriers_coalescing_and_zoom_reset() {
        let mut app = demo_app();

        // 1. Sample CropEnd / LoopEnd `end: Some(0)` clamps to `start + min_span` instead of teleporting to end.
        let inst_id = app.project().instruments[0].id;
        let zone_id = app.project().instruments[0].rack.zones[0].id;
        app.apply(Action::RackAddModule {
            instrument: inst_id,
            zone: zone_id,
            kind: cadence_core::rack::ModuleKindTag::Sampler,
            name: Some("TestSmp".into()),
        })
        .unwrap();
        let mod_id = app
            .instrument(inst_id)
            .unwrap()
            .rack
            .zone(zone_id)
            .unwrap()
            .modules
            .iter()
            .find(|m| matches!(m.kind, cadence_core::rack::ModuleKind::Sampler(_)))
            .unwrap()
            .id;
        app.assets.samples.insert(
            cadence_core::rack::module_sample_key(inst_id, zone_id, mod_id),
            std::sync::Arc::new(cadence_core::sampler::SampleData {
                name: "test.wav".into(),
                path_label: "test.wav".into(),
                resolved_path: std::path::PathBuf::from("/virtual/test.wav"),
                sample_rate: 48_000,
                channels: 1,
                frames: 1_000,
                left: vec![0.1_f32; 1_000].into_boxed_slice(),
                right: None,
                peaks: vec![(0.1_f32, -0.1_f32); 16].into_boxed_slice(),
                meta: cadence_core::sampler::SampleMetadata::default(),
            }),
        );
        app.open_sample_deck_for(inst_id, zone_id, mod_id).unwrap();
        app.apply_pointer_op(PointerOp::SetSampleCrop {
            start: Some(100),
            end: Some(800),
        })
        .unwrap();
        app.begin_pointer_drag();
        app.apply_pointer_op(PointerOp::SetSampleCrop {
            start: None,
            end: Some(0),
        })
        .unwrap();
        app.end_pointer_drag();
        let smp = app.sampler_module_at(inst_id, zone_id, mod_id).unwrap();
        assert_eq!(smp.sample_end, 116);
        app.begin_pointer_drag();
        app.apply_pointer_op(PointerOp::SetSampleLoop {
            start: Some(100),
            end: Some(0),
        })
        .unwrap();
        app.end_pointer_drag();
        let smp = app.sampler_module_at(inst_id, zone_id, mod_id).unwrap();
        assert_eq!(smp.loop_end, 116);

        // 2. Bank 2 (lane index >= 10) menu & actions target project.lanes[lane_idx] directly.
        while app.project().lanes.len() < 12 {
            let idx = app.project().lanes.len() + 1;
            app.apply(Action::CreateLane {
                name: format!("ExtraLane{idx}"),
                instrument: inst_id,
            })
            .unwrap();
        }
        let lane_10_id = app.project().lanes[10].id;
        let lane_10_name = app.project().lanes[10].name.clone();
        app.apply_pointer_op(PointerOp::OpenRadial {
            target: RadialTarget::Bank {
                lane_idx: 10,
                slot_idx: None,
            },
            anchor_x: 100.0,
            anchor_y: 100.0,
        })
        .unwrap();
        let ring_title = app
            .radial()
            .and_then(|r| r.active_ring())
            .unwrap()
            .title
            .clone();
        assert!(
            ring_title.contains(&lane_10_name),
            "Bank radial for lane_idx=10 must show {lane_10_name}, got {ring_title}"
        );
        app.press_keys(["m"]).unwrap();
        assert!(app.effective_lane_muted(lane_10_id));

        // 3. Per-`(gesture_id, ParamAddress)` coalescing & ValueInput return_mode preservation.
        let ch = app.selected_channel;
        app.apply_pointer_op(PointerOp::OpenRadial {
            target: RadialTarget::MixerChannel { channel: ch },
            anchor_x: 120.0,
            anchor_y: 120.0,
        })
        .unwrap();
        let rev_before = app.doc.revision();
        app.apply_pointer_op(PointerOp::ScrubRadialPetal {
            index: 0,
            norm: 0.40,
        })
        .unwrap();
        app.apply_pointer_op(PointerOp::ScrubRadialPetal {
            index: 1,
            norm: 0.75,
        })
        .unwrap();
        assert!(app.doc.revision() >= rev_before + 2);
        // Undo once must revert ONLY Pan (index 1), preserving Fader (index 0).
        app.press_keys(["Esc", "u"]).unwrap();
        let fader_norm = app
            .read_param_normalized(ParamAddress::Channel {
                channel: ch,
                param: ChannelParam::Gain,
            })
            .unwrap();
        assert!((fader_norm - 0.40).abs() < 0.02);

        // `=` on Sculpt petal opens ValueInput stacked over Radial and returns to Radial on backdrop dismiss.
        app.apply_pointer_op(PointerOp::OpenRadial {
            target: RadialTarget::MixerChannel { channel: ch },
            anchor_x: 120.0,
            anchor_y: 120.0,
        })
        .unwrap();
        app.press_keys(["="]).unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.apply_pointer_op(PointerOp::DismissOverlay).unwrap();
        assert_eq!(app.mode_name(), "RADIAL");

        // 4. Hard modal barrier blocks background ZoomDeck* & ScrollDeck while an overlay is open.
        app.arrange_ui.zoom = 1.0;
        let step_before = app.arrange_ui.step;
        app.apply_pointer_op(PointerOp::ZoomDeckHorizontal {
            deck: DeckKind::Arrange,
            factor: 1.5,
        })
        .unwrap();
        app.apply_pointer_op(PointerOp::ScrollDeck {
            deck: DeckKind::Arrange,
            delta_x: 3.0,
            delta_y: 0.0,
        })
        .unwrap();
        assert!((app.arrange_ui.zoom - 1.0).abs() < 1e-6);
        assert_eq!(app.arrange_ui.step, step_before);
        app.apply_pointer_op(PointerOp::CloseRadial).unwrap();

        // 5. Non-finite zoom sanitation & full zoom reset across New document boundary.
        app.arrange_ui.v_zoom = f32::NAN;
        app.view_state.pattern_v_zoom = f32::INFINITY;
        app.view_state.pattern_pitch_scroll = 5;
        app.rack_ui.patchbay_zoom = 1.6;
        let fv = app.frame_view(&AudioSnapshot::default(), "ok");
        assert!(fv.deck_zoom.arrange_v.is_finite());
        assert!(fv.deck_zoom.pattern_v.is_finite());
        app.apply(Action::New { title: None }).unwrap();
        assert!((app.arrange_ui.zoom - 1.0).abs() < 1e-6);
        assert!((app.arrange_ui.v_zoom - 1.0).abs() < 1e-6);
        assert!((app.view_state.pattern_zoom - 1.0).abs() < 1e-6);
        assert!((app.view_state.pattern_v_zoom - 1.0).abs() < 1e-6);
        assert_eq!(app.view_state.pattern_pitch_scroll, 0);
        assert!((app.rack_ui.patchbay_zoom - 1.0).abs() < 1e-6);
    }
}
