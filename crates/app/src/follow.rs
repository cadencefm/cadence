//! Session viewport following never changes the musical editing coordinates.
use super::{App, EditScope, KeyEvent, Workspace};
use cadence_core::follow::{arrange_page, FollowMode, FollowPage, PageOrigin};
use cadence_core::material::{Edit, Id, Project, MAX_BARS};
use cadence_core::playback::{LiveProjection, PlaybackClock, PlaybackRequest, PlaybackScope};

impl App {
    pub fn follow_mode(&self) -> FollowMode {
        self.follow.mode()
    }

    pub fn live_projection(&self, observed_step: u64) -> LiveProjection<'_> {
        LiveProjection {
            transport_step: observed_step,
            segment: Some(self.live.timeline().segment_at(observed_step)),
            active: self.live.active(),
            audition: self.live.audition,
        }
    }

    fn playback_clock(&self, observed_step: u64) -> PlaybackClock {
        if let Some(aud) = self.live.audition.filter(|a| a.solo) {
            return PlaybackClock::Audition {
                node: aud.node,
                step: observed_step.saturating_sub(aud.anchor) as f64,
                length: aud.length,
            };
        }
        match self.song_position_opt(observed_step) {
            Some(song_step) => PlaybackClock::Song {
                step: song_step as f64,
            },
            None => PlaybackClock::PastEnd,
        }
    }

    /// The frontend supplies the engine's observed clock, including while paused.
    pub fn playback_request(&self, observed_step: u64) -> Option<PlaybackRequest> {
        self.playback_request_of(self.selected_node, self.scope, observed_step)
    }

    /// Where playback is in one Pattern deck's node and scope.
    pub fn playback_request_of(
        &self,
        node: Option<Id>,
        scope: EditScope,
        observed_step: u64,
    ) -> Option<PlaybackRequest> {
        Some(PlaybackRequest {
            node: node?,
            scope: match scope {
                EditScope::Definition => PlaybackScope::Definition,
                EditScope::Placement(id) => PlaybackScope::Placement(id),
            },
            preferred_placement: self.selected_placement,
            clock: self.playback_clock(observed_step),
        })
    }

    pub fn pattern_view_page(&self, observed_step: u64) -> Option<FollowPage> {
        self.pattern_page_of(self.selected_node, self.scope, self.cursor, observed_step)
    }

    /// The page one Pattern deck shows, following playback when it may.
    pub fn pattern_page_of(
        &self,
        node: Option<Id>,
        scope: EditScope,
        cursor: usize,
        observed_step: u64,
    ) -> Option<FollowPage> {
        let length = self.length_of(node, scope).max(1);
        let page_steps = self.pattern_visible_steps(length);
        if !self.follow.active()
            && !self.view_state.pattern_follow_cursor
            && node == self.selected_node
            && scope == self.scope
        {
            let max_start = length.saturating_sub(page_steps);
            let start = self.view_state.pattern_step_scroll.min(max_start);
            return Some(FollowPage {
                start,
                count: page_steps.min(length.saturating_sub(start)).max(1),
                anchor: None,
                origin: PageOrigin::Editing,
            });
        }
        self.follow
            .pattern_page_live_sized(
                self.doc.project(),
                self.doc.flags(),
                self.live_projection(observed_step),
                self.playback_request_of(node, scope, observed_step)?,
                cursor,
                page_steps,
            )
            .ok()
    }

    pub fn arrange_view_page(&self, observed_step: u64, visible_bars: usize) -> FollowPage {
        let prev = self.arrange_ui.viewport_start_step;
        let project = self.doc.project();
        let bar_map = project.bar_map();
        if !self.follow.active() && !self.arrange_ui.viewport_follow_cursor {
            let song_bars = project.bars.max(1);
            let vis_bars = visible_bars.clamp(1, MAX_BARS).min(song_bars);
            let song_steps = project.arrangement_steps().max(1);
            if self.arrange_ui.view == crate::ArrangeView::Placements {
                let start_bar = bar_map
                    .bar_at_step(prev as u64)
                    .bar
                    .min(song_bars.saturating_sub(vis_bars));
                let start_step = bar_map.bar_start(start_bar) as usize;
                let end_bar = (start_bar + vis_bars).min(song_bars);
                let end_step = if end_bar >= song_bars {
                    song_steps
                } else {
                    bar_map.bar_start(end_bar) as usize
                };
                return FollowPage {
                    start: start_step.min(song_steps.saturating_sub(1)),
                    count: end_step.saturating_sub(start_step).max(1),
                    anchor: None,
                    origin: PageOrigin::Editing,
                };
            }
            let default_spb = project.time_signature.steps_per_bar().max(1);
            let approx_count = (vis_bars * default_spb).min(song_steps).max(1);
            let max_start = song_steps.saturating_sub(approx_count);
            let start = prev.min(max_start);
            return FollowPage {
                start,
                count: approx_count,
                anchor: None,
                origin: PageOrigin::Editing,
            };
        }
        arrange_page(
            self.follow.mode(),
            self.playback_clock(observed_step),
            self.arrange_ui.step as usize,
            Some(prev),
            visible_bars.clamp(1, MAX_BARS),
            project.bars,
            &bar_map,
        )
        .expect("validated project and observed integer transport")
    }

    /// Commit the Arrange horizontal scrolloff anchor from current cursor/follow state (`&mut self`).
    pub(crate) fn sync_arrange_viewport(&mut self) {
        let visible_bars = self.arrange_visible_bars();
        let page = self.arrange_view_page(self.transport.step, visible_bars);
        self.arrange_ui.viewport_start_step = page.start;
    }

    pub(super) fn describe_follow(&mut self) {
        self.status = match self.follow.mode() {
            FollowMode::Off => "Follow off · viewport uses editing position",
            FollowMode::Active => "Follow on · viewport tracks playhead · T Pie toggles",
            FollowMode::Suspended => "Follow suspended at playhead · T Pie resumes",
        }
        .into();
    }

    /// Seed the target deck's editing cursor from the current playhead position
    /// before suspending Follow via manual scroll/pan/navigation, so the viewport hands off
    /// seamlessly at the playhead instead of snapping back to an old parked cursor.
    pub(crate) fn seed_cursor_from_playhead_for_deck(&mut self, deck: crate::layout::DeckKind) {
        if !self.follow.active() || self.is_jam() {
            return;
        }
        match deck {
            crate::layout::DeckKind::Arrange => {
                if let PlaybackClock::Song { step } = self.playback_clock(self.transport.step) {
                    let horizon = self.doc.project().arrangement_steps().max(1);
                    let heard = step.rem_euclid(horizon as f64).floor() as u32;
                    let snapped = if self.arrange_ui.view == crate::ArrangeView::Placements {
                        self.doc.project().bar_map().snap_bar_down(u64::from(heard)) as u32
                    } else {
                        heard
                    };
                    self.arrange_ui.step = snapped.min(horizon.saturating_sub(1) as u32);
                    self.select_at_cursor();
                }
            }
            crate::layout::DeckKind::Pattern => {
                if let Some(step) = self
                    .pattern_view_page(self.transport.step)
                    .and_then(|page| page.anchor)
                {
                    let max_step = self.current_length().saturating_sub(1);
                    self.cursor = step.min(max_step);
                }
            }
            _ => {}
        }
    }

    pub(super) fn seed_cursor_from_playhead(&mut self) {
        let deck = match self.focused_canvas() {
            Some(Workspace::Arrange) => Some(crate::layout::DeckKind::Arrange),
            Some(Workspace::Pattern) => Some(crate::layout::DeckKind::Pattern),
            Some(Workspace::Mixer) | None => None,
        };
        if let Some(d) = deck {
            self.seed_cursor_from_playhead_for_deck(d);
        }
    }

    /// Editing and moving suspend Follow, except in Jam: there the keyboard is
    /// an instrument, so the view keeps following the performance, even through
    /// a typed Action.
    pub(super) fn suspend_follow(&mut self) {
        if self.follow.active() && !self.is_jam() {
            self.follow.suspend();
            self.describe_follow();
        }
    }

    pub(super) fn suspend_follow_for_key(&mut self, key: KeyEvent) {
        let Some(ws) = self.focused_canvas() else {
            return;
        };
        let Some(intent) = self.resolve_workspace_intent(key) else {
            return;
        };
        match intent.follow_effect(ws, self.evaluated_arrange_canvas(), self.value_canvas()) {
            crate::commands::FollowEffect::Keep => {}
            crate::commands::FollowEffect::Suspend => self.suspend_follow(),
            crate::commands::FollowEffect::SeedAndSuspend => {
                self.seed_cursor_from_playhead();
                self.suspend_follow();
            }
        }
    }

    pub(crate) fn capture_cursor_follow_snapshot(&self) -> CursorFollowSnapshot {
        CursorFollowSnapshot {
            arrange_step: self.arrange_ui.step,
            selected_lane: self.selected_lane,
            selected_placement: self.selected_placement,
            selected_node: self.selected_node,
            pattern_cursor: self.cursor,
            sample_cursor_frame: self.sample_ui.cursor_frame,
            selected_channel: self.selected_channel,
            mixer_slot: self.view_state.mixer_slot,
            bank_launch_idx: self.view_state.bank_launch_idx,
            graph_col: self.view_state.graph_col,
            graph_row: self.view_state.graph_row,
            comp_col: self.view_state.composition_col,
            comp_row: self.view_state.composition_row,
            patchbay_col: self.rack_ui.patchbay_col,
            patchbay_row: self.rack_ui.patchbay_row,
            panel_slot: self.rack_ui.panel_slot,
            macro_cursor: self.view_state.macro_cursor,
            macro_binding: self.view_state.macro_binding_cursor,
            take_bar: self.takes.cursor_bar,
            audio_cursor: self.devices.cursor,
            midi_cursor: self.midi.cursor,
        }
    }

    /// Re-engage cursor-following strictly for any deck whose explicit cursor/selection moved
    /// via a keyboard or pointer-click command (leaving wheel-panned decks stationary).
    pub(crate) fn sync_follow_after_cursor_change(&mut self, before: &CursorFollowSnapshot) {
        if self.arrange_ui.step != before.arrange_step
            || self.selected_placement != before.selected_placement
        {
            self.arrange_ui.viewport_follow_cursor = true;
        }
        if self.selected_lane != before.selected_lane {
            self.arrange_ui.lane_follow_cursor = true;
        }
        if self.cursor != before.pattern_cursor || self.selected_node != before.selected_node {
            self.view_state.pattern_follow_cursor = true;
        }
        if self.sample_ui.cursor_frame != before.sample_cursor_frame {
            self.sample_ui.view_follow_cursor = true;
        }
        if self.selected_channel != before.selected_channel {
            self.view_state.mixer_bank_follow_selection = true;
            self.view_state.mixer_detail_follow_selection = true;
            self.view_state.mixer_hovered_chip_scroll = None;
        }
        if self.view_state.mixer_slot != before.mixer_slot {
            self.view_state.mixer_detail_follow_selection = true;
        }
        if self.view_state.bank_launch_idx != before.bank_launch_idx {
            self.view_state.bank_part_follow_selection = true;
        }
        if self.view_state.graph_col != before.graph_col
            || self.view_state.composition_col != before.comp_col
        {
            self.view_state.graph_col_scroll = None;
        }
        if self.view_state.graph_row != before.graph_row
            || self.view_state.composition_row != before.comp_row
        {
            self.view_state.graph_row_scroll = None;
        }
        if self.rack_ui.patchbay_col != before.patchbay_col {
            self.rack_ui.patchbay_col_scroll = None;
        }
        if self.rack_ui.patchbay_row != before.patchbay_row {
            self.rack_ui.patchbay_row_scroll = None;
        }
        if self.rack_ui.panel_slot != before.panel_slot {
            self.rack_ui.strip_scroll = 0;
        }
        if self.view_state.macro_cursor != before.macro_cursor {
            self.view_state.macro_strip_scroll = None;
            self.view_state.macro_binding_scroll = None;
        }
        if self.view_state.macro_binding_cursor != before.macro_binding {
            self.view_state.macro_binding_scroll = None;
        }
        if self.takes.cursor_bar != before.take_bar {
            self.takes.bar_scroll_offset = None;
        }
        if self.devices.cursor != before.audio_cursor {
            self.devices.scroll_offset = None;
        }
        if self.midi.cursor != before.midi_cursor {
            self.midi.scroll_offset = None;
        }
    }

    pub(crate) fn reset_active_overlay_scroll_for_key(&mut self, key: KeyEvent) {
        use crate::keys::KeyCode;
        use crate::state::ActiveOverlay;
        if matches!(key.code, KeyCode::Esc) {
            return;
        }
        match self.overlays.top_mut() {
            Some(ActiveOverlay::Settings) => {
                self.settings_ui.scroll_offset = None;
            }
            Some(ActiveOverlay::SongProperties(sp)) => {
                sp.scroll_offset = None;
            }
            Some(ActiveOverlay::FileHub(hub)) => {
                hub.scroll_offset = None;
            }
            Some(ActiveOverlay::Palette(pal)) => {
                pal.scroll_offset = None;
            }
            Some(ActiveOverlay::Picker(_)) => {
                self.help_ui.picker_scroll_offset = None;
            }
            Some(
                ActiveOverlay::Create { .. }
                | ActiveOverlay::Authoring { .. }
                | ActiveOverlay::Workflow { .. },
            ) => {
                self.help_ui.draft_scroll_offset = None;
            }
            Some(ActiveOverlay::ArrangementInspect) => {
                self.arrange_ui.inspect_scroll_offset = None;
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorFollowSnapshot {
    arrange_step: u32,
    selected_lane: Option<Id>,
    selected_placement: Option<Id>,
    selected_node: Option<Id>,
    pattern_cursor: usize,
    sample_cursor_frame: usize,
    selected_channel: cadence_core::mixer::ChannelRef,
    mixer_slot: crate::MixerSlot,
    bank_launch_idx: usize,
    graph_col: usize,
    graph_row: usize,
    comp_col: usize,
    comp_row: usize,
    patchbay_col: usize,
    patchbay_row: usize,
    panel_slot: usize,
    macro_cursor: usize,
    macro_binding: Option<usize>,
    take_bar: usize,
    audio_cursor: usize,
    midi_cursor: usize,
}

/// Sound and mixer parameter edits remain playable while following. Material,
/// timing, and source association edits return the viewport to its editing page.
pub(super) fn material_changed(before: &Project, after: &Project) -> bool {
    before.nodes != after.nodes
        || before.bars != after.bars
        || before.time_signature != after.time_signature
        || before.root_midi != after.root_midi
        || before.scale != after.scale
        || before.harmony != after.harmony
        || before.feel != after.feel
        || before.lanes.len() != after.lanes.len()
        || before.lanes.iter().zip(&after.lanes).any(|(a, b)| {
            a.id != b.id
                || a.instrument != b.instrument
                || a.voice != b.voice
                || a.placements != b.placements
        })
        || before.sections != after.sections
        || before.instances != after.instances
}

pub(super) fn points_edited(edits: &[Edit]) -> bool {
    edits.iter().any(|edit| {
        matches!(
            edit,
            Edit::SetNote { .. }
                | Edit::SetRhythm { .. }
                | Edit::SetValue { .. }
                | Edit::SetException { .. }
                | Edit::SetVariationStep { .. }
                | Edit::SetNodeBypass { .. }
                | Edit::ResizeNode { .. }
        )
    })
}
