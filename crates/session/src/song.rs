//! The song as it sounds: the document, what is played over it by hand, and the copy
//! of the score that whatever plays it holds.
//!
//! A change reaches all three here and nowhere else. The document's mutators are
//! visible to this module alone, so there is no second way to change the project.

pub mod document;

use cadence_model::project::Project;
use cadence_playback::link::ScoreSink;
use cadence_playback::samples::SampleBank;
use document::{Change, Committed, Document, DocumentId, Rejected, Revision, Trial};

pub struct Song {
    document: Document,
    samples: SampleBank,
    scores: ScoreSink,
}

impl Song {
    pub(crate) fn new(id: DocumentId, project: Project, scores: ScoreSink) -> Self {
        Self {
            document: Document::new(id, project),
            samples: SampleBank::default(),
            scores,
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Drops on this thread any scores and sample banks the far side has let go of.
    pub(crate) fn reclaim(&mut self) {
        self.scores.reclaim();
    }

    /// Puts another project in this one's place as a new document, played with
    /// `samples`: nothing of the last song's history or trials carries over.
    pub(crate) fn replace(&mut self, id: DocumentId, project: Project, samples: SampleBank) {
        self.document = Document::new(id, project);
        self.samples = samples;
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
        let proposed = self.document.propose(trial, change);
        self.sound();
        proposed
    }

    pub(crate) fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected> {
        let kept = self.document.keep(trial);
        self.sound();
        kept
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

    /// Has the project as it now sounds played: compiled with what is launched, held
    /// and muted over it, and sent across the link together with its sample bank.
    fn sound(&mut self) {
        let _ = (&mut self.scores, &self.samples);
        todo!("compile the sounding project with the live performance and publish the score with its sample bank")
    }
}
