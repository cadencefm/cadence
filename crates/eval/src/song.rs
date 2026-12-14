//! A song compiled: everything it plays from its first step to its last, and the
//! sound it plays it with.

use crate::driven::Moment;
use crate::played::Played;
use crate::sound::{sound, Readers};
use crate::walk::{Unread, Walk};
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_music::note::NoteGate;
use cadence_playback::score::{self, Builder, Score, Span, Tempo};
use cadence_playback::sound::{Sound, Undriven};
use cadence_sound::mixer::LiveFlags;
use std::ops::Range;

/// Why a song did not compile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Uncompiled {
    /// A node could not be read.
    Unread(Unread),
    /// Something that moves could not be given to the sound.
    Undriven(Undriven),
    /// The score did not take what it was given.
    Refused(score::Refused),
    /// A score given a new sound covers another stretch of the transport than the one
    /// the sound was made for.
    Elsewhere,
}

impl From<Unread> for Uncompiled {
    fn from(why: Unread) -> Self {
        Self::Unread(why)
    }
}

impl From<Undriven> for Uncompiled {
    fn from(why: Undriven) -> Self {
        Self::Undriven(why)
    }
}

impl From<score::Refused> for Uncompiled {
    fn from(why: score::Refused) -> Self {
        Self::Refused(why)
    }
}

impl std::fmt::Display for Uncompiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unread(why) => why.fmt(f),
            Self::Undriven(why) => why.fmt(f),
            Self::Refused(why) => why.fmt(f),
            Self::Elsewhere => f.write_str("the score covers another stretch of the transport"),
        }
    }
}

impl std::error::Error for Uncompiled {}

/// Where a note of the song is struck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot<'a> {
    pub lane: &'a Lane,
    /// The stretch of the lane its item shows over.
    pub shown: Shown<'a>,
    pub song_step: u32,
    /// Which of the notes the item strikes in that step it is, the first being 0. It
    /// names the note for as long as the song is not changed.
    pub nth: usize,
}

impl<'a> Walk<'a> {
    /// What lanes play over a stretch of the song, whether or not they are heard: each
    /// note an item strikes there and where. In the order of the lanes given, then of
    /// the song, then as played.
    pub fn over<E: From<Unread>>(
        &mut self,
        lanes: impl IntoIterator<Item = &'a Lane>,
        steps: Range<u32>,
        mut each: impl FnMut(Spot<'a>, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        let lay = self.parts.lay();
        for lane in lanes {
            for shown in lay.lane(lane.id) {
                let within = shown.from.max(steps.start)..shown.until.min(steps.end);
                if within.is_empty() {
                    continue;
                }
                for song_step in within {
                    let played = self.played(lane, shown, song_step)?;
                    for (nth, played) in played.into_iter().enumerate() {
                        let spot = Spot {
                            lane,
                            shown: *shown,
                            song_step,
                            nth,
                        };
                        each(spot, played)?;
                    }
                }
                self.forget();
            }
        }
        Ok(())
    }

    /// Every note the song sounds, in the order of its lanes. A lane that is muted, or
    /// silenced by another's solo, sounds nothing.
    pub fn sung<E: From<Unread>>(
        &mut self,
        flags: &LiveFlags,
        each: impl FnMut(Spot<'a>, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        let lanes = self.parts.arrangement.lanes().iter();
        let heard = lanes.filter(|lane| flags.lane_enabled(lane.id));
        self.over(heard, 0..u32::MAX, each)
    }

    /// The notes of lanes that sound in a stretch of the song, whether or not the lanes
    /// are heard: those struck in it, and those struck before it that are still held
    /// when it begins.
    pub fn sounding<E: From<Unread>>(
        &mut self,
        lanes: impl IntoIterator<Item = &'a Lane>,
        steps: Range<u32>,
        mut each: impl FnMut(Spot<'a>, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        // Nothing struck further back than the longest gate is still held.
        let reach = NoteGate::MAX.as_f32().ceil() as u32;
        let begins = steps.start;
        self.over(
            lanes,
            begins.saturating_sub(reach)..steps.end,
            |spot, played| {
                let gates = played.tones.iter().map(|tone| tone.gate.as_f32());
                let held = f64::from(gates.fold(0.0, f32::max));
                let struck = f64::from(spot.song_step) + f64::from(played.offset.get());
                if spot.song_step >= begins || struck + held > f64::from(begins) {
                    each(spot, played)?;
                }
                Ok(())
            },
        )
    }

    /// The tempo each step of the song is played at, and the sound it is played with.
    fn tempo_and_sound(&mut self, flags: &LiveFlags) -> Result<(Tempo, Sound), Undriven> {
        let parts = self.parts;
        let steps = parts.steps().max(1) as usize;
        let every = |slot| (0, Moment::Step(slot as u64));
        let sound = sound(&mut Readers::one(self), flags, steps, every)?;
        let tempo = (0..steps).map(|step| self.tempo(step as u64));
        Ok((Tempo::stepped(parts.song.tempo, tempo.collect()), sound))
    }

    /// A score of the song at the tempo and with the sound the song has now, its notes
    /// left as they were read. It is for a change that leaves every note as it was:
    /// nothing here reads the notes again to find out.
    pub fn resounded(&mut self, score: &Score, flags: &LiveFlags) -> Result<Score, Uncompiled> {
        let Span::Song { .. } = score.span() else {
            return Err(Uncompiled::Elsewhere);
        };
        let (tempo, sound) = self.tempo_and_sound(flags)?;
        Ok(score.played_with(tempo, sound)?)
    }

    /// The song as a score: every step of it, at the tempo each is played at.
    pub fn song(&mut self, flags: &LiveFlags) -> Result<Score, Uncompiled> {
        let parts = self.parts;
        let (tempo, sound) = self.tempo_and_sound(flags)?;
        let (steps, flags) = (sound.steps(), sound.flags().clone());
        let span = Span::Song {
            end: parts.song.end,
        };
        let lanes = parts.arrangement.lanes().iter().map(|lane| lane.id);
        let mut builder = Builder::new(span, steps, tempo, sound, lanes)?;
        self.sung(&flags, |spot, played: Played| {
            let lane = spot.lane;
            let (slot, lane_id) = (spot.song_step as usize, Some(lane.id));
            let Played { offset, tones, .. } = played;
            builder.play(slot, lane.rack, lane_id, offset, tones, &played.locks)?;
            Ok::<(), Uncompiled>(())
        })?;
        Ok(builder.finish()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{band, degree, held_for, item, item_id, n, notes, LANE, RACK};
    use cadence_id::id;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_model::arrangement::item::Play;
    use cadence_model::arrangement::param::ContextParam;
    use cadence_model::arrangement::section::{Instance, Section, SettingsRef};
    use cadence_model::arrangement::Edit as Arrange;
    use cadence_model::project::{Edit, Project};
    use cadence_notation::name;
    use cadence_sound::filter_grooves::GrooveBank;

    fn compiled(project: &Project, flags: &LiveFlags) -> Score {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        walk.song(flags).expect("the song compiles")
    }

    fn events(score: &Score) -> usize {
        (0..score.steps())
            .map(|slot| score.events_in(slot).len())
            .sum()
    }

    #[test]
    fn the_built_in_sketch_plays_its_three_racks_over_sixteen_bars() {
        let sketch = Project::sketch();
        let score = compiled(&sketch, &LiveFlags::default());
        let sounding: Vec<u64> = score.sounding().iter().map(|rack| rack.get()).collect();
        assert_eq!((score.steps(), events(&score)), (256, 352));
        assert_eq!(sounding, [1, 2, 3]);
        assert!(score.tempo().is_steady());
        assert_eq!(score.sound().mixed().len(), 1);
    }

    /// A band that plays a note on every step of its first bar.
    fn playing() -> Project {
        let every = (1, notes(1, &[(0, degree(1))]));
        let made = band([every]).edited([item(1, Play::of(n(1)), 0, 16)]);
        made.unwrap()
    }

    #[test]
    fn a_lane_that_is_muted_or_silenced_by_a_solo_sounds_nothing() {
        let project = playing();
        let mut muted = LiveFlags::default();
        muted.muted_lanes.insert(LANE);
        let mut elsewhere = LiveFlags::default();
        elsewhere.solo_lanes.insert(id!(LaneId(9)));
        assert_eq!(events(&compiled(&project, &LiveFlags::default())), 16);
        assert_eq!(events(&compiled(&project, &muted)), 0);
        // A solo on a lane that is gone silences nothing.
        assert_eq!(events(&compiled(&project, &elsewhere)), 16);
        let score = compiled(&project, &LiveFlags::default());
        let event = &score.events_in(0)[0];
        let rack = score.sound().rack(event.rack()).map(|rack| rack.id());
        assert_eq!((rack, event.lane()), (Some(RACK), Some(LANE)));
    }

    /// The song step, which note of the step, and the pitch of each note read.
    fn read(spots: &[(Spot<'_>, Played)]) -> Vec<(u32, usize, u8)> {
        let read = spots.iter().map(|(spot, played)| {
            let pitch = played.tones.lead().pitch.get();
            (spot.song_step, spot.nth, pitch)
        });
        read.collect()
    }

    #[test]
    fn a_lane_is_read_over_a_stretch_whether_or_not_it_is_heard() {
        // Two notes in the first step and one in the third, played twice over.
        let written = [(0, degree(1)), (0, degree(3)), (2, degree(5))];
        let edits = [item(1, Play::of(n(1)), 0, 8)];
        let project = band([(1, notes(4, &written))]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let lanes = project.arrangement().lanes();
        let mut spots = Vec::new();
        let each = |spot, played| {
            spots.push((spot, played));
            Ok::<(), Unread>(())
        };
        walk.over(lanes, 2..5, each).unwrap();
        // The second note of a step is told from the first by its place in the step.
        assert_eq!(read(&spots), [(2, 0, 67), (4, 0, 60), (4, 1, 64)]);
        let item = spots[0].0.shown.laid.item().id();
        assert_eq!((item, spots[0].0.shown.from), (item_id(1), 0));

        // The song sounds nothing of a muted lane, which is still there to be read.
        let mut muted = LiveFlags::default();
        muted.muted_lanes.insert(LANE);
        let mut sung = 0;
        let count = |_, _| {
            sung += 1;
            Ok::<(), Unread>(())
        };
        walk.sung(&muted, count).unwrap();
        assert_eq!(sung, 0);
    }

    #[test]
    fn a_note_struck_before_a_stretch_sounds_in_it_while_it_is_held() {
        // A note held for six steps, a short one after it, and one in the stretch.
        let written = [(0, held_for(1, 6.0)), (1, degree(2)), (5, degree(3))];
        let edits = [item(1, Play::of(n(1)), 0, 8)];
        let project = band([(1, notes(8, &written))]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let lanes = project.arrangement().lanes();
        let mut spots = Vec::new();
        let each = |spot, played| {
            spots.push((spot, played));
            Ok::<(), Unread>(())
        };
        walk.sounding(lanes, 4..8, each).unwrap();
        assert_eq!(read(&spots), [(0, 0, 60), (5, 0, 64)]);
    }

    #[test]
    fn a_song_is_played_at_the_tempo_of_each_of_its_steps() {
        let section = id!(SectionId(1));
        let tempo = ContextParam::Conductor {
            at: SettingsRef::Section(section),
            param: ConductorParam::Tempo,
        };
        let edits = [
            Edit::set(Address::Song(ConductorParam::Tempo), 120.0),
            Arrange::AddSection(Section::new(section, name!("Slow"), 4)).into(),
            Arrange::AddInstance(Instance::new(id!(InstanceId(1)), section, 4)).into(),
            Edit::set(tempo.into(), 90.0),
        ];
        let project = playing().edited(edits).unwrap();
        let score = compiled(&project, &LiveFlags::default());
        let at = |slot| score.tempo().at(slot).as_f64();
        assert_eq!([at(3), at(4), at(7), at(8)], [120.0, 90.0, 90.0, 120.0]);
        assert_eq!(score.tempo().base().as_f64(), 120.0);
    }
}
