//! What a lane sounds at a step of the song.
//!
//! A lane plays an item, or a node launched over what is written for it. An item plays
//! its node, or its own notes where it has some for the step. The lane and the item then
//! play those notes with their voice: a transposition, which adds, and a dynamic, which
//! multiplies. Last comes the feel, which plays every second step of the song late: the
//! item's, else the lane's, else the conductor's, and none for a chain that swings
//! itself. A note stays with the step it is written on however late the feel plays it,
//! past the end of that step too: whatever is played next is where it sounds.

use crate::driven::Moment;
use crate::notes::{struck, Sounding};
use crate::walk::{Seat, Unread, Walk, Whose};
use cadence_id::{ItemId, NodeId, RackId};
use cadence_model::arrangement::context::VoiceParam;
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::param::ContextParam;
use cadence_model::controls::hold;
use cadence_model::material::node::Body;
use cadence_model::material::transform::Transform;
use cadence_music::note::{Lateness, Note};
use cadence_music::pitch::Pitch;
use cadence_notation::note::MidiNote;
use cadence_playback::score::{Lock, Sounded, Start};
use cadence_sound::control::Control;

/// A note as a lane sounds it at a step of the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    /// When it starts, past the start of the step: where it is written, later by the
    /// feel.
    pub start: Start,
    pub tones: Sounded,
    /// What it holds its rack's controls at, the innermost stage's first.
    pub locks: Vec<Lock>,
    /// The step of the node it was read at.
    pub node_step: i64,
    /// Whether it is one of an item's own notes for the step, played in the place of
    /// its node's.
    pub exception: bool,
}

/// A note an item sounds on its lane at a song step.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ItemPlayed<'a> {
    /// The stretch of the lane the item shows over.
    pub(crate) shown: Shown<'a>,
    /// The node the item plays.
    pub(crate) node: NodeId,
    pub(crate) played: Played,
}

/// Where a node and the song are when a lane reads the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) node_step: i64,
    pub(crate) song_step: u64,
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

    /// How late a lane plays a reading made in `seat`: on time for a step of the song
    /// that is played on time.
    fn feel(
        &mut self,
        lane: &Lane,
        reading: &Reading<'a>,
        seat: &Seat<'a>,
    ) -> Result<Lateness, Unread> {
        let At { song_step, .. } = reading.at;
        if song_step % 2 == 0 {
            return Ok(Lateness::ON_TIME);
        }
        let scope = seat.place.scope;
        if !self.takes(reading.node, &scope).feel {
            return Ok(Lateness::ON_TIME);
        }
        let moment = Moment::Step(song_step);
        let param = VoiceParam::Feel;
        let of_item = reading.item.map(|item| ContextParam::Item { item, param });
        let of_lane = ContextParam::Lane {
            lane: lane.id,
            param,
        };
        let mut feel = None;
        for at in of_item.into_iter().chain([of_lane]) {
            feel = self.value(at.into(), moment)?;
            if feel.is_some() {
                break;
            }
        }
        let feel = match feel {
            Some(feel) => feel,
            None => self.conducted_feel(&scope, moment)?,
        };
        Ok(Lateness::clamped(feel))
    }

    /// What the lane and then the item set of a voice at a reading, each that sets it.
    fn voice(
        &mut self,
        lane: &Lane,
        reading: &Reading<'a>,
        param: VoiceParam,
    ) -> Result<Vec<f32>, Unread> {
        let moment = Moment::Step(reading.at.song_step);
        let of_lane = ContextParam::Lane {
            lane: lane.id,
            param,
        };
        let of_item = reading.item.map(|item| ContextParam::Item { item, param });
        let mut set = Vec::new();
        for at in [Some(of_lane), of_item].into_iter().flatten() {
            set.extend(self.value(at.into(), moment)?);
        }
        Ok(set)
    }

    /// How many semitones the lane's and the item's voice move the notes of a reading.
    /// Each is a whole number of semitones, as its measure holds it, wherever it comes
    /// from.
    fn transposition(&mut self, lane: &Lane, reading: &Reading<'a>) -> Result<i32, Unread> {
        let moved = self.voice(lane, reading, VoiceParam::Transpose)?;
        Ok(moved.iter().map(|&by| by as i32).sum())
    }

    /// The degree to write for a reading to sound `note`: the reading run backwards
    /// through the voice and then the harmony. None where nothing is read, and where
    /// no degree written there sounds the note.
    fn spelled(
        &mut self,
        lane: &Lane,
        reading: &Reading<'a>,
        note: MidiNote,
    ) -> Result<Option<Pitch>, Unread> {
        let Some(seat) = self.seat(reading.whose, reading.at.song_step)? else {
            return Ok(None);
        };
        let (key, harmony) = (seat.place.scope.key(), seat.place.harmony);
        let transpose = self.transposition(lane, reading)?;
        let heard = Pitch::Degree(key.spell_under(note, transpose));
        let written = heard.shifted(harmony.saturating_neg());
        // Played again it has to come out as the note: a degree stops at either end.
        let played = key.transposed(written.shifted(harmony), transpose);
        Ok((key.note(played) == note).then_some(written))
    }

    /// The notes of a reading made in `seat`, with the lane's and the item's voice,
    /// before any feel.
    fn voiced(
        &mut self,
        lane: &Lane,
        reading: &Reading<'a>,
        seat: &Seat<'a>,
    ) -> Result<Vec<Voiced<'a>>, Unread> {
        let node_step = reading.at.node_step;
        let notes = match reading.own {
            Some(notes) => struck(notes, reading.node, node_step, None, &seat.place),
            None => self.notes(reading.node, node_step, seat)?,
        };
        let transpose = self.transposition(lane, reading)?;
        let dynamics = self.voice(lane, reading, VoiceParam::Dynamics)?;
        let dynamics: f32 = dynamics.iter().product();
        let voiced = notes.into_iter().map(|note| Voiced {
            note: note.transposed(transpose).played_at(dynamics),
            node_step,
            exception: reading.own.is_some(),
        });
        Ok(voiced.collect())
    }

    /// What a lane sounds of a reading, with its voice and its feel: one reading, under
    /// one limit of work.
    fn heard(&mut self, lane: &Lane, reading: &Reading<'a>) -> Result<Vec<Played>, Unread> {
        self.budgeted(|walk| {
            let Some(seat) = walk.seat(reading.whose, reading.at.song_step)? else {
                return Ok(Vec::new());
            };
            let late = walk.feel(lane, reading, &seat)?;
            let voiced = walk.voiced(lane, reading, &seat)?;
            let played = voiced.into_iter().map(|voiced| Played {
                start: Start::played(voiced.note.offset, late),
                tones: voiced.note.sounded(),
                locks: walk.locks(lane.rack, &voiced.note),
                node_step: voiced.node_step,
                exception: voiced.exception,
            });
            Ok(played.collect())
        })
    }

    /// What the item at a song step of a lane sounds there, each note with when it
    /// starts past the start of the step.
    pub(crate) fn played(
        &mut self,
        lane: &Lane,
        song_step: u32,
    ) -> Result<Vec<ItemPlayed<'a>>, Unread> {
        let Some(shown) = self.lay.at(lane.id, song_step.into()).copied() else {
            return Ok(Vec::new());
        };
        let Some(reading) = Reading::of_item(&shown, song_step) else {
            return Ok(Vec::new());
        };
        let node = reading.node;
        let heard = self.heard(lane, &reading)?.into_iter();
        let played = heard.map(|played| ItemPlayed {
            shown,
            node,
            played,
        });
        Ok(played.collect())
    }

    /// The degree to write at a song step of an item's node for the item to sound
    /// `note` there on its lane: what the lane plays there, read backwards through the
    /// lane's and the item's transposition and the harmony the item follows. None for a
    /// silence, and where no degree written there sounds the note. Whether a note is
    /// written as a degree at all, or as the fixed note it is, is the writer's to say.
    pub fn written(
        &mut self,
        lane: &Lane,
        shown: &Shown<'a>,
        song_step: u32,
        note: MidiNote,
    ) -> Result<Option<Pitch>, Unread> {
        let Some(reading) = Reading::of_item(shown, song_step) else {
            return Ok(None);
        };
        self.budgeted(|walk| walk.spelled(lane, &reading, note))
    }

    /// What a node launched on a lane sounds, read at `now`. It is played where the
    /// song is, in whatever holds there, with the lane's voice and feel and no item's.
    pub(crate) fn launched(
        &mut self,
        lane: &Lane,
        node: NodeId,
        now: At,
    ) -> Result<Vec<Played>, Unread> {
        let reading = Reading {
            whose: Whose::Launch { node },
            node,
            at: now,
            item: None,
            own: None,
        };
        self.heard(lane, &reading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{
        at, band, curve, degree, degrees, fixed, heard, heard_on, in_instance, in_section,
        instance, instance_id, item, item_id, key, n, notes, section, section_id, section_item,
        stage, LANE, RACK,
    };
    use cadence_id::{id, LaneId};
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_model::arrangement::item::{self, ContextMode, Item, Phase, Play, What};
    use cadence_model::arrangement::section::{Setting, SettingsRef};
    use cadence_model::arrangement::{Edit as Arrange, SheetRef};
    use cadence_model::macros::{Binding, Edit as Turn, Macro, MacroSlot};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{ControlName, Transform};
    use cadence_model::material::{node, nodes};
    use cadence_model::project::{Edit, Project};
    use cadence_model::song::Edit as Song;
    use cadence_music::curve::ValueMode;
    use cadence_music::note::Velocity;
    use cadence_music::scale::Scale;
    use cadence_music::tempo::BarCount;
    use cadence_music::time::EndRule;
    use cadence_notation::name;
    use cadence_sound::filter_grooves::GrooveBank;

    fn pitch(played: &Played) -> u8 {
        played.tones.lead().pitch.get()
    }

    fn offsets(project: &Project, song_step: u32) -> Vec<i32> {
        let sounds = sounds(project, song_step).into_iter();
        sounds.map(|(offset, _)| offset).collect()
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
        let played = heard(&mut walk, 0);
        assert_eq!(pitch(&played[0]), 65);
        let velocity = played[0].tones.lead().velocity;
        assert_eq!(velocity, Velocity::DEFAULT.scaled(0.25));
        // A dynamic however near one plays the notes that much softer or harder.
        let near = 1.0 - f32::EPSILON;
        let edits = [
            item(1, Play::of(n(1)), 0, 4),
            voice(true, VoiceParam::Dynamics, near),
        ];
        let project = band([rising()]).edited(edits).unwrap();
        let mut walk = Walk::new(project.parts(), &grooves);
        let velocity = heard(&mut walk, 0)[0].tones.lead().velocity;
        assert_eq!(velocity, Velocity::DEFAULT.scaled(near));
        assert_ne!(velocity, Velocity::DEFAULT);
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
        let mut written = |step, note| walk.written(lane, shown, step, midi(note)).unwrap();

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
    fn a_feel_held_past_the_end_of_its_dial_plays_as_late_as_a_feel_goes() {
        let project = band([rising()])
            .edited([item(1, Play::of(n(1)), 0, 4)])
            .unwrap();
        let feel = ContextParam::Lane {
            lane: LANE,
            param: VoiceParam::Feel,
        };
        let held = [(Address::from(feel).into(), 1.5)];
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, &held);
        let late = heard(&mut walk, 1);
        let most = cadence_model::measures::SWING.span().high;
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].start.steps(), most);
    }

    #[test]
    fn a_drawn_harmony_moves_by_the_whole_degrees_it_reads() {
        let drawn = node::Body::SeededValues {
            unit: ValueUnit::Degrees,
            period: 16,
            seed: 7,
            min: 0.0,
            max: 4.0,
        };
        let project = band([rising(), (2, drawn)]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let points: Vec<(u32, f32)> = (0..16)
            .map(|step| (step, walk.curve(n(2), f64::from(step), &seat).unwrap()))
            .collect();
        let written = curve(ValueUnit::Degrees, ValueMode::Hold, 16, &points);
        let played = |harmony| {
            let project = project
                .edited([
                    crate::fixture::node(3, written.clone()),
                    item(1, Play::of(n(1)), 0, 16),
                    song_harmony(harmony),
                ])
                .unwrap();
            (0..16)
                .map(|step| sounds(&project, step))
                .collect::<Vec<_>>()
        };
        assert_eq!(played(2), played(3));
    }

    #[test]
    fn a_note_the_feel_plays_past_its_step_stays_with_the_item_and_the_step_it_is_written_on() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        let other = (2, notes(1, &[(0, fixed(72))]));
        let whole = band([late.clone(), other.clone()])
            .edited([item(1, Play::of(n(1)), 0, 4), song_feel(0.4)])
            .unwrap();
        assert_eq!(offsets(&whole, 1), [120]);
        assert_eq!(offsets(&whole, 2), [] as [i32; 0]);

        // Where another item begins, the one before keeps what it plays past its end,
        // and the next plays only its own.
        let cut = band([late, other])
            .edited([
                item(1, Play::of(n(1)), 0, 2),
                item(2, Play::of(n(2)), 2, 2),
                song_feel(0.4),
            ])
            .unwrap();
        assert_eq!((offsets(&cut, 1), offsets(&cut, 2)), (vec![120], vec![0]));
        let grooves = GrooveBank::empty();
        let parts = cut.parts();
        let mut walk = Walk::new(parts, &grooves);
        let lane = parts.arrangement.lane(LANE).unwrap();
        let by = |played: Vec<ItemPlayed<'_>>| {
            let by = played.iter();
            let by = by.map(|played| (played.shown.laid.item().id(), played.node));
            by.collect::<Vec<_>>()
        };
        assert_eq!(by(walk.played(lane, 1).unwrap()), [(item_id(1), n(1))]);
        assert_eq!(by(walk.played(lane, 2).unwrap()), [(item_id(2), n(2))]);
    }

    #[test]
    fn the_last_step_keeps_what_the_feel_plays_past_it_and_the_first_has_nothing_of_it() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        for end in [EndRule::Loop, EndRule::Stop, EndRule::Continue] {
            let project = band([late.clone()]).edited([song_feel(0.4)]).unwrap();
            let steps = project.parts().steps() as u32;
            let edits = [
                item(1, Play::of(n(1)), 0, steps),
                Edit::Song(Song::End(end)),
            ];
            let project = project.edited(edits).unwrap();
            assert_eq!(steps % 2, 0, "the last step is one played late");
            assert_eq!(offsets(&project, steps - 1), [120], "{end:?}");
            assert_eq!(offsets(&project, 0), [] as [i32; 0], "{end:?}");
        }
    }

    #[test]
    fn a_note_on_a_step_played_on_time_sounds_once_where_it_is_written() {
        let on_time = (1, notes(2, &[(0, at(degree(1), 0.8))]));
        let project = band([on_time])
            .edited([item(1, Play::of(n(1)), 0, 4), song_feel(0.4)])
            .unwrap();
        let heard: Vec<_> = (0..4).map(|step| offsets(&project, step)).collect();
        assert_eq!(heard, [vec![80], vec![], vec![80], vec![]]);
    }

    #[test]
    fn an_arpeggio_plays_a_held_note_in_the_harmony_it_was_struck_in() {
        use cadence_model::material::transform::ArpMode;
        let harmony = curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            4,
            &[(0, 0.0), (2, 2.0)],
        );
        let held = (1, notes(4, &[(0, crate::fixture::held_for(1, 4.0))]));
        let up = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let edits = [
            item(1, Play::of(n(3)), 0, 4),
            Edit::Song(cadence_model::song::Edit::Harmony(Some(n(2)))),
        ];
        let nodes = [held, (2, harmony), (3, stage(up.clone(), 1, &[]))];
        let project = band(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        // Struck on the first step and held over the change of harmony at the third, it
        // keeps sounding as it was struck.
        let pitches: Vec<u8> = (0..4)
            .map(|step| pitch(&heard(&mut walk, step)[0]))
            .collect();
        assert_eq!(pitches, [60, 60, 60, 60]);
        // What the node held before the item's first step is none of the item's.
        let late = (1, notes(4, &[(3, crate::fixture::held_for(1, 4.0))]));
        let edits = [item(1, Play::of(n(3)), 4, 8)];
        let project = band([late, (3, stage(up, 1, &[]))]).edited(edits).unwrap();
        let mut walk = Walk::new(project.parts(), &grooves);
        let sounding: Vec<usize> = (4..9).map(|step| heard(&mut walk, step).len()).collect();
        assert_eq!(sounding, [0, 0, 0, 1, 1]);
    }

    #[test]
    fn an_arpeggio_played_slower_finds_a_held_note_where_it_was_struck_in_the_song() {
        use cadence_model::material::transform::ArpMode;
        // The harmony moves at the third song step; the arpeggio's steps take two each.
        let harmony = curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            8,
            &[(0, 0.0), (3, 2.0)],
        );
        let held = (1, notes(4, &[(0, crate::fixture::held_for(1, 4.0))]));
        let up = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let slower = Transform::TimeScale { num: 1, den: 2 };
        let nodes = [
            held,
            (2, harmony),
            (3, stage(up, 1, &[])),
            (4, stage(slower, 3, &[])),
        ];
        let edits = [
            item(1, Play::of(n(4)), 0, 8),
            Edit::Song(cadence_model::song::Edit::Harmony(Some(n(2)))),
        ];
        let project = band(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        // Struck at the first song step and held, it sounds as struck at the start of
        // every step of the arpeggio, the third of which is heard in the fifth song step.
        let pitches: Vec<Vec<u8>> = (0..8)
            .map(|step| heard(&mut walk, step).iter().map(pitch).collect())
            .collect();
        let expected: [&[u8]; 8] = [&[60], &[], &[60], &[], &[60], &[], &[60], &[]];
        assert_eq!(pitches, expected);
    }

    /// How many times reading what the band's lane plays at a song step reads the
    /// harmony, node 2, at each song step: once for each seat it is read in.
    fn harmony_read(project: &Project, song_step: u32) -> Vec<(f64, usize)> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let (_, trail) = walk.traced(|walk| heard(walk, song_step));
        let mut read: Vec<(f64, usize)> = Vec::new();
        for when in trail
            .iter()
            .filter(|read| read.node == n(2))
            .map(|read| read.when)
        {
            match read.iter_mut().find(|(at, _)| *at == when) {
                Some((_, times)) => *times += 1,
                None => read.push((when, 1)),
            }
        }
        read.sort_by(|one, other| one.0.total_cmp(&other.0));
        read
    }

    #[test]
    fn a_lane_reads_a_step_in_one_seat_with_its_feel_and_its_notes() {
        let harmony = (2, degrees(4, &[(0, 0.0), (2, 2.0)]));
        let project = band([rising(), harmony])
            .edited([
                item(1, Play::of(n(1)), 0, 4),
                song_feel(0.2),
                song_harmony(2),
            ])
            .unwrap();
        // A step played late, read once, under the harmony read once.
        assert_eq!(offsets(&project, 1), [20]);
        assert_eq!(harmony_read(&project, 1), [(1.0, 1)]);
    }

    #[test]
    fn an_arpeggio_reading_back_asks_for_the_seat_of_each_song_step_once() {
        use cadence_model::material::transform::ArpMode;
        let up = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let faster = Transform::TimeScale { num: 4, den: 1 };
        let nodes = [
            rising(),
            (2, degrees(4, &[(0, 0.0)])),
            (3, stage(up, 1, &[])),
            (4, stage(faster, 3, &[])),
        ];
        let edits = [item(1, Play::of(n(4)), 0, 4), song_harmony(2)];
        let project = band(nodes).edited(edits).unwrap();
        // Four steps of the arpeggio in each song step. At song step 2 it reads its
        // steps 8 to 11, and each reads back through song steps 1 and 0, four of its
        // steps each: a seat for each song step, and the lane's own at song step 2.
        assert_eq!(harmony_read(&project, 2), [(0.0, 4), (1.0, 4), (2.0, 1)]);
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

    /// A second lane on the band's rack.
    const PAD: LaneId = id!(LaneId(2));

    /// The note a lane sounds at a step of the song, which is one note.
    fn note_on(project: &Project, lane: LaneId, song_step: u32) -> u8 {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let played = heard_on(&mut walk, lane, song_step);
        let [played] = &played[..] else {
            panic!("one note at step {song_step}, not {}", played.len());
        };
        pitch(played)
    }

    /// Each note the band's lane sounds at a step of the song: when, in hundredths of
    /// the step, and which.
    fn sounds(project: &Project, song_step: u32) -> Vec<(i32, u8)> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let heard = heard(&mut walk, song_step);
        let hundredths = |played: &Played| (played.start.steps() * 100.0).round() as i32;
        let sounds = heard
            .iter()
            .map(|played| (hundredths(played), pitch(played)));
        sounds.collect()
    }

    fn song_harmony(node: u64) -> Edit {
        Edit::Song(Song::Harmony(Some(n(node))))
    }

    /// The edit that sets what a section conducts.
    fn conducted(section: u64, param: ConductorParam, value: f32) -> Edit {
        let at = SettingsRef::Section(section_id(section));
        Edit::set(ContextParam::Conductor { at, param }.into(), value)
    }

    /// A band whose lane plays a node over two bars, under a harmony that is three
    /// degrees up over the second. Node 1 is the first degree on every step, and node
    /// 3 is node 1 folded into the octave from the fourth degree up.
    fn under_a_harmony(played: u64) -> Project {
        let fold = Transform::RangeFold {
            low_midi: 65,
            high_midi: 76,
        };
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(32, &[(0, 0.0), (16, 3.0)])),
            (3, stage(fold, 1, &[])),
        ];
        let edits = [item(1, Play::of(n(played)), 0, 32), song_harmony(2)];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn what_a_lane_plays_at_a_step_and_what_it_writes_there_are_each_one_reading() {
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        // The harmony, the notes, and a curve that moves the lane's transposition:
        // each costs no more than two, and together they cost four.
        let transpose = ContextParam::Lane {
            lane: LANE,
            param: VoiceParam::Transpose,
        };
        let moving = Modulation {
            id: id!(ModulationId(1)),
            name: name!("Lift"),
            target: Address::from(transpose).into(),
            node: n(4),
        };
        let lift = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let edits = [
            crate::fixture::node(4, lift),
            Edit::Modulations(Modulate::Add(moving)),
        ];
        let project = under_a_harmony(1).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let parts = project.parts();
        let lane = parts.arrangement.lane(LANE).unwrap();
        let lay = parts.lay();
        let shown = &lay.lane(LANE)[0];
        let refused = Err(Unread::TooCostly(n(4)));
        let played = |most| {
            let mut walk = Walk::new(parts, &grooves);
            walk.most_work = most;
            walk.played(lane, 0).map(|played| played.len())
        };
        assert_eq!((played(4), played(3)), (Ok(1), refused));
        // Written back, the harmony and the curve.
        let written = |most| {
            let mut walk = Walk::new(parts, &grooves);
            walk.most_work = most;
            walk.written(lane, shown, 0, MidiNote::new(60).unwrap())
                .map(|_| ())
        };
        assert_eq!((written(2), written(1)), (Ok(()), refused.map(|_| ())));
    }

    #[test]
    fn a_stage_after_written_notes_is_given_them_already_moved_by_the_harmony() {
        let (plain, folded) = (under_a_harmony(1), under_a_harmony(3));
        assert_eq!(
            [note_on(&plain, LANE, 0), note_on(&plain, LANE, 16)],
            [60, 65]
        );
        // The fold leaves the fourth degree where the harmony put it, and takes the
        // first, which the harmony left alone, up an octave.
        assert_eq!(
            [note_on(&folded, LANE, 0), note_on(&folded, LANE, 16)],
            [72, 65]
        );
    }

    #[test]
    fn an_items_own_notes_for_a_step_follow_the_harmony() {
        let own = item::Edit::Except {
            step: 18,
            notes: Some(vec![degree(2)]),
        };
        let own = Arrange::Item {
            item: item_id(1),
            edit: own,
        };
        let project = under_a_harmony(1).edited([own.into()]).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let heard = heard(&mut walk, 18);
        // The second degree, three degrees up, is the fifth.
        assert_eq!((pitch(&heard[0]), heard[0].exception), (67, true));
        assert_eq!(heard.len(), 1);
    }

    #[test]
    fn a_follow_stage_switched_off_lets_the_songs_harmony_back_in() {
        // The stage follows a curve two degrees up, under a song four degrees up.
        let nodes = [
            (1, notes(4, &[(0, degree(1)), (1, degree(2))])),
            (2, degrees(4, &[(0, 2.0)])),
            (3, degrees(4, &[(0, 4.0)])),
            (4, stage(Transform::Follow, 1, &[2])),
        ];
        let edits = [item(1, Play::of(n(4)), 0, 4), song_harmony(3)];
        let on = band(nodes).edited(edits).unwrap();
        let off = nodes::Edit::Node {
            node: n(4),
            edit: node::Edit::Bypass(true),
        };
        let off = on.edited([Edit::from(off)]).unwrap();
        let takes = |project: &Project| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let scope = walk.parts.song_scope();
            walk.takes(n(4), &scope).harmony
        };
        assert_eq!((takes(&on), note_on(&on, LANE, 0)), (false, 64));
        assert_eq!((takes(&off), note_on(&off, LANE, 0)), (true, 67));
    }

    #[test]
    fn a_lane_under_the_songs_harmony_and_feel_sounds_as_through_a_follow_and_a_swing() {
        let line = [
            (0, degree(1)),
            (1, degree(3)),
            (3, degree(5)),
            (4, degree(2)),
        ];
        let nodes = [
            (1, notes(5, &line)),
            (2, degrees(32, &[(0, 0.0), (8, -2.0), (16, 3.0)])),
            (3, stage(Transform::Follow, 1, &[2])),
            (4, stage(Transform::Swing { amount: 0.18 }, 3, &[])),
        ];
        let by_the_song = [
            item(1, Play::of(n(1)), 0, 32),
            song_harmony(2),
            song_feel(0.18),
        ];
        let by_the_song = band(nodes.clone()).edited(by_the_song).unwrap();
        let by_stages = [item(1, Play::of(n(4)), 0, 32)];
        let by_stages = band(nodes).edited(by_stages).unwrap();
        let sounded = |project: &Project, step| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let heard = heard(&mut walk, step);
            let sounded = heard.into_iter().map(|played| (played.start, played.tones));
            sounded.collect::<Vec<_>>()
        };
        for step in 0..32 {
            assert_eq!(
                sounded(&by_the_song, step),
                sounded(&by_stages, step),
                "step {step}"
            );
        }
        // The tenth step is played late, and its second degree is two degrees down.
        assert_eq!(sounds(&by_the_song, 9), [(18, 59)]);
        let notes: usize = (0..32).map(|step| sounds(&by_the_song, step).len()).sum();
        assert_eq!(notes, 26);
    }

    /// A band in D minor whose lane plays a node over four bars, under a song's
    /// harmony one degree up. A chorus of a bar in G major, with a harmony of its own
    /// that is four degrees up over its second half, is placed over the second bar and
    /// over the fourth. Node 1 is the first degree and the third turn about, and node
    /// 4 is node 1 four semitones up.
    fn with_a_chorus(played: u64) -> Project {
        let nodes = [
            (1, notes(2, &[(0, degree(1)), (1, degree(3))])),
            (2, degrees(16, &[(0, 1.0)])),
            (3, degrees(16, &[(0, 0.0), (8, 4.0)])),
            (4, stage(Transform::Transpose { semitones: 4 }, 1, &[])),
        ];
        let edits = [
            item(1, Play::of(n(played)), 0, 64),
            Edit::Song(Song::Key(key(62, Scale::MINOR))),
            song_harmony(2),
            section(1, 16),
            in_section(1, Setting::Key(Some(key(67, Scale::MAJOR)))),
            in_section(1, Setting::Harmony(Some(n(3)))),
            instance(1, 1, 16),
            instance(2, 1, 48),
        ];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn inside_an_instance_notes_sound_in_its_key_and_follow_its_harmony_from_its_first_step() {
        let project = with_a_chorus(1);
        let notes = |steps: [u32; 3]| steps.map(|step| note_on(&project, LANE, step));
        // The song's key, a degree up: the second and the fourth degree of D minor.
        assert_eq!(notes([0, 1, 32]), [64, 67, 64]);
        // The first and the third degree of G major, then the fifth where the
        // chorus's harmony goes up at its ninth step.
        assert_eq!(notes([16, 17, 24]), [67, 71, 74]);
        assert_eq!(notes([48, 49, 56]), [67, 71, 74]);
    }

    #[test]
    fn a_transposition_moves_notes_in_the_key_they_sound_in() {
        // Four semitones above the first degree of G major.
        assert_eq!(note_on(&with_a_chorus(4), LANE, 16), 71);
    }

    /// A band in C minor under a harmony that moves nothing. A chorus of a bar in D
    /// minor, whose harmony is two degrees up and five over its second half, is placed
    /// over the second bar. For the band's lane the chorus plays the first degree for
    /// eight steps from four before it begins, and for eight from four before it
    /// ends. A second lane plays the same on the song's own sheet throughout.
    fn around_a_chorus() -> Project {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(16, &[(0, 2.0), (8, 5.0)])),
            (3, degrees(16, &[(0, 0.0)])),
        ];
        let pad = Lane::new(PAD, name!("Pad"), RACK);
        let throughout = What::Play(Play::of(n(1)));
        let throughout = Item::new(item_id(3), PAD, 0, 64, throughout).unwrap();
        let edits = [
            Edit::Song(Song::Key(key(60, Scale::MINOR))),
            song_harmony(3),
            section(1, 16),
            instance(1, 1, 16),
            in_section(1, Setting::Key(Some(key(62, Scale::MINOR)))),
            in_section(1, Setting::Harmony(Some(n(2)))),
            section_item(1, 1, Play::in_section(n(1)), -4, 8),
            section_item(1, 2, Play::in_section(n(1)), 12, 8),
            Arrange::AddLane(pad).into(),
            Arrange::AddItem {
                at: SheetRef::Song,
                item: throughout,
            }
            .into(),
        ];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn a_pickup_sounds_in_its_instance_with_the_harmony_held_at_the_instances_first_step() {
        let project = around_a_chorus();
        for step in 12..16 {
            // The third degree of D minor, while the song's own item is still on the
            // first of C minor.
            assert_eq!(note_on(&project, LANE, step), 65, "step {step}");
            assert_eq!(note_on(&project, PAD, step), 60, "step {step}");
        }
    }

    #[test]
    fn inside_an_instance_its_own_item_and_the_songs_sound_alike() {
        let project = around_a_chorus();
        for step in 16..20 {
            assert_eq!(note_on(&project, LANE, step), 65, "step {step}");
            assert_eq!(note_on(&project, PAD, step), 65, "step {step}");
        }
    }

    #[test]
    fn a_tail_stays_in_its_instance_while_the_songs_item_goes_back_to_the_song() {
        let project = around_a_chorus();
        // The sixth degree of D minor, in the second half of the chorus.
        for step in 28..32 {
            assert_eq!(note_on(&project, LANE, step), 70, "step {step}");
        }
        // Past the chorus its harmony has come round to two degrees up again.
        for step in 32..36 {
            assert_eq!(note_on(&project, LANE, step), 65, "step {step}");
            assert_eq!(note_on(&project, PAD, step), 60, "step {step}");
        }
    }

    /// A band of twenty-four bars in D minor at 124, with a feel of 0.18 and a harmony
    /// two degrees up over the second bar of every two. A verse of eight bars that
    /// sets nothing is placed from the start. A chorus of eight bars in F major at
    /// 128, played straight, with a harmony four degrees up and seven over the second
    /// bar of every two, is placed twice after it, the second time in G major. Node 1
    /// is the first degree on every step.
    fn a_verse_and_two_choruses() -> Project {
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, degrees(32, &[(0, 0.0), (16, 2.0)])),
            (3, degrees(32, &[(0, 4.0), (16, 7.0)])),
        ];
        let edits = [
            Edit::Song(Song::Key(key(62, Scale::MINOR))),
            Edit::Song(Song::Bars(BarCount::new(24).unwrap())),
            Edit::set(Address::Song(ConductorParam::Tempo), 124.0),
            song_feel(0.18),
            song_harmony(2),
            section(1, 128),
            instance(1, 1, 0),
            section(2, 128),
            in_section(2, Setting::Key(Some(key(65, Scale::MAJOR)))),
            in_section(2, Setting::Harmony(Some(n(3)))),
            conducted(2, ConductorParam::Tempo, 128.0),
            conducted(2, ConductorParam::Feel, 0.0),
            instance(2, 2, 128),
            instance(3, 2, 256),
            in_instance(3, Setting::Key(Some(key(67, Scale::MAJOR)))),
        ];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn a_lane_that_follows_crosses_from_the_songs_key_harmony_and_feel_into_a_sections() {
        // An item from the verse into the first chorus, a fifth up on a lane an
        // octave up, each with a dynamic of its own.
        let edits = [
            item(1, Play::of(n(1)), 96, 96),
            voice(true, VoiceParam::Transpose, 12.0),
            voice(false, VoiceParam::Transpose, 7.0),
            voice(true, VoiceParam::Dynamics, 0.8),
            voice(false, VoiceParam::Dynamics, 0.5),
        ];
        let project = a_verse_and_two_choruses().edited(edits).unwrap();
        // In the verse, the first degree of D minor played late. In the chorus, the
        // first degree of F major seven degrees up, on time.
        assert_eq!(sounds(&project, 97), [(18, 62 + 19)]);
        assert_eq!(sounds(&project, 145), [(0, 65 + 12 + 19)]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        for step in [97, 145] {
            let velocity = heard(&mut walk, step)[0].tones.lead().velocity;
            assert_eq!(velocity, Velocity::DEFAULT.scaled(0.8 * 0.5), "step {step}");
        }
    }

    #[test]
    fn an_item_that_keeps_to_its_instance_sounds_in_it_before_the_instance_begins() {
        let pickup = section_item(2, 1, Play::in_section(n(1)), -8, 16);
        let project = a_verse_and_two_choruses().edited([pickup]).unwrap();
        // Seven steps before the first chorus: the fifth degree of F major, where the
        // chorus's harmony is at its first step, played straight.
        assert_eq!(sounds(&project, 121), [(0, 72)]);
        // Before the second, the same in the key that instance sets.
        assert_eq!(sounds(&project, 249), [(0, 74)]);
    }

    #[test]
    fn an_item_that_names_an_instance_sounds_in_it_from_elsewhere_on_the_song() {
        let named = Play {
            context: ContextMode::Instance(instance_id(2)),
            ..Play::of(n(1))
        };
        let project = a_verse_and_two_choruses()
            .edited([item(1, named, 32, 4)])
            .unwrap();
        // In the verse, and in the first chorus's key, harmony and feel.
        assert_eq!(sounds(&project, 33), [(0, 72)]);
        // The tempo goes by where the step is, which is the verse.
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        assert_eq!(walk.tempo(33).unwrap().as_f64(), 124.0);
    }

    #[test]
    fn a_pickup_that_follows_sounds_in_whatever_holds_where_each_note_sounds() {
        let following = Play {
            context: ContextMode::Follow,
            ..Play::in_section(n(1))
        };
        let pickup = section_item(2, 1, following, -8, 16);
        let project = a_verse_and_two_choruses().edited([pickup]).unwrap();
        // Seven steps before the first chorus the verse still holds: the third degree
        // of D minor, played late.
        assert_eq!(sounds(&project, 121), [(18, 65)]);
        // From the chorus's first step it is the chorus's.
        assert_eq!(sounds(&project, 129), [(0, 72)]);
    }

    #[test]
    fn a_song_item_that_keeps_to_the_song_plays_with_its_feel_where_a_section_sets_another() {
        // A macro turned all the way has the song's feel at 0.3, over the 0.18 written
        // for it. A section over the second bar is played straight.
        let slot = MacroSlot::new(1).unwrap();
        let feel = ConductorParam::Feel;
        let turned = feel.spec().normalize(0.3);
        let binding = Binding::new(Address::Song(feel).into(), 0.0, turned).unwrap();
        let held = Macro::new(name!("Lilt"));
        let over_the_second_bar = |context| {
            let play = Play {
                context,
                ..Play::of(n(1))
            };
            let edits = [
                item(1, play, 16, 16),
                song_feel(0.18),
                Turn::Add {
                    slot,
                    held: held.clone(),
                }
                .into(),
                Turn::Bind { slot, binding }.into(),
                Turn::Turn { slot, value: 1.0 }.into(),
                section(1, 16),
                instance(1, 1, 16),
                conducted(1, feel, 0.0),
            ];
            let project = band([(1, notes(1, &[(0, degree(1))]))]).edited(edits);
            offsets(&project.unwrap(), 17)
        };
        assert_eq!(over_the_second_bar(ContextMode::Own), [30]);
        assert_eq!(over_the_second_bar(ContextMode::Follow), [0]);
    }

    #[test]
    fn a_note_a_swing_carries_over_the_first_step_of_an_instance_keeps_the_key_it_was_read_in() {
        // The last step of a bar, late enough for the swing to carry it into the next,
        // played from a step before a section in G major.
        let late = (1, notes(16, &[(15, at(degree(1), 0.8))]));
        let swung = (2, stage(Transform::Swing { amount: 0.35 }, 1, &[]));
        let carried = |context| {
            let pickup = Play {
                context,
                ..Play::of(n(2))
            };
            let edits = [
                section(1, 16),
                instance(1, 1, 16),
                in_section(1, Setting::Key(Some(key(67, Scale::MAJOR)))),
                section_item(1, 1, pickup, -1, 5),
            ];
            let project = band([late.clone(), swung.clone()]).edited(edits);
            sounds(&project.unwrap(), 16)
        };
        // An item that keeps to its instance read the note there, a step early.
        assert_eq!(carried(ContextMode::Own), [(15, 67)]);
        // One that follows read it in the song's key, and it stays in that key.
        assert_eq!(carried(ContextMode::Follow), [(15, 60)]);
    }
}
