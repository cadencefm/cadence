//! What plays a score: its clock, the voices of its racks and their mixing, kept
//! together.

use crate::lanes::LanePos;
use crate::mixing::{Mixing, Playhead};
use crate::scheduler::Scheduler;
use crate::voices::{Block, Now, Played, Pool};
use cadence_dsp::rate::{control_stride_mask, sanitize_sample_rate, AUDIO_SUB_BLOCK_FRAMES};
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Score;
use std::num::NonZeroUsize;
use std::ops::Range;

#[cfg(test)]
mod tests;

/// How often what moves by itself is read where the transport is, counted from the
/// start of each step.
pub(crate) const FOLLOW_HZ: f64 = 750.0;

/// A score being played.
///
/// Made off the audio thread, for one score at one sample rate; nothing it does
/// afterwards asks the heap for anything. It renders in runs of its own, each cut
/// only where a step or a note falls due, or a note's sound reaches something the
/// mixing moves with it, so what is heard does not depend on how many frames at a
/// time it is asked for. What moves by itself, the lanes and the mixing's
/// modulators, is read at frames set by the step alone, so it does not depend on
/// which notes fall between either.
pub struct Player {
    score: Score,
    samples: SampleBank,
    sample_rate: f64,
    clock: Scheduler,
    voices: Pool,
    mixing: Mixing,
    /// What the voices rendered for the run being mixed.
    played: Box<Block>,
    /// The run last mixed.
    mixed: Box<[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]>,
    /// The frames of `mixed` not yet given out.
    ready: Range<usize>,
    playing: bool,
    /// The transport step played next: none past the last step the transport counts,
    /// where it comes to rest.
    next: Option<u64>,
    /// The step the transport stops at by itself, when it was started with one.
    until: Option<u64>,
    /// The tempo of the step being played.
    bpm: Bpm,
    /// How many frames apart what moves by itself is read.
    follow_every: NonZeroUsize,
    /// How many frames are left before it is read again: none when it is read on
    /// the next frame.
    follow_in: Option<NonZeroUsize>,
    /// Where the transport was when it was last read.
    read: Playhead,
    /// How many frames have been rendered, counted round past the most a `u64`
    /// holds.
    frames: u64,
}

impl Player {
    /// A score with the samples its racks play, at rest on its first step.
    pub fn new(score: Score, samples: SampleBank, sample_rate: f64) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let bpm = tempo_at(&score, 0);
        Self {
            mixing: Mixing::new(score.sound(), sample_rate),
            bpm,
            score,
            samples,
            sample_rate,
            clock: Scheduler::new(),
            voices: Pool::new(sample_rate),
            played: Block::new(),
            mixed: Box::new([[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]),
            ready: 0..0,
            playing: false,
            next: Some(0),
            until: None,
            follow_every: NonZeroUsize::MIN
                .saturating_add(control_stride_mask(sample_rate, FOLLOW_HZ) as usize),
            follow_in: None,
            read: Playhead::reading(0.0, bpm),
            frames: 0,
        }
    }

    /// The score being played.
    pub const fn score(&self) -> &Score {
        &self.score
    }

    /// Starts the transport at a step. With `until`, it stops by itself when it
    /// reaches that step, and comes to rest there.
    ///
    /// This and [`Self::stop`] take hold with the next run of frames the player
    /// renders, which is less than a block's worth after the frames already given.
    pub fn play(&mut self, from: u64, until: Option<u64>) {
        self.clock.seek(from);
        self.next = Some(from);
        self.until = until;
        self.bpm = tempo_at(&self.score, from);
        self.playing = true;
        self.follow_in = None;
    }

    /// Stops the transport where it is. Notes that are sounding last as long as they
    /// were written to, and notes that were waiting for their frame are not played.
    pub fn stop(&mut self) {
        self.rest_at(self.clock.step());
    }

    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Where the transport is, in steps: partway through a step while it runs.
    pub fn position(&self) -> f64 {
        let (step, within) = self.clock.position(self.playing);
        step as f64 + within
    }

    /// How many frames late everything is given out, so that what runs beside an
    /// effect that looks ahead stays in time with it.
    pub const fn latency(&self) -> usize {
        self.mixing.latency()
    }

    /// Renders the next frames, as many as `out` holds, whether or not the transport
    /// runs.
    pub fn render(&mut self, out: &mut [[f32; 2]]) {
        let mut given = 0;
        while let Some(out) = out.get_mut(given..).filter(|out| !out.is_empty()) {
            if self.ready.is_empty() {
                self.begin();
                self.run();
            }
            // No more than are ready, which a run holds, and than `out` has room for.
            let frames = self.ready.len().min(out.len());
            let from = self.ready.start;
            let run = self.mixed.get(from..from + frames);
            if let Some((out, run)) = out.get_mut(..frames).zip(run) {
                out.copy_from_slice(run);
            }
            self.ready.start += frames;
            given += frames;
        }
    }

    /// Renders the next run of frames while the transport runs, and gives it: as far
    /// as the next step, note or strike of the mixing that falls due, and a block's
    /// worth at most. Gives nothing once the transport has stopped, so that whoever
    /// renders a stretch of a score has exactly its frames.
    ///
    /// Frames an earlier [`Self::render`] left over are given first.
    pub fn render_run(&mut self) -> Option<&[[f32; 2]]> {
        if self.ready.is_empty() {
            self.begin();
            if !self.playing {
                return None;
            }
            self.run();
        }
        let ready = std::mem::replace(&mut self.ready, 0..0);
        self.mixed.get(ready)
    }

    /// Comes to rest at a step.
    fn rest_at(&mut self, step: u64) {
        self.playing = false;
        self.until = None;
        self.clock.seek(step);
        self.next = Some(step);
        self.bpm = tempo_at(&self.score, step);
        self.follow_in = None;
    }

    /// Plays what has fallen due: the notes that waited for this frame, and the next
    /// step when the clock has reached it, unless the transport stops there.
    fn begin(&mut self) {
        if !self.playing {
            return;
        }
        // Notes late in a step are struck before the step after it begins.
        self.strike_due();
        if !self.clock.is_step_due() {
            return;
        }
        let Some(step) = self.next else {
            self.rest_at(self.clock.step());
            return;
        };
        if let Some(until) = self.until.filter(|&until| step >= until) {
            self.rest_at(until);
            return;
        }
        if let Some(rest) = self.score.stops_at(step) {
            self.rest_at(rest);
            return;
        }
        self.bpm = tempo_at(&self.score, step);
        self.strike_step(step);
        self.next = step.checked_add(1);
        self.follow_in = None;
    }

    /// Strikes the notes that start with a step and has the others wait.
    fn strike_step(&mut self, step: u64) {
        let Self {
            score,
            samples,
            clock,
            voices,
            mixing,
            ..
        } = self;
        let now = Now {
            score,
            samples,
            bpm: self.bpm,
            frames: self.frames,
        };
        let step_seconds = self.bpm.step_seconds();
        let strike = |played: Played<'_>| strike(voices, mixing, &now, &played, None);
        clock.play_step(score, step, step_seconds, self.sample_rate, strike);
    }

    /// Strikes the waiting notes whose frame has come.
    fn strike_due(&mut self) {
        let ramp = self
            .follow_in
            .and_then(|remaining| self.read.ramp_end().map(|end| (end, remaining)));
        let Self {
            score,
            samples,
            clock,
            voices,
            mixing,
            ..
        } = self;
        let now = Now {
            score,
            samples,
            bpm: self.bpm,
            frames: self.frames,
        };
        clock.play_due(score.sound(), |played| {
            strike(voices, mixing, &now, &played, ramp);
        });
    }

    /// Renders and mixes the next run of frames, and runs the clock over them while
    /// the transport runs.
    fn run(&mut self) {
        let (at, follow_in) = match self.follow_in {
            Some(follow_in) => (self.read.moved(self.position(), self.bpm), follow_in),
            None if self.playing => {
                let left = self
                    .clock
                    .frames_left_in_step()
                    .unwrap_or(NonZeroUsize::MIN);
                let span = self.follow_every.min(left);
                let step = self.clock.step();
                let start_frac = self.clock.frac_after(0);
                let end_frac = self.clock.frac_after(span.get());
                self.read =
                    Playhead::ramping(self.position(), step, start_frac, end_frac, span, self.bpm);
                self.voices.follow_within_step(
                    &self.score,
                    self.read.lane_pos(),
                    Pace::Ramp(span),
                    self.bpm,
                );
                (self.read, span)
            }
            None => {
                self.read = Playhead::reading(self.position(), self.bpm);
                self.voices.follow(&self.score, self.read.lanes(), self.bpm);
                (self.read, self.follow_every)
            }
        };
        let run = self.mixing.run().at_most(follow_in);
        let run = if self.playing {
            let most = self.clock.frames_before_waiting(run.frames());
            run.at_most(self.clock.advance(most))
        } else {
            run
        };
        let sound = self.score.sound();
        let frames = run.frames().get();
        self.voices
            .render(sound, &self.samples, frames, &mut self.played, None);
        self.mixing
            .render(&self.score, at, run, &self.played, &mut self.mixed);
        self.ready = 0..frames;
        self.follow_in = NonZeroUsize::new(follow_in.get().saturating_sub(frames));
        self.frames = self.frames.wrapping_add(frames as u64);
    }
}

/// The tempo a transport step is played at.
pub(crate) fn tempo_at(score: &Score, step: u64) -> Bpm {
    let tempo = score.tempo();
    score.slot(step).map_or(tempo.base(), |slot| tempo.at(slot))
}

/// Strikes a note of the score: its voices start, and the mixing is told of it for
/// as long as its longest tone is held.
pub(crate) fn strike(
    voices: &mut Pool,
    mixing: &mut Mixing,
    now: &Now<'_>,
    played: &Played<'_>,
    ramp: Option<(LanePos, NonZeroUsize)>,
) {
    voices.play_ramped(now, played, ramp);
    let held = played.tones.iter().map(|tone| tone.gate.as_f32());
    let steps = f64::from(held.fold(0.0, f32::max));
    let frames = (steps * now.bpm.step_seconds() * voices.rate()).round();
    let frames = frames.clamp(1.0, f64::from(u32::MAX)) as u32;
    mixing.struck(played.rack, played.lane, Some(frames));
}
