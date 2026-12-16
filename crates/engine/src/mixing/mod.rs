//! The mixing of a sound: the strip of every rack and the master, each run after
//! everything that feeds it.
//!
//! A [`Mixing`] is made for one sound, away from the audio thread, and from then on
//! mixes block after block without allocating. What the voices of each rack played
//! comes in; it goes through the rack's effects and fader, on into the racks it is
//! sent to and the strip it outputs into, and what leaves the master is what is
//! heard. Level is not clamped anywhere on the way.

mod align;
mod channel;
mod ducking;
mod insert;
mod modulation;
#[cfg(test)]
mod tests;
mod value;

use crate::lanes::LanePos;
use crate::voices::Block;
use cadence_dsp::finite::sanitize_frame;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::{one_pole_coeff_ms, Pace, GLIDE_MS};
use cadence_dsp::tempo::Bpm;
use cadence_id::{LaneId, RackId};
use cadence_playback::link::{Meters, StereoLevel};
use cadence_playback::score::Score;
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::mixer::{Duck, Rack, Strip, StripRef, MAX_RACKS};
use channel::{feeds, Channel, Frames, Pass, Placed};
use ducking::Ducking;
use insert::{Insert, Moment};
use modulation::Strike;
use std::num::NonZeroUsize;
use value::Reading;

/// Where a run being mixed stands on the transport: where the transport is at the
/// run's first frame, which whatever keeps time follows, and where it reads the lanes
/// and at what pace. What moves by itself is the lanes and the modulators.
#[derive(Clone, Copy, Debug)]
pub struct Playhead {
    /// In steps.
    position: f64,
    /// Where lanes are evaluated for this run's targets.
    lanes: LanePos,
    /// Where lanes stood at frame 0 of a fresh ramped interval.
    start_lanes: Option<LanePos>,
    /// How lane- and modulator-driven controls move toward their targets.
    pace: Pace,
    bpm: Bpm,
    /// Whether what moves by itself is read on the run's first frame.
    reads: bool,
}

impl Playhead {
    /// The transport at `position`, in steps, and at `bpm`, with what moves by itself
    /// read there and gliding over [`GLIDE_MS`].
    pub const fn reading(position: f64, bpm: Bpm) -> Self {
        Self {
            position,
            lanes: LanePos::At(position),
            start_lanes: None,
            pace: Pace::Glide,
            bpm,
            reads: true,
        }
    }

    /// The transport at `position`, ramping straight across `span` frames within `step`
    /// from `start_frac` to `end_frac` (both in `0.0..=1.0`).
    pub(crate) const fn ramping(
        position: f64,
        step: u64,
        start_frac: f32,
        end_frac: f32,
        span: NonZeroUsize,
        bpm: Bpm,
    ) -> Self {
        Self {
            position,
            lanes: LanePos::WithinStep {
                step,
                frac: end_frac,
            },
            start_lanes: Some(LanePos::WithinStep {
                step,
                frac: start_frac,
            }),
            pace: Pace::Ramp(span),
            bpm,
            reads: true,
        }
    }

    /// The transport since moved to `position` and `bpm`, with what moves by itself
    /// still targeting where it was.
    #[must_use]
    pub const fn moved(self, position: f64, bpm: Bpm) -> Self {
        Self {
            position,
            start_lanes: None,
            bpm,
            reads: false,
            ..self
        }
    }

    /// Where what the lanes move is read, in steps.
    pub const fn lanes(self) -> f64 {
        match self.lanes {
            LanePos::At(position) => position,
            LanePos::WithinStep { step, frac } => step as f64 + frac as f64,
        }
    }

    /// Where lanes are evaluated for this run.
    pub(crate) const fn lane_pos(self) -> LanePos {
        self.lanes
    }

    /// The target lane position of an active ramp interval, or `None` when gliding.
    pub(crate) const fn ramp_end(self) -> Option<LanePos> {
        match self.pace {
            Pace::Ramp(_) => Some(self.lanes),
            Pace::Glide => None,
        }
    }
}

/// A run of frames mixed at once: a block's worth at most, and cut where a note a
/// modulator waits for falls due, so that the modulator hears the note on its frame.
/// A run lasts at least a frame, and can be cut shorter and never made longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run(NonZeroUsize);

impl Run {
    /// A block's worth.
    const WHOLE: Self = match NonZeroUsize::new(AUDIO_SUB_BLOCK_FRAMES) {
        Some(frames) => Self(frames),
        None => panic!("a block holds frames"),
    };

    /// How many frames it lasts.
    pub const fn frames(self) -> NonZeroUsize {
        self.0
    }

    /// The run cut to `frames` frames, when it is longer.
    #[must_use]
    pub fn at_most(self, frames: NonZeroUsize) -> Self {
        Self(self.0.min(frames))
    }
}

/// The mixing of one sound.
pub struct Mixing {
    /// The strips in the order they are mixed, each before everything it feeds; the
    /// master is the last.
    channels: Box<[Channel]>,
    /// For each rack, the strips its sound passes through, its own among them: a bit
    /// each by its place.
    reaches: Box<[u32]>,
    /// The place of the strip each rack's voices play into, by the rack's slot.
    played_into: [Option<u8>; MAX_RACKS],
    ducking: Ducking,
    /// The block being mixed, between a strip's fader and where it goes.
    sound: Box<Frames>,
    glide: f32,
    latency: usize,
    /// Accumulated master stereo peak amplitude since the last [`Self::take_meters`].
    master_peak: [f32; 2],
}

impl Mixing {
    /// The mixing of `sound` at `sample_rate`, silent, with everything at rest.
    pub fn new(sound: &Sound, sample_rate: f64) -> Self {
        let mixer = sound.mixer();
        let heard = sound.heard();
        let racks = mixer.order();
        let racks = racks.iter().filter_map(|&id| mixer.rack(id));
        let racks: Vec<_> = racks.collect();
        let master = racks.len();
        let place = |strip: StripRef| match strip {
            StripRef::Master => Some(master),
            StripRef::Rack(id) => racks.iter().position(|rack| rack.id() == id),
        };
        let chain = |strip: &Strip| Insert::chain(sound, strip, sample_rate);
        let chains: Vec<Box<[Insert]>> = racks.iter().map(|rack| chain(rack.strip())).collect();
        let master_chain = chain(mixer.master());

        // Sound reaches a strip as late as the latest of what feeds it, and leaves
        // it later by what its own chain takes. Every strip is fed only by strips
        // before it, and the master by any, so one pass settles each before it is
        // read.
        let latency = |chain: &[Insert]| chain.iter().map(Insert::latency).sum::<usize>();
        let mut arrives = vec![0_usize; master + 1];
        let mut leaves = vec![0_usize; master + 1];
        for (at, (rack, chain)) in racks.iter().zip(&chains).enumerate() {
            let (Some(&arrive), Some(leave)) = (arrives.get(at), leaves.get_mut(at)) else {
                continue;
            };
            *leave = arrive + latency(chain);
            let left = *leave;
            for to in feeds(rack).filter_map(place) {
                if let Some(arrive) = arrives.get_mut(to) {
                    *arrive = (*arrive).max(left);
                }
            }
        }
        if let (Some(&arrive), Some(leave)) = (arrives.last(), leaves.last_mut()) {
            *leave = arrive + latency(&master_chain);
        }

        let placed = |at, chain| Placed {
            at,
            chain,
            arrives: &arrives,
            leaves: &leaves,
        };
        let rack = |(at, (rack, chain))| {
            Channel::rack(sound, rack, heard, place, placed(at, chain), sample_rate)
        };
        let racks_placed = racks.iter().copied().zip(chains).enumerate();
        let mut channels: Vec<Channel> = racks_placed.map(rack).collect();
        let master_placed = placed(master, master_chain);
        channels.push(Channel::master(
            sound,
            heard.master(),
            master_placed,
            sample_rate,
        ));
        // Everything reaches the master, which is last.
        let reaches = |from: &&Rack| {
            let reached = |to: &&Rack| mixer.reaches(from.id(), to.id());
            let strips = racks.iter().enumerate().filter(|(_, to)| reached(to));
            strips.fold(1 << racks.len(), |all, (at, _)| all | 1 << at)
        };
        let reaches: Vec<u32> = racks.iter().map(reaches).collect();

        let mut played_into = [None; MAX_RACKS];
        for (at, channel) in channels.iter().enumerate() {
            let slot = channel
                .slot()
                .and_then(|slot| played_into.get_mut(slot.index()));
            if let Some(slot) = slot {
                *slot = u8::try_from(at).ok();
            }
        }
        let pressed = |duck: &Duck| {
            let strip = place(duck.target())?;
            let leaves = *leaves.get(strip)?;
            Some((strip, u32::try_from(leaves).unwrap_or(u32::MAX)))
        };
        let ducking = Ducking::new(mixer.ducks(), channels.len(), sample_rate, pressed);
        Self {
            latency: leaves.last().copied().unwrap_or(0),
            channels: channels.into_boxed_slice(),
            reaches: reaches.into_boxed_slice(),
            played_into,
            ducking,
            sound: Box::new([[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]),
            glide: one_pole_coeff_ms(GLIDE_MS, sample_rate) as f32,
            master_peak: [0.0; 2],
        }
    }

    /// How many frames late what is heard is, against the notes that made it. An
    /// effect that looks ahead holds its sound back, and everything beside it waits
    /// so as to stay in time with it.
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// Carries ringing effect kernels, smooth strip levels, mute/solo fades, matching
    /// alignment buffers, modulators and ducks from `previous` into `self` with zero heap
    /// operations.
    ///
    /// Replaced silent kernels and buffers are swapped back into `previous` so the caller
    /// drops `previous` off the audio thread.
    pub fn inherit_from(&mut self, previous: &mut Self) {
        for channel in self.channels.iter_mut() {
            let strip = channel.strip();
            if let Some(prev) = previous
                .channels
                .iter_mut()
                .find(|prev| prev.strip() == strip)
            {
                channel.inherit_from(prev);
            }
        }
        self.ducking.inherit_from(&previous.ducking);
    }

    /// Resets accumulated per-strip and master peak meters.
    pub fn clear_meters(&mut self) {
        for channel in self.channels.iter_mut() {
            channel.clear_peak();
        }
        self.master_peak = [0.0; 2];
    }

    /// Takes a zero-allocation snapshot of the stereo peak levels accumulated since the
    /// last [`Self::clear_meters`] or [`Self::take_meters`] and resets all peaks to zero.
    ///
    /// Rack strip meters measure the stereo post-fader, post-pan, post-mute/solo signal
    /// leaving each strip (falling back to carried send output when a strip's main output
    /// is closed while a send feeds a soloed destination). The master meter measures the
    /// final output leaving [`Self::render`], including previewed audio. Peaks below
    /// [`cadence_dsp::fade::TAIL_SILENCE_FLOOR`] snap to exact `+0.0`.
    pub fn take_meters(&mut self) -> Meters {
        let mut meters = Meters::SILENT;
        meters.set_master(StereoLevel::from_stereo(self.master_peak));
        self.master_peak = [0.0; 2];
        for channel in self.channels.iter_mut() {
            let peak = channel.take_peak();
            if let StripRef::Rack(id) = channel.strip() {
                meters.set_rack(id, StereoLevel::from_stereo(peak));
            }
        }
        meters
    }

    /// Tells the mixing a note has been struck on the rack in `rack`, on `lane` when
    /// it was written on one, held for `gate` frames (`None` for a key held by hand until
    /// [`Self::released`]). Ducks under the lane press their strip, and modulators that
    /// listen for the lane, or for any note that sounds through their strip, start: each
    /// when the note's sound reaches what it moves.
    pub fn struck(&mut self, rack: Slot, lane: Option<LaneId>, gate: Option<u32>) {
        if let (Some(lane), true) = (lane, self.ducking.hears_notes()) {
            self.ducking.strike(lane);
        }
        let from = self.played_into.get(rack.index()).copied().flatten();
        let reached = from.and_then(|from| self.reaches.get(usize::from(from)));
        let reached = reached.copied().unwrap_or(0);
        for (at, channel) in self.channels.iter_mut().enumerate() {
            if channel.hears_notes() {
                channel.strike(Strike {
                    lane,
                    through: reached & (1 << at) != 0,
                    gate,
                });
            }
        }
    }

    /// Bitmask of strips (`1 << at`) reached by `rack`'s instrument.
    fn reached_by(&self, rack: Slot) -> u32 {
        let from = self.played_into.get(rack.index()).copied().flatten();
        from.and_then(|from| self.reaches.get(usize::from(from)))
            .copied()
            .unwrap_or(0)
    }

    /// Bitmask of strips (`1 << at`) still reached by any rack with held hand keys.
    fn held_strips(&self, sound: &Sound, has_keys: impl Fn(RackId) -> bool) -> u32 {
        let mut mask = 0_u32;
        for rack in sound.mixer().racks() {
            if !has_keys(rack.id()) {
                continue;
            }
            if let Some(slot) = sound.slot_of(rack.id()) {
                mask |= self.reached_by(slot);
            }
        }
        mask
    }

    /// Tells the mixing that all hand-held keys on `rack` have been released, releasing
    /// hand-held envelope modulators only on strips reached by `rack` that no other rack
    /// with held hand keys still reaches.
    pub fn released(&mut self, rack: Slot, sound: &Sound, has_keys: impl Fn(RackId) -> bool) {
        let reached = self.reached_by(rack);
        let still_held = self.held_strips(sound, has_keys);
        let to_release = reached & !still_held;
        if to_release == 0 {
            return;
        }
        for (at, channel) in self.channels.iter_mut().enumerate() {
            let Some(bit) = u32::try_from(at)
                .ok()
                .and_then(|shift| 1_u32.checked_shl(shift))
            else {
                break;
            };
            if channel.hears_notes() && to_release & bit != 0 {
                channel.release(true);
            }
        }
    }

    /// Immediately releases hand-held envelope modulators (and cancels queued hand
    /// strikes) on any strip no rack with held hand keys reaches anymore, such as after a
    /// live score swap removes or re-routes a held rack.
    pub fn release_unheld(&mut self, sound: &Sound, has_keys: impl Fn(RackId) -> bool) {
        let still_held = self.held_strips(sound, has_keys);
        for (at, channel) in self.channels.iter_mut().enumerate() {
            let Some(bit) = u32::try_from(at)
                .ok()
                .and_then(|shift| 1_u32.checked_shl(shift))
            else {
                break;
            };
            if channel.hears_notes() && still_held & bit == 0 {
                channel.release_immediate();
            }
        }
    }

    /// Immediately releases every hand-held envelope modulator on every strip and cancels
    /// any queued hand-held strikes waiting on lookahead latency.
    pub fn release_all(&mut self) {
        for channel in self.channels.iter_mut() {
            if channel.hears_notes() {
                channel.release_immediate();
            }
        }
    }

    /// The longest run that can be mixed next: a block's worth, cut where a note a
    /// modulator is waiting for falls due.
    pub fn run(&self) -> Run {
        let channels = self.channels.iter();
        Run(channels.fold(Run::WHOLE.0, |most, channel| {
            channel.frames_before_due(most)
        }))
    }

    /// Mixes a run into the first of the frames of `out`: what `voices` played over
    /// it, with the lanes of the score's sound read and whatever keeps time following
    /// the transport as `at` says.
    ///
    /// `score` is the one whose sound this mixing was made for. What was tried out
    /// apart from the song is heard beside what leaves the master, not through it.
    pub fn render(
        &mut self,
        score: &Score,
        at: Playhead,
        run: Run,
        voices: &Block,
        out: &mut Frames,
    ) {
        let frames = run.frames().get();
        let Some(out) = out.get_mut(..frames) else {
            return;
        };
        let pass = Pass {
            moment: Moment {
                reading: Reading {
                    sound: score.sound(),
                    lanes: at.lanes.for_score(score),
                },
                position: at.position,
                bpm: at.bpm,
            },
            start_lanes: at.start_lanes.map(|lanes| lanes.for_score(score)),
            pace: at.pace,
            voices,
            frames,
            glide: self.glide,
            reads: at.reads,
        };
        let pressed = self.ducking.run(frames);
        for at in 0..self.channels.len() {
            let (upto, onward) = self.channels.split_at_mut(at + 1);
            let Some(channel) = upto.last_mut() else {
                continue;
            };
            let sounding = channel.mix(&pass, pressed.of(at), &mut self.sound);
            if onward.is_empty() {
                channel.leave(&pass, sounding, &self.sound, out);
            } else if sounding {
                channel.pass_on(&pass, &self.sound, onward, at + 1);
            }
        }
        if let Some(tried) = voices.previewed().and_then(|tried| tried.get(..frames)) {
            for (out, tried) in out.iter_mut().zip(tried) {
                let [left, right] = sanitize_frame(*tried);
                *out = sanitize_frame([out[0] + left, out[1] + right]);
            }
        }
        let mut master = self.master_peak;
        for &[left, right] in out.iter() {
            master[0] = master[0].max(left.abs());
            master[1] = master[1].max(right.abs());
        }
        self.master_peak = master;
    }
}
