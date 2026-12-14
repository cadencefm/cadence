//! The song as it sounds: the document, the live performance layered over
//! it, and the engine's copy of the score. A change reaches all three here.
//! The document's mutators are visible to this module alone, so there is no
//! other way to change the project.

pub mod document;

use cadence_model::Project;
use cadence_playback::ScoreSink;

use document::{Change, Committed, Document, DocumentId, Rejected, Revision, Trial};

/// Launches, rides and live flags layered over the authored song.
#[derive(Default)]
struct Performance;

impl Performance {
    fn follow(&mut self, _document: &Document) {}
}

/// A take being captured: everything heard, with its time. It hears a
/// trial's proposals as they sound, not only what is kept.
#[derive(Default)]
struct TakeRecorder;

impl TakeRecorder {
    fn heard(&mut self, _document: &Document) {}
}

pub struct Song {
    document: Document,
    performance: Performance,
    take: TakeRecorder,
    scores: ScoreSink,
}

impl Song {
    pub(crate) fn new(id: DocumentId, project: Project, scores: ScoreSink) -> Self {
        let mut song = Self {
            document: Document::new(id, project),
            performance: Performance,
            take: TakeRecorder,
            scores,
        };
        song.sound();
        song
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub(crate) fn replace(&mut self, id: DocumentId, project: Project) {
        self.document = Document::new(id, project);
        self.performance = Performance;
        self.sound();
    }

    pub(crate) fn commit(&mut self, change: Change) -> Result<Committed, Rejected> {
        let committed = self.document.commit(change)?;
        self.sound();
        Ok(committed)
    }

    pub(crate) fn open_trial(&mut self) -> Trial {
        self.document.open_trial()
    }

    pub(crate) fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected> {
        self.document.propose(trial, change)?;
        self.sound();
        Ok(())
    }

    pub(crate) fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected> {
        let kept = self.document.keep(trial)?;
        self.sound();
        Ok(kept)
    }

    pub(crate) fn cancel(&mut self, trial: Trial) {
        self.document.cancel(trial);
        self.sound();
    }

    pub(crate) fn undo(&mut self) -> Option<Revision> {
        let revision = self.document.undo()?;
        self.sound();
        Some(revision)
    }

    pub(crate) fn redo(&mut self) -> Option<Revision> {
        let revision = self.document.redo()?;
        self.sound();
        Some(revision)
    }

    /// Bring the performance, the engine and the take into line with the document.
    fn sound(&mut self) {
        self.performance.follow(&self.document);
        self.scores.publish(self.document.score());
        self.take.heard(&self.document);
    }
}
