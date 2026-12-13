//! Session viewport following never changes the musical editing coordinates.
use super::{App, EditScope, KeyEvent};
use cadence_core::follow::{FollowMode, FollowPage, PageOrigin};
use cadence_core::material::{Edit, Id, Project};
use cadence_core::playback::{LiveProjection, PlaybackClock, PlaybackRequest, PlaybackScope};

impl App {
    pub fn follow_mode(&self) -> FollowMode {
        self.playback.session.follow().mode()
    }

    pub fn live_projection(&self, observed_step: u64) -> LiveProjection<'_> {
        self.playback.session.projection(observed_step)
    }

    pub(crate) fn playback_clock(&self, observed_step: u64) -> PlaybackClock {
        if let Some(aud) = self.live().audition.filter(|a| a.solo) {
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
        self.playback_request_of(self.selected_node(), self.scope(), observed_step)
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
            preferred_placement: self.selected_placement(),
            clock: self.playback_clock(observed_step),
        })
    }

    pub fn pattern_view_page(&self, observed_step: u64) -> Option<FollowPage> {
        self.pattern_page_of(
            self.selected_node(),
            self.scope(),
            self.cursor(),
            observed_step,
        )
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
        if !self.playback.session.follow().active()
            && self.lenses().pattern_state().pattern_free_pan
            && node == self.selected_node()
            && scope == self.scope()
        {
            let max_start = length.saturating_sub(page_steps);
            let start = self
                .lenses()
                .pattern_state()
                .pattern_step_scroll
                .min(max_start);
            return Some(FollowPage {
                start,
                count: page_steps.min(length.saturating_sub(start)).max(1),
                anchor: None,
                origin: PageOrigin::Editing,
            });
        }
        self.playback
            .session
            .follow()
            .pattern_page_live_sized(
                self.project(),
                self.flags(),
                self.live_projection(observed_step),
                self.playback_request_of(node, scope, observed_step)?,
                cursor,
                page_steps,
            )
            .ok()
    }

    pub fn arrange_view_page(&self, observed_step: u64, visible_bars: usize) -> FollowPage {
        self.score_page(self.lenses().score_state(), observed_step, visible_bars)
    }

    pub(crate) fn score_page(
        &self,
        score: &crate::layout::ScoreLensState,
        observed_step: u64,
        visible_bars: usize,
    ) -> FollowPage {
        score.page(
            self.project(),
            self.follow_mode(),
            self.playback_clock(observed_step),
            visible_bars,
        )
    }

    /// Commit the Arrange horizontal scrolloff anchor from current cursor/follow state (`&mut self`).
    pub(crate) fn sync_arrange_viewport(&mut self) {
        let visible_bars = self.arrange_visible_bars();
        let page = self.arrange_view_page(self.transport().step, visible_bars);
        self.align_score_page(page.start);
    }

    pub(crate) fn describe_follow(&mut self) {
        self.set_status(match self.playback.session.follow().mode() {
            FollowMode::Off => "Follow off · viewport uses editing position",
            FollowMode::Active => "Follow on · viewport tracks playhead",
            FollowMode::Suspended => "Follow suspended at playhead",
        });
    }

    /// Seed the target deck's editing cursor from the current playhead position
    /// before suspending Follow via manual scroll/pan/navigation, so the viewport hands off
    /// seamlessly at the playhead instead of snapping back to an old parked cursor.
    pub(crate) fn seed_cursor_from_playhead_for_deck(&mut self, deck: crate::layout::DeckKind) {
        if !self.playback.session.follow().active() || self.is_jam() {
            return;
        }
        match deck {
            crate::layout::DeckKind::Arrange => {
                if let PlaybackClock::Song { step } = self.playback_clock(self.transport().step) {
                    let horizon = self.project().arrangement_steps().max(1);
                    let heard = step.rem_euclid(horizon as f64).floor() as u32;
                    let snapped = if self.arrange_ui().view == crate::ArrangeView::Placements {
                        self.project().bar_map().snap_bar_down(u64::from(heard)) as u32
                    } else {
                        heard
                    };
                    self.move_score_cursor(None, snapped.min(horizon.saturating_sub(1) as u32));
                }
            }
            crate::layout::DeckKind::Pattern => {
                if let Some(step) = self
                    .pattern_view_page(self.transport().step)
                    .and_then(|page| page.anchor)
                {
                    self.apply(crate::Cursor::Step(step));
                }
            }
            _ => {}
        }
    }

    /// Editing and moving suspend Follow, except in Jam: there the keyboard is
    /// an instrument, so the view keeps following the performance, even through
    /// a typed Action.
    pub(crate) fn suspend_follow(&mut self) {
        if self.playback.session.follow().active() && !self.is_jam() {
            self.playback.session.suspend_follow();
            self.describe_follow();
        }
    }

    pub(crate) fn capture_cursor_follow_snapshot(&self) -> CursorFollowSnapshot {
        CursorFollowSnapshot {
            workspace: self.lenses().viewport_anchors(),
            take_bar: self.takes().cursor_bar,
        }
    }

    /// Re-engage cursor-following strictly for any deck whose explicit cursor/selection moved
    /// via a keyboard or pointer-click command (leaving wheel-panned decks stationary).
    pub(crate) fn sync_follow_after_cursor_change(&mut self, before: &CursorFollowSnapshot) {
        self.follow_changed_cursors(&before.workspace);
        if self.takes().cursor_bar != before.take_bar {
            self.playback.session.set_take_scroll(None);
        }
    }

    pub(crate) fn reset_active_overlay_scroll_for_key(&mut self, key: KeyEvent) {
        if key.code != crate::commands::dialog::CANCEL {
            self.follow_overlay_cursor();
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorFollowSnapshot {
    workspace: crate::workspace::ViewportAnchors,
    take_bar: usize,
}

/// Sound and mixer parameter edits remain playable while following. Material,
/// timing, and source association edits return the viewport to its editing page.
pub(crate) fn material_changed(before: &Project, after: &Project) -> bool {
    before.nodes != after.nodes
        || before.bars != after.bars
        || before.time_signature != after.time_signature
        || before.root_midi != after.root_midi
        || before.scale != after.scale
        || before.harmony != after.harmony
        || before.feel != after.feel
        || before.lanes.len() != after.lanes.len()
        || before.lanes.iter().zip(&after.lanes).any(|(a, b)| {
            a.id != b.id || a.rack != b.rack || a.voice != b.voice || a.placements != b.placements
        })
        || before.sections != after.sections
        || before.instances != after.instances
}

pub(crate) fn points_edited(edits: &[Edit]) -> bool {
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
