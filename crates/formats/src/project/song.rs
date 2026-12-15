//! A song's own settings as a project file writes them.

use crate::place::{a, At, Placed};
use crate::text::{Choice, Id, Text, Written};
use cadence_id::NodeId;
use cadence_model::groove_bank::GrooveBankRef;
use cadence_model::song::{Edit, Song};
use cadence_model::store::{Fault, Kind};
use cadence_model::timing::{Boundary, EditTiming, LiveTiming};
use cadence_music::key::Key;
use cadence_music::scale::Scale;
use cadence_music::tempo::BarCount;
use cadence_music::time::{EndRule, TimeSignature};
use cadence_notation::note::MidiNote;
use cadence_sound::filter_grooves::BankFingerprint;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SongDto {
    title: Text<120>,
    key: KeyDto,
    tempo: f32,
    meter: Written<TimeSignature>,
    bars: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    harmony: Option<Id<NodeId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    feel: Option<f32>,
    end: Choice<EndRule>,
    timing: TimingDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    groove_bank: Option<GrooveBankDto>,
}

/// A key: the key of the keyboard its first degree is, and its scale.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KeyDto {
    root: u8,
    scale: ScaleDto,
}

/// A scale: the semitones above its root, the root's own first.
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct ScaleDto(Vec<i8>);

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TimingDto {
    launch: BoundaryDto,
    edits: EditTimingDto,
    late_tolerance_steps: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum BoundaryDto {
    Now,
    Beat,
    Bar,
    Bars { count: u32 },
    Cycle { node: Id<NodeId> },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EditTimingDto {
    Now,
    Launch,
}

/// The groove bank a song's filters follow: where it is, from the project's folder,
/// and what it held when the song last used it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GrooveBankDto {
    path: String,
    fingerprint: Written<BankFingerprint>,
}

impl From<&Key> for KeyDto {
    fn from(key: &Key) -> Self {
        let Key { root, scale } = *key;
        let semitones = scale.semitones().map(|semitones| semitones as i8);
        Self {
            root: root.get(),
            scale: ScaleDto(semitones.collect()),
        }
    }
}

impl KeyDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Key, Fault> {
        let root = a(Kind::Key, MidiNote::new(self.root), &at.key("root"))?;
        let scale = a(
            Kind::Scale,
            Scale::new(&self.scale.0).ok(),
            &at.key("scale"),
        )?;
        Ok(Key { root, scale })
    }
}

impl From<&Song> for SongDto {
    fn from(song: &Song) -> Self {
        let Song {
            title,
            key,
            tempo,
            time_signature,
            bars,
            harmony,
            feel,
            end,
            timing,
            groove_bank,
        } = song;
        let LiveTiming {
            launch,
            edits,
            late_tolerance_steps,
        } = *timing;
        let launch = match launch {
            Boundary::Now => BoundaryDto::Now,
            Boundary::Beat => BoundaryDto::Beat,
            Boundary::Bar => BoundaryDto::Bar,
            Boundary::Bars { count } => BoundaryDto::Bars { count },
            Boundary::Cycle { node } => BoundaryDto::Cycle {
                node: Id::from(node),
            },
        };
        let edits = match edits {
            EditTiming::Now => EditTimingDto::Now,
            EditTiming::Launch => EditTimingDto::Launch,
        };
        let groove_bank = groove_bank.as_ref().map(|bank| GrooveBankDto {
            path: bank.path().to_owned(),
            fingerprint: Written::from(bank.fingerprint()),
        });
        Self {
            title: Text::from(title),
            key: KeyDto::from(key),
            tempo: tempo.as_f32(),
            meter: Written::from(*time_signature),
            bars: bars.get(),
            harmony: harmony.map(Id::from),
            feel: *feel,
            end: Choice::from(*end),
            timing: TimingDto {
                launch,
                edits,
                late_tolerance_steps,
            },
            groove_bank,
        }
    }
}

impl SongDto {
    pub(crate) fn read(&self, at: &At<'_>) -> Result<Song, Fault> {
        let launch = match &self.timing.launch {
            BoundaryDto::Now => Boundary::Now,
            BoundaryDto::Beat => Boundary::Beat,
            BoundaryDto::Bar => Boundary::Bar,
            BoundaryDto::Bars { count } => Boundary::Bars { count: *count },
            BoundaryDto::Cycle { node } => Boundary::Cycle {
                node: at.under(&["timing", "launch", "cycle", "node"], |at| node.read(at))?,
            },
        };
        let edits = match self.timing.edits {
            EditTimingDto::Now => EditTiming::Now,
            EditTimingDto::Launch => EditTiming::Launch,
        };
        let groove_bank = match &self.groove_bank {
            Some(bank) => {
                let at = at.key("groove_bank");
                let fingerprint = bank.fingerprint.read(&at.key("fingerprint"))?;
                let named = GrooveBankRef::new(&bank.path, fingerprint);
                Some(named.at(&at.key("path"))?)
            }
            None => None,
        };
        let harmony = match &self.harmony {
            Some(harmony) => Some(harmony.read(&at.key("harmony"))?),
            None => None,
        };
        let title = self.title.read(&at.key("title"))?;
        // The song's specification checks a tempo and a feel as each is set by an edit,
        // and the edit takes a tempo as an `f32`: the song starts at its resting tempo
        // and with no feel, and is set to the ones written.
        let resting = Song::titled(title.clone()).tempo;
        let mut song = Song {
            title,
            key: self.key.read(&at.key("key"))?,
            tempo: resting,
            time_signature: self.meter.read(&at.key("meter"))?,
            bars: a(Kind::Bars, BarCount::new(self.bars), &at.key("bars"))?,
            harmony,
            feel: None,
            end: self.end.read(&at.key("end"))?,
            timing: LiveTiming {
                launch,
                edits,
                late_tolerance_steps: self.timing.late_tolerance_steps,
            },
            groove_bank,
        };
        song.apply(Edit::Tempo(self.tempo)).at(&at.key("tempo"))?;
        song.apply(Edit::Feel(self.feel)).at(&at.key("feel"))?;
        Ok(song)
    }
}
