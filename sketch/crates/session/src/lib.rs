//! The session: one open song and everything that happens to it without a
//! screen. No tiles, lenses, overlays, keys or wording live here.

pub mod capability;
pub mod song;

use std::path::{Path, PathBuf};

use cadence_model::{Edit, ParamRef, PlacementId, Project, ProjectStore, RackId, Scope};
use cadence_playback::{
    Command, CommandQueue, MidiEvent, MidiFeed, ScoreSink, SongPosition, Telemetry, TelemetryFeed,
    TransportState,
};

use capability::{
    Adjust, Audition, Author, Conduct, FileError, Files, Grip, Hand, Meaning, Perform, Read,
    Rewind, Surface,
};
use song::document::{
    Change, Committed, Document, DocumentId, Rejected, Revision, Trial, VersionId,
};
use song::Song;

/// The engine and the devices as the session sees them: channel ends,
/// nothing more.
pub struct EngineLink {
    pub scores: ScoreSink,
    pub commands: CommandQueue,
    pub telemetry: TelemetryFeed,
    pub midi: MidiFeed,
}

pub struct Session {
    song: Song,
    path: Option<PathBuf>,
    /// The version on disk, or the one the song was created with.
    saved: VersionId,
    transport: TransportState,
    telemetry: Telemetry,
    commands: CommandQueue,
    feed: TelemetryFeed,
    midi: MidiFeed,
    store: Box<dyn ProjectStore>,
    documents_opened: u64,
}

impl Session {
    pub fn new(project: Project, engine: EngineLink, store: Box<dyn ProjectStore>) -> Self {
        let song = Song::new(DocumentId::first(), project, engine.scores);
        Self {
            saved: song.document().version(),
            song,
            path: None,
            transport: TransportState::default(),
            telemetry: Telemetry,
            commands: engine.commands,
            feed: engine.telemetry,
            midi: engine.midi,
            store,
            documents_opened: 1,
        }
    }

    /// Advance everything that moves without input: engine telemetry, MIDI
    /// input, finished background work, the recovery checkpoint. The one
    /// driver calls this once per tick in every mode.
    pub fn tick(&mut self) {
        if let Some((transport, telemetry)) = self.feed.latest() {
            self.transport = transport;
            self.telemetry = telemetry;
        }
    }

    /// Controller messages received since the last call. They are input:
    /// the driver hands each one to the workspace, as it does a key.
    pub fn midi_in(&mut self) -> Vec<MidiEvent> {
        self.midi.drain()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Stands for the parameter precedence: is something above the written
    /// value deciding what this control does?
    fn driven(&self, _param: ParamRef) -> bool {
        false
    }

    fn written(param: ParamRef, normalized: f32) -> Change {
        Change {
            edits: vec![Edit::SetParam { param, normalized }],
            scope: Scope::Source,
        }
    }
}

impl Adjust for Session {
    fn grab(&mut self, param: ParamRef) -> Hand {
        let grip = if self.driven(param) {
            Grip::Riding
        } else {
            Grip::Writing(self.song.open_trial())
        };
        Hand { param, grip }
    }

    fn turn(&mut self, hand: &Hand, normalized: f32) -> Result<(), Rejected> {
        match &hand.grip {
            Grip::Riding => Ok(()),
            Grip::Writing(trial) => self
                .song
                .propose(trial, Self::written(hand.param, normalized)),
        }
    }

    fn let_go(&mut self, hand: Hand) -> Result<Option<Committed>, Rejected> {
        match hand.grip {
            Grip::Riding => Ok(None),
            Grip::Writing(trial) => self.song.keep(trial),
        }
    }

    fn withdraw(&mut self, hand: Hand) {
        if let Grip::Writing(trial) = hand.grip {
            self.song.cancel(trial);
        }
    }

    fn set(&mut self, param: ParamRef, normalized: f32) -> Result<Option<Committed>, Rejected> {
        if self.driven(param) {
            Ok(None)
        } else {
            self.song.commit(Self::written(param, normalized)).map(Some)
        }
    }
}

impl Surface for Session {
    fn meaning(&self, event: &MidiEvent) -> Meaning {
        match *event {
            MidiEvent::NoteOn { note, velocity } => Meaning::Note { note, velocity },
            MidiEvent::Control {
                controller: 74..=81,
                value,
            } => Meaning::Focused {
                slot: controller_slot(event),
                normalized: f32::from(value) / 127.0,
            },
            MidiEvent::Control { .. } | MidiEvent::NoteOff { .. } => Meaning::Unmapped,
        }
    }
}

fn controller_slot(event: &MidiEvent) -> u8 {
    match *event {
        MidiEvent::Control { controller, .. } => controller.saturating_sub(74),
        _ => 0,
    }
}

impl Read for Session {
    fn document(&self) -> &Document {
        self.song.document()
    }
    fn value(&self, _param: ParamRef) -> f32 {
        0.0
    }
    fn dirty(&self) -> bool {
        self.song.document().version() != self.saved
    }
    fn transport(&self) -> &TransportState {
        &self.transport
    }
    fn telemetry(&self) -> &Telemetry {
        &self.telemetry
    }
}

impl Author for Session {
    fn commit(&mut self, change: Change) -> Result<Committed, Rejected> {
        self.song.commit(change)
    }
    fn open_trial(&mut self) -> Trial {
        self.song.open_trial()
    }
    fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected> {
        self.song.propose(trial, change)
    }
    fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected> {
        self.song.keep(trial)
    }
    fn cancel(&mut self, trial: Trial) {
        self.song.cancel(trial);
    }
}

impl Rewind for Session {
    fn undo(&mut self) -> Option<Revision> {
        self.song.undo()
    }
    fn redo(&mut self) -> Option<Revision> {
        self.song.redo()
    }
}

impl Conduct for Session {
    fn play(&mut self) {
        self.commands.send(Command::Play);
    }
    fn stop(&mut self) {
        self.commands.send(Command::Stop);
    }
    fn seek(&mut self, to: SongPosition) {
        self.commands.send(Command::Seek(to));
    }
}

impl Perform for Session {
    fn launch(&mut self, _placement: PlacementId) {}
    fn set_muted(&mut self, _rack: RackId, _muted: bool) {}
}

impl Audition for Session {
    fn audition(&mut self, rack: RackId, note: u8) {
        self.commands.send(Command::NoteOn { rack: rack.0, note });
    }
    fn silence(&mut self) {
        self.commands.send(Command::AllNotesOff);
    }
}

impl Files for Session {
    fn open(&mut self, path: &Path) -> Result<(), FileError> {
        let project = self.store.load(path).map_err(FileError::Store)?;
        self.documents_opened += 1;
        // A new document, so a new history: undo cannot reach the last song.
        self.song
            .replace(DocumentId::nth(self.documents_opened), project);
        self.path = Some(path.to_owned());
        self.saved = self.song.document().version();
        Ok(())
    }

    fn save(&mut self) -> Result<(), FileError> {
        let path = self.path.as_deref().ok_or(FileError::Untitled)?;
        self.store
            .save(path, self.song.document().authored())
            .map_err(FileError::Store)?;
        self.saved = self.song.document().version();
        Ok(())
    }
}
