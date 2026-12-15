//! When the window's loop takes a turn.
//!
//! - **Nothing moving and nothing happening costs nothing.** After a turn that leaves
//!   the editor still, the loop sleeps in the system's own wait until the window
//!   reports something or a control request wakes it. No turn is taken, so nothing is
//!   laid out or drawn.
//! - **While nothing moves, input is taken at once.** The first thing the window
//!   reports wakes the loop; everything it reported by the time the system has nothing
//!   more to hand over is taken in one turn.
//! - **While something moves, a turn is taken once a refresh of the window's display.**
//!   When a turn presents to the surface, FIFO presentation paces it to the display's
//!   vsync; when nothing is presented or presentation finishes early, the loop sleeps
//!   in the system's wait until the next refresh as the display reports it. A turn
//!   that filled the refresh proceeds at once on the next event drain rather than
//!   skipping a refresh and halving the frame rate, while a turn started after a pause
//!   is never made up with a burst of turns. What the window reports between refreshes
//!   waits for the next turn, at most one refresh.
//!
//! What cannot wait (a resize, the window shown again, the window closed) takes a turn
//! there and then, outside this pacing.

use crate::driver::{Input, Turn, WindowEvent};
use cadence_view::input::Phase;
use std::time::{Duration, Instant};
use std::vec::Drain;

/// What the loop waits for after a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wait {
    /// Nothing: the editor was quit.
    Exit,
    /// The next thing the window reports, or a control request.
    Event,
    /// The next turn's time.
    Until(Instant),
}

/// What waits for the next turn, and when it is due.
pub(super) struct Gate {
    /// What the window reported since the last turn, in order.
    waiting: Vec<WindowEvent>,
    /// Whether a control request arrived since the last turn.
    woken: bool,
    /// How long the window's display shows a frame.
    refresh: Duration,
    /// When the next turn is due, while something moves.
    due: Option<Instant>,
}

impl Gate {
    pub(super) fn new(refresh: Duration) -> Self {
        Self {
            waiting: Vec::new(),
            woken: false,
            refresh,
            due: None,
        }
    }

    /// The window's display shows a frame for this long.
    pub(super) fn refresh(&mut self, refresh: Duration) {
        self.refresh = refresh;
    }

    /// Something the window reported, for the next turn. A move of the pointer, a
    /// scroll, a pinch, a resize or an expose that follows another of its kind
    /// replaces it, or adds to it, rather than wait beside it: the editor only ever
    /// acts on where the pointer is now, and on how far it was scrolled or pinched in
    /// all.
    pub(super) fn push(&mut self, event: WindowEvent) {
        use Input::{Pinch, Pointer, Scroll};
        use WindowEvent::{Exposed, Input as Said, Resized};
        let merged = match (self.waiting.last_mut(), &event) {
            (Some(Said(Pointer(last))), Said(Pointer(next)))
                if last.phase == Phase::Move
                    && next.phase == Phase::Move
                    && last.modifiers == next.modifiers =>
            {
                *last = *next;
                true
            }
            (Some(Said(Scroll(last))), Said(Scroll(next)))
                if last.at == next.at && last.modifiers == next.modifiers =>
            {
                let (x, y) = (last.by.x + next.by.x, last.by.y + next.by.y);
                if x.is_finite() && y.is_finite() {
                    if x == 0.0 && y == 0.0 {
                        self.waiting.pop();
                    } else {
                        last.by.x = x;
                        last.by.y = y;
                    }
                    true
                } else {
                    false
                }
            }
            (Some(Said(Pinch(last))), Said(Pinch(next)))
                if last.at == next.at && last.modifiers == next.modifiers =>
            {
                let by = last.by * next.by;
                if by.is_finite() && by > 0.0 {
                    if by == 1.0 {
                        self.waiting.pop();
                    } else {
                        last.by = by;
                    }
                    true
                } else {
                    false
                }
            }
            (Some(Resized(last)), Resized(next)) => {
                *last = *next;
                true
            }
            (Some(Exposed), Exposed) => true,
            _ => false,
        };
        if !merged {
            self.waiting.push(event);
        }
    }

    /// A control request arrived.
    pub(super) fn wake(&mut self) {
        self.woken = true;
    }

    /// Whether a turn is to be taken at `now`.
    pub(super) fn ready(&self, now: Instant) -> bool {
        match self.due {
            Some(due) => now >= due,
            None => self.woken || !self.waiting.is_empty(),
        }
    }

    /// Everything waiting, handed to the turn taken now.
    pub(super) fn take(&mut self) -> Drain<'_, WindowEvent> {
        self.woken = false;
        self.waiting.drain(..)
    }

    /// What the loop waits for after a turn that began at `began`, ended at `ended`,
    /// and left the editor in `turn`.
    pub(super) fn after(&mut self, turn: Turn, began: Instant, ended: Instant) -> Wait {
        match turn {
            Turn::Quit => Wait::Exit,
            Turn::Still => {
                self.due = None;
                Wait::Event
            }
            Turn::Moving => {
                let refresh = self.refresh;
                let next = match self.due {
                    Some(due) if ended < due => due,
                    Some(due) if began < due + refresh => (due + refresh).max(ended),
                    _ => (began + refresh).max(ended),
                };
                self.due = Some(next);
                Wait::Until(next)
            }
        }
    }
}

#[cfg(test)]
mod tests;
