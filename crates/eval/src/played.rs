//! What a lane sounds at a step of the song.
//!
//! A lane plays an item, or a node launched over what is written for it. An item plays
//! its node, or its own notes where it has some for the step. The lane and the item then
//! play those notes with their voice: a transposition, which adds, and a dynamic, which
//! multiplies. Last comes the feel, which plays every second step of the song late: the
//! item's, else the lane's, else the conductor's, and none for a chain that swings
//! itself.

use crate::driven::Moment;
use crate::notes::{struck, Sounding};
use crate::stream::{swung, Timed};
use crate::walk::{Unread, Walk, Whose};
use cadence_id::{ItemId, NodeId, RackId};
use cadence_model::arrangement::context::VoiceParam;
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::param::ContextParam;
use cadence_model::controls::hold;
use cadence_model::material::node::Body;
use cadence_model::material::transform::Transform;
use cadence_model::measures;
use cadence_music::note::{Note, Offset};
use cadence_music::pitch::Pitch;
use cadence_notation::note::MidiNote;
use cadence_playback::score::{Lock, Sounded};
use cadence_sound::control::Control;

/// A dynamic this near to one leaves notes as hard as they were written.
const EVEN: f32 = 1e-6;

/// A note as a lane sounds it at a step of the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub offset: Offset,
    pub tones: Sounded,
    /// What it holds its rack's controls at, the innermost stage's first.
    pub locks: Vec<Lock>,
    /// The step of the node it was read at.
    pub node_step: i64,
    /// Whether it is one of an item's own notes for the step, played in the place of
    /// its node's.
    pub exception: bool,
}

/// Where a node and the song are when a lane reads the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub node_step: i64,
    pub song_step: u64,
}

/// One reading of what a lane plays.
#[derive(Clone, Copy)]
struct Reading<'a> {
    whose: Whose<'a>,
    node: NodeId,
    at: At,
    /// The item that plays the node, whose voice and feel are over the lane's.
    item: Option<ItemId>,
    /// The item's own notes for the step, played in the place of the node's.
    own: Option<&'a [Note]>,
}

impl<'a> Reading<'a> {
    /// What an item plays at a song step of a stretch it shows over. A silence plays
    /// nothing.
    fn of_item(shown: &Shown<'a>, song_step: u32) -> Option<Self> {
        let laid = shown.laid;
        let play = laid.item().play()?;
        let at = i64::from(song_step);
        let own = laid.step_at(at).and_then(|step| play.exceptions.at(step));
        Some(Self {
            whose: Whose::Item {
                laid,
                from: shown.from,
            },
            node: play.node,
            at: At {
                node_step: laid.node_time(at)?,
                song_step: u64::from(song_step),
            },
            item: Some(laid.item().id()),
            own,
        })
    }
}

/// A note with the lane's and the item's voice, and where it was read.
struct Voiced<'a> {
    note: Sounding<'a>,
    node_step: i64,
    exception: bool,
}

impl Timed for Voiced<'_> {
    fn offset(&self) -> Offset {
        self.note.offset
    }

    fn at(self, offset: Offset) -> Self {
        let note = self.note.at(offset);
        Self { note, ..self }
    }
}

impl<'a> Walk<'a> {
    /// The control of a rack a control stage names. None for a rack that plays no notes,
    /// and for a name that is no one control of the rack.
    fn named(&mut self, rack: RackId, stage: NodeId) -> Option<Control> {
        if let Some(&named) = self.named.get(&(rack, stage)) {
            return named;
        }
        let instrument = self.parts.mixer.instrument(rack);
        let name = match self.parts.nodes.get(stage).map(|node| node.body()) {
            Some(Body::Apply {
                transform: Transform::Control { target },
                ..
            }) => Some(target),
            _ => None,
        };
        let named = instrument
            .zip(name)
            .and_then(|(instrument, name)| instrument.note_control(name).ok());
        self.named.insert((rack, stage), named);
        named
    }

    /// The controls a note holds on a rack: each control stage it passed names one of
    /// the rack's, and the model's rule says which of them hold, the stage nearest
    /// whoever plays the note first.
    pub(crate) fn locks(&mut self, rack: RackId, note: &Sounding<'a>) -> Vec<Lock> {
        let mut held = Vec::new();
        let mut locks: Vec<Lock> = Vec::new();
        for &(stage, position) in note.locks.iter().rev() {
            let Some(control) = self.named(rack, stage) else {
                continue;
            };
            if hold(&mut held, control).is_ok() {
                locks.push(Lock::new(control, position));
            }
        }
        locks.reverse();
        locks
    }

    /// How late a lane plays a reading, were its step one that is played late.
    fn feel(&mut self, lane: &Lane, reading: &Reading<'a>) -> f64 {
        let At { song_step, .. } = reading.at;
        let Some(seat) = self.seat(reading.whose, song_step) else {
            return 0.0;
        };
        let scope = seat.place.scope;
        if !self.takes(reading.node, &scope).feel {
            return 0.0;
        }
        let moment = Moment::Step(song_step);
        let param = VoiceParam::Feel;
        let of_item = reading.item.map(|item| ContextParam::Item { item, param });
        let of_lane = ContextParam::Lane {
            lane: lane.id,
            param,
        };
        let mut own = of_item.into_iter().chain([of_lane]);
        let feel = own.find_map(|at| self.value(at.into(), moment));
        let feel = feel.unwrap_or_else(|| self.conducted_feel(&scope, moment));
        f64::from(measures::SWING.span().clamp(feel))
    }

    /// What the lane and then the item set of a voice at a reading, each that sets it.
    fn voice(&mut self, lane: &Lane, reading: &Reading<'a>, param: VoiceParam) -> Vec<f32> {
        let moment = Moment::Step(reading.at.song_step);
        let of_lane = ContextParam::Lane {
            lane: lane.id,
            param,
        };
        let of_item = reading.item.map(|item| ContextParam::Item { item, param });
        let set = [Some(of_lane), of_item].into_iter().flatten();
        set.filter_map(|at| self.value(at.into(), moment)).collect()
    }

    /// How many semitones the lane's and the item's voice move the notes of a reading.
    fn transposition(&mut self, lane: &Lane, reading: &Reading<'a>) -> i32 {
        let moved = self.voice(lane, reading, VoiceParam::Transpose);
        moved.iter().map(|by| by.round() as i32).sum()
    }

    /// The degree to write for a reading to sound `note`: the reading run backwards
    /// through the voice and then the harmony. None where nothing is read, and where
    /// no degree written there sounds the note.
    fn spelled(&mut self, lane: &Lane, reading: &Reading<'a>, note: MidiNote) -> Option<Pitch> {
        let seat = self.seat(reading.whose, reading.at.song_step)?;
        let (key, harmony) = (seat.place.scope.key(), seat.place.harmony);
        let transpose = self.transposition(lane, reading);
        let heard = Pitch::Degree(key.spell_under(note, transpose));
        let written = heard.shifted(harmony.saturating_neg());
        // Played again it has to come out as the note: a degree stops at either end.
        let played = key.transposed(written.shifted(harmony), transpose);
        (key.note(played) == note).then_some(written)
    }

    /// The notes of a reading with the lane's and the item's voice, before any feel.
    fn voiced(&mut self, lane: &Lane, reading: &Reading<'a>) -> Result<Vec<Voiced<'a>>, Unread> {
        let At {
            node_step,
            song_step,
        } = reading.at;
        let Some(seat) = self.seat(reading.whose, song_step) else {
            return Ok(Vec::new());
        };
        let notes = match reading.own {
            Some(notes) => struck(notes, reading.node, node_step, None, &seat.place),
            None => self.notes(reading.node, node_step, &seat)?,
        };
        let transpose = self.transposition(lane, reading);
        let dynamics = self.voice(lane, reading, VoiceParam::Dynamics);
        let dynamics: f32 = dynamics.iter().product();
        let voiced = notes.into_iter().map(|note| {
            let note = note.transposed(transpose);
            let even = (dynamics - 1.0).abs() <= EVEN;
            Voiced {
                note: if even { note } else { note.played_at(dynamics) },
                node_step,
                exception: reading.own.is_some(),
            }
        });
        Ok(voiced.collect())
    }

    /// What a lane sounds for a reading. Every second step of the song is played late
    /// by the feel, and what the reading before pushed past the end of its step sounds
    /// in this one.
    fn heard(
        &mut self,
        lane: &Lane,
        now: Reading<'a>,
        before: Option<Reading<'a>>,
    ) -> Result<Vec<Played>, Unread> {
        let late = |reading: &Reading<'a>| reading.at.song_step % 2 == 1;
        let notes = self.voiced(lane, &now)?;
        let (by, before) = if late(&now) {
            (self.feel(lane, &now), None)
        } else {
            let before = before.filter(late).map(|before| {
                let by = self.feel(lane, &before);
                (before, by)
            });
            let pushed = match before.filter(|(_, by)| *by > 0.0) {
                Some((before, by)) => Some((self.voiced(lane, &before)?, by)),
                None => None,
            };
            (0.0, pushed)
        };
        let heard = swung(late(&now), notes, by, before);
        let played = heard.into_iter().map(|voiced| Played {
            offset: voiced.note.offset,
            tones: voiced.note.sounded(),
            locks: self.locks(lane.rack, &voiced.note),
            node_step: voiced.node_step,
            exception: voiced.exception,
        });
        Ok(played.collect())
    }

    /// What an item sounds on its lane at a song step of a stretch it shows over. What
    /// the feel pushes past the end of a step sounds in the next, where the stretch
    /// reaches it.
    pub fn played(
        &mut self,
        lane: &Lane,
        shown: &Shown<'a>,
        song_step: u32,
    ) -> Result<Vec<Played>, Unread> {
        let Some(now) = Reading::of_item(shown, song_step) else {
            return Ok(Vec::new());
        };
        let reaches = song_step > shown.from;
        let before = reaches.then(|| Reading::of_item(shown, song_step - 1));
        self.heard(lane, now, before.flatten())
    }

    /// The degree to write at a song step of an item's node for the item to sound
    /// `note` there on its lane: what [`Walk::played`] reads, run backwards through the
    /// lane's and the item's transposition and the harmony the item follows. None for a
    /// silence, and where no degree written there sounds the note. Whether a note is
    /// written as a degree at all, or as the fixed note it is, is the writer's to say.
    pub fn written(
        &mut self,
        lane: &Lane,
        shown: &Shown<'a>,
        song_step: u32,
        note: MidiNote,
    ) -> Option<Pitch> {
        let reading = Reading::of_item(shown, song_step)?;
        self.spelled(lane, &reading, note)
    }

    /// What a node launched on a lane sounds, read at `now`. It is played where the
    /// song is, in whatever holds there, with the lane's voice and no item's. `before`
    /// is where the launch was a step earlier, when it was already playing.
    pub fn launched(
        &mut self,
        lane: &Lane,
        node: NodeId,
        now: At,
        before: Option<At>,
    ) -> Result<Vec<Played>, Unread> {
        let reading = |at| Reading {
            whose: Whose::Launch { node },
            node,
            at,
            item: None,
            own: None,
        };
        self.heard(lane, reading(now), before.map(reading))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{at, band, degree, fixed, heard, item, item_id, notes, stage, LANE, RACK};
    use crate::fixture::{curve, n};
    use cadence_model::address::Address;
    use cadence_model::arrangement::item::{self, Phase, Play};
    use cadence_model::arrangement::Edit as Arrange;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{ControlName, Transform};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_music::note::Velocity;
    use cadence_sound::filter_grooves::GrooveBank;

    fn pitch(played: &Played) -> u8 {
        played.tones.lead().pitch.get()
    }

    fn offsets(project: &Project, song_step: u32) -> Vec<i32> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let heard = heard(&mut walk, song_step);
        let hundredths = |played: &Played| (played.offset.get() * 100.0).round() as i32;
        heard.iter().map(hundredths).collect()
    }

    fn voice(lane: bool, param: VoiceParam, value: f32) -> Edit {
        let at = match lane {
            true => ContextParam::Lane { lane: LANE, param },
            false => ContextParam::Item {
                item: item_id(1),
                param,
            },
        };
        Edit::set(at.into(), value)
    }

    fn song_feel(value: f32) -> Edit {
        use cadence_model::arrangement::context::ConductorParam;
        Edit::set(Address::Song(ConductorParam::Feel), value)
    }

    /// The first four degrees, a step each.
    fn rising() -> (u64, cadence_model::material::node::Body) {
        let written = [1, 2, 3, 4].map(degree);
        let written: Vec<_> = (0..).zip(written).collect();
        (1, notes(4, &written))
    }

    #[test]
    fn an_item_reads_its_node_on_the_clock_it_names() {
        let read = |play: Play| {
            let project = band([rising()]).edited([item(1, play, 2, 4)]).unwrap();
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let heard = heard(&mut walk, 2);
            (pitch(&heard[0]), heard[0].node_step, heard[0].exception)
        };
        let on_the_song = Play::of(n(1));
        let from_its_start = Play {
            phase: Phase::Restart,
            ..Play::of(n(1))
        };
        let a_step_along = Play {
            offset: 1,
            ..from_its_start.clone()
        };
        assert_eq!(read(on_the_song), (64, 2, false));
        assert_eq!(read(from_its_start), (60, 0, false));
        assert_eq!(read(a_step_along), (62, 1, false));
    }

    #[test]
    fn a_lane_and_an_item_transpose_together_and_their_dynamics_multiply() {
        let edits = [
            item(1, Play::of(n(1)), 0, 4),
            voice(true, VoiceParam::Transpose, 2.0),
            voice(false, VoiceParam::Transpose, 3.0),
            voice(true, VoiceParam::Dynamics, 0.5),
            voice(false, VoiceParam::Dynamics, 0.5),
        ];
        let project = band([rising()]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let heard = heard(&mut walk, 0);
        assert_eq!(pitch(&heard[0]), 65);
        let velocity = heard[0].tones.lead().velocity;
        assert_eq!(velocity, Velocity::DEFAULT.scaled(0.25));
    }

    #[test]
    fn a_note_is_written_as_the_degree_that_sounds_it_under_the_voice_and_the_harmony() {
        // Two degrees up from step 2, under a lane a tone up and an item a fourth down.
        let harmony = curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            4,
            &[(0, 0.0), (2, 2.0)],
        );
        let edits = [
            item(1, Play::of(n(1)), 0, 4),
            Edit::Song(cadence_model::song::Edit::Harmony(Some(n(2)))),
            voice(true, VoiceParam::Transpose, 2.0),
            voice(false, VoiceParam::Transpose, -5.0),
        ];
        let project = band([rising(), (2, harmony)]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let parts = walk.parts;
        let lane = parts.arrangement.lane(LANE).unwrap();
        let lay = parts.lay();
        let shown = &lay.lane(LANE)[0];
        let midi = |number| MidiNote::new(number).unwrap();
        let mut written = |step, note| walk.written(lane, shown, step, midi(note));

        // What the item sounds at a step is written as the degree its node has there.
        for (step, degree) in [(0, 1), (1, 2), (2, 3), (3, 4)] {
            let grooves = GrooveBank::empty();
            let sounded = pitch(&heard(&mut Walk::new(project.parts(), &grooves), step)[0]);
            let degree = cadence_music::pitch::Degree::new(degree, 0).unwrap();
            assert_eq!(written(step, sounded), Some(Pitch::Degree(degree)));
        }
        // The voice is three semitones down, so middle C is written as the note three
        // semitones above it, which C major spells as its second degree raised. Where
        // the harmony is two degrees up, it is written two degrees lower still.
        let raised_second = cadence_music::pitch::Degree::new(2, 1).unwrap();
        assert_eq!(written(0, 60), Some(Pitch::Degree(raised_second)));
        assert_eq!(
            written(2, 60),
            Some(Pitch::Degree(raised_second).shifted(-2))
        );
        // Whatever is written this way sounds the note it was written for, from the
        // lowest note to the highest, where the harmony moves it and where it does not.
        for (step, note) in [(0, 0), (1, 37), (2, 61), (3, 127), (2, 0), (0, 127)] {
            let pitch_written = written(step, note).expect("a degree for the note");
            let notes = vec![Note::of(pitch_written)];
            let edit = cadence_model::material::node::Edit::Notes { step, notes };
            let node = n(1);
            let edit = cadence_model::material::nodes::Edit::Node { node, edit };
            let rewritten = project.edited([Edit::from(edit)]).unwrap();
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(rewritten.parts(), &grooves);
            assert_eq!(pitch(&heard(&mut walk, step)[0]), note);
        }
    }

    #[test]
    fn the_item_sets_the_feel_over_the_lane_and_the_lane_over_the_conductor() {
        let conducted = band([rising()])
            .edited([item(1, Play::of(n(1)), 0, 4), song_feel(0.1)])
            .unwrap();
        let on_the_lane = conducted
            .edited([voice(true, VoiceParam::Feel, 0.2)])
            .unwrap();
        let on_the_item = on_the_lane
            .edited([voice(false, VoiceParam::Feel, 0.3)])
            .unwrap();
        assert_eq!(offsets(&conducted, 1), [10]);
        assert_eq!(offsets(&on_the_lane, 1), [20]);
        assert_eq!(offsets(&on_the_item, 1), [30]);
        // A step that is not played late sounds where it was written.
        assert_eq!(offsets(&on_the_item, 2), [0]);
    }

    #[test]
    fn what_the_feel_pushes_past_its_step_sounds_in_the_next_the_item_shows() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        let other = (2, notes(1, &[(0, fixed(72))]));
        let whole = band([late.clone(), other.clone()])
            .edited([item(1, Play::of(n(1)), 0, 4), song_feel(0.4)])
            .unwrap();
        assert_eq!(offsets(&whole, 1), [] as [i32; 0]);
        assert_eq!(offsets(&whole, 2), [20]);

        // Where another item begins, nothing is carried in from the one before it.
        let cut = band([late, other])
            .edited([
                item(1, Play::of(n(1)), 0, 2),
                item(2, Play::of(n(2)), 2, 2),
                song_feel(0.4),
            ])
            .unwrap();
        assert_eq!(offsets(&cut, 2), [0]);
    }

    #[test]
    fn a_chain_that_swings_itself_takes_no_feel() {
        let swung = (2, stage(Transform::Swing { amount: 0.0 }, 1, &[]));
        let project = band([rising(), swung])
            .edited([item(1, Play::of(n(2)), 0, 4), song_feel(0.2)])
            .unwrap();
        assert_eq!(offsets(&project, 1), [0]);
    }

    #[test]
    fn an_items_own_notes_for_a_step_play_in_the_place_of_its_nodes() {
        let own = item::Edit::Except {
            step: 1,
            notes: Some(vec![fixed(72)]),
        };
        let own = Arrange::Item {
            item: item_id(1),
            edit: own,
        };
        let project = band([rising()])
            .edited([item(1, Play::of(n(1)), 0, 4), own.into()])
            .unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let read = |walk: &mut Walk<'_>, step| {
            let heard = heard(walk, step);
            (pitch(&heard[0]), heard[0].exception)
        };
        assert_eq!(read(&mut walk, 0), (60, false));
        assert_eq!(read(&mut walk, 1), (72, true));
        assert_eq!(read(&mut walk, 2), (64, false));
    }

    #[test]
    fn a_note_holds_a_control_where_the_stage_nearest_the_lane_has_it() {
        let pan = || Transform::Control {
            target: ControlName::new("pan").unwrap(),
        };
        let level = |value| curve(ValueUnit::Normalized, ValueMode::Hold, 1, &[(0, value)]);
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, level(0.25)),
            (3, stage(pan(), 1, &[2])),
            (4, level(0.75)),
            (5, stage(pan(), 3, &[4])),
        ];
        let locks = |node| {
            let project = band(nodes.clone())
                .edited([item(1, Play::of(n(node)), 0, 4)])
                .unwrap();
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            heard(&mut walk, 0)[0].locks.clone()
        };
        let project = band(nodes.clone());
        let instrument = project.parts().mixer.instrument(RACK).unwrap();
        let control = instrument.note_control("pan").unwrap();
        assert_eq!(locks(1), []);
        assert_eq!(locks(3), [Lock::new(control, 0.25)]);
        assert_eq!(locks(5), [Lock::new(control, 0.75)]);
    }
}
