//! A song compiled: everything it plays from its first step to its last, and the
//! sound it plays it with.

use crate::driven::Moment;
use crate::played::Played;
use crate::sound::{sound, Readers};
use crate::walk::{Unread, Walk};
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_playback::score::{self, Builder, Score, Span, Tempo};
use cadence_playback::sound::{Sound, Undriven};
use cadence_sound::mixer::LiveFlags;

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

impl<'a> Walk<'a> {
    /// Every note the song sounds, in the order of its lanes, then of what shows on
    /// each, then of its steps: the lane, the stretch its item shows over, the song
    /// step and the note. A lane that is muted, or silenced by another's solo, sounds
    /// nothing.
    pub fn sung<E: From<Unread>>(
        &mut self,
        flags: &LiveFlags,
        mut each: impl FnMut(&'a Lane, &Shown<'a>, u32, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        let parts = self.parts;
        let lay = parts.lay();
        for lane in parts.arrangement.lanes() {
            if !flags.lane_enabled(lane.id) {
                continue;
            }
            for shown in lay.lane(lane.id) {
                for song_step in shown.from..shown.until {
                    for played in self.played(lane, shown, song_step)? {
                        each(lane, shown, song_step, played)?;
                    }
                }
                self.forget();
            }
        }
        Ok(())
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
        self.sung(&flags, |lane, _, song_step, played: Played| {
            let (slot, lane_id) = (song_step as usize, Some(lane.id));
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
    use crate::fixture::{band, degree, item, n, notes, LANE, RACK};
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
