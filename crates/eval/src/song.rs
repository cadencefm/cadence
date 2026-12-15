//! A song compiled: everything it plays from its first step to its last, and the
//! sound it plays it with.

use crate::driven::Moment;
use crate::played::{ItemPlayed, Played};
use crate::sound::{sound, Readers};
use crate::walk::{Unread, Walk};
use cadence_id::{LaneId, RackId};
use cadence_model::arrangement::laid::Shown;
use cadence_model::arrangement::lane::Lane;
use cadence_music::note::NoteGate;
use cadence_playback::score::{self, Builder, Score, Span, Start, Tempo};
use cadence_playback::sound::{Sound, Undriven};
use cadence_sound::mixer::LiveFlags;
use std::ops::Range;

/// Who plays a reading of notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    /// A lane: what is written for it, or what is launched over it.
    Lane(LaneId),
    /// A node auditioned on a rack.
    Audition(RackId),
}

/// What a player sounds at a step, which could not be read. The step is of the song in
/// a song and of the transport in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unplayed {
    pub by: Player,
    pub step: u64,
    pub why: Unread,
}

/// Why a song did not compile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Uncompiled {
    /// What a lane or an audition plays could not be read.
    Unplayed(Unplayed),
    /// The tempo, or something that moves the sound, could not be read.
    Unread(Unread),
    /// Something that moves could not be given to the sound.
    Undriven(Undriven),
    /// The score is not made, or not played with a new tempo and sound.
    Refused(score::Refused),
    /// The score does not take a note played at a step: a song step, or a transport
    /// step of a window.
    Untaken { step: u64, why: score::Untaken },
    /// A score given a new sound covers another stretch of the transport than the one
    /// the sound was made for.
    Elsewhere,
}

impl Uncompiled {
    /// What a score refuses of a note played at a step, the song's or the transport's,
    /// said of that step.
    pub(crate) fn played_at(step: u64) -> impl Fn(score::Untaken) -> Self {
        move |why| Self::Untaken { step, why }
    }
}

impl From<Unread> for Uncompiled {
    fn from(why: Unread) -> Self {
        Self::Unread(why)
    }
}

impl From<Unplayed> for Uncompiled {
    fn from(why: Unplayed) -> Self {
        Self::Unplayed(why)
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

/// Where a note of the song sounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot<'a> {
    pub lane: &'a Lane,
    /// The stretch of the lane the item that plays it shows over.
    pub shown: Shown<'a>,
    /// The step it is written on. The feel may play it so late that it starts in
    /// whatever is played after.
    pub song_step: u32,
    /// Which of the notes the stretch sounds in that step it is, the first being 0. It
    /// names the note for as long as the song is not changed.
    pub nth: usize,
}

impl<'a> Walk<'a> {
    /// What lanes play over a stretch of the song, whether or not they are heard: each
    /// note an item strikes there and where. In the order of the lanes given, then of
    /// the song, then as played.
    pub(crate) fn over<E: From<Unplayed>>(
        &mut self,
        lanes: impl IntoIterator<Item = &'a Lane>,
        steps: Range<u32>,
        mut each: impl FnMut(Spot<'a>, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        let song = u32::try_from(self.steps).unwrap_or(u32::MAX);
        let steps = steps.start..steps.end.min(song);
        for lane in lanes {
            for song_step in steps.clone() {
                let unplayed = |why| Unplayed {
                    by: Player::Lane(lane.id),
                    step: song_step.into(),
                    why,
                };
                let mut counted = None;
                let mut nth = 0;
                let played = self.played(lane, song_step).map_err(unplayed)?;
                for ItemPlayed { shown, played, .. } in played {
                    if counted != Some(shown) {
                        (counted, nth) = (Some(shown), 0);
                    }
                    let spot = Spot {
                        lane,
                        shown,
                        song_step,
                        nth,
                    };
                    each(spot, played)?;
                    nth += 1;
                }
            }
        }
        Ok(())
    }

    /// Every note the song sounds, in the order of its lanes. A lane that is muted, or
    /// silenced by another's solo, sounds nothing.
    pub(crate) fn sung<E: From<Unplayed>>(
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
    pub fn sounding<E: From<Unplayed>>(
        &mut self,
        lanes: impl IntoIterator<Item = &'a Lane>,
        steps: Range<u32>,
        mut each: impl FnMut(Spot<'a>, Played) -> Result<(), E>,
    ) -> Result<(), E> {
        // Nothing struck further back than the latest start and the longest gate is
        // still held.
        let reach = (Start::LATEST.steps() + NoteGate::MAX.as_f32()).ceil() as u32;
        let begins = steps.start;
        self.over(
            lanes,
            begins.saturating_sub(reach)..steps.end,
            |spot, played| {
                let gates = played.tones.iter().map(|tone| tone.gate.as_f32());
                let held = f64::from(gates.fold(0.0, f32::max));
                let struck = f64::from(spot.song_step) + f64::from(played.start.steps());
                if spot.song_step >= begins || struck + held > f64::from(begins) {
                    each(spot, played)?;
                }
                Ok(())
            },
        )
    }

    /// The tempo each step of the song is played at, and the sound it is played with.
    fn tempo_and_sound(&mut self, flags: &LiveFlags) -> Result<(Tempo, Sound), Uncompiled> {
        let parts = self.parts;
        let steps = parts.steps().max(1) as usize;
        let every = |slot| (0, Moment::Step(slot as u64));
        let sound = sound(&mut Readers::one(self), flags, steps, every)?;
        let tempo = (0..steps).map(|step| self.tempo(step as u64));
        let tempo = tempo.collect::<Result<_, _>>()?;
        Ok((Tempo::stepped(parts.song.tempo, tempo), sound))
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
            let (lane, step) = (spot.lane, u64::from(spot.song_step));
            let (slot, lane_id) = (spot.song_step as usize, Some(lane.id));
            let Played { start, tones, .. } = played;
            let played = builder.play(slot, lane.rack, lane_id, start, tones, &played.locks);
            played.map_err(Uncompiled::played_at(step))
        })?;
        Ok(builder.finish()?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fixture::{
        at, band, band_on, curve, degree, held_for, instance, item, item_id, n, notes, rhythm,
        section, section_id, stage, unfinished, LANE, RACK,
    };
    use crate::memory::{Memory, MOST_HELD};
    use crate::walk::MOST_WORK;
    use cadence_id::{id, SectionId};
    use cadence_model::address::{Address, Target};
    use cadence_model::arrangement::context::{ConductorParam, VoiceParam};
    use cadence_model::arrangement::item::{Item, Play, What};
    use cadence_model::arrangement::param::ContextParam;
    use cadence_model::arrangement::section::SettingsRef;
    use cadence_model::arrangement::{Edit as Arrange, SheetRef};
    use cadence_model::controls::{Stage, Why};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::node::Body;
    use cadence_model::material::transform::{ControlName, NodeParam, Transform};
    use cadence_model::project::{Edit, Project};
    use cadence_music::curve::ValueMode;
    use cadence_music::note::{Note, Tone, Tones, Velocity};
    use cadence_music::pitch::Pitch;
    use cadence_music::tempo::BarCount;
    use cadence_notation::name;
    use cadence_playback::score::Lock;
    use cadence_sound::control::MAX_NOTE_CONTROLS;
    use cadence_sound::filter_grooves::GrooveBank;
    use cadence_sound::instrument::Instrument;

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
        let event = score.events_in(0).next().unwrap();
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
    fn a_note_the_feel_plays_past_its_step_is_spotted_on_the_step_and_item_that_strike_it() {
        let late = (1, notes(2, &[(1, at(degree(1), 0.8))]));
        let other = (2, notes(1, &[(0, degree(3))]));
        let edits = [
            item(1, Play::of(n(1)), 0, 2),
            item(2, Play::of(n(2)), 2, 2),
            Edit::set(Address::Song(ConductorParam::Feel), 0.4),
        ];
        let spotted = |project: &Project| {
            let grooves = GrooveBank::empty();
            let mut walk = Walk::new(project.parts(), &grooves);
            let mut spots = Vec::new();
            let each = |spot: Spot<'_>, played: Played| {
                let at = (played.start.steps() * 100.0).round() as u32;
                let pitch = played.tones.lead().pitch.get();
                let item = spot.shown.laid.item().id();
                spots.push((item, spot.song_step, spot.nth, at, pitch));
                Ok::<(), Unplayed>(())
            };
            walk.over(project.arrangement().lanes(), 1..3, each)
                .unwrap();
            spots
        };
        let project = band([late.clone(), other]).edited(edits).unwrap();
        let read = spotted(&project);
        assert_eq!(
            read,
            [(item_id(1), 1, 0, 120, 60), (item_id(2), 2, 0, 0, 64)]
        );
        // Where nothing shows after it, it is spotted all the same.
        let edits = [
            item(1, Play::of(n(1)), 0, 2),
            Edit::set(Address::Song(ConductorParam::Feel), 0.4),
        ];
        let alone = band([late]).edited(edits).unwrap();
        assert_eq!(spotted(&alone), [(item_id(1), 1, 0, 120, 60)]);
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
            Ok::<(), Unplayed>(())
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
            Ok::<(), Unplayed>(())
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
            Ok::<(), Unplayed>(())
        };
        walk.sounding(lanes, 4..8, each).unwrap();
        assert_eq!(read(&spots), [(0, 0, 60), (5, 0, 64)]);
    }

    #[test]
    fn a_note_the_feel_plays_late_is_held_from_where_it_starts() {
        // Held for the longest a note is, from a fifth of the way into the step after
        // the one it is written on: still held a little into step 66.
        let late = at(held_for(1, NoteGate::MAX.as_f32()), 0.8);
        let edits = [
            item(1, Play::of(n(1)), 0, 80),
            Edit::set(Address::Song(ConductorParam::Feel), 0.4),
        ];
        let project = band([(1, notes(80, &[(1, late)]))]).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let held = |from: u32| {
            let mut walk = Walk::new(project.parts(), &grooves);
            let lanes = project.arrangement().lanes();
            let mut spots = Vec::new();
            let each = |spot, played| {
                spots.push((spot, played));
                Ok::<(), Unplayed>(())
            };
            walk.sounding(lanes, from..from + 2, each).unwrap();
            read(&spots)
        };
        assert_eq!(held(66), [(1, 0, 60)]);
        assert_eq!(held(67), []);
    }

    #[test]
    fn a_song_is_played_at_the_tempo_of_each_of_its_steps() {
        let tempo = ContextParam::Conductor {
            at: SettingsRef::Section(section_id(1)),
            param: ConductorParam::Tempo,
        };
        let edits = [
            Edit::set(Address::Song(ConductorParam::Tempo), 120.0),
            section(1, 4),
            instance(1, 1, 4),
            Edit::set(tempo.into(), 90.0),
        ];
        let project = playing().edited(edits).unwrap();
        let score = compiled(&project, &LiveFlags::default());
        let at = |slot| score.tempo().at(slot).as_f64();
        assert_eq!([at(3), at(4), at(7), at(8)], [120.0, 90.0, 90.0, 120.0]);
        assert_eq!(score.tempo().base().as_f64(), 120.0);
    }

    fn compiled_holding(project: &Project, held: &[(Target, f32)]) -> Score {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::holding(project.parts(), &grooves, held);
        walk.song(&LiveFlags::default()).expect("the song compiles")
    }

    /// The pitch of the one note of each step of a stretch of the song.
    fn pitches(score: &Score, steps: Range<usize>) -> Vec<u8> {
        let pitch = |slot| {
            let [event] = score.events_in(slot).collect::<Vec<_>>()[..] else {
                panic!("one note in step {slot}");
            };
            event.tones().lead().pitch.get()
        };
        steps.map(pitch).collect()
    }

    #[test]
    fn an_item_that_starts_before_its_instance_reads_its_node_round_from_below_its_first_step() {
        let written = [1, 2, 3, 4, 5].map(degree);
        let written: Vec<_> = (0..).zip(written).collect();
        // A curve of three steps that makes the second, fourth and sixth degrees.
        let points = [(0, 1.0), (1, 3.0), (2, 5.0)];
        let made = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: NoteGate::new(0.4).unwrap(),
        };
        let nodes = [
            (1, notes(5, &written)),
            (2, rhythm("xxxx")),
            (3, curve(ValueUnit::Degrees, ValueMode::Hold, 3, &points)),
            (4, stage(made, 3, &[2])),
        ];
        let band = band(nodes);
        // An item of a section that begins at step 16: it starts three steps before
        // the instance and reads its node two steps behind the section's clock.
        let sounded = |node| {
            let play = Play {
                offset: -2,
                ..Play::in_section(n(node))
            };
            let item = Item::new(item_id(1), LANE, -3, 7, What::Play(play)).unwrap();
            let at = SheetRef::Section(section_id(1));
            let edits = [
                section(1, 16),
                instance(1, 1, 16),
                Arrange::AddItem { at, item }.into(),
            ];
            let project = band.edited(edits);
            let score = compiled(&project.unwrap(), &LiveFlags::default());
            assert_eq!(events(&score), 7);
            pitches(&score, 13..20)
        };
        // At step 13 of the song the node is five steps before its first: a node of
        // five steps is at its first step there, and one of three at its second.
        assert_eq!(sounded(1), [60, 62, 64, 65, 67, 60, 62]);
        assert_eq!(sounded(4), [65, 69, 62, 65, 69, 62, 65]);
    }

    #[test]
    fn a_hand_on_a_stage_that_scales_velocity_is_heard_and_stops_at_full_velocity() {
        let tone = |number, velocity| Tone {
            pitch: Pitch::degree(number),
            velocity: Velocity::new(velocity).unwrap(),
            gate: NoteGate::new(1.0).unwrap(),
        };
        let chord = Note {
            tones: Tones::new(&[tone(1, 0.8), tone(3, 0.6)]).unwrap(),
            ..degree(1)
        };
        let nodes = [
            (1, notes(4, &[(0, chord), (1, held_for(2, 1.0))])),
            (2, stage(Transform::Velocity { scale: 0.5 }, 1, &[])),
        ];
        let project = band(nodes).edited([item(1, Play::of(n(2)), 0, 4)]);
        let project = project.unwrap();
        let scale = Address::Node {
            node: n(2),
            param: NodeParam::Velocity,
        };
        // How hard each tone of the first step is played, in thousandths.
        let struck = |held: &[(Target, f32)]| {
            let score = compiled_holding(&project, held);
            let [event] = score.events_in(0).collect::<Vec<_>>()[..] else {
                panic!("one note in the first step");
            };
            let thousandths = |tone: &Tone<_>| (tone.velocity.as_f32() * 1000.0).round() as u32;
            event.tones().iter().map(thousandths).collect::<Vec<_>>()
        };
        assert_eq!(struck(&[]), [400, 300]);
        // Half as hard again, the first tone would be past as hard as a tone is played.
        let half_again = NodeParam::Velocity.spec().normalize(1.5);
        assert_eq!(struck(&[(scale.into(), half_again)]), [1000, 900]);
    }

    const FAST: SectionId = id!(SectionId(1));

    /// Two bars at 120 to the minute, the second of them a section at 130: a soft
    /// first degree on every step, through a stage that transposes it by nothing.
    fn two_bars() -> Project {
        let soft = Note::new(Tone {
            velocity: Velocity::new(0.5).unwrap(),
            ..degree(1).tones.lead()
        });
        let nodes = [
            (1, notes(2, &[(0, soft), (1, soft)])),
            (2, stage(Transform::Transpose { semitones: 0 }, 1, &[])),
        ];
        let tempo = ContextParam::Conductor {
            at: SettingsRef::Section(FAST),
            param: ConductorParam::Tempo,
        };
        let edits = [
            Edit::set(Address::Song(ConductorParam::Tempo), 120.0),
            item(1, Play::of(n(2)), 0, 32),
            section(1, 16),
            instance(1, 1, 16),
            Edit::set(tempo.into(), 130.0),
        ];
        band(nodes).edited(edits).unwrap()
    }

    /// What two bars sound with hands on them: the pitch of the note of the second
    /// step, how hard it is played and how late in its step in thousandths, and the
    /// tempo of each bar in tenths of a beat a minute.
    fn second_step(held: &[(Target, f32)]) -> ((u8, u32, u32), [u32; 2]) {
        let score = compiled_holding(&two_bars(), held);
        let [event] = score.events_in(1).collect::<Vec<_>>()[..] else {
            panic!("one note in the second step");
        };
        let lead = event.tones().lead();
        let thousandths = |value: f32| (value * 1000.0).round() as u32;
        let note = (
            lead.pitch.get(),
            thousandths(lead.velocity.as_f32()),
            thousandths(event.start().steps()),
        );
        let tempo = |slot| (score.tempo().at(slot).as_f64() * 10.0).round() as u32;
        (note, [tempo(0), tempo(16)])
    }

    /// A hand that has a parameter of the two bars at a value.
    fn hand(address: Address, value: f32) -> (Target, f32) {
        let grooves = GrooveBank::empty();
        let project = two_bars();
        let spec = project.parts().spec(address, &grooves);
        let spec = spec.expect("a parameter of the two bars");
        (address.into(), spec.normalize(value))
    }

    fn an_octave_up() -> (Target, f32) {
        let transpose = Address::Node {
            node: n(2),
            param: NodeParam::Transpose,
        };
        hand(transpose, 12.0)
    }

    fn half_as_hard_again() -> (Target, f32) {
        let dynamics = ContextParam::Lane {
            lane: LANE,
            param: VoiceParam::Dynamics,
        };
        hand(dynamics.into(), 1.5)
    }

    fn swung() -> (Target, f32) {
        hand(Address::Song(ConductorParam::Feel), 0.22)
    }

    fn faster() -> (Target, f32) {
        let tempo = ContextParam::Conductor {
            at: SettingsRef::Section(FAST),
            param: ConductorParam::Tempo,
        };
        hand(tempo.into(), 150.0)
    }

    #[test]
    fn with_no_hand_on_it_a_song_sounds_what_is_written() {
        assert_eq!(second_step(&[]), ((60, 500, 0), [1200, 1300]));
    }

    #[test]
    fn a_hand_on_the_transposition_of_a_stage_is_heard_in_the_song() {
        assert_eq!(second_step(&[an_octave_up()]), ((72, 500, 0), [1200, 1300]));
    }

    #[test]
    fn a_hand_on_the_dynamics_of_a_lane_is_heard_in_the_song() {
        assert_eq!(
            second_step(&[half_as_hard_again()]),
            ((60, 750, 0), [1200, 1300])
        );
    }

    #[test]
    fn a_hand_on_the_feel_of_the_song_plays_every_second_step_late() {
        assert_eq!(second_step(&[swung()]), ((60, 500, 220), [1200, 1300]));
    }

    #[test]
    fn a_hand_on_the_tempo_of_a_section_is_the_tempo_over_its_instance() {
        assert_eq!(second_step(&[faster()]), ((60, 500, 0), [1200, 1500]));
    }

    #[test]
    fn hands_on_a_stage_a_lane_the_feel_and_a_tempo_are_heard_together() {
        let held = [an_octave_up(), half_as_hard_again(), swung(), faster()];
        assert_eq!(second_step(&held), ((72, 750, 220), [1200, 1500]));
    }

    #[test]
    fn a_note_through_one_control_stage_too_many_holds_the_sixteen_nearest_its_lane() {
        let names = [
            "cutoff",
            "pan",
            "gain",
            "resonance",
            "decay",
            "attack",
            "sustain",
            "release",
            "drive",
            "detune",
            "glide",
            "tune",
            "fine",
            "keytrack",
            "pw",
            "c1",
            "c2",
        ];
        assert_eq!(names.len(), MAX_NOTE_CONTROLS + 1);
        // Each stage holds the control it names at half, and reads the stage before
        // it: the first reads the notes, and the last is the one the lane plays.
        let locking = |name: &str, main| {
            let target = ControlName::new(name).unwrap();
            stage(Transform::Control { target }, main, &[2])
        };
        let (first, last) = (10, 10 + names.len() as u64 - 1);
        let mains = std::iter::once(1).chain(first..);
        let stages = names.iter().zip(first..).zip(mains);
        let stages = stages.map(|((name, number), main)| (number, locking(name, main)));
        let half = curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]);
        let nodes: Vec<(u64, Body)> = [(1, notes(1, &[(0, degree(1))])), (2, half)]
            .into_iter()
            .chain(stages)
            .collect();
        let project = band_on(Instrument::default_synth(), nodes);
        let project = project.edited([item(1, Play::of(n(last)), 0, 4)]);
        let project = project.expect("a song with a stage too many is still a song");

        // The stage farthest from the lane is the one too many.
        let farthest = Stage {
            lane: LANE,
            rack: RACK,
            node: n(first),
        };
        let controls = project.parts().note_controls();
        assert_eq!(controls.faults(), [(farthest, Why::TooMany)]);

        let instrument = Instrument::default_synth();
        let held = |name: &&str| Lock::new(instrument.note_control(name).unwrap(), 0.5);
        let nearest: Vec<Lock> = names[1..].iter().map(held).collect();
        assert_eq!(nearest.len(), MAX_NOTE_CONTROLS);
        let score = compiled(&project, &LiveFlags::default());
        assert_eq!(events(&score), 4);
        for slot in 0..4 {
            let [event] = score.events_in(slot).collect::<Vec<_>>()[..] else {
                panic!("one note in step {slot}");
            };
            assert_eq!(event.locks(), nearest, "step {slot}");
        }
    }
    #[test]
    fn a_song_whose_modulation_reads_what_it_moves_does_not_compile() {
        // The rack's pan follows a shifted curve, and the shift's steps follow the same
        // shifted curve.
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        use cadence_sound::mixer::{MixerParam, StripParam, StripRef};
        let pan = Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(RACK),
            param: StripParam::Pan,
        });
        let steps = Address::Node {
            node: n(2),
            param: NodeParam::ShiftSteps,
        };
        let nodes = [
            (
                1,
                curve(ValueUnit::Normalized, ValueMode::Hold, 4, &[(0, 0.5)]),
            ),
            (2, stage(Transform::Shift { steps: 0 }, 1, &[])),
        ];
        let modulation = |id, name, target: Address| {
            let node = n(2);
            let target = target.into();
            Edit::Modulations(Modulate::Add(Modulation {
                id,
                name,
                target,
                node,
            }))
        };
        let edits = [
            modulation(id!(ModulationId(1)), name!("Sway"), pan),
            modulation(id!(ModulationId(2)), name!("Loop"), steps),
        ];
        let draft = unfinished(&band(nodes), edits);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(draft.parts(), &grooves);
        let circular = Unread::Circular(Target::Param(steps));
        assert_eq!(
            walk.song(&LiveFlags::default()),
            Err(Uncompiled::Unread(circular))
        );
    }

    #[test]
    fn a_lane_whose_notes_cannot_be_read_is_refused_at_its_song_step() {
        // Each stack plays the one before it twice: the tenth strikes 512 notes.
        let mut nodes = vec![(1, notes(1, &[(0, degree(1))]))];
        for node in 2..=10 {
            nodes.push((node, stage(Transform::Stack, node - 1, &[node - 1])));
        }
        let edits = [
            item(1, Play::of(n(1)), 0, 3),
            item(2, Play::of(n(10)), 3, 2),
        ];
        let project = band(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let why = Unread::Crowded(n(10));
        let by = Player::Lane(LANE);
        let refused = Err(Uncompiled::Unplayed(Unplayed { by, step: 3, why }));
        assert_eq!(walk.song(&LiveFlags::default()), refused);
    }

    /// Notes of a long song read through stages that read the same steps many times
    /// over, and look back and forth through the song.
    pub(crate) fn recalling() -> Project {
        use cadence_model::material::transform::ArpMode;
        let arp = Transform::Arp {
            mode: ArpMode::Up,
            rate: 3,
        };
        let held: Vec<_> = (0..4)
            .map(|step| (step, held_for(step as i16 + 1, 2.5)))
            .collect();
        let nodes = [
            (1, notes(4, &held)),
            (2, stage(Transform::Stack, 1, &[1])),
            (3, stage(arp, 2, &[])),
            (4, stage(Transform::TimeScale { num: 11, den: 3 }, 3, &[])),
            (5, stage(Transform::Swing { amount: 0.25 }, 4, &[])),
            (6, stage(Transform::Reverse, 5, &[])),
            (7, stage(Transform::Stack, 6, &[3, 5])),
        ];
        let edits = [
            Edit::Song(cadence_model::song::Edit::Bars(BarCount::new(16).unwrap())),
            item(1, Play::of(n(7)), 0, 256),
        ];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn a_song_read_remembering_little_is_the_song_read_remembering_much() {
        let project = recalling();
        let (flags, grooves) = (LiveFlags::default(), GrooveBank::empty());
        let mut walk = Walk::new(project.parts(), &grooves);
        let song = walk.song(&flags).unwrap();
        assert!(song.events_in(255).count() > 0);
        // What one step of the item holds, read alone.
        let mut one = Walk::new(project.parts(), &grooves);
        let lane = &project.arrangement().lanes()[0];
        assert!(one.played(lane, 100).is_ok_and(|played| !played.is_empty()));
        let step = one.memory.held();
        assert!(step > 100, "{step}");
        for most in [1, step] {
            let mut walk = Walk::new(project.parts(), &grooves);
            walk.memory = Memory::holding(most);
            assert_eq!(walk.song(&flags), Ok(song.clone()), "{most}");
            assert!(walk.memory.peak() <= most);
            if most == step {
                assert!(walk.memory.peak() > 0);
            }
        }
    }

    /// Reads a thousand song steps of a node stretched three times over by sixteen, each
    /// with what it gives, and says the most what is remembered held at once.
    fn remembered_at_most(mut nodes: Vec<(u64, Body)>, each: Result<usize, Unread>) -> usize {
        for node in 3..=5 {
            let stretch = Transform::TimeScale { num: 16, den: 1 };
            nodes.push((node, stage(stretch, node - 1, &[])));
        }
        let edits = [
            Edit::Song(cadence_model::song::Edit::Bars(BarCount::new(63).unwrap())),
            item(1, Play::of(n(5)), 0, 1000),
        ];
        let project = band(nodes).edited(edits).unwrap();
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let lane = &project.arrangement().lanes()[0];
        for step in 0..1000 {
            let read = walk.played(lane, step).map(|played| played.len());
            assert_eq!(read, each, "{step}");
        }
        walk.memory.peak()
    }

    #[test]
    fn what_is_remembered_of_a_sparse_node_read_fast_never_passes_its_most() {
        // One note in 1024 steps, read 4096 steps a step.
        let nodes = vec![
            (1, notes(1024, &[(0, degree(1))])),
            (2, stage(Transform::Shift { steps: 0 }, 1, &[])),
        ];
        let peak = remembered_at_most(nodes, Ok(4));
        assert!(peak <= MOST_HELD && peak > MOST_HELD / 2, "{peak}");
    }

    #[test]
    fn what_is_remembered_of_a_chord_thinned_to_nothing_and_read_fast_never_passes_its_most() {
        // A chord of 256 notes a chance lets none of through, read 4096 steps a step:
        // each step costs past the limit, and is refused.
        let chord: Vec<_> = (0..256)
            .map(|nth| (0, at(degree(1 + (nth % 7) as i16), nth as f32 / 256.0)))
            .collect();
        let chance = Transform::Chance {
            probability: 0.0,
            seed: 1,
        };
        let nodes = vec![(1, notes(1, &chord)), (2, stage(chance, 1, &[]))];
        let peak = remembered_at_most(nodes, Err(Unread::TooCostly(n(1))));
        assert!(peak <= MOST_HELD && peak > MOST_HELD / 2, "{peak}");
    }

    /// What reading what the lane plays at song step 100 costs, cold.
    fn lane_cost(project: &Project) -> (Result<usize, Unread>, u64) {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let lane = &project.arrangement().lanes()[0];
        let (read, cost) = walk.costed(|walk| walk.played(lane, 100));
        (read.map(|played| played.len()), cost)
    }

    /// A lane playing `node` of these over 16 bars.
    fn lane_of(nodes: Vec<(u64, Body)>, node: u64) -> Project {
        let edits = [
            Edit::Song(cadence_model::song::Edit::Bars(BarCount::new(16).unwrap())),
            item(1, Play::of(n(node)), 0, 256),
        ];
        band(nodes).edited(edits).unwrap()
    }

    #[test]
    fn ordinary_shapes_cost_well_within_the_limit() {
        use cadence_model::material::transform::ArpMode;
        use cadence_music::note::Retrigger;
        let arp = |rate| Transform::Arp {
            mode: ArpMode::Up,
            rate,
        };
        let chord = |length| {
            let tones: Vec<_> = (0..3)
                .map(|nth| Tone {
                    pitch: Pitch::degree(1 + 2 * nth),
                    ..degree(1).tones.lead()
                })
                .collect();
            let chord = Note::new(tones[0]);
            let chord = Note {
                tones: Tones::new(&tones).unwrap(),
                ..chord
            };
            notes(length, &[(0, chord)])
        };
        // Six notes strummed across a step, each struck four times, twice as fast.
        let strum: Vec<_> = (0..6)
            .map(|nth| {
                let note = at(degree(1 + nth as i16), nth as f32 / 12.0);
                let note = Note {
                    retrigger: Retrigger::new(4).unwrap(),
                    ..note
                };
                (0, note)
            })
            .collect();
        let strummed = vec![
            (1, notes(2, &strum)),
            (2, stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[])),
        ];
        // Four voices of a swung arpeggio, each two steps after the one before.
        let mut canon = vec![
            (1, chord(4)),
            (2, stage(arp(4), 1, &[])),
            (3, stage(Transform::Swing { amount: 0.25 }, 2, &[])),
        ];
        for voice in 4..=6 {
            let steps = 2 * (voice as i32 - 3);
            canon.push((voice, stage(Transform::Shift { steps }, 3, &[])));
        }
        canon.push((7, stage(Transform::Stack, 3, &[4, 5, 6])));
        // An arpeggio four times as fast, through four stages that each read two steps.
        let mut quick = vec![
            (1, chord(4)),
            (2, stage(arp(4), 1, &[])),
            (3, stage(Transform::TimeScale { num: 4, den: 1 }, 2, &[])),
        ];
        let twice = [
            Transform::Swing { amount: 0.25 },
            Transform::Ratchet { count: 2 },
            Transform::Reverse,
            Transform::Ratchet { count: 2 },
        ];
        for (node, stage_of) in (4..).zip(twice) {
            quick.push((node, stage(stage_of, node - 1, &[])));
        }
        // Eight voices of a note struck eight times.
        let mut ratchets = vec![
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Ratchet { count: 8 }, 1, &[])),
        ];
        for voice in 3..=9 {
            let semitones = voice as i16;
            ratchets.push((voice, stage(Transform::Transpose { semitones }, 2, &[])));
        }
        ratchets.push((10, stage(Transform::Stack, 2, &[3, 4, 5, 6, 7, 8, 9])));
        let shapes = [
            lane_of(strummed, 2),
            lane_of(canon, 7),
            lane_of(quick, 7),
            lane_of(ratchets, 10),
        ];
        let costs: Vec<_> = shapes.iter().map(lane_cost).collect();
        let read = [(Ok(24), 51), (Ok(6), 711), (Ok(10), 4261), (Ok(64), 232)];
        assert_eq!(costs, read);
        assert!(costs.iter().all(|(_, cost)| *cost < MOST_WORK / 4));
    }
}
