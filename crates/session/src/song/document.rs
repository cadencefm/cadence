//! One authored project, the trials laid over it, and its own history.
//!
//! The authored project is the song: what is saved and what undo steps through. A
//! trial is a change that is heard and seen but is not yet part of the song. Any number
//! may be open, each laid over the one before. A change to the authored project lands
//! at once, beneath them, and they are laid over the result again.
//!
//! A document never refuses a change because something else is in progress. Who may
//! do what during a gesture is for the gesture's owner to say.

use cadence_id::{ItemId, NodeId};
use cadence_model::project::{Edit, Project, Refused};

/// Counts every change to what is seen and heard: a proposal, a commit, an undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(u64);

impl Revision {
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Tells one created or opened song from the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    pub(crate) const FIRST: Self = Self(1);

    pub(crate) const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// One recorded state of the song. Undo and redo return to an earlier version, which
/// keeps the identity it was recorded with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VersionId(u64);

impl VersionId {
    /// Its number, as a control message writes it.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// How far a change to shared material reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The definition, and so everywhere it is heard.
    Source,
    /// What one item plays, and nowhere else.
    Visit(ItemId),
}

/// What to change and how far the change reaches. The caller states the reach; a
/// document never asks the screen for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub edits: Vec<Edit>,
    pub reach: Reach,
}

impl Change {
    /// A change to the definitions themselves.
    pub fn of(edits: impl IntoIterator<Item = Edit>) -> Self {
        Self {
            edits: edits.into_iter().collect(),
            reach: Reach::Source,
        }
    }
}

/// A change as it was recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct Committed {
    pub revision: Revision,
    /// The edits as applied, after the reach redirected them.
    pub edits: Vec<Edit>,
    /// Definitions copied to honour the reach, old to new, so a selection can follow.
    pub replaced: Vec<(NodeId, NodeId)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rejected {
    /// The trial belongs to a song that is no longer open, or has ended.
    Stale,
    Refused(Refused),
}

/// The right to steer one open trial. It cannot be copied, and keeping or cancelling
/// consumes it.
#[must_use = "keep or cancel the trial"]
#[derive(Debug)]
pub struct Trial {
    document: DocumentId,
    serial: u64,
}

struct Version {
    id: VersionId,
    project: Project,
}

struct Layer {
    serial: u64,
    /// What the trial last proposed, kept so it can be laid over a new authored
    /// project.
    asked: Option<Change>,
    /// Why the proposal does not fit what is beneath it, if it does not.
    misfit: Option<Refused>,
}

pub struct Document {
    id: DocumentId,
    revision: Revision,
    versions: u64,
    trials: u64,
    authored: Version,
    /// Open trials, oldest first.
    layers: Vec<Layer>,
    /// The authored project with every open trial laid over it, where any proposes
    /// something that fits.
    laid: Option<Project>,
    undo: Vec<Version>,
    redo: Vec<Version>,
}

impl Document {
    /// The only constructor. A document starts with an empty history.
    pub(super) fn new(id: DocumentId, project: Project) -> Self {
        Self {
            id,
            revision: Revision(0),
            versions: 1,
            trials: 0,
            authored: Version {
                id: VersionId(1),
                project,
            },
            layers: Vec::new(),
            laid: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// The identity of the authored project as it stands.
    pub fn version(&self) -> VersionId {
        self.authored.id
    }

    pub fn trials_open(&self) -> usize {
        self.layers.len()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// The project as it sounds and shows: authored, with open trials over it.
    pub fn project(&self) -> &Project {
        self.laid.as_ref().unwrap_or(&self.authored.project)
    }

    /// The project as recorded, without any trial. This is what is saved.
    pub fn authored(&self) -> &Project {
        &self.authored.project
    }

    /// One revision and one undo entry, beneath any open trial.
    pub(super) fn commit(&mut self, change: Change) -> Result<Committed, Rejected> {
        let committed = self.record(change)?;
        self.lay();
        Ok(committed)
    }

    pub(super) fn open_trial(&mut self) -> Trial {
        self.trials += 1;
        self.layers.push(Layer {
            serial: self.trials,
            asked: None,
            misfit: None,
        });
        Trial {
            document: self.id,
            serial: self.trials,
        }
    }

    /// Replaces what the trial proposes. A proposal that does not fit is still the
    /// trial's proposal: it shows nothing until it fits or is replaced.
    pub(super) fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected> {
        let at = self.position(trial)?;
        self.layers[at].asked = Some(change);
        self.lay();
        self.advance();
        match &self.layers[at].misfit {
            Some(refused) => Err(Rejected::Refused(refused.clone())),
            None => Ok(()),
        }
    }

    /// The trial's proposal becomes part of the song: one revision, one undo entry.
    /// The trials still open are laid over it.
    pub(super) fn keep(&mut self, trial: Trial) -> Result<Option<Committed>, Rejected> {
        let at = self.position(&trial)?;
        let kept = self
            .layers
            .remove(at)
            .asked
            .map(|change| self.record(change));
        self.lay();
        kept.transpose()
    }

    pub(super) fn cancel(&mut self, trial: Trial) {
        if let Ok(at) = self.position(&trial) {
            if self.layers.remove(at).asked.is_some() {
                self.lay();
                self.advance();
            }
        }
    }

    pub(super) fn undo(&mut self) -> Option<Revision> {
        let earlier = self.undo.pop()?;
        self.redo
            .push(std::mem::replace(&mut self.authored, earlier));
        self.lay();
        Some(self.advance())
    }

    pub(super) fn redo(&mut self) -> Option<Revision> {
        let later = self.redo.pop()?;
        self.undo.push(std::mem::replace(&mut self.authored, later));
        self.lay();
        Some(self.advance())
    }

    fn position(&self, trial: &Trial) -> Result<usize, Rejected> {
        let open = |layer: &Layer| trial.document == self.id && layer.serial == trial.serial;
        self.layers.iter().position(open).ok_or(Rejected::Stale)
    }

    fn record(&mut self, change: Change) -> Result<Committed, Rejected> {
        let reached = reach(&self.authored.project, &change).map_err(Rejected::Refused)?;
        self.versions += 1;
        let later = Version {
            id: VersionId(self.versions),
            project: reached.project,
        };
        self.undo.push(std::mem::replace(&mut self.authored, later));
        self.redo.clear();
        Ok(Committed {
            revision: self.advance(),
            edits: reached.edits,
            replaced: reached.replaced,
        })
    }

    /// Lays every open trial over the authored project, oldest first. One whose
    /// proposal does not fit what is beneath it shows nothing.
    fn lay(&mut self) {
        let mut over: Option<Project> = None;
        for layer in &mut self.layers {
            let Some(change) = &layer.asked else { continue };
            let beneath = over.as_ref().unwrap_or(&self.authored.project);
            match reach(beneath, change) {
                Ok(reached) => {
                    over = Some(reached.project);
                    layer.misfit = None;
                }
                Err(refused) => layer.misfit = Some(refused),
            }
        }
        self.laid = over;
    }

    fn advance(&mut self) -> Revision {
        self.revision = Revision(self.revision.0 + 1);
        self.revision
    }
}

/// A project with a change made to it as far as the change reaches.
struct Reached {
    project: Project,
    edits: Vec<Edit>,
    replaced: Vec<(NodeId, NodeId)>,
}

fn reach(project: &Project, change: &Change) -> Result<Reached, Refused> {
    match change.reach {
        Reach::Source => Ok(Reached {
            project: project.edited(change.edits.iter().cloned())?,
            edits: change.edits.clone(),
            replaced: Vec::new(),
        }),
        Reach::Visit(_) => {
            todo!("copy what the item plays, point the item at the copy, and edit the copy")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_model::song;
    use cadence_notation::name;

    const FAST: f32 = 140.0;
    const FASTER: f32 = 150.0;

    fn document() -> Document {
        Document::new(DocumentId::FIRST, Project::titled(name!("Song")))
    }

    fn tempo(bpm: f32) -> Change {
        Change::of([song::Edit::Tempo(bpm).into()])
    }

    fn titled(title: song::SongName) -> Change {
        Change::of([song::Edit::Title(title).into()])
    }

    fn bpm(project: &Project) -> f32 {
        project.song().param(ConductorParam::Tempo).unwrap()
    }

    #[test]
    fn a_commit_is_one_revision_and_one_step_of_history() {
        let mut document = document();
        let slow = bpm(document.project());
        let version = document.version();

        let committed = document.commit(tempo(FAST)).unwrap();

        assert_eq!(committed.revision.get(), 1);
        assert_eq!(bpm(document.authored()), FAST);
        assert_ne!(document.version(), version);
        assert_eq!((document.undo_depth(), document.redo_depth()), (1, 0));

        document.undo().unwrap();
        assert_eq!(bpm(document.authored()), slow);
        assert_eq!(document.version(), version);
        assert_eq!((document.undo_depth(), document.redo_depth()), (0, 1));

        document.redo().unwrap();
        assert_eq!(bpm(document.authored()), FAST);
        assert_eq!(document.revision().get(), 3);
    }

    #[test]
    fn a_trial_is_heard_and_is_not_the_song_until_it_is_kept() {
        let mut document = document();
        let slow = bpm(document.project());
        let trial = document.open_trial();

        document.propose(&trial, tempo(FAST)).unwrap();
        document.propose(&trial, tempo(FASTER)).unwrap();

        assert_eq!(bpm(document.project()), FASTER);
        assert_eq!(bpm(document.authored()), slow);
        assert_eq!(document.revision().get(), 2);
        assert_eq!(document.undo_depth(), 0);

        let kept = document.keep(trial).unwrap().unwrap();

        assert_eq!(kept.revision.get(), 3);
        assert_eq!(bpm(document.authored()), FASTER);
        assert_eq!((document.undo_depth(), document.trials_open()), (1, 0));
    }

    #[test]
    fn a_cancelled_trial_leaves_nothing_behind() {
        let mut document = document();
        let slow = bpm(document.project());
        let trial = document.open_trial();
        document.propose(&trial, tempo(FAST)).unwrap();

        document.cancel(trial);

        assert_eq!(bpm(document.project()), slow);
        assert_eq!((document.undo_depth(), document.trials_open()), (0, 0));
    }

    #[test]
    fn a_change_to_the_song_lands_beneath_an_open_trial() {
        let mut document = document();
        let trial = document.open_trial();
        document.propose(&trial, tempo(FAST)).unwrap();

        document.commit(titled(name!("Another"))).unwrap();

        assert_eq!(document.project().song().title.as_str(), "Another");
        assert_eq!(bpm(document.project()), FAST);
        assert_ne!(bpm(document.authored()), FAST);

        document.undo().unwrap();

        assert_eq!(document.project().song().title.as_str(), "Song");
        assert_eq!(bpm(document.project()), FAST);
    }

    #[test]
    fn a_proposal_the_song_refuses_shows_nothing_and_says_why() {
        let mut document = document();
        let slow = bpm(document.project());
        let trial = document.open_trial();

        let refused = document.propose(&trial, tempo(f32::NAN));

        assert!(matches!(refused, Err(Rejected::Refused(_))));
        assert_eq!(bpm(document.project()), slow);
        assert_eq!(document.keep(trial).map(|kept| kept.is_some()).ok(), None);
    }

    #[test]
    fn a_trial_of_another_song_is_stale() {
        let mut first = document();
        let trial = first.open_trial();
        let mut second = Document::new(DocumentId::FIRST.next(), Project::titled(name!("Song")));

        assert_eq!(second.propose(&trial, tempo(FAST)), Err(Rejected::Stale));
        assert_eq!(second.keep(trial), Err(Rejected::Stale));
    }
}
