//! A song's own settings as a project file writes them.

use crate::place::{a, At, Placed};
use crate::text::{Choice, Id, Text, Written};
use cadence_id::NodeId;
use cadence_model::arrangement::context::ConductorParam;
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
        let semitones = key.scale.semitones().map(|semitones| semitones as i8);
        Self {
            root: key.root.get(),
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
        Ok(Key::new(root, scale))
    }
}

impl From<&Song> for SongDto {
    fn from(song: &Song) -> Self {
        let launch = match song.timing.launch {
            Boundary::Now => BoundaryDto::Now,
            Boundary::Beat => BoundaryDto::Beat,
            Boundary::Bar => BoundaryDto::Bar,
            Boundary::Bars { count } => BoundaryDto::Bars { count },
            Boundary::Cycle { node } => BoundaryDto::Cycle {
                node: Id::from(node),
            },
        };
        let edits = match song.timing.edits {
            EditTiming::Now => EditTimingDto::Now,
            EditTiming::Launch => EditTimingDto::Launch,
        };
        let groove_bank = song.groove_bank.as_ref().map(|bank| GrooveBankDto {
            path: bank.path().to_owned(),
            fingerprint: Written::from(bank.fingerprint()),
        });
        Self {
            title: Text::from(&song.title),
            key: KeyDto::from(&song.key),
            tempo: song.tempo.as_f32(),
            meter: Written::from(song.time_signature),
            bars: song.bars.get(),
            harmony: song.harmony.map(Id::from),
            feel: song.param(ConductorParam::Feel),
            end: Choice::from(song.end),
            timing: TimingDto {
                launch,
                edits,
                late_tolerance_steps: song.timing.late_tolerance_steps,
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
        let mut song = Song::titled(self.title.read(&at.key("title"))?);
        song.key = self.key.read(&at.key("key"))?;
        song.time_signature = self.meter.read(&at.key("meter"))?;
        song.bars = a(Kind::Bars, BarCount::new(self.bars), &at.key("bars"))?;
        song.harmony = harmony;
        song.end = self.end.read(&at.key("end"))?;
        song.timing = LiveTiming {
            launch,
            edits,
            late_tolerance_steps: self.timing.late_tolerance_steps,
        };
        song.groove_bank = groove_bank;
        song.apply(Edit::Tempo(self.tempo)).at(&at.key("tempo"))?;
        song.apply(Edit::Feel(self.feel)).at(&at.key("feel"))?;
        Ok(song)
    }
}
