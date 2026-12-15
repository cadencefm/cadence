//! The session itself: its parts, and each capability delegated to the part that owns
//! the state.

use crate::capability::{
    Adjust, Audition, Author, Conduct, FileError, Files, Grip, Hand, Meaning, Perform, Read,
    Rewind, Surface,
};
use crate::song::document::{
    Change, Committed, Document, DocumentId, Rejected, Revision, Trial, VersionId,
};
use crate::song::Song;
use cadence_id::{LaneId, RackId};
use cadence_model::address::{Address, Target};
use cadence_model::arrangement::lane::Launch;
use cadence_model::project::{Edit, Project};
use cadence_model::store::{SongStore, Unread};
use cadence_music::note::Velocity;
use cadence_notation::note::MidiNote;
use cadence_playback::link::{
    Command, CommandQueue, ControllerEvent, ControllerFeed, Near, Telemetry, TelemetryFeed, U7,
};
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::mixer::{LiveFlags, StripRef};
use std::path::{Path, PathBuf};

pub struct Session {
    song: Song,
    /// The identity given to the document last made.
    newest: DocumentId,
    path: Option<PathBuf>,
    /// The version on disk, or the one the song was created with.
    saved: VersionId,
    grooves: GrooveBank,
    /// What the song names that was not read when it was opened.
    unread: Vec<Unread>,
    telemetry: Telemetry,
    commands: CommandQueue,
    feed: TelemetryFeed,
    controllers: ControllerFeed,
    store: Box<dyn SongStore>,
}

impl Session {
    /// A session with `project` open as a song that has never been saved.
    pub fn new(
        project: Project,
        grooves: GrooveBank,
        link: Near,
        store: Box<dyn SongStore>,
    ) -> Self {
        let song = Song::new(DocumentId::FIRST, project, link.scores);
        Self {
            saved: song.document().version(),
            song,
            newest: DocumentId::FIRST,
            path: None,
            grooves,
            unread: Vec::new(),
            telemetry: Telemetry::default(),
            commands: link.commands,
            feed: link.telemetry,
            controllers: link.controllers,
            store,
        }
    }

    /// Takes in everything that moves without input. Whatever drives the session calls
    /// this once each time round its loop, in every mode.
    pub fn tick(&mut self) {
        if let Some(telemetry) = self.feed.latest() {
            self.telemetry = telemetry;
        }
    }

    /// Controller messages received since the last call. They are input: whoever
    /// drives the session offers each one where it offers a key.
    pub fn controllers(&mut self) -> Vec<ControllerEvent> {
        self.controllers.drain()
    }

    /// Where the song is kept, once it has been saved or opened.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether something above the written value decides what a control does.
    fn driven(&self, address: Address) -> bool {
        let parts = self.song.document().project().parts();
        let mut drivers = parts.drivers(Target::Param(address));
        drivers.next().is_some()
    }

    /// The change that writes a place along a control's dial into the song.
    fn written(&self, address: Address, normalized: f32) -> Option<Change> {
        let parts = self.song.document().project().parts();
        let spec = parts.spec(address, &self.grooves)?;
        Some(Change::of([Edit::set(
            address,
            spec.denormalize(normalized),
        )]))
    }

    /// Asks whatever plays the song to do something, after what it was asked before.
    fn send(&mut self, command: Command) {
        if self.commands.send(command).is_err() {
            todo!("keep a command the link gives back and send it, in its order, when the far side has room")
        }
    }
}

impl Read for Session {
    fn document(&self) -> &Document {
        self.song.document()
    }

    fn value(&self, address: Address) -> f32 {
        let _ = address;
        todo!("one precedence for a parameter's sounding value: ride, driver, written")
    }

    fn dirty(&self) -> bool {
        self.song.document().version() != self.saved
    }

    fn telemetry(&self) -> &Telemetry {
        &self.telemetry
    }

    fn flags(&self) -> &LiveFlags {
        todo!("the live performance laid over the song: flags")
    }

    fn unread(&self) -> &[Unread] {
        &self.unread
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

impl Adjust for Session {
    fn grab(&mut self, address: Address) -> Hand {
        let grip = if self.driven(address) {
            Grip::Riding
        } else {
            Grip::Writing(self.song.open_trial())
        };
        Hand { address, grip }
    }

    fn turn(&mut self, hand: &Hand, normalized: f32) -> Result<(), Rejected> {
        match &hand.grip {
            Grip::Riding => todo!("hold a live value over what drives the control"),
            Grip::Writing(trial) => match self.written(hand.address, normalized) {
                Some(change) => self.song.propose(trial, change),
                None => Err(Rejected::Stale),
            },
        }
    }

    fn let_go(&mut self, hand: Hand) -> Result<Option<Committed>, Rejected> {
        match hand.grip {
            Grip::Riding => Ok(None),
            Grip::Writing(trial) => self.song.keep(trial),
        }
    }

    fn withdraw(&mut self, hand: Hand) {
        match hand.grip {
            Grip::Riding => todo!("let a ridden control fall back to what drives it"),
            Grip::Writing(trial) => self.song.cancel(trial),
        }
    }

    fn set(&mut self, address: Address, normalized: f32) -> Result<Option<Committed>, Rejected> {
        if self.driven(address) {
            todo!("hold a live value over what drives the control")
        }
        match self.written(address, normalized) {
            Some(change) => self.song.commit(change).map(Some),
            None => Err(Rejected::Stale),
        }
    }
}

impl Surface for Session {
    fn meaning(&self, event: &ControllerEvent) -> Meaning {
        let _ = event;
        todo!("the active controller profile and the learned mappings")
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
        self.send(Command::Play);
    }

    fn stop(&mut self) {
        self.send(Command::Stop);
    }

    fn seek(&mut self, song_step: u32) {
        let _ = song_step;
        todo!("the timeline: which transport step plays this step of the song")
    }
}

impl Perform for Session {
    fn launch(&mut self, lane: LaneId, launch: Launch) {
        let _ = (lane, launch);
        todo!("the live performance laid over the song: launches")
    }

    fn mute(&mut self, strip: StripRef, muted: bool) {
        let _ = (strip, muted);
        todo!("the live performance laid over the song: flags")
    }

    fn solo(&mut self, rack: RackId, soloed: bool) {
        let _ = (rack, soloed);
        todo!("the live performance laid over the song: flags")
    }
}

impl Audition for Session {
    fn press(&mut self, rack: RackId, note: MidiNote, velocity: U7) {
        let velocity = Velocity::from_midi(velocity.get());
        self.send(Command::KeyDown {
            rack,
            note,
            velocity,
        });
    }

    fn release(&mut self, rack: RackId, note: MidiNote) {
        self.send(Command::KeyUp { rack, note });
    }

    fn silence(&mut self) {
        self.send(Command::Silence);
    }
}

impl Files for Session {
    fn open(&mut self, path: &Path) -> Result<(), FileError> {
        let kept = self.store.open(path).map_err(FileError::Store)?;
        self.newest = self.newest.next();
        self.grooves = kept.grooves;
        self.unread = kept.unread;
        let samples = kept.samples.into_iter().collect();
        self.song.replace(self.newest, kept.project, samples);
        self.path = Some(path.to_owned());
        self.saved = self.song.document().version();
        Ok(())
    }

    fn save(&mut self) -> Result<(), FileError> {
        let path = self.path.as_deref().ok_or(FileError::Untitled)?;
        let authored = self.song.document().authored();
        self.store.save(path, authored).map_err(FileError::Store)?;
        self.saved = self.song.document().version();
        Ok(())
    }
}
