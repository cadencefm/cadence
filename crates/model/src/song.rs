//! What holds for a whole song, wherever a section does not set it otherwise.

use crate::arrangement::context::ConductorParam;
use crate::groove_bank::GrooveBankRef;
use crate::measures;
use crate::timing::{Boundary, LiveTiming};
use cadence_dsp::tempo::Bpm;
use cadence_id::NodeId;
use cadence_music::key::Key;
use cadence_music::scale::Scale;
use cadence_music::tempo::BarCount;
use cadence_music::time::{EndRule, TimeSignature};
use cadence_notation::name::Name;
use cadence_notation::note::MidiNote;
use cadence_notation::spec::Refusal;

pub type SongName = Name<120>;

/// A song's own settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: SongName,
    pub key: Key,
    pub tempo: Bpm,
    pub time_signature: TimeSignature,
    /// How long the song is.
    pub bars: BarCount,
    /// The degree curve degree notes follow.
    pub harmony: Option<NodeId>,
    /// The swing every lane plays with.
    pub feel: Option<f32>,
    /// What playback does at the song's end.
    pub end: EndRule,
    pub timing: LiveTiming,
    /// The groove bank its filters follow.
    pub groove_bank: Option<GrooveBankRef>,
}

/// One change to a song's own settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Title(SongName),
    Key(Key),
    TimeSignature(TimeSignature),
    /// Has the song be this many bars long.
    Bars(BarCount),
    /// Sets the degree curve degree notes follow, or has them follow none.
    Harmony(Option<NodeId>),
    End(EndRule),
    Timing(LiveTiming),
    /// Names the groove bank the song's filters follow, or none.
    GrooveBank(Option<GrooveBankRef>),
    /// Sets the tempo to a value its specification accepts.
    Tempo(f32),
    /// Sets the swing every lane plays with to a value its specification accepts, or
    /// with `None` has the song set none.
    Feel(Option<f32>),
}

/// A setting of the song that reads a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reader {
    /// The harmony degree notes follow.
    Harmony,
    /// The node a launch waits to come round.
    LaunchCycle,
}

/// A tempo or a feel the song's specification refuses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refused {
    pub param: ConductorParam,
    pub why: Refusal,
}

impl Song {
    /// A song with a title and nothing else decided: D minor, common time, sixteen
    /// bars, and a clock that keeps running past the end.
    pub fn titled(title: SongName) -> Self {
        Self {
            title,
            key: Key::new(MidiNote::nearest(62), Scale::MINOR),
            tempo: Bpm::clamped(f64::from(measures::SONG_TEMPO)),
            time_signature: TimeSignature::COMMON,
            bars: BarCount::default(),
            harmony: None,
            feel: None,
            end: EndRule::Continue,
            timing: LiveTiming::default(),
            groove_bank: None,
        }
    }

    /// The song's tempo, or its feel when it has one.
    pub fn param(&self, param: ConductorParam) -> Option<f32> {
        match param {
            ConductorParam::Tempo => Some(self.tempo.as_f32()),
            ConductorParam::Feel => self.feel,
        }
    }

    /// What is wrong with the song's tempo or feel, when a specification refuses one.
    pub fn refused(&self) -> Option<Refused> {
        ConductorParam::ALL.into_iter().find_map(|param| {
            let why = param.spec().check(self.param(param)?).err()?;
            Some(Refused { param, why })
        })
    }

    /// Makes one change, or refuses it and stays as it was.
    pub fn apply(&mut self, edit: Edit) -> Result<(), Refused> {
        let checked = |param: ConductorParam, value: f32| match param.spec().check(value) {
            Ok(held) => Ok(held),
            Err(why) => Err(Refused { param, why }),
        };
        match edit {
            Edit::Title(title) => self.title = title,
            Edit::Key(key) => self.key = key,
            Edit::TimeSignature(meter) => self.time_signature = meter,
            Edit::Bars(bars) => self.bars = bars,
            Edit::Harmony(harmony) => self.harmony = harmony,
            Edit::End(end) => self.end = end,
            Edit::Timing(timing) => self.timing = timing,
            Edit::GrooveBank(bank) => self.groove_bank = bank,
            Edit::Tempo(tempo) => {
                let tempo = checked(ConductorParam::Tempo, tempo)?;
                self.tempo = Bpm::clamped(f64::from(tempo));
            }
            Edit::Feel(Some(feel)) => self.feel = Some(checked(ConductorParam::Feel, feel)?),
            Edit::Feel(None) => self.feel = None,
        }
        Ok(())
    }

    /// The nodes the song's own settings read, with the setting that reads each: its
    /// harmony, and the node a launch waits to come round.
    pub fn readers(&self) -> impl Iterator<Item = (Reader, NodeId)> {
        let cycle = match self.timing.launch {
            Boundary::Cycle { node } => Some(node),
            Boundary::Now | Boundary::Beat | Boundary::Bar | Boundary::Bars { .. } => None,
        };
        let harmony = self.harmony.map(|node| (Reader::Harmony, node));
        let cycle = cycle.map(|node| (Reader::LaunchCycle, node));
        harmony.into_iter().chain(cycle)
    }

    /// Reads `to` wherever the song's own settings read `from`.
    pub(crate) fn read_instead(&mut self, from: NodeId, to: NodeId) {
        let cycle = match &mut self.timing.launch {
            Boundary::Cycle { node } => Some(node),
            Boundary::Now | Boundary::Beat | Boundary::Bar | Boundary::Bars { .. } => None,
        };
        let reads = self.harmony.as_mut().into_iter().chain(cycle);
        reads
            .filter(|read| **read == from)
            .for_each(|read| *read = to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_id::id;
    use cadence_notation::name;

    #[test]
    fn a_song_takes_each_change_or_says_which_setting_refused_it() {
        let mut song = Song::titled(name!("Afterglow"));
        let waltz = TimeSignature::new(3, 4).unwrap();
        let node = id!(NodeId(4));
        let edits = [
            Edit::Title(name!("Dawn")),
            Edit::TimeSignature(waltz),
            Edit::Harmony(Some(node)),
            Edit::End(EndRule::Stop),
            Edit::Tempo(96.0),
            Edit::Feel(Some(0.25)),
        ];
        for edit in edits {
            assert_eq!(song.apply(edit), Ok(()));
        }
        assert_eq!(song.title.as_str(), "Dawn");
        assert_eq!((song.time_signature, song.harmony), (waltz, Some(node)));
        assert_eq!(song.param(ConductorParam::Tempo), Some(96.0));
        assert_eq!(song.param(ConductorParam::Feel), Some(0.25));
        assert_eq!(song.refused(), None);

        let before = song.clone();
        for (edit, param) in [
            (Edit::Tempo(f32::NAN), ConductorParam::Tempo),
            (Edit::Tempo(100_000.0), ConductorParam::Tempo),
            (Edit::Feel(Some(7.0)), ConductorParam::Feel),
        ] {
            assert!(matches!(song.apply(edit), Err(Refused { param: at, .. }) if at == param));
        }
        assert_eq!(song, before);
        assert_eq!(song.apply(Edit::Feel(None)), Ok(()));
        assert_eq!(song.param(ConductorParam::Feel), None);

        // A song made by hand is asked the same question.
        let swung = Song {
            feel: Some(7.0),
            ..before
        };
        assert!(matches!(
            swung.refused(),
            Some(Refused {
                param: ConductorParam::Feel,
                ..
            })
        ));
    }

    #[test]
    fn a_song_reads_its_harmony_and_the_node_a_launch_waits_for() {
        let (harmony, cycle, other) = (id!(NodeId(1)), id!(NodeId(2)), id!(NodeId(3)));
        let mut song = Song::titled(name!("Afterglow"));
        assert_eq!(song.readers().count(), 0);
        song.harmony = Some(harmony);
        song.timing.launch = Boundary::Cycle { node: cycle };
        let read = [(Reader::Harmony, harmony), (Reader::LaunchCycle, cycle)];
        assert_eq!(song.readers().collect::<Vec<_>>(), read);
        song.read_instead(cycle, other);
        song.read_instead(harmony, cycle);
        let read = [(Reader::Harmony, cycle), (Reader::LaunchCycle, other)];
        assert_eq!(song.readers().collect::<Vec<_>>(), read);
    }
}
