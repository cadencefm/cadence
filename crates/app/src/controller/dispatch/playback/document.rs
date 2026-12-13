//! Loading, saving, committing edits and undo history.
use super::*;
use cadence_core::filter_patterns::CompiledFilterPattern;
mod change;
pub(in crate::controller::dispatch) use change::{PublishedEdit, SongEdit};
mod identity;
mod persistence;
mod preview;
pub(crate) use identity::ZoneIdentity;
use identity::{Identities, Retirement, ZoneHistory};
use persistence::SavePoint;
pub(in crate::controller::dispatch) use persistence::{
    AfterSave, ProjectWrite, SavePlan, SaveRequest,
};
pub use persistence::{DocumentPath, DurableDocument, PersistenceStamp};
pub(crate) use persistence::{GrooveExport, GrooveSave, PendingProjectReplace};
pub(in crate::controller::dispatch) use persistence::{GrooveRequest, GrooveResult};
pub(super) use preview::SuspendedTrial;

pub fn load_document_with_io(io: &dyn HostIo, path: &Path) -> Result<(Project, LiveFlags)> {
    let (project, flags) = io.load_document(path)?;
    project.validate()?;
    project.compile_with_grooves(
        &flags,
        &[],
        cadence_core::filter_patterns::FilterGrooveCatalog::default().compiled_bank(),
    )?;
    Ok((project, flags))
}

pub fn load_project_with_io(io: &dyn HostIo, path: &Path) -> Result<Project> {
    load_document_with_io(io, path).map(|(project, _)| project)
}

pub(crate) fn absolute_parent_with_io(io: &dyn HostIo, path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = if parent.is_absolute() {
        parent.to_path_buf()
    } else {
        io.current_dir()?.join(parent)
    };
    Ok(crate::host_io::canonical_or_pending(io, &path))
}

use crate::workspace::Selection;

pub(crate) struct History {
    project: Project,
    /// Saved only to restore the previous document's flags across a New/Open boundary;
    /// same-document undo and redo never touch live flags.
    boundary_flags: LiveFlags,
    zone_history: ZoneHistory,
    retired: Vec<Retirement>,
    asset_base: PathBuf,
    destination: DocumentPath,
    disk_identity: Option<cadence_core::store::FileIdentity>,
    identity: u64,
    selection: Option<Selection>,
}

impl History {
    pub(super) fn destination(&self) -> (&Path, &Path) {
        (self.destination.path(), &self.asset_base)
    }

    pub(crate) fn identity(&self) -> u64 {
        self.identity
    }
    pub(crate) fn project(&self) -> &Project {
        &self.project
    }
}

/// Which way to move through undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryStep {
    Undo,
    Redo,
}

/// Key identifying consecutive held nudges or continuous gestures that coalesce into a single undo entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoalesceKey {
    Param(ParamRef),
    Zone {
        rack: Id,
        zone: u16,
        field: ZoneControl,
    },
    PlacementContext(Id),
    PlacementPhase(Id),
    PlacementOffset(Id),
    DuckField(Id, crate::DuckField),
    MidiCcRecord {
        target: ParamRef,
        node: Id,
    },
    SongTimeSignature,
    SongKey,
    SongFeel,
    SongBars,
    SongTiming(crate::TimingField),
    ScorePin(ScorePin),
    SectionLength(Id),
    SectionTimeSignature(Id),
    SectionKey(Id),
    NodeStep {
        node: Id,
        scope: EditScope,
        step: usize,
    },
    NoteSculpt {
        node: Id,
        scope: EditScope,
        step: usize,
        field: crate::radial::NoteSculptField,
    },
    PlacementShape(Id),
    SampleSliceMove {
        rack: Id,
        zone: u16,
        module: u16,
        index: usize,
    },
    SampleRegion {
        rack: Id,
        zone: u16,
        module: u16,
    },
    ParamPair(ParamRef, ParamRef),
    PointerDrag(u64),
    PointerParamDrag {
        gesture_id: u64,
        address: ParamRef,
    },
    PointerParamPairDrag {
        gesture_id: u64,
        a: ParamRef,
        b: ParamRef,
    },
}

/// The authored document: the project and its compiled score, its live flags
/// (outside undo), its identity across New and Open, its save state and undo
/// history. Every change to the project goes through `install`, `restore` or
/// `adopt`, so the revision, the object-ID high-water mark and history always agree.
pub struct Document {
    project: Project,
    flags: LiveFlags,
    compiled: ScoreWindow,
    preview: Option<Box<AudiblePreview>>,
    revision: u64,
    persistence_stamp: crate::generation::Generation,
    destination: DocumentPath,
    disk_identity: Option<cadence_core::store::FileIdentity>,
    save_point: SavePoint,
    asset_base: PathBuf,
    /// Distinguishes documents across New and Open; undo can cross them.
    identity: u64,
    identity_high_water: u64,
    identities: Identities,
    /// The highest object ID ever used, so new objects never reuse one.
    high_water: Id,
    undo: Vec<History>,
    redo: Vec<History>,
    coalesce_key: Option<CoalesceKey>,
}

/// Temporary replacement for the sounding patch. The document retains the
/// authored graph and its compiled score for persistence, edits and history.
struct AudiblePreview {
    project: Project,
    compiled: ScoreWindow,
    original_samples: assets::ResolvedSamples,
}

/// A proposed edit may need additional identities as it discovers splits or forks.
/// Only installing the completed project advances the document's high-water mark.
pub(crate) struct TransactionIds {
    high_water: Id,
}

impl TransactionIds {
    pub(crate) fn allocate(&mut self) -> Result<Id> {
        self.high_water = self
            .high_water
            .checked_add(1)
            .context("Object identity space exhausted")?;
        Ok(self.high_water)
    }
}

pub(crate) struct PreparedFlags {
    flags: LiveFlags,
    compiled: ScoreWindow,
    preview_score: Option<Box<ScoreWindow>>,
}

impl PreparedFlags {
    pub(super) fn compiled_song<'a>(&'a self, project: &'a Project) -> CompiledSong<'a> {
        CompiledSong {
            project,
            score: &self.compiled,
        }
    }

    pub(crate) fn flags(&self) -> &LiveFlags {
        &self.flags
    }
}

/// Read-only input to live compilation. The project and its groove bank
/// belong to the same candidate, even while another document is audible.
pub(crate) struct CompiledSong<'a> {
    project: &'a Project,
    score: &'a ScoreWindow,
}

impl CompiledSong<'_> {
    pub(crate) fn project(&self) -> &Project {
        self.project
    }

    pub(crate) fn grooves(&self) -> Arc<[CompiledFilterPattern]> {
        Arc::clone(&self.score.mixer.filter_grooves)
    }
}

struct PreparedEdit {
    retired: Vec<Retirement>,
    project: Project,
    compiled: ScoreWindow,
}

/// The validated continuation may extend only the current undo entry.
pub(super) struct PreparedExtension(PreparedEdit);

impl PreparedExtension {
    pub(super) fn project(&self) -> &Project {
        &self.0.project
    }

    pub(super) fn install(self, document: &mut Document) {
        document.install(self.0, None);
    }
}

impl Document {
    /// A short, specific label for a single edit.
    pub(crate) fn describe_edit(&self, edit: &Edit) -> String {
        let project = self.authored_project();
        let node = |id: Id| {
            project
                .node(id)
                .map_or_else(|| format!("node {id}"), |n| n.display_name())
        };
        match edit {
            Edit::SetValue {
                node: id,
                step,
                value,
            } => match value {
                Some(value) => format!("{} step {} → {value}", node(*id), step + 1),
                None => format!("{} step {} cleared", node(*id), step + 1),
            },
            Edit::SetNote { node: id, step, .. } => {
                format!("{} step {} note", node(*id), step + 1)
            }
            Edit::SetRhythm {
                node: id,
                step,
                active,
            } => format!(
                "{} step {} {}",
                node(*id),
                step + 1,
                if *active { "on" } else { "off" }
            ),
            Edit::PutNode { node: n } => format!("Edited {}", n.display_name()),
            Edit::RenameNode { id, name } => match name {
                Some(next) => format!("Renamed {} → {next}", node(*id)),
                None => format!("Cleared name on {}", node(*id)),
            },
            Edit::SetVariationStep {
                node: id,
                step,
                events,
            } => match events {
                Some(_) => format!("{} variation step {}", node(*id), step + 1),
                None => format!("{} variation step {} reverted", node(*id), step + 1),
            },
            Edit::SetNodeBypass { node: id, bypassed } => format!(
                "{} {}",
                node(*id),
                if *bypassed { "bypassed" } else { "active" }
            ),
            Edit::ResizeNode { node: id, length } => {
                format!("Resized {} → {length} steps", node(*id))
            }
            Edit::RemoveNode { id } => format!("Deleted {}", node(*id)),
            Edit::AddLaunchable { lane, entry } => format!(
                "Added {} launch slot to {}",
                node(entry.node),
                project
                    .lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::DropLaunchable { lane, node: nid } => format!(
                "Dropped {} launch slot from {}",
                node(*nid),
                project
                    .lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::SetException {
                placement,
                step,
                events,
            } => {
                let lane = project
                    .placement(*placement)
                    .map_or_else(|| format!("placement {placement}"), |(l, _)| l.name.clone());
                match events {
                    Some(_) => format!("{lane} step {} changed in this placement only", step + 1),
                    None => format!("{lane} step {} follows its node again", step + 1),
                }
            }
            Edit::PutPlacement { lane, .. } => format!(
                "Edited placement on {}",
                project
                    .lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::RemovePlacement { id } => match project.placement(*id) {
                Some((lane, pl)) => format!("Removed {} from {}", node(pl.node), lane.name),
                None => format!("Removed placement #{id}"),
            },
            Edit::PutLane { lane } => format!("Edited lane {}", lane.name),
            Edit::RemoveLane { id } => format!(
                "Deleted lane {}",
                project
                    .lane(*id)
                    .map_or_else(|| format!("#{id}"), |l| l.name.clone())
            ),
            Edit::PutSection { section } => format!("Edited section {}", section.name),
            Edit::RemoveSection { id } => format!(
                "Deleted section {}",
                project
                    .section(*id)
                    .map_or_else(|| format!("#{id}"), |s| s.name.clone())
            ),
            Edit::PutInstance { instance } => format!(
                "Placed {} at bar {}",
                project
                    .section(instance.section)
                    .map_or("section", |section| section.name.as_str()),
                project
                    .bar_map()
                    .bar_at_step(u64::from(instance.start_step))
                    .bar
                    + 1
            ),
            Edit::RemoveInstance { id } => {
                let label = project
                    .instances
                    .iter()
                    .find(|inst| inst.id == *id)
                    .and_then(|inst| {
                        project.section(inst.section).map(|sec| {
                            let bar = project
                                .bar_map()
                                .bar_at_step(u64::from(inst.start_step))
                                .bar
                                + 1;
                            format!("Removed {} at bar {bar}", sec.name)
                        })
                    });
                label.unwrap_or_else(|| format!("Removed section instance #{id}"))
            }
            Edit::RemoveRack { id } => format!(
                "Deleted rack {}",
                project
                    .rack(*id)
                    .map_or_else(|| format!("#{id}"), |r| r.name.clone())
            ),
            Edit::RemoveEffect { device } => format!(
                "Deleted effect {}",
                project
                    .device(*device)
                    .map_or_else(|| format!("#{device}"), |(_, d)| d.name.clone())
            ),
            Edit::RemoveModulation { id } => format!(
                "Deleted modulation {}",
                project
                    .modulations
                    .iter()
                    .find(|m| m.id == *id)
                    .map_or_else(|| format!("#{id}"), |m| m.name.clone())
            ),
            Edit::RemoveDuck { id } => format!(
                "Deleted duck {}",
                project
                    .ducks
                    .iter()
                    .find(|d| d.id() == *id)
                    .map_or_else(|| format!("#{id}"), |d| d.name().to_string())
            ),
            Edit::SetSectionValue {
                section,
                address,
                value,
            } => {
                let sec = project
                    .section(*section)
                    .map_or_else(|| format!("section {section}"), |s| s.name.clone());
                match value {
                    Some(_) => format!("Pinned {} in {sec}", project.param_label(*address)),
                    None => format!("Cleared {} in {sec}", project.param_label(*address)),
                }
            }
            Edit::SetInstanceValue { address, value, .. } => match value {
                Some(_) => format!(
                    "Pinned {} on section instance",
                    project.param_label(*address)
                ),
                None => format!(
                    "Cleared {} on section instance",
                    project.param_label(*address)
                ),
            },
            Edit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => {
                let sec = project
                    .section(*section)
                    .map_or_else(|| format!("section {section}"), |s| s.name.clone());
                match replacement {
                    Some(rep) => format!("Overrode {} → {} in {sec}", node(*target), node(*rep)),
                    None => format!("Cleared {} override in {sec}", node(*target)),
                }
            }
            Edit::SetInstanceNodeOverride {
                target,
                replacement,
                ..
            } => match replacement {
                Some(rep) => {
                    format!(
                        "Overrode {} → {} on section instance",
                        node(*target),
                        node(*rep)
                    )
                }
                None => format!("Cleared {} override on section instance", node(*target)),
            },
            Edit::SetTempo { bpm } => format!("Tempo {bpm:.1} BPM"),
            Edit::SetTimeSignature { time_signature } => {
                format!("Time signature {}", time_signature.label())
            }
            Edit::SetKey { root_midi, scale } => format!(
                "Key {} {}",
                cadence_core::music::note_name(*root_midi),
                cadence_core::music::scale_label(scale)
            ),
            Edit::SetBars { bars } => format!("Song length {bars} bars"),
            Edit::RenameProject { title } => format!("Song title {title}"),
            Edit::SetHarmony { node: curve } => match curve {
                Some(id) => format!("Every lane follows {}", node(*id)),
                None => "No song harmony".into(),
            },
            Edit::SetFeel { amount } => match amount {
                Some(swing) => format!("Every lane swings {:.0}%", swing * 100.0),
                None => "Song feel is straight".into(),
            },
            Edit::SetLiveTiming { .. } => "Live timing".into(),
            _ => "Edited the project".into(),
        }
    }

    pub(crate) fn new(
        project: Project,
        mut flags: LiveFlags,
        destination: DocumentPath,
        disk_identity: Option<cadence_core::store::FileIdentity>,
        asset_base: PathBuf,
        filter_grooves_bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<Self> {
        project.prune_flags(&mut flags);
        let compiled = project.compile_with_grooves(&flags, &[], filter_grooves_bank)?;
        Ok(Self {
            high_water: project.max_id(),
            identities: Identities::new(&project),
            save_point: SavePoint::new(0, &project, &flags, &asset_base),
            destination,
            disk_identity,
            project,
            flags,
            compiled,
            revision: 0,
            persistence_stamp: Default::default(),
            preview: None,
            asset_base,
            identity: 0,
            identity_high_water: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            coalesce_key: None,
        })
    }
    pub(super) fn set_filter_grooves_bank(
        &mut self,
        bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    ) {
        if let Some(trial) = &mut self.preview {
            trial.compiled.mixer.filter_grooves = Arc::clone(&bank);
        }
        self.compiled.mixer.filter_grooves = bank;
    }
    pub(crate) fn filter_grooves_bank(
        &self,
    ) -> Arc<[cadence_core::filter_patterns::CompiledFilterPattern]> {
        Arc::clone(&self.compiled.mixer.filter_grooves)
    }
    /// Transport resets and take journals always start from the authored song.
    pub(crate) fn authored_project(&self) -> &Project {
        &self.project
    }

    /// The graph displayed and heard, including an audible browser trial.
    pub fn project(&self) -> &Project {
        self.preview
            .as_ref()
            .map_or(&self.project, |trial| &trial.project)
    }
    pub fn flags(&self) -> &LiveFlags {
        &self.flags
    }
    pub fn compiled(&self) -> &ScoreWindow {
        self.preview
            .as_ref()
            .map_or(&self.compiled, |trial| &trial.compiled)
    }
    /// Increases with every recorded change, undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// The directory relative sample paths resolve against.
    pub fn asset_base(&self) -> &PathBuf {
        &self.asset_base
    }
    pub(crate) fn identity(&self) -> u64 {
        self.identity
    }
    /// Scope-local copies keep the controls that shaped their input. Rebind
    /// the authored links in the same transaction so undo and replay see no
    /// intermediate, undriven version of the node.
    pub(crate) fn inherit_material_drivers(&self, edits: &mut Vec<Edit>) -> Result<()> {
        let mut copies = HashMap::new();
        let mut high = self.high_water;
        for edit in edits.iter() {
            match edit {
                Edit::ForkNode { source, id, .. } => {
                    copies.insert(*source, *id);
                    high = high.max(*id);
                }
                Edit::PutNode { node } => high = high.max(node.id),
                _ => {}
            }
        }
        if copies.is_empty() {
            return Ok(());
        }
        let copy_target = |address: ParamRef| -> Option<ParamRef> {
            let ParamRef::Node { node, param } = address else {
                return None;
            };
            Some(ParamRef::Node {
                node: *copies.get(&node)?,
                param,
            })
        };
        for control in &self.project.macros {
            let bindings = control.bindings.iter().filter_map(|binding| {
                Some(cadence_core::macros::MacroBinding {
                    target: copy_target(binding.target)?,
                    ..*binding
                })
            });
            let mut bindings = bindings.peekable();
            if bindings.peek().is_some() {
                let mut macro_control = control.clone();
                macro_control.bindings.extend(bindings);
                edits.push(Edit::PutMacro { macro_control });
            }
        }
        for section in &self.project.sections {
            for &(address, value) in &section.values {
                if let Some(address) = copy_target(address) {
                    edits.push(Edit::SetSectionValue {
                        section: section.id,
                        address,
                        value: Some(value),
                    });
                }
            }
        }
        for visit in &self.project.instances {
            for &(address, value) in &visit.values {
                if let Some(address) = copy_target(address) {
                    edits.push(Edit::SetInstanceValue {
                        instance: visit.id,
                        address,
                        value: Some(value),
                    });
                }
            }
        }
        let mut names: Vec<_> = self
            .project
            .modulations
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let mut ids = TransactionIds { high_water: high };
        for driver in &self.project.modulations {
            if let Some(target) = copy_target(driver.target) {
                let name =
                    crate::unique_name(&driver.name, names.iter().map(String::as_str), Some(120));
                names.push(name.clone());
                edits.push(Edit::PutModulation {
                    modulation: cadence_core::material::Modulation {
                        id: ids.allocate()?,
                        name,
                        node: driver.node,
                        target,
                    },
                });
            }
        }
        Ok(())
    }

    pub(crate) fn transaction_ids(&self) -> TransactionIds {
        TransactionIds {
            high_water: self.high_water,
        }
    }

    pub(crate) fn fresh_ids(&self, count: usize) -> Result<Vec<Id>> {
        let mut ids = self.transaction_ids();
        (0..count).map(|_| ids.allocate()).collect()
    }
    /// Validate a transaction against a copy of the project, taking the sound-only
    /// fast path strictly when `self.project.sound_patch_compatible(&next)` holds.
    fn prepare(&self, edits: &[Edit]) -> Result<PreparedEdit> {
        let mut next = self.project.clone();
        next.apply_transaction_validated(edits)?;
        let compiled = self.compile_candidate(&next)?;
        Ok(PreparedEdit {
            retired: Retirement::for_edits(&self.project, edits),
            project: next,
            compiled,
        })
    }

    fn compile_candidate(&self, next: &Project) -> Result<ScoreWindow> {
        if self.project.sound_patch_compatible(next) {
            next.patch_score_sound_with_grooves(
                &self.compiled,
                &self.flags,
                self.filter_grooves_bank(),
            )
        } else {
            next.compile_with_grooves(&self.flags, &[], self.filter_grooves_bank())
        }
    }
    /// Update live mute/solo flags without creating an undo entry or advancing revision.
    pub(crate) fn prepare_flags(&self, flags: LiveFlags) -> Result<Option<PreparedFlags>> {
        self.project.validate_flags(&flags)?;
        if flags == self.flags {
            return Ok(None);
        }
        let render = |project: &Project, score: &ScoreWindow| {
            if flags.muted_lanes == self.flags.muted_lanes
                && flags.solo_lanes == self.flags.solo_lanes
            {
                project.patch_score_sound_with_grooves(score, &flags, self.filter_grooves_bank())
            } else {
                project.compile_with_grooves(&flags, &[], self.filter_grooves_bank())
            }
        };
        let compiled = render(&self.project, &self.compiled)?;
        let preview_score = self
            .preview
            .as_ref()
            .map(|trial| render(&trial.project, &trial.compiled).map(Box::new))
            .transpose()?;
        Ok(Some(PreparedFlags {
            flags,
            compiled,
            preview_score,
        }))
    }

    pub(crate) fn install_flags(&mut self, prepared: PreparedFlags) {
        self.persistence_stamp.invalidate();
        if let (Some(trial), Some(score)) = (&mut self.preview, prepared.preview_score) {
            trial.compiled = *score;
        }
        self.flags = prepared.flags;
        self.compiled = prepared.compiled;
    }

    /// History policy belongs to the document. A gesture reuses its initial
    /// snapshot only while the undo head and coalescing key still match.
    fn record_edit(
        &mut self,
        prepared: PreparedEdit,
        selection: Selection,
        gesture: Option<(CoalesceKey, bool)>,
    ) -> Project {
        let reuse = gesture.is_some_and(|(key, continuing)| {
            continuing
                && self.coalesce_key == Some(key)
                && !self.undo.is_empty()
                && self.redo.is_empty()
        });
        if !reuse {
            self.push_undo(Some(selection));
        }
        self.install(prepared, gesture.map(|(key, _)| key))
    }

    /// A kept performance spans navigation gestures but ends at the next
    /// authored revision. Only the live passage owner can issue an extension.
    pub(super) fn prepare_extension(
        &self,
        extension: crate::overrides::KeepExtension,
    ) -> Result<(PreparedExtension, Vec<Edit>, crate::overrides::GrowingKeeps)> {
        ensure!(
            self.preview.is_none(),
            "Finish the audible trial before extending a kept passage"
        );
        let (revision, edits, next) = extension.into_parts();
        ensure!(
            revision == self.revision && !self.undo.is_empty() && self.redo.is_empty(),
            "Kept passage no longer owns the current revision"
        );
        Ok((PreparedExtension(self.prepare(&edits)?), edits, next))
    }

    /// A batch may remove a destination and put an identical one back.
    /// End the lifetime without creating an empty undo step.
    fn accept_unchanged(&mut self, prepared: PreparedEdit) {
        if !prepared.retired.is_empty() {
            self.identities.observe(&self.project, &prepared.retired);
        }
    }

    fn install(&mut self, prepared: PreparedEdit, gesture: Option<CoalesceKey>) -> Project {
        self.preview = None;
        self.persistence_stamp.invalidate();
        self.coalesce_key = gesture;
        self.revision += 1;
        self.high_water = self.high_water.max(prepared.project.max_id());
        self.identities
            .observe(&prepared.project, &prepared.retired);
        if let Some(entry) = self.undo.last_mut() {
            entry.retired.extend(prepared.retired);
        }
        prepared.project.prune_flags(&mut self.flags);
        self.compiled = prepared.compiled;
        std::mem::replace(&mut self.project, prepared.project)
    }

    pub(crate) fn break_coalesce(&mut self) {
        self.coalesce_key = None;
    }
    /// Snapshot the current project as an undo entry and clear redo.
    fn push_undo(&mut self, selection: Option<Selection>) {
        if self.undo.len() >= HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(self.snapshot(selection));
        self.redo.clear();
    }
    pub(crate) fn peek_step(&self, step: HistoryStep) -> Option<&History> {
        match step {
            HistoryStep::Undo => self.undo.last(),
            HistoryStep::Redo => self.redo.last(),
        }
    }
    pub(super) fn prepare_history(
        &self,
        entry: &History,
        grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<PreparedFlags> {
        let boundary = entry.identity != self.identity;
        let flags = if boundary {
            entry.boundary_flags.clone()
        } else {
            self.flags.clone()
        };
        Self::prepare_snapshot(&entry.project, flags, grooves)
    }

    pub(super) fn apply_step(
        &mut self,
        step: HistoryStep,
        current_selection: Selection,
        prepared: PreparedFlags,
    ) -> Result<(Project, Option<Selection>)> {
        let entry = match step {
            HistoryStep::Undo => self.undo.pop(),
            HistoryStep::Redo => self.redo.pop(),
        }
        .context("History entry missing")?;
        self.coalesce_key = None;
        let mut current = self.snapshot(Some(current_selection));
        if entry.identity != self.identity {
            self.identities.history = entry.zone_history;
        }
        self.identities.observe(&entry.project, &entry.retired);
        current.retired = entry.retired;
        match step {
            HistoryStep::Undo => self.redo.push(current),
            HistoryStep::Redo => self.undo.push(current),
        }
        let restored_selection = entry.selection;
        self.high_water = self.high_water.max(entry.project.max_id());

        self.preview = None;
        let previous = std::mem::replace(&mut self.project, entry.project);
        self.install_flags(prepared);
        self.asset_base = entry.asset_base;
        if entry.identity != self.identity {
            self.destination = entry.destination;
            self.disk_identity = entry.disk_identity;
        }
        self.identity = entry.identity;
        self.revision += 1;
        Ok((previous, restored_selection))
    }

    pub(super) fn prepare_snapshot(
        project: &Project,
        mut flags: LiveFlags,
        grooves: Arc<[CompiledFilterPattern]>,
    ) -> Result<PreparedFlags> {
        project.validate()?;
        project.prune_flags(&mut flags);
        let compiled = project.compile_with_grooves(&flags, &[], grooves)?;
        Ok(PreparedFlags {
            flags,
            compiled,
            preview_score: None,
        })
    }

    fn install_snapshot(
        &mut self,
        project: Project,
        prepared: PreparedFlags,
        identity: u64,
    ) -> Project {
        self.push_undo(None);
        if identity != self.identity {
            self.identities.history = ZoneHistory::default();
        }
        self.flags = prepared.flags;
        self.install(
            PreparedEdit {
                retired: vec![Retirement::Snapshot],
                project,
                compiled: prepared.compiled,
            },
            None,
        )
    }

    pub(super) fn next_identity(&self) -> Result<u64> {
        self.identity_high_water
            .checked_add(1)
            .context("Project identity exhausted")
    }

    pub(super) fn install_recovery(
        &mut self,
        project: Project,
        prepared: PreparedFlags,
    ) -> Project {
        let previous = self.install_snapshot(project, prepared, self.identity);
        // Session recovery can refer to a different song after New, Open or
        // Save As. The launch path alone cannot authorize replacing that file.
        self.destination = DocumentPath::Suggested(self.save_path().clone());
        self.disk_identity = None;
        previous
    }

    pub(super) fn adopt(
        &mut self,
        project: Project,
        prepared: PreparedFlags,
        identity: u64,
        base: PathBuf,
        destination: DocumentPath,
        disk_identity: Option<cadence_core::store::FileIdentity>,
    ) {
        self.install_snapshot(project, prepared, identity);
        self.asset_base = base;
        if matches!(destination, DocumentPath::Opened(_)) {
            self.save_point =
                SavePoint::new(identity, &self.project, &self.flags, &self.asset_base);
        }
        self.destination = destination;
        self.disk_identity = disk_identity;
        self.identity_high_water = identity;
        self.identity = identity;
    }
    fn snapshot(&self, selection: Option<Selection>) -> History {
        History {
            project: self.project.clone(),
            boundary_flags: self.flags.clone(),
            zone_history: self.identities.history.clone(),
            retired: Vec::new(),
            asset_base: self.asset_base.clone(),
            destination: self.destination.clone(),
            disk_identity: self.disk_identity,
            identity: self.identity,
            selection,
        }
    }
}

/// Computes a portable relative path (`./...` or `../...`) from `from_dir` to `to_file`.
pub(crate) fn relative_path(from_dir: &Path, to_file: &Path) -> Option<String> {
    use std::path::Component;
    let from_comps: Vec<_> = from_dir.components().collect();
    let to_comps: Vec<_> = to_file.components().collect();
    let common = from_comps
        .iter()
        .zip(&to_comps)
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for comp in &from_comps[common..] {
        if matches!(comp, Component::Normal(_)) {
            parts.push("..".into());
        }
    }
    for comp in &to_comps[common..] {
        if let Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().into_owned());
        }
    }
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join("/");
    if joined.starts_with("../") {
        Some(joined)
    } else {
        Some(format!("./{joined}"))
    }
}

/// Only rebind decoded media when sampler assignments or diagnostic labels change.
pub(crate) fn sample_bindings_changed(before: &Project, after: &Project) -> bool {
    before.sample_bindings().ne(after.sample_bindings())
}
