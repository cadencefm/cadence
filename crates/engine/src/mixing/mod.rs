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

use crate::voices::Block;
use cadence_dsp::finite::sanitize_frame;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::one_pole_coeff_ms;
use cadence_dsp::tempo::Bpm;
use cadence_id::LaneId;
use cadence_playback::score::Score;
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::mixer::{Duck, Rack, StripRef, MAX_RACKS};
use channel::{Channel, Frames, Pass};
use ducking::Ducking;
use insert::Moment;
use modulation::Strike;
use value::Reading;

/// The time over which a fader, a pan or a send closes most of the way to where it is
/// sent, so that no change of level is heard as a click.
const GLIDE_MS: f32 = 10.0;

/// Where the transport is for a block being mixed.
#[derive(Clone, Copy, Debug)]
pub struct Transport {
    /// Where it is at the block's first frame, in steps. Whatever keeps time with
    /// the transport follows it from there.
    pub position: f64,
    /// Where what the lanes move is read, in steps.
    pub lanes: f64,
    pub bpm: Bpm,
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
    /// Whether nothing has been mixed yet.
    fresh: bool,
}

impl Mixing {
    /// The mixing of `sound` at `sample_rate`, silent, with everything at rest.
    pub fn new(sound: &Sound, sample_rate: f64) -> Self {
        let mixer = sound.mixer();
        let heard = sound.heard();
        let racks = mixer.order();
        let racks = racks.iter().filter_map(|&id| mixer.rack(id));
        let racks: Vec<_> = racks.collect();
        let place = |strip: StripRef| match strip {
            StripRef::Master => Some(racks.len()),
            StripRef::Rack(id) => racks.iter().position(|rack| rack.id() == id),
        };
        let rack = |rack| Channel::rack(sound, rack, heard, place, sample_rate);
        let mut channels: Vec<Channel> = racks.iter().copied().map(rack).collect();
        channels.push(Channel::master(sound, heard.master(), sample_rate));

        // Sound reaches a strip as late as the latest of what feeds it, and leaves
        // it later by what its own chain takes. Every strip is fed only by strips
        // before it, so one pass settles each before it is read.
        let mut arrives = vec![0_usize; channels.len()];
        let mut leaves = vec![0_usize; channels.len()];
        for (at, channel) in channels.iter().enumerate() {
            leaves[at] = arrives[at] + channel.latency();
            for to in channel.feeds() {
                arrives[to] = arrives[to].max(leaves[at]);
            }
        }
        for (at, channel) in channels.iter_mut().enumerate() {
            channel.align(at, &arrives, leaves[at]);
        }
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
            Some((strip, u32::try_from(leaves[strip]).unwrap_or(u32::MAX)))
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
            fresh: true,
        }
    }

    /// How many frames late what is heard is, against the notes that made it. An
    /// effect that looks ahead holds its sound back, and everything beside it waits
    /// so as to stay in time with it.
    pub const fn latency(&self) -> usize {
        self.latency
    }

    /// Tells the mixing a note has been struck on the rack in `rack`, on `lane` when
    /// it was written on one, to be held for `gate` frames. Ducks under the lane
    /// press their strip, and modulators that listen for the lane, or for any note
    /// that sounds through their strip, start: each when the note's sound reaches
    /// what it moves.
    pub fn struck(&mut self, rack: Slot, lane: Option<LaneId>, gate: u32) {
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

    /// How many frames can be mixed, `most` at most, before a note a modulator is
    /// waiting for falls due within them. Mixed in blocks cut there, a modulator
    /// hears each note on the frame its sound reaches what the modulator moves;
    /// one that falls due within a block is heard from the block's first frame.
    pub fn frames_before_due(&self, most: usize) -> usize {
        let most = u32::try_from(most).unwrap_or(u32::MAX);
        let channels = self.channels.iter();
        let due = channels.fold(most, |most, channel| channel.frames_before_due(most));
        due as usize
    }

    /// Mixes one block of up to [`AUDIO_SUB_BLOCK_FRAMES`] frames into `out`: what
    /// `voices` played, with the lanes of the score's sound read and whatever keeps
    /// time following the transport as `at` says.
    ///
    /// `score` is the one whose sound this mixing was made for. What was tried out
    /// apart from the song is heard beside what leaves the master, not through it.
    pub fn render(&mut self, score: &Score, at: Transport, voices: &Block, out: &mut [[f32; 2]]) {
        let frames = out.len().min(AUDIO_SUB_BLOCK_FRAMES);
        let Some(out) = out.get_mut(..frames).filter(|out| !out.is_empty()) else {
            return;
        };
        let pass = Pass {
            moment: Moment {
                reading: Reading {
                    sound: score.sound(),
                    lanes: score.lanes_at(at.lanes),
                },
                position: at.position,
                bpm: at.bpm,
            },
            voices,
            frames,
            glide: self.glide,
            fresh: std::mem::take(&mut self.fresh),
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
                out[0] += left;
                out[1] += right;
            }
        }
    }
}
