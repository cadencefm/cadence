//! Live playback: prepared score bundles built off the audio thread and a real-time
//! player that swaps them in, applies commands, and renders audio with zero heap
//! operations.

use crate::mixing::{Mixing, Playhead};
use crate::player::{strike, tempo_at, FOLLOW_HZ};
use crate::scheduler::Scheduler;
use crate::voices::{Block, Now, Played, Pool};
use cadence_dsp::rate::{control_stride_mask, sanitize_sample_rate, AUDIO_SUB_BLOCK_FRAMES};
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_playback::link::{Command, Meters, Telemetry, Transport};
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Score;
use cadence_sound::mixer::Rack;
use std::num::NonZeroUsize;

#[cfg(test)]
mod tests;

/// A compiled score, its decoded sample bank, and its pre-built mixing graph, constructed
/// off the audio thread to be handed to [`LivePlayer::swap`].
pub struct Prepared {
    score: Score,
    samples: SampleBank,
    mixing: Mixing,
    sample_rate: f64,
}

impl Prepared {
    /// Builds a ready-to-swap live score bundle at `sample_rate`, sanitizing the rate
    /// once so every voice, effect and step clock agrees on it.
    pub fn new(score: Score, samples: SampleBank, sample_rate: f64) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        let mixing = Mixing::new(score.sound(), sample_rate);
        Self {
            score,
            samples,
            mixing,
            sample_rate,
        }
    }

    /// The compiled score held by this bundle.
    pub const fn score(&self) -> &Score {
        &self.score
    }

    /// The sanitized sample rate this bundle was built at, in hertz.
    pub const fn sample_rate(&self) -> f64 {
        self.sample_rate
    }
}

/// Real-time live player for the audio thread.
///
/// Constructed once off the audio thread at one sample rate. Every method called during
/// live playback ([`Self::swap`], [`Self::apply`] and [`Self::render`]) performs zero
/// heap allocations, zero heap deallocations, zero locks and zero panics.
///
/// Starts silent with no score loaded until [`Self::swap`] installs a [`Prepared`]
/// bundle. Swapping preserves transport state (`playing`, step clock, rendered frame
/// count), ringing effect kernels, and smooth strip/mute/solo fades, returning the
/// replaced [`Prepared`] to be dropped off the audio thread.
///
/// [`Self::render`] returns [`Telemetry`] reporting the current [`Transport`], cumulative
/// rendered `frames`, and per-callback stereo peak [`Meters`] (exact peak across the
/// frames rendered in that callback, snapped to exact `+0.0` below
/// [`cadence_dsp::fade::TAIL_SILENCE_FLOOR`]).
pub struct LivePlayer {
    prepared: Option<Prepared>,
    sample_rate: f64,
    clock: Scheduler,
    voices: Pool,
    /// What the voices rendered for the run being mixed.
    played: Box<Block>,
    /// Scratch buffer for one mixed sub-block.
    mixed: Box<[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]>,
    playing: bool,
    /// The transport step played next: none past the last step the transport counts,
    /// where it comes to rest.
    next: Option<u64>,
    /// The tempo of the step being played.
    bpm: Bpm,
    /// How many frames apart what moves by itself is read.
    follow_every: NonZeroUsize,
    /// How many frames are left before it is read again: none when it is read on the
    /// next frame.
    follow_in: Option<NonZeroUsize>,
    /// Where the transport was when it was last read.
    read: Playhead,
    /// Total frames rendered since this player was created, wrapping on overflow.
    frames: u64,
    /// Monotonic seed counter for notes played by hand.
    live_seed: u32,
}

impl LivePlayer {
    /// Creates a silent live player at `sample_rate` with no score loaded yet.
    pub fn new(sample_rate: f64) -> Self {
        let sample_rate = sanitize_sample_rate(sample_rate);
        Self {
            prepared: None,
            sample_rate,
            clock: Scheduler::new(),
            voices: Pool::new(sample_rate),
            played: Block::new(),
            mixed: Box::new([[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]),
            playing: false,
            next: Some(0),
            bpm: Bpm::DEFAULT,
            follow_every: NonZeroUsize::MIN
                .saturating_add(control_stride_mask(sample_rate, FOLLOW_HZ) as usize),
            follow_in: None,
            read: Playhead::reading(0.0, Bpm::DEFAULT),
            frames: 0,
            live_seed: 1,
        }
    }

    /// The sanitized sample rate this player runs at, in hertz.
    pub const fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// The score currently loaded, if any.
    pub fn score(&self) -> Option<&Score> {
        self.prepared.as_ref().map(Prepared::score)
    }

    /// Whether the transport is currently running.
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Total frames rendered since this player was created.
    pub const fn frames(&self) -> u64 {
        self.frames
    }

    /// Where the transport is, in steps: partway through a step while it runs.
    pub fn position(&self) -> f64 {
        let (step, within) = self.clock.position(self.playing);
        step as f64 + within
    }

    /// How many frames late output is delayed to align with lookahead effects, or `0`
    /// before any score is loaded.
    pub fn latency(&self) -> usize {
        self.prepared
            .as_ref()
            .map_or(0, |prepared| prepared.mixing.latency())
    }

    /// Swaps in `incoming` seamlessly at the current transport step with zero heap
    /// operations.
    ///
    /// Ringing effect kernels, smooth strip levels, mute/solo fades and matching
    /// alignment buffers are inherited from the previous [`Prepared`], the voice pool is
    /// updated for the new sound automatically, and any downstream hand-held modulator
    /// whose held rack disappeared or re-routed is released. Returns the replaced
    /// [`Prepared`] (carrying any unused or replaced kernels and the old score/sample
    /// bank) so the caller can drop it off the audio thread.
    ///
    /// If `incoming` was built at a different sanitized sample rate than this player runs
    /// at (`incoming.sample_rate() != self.sample_rate()`), it is rejected without
    /// modifying current state and returned immediately as `Some(incoming)` for
    /// off-thread drop.
    #[must_use = "drop the replaced Prepared bundle off the audio thread"]
    pub fn swap(&mut self, mut incoming: Prepared) -> Option<Prepared> {
        if incoming.sample_rate != self.sample_rate {
            return Some(incoming);
        }
        let previous = self.prepared.take().map(|mut prev| {
            incoming.mixing.inherit_from(&mut prev.mixing);
            prev
        });
        let sound = incoming.score.sound();
        self.voices.rewritten(sound);
        incoming
            .mixing
            .release_unheld(sound, |id| self.voices.has_held_keys(id));
        self.bpm = tempo_at(&incoming.score, self.clock.step());
        self.follow_in = None;
        self.prepared = Some(incoming);
        previous
    }

    /// Applies one live command from the link with zero heap operations.
    pub fn apply(&mut self, command: Command) {
        match command {
            Command::Play => {
                if self.playing {
                    return;
                }
                let step = self.clock.step();
                self.clock.seek(step);
                self.next = Some(step);
                if let Some(prepared) = &self.prepared {
                    self.bpm = tempo_at(&prepared.score, step);
                }
                self.playing = true;
                self.follow_in = None;
            }
            Command::Stop => {
                self.rest_at(self.clock.step());
            }
            Command::Seek(step) => {
                self.clock.seek(step);
                self.next = Some(step);
                if let Some(prepared) = &self.prepared {
                    self.bpm = tempo_at(&prepared.score, step);
                }
                self.follow_in = None;
            }
            Command::KeyDown {
                rack,
                note,
                velocity,
            } => {
                let Some(slot) = self.prepared.as_ref().and_then(|prepared| {
                    let sound = prepared.score.sound();
                    sound
                        .slot_of(rack)
                        .filter(|&slot| sound.rack(slot).and_then(Rack::instrument).is_some())
                }) else {
                    return;
                };
                let seed = self.next_live_seed();
                let Some(prepared) = &mut self.prepared else {
                    return;
                };
                let now = Now {
                    score: &prepared.score,
                    samples: &prepared.samples,
                    bpm: self.bpm,
                    frames: self.frames,
                };
                self.voices
                    .key_down(&now, rack, note, velocity.as_f32(), seed);
                prepared.mixing.struck(slot, None, None);
            }
            Command::KeyUp { rack, note } => {
                let Some(prepared) = &mut self.prepared else {
                    return;
                };
                let now = Now {
                    score: &prepared.score,
                    samples: &prepared.samples,
                    bpm: self.bpm,
                    frames: self.frames,
                };
                self.voices.key_up(&now, rack, note, &mut self.live_seed);
                if !self.voices.has_held_keys(rack) {
                    let sound = prepared.score.sound();
                    if let Some(slot) = sound.slot_of(rack) {
                        prepared
                            .mixing
                            .released(slot, sound, |id| self.voices.has_held_keys(id));
                    }
                }
            }
            Command::Silence => {
                self.voices.release_keys();
                self.voices.stop_auditions();
                if let Some(prepared) = &mut self.prepared {
                    prepared.mixing.release_all();
                }
            }
        }
    }

    /// Renders `out.len()` stereo frames with zero heap operations and returns fresh
    /// [`Telemetry`] for the callback.
    ///
    /// Before any [`Prepared`] score is loaded, writes exact silence while still
    /// incrementing [`Telemetry::frames`] so callers can distinguish an idle audio thread
    /// from a stalled one.
    pub fn render(&mut self, out: &mut [[f32; 2]]) -> Telemetry {
        if self.prepared.is_none() {
            out.fill([0.0; 2]);
            self.frames = self.frames.wrapping_add(out.len() as u64);
            return Telemetry {
                transport: Transport {
                    playing: self.playing,
                    step: self.clock.step(),
                },
                frames: self.frames,
                meters: Meters::SILENT,
            };
        }
        if let Some(prepared) = &mut self.prepared {
            prepared.mixing.clear_meters();
        }
        let mut given = 0;
        while let Some(remaining) = NonZeroUsize::new(out.len().saturating_sub(given)) {
            self.begin();
            let frames = self.run(remaining);
            if frames == 0 {
                break;
            }
            let dest = out.get_mut(given..given + frames);
            let src = self.mixed.get(..frames);
            if let (Some(dest), Some(src)) = (dest, src) {
                dest.copy_from_slice(src);
            }
            given += frames;
        }
        let meters = self
            .prepared
            .as_mut()
            .map_or(Meters::SILENT, |prepared| prepared.mixing.take_meters());
        Telemetry {
            transport: Transport {
                playing: self.playing,
                step: self.clock.step(),
            },
            frames: self.frames,
            meters,
        }
    }

    fn next_live_seed(&mut self) -> u32 {
        let seed = self.live_seed;
        self.live_seed = self.live_seed.wrapping_add(1);
        seed
    }

    /// Comes to rest at `step`.
    fn rest_at(&mut self, step: u64) {
        self.playing = false;
        self.clock.seek(step);
        self.next = Some(step);
        if let Some(prepared) = &self.prepared {
            self.bpm = tempo_at(&prepared.score, step);
        }
        self.follow_in = None;
    }

    /// Plays what has fallen due: waiting notes for this frame and the next step when due.
    fn begin(&mut self) {
        if !self.playing || self.prepared.is_none() {
            return;
        }
        self.strike_due();
        if !self.clock.is_step_due() {
            return;
        }
        let Some(step) = self.next else {
            self.rest_at(self.clock.step());
            return;
        };
        let stop = self
            .prepared
            .as_ref()
            .and_then(|prepared| prepared.score.stops_at(step));
        if let Some(rest) = stop {
            self.rest_at(rest);
            return;
        }
        if let Some(prepared) = &self.prepared {
            self.bpm = tempo_at(&prepared.score, step);
        }
        self.strike_step(step);
        self.next = step.checked_add(1);
        self.follow_in = None;
    }

    /// Strikes the notes that start with `step` and queues the rest.
    fn strike_step(&mut self, step: u64) {
        let Self {
            prepared: Some(prepared),
            clock,
            voices,
            bpm,
            frames,
            sample_rate,
            ..
        } = self
        else {
            return;
        };
        let now = Now {
            score: &prepared.score,
            samples: &prepared.samples,
            bpm: *bpm,
            frames: *frames,
        };
        let step_seconds = bpm.step_seconds();
        let strike = |played: Played<'_>| strike(voices, &mut prepared.mixing, &now, &played, None);
        clock.play_step(&prepared.score, step, step_seconds, *sample_rate, strike);
    }

    /// Strikes waiting notes whose frame has arrived.
    fn strike_due(&mut self) {
        let ramp = self
            .follow_in
            .and_then(|remaining| self.read.ramp_end().map(|end| (end, remaining)));
        let Self {
            prepared: Some(prepared),
            clock,
            voices,
            bpm,
            frames,
            ..
        } = self
        else {
            return;
        };
        let now = Now {
            score: &prepared.score,
            samples: &prepared.samples,
            bpm: *bpm,
            frames: *frames,
        };
        clock.play_due(prepared.score.sound(), |played| {
            strike(voices, &mut prepared.mixing, &now, &played, ramp);
        });
    }

    /// Renders and mixes up to `remaining` frames into the front of `self.mixed`,
    /// returning how many frames were produced.
    fn run(&mut self, remaining: NonZeroUsize) -> usize {
        let position = self.position();
        let Self {
            prepared: Some(prepared),
            clock,
            voices,
            played,
            mixed,
            playing,
            bpm,
            follow_every,
            follow_in,
            read,
            frames: total_frames,
            ..
        } = self
        else {
            return 0;
        };
        let (at, span_left) = match *follow_in {
            Some(left) => (read.moved(position, *bpm), left),
            None if *playing => {
                let left = clock.frames_left_in_step().unwrap_or(NonZeroUsize::MIN);
                let span = (*follow_every).min(left);
                let step = clock.step();
                let start_frac = clock.frac_after(0);
                let end_frac = clock.frac_after(span.get());
                *read = Playhead::ramping(position, step, start_frac, end_frac, span, *bpm);
                voices.follow_within_step(&prepared.score, read.lane_pos(), Pace::Ramp(span), *bpm);
                (*read, span)
            }
            None => {
                *read = Playhead::reading(position, *bpm);
                voices.follow(&prepared.score, read.lanes(), *bpm);
                (*read, *follow_every)
            }
        };
        let run = prepared.mixing.run().at_most(span_left).at_most(remaining);
        let run = if *playing {
            let most = clock.frames_before_waiting(run.frames());
            run.at_most(clock.advance(most))
        } else {
            run
        };
        let frames = run.frames().get();
        let sound = prepared.score.sound();
        voices.render(sound, &prepared.samples, frames, played, None);
        prepared
            .mixing
            .render(&prepared.score, at, run, played, mixed);
        *follow_in = NonZeroUsize::new(span_left.get().saturating_sub(frames));
        *total_frames = total_frames.wrapping_add(frames as u64);
        frames
    }
}
