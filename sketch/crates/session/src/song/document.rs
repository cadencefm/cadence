//! One authored project, the trials laid over it, and its own history.
//!
//! The authored project is the song: what is saved, what undo steps through.
//! A trial is a change that is heard and seen but not yet part of the song.
//! Any number may be open, each laid over the one before. A change to the
//! authored project lands at once, beneath them, and they are laid over the
//! result again. The document never refuses a change because something else
//! is in progress; who may do what during a gesture is for the gesture's
//! owner to say.

use cadence_model::{Edit, Invalid, NodeId, Project, Scope};
use cadence_playback::Compiled;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(u64);

/// Tells one created or opened song from the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    pub(crate) fn first() -> Self {
        Self(1)
    }
    pub(crate) fn nth(n: u64) -> Self {
        Self(n)
    }
}

/// One recorded state of the song. Undo and redo return to an earlier
/// version, and it keeps the identity it was recorded with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VersionId(u64);

/// What to change, and which occurrence of shared material it addresses.
/// The caller states the scope; the document never asks the screen for it.
#[derive(Clone)]
pub struct Change {
    pub edits: Vec<Edit>,
    pub scope: Scope,
}

/// A change as it was recorded.
pub struct Committed {
    pub revision: Revision,
    /// The edits as applied, after the scope redirected them.
    pub edits: Vec<Edit>,
    /// Definitions forked to honour the scope, old to new, so a selection can follow.
    pub replaced: Vec<(NodeId, NodeId)>,
}

#[derive(Debug)]
pub enum Rejected {
    /// The trial belongs to a song that is no longer open, or has ended.
    Stale,
    Invalid(Invalid),
}

/// The right to steer one open trial. It cannot be copied, and keeping or
/// cancelling consumes it.
#[must_use = "keep or cancel the trial"]
pub struct Trial {
    document: DocumentId,
    serial: u64,
}

struct Version {
    id: VersionId,
    project: Project,
    score: Compiled,
}

struct Layer {
    serial: u64,
    /// What the trial last proposed, kept so it can be laid over a new
    /// authored project.
    asked: Option<Change>,
    /// Why the proposal does not fit what is beneath it, if it does not.
    misfit: Option<Invalid>,
}

pub struct Document {
    id: DocumentId,
    /// Advances whenever what is seen and heard changes: every proposal,
    /// every commit, undo and redo. History is separate and counts gestures.
    revision: Revision,
    versions: u64,
    trials: u64,
    authored: Version,
    /// Open trials, oldest first.
    layers: Vec<Layer>,
    /// The authored project with every open trial laid over it.
    laid: Option<Version>,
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
                score: compile(&project),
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
        &self.sounding().project
    }
    pub fn score(&self) -> &Compiled {
        &self.sounding().score
    }
    /// The project as recorded, without any trial. This is what is saved.
    pub fn authored(&self) -> &Project {
        &self.authored.project
    }

    fn sounding(&self) -> &Version {
        self.laid.as_ref().unwrap_or(&self.authored)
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

    /// Replace what the trial proposes.
    pub(super) fn propose(&mut self, trial: &Trial, change: Change) -> Result<(), Rejected> {
        let at = self.position(trial)?;
        self.layers[at].asked = Some(change);
        self.lay();
        self.advance();
        match self.layers[at].misfit.take() {
            Some(invalid) => Err(Rejected::Invalid(invalid)),
            None => Ok(()),
        }
    }

    /// The trial's proposal becomes part of the song: one revision, one undo
    /// entry. The trials still open are laid over it.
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
        self.layers
            .iter()
            .position(|layer| trial.document == self.id && layer.serial == trial.serial)
            .ok_or(Rejected::Stale)
    }

    fn record(&mut self, change: Change) -> Result<Committed, Rejected> {
        let (project, replaced) =
            edit(&self.authored.project, &change.edits, change.scope).map_err(Rejected::Invalid)?;
        let later = self.version_of(project);
        self.undo.push(std::mem::replace(&mut self.authored, later));
        self.redo.clear();
        Ok(Committed {
            revision: self.advance(),
            edits: change.edits,
            replaced,
        })
    }

    /// Lay every open trial over the authored project, oldest first. One
    /// whose proposal no longer fits what is beneath it shows nothing until
    /// it proposes again.
    fn lay(&mut self) {
        let mut over: Option<Project> = None;
        for layer in &mut self.layers {
            let Some(change) = &layer.asked else { continue };
            let beneath = over.as_ref().unwrap_or(&self.authored.project);
            match edit(beneath, &change.edits, change.scope) {
                Ok((project, _)) => {
                    over = Some(project);
                    layer.misfit = None;
                }
                Err(invalid) => layer.misfit = Some(invalid),
            }
        }
        self.laid = over.map(|project| self.version_of(project));
    }

    fn version_of(&mut self, project: Project) -> Version {
        self.versions += 1;
        Version {
            id: VersionId(self.versions),
            score: compile(&project),
            project,
        }
    }

    fn advance(&mut self) -> Revision {
        self.revision = Revision(self.revision.0 + 1);
        self.revision
    }
}

/// Stands for `cadence-eval`.
fn compile(_project: &Project) -> Compiled {
    Compiled
}

/// Stands for the model's single mutation path.
fn edit(
    _project: &Project,
    _edits: &[Edit],
    _scope: Scope,
) -> Result<(Project, Vec<(NodeId, NodeId)>), Invalid> {
    Ok((Project, Vec::new()))
}
