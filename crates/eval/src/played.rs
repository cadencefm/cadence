//! What a lane sounds at a step of the song.
//!
//! An item plays its node, or its own notes where it has some for the step. The lane and
//! the item then play those notes with their voice: a transposition, which adds, and a
//! dynamic, which multiplies. Last comes the feel, which plays every second step of the
//! song late: the item's, else the lane's, else the conductor's, and none for a chain
//! that swings itself.

use crate::driven::Moment;
use crate::notes::{struck, Sounding};
use crate::stream::{swung, Timed};
use crate::walk::{Unread, Walk, Whose};
use cadence_model::arrangement::context::VoiceParam;
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_model::arrangement::param::ContextParam;
use cadence_model::controls::{NoteControls, Stage};
use cadence_model::measures;
use cadence_music::note::Offset;
use cadence_playback::score::{Lock, Sounded};
use cadence_sound::control::MAX_NOTE_CONTROLS;

/// A dynamic this near to one leaves notes as hard as they were written.
const EVEN: f32 = 1e-6;

/// A note as a lane sounds it at a step of the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    pub offset: Offset,
    pub tones: Sounded,
    /// What it holds its rack's controls at, the innermost stage's first.
    pub locks: Vec<Lock>,
    /// The step of the item's node it was read at.
    pub node_step: i64,
    /// Whether it is one of the item's own notes for the step, played in the place of
    /// its node's.
    pub exception: bool,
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
    /// What every control stage locks on the rack of each lane that plays it.
    fn controls(&mut self) -> &NoteControls {
        let parts = self.parts;
        self.controls.get_or_insert_with(|| parts.note_controls())
    }

    /// The controls a note holds on a lane's rack: the stage nearest the lane has the
    /// say over one two stages name, and of more than a note carries, the nearest to
    /// the lane are kept.
    fn locks(&mut self, lane: &Lane, note: &Sounding<'a>) -> Vec<Lock> {
        if note.locks.is_empty() {
            return Vec::new();
        }
        let controls = self.controls();
        let mut locks: Vec<Lock> = Vec::new();
        for &(node, position) in note.locks.iter().rev() {
            let (lane, rack) = (lane.id, lane.rack);
            let Some(control) = controls.control(Stage { lane, rack, node }) else {
                continue;
            };
            let taken = locks.iter().any(|lock| lock.control() == control);
            if !taken && locks.len() < MAX_NOTE_CONTROLS {
                locks.push(Lock::new(control, position));
            }
        }
        locks.reverse();
        locks
    }

    /// How late a lane plays an item at a song step of a stretch it shows over, were
    /// the step one that is played late.
    fn feel(&mut self, lane: &Lane, shown: &Shown<'a>, song_step: u32) -> f64 {
        let laid = shown.laid;
        let Some(play) = laid.item().play() else {
            return 0.0;
        };
        let scope = self.parts.scope_of(&laid, u64::from(song_step));
        if !self.takes(play.node, &scope).feel {
            return 0.0;
        }
        let moment = Moment::Step(u64::from(song_step));
        let param = VoiceParam::Feel;
        let item = laid.item().id();
        let own = [
            ContextParam::Item { item, param },
            ContextParam::Lane {
                lane: lane.id,
                param,
            },
        ];
        let mut own = own.into_iter();
        let feel = own.find_map(|at| self.value(at.into(), moment));
        let feel = feel.unwrap_or_else(|| self.conducted_feel(&scope, moment));
        f64::from(measures::SWING.span().clamp(feel))
    }

    /// The notes of an item at a song step of a stretch it shows over, with the
    /// lane's and the item's voice and before any feel.
    fn voiced(
        &mut self,
        lane: &Lane,
        shown: &Shown<'a>,
        song_step: u32,
    ) -> Result<Vec<Voiced<'a>>, Unread> {
        let laid = shown.laid;
        let whose = Whose::Item {
            laid,
            from: shown.from,
        };
        let at = i64::from(song_step);
        let played = laid.item().play().zip(laid.node_time(at));
        let seat = self.seat(whose, u64::from(song_step));
        let (Some((play, node_step)), Some(seat)) = (played, seat) else {
            return Ok(Vec::new());
        };
        let own = laid.step_at(at).and_then(|step| play.exceptions.at(step));
        let notes = match own {
            Some(notes) => struck(notes, play.node, node_step, None, &seat.place),
            None => self.notes(play.node, node_step, &seat)?,
        };
        let moment = Moment::Step(u64::from(song_step));
        let item = laid.item().id();
        let mut set = |param| {
            let lane = ContextParam::Lane {
                lane: lane.id,
                param,
            };
            let item = ContextParam::Item { item, param };
            [lane, item].map(|at| self.value(at.into(), moment))
        };
        let transpose = set(VoiceParam::Transpose).map(|by| by.map_or(0, |by| by.round() as i32));
        let transpose: i32 = transpose.iter().sum();
        let dynamics = set(VoiceParam::Dynamics).map(|share| share.unwrap_or(1.0));
        let dynamics: f32 = dynamics.iter().product();
        let voiced = notes.into_iter().map(|note| {
            let note = note.transposed(transpose);
            let even = (dynamics - 1.0).abs() <= EVEN;
            Voiced {
                note: if even { note } else { note.played_at(dynamics) },
                node_step,
                exception: own.is_some(),
            }
        });
        Ok(voiced.collect())
    }

    /// What an item sounds on its lane at a song step of a stretch it shows over.
    /// Every second step of the song is played late by the feel, and what that pushes
    /// past the end of its step sounds in the next, where the stretch reaches it.
    pub fn played(
        &mut self,
        lane: &Lane,
        shown: &Shown<'a>,
        song_step: u32,
    ) -> Result<Vec<Played>, Unread> {
        let late = song_step % 2 == 1;
        let now = self.voiced(lane, shown, song_step)?;
        let (by, before) = if late {
            (self.feel(lane, shown, song_step), None)
        } else if song_step > shown.from {
            let by = self.feel(lane, shown, song_step - 1);
            let pushed = by > 0.0;
            let before = pushed.then(|| self.voiced(lane, shown, song_step - 1));
            (0.0, before.transpose()?.map(|before| (before, by)))
        } else {
            (0.0, None)
        };
        let heard = swung(late, now, by, before);
        let played = heard.into_iter().map(|voiced| Played {
            offset: voiced.note.offset,
            tones: voiced.note.sounded(),
            locks: self.locks(lane, &voiced.note),
            node_step: voiced.node_step,
            exception: voiced.exception,
        });
        Ok(played.collect())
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
