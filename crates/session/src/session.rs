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
use cadence_notation::spec::Spec;
use cadence_playback::link::{
    Command, CommandQueue, ControllerEvent, ControllerFeed, Drained, Near, Telemetry,
    TelemetryFeed, Transport, U7,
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
    awaited: Awaited,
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
            awaited: Awaited::default(),
            commands: link.commands,
            feed: link.telemetry,
            controllers: link.controllers,
            store,
        }
    }

    /// Takes in everything that moves without input, and frees scores and sample banks
    /// the far side has let go of. Whatever drives the session calls this once each time
    /// round its loop, in every mode.
    pub fn tick(&mut self) {
        self.song.reclaim();
        let latest = self.feed.latest();
        self.receive_telemetry(latest);
    }

    fn receive_telemetry(&mut self, latest: Option<Telemetry>) {
        if let Some(telemetry) = latest {
            self.telemetry = telemetry;
            self.awaited.hear(telemetry.transport);
        }
    }

    /// Controller messages received since the last call, together with how many were lost
    /// while the ring was full. They are input: whoever drives the session offers each
    /// message where it offers a key, and lets go of held keys if any were lost.
    pub fn controllers(&mut self) -> Drained<ControllerEvent> {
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
            todo!("say the engine stopped, drop what is played by hand, and restate the song to a new link; never replay a backlog of keys")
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

    fn spec(&self, address: Address) -> Option<Spec<'_>> {
        let parts = self.song.document().project().parts();
        parts.spec(address, &self.grooves)
    }

    fn dirty(&self) -> bool {
        self.song.document().version() != self.saved
    }

    fn telemetry(&self) -> &Telemetry {
        &self.telemetry
    }

    fn awaiting(&self) -> bool {
        self.awaited.pending()
    }

    fn playhead(&self) -> Option<u32> {
        if !self.telemetry.transport.playing {
            return None;
        }
        todo!("the timeline: which song step the transport's step is playing")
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
        self.awaited.ask(true);
        self.send(Command::Play);
    }

    fn stop(&mut self) {
        self.awaited.ask(false);
        self.send(Command::Stop);
    }

    fn seek(&mut self, song_step: u32) {
        let _ = song_step;
        todo!("the timeline: which transport step plays a song step, to seek there")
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

/// Whether the transport was asked to run or to stop and has not yet been heard to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Awaited {
    /// Whether it was last asked to run, until it is heard to do as asked.
    playing: Option<bool>,
}

impl Awaited {
    /// The transport was asked to run, or to stop.
    fn ask(&mut self, playing: bool) {
        self.playing = Some(playing);
    }

    /// Whatever plays the song says where its transport is.
    fn hear(&mut self, transport: Transport) {
        if self.playing == Some(transport.playing) {
            self.playing = None;
        }
    }

    fn pending(self) -> bool {
        self.playing.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_dsp::sampler_voice::SampleFrames;
    use cadence_dsp::tempo::Bpm;
    use cadence_id::{ModuleId, ZoneId};
    use cadence_model::groove_bank::GrooveBankRef;
    use cadence_model::store::StoreError;
    use cadence_notation::name;
    use cadence_playback::link;
    use cadence_playback::samples::SampleBank;
    use cadence_playback::score::{Builder, Score, Span, Tempo};
    use cadence_playback::sound::Sound;
    use cadence_sound::mixer::{Mixer, Strip};
    use cadence_sound::sample::{ModuleSampleKey, SampleData, SampleMetadata, Undecoded};
    use std::sync::Arc;

    struct NoStore;

    impl SongStore for NoStore {
        fn load(&self, _: &Path) -> Result<Project, StoreError> {
            Err(StoreError::Missing)
        }

        fn save(&self, _: &Path, _: &Project) -> Result<(), StoreError> {
            Err(StoreError::Missing)
        }

        fn groove_bank(
            &self,
            _: Option<&Path>,
            _: &GrooveBankRef,
        ) -> Result<GrooveBank, StoreError> {
            Err(StoreError::Missing)
        }

        fn sample(
            &self,
            _: Option<&Path>,
            _: &str,
        ) -> Result<Arc<SampleData>, StoreError<Undecoded>> {
            Err(StoreError::Missing)
        }
    }

    fn empty_score(from: u64) -> Score {
        let mixer = Mixer::new(Strip::master(), Vec::new(), Vec::new()).unwrap();
        let sound = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 1, Err)
            .expect("nothing followed");
        let tempo = Tempo::steady(Bpm::new(120.0).unwrap());
        let span = Span::Live {
            from,
            stop_at: None,
        };
        Builder::new(span, 1, tempo, sound, [])
            .unwrap()
            .finish()
            .unwrap()
    }

    #[test]
    fn one_session_tick_frees_a_replaced_sample_bank() {
        let (mut near, mut far) = link::open();
        let audio = SampleFrames::new(48_000, vec![0.25; 64].into_boxed_slice(), None).unwrap();
        let sample = Arc::new(SampleData::new(audio, SampleMetadata::default()).unwrap());
        let weak = Arc::downgrade(&sample);
        let key = ModuleSampleKey {
            rack: RackId::new(1).unwrap(),
            zone: ZoneId::new(1).unwrap(),
            module: ModuleId::new(1).unwrap(),
        };
        let first_bank: SampleBank = [(key, sample)].into();

        let mut held = None;
        near.scores.publish(empty_score(1), first_bank);
        assert!(far.scores.take_up(&mut held));
        near.scores.publish(empty_score(2), SampleBank::default());
        assert!(far.scores.take_up(&mut held));
        assert_eq!(weak.strong_count(), 1);

        let mut session = Session::new(
            Project::titled(name!("Test")),
            GrooveBank::empty(),
            near,
            Box::new(NoStore),
        );
        session.tick();
        assert_eq!(weak.strong_count(), 0);
        drop((held, far));
    }

    fn transport(playing: bool) -> Transport {
        Transport { playing, step: 0 }
    }

    #[test]
    fn a_transport_asked_to_run_is_awaited_until_it_is_heard_running_and_no_longer() {
        let mut awaited = Awaited::default();
        assert!(!awaited.pending());
        awaited.ask(true);
        awaited.hear(transport(false));
        assert!(
            awaited.pending(),
            "the far side has not taken the request up yet"
        );
        awaited.hear(transport(true));
        assert!(!awaited.pending());
        awaited.hear(transport(false));
        assert!(!awaited.pending(), "stopping by itself was not asked for");
    }

    #[test]
    fn of_two_requests_the_last_is_awaited_and_one_already_so_is_not() {
        let mut awaited = Awaited::default();
        awaited.ask(true);
        awaited.ask(false);
        awaited.hear(transport(true));
        assert!(awaited.pending(), "running is not what was last asked for");
        awaited.hear(transport(false));
        assert!(!awaited.pending());

        awaited.ask(false);
        awaited.hear(transport(false));
        assert!(
            !awaited.pending(),
            "a stopped transport asked to stop is as asked"
        );
    }

    #[test]
    fn stale_cached_telemetry_does_not_clear_an_awaited_stop_when_no_fresh_report_arrived() {
        let (near, _far) = link::open();
        let mut session = Session::new(
            Project::titled(name!("Song")),
            GrooveBank::empty(),
            near,
            Box::new(NoStore),
        );
        // Play followed immediately by stop before any telemetry arrives from the far side.
        session.awaited.ask(true);
        session.awaited.ask(false);
        session.receive_telemetry(None);
        assert!(
            session.awaiting(),
            "no fresh telemetry arrived, so cached playing=false must not clear awaited stop"
        );
        session.receive_telemetry(Some(Telemetry {
            transport: transport(false),
        }));
        assert!(
            !session.awaiting(),
            "fresh telemetry confirming stop clears awaited"
        );
    }
}
