//! Session viewport following never changes the musical editing coordinates.
use super::{App, EditScope, KeyEvent, Workspace};
use cadence_core::follow::{arrange_page, FollowMode, FollowPage};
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
        let bar_map = self.doc.project().bar_map();
        arrange_page(
            self.follow.mode(),
            self.playback_clock(observed_step),
            self.arrange_ui.step as usize,
            Some(prev),
            visible_bars.clamp(1, MAX_BARS),
            self.doc.project().bars,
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
