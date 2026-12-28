//! Session viewport following never changes the musical editing coordinates.
use super::{App, EditScope, KeyEvent};
use cadence_core::follow::{FollowMode, FollowPage, PageOrigin};
use cadence_core::material::{Edit, Id, Project};
use cadence_core::playback::{LiveProjection, PlaybackClock, PlaybackRequest, PlaybackScope};

impl App {
    pub fn follow_mode(&self) -> FollowMode {
        self.session().follow().mode()
    }

    pub fn live_projection(&self, observed_step: u64) -> LiveProjection<'_> {
        self.session().projection(observed_step)
    }

    pub(crate) fn playback_clock(&self, observed_step: u64) -> PlaybackClock {
        if let Some(aud) = self.session().performance().audition.filter(|a| a.solo) {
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
        self.playback_request_of(
            self.selected_node(),
            self.workspace().pattern_scope(),
            observed_step,
        )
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
            self.workspace().pattern_scope(),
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
        if !self.session().follow().active()
            && self.workspace().pattern_state().pattern_free_pan
            && node == self.selected_node()
            && scope == self.workspace().pattern_scope()
        {
            let max_start = length.saturating_sub(page_steps);
            let start = self
                .workspace()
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
        self.session()
            .follow()
            .pattern_page_live_sized(
                self.doc().project(),
                self.doc().flags(),
                self.live_projection(observed_step),
                self.playback_request_of(node, scope, observed_step)?,
                cursor,
                page_steps,
            )
            .ok()
    }

    pub fn arrange_view_page(&self, observed_step: u64, visible_bars: usize) -> FollowPage {
        self.score_page(self.workspace().score_state(), observed_step, visible_bars)
    }

    pub(crate) fn score_page(
        &self,
        score: &crate::layout::ScoreLensState,
        observed_step: u64,
        visible_bars: usize,
    ) -> FollowPage {
        score.page(
            self.doc().project(),
            self.follow_mode(),
            self.playback_clock(observed_step),
            visible_bars,
        )
    }

    /// Commit the Arrange horizontal scrolloff anchor from current cursor/follow state (`&mut self`).
    pub(crate) fn sync_arrange_viewport(&mut self) {
        let visible_bars = self.arrange_visible_bars();
        let page = self.arrange_view_page(self.session().transport().step(), visible_bars);
        self.workspace_mut().align_score_page(page.start);
    }

    pub(super) fn describe_follow(&mut self) {
        self.set_status(match self.session().follow().mode() {
            FollowMode::Off => "Follow off · viewport uses editing position",
            FollowMode::Active => "Follow on · viewport tracks playhead",
            FollowMode::Suspended => "Follow suspended at playhead",
        });
    }

    /// Seed the target deck's editing cursor from the current playhead position
    /// before suspending Follow via manual scroll/pan/navigation, so the viewport hands off
    /// seamlessly at the playhead instead of snapping back to an old parked cursor.
    pub(crate) fn seed_cursor_from_playhead_for_deck(&mut self, deck: crate::layout::DeckKind) {
        if !self.session().follow().active() || self.is_jam() {
            return;
        }
        match deck {
            crate::layout::DeckKind::Arrange => {
                if let PlaybackClock::Song { step } =
                    self.playback_clock(self.session().transport().step())
                {
                    let horizon = self.doc().project().arrangement_steps().max(1);
                    let heard = step.rem_euclid(horizon as f64).floor() as u32;
                    let snapped =
                        if self.workspace().arrange().view == crate::ArrangeView::Placements {
                            self.doc()
                                .project()
                                .bar_map()
                                .snap_bar_down(u64::from(heard)) as u32
                        } else {
                            heard
                        };
                    self.move_score_cursor(None, snapped.min(horizon.saturating_sub(1) as u32));
                }
            }
            crate::layout::DeckKind::Pattern => {
                if let Some(step) = self
                    .pattern_view_page(self.session().transport().step())
                    .and_then(|page| page.anchor)
                {
                    self.set_cursor(step);
                }
            }
            _ => {}
        }
    }

    /// Editing and moving suspend Follow, except in Jam: there the keyboard is
    /// an instrument, so the view keeps following the performance, even through
    /// a typed Action.
    pub(super) fn suspend_follow(&mut self) {
        if self.session().follow().active() && !self.is_jam() {
            self.session_mut().suspend_follow();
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
        match intent.follow_effect(ws) {
            crate::commands::FollowEffect::Keep => {}
            crate::commands::FollowEffect::Suspend => self.suspend_follow(),
        }
    }

    pub(crate) fn capture_cursor_follow_snapshot(&self) -> CursorFollowSnapshot {
        CursorFollowSnapshot {
            workspace: self.workspace().viewport_anchors(),
            take_bar: self.session().takes().cursor_bar,
            audio_cursor: self.capture().devices().cursor,
        }
    }

    /// Re-engage cursor-following strictly for any deck whose explicit cursor/selection moved
    /// via a keyboard or pointer-click command (leaving wheel-panned decks stationary).
    pub(crate) fn sync_follow_after_cursor_change(&mut self, before: &CursorFollowSnapshot) {
        self.workspace_mut()
            .follow_changed_cursors(&before.workspace);
        if self.session().takes().cursor_bar != before.take_bar {
            self.session_mut().set_take_scroll(None);
        }
        self.capture_mut().follow_audio_row(before.audio_cursor);
    }

    pub(crate) fn reset_active_overlay_scroll_for_key(&mut self, key: KeyEvent) {
        if key.code != crate::commands::dialog::CANCEL {
            self.overlays_mut().follow_cursor();
            if self.is_arrangement_inspection() {
                self.workspace_mut().scroll_inspection(None);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorFollowSnapshot {
    workspace: crate::workspace::ViewportAnchors,
    take_bar: usize,
    audio_cursor: usize,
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
            a.id != b.id || a.rack != b.rack || a.voice != b.voice || a.placements != b.placements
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
