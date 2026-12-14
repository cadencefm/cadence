//! The racks of a song: one kind of rack, the master as the strip in front
//! of the output, and one rule for routing.
//!
//! A rack is an optional instrument, then a strip. What feeds it is routing:
//! lanes playing notes or audio into it, other racks' outputs, other racks'
//! sends. "Bus", "return" and "audio track" are things said about a rack
//! from what feeds it. None is a kind a rack is made as, so no rule asks
//! which kind a rack is.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RackId(u64);

/// What every rack ends in, and all that the master is: inserts, then a
/// fader and a pan. It has nowhere to send its sound and nothing to play,
/// because it has no fields to say so with.
///
/// A rack has an output and the master has a strip:
///
/// ```
/// use cadence_sound::{Mixer, Output};
/// let mut mixer = Mixer::default();
/// let bass = mixer.add("Bass", None);
/// assert_eq!(mixer.rack(bass).unwrap().output(), Output::Master);
/// assert_eq!(mixer.master().gain(), 1.0);
/// ```
///
/// The master has no output to ask for:
///
/// ```compile_fail
/// use cadence_sound::Mixer;
/// let mixer = Mixer::default();
/// mixer.master().output();
/// ```
///
/// and nothing can be sent to it as if it were a rack, or routed out of it:
///
/// ```compile_fail
/// use cadence_sound::{Mixer, Output};
/// let mut mixer = Mixer::default();
/// let bass = mixer.add("Bass", None);
/// mixer.send(bass, Output::Master, 0.5);
/// ```
///
/// A rack is made by its mixer and by nothing else:
///
/// ```compile_fail
/// use cadence_sound::RackId;
/// let forged = RackId(7);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub name: String,
    pub inserts: Vec<Insert>,
    gain: f32,
    pan: f32,
}

impl Strip {
    fn named(name: &str) -> Self {
        Self {
            name: name.into(),
            inserts: Vec::new(),
            gain: 1.0,
            pan: 0.0,
        }
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }

    pub fn pan(&self) -> f32 {
        self.pan
    }
}

/// Stand-in for an effect in a strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Insert;

/// Stand-in for what a rack plays notes with: its zones of modules.
#[derive(Clone, Debug, PartialEq)]
pub struct Instrument;

/// Where a rack's sound goes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Master,
    Rack(RackId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rack {
    id: RackId,
    strip: Strip,
    instrument: Option<Instrument>,
    output: Output,
    /// Each rack this one also feeds, and how much.
    sends: Vec<(RackId, f32)>,
}

impl Rack {
    pub fn id(&self) -> RackId {
        self.id
    }

    pub fn strip(&self) -> &Strip {
        &self.strip
    }

    pub fn instrument(&self) -> Option<&Instrument> {
        self.instrument.as_ref()
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// Every rack this one feeds, by its output or by a send.
    fn feeds(&self) -> impl Iterator<Item = RackId> + '_ {
        let output = match self.output {
            Output::Rack(to) => Some(to),
            Output::Master => None,
        };
        output
            .into_iter()
            .chain(self.sends.iter().map(|&(to, _)| to))
    }
}

/// What a lane plays into a rack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plays {
    Notes,
    Audio,
}

/// What feeds a rack. The Mixer lens words a strip from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FedBy {
    pub instrument: bool,
    /// How many racks send their output here: it is a bus to them.
    pub outputs: usize,
    /// How many racks send a share here: it is a return to them.
    pub sends: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NoSuchRack,
    /// The sound would come back round to where it started.
    Loop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mixer {
    racks: Vec<Rack>,
    master: Strip,
    next: u64,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            racks: Vec::new(),
            master: Strip::named("Master"),
            next: 1,
        }
    }
}

impl Mixer {
    pub fn master(&self) -> &Strip {
        &self.master
    }

    pub fn racks(&self) -> &[Rack] {
        &self.racks
    }

    pub fn rack(&self, id: RackId) -> Option<&Rack> {
        self.racks.iter().find(|rack| rack.id == id)
    }

    fn rack_mut(&mut self, id: RackId) -> Result<&mut Rack, Refused> {
        self.racks
            .iter_mut()
            .find(|rack| rack.id == id)
            .ok_or(Refused::NoSuchRack)
    }

    /// A new rack, feeding the master. With an instrument it plays notes;
    /// without one it sounds whatever arrives.
    pub fn add(&mut self, name: &str, instrument: Option<Instrument>) -> RackId {
        let id = RackId(self.next);
        self.next += 1;
        self.racks.push(Rack {
            id,
            strip: Strip::named(name),
            instrument,
            output: Output::Master,
            sends: Vec::new(),
        });
        id
    }

    /// Whether sound leaving `from` passes through `to`.
    pub fn reaches(&self, from: RackId, to: RackId) -> bool {
        let mut seen = BTreeSet::new();
        let mut ahead = vec![from];
        while let Some(at) = ahead.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                ahead.extend(self.rack(at).into_iter().flat_map(Rack::feeds));
            }
        }
        false
    }

    /// The one rule: nothing may feed what feeds it.
    fn may_feed(&self, from: RackId, to: RackId) -> Result<(), Refused> {
        if self.rack(from).is_none() || self.rack(to).is_none() {
            Err(Refused::NoSuchRack)
        } else if self.reaches(to, from) {
            Err(Refused::Loop)
        } else {
            Ok(())
        }
    }

    /// Everywhere `from` may send its sound, by output or by send: the
    /// racks it would not come back round from. What a lens offers.
    pub fn may_feed_any(&self, from: RackId) -> Vec<RackId> {
        self.racks
            .iter()
            .map(Rack::id)
            .filter(|&to| self.may_feed(from, to).is_ok())
            .collect()
    }

    pub fn set_output(&mut self, rack: RackId, output: Output) -> Result<(), Refused> {
        if let Output::Rack(to) = output {
            self.may_feed(rack, to)?;
        }
        self.rack_mut(rack)?.output = output;
        Ok(())
    }

    /// Sends a share of `from` to `to`, at `level`.
    pub fn send(&mut self, from: RackId, to: RackId, level: f32) -> Result<(), Refused> {
        self.may_feed(from, to)?;
        let sends = &mut self.rack_mut(from)?.sends;
        match sends.iter_mut().find(|(target, _)| *target == to) {
            Some(send) => send.1 = level,
            None => sends.push((to, level)),
        }
        Ok(())
    }

    /// Takes a rack out. What fed it by output now goes where it went, and
    /// sends to it end.
    pub fn remove(&mut self, id: RackId) -> Result<Rack, Refused> {
        let at = self
            .racks
            .iter()
            .position(|rack| rack.id == id)
            .ok_or(Refused::NoSuchRack)?;
        let removed = self.racks.remove(at);
        for rack in &mut self.racks {
            if rack.output == Output::Rack(id) {
                rack.output = removed.output;
            }
            rack.sends.retain(|&(to, _)| to != id);
        }
        Ok(removed)
    }

    pub fn fed_by(&self, id: RackId) -> Option<FedBy> {
        let rack = self.rack(id)?;
        let others = || self.racks.iter().filter(move |other| other.id != id);
        Some(FedBy {
            instrument: rack.instrument.is_some(),
            outputs: others()
                .filter(|other| other.output == Output::Rack(id))
                .count(),
            sends: others()
                .filter(|other| other.sends.iter().any(|&(to, _)| to == id))
                .count(),
        })
    }

    /// The racks whose output is `output`: a bus's members, drawn beside it.
    pub fn members(&self, output: Output) -> Vec<RackId> {
        self.racks
            .iter()
            .filter(|rack| rack.output == output)
            .map(Rack::id)
            .collect()
    }

    /// The racks that take a send from anyone. Every strip shows a send for
    /// each of them.
    pub fn send_columns(&self) -> Vec<RackId> {
        self.racks
            .iter()
            .map(Rack::id)
            .filter(|&id| self.fed_by(id).is_some_and(|fed| fed.sends > 0))
            .collect()
    }

    /// Whether a lane may play this into a rack. Audio needs nothing of the
    /// rack; notes need an instrument to play them.
    pub fn takes(&self, rack: RackId, plays: Plays) -> bool {
        self.rack(rack).is_some_and(|rack| match plays {
            Plays::Audio => true,
            Plays::Notes => rack.instrument.is_some(),
        })
    }

    /// The order to sound the racks in: each after everything that feeds it.
    /// The master, which everything reaches, comes after them all.
    pub fn order(&self) -> Vec<RackId> {
        let mut order: Vec<RackId> = Vec::with_capacity(self.racks.len());
        while order.len() < self.racks.len() {
            for rack in &self.racks {
                let waiting = self.racks.iter().any(|other| {
                    !order.contains(&other.id) && other.feeds().any(|to| to == rack.id)
                });
                if !waiting && !order.contains(&rack.id) {
                    order.push(rack.id);
                }
            }
        }
        order
    }

    /// The racks heard when these are soloed: each one, what feeds it, and
    /// what it passes through on its way out.
    pub fn heard_with(&self, soloed: &[RackId]) -> Vec<RackId> {
        self.racks
            .iter()
            .map(Rack::id)
            .filter(|&id| {
                soloed
                    .iter()
                    .any(|&solo| self.reaches(id, solo) || self.reaches(solo, id))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two drums in a drum bus, a bass, and a reverb they send to.
    fn song() -> (Mixer, [RackId; 5]) {
        let mut mixer = Mixer::default();
        let kick = mixer.add("Kick", Some(Instrument));
        let snare = mixer.add("Snare", Some(Instrument));
        let bass = mixer.add("Bass", Some(Instrument));
        let drums = mixer.add("Drums", None);
        let verb = mixer.add("Verb", None);
        mixer.set_output(kick, Output::Rack(drums)).unwrap();
        mixer.set_output(snare, Output::Rack(drums)).unwrap();
        mixer.send(snare, verb, 0.3).unwrap();
        mixer.send(bass, verb, 0.1).unwrap();
        (mixer, [kick, snare, bass, drums, verb])
    }

    #[test]
    fn what_a_rack_is_called_follows_from_what_feeds_it() {
        let (mut mixer, [kick, _, _, drums, verb]) = song();
        let fed = |mixer: &Mixer, id| mixer.fed_by(id).unwrap();
        assert_eq!(
            fed(&mixer, kick),
            FedBy {
                instrument: true,
                outputs: 0,
                sends: 0
            }
        );
        assert_eq!(
            fed(&mixer, drums),
            FedBy {
                instrument: false,
                outputs: 2,
                sends: 0
            }
        );
        assert_eq!(
            fed(&mixer, verb),
            FedBy {
                instrument: false,
                outputs: 0,
                sends: 2
            }
        );

        // A bus takes sends without becoming another kind of rack.
        let parallel = mixer.add("Crush", None);
        mixer.send(drums, parallel, 0.5).unwrap();
        mixer.send(kick, drums, 0.2).unwrap();
        assert_eq!(
            fed(&mixer, parallel),
            FedBy {
                instrument: false,
                outputs: 0,
                sends: 1
            }
        );
        assert_eq!(
            fed(&mixer, drums),
            FedBy {
                instrument: false,
                outputs: 2,
                sends: 1
            }
        );
    }

    #[test]
    fn nothing_may_feed_what_feeds_it_by_output_or_by_send() {
        let (mut mixer, [kick, snare, _, drums, verb]) = song();
        // Round by outputs, round by a send, and round by one of each.
        assert_eq!(
            mixer.set_output(drums, Output::Rack(kick)),
            Err(Refused::Loop)
        );
        assert_eq!(mixer.send(verb, snare, 0.2), Err(Refused::Loop));
        assert_eq!(
            mixer.set_output(verb, Output::Rack(snare)),
            Err(Refused::Loop)
        );
        assert_eq!(mixer.send(drums, drums, 0.2), Err(Refused::Loop));
        // What is offered is what is accepted.
        for from in [kick, snare, drums, verb] {
            for to in mixer.racks().iter().map(Rack::id).collect::<Vec<_>>() {
                let offered = mixer.may_feed_any(from).contains(&to);
                assert_eq!(
                    mixer.clone().set_output(from, Output::Rack(to)).is_ok(),
                    offered
                );
                assert_eq!(mixer.clone().send(from, to, 0.1).is_ok(), offered);
            }
        }
    }

    #[test]
    fn a_rack_that_takes_sends_may_feed_a_bus() {
        let (mut mixer, [_, snare, _, drums, verb]) = song();
        // The drums' reverb through the drum bus and whatever sits on it.
        assert_eq!(mixer.set_output(verb, Output::Rack(drums)), Ok(()));
        assert!(mixer.reaches(snare, drums) && mixer.reaches(verb, drums));
        let order = mixer.order();
        let place = |id| order.iter().position(|&at| at == id).unwrap();
        assert!(place(snare) < place(verb) && place(verb) < place(drums));
    }

    #[test]
    fn a_lane_plays_audio_into_any_rack_and_notes_into_one_with_an_instrument() {
        let (mixer, [kick, _, _, drums, _]) = song();
        assert!(mixer.takes(kick, Plays::Notes) && mixer.takes(kick, Plays::Audio));
        assert!(mixer.takes(drums, Plays::Audio) && !mixer.takes(drums, Plays::Notes));
    }

    #[test]
    fn a_strip_shows_a_send_for_each_rack_that_takes_one() {
        let (mut mixer, [kick, _, _, drums, verb]) = song();
        assert_eq!(mixer.send_columns(), vec![verb]);
        let echo = mixer.add("Echo", None);
        assert_eq!(mixer.send_columns(), vec![verb]);
        mixer.send(kick, echo, 0.25).unwrap();
        assert_eq!(mixer.send_columns(), vec![verb, echo]);
        assert_eq!(mixer.members(Output::Rack(drums)).len(), 2);
    }

    #[test]
    fn removing_a_bus_sends_its_members_where_it_went() {
        let (mut mixer, [kick, snare, bass, drums, verb]) = song();
        let stem = mixer.add("Stem", None);
        mixer.set_output(drums, Output::Rack(stem)).unwrap();
        mixer.remove(drums).unwrap();
        assert_eq!(mixer.rack(kick).unwrap().output(), Output::Rack(stem));
        mixer.remove(verb).unwrap();
        assert!(mixer.send_columns().is_empty());
        assert_eq!(mixer.members(Output::Master), vec![bass, stem]);
        assert_eq!(mixer.members(Output::Rack(stem)), vec![kick, snare]);
    }

    #[test]
    fn a_solo_keeps_what_feeds_it_and_what_it_passes_through() {
        let (mixer, [kick, snare, bass, drums, verb]) = song();
        assert_eq!(mixer.heard_with(&[snare]), vec![snare, drums, verb]);
        assert_eq!(mixer.heard_with(&[drums]), vec![kick, snare, drums]);
        assert_eq!(mixer.heard_with(&[bass]), vec![bass, verb]);
    }
}
