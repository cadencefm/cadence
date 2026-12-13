//! Loading, saving, committing edits and undo history.
use super::*;
use cadence_core::filter_patterns::CompiledFilterPattern;
use cadence_core::sampler::GeneratedSample;
mod identity;
mod persistence;
mod preview;
pub(crate) use identity::ZoneIdentity;
use identity::{Identities, Retirement, ZoneHistory};
use persistence::SavePoint;
pub use persistence::{DocumentPath, DurableDocument, PersistenceStamp};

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

use crate::live_session::{PreparedPlayback, Ride};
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
    identity: u64,
    selection: Option<Selection>,
}

impl History {
    pub(crate) fn identity(&self) -> u64 {
        self.identity
    }
    pub(crate) fn project(&self) -> &Project {
        &self.project
    }
}

/// Which way to move through undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryStep {
    Undo,
    Redo,
}

/// Key identifying consecutive held nudges or continuous gestures that coalesce into a single undo entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoalesceKey {
    Param(ParamRef),
    Zone {
        rack: Id,
        zone_idx: usize,
        field: ZoneControl,
    },
    PlacementContext(Id),
    PlacementPhase(Id),
    PlacementOffset(Id),
    DuckField(Id, crate::DuckField),
    Macro(u8),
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
    NodeValue {
        node: Id,
        step: usize,
    },
    NodeParameter(Id),
    PlacementShape(Id),
    SampleSliceMove {
        rack: Id,
        zone: u16,
        module: u16,
        index: usize,
    },
    SampleLoopXfade {
        rack: Id,
        zone: u16,
        module: u16,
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

/// Side effects prepared with the candidate song and released on acceptance.
#[derive(Default)]
struct EditEffects {
    gesture: Option<(CoalesceKey, bool)>,
    boundary: Option<cadence_core::material::Boundary>,
    rides: Vec<Ride>,
    sample: Option<GeneratedSample>,
}

impl Document {
    pub(crate) fn new(
        project: Project,
        mut flags: LiveFlags,
        destination: DocumentPath,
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
    ) {
        let reuse = gesture.is_some_and(|(key, continuing)| {
            continuing
                && self.coalesce_key == Some(key)
                && !self.undo.is_empty()
                && self.redo.is_empty()
        });
        if !reuse {
            self.push_undo(Some(selection));
        }
        self.install(prepared, gesture.map(|(key, _)| key));
    }

    /// A kept performance spans navigation gestures but ends at the next
    /// authored revision. Only the live passage owner can issue an extension.
    fn prepare_extension(
        &self,
        extension: crate::overrides::KeepExtension,
    ) -> Result<(PreparedEdit, Vec<Edit>, crate::overrides::GrowingKeeps)> {
        let (revision, edits, next) = extension.into_parts();
        ensure!(
            revision == self.revision && !self.undo.is_empty() && self.redo.is_empty(),
            "Kept passage no longer owns the current revision"
        );
        Ok((self.prepare(&edits)?, edits, next))
    }

    /// A batch may remove a destination and put an identical one back.
    /// End the lifetime without creating an empty undo step.
    fn accept_unchanged(&mut self, prepared: PreparedEdit) {
        if !prepared.retired.is_empty() {
            self.identities.observe(&self.project, &prepared.retired);
        }
    }

    fn install(&mut self, prepared: PreparedEdit, gesture: Option<CoalesceKey>) {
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
        self.project = prepared.project;
        self.compiled = prepared.compiled;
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
    fn prepare_history(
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

    fn apply_step(
        &mut self,
        step: HistoryStep,
        current_selection: Selection,
        prepared: PreparedFlags,
    ) -> Result<Option<Selection>> {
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
        self.project = entry.project;
        self.install_flags(prepared);
        self.asset_base = entry.asset_base;
        if entry.identity != self.identity {
            self.destination = entry.destination;
        }
        self.identity = entry.identity;
        self.revision += 1;
        Ok(restored_selection)
    }

    fn prepare_snapshot(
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

    fn install_snapshot(&mut self, project: Project, prepared: PreparedFlags, identity: u64) {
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
        );
    }

    fn next_identity(&self) -> Result<u64> {
        self.identity_high_water
            .checked_add(1)
            .context("Project identity exhausted")
    }

    fn install_recovery(&mut self, project: Project, prepared: PreparedFlags) {
        self.install_snapshot(project, prepared, self.identity);
        // Session recovery can refer to a different song after New, Open or
        // Save As. The launch path alone cannot authorize replacing that file.
        self.destination = DocumentPath::Suggested(self.save_path().clone());
    }

    fn adopt(
        &mut self,
        project: Project,
        prepared: PreparedFlags,
        identity: u64,
        base: PathBuf,
        destination: DocumentPath,
    ) {
        self.install_snapshot(project, prepared, identity);
        self.asset_base = base;
        if matches!(destination, DocumentPath::Opened(_)) {
            self.save_point =
                SavePoint::new(identity, &self.project, &self.flags, &self.asset_base);
        }
        self.destination = destination;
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

struct FromHereRewrite {
    edits: Vec<Edit>,
    fork_id: Option<Id>,
    status: String,
}

/// Only rebind decoded media when sampler assignments or diagnostic labels change.
pub(crate) fn sample_bindings_changed(before: &Project, after: &Project) -> bool {
    before.sample_bindings().ne(after.sample_bindings())
}
/// Musical edits that can be redirected to another definition without changing
/// the stage's input cables. Topology and explicitly addressed actions stay separate.
struct NodeEditTarget<'a> {
    id: &'a mut Id,
    name: Option<&'a mut Option<String>>,
}

impl NodeEditTarget<'_> {
    fn redirect(self, id: Id, source_name: Option<&str>, target_name: Option<&str>) {
        *self.id = id;
        // Preserve an intentional rename. An unchanged label belongs to the
        // source, so copying it would create two nodes with the same name.
        if let Some(current) = self.name {
            if current.as_deref() == source_name {
                *current = target_name.map(str::to_owned);
            }
        }
    }
}

fn node_edit_target(edit: &mut Edit) -> Option<NodeEditTarget<'_>> {
    match edit {
        Edit::SetNote { node, .. }
        | Edit::SetRhythm { node, .. }
        | Edit::SetValue { node, .. }
        | Edit::ResizeNode { node, .. }
        | Edit::SetVariationStep { node, .. }
        | Edit::SetNodeBypass { node, .. }
        | Edit::SetParam {
            address: ParamRef::Node { node, .. },
            ..
        } => Some(NodeEditTarget {
            id: node,
            name: None,
        }),
        Edit::RenameNode { id, name } => Some(NodeEditTarget {
            id,
            name: Some(name),
        }),
        Edit::PutNode { node } => Some(NodeEditTarget {
            id: &mut node.id,
            name: Some(&mut node.name),
        }),
        _ => None,
    }
}

impl CoalesceKey {
    fn redirect_material(&mut self, target: Id) {
        match self {
            Self::NodeStep { node, .. }
            | Self::NodeValue { node, .. }
            | Self::NoteSculpt { node, .. }
            | Self::NodeParameter(node)
            | Self::Param(ParamRef::Node { node, .. })
            | Self::PointerParamDrag {
                address: ParamRef::Node { node, .. },
                ..
            } => *node = target,
            _ => {}
        }
    }
}

/// A planned edit carries its musical scope and the effects that must succeed with it.
/// Document history, publication and recording remain private to command execution.
pub(crate) enum Write {
    Project(Vec<Edit>, String),
    Material(Vec<Edit>, String),
    Step(Edit),
    Gesture(Vec<Edit>, String, CoalesceKey, bool),
    Generated(Vec<Edit>, String, GeneratedSample),
    Parameter(ParamRef, f32, String, Option<CoalesceKey>),
    Reset(ParamRef, f32, String),
    Pair(Vec<Edit>, String, CoalesceKey, Vec<Ride>),
    ControllerPoint(Vec<Edit>, String, ParamRef, Id, bool),
}

impl Write {
    pub(in crate::controller::dispatch) fn publish(self, app: &mut App) -> Result<Outcome> {
        match self {
            Self::Project(edits, label) => app.commit(edits, label),
            Self::Material(edits, label) => app.commit_material(edits, label),
            Self::Step(edit) => {
                let label = app.describe_edit(&edit);
                app.commit_material(vec![edit], label)
            }
            Self::Gesture(edits, label, key, merge) => {
                app.commit_coalesced(edits, label, key, merge)
            }
            Self::Generated(edits, label, sample) => {
                app.commit_generated_sample(edits, label, sample)
            }
            Self::Parameter(address, value, label, key) => {
                app.commit_param(address, value, label, key)
            }
            Self::Reset(address, value, label) => {
                let edits = app.param_edits(address, value)?;
                app.publish_param(address, edits, label, None)
            }
            Self::Pair(edits, label, key, rides) => {
                app.commit_control_pair(edits, label, key, rides)
            }
            Self::ControllerPoint(edits, label, target, node, merge) => {
                app.commit_midi_point(edits, label, target, node, merge)
            }
        }
    }
}

impl App {
    pub(in crate::controller::dispatch) fn commit_material(
        &mut self,
        edits: Vec<Edit>,
        label: String,
    ) -> Result<Outcome> {
        self.commit_material_gesture(edits, label, None, Vec::new())
    }

    /// The first edit of inherited material installs the replacement and mutates
    /// it in the same transaction. Explicit project commands keep their own IDs.
    fn commit_material_gesture(
        &mut self,
        mut edits: Vec<Edit>,
        label: String,
        mut gesture: Option<(CoalesceKey, bool)>,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        let scope = self.lenses().material_state().edit_scope;
        let in_material_rack = self.focused_deck_kind() == Some(DeckKind::Pattern);
        // Coalesced gestures also carry sound controls. Only stage edits are
        // restricted here. Step edits are already typed as SetException.
        if in_material_rack
            && edits.iter_mut().any(|edit| {
                node_edit_target(edit).is_some()
                    || matches!(
                        edit,
                        Edit::RemoveNode { .. }
                            | Edit::ForkNode { .. }
                            | Edit::FreezeNode { .. }
                            | Edit::SetSectionNodeOverride { .. }
                            | Edit::SetInstanceNodeOverride { .. }
                    )
            })
        {
            self.material_context().check()?;
            scope.ensure_stage_editable()?;
        }
        if self.playback.session.is_from_here_armed() {
            return self.commit_with_rides(edits, label, rides);
        }
        let Some(owner) = scope.override_scope().filter(|_| in_material_rack) else {
            return self.commit_inner(
                edits,
                label,
                EditEffects {
                    gesture,
                    rides,
                    ..Default::default()
                },
            );
        };
        // An authoring sheet may already have allocated IDs for new side inputs.
        let high_water = edits
            .iter()
            .fold(self.playback.doc.high_water, |high, edit| match edit {
                Edit::PutNode { node } => high.max(node.id),
                Edit::ForkNode { id, .. } => high.max(*id),
                _ => high,
            });
        let mut ids = TransactionIds { high_water };
        let mut targets = HashMap::new();
        let mut prefix = Vec::new();
        for edit in &mut edits {
            let Some(destination) = node_edit_target(edit) else {
                continue;
            };
            let source = *destination.id;
            if self.node(source).is_none() {
                continue;
            }
            let authored = scope.authored_stage_id(self.project(), source);
            let (effective, installed) =
                self.project().resolve_node_override(Some(owner), authored);
            let target = if let Some(&id) = targets.get(&authored) {
                id
            } else if installed == Some(owner) {
                effective
            } else {
                let id = ids.allocate()?;
                prefix.push(Edit::ForkNode {
                    source: effective,
                    id,
                    name: None,
                });
                prefix.push(scope.override_edit(authored, Some(id))?);
                id
            };
            targets.insert(authored, target);
            if source != target {
                destination.redirect(
                    target,
                    self.node(source).and_then(Node::name_str),
                    self.node(target).and_then(Node::name_str),
                );
            }
            if let Some((key, _)) = &mut gesture {
                key.redirect_material(target);
            }
        }
        let next = self
            .selected_node()
            .and_then(|id| targets.get(&scope.authored_stage_id(self.project(), id)))
            .copied();
        prefix.append(&mut edits);
        self.playback.doc.inherit_material_drivers(&mut prefix)?;
        let out = self.commit_inner(
            prefix,
            label,
            EditEffects {
                gesture,
                rides,
                ..Default::default()
            },
        )?;
        if let Some(id) = next {
            self.focus_material_replacement(id);
        }
        Ok(out)
    }

    pub(in crate::controller::dispatch) fn commit(
        &mut self,
        edits: Vec<Edit>,
        label: String,
    ) -> Result<Outcome> {
        self.commit_song(edits, label, EditEffects::default())
    }

    pub(in crate::controller::dispatch) fn commit_score_group(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: Option<CoalesceKey>,
    ) -> Result<Outcome> {
        self.commit_song(
            edits,
            label,
            EditEffects {
                gesture: key.map(|key| (key, true)),
                ..EditEffects::default()
            },
        )
    }

    pub(in crate::controller::dispatch) fn commit_generated_sample(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        sample: GeneratedSample,
    ) -> Result<Outcome> {
        self.commit_song(
            edits,
            label,
            EditEffects {
                sample: Some(sample),
                ..Default::default()
            },
        )
    }

    pub(in crate::controller::dispatch) fn commit_with_rides(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        self.commit_song(
            edits,
            label,
            EditEffects {
                rides,
                ..Default::default()
            },
        )
    }

    fn commit_song(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        effects: EditEffects,
    ) -> Result<Outcome> {
        if !self.playback.session.is_from_here_armed() {
            return self.commit_inner(edits, label, effects);
        }
        let (edits, label, fork) = match self.rewrite_edits_from_here(&edits)? {
            Some(rewrite) => (
                rewrite.edits,
                format!("{label}{}", rewrite.status),
                rewrite.fork_id,
            ),
            None => (edits, label, None),
        };
        let out = self.commit_inner(edits, label, effects)?;
        self.playback.session.set_from_here(false);
        if let Some(id) = fork {
            self.choose_node(Some(id));
        }
        Ok(out)
    }

    /// Rewrite a single-node edit when `'` ("from here") is armed: forks the edited node
    /// (plus any downstream nodes that depend on it), redirects the edit onto the fork, and
    /// splits/retargets Song placements as well as Section and Instance items from the boundary
    /// bar onward so everything before `from_step` stays untouched — all in one undoable
    /// transaction.
    fn rewrite_edits_from_here(&self, edits: &[Edit]) -> Result<Option<FromHereRewrite>> {
        if edits.len() != 1 {
            return Ok(None);
        }
        let mut redirected = edits[0].clone();
        let Some(destination) = node_edit_target(&mut redirected) else {
            return Ok(None);
        };
        let project = self.project();
        let target_node = *destination.id;
        let Some(orig_node) = project.node(target_node) else {
            return Ok(None);
        };
        let bar_map = project.bar_map();
        let from_step = if self.live().playing {
            let at = self.live().boundary(project, project.timing.launch)?;
            bar_map.snap_bar_down(self.song_position(at)) as u32
        } else {
            bar_map.snap_bar_down(u64::from(self.arrange_ui().step)) as u32
        };
        let from_i = from_step as i32;
        let bar_num = bar_map.bar_at_step(u64::from(from_step)).bar as u32 + 1;
        let mut ids = self.playback.doc.transaction_ids();
        let mut node_map: HashMap<Id, Id> = HashMap::new();
        let mut new_edits: Vec<Edit> = Vec::new();
        let mut existing_node_names: Vec<String> = project
            .nodes
            .iter()
            .filter_map(|n| n.name_str().map(str::to_string))
            .collect();

        // 1. Fork the target node itself, then apply the incoming edit to the fork.
        let forked_root = ids.allocate()?;
        let mut root_copy = orig_node.clone();
        root_copy.id = forked_root;
        root_copy.name = orig_node.name_str().map(|orig_name| {
            let unique = crate::unique_name_in(
                &format!("{orig_name} B{bar_num}"),
                existing_node_names.iter().map(String::as_str),
            );
            existing_node_names.push(unique.clone());
            unique
        });
        node_map.insert(target_node, forked_root);

        destination.redirect(forked_root, orig_node.name_str(), root_copy.name.as_deref());
        new_edits.push(Edit::PutNode { node: root_copy });
        new_edits.push(redirected);

        // 2. Transitively fork any downstream nodes whose source(s) were forked.
        let mut changed = true;
        while changed {
            changed = false;
            for node in &project.nodes {
                if node_map.contains_key(&node.id) {
                    continue;
                }
                if node.body.sources().iter().any(|s| node_map.contains_key(s)) {
                    let fid = ids.allocate()?;
                    let mut forked = node.clone();
                    forked.id = fid;
                    forked.name = node.name_str().map(|orig_name| {
                        let unique = crate::unique_name_in(
                            &format!("{orig_name} B{bar_num}"),
                            existing_node_names.iter().map(String::as_str),
                        );
                        existing_node_names.push(unique.clone());
                        unique
                    });
                    forked.body = remap_node_sources(&node.body, &node_map);
                    node_map.insert(node.id, fid);
                    new_edits.push(Edit::PutNode { node: forked });
                    changed = true;
                }
            }
        }

        let mut any_sheet_touched = false;

        // 3. Split/retarget Song-sheet placements on every lane from `from_step` onward.
        for lane in &project.lanes {
            let mut updated_placements = Vec::with_capacity(lane.placements.len() + 2);
            let mut lane_touched = false;
            for pl in &lane.placements {
                let Some(&forked_node) = node_map.get(&pl.node) else {
                    updated_placements.push(pl.clone());
                    continue;
                };
                let start = pl.start_step;
                let end = pl.start_step + pl.length_steps as i32;
                if end <= from_i {
                    updated_placements.push(pl.clone());
                } else if start >= from_i {
                    let mut moved = pl.clone();
                    moved.node = forked_node;
                    updated_placements.push(moved);
                    lane_touched = true;
                } else {
                    // Straddles `from_step`: head keeps original, tail plays forked node.
                    let head_len = (from_i - start) as u32;
                    let mut tail = pl.trimmed(head_len, (end - from_i) as u32);
                    tail.id = ids.allocate()?;
                    tail.node = forked_node;
                    let head = pl.trimmed(0, head_len);
                    updated_placements.push(head);
                    updated_placements.push(tail);
                    lane_touched = true;
                }
            }
            if lane_touched {
                any_sheet_touched = true;
                let mut next_lane = lane.clone();
                next_lane.placements = updated_placements;
                new_edits.push(Edit::PutLane { lane: next_lane });
            }
        }

        // 4. Split/retarget Section and Instance sheets from `from_step` onward.
        let mut sec_updates: HashMap<Id, Section> = HashMap::new();
        let mut inst_updates: HashMap<Id, SectionInstance> = HashMap::new();
        let mut updated_in_section: std::collections::HashSet<Id> =
            std::collections::HashSet::new();

        // 4a. Existing Instance overrides (`Sheet::Instance`) and instance harmony.
        for inst in &project.instances {
            let mut updated_overrides = Vec::with_capacity(inst.overrides.len() + 2);
            let mut inst_touched = false;
            let mut next_harmony = inst.conductor.harmony;
            if inst.start_step >= from_step {
                if let Some(fh) = next_harmony.and_then(|h| node_map.get(&h).copied()) {
                    next_harmony = Some(fh);
                    inst_touched = true;
                }
            }
            for item in &inst.overrides {
                let Item::Play { lane, placement } = item else {
                    updated_overrides.push(item.clone());
                    continue;
                };
                let Some(&forked_node) = node_map.get(&placement.node) else {
                    updated_overrides.push(item.clone());
                    continue;
                };
                let abs_start = inst.start_step as i32 + placement.start_step;
                let abs_end = abs_start + placement.length_steps as i32;
                if abs_end <= from_i {
                    updated_overrides.push(item.clone());
                } else if abs_start >= from_i {
                    let mut moved = placement.clone();
                    moved.node = forked_node;
                    updated_overrides.push(Item::Play {
                        lane: *lane,
                        placement: moved,
                    });
                    inst_touched = true;
                } else {
                    let head_len = (from_i - abs_start) as u32;
                    let tail_len = (abs_end - from_i) as u32;
                    let head = placement.trimmed(0, head_len);
                    let mut tail = placement.trimmed(head_len, tail_len);
                    tail.id = ids.allocate()?;
                    tail.node = forked_node;
                    updated_overrides.push(Item::Play {
                        lane: *lane,
                        placement: head,
                    });
                    updated_overrides.push(Item::Play {
                        lane: *lane,
                        placement: tail,
                    });
                    inst_touched = true;
                }
            }
            if inst_touched {
                let mut next_inst = inst.clone();
                next_inst.conductor.harmony = next_harmony;
                next_inst.overrides = updated_overrides;
                inst_updates.insert(inst.id, next_inst);
            }
        }

        // 4b. Sections whose every placed instance starts at or after `from_step` can update
        //     directly in `Section.items` / `Section.conductor.harmony`. Sections with any earlier
        //     or straddling instance stay intact so bars before `from_step` never change.
        for sec in &project.sections {
            let instances = project.instances_of(sec.id);
            if instances.is_empty() {
                continue;
            }
            let mut next_sec = sec.clone();
            let mut sec_touched = false;

            if let Some(fh) = sec
                .conductor
                .harmony
                .and_then(|h| node_map.get(&h).copied())
            {
                if instances.iter().all(|i| i.start_step >= from_step) {
                    next_sec.conductor.harmony = Some(fh);
                    sec_touched = true;
                } else {
                    for inst in &instances {
                        if inst.start_step >= from_step && inst.conductor.harmony.is_none() {
                            let entry = inst_updates
                                .entry(inst.id)
                                .or_insert_with(|| (*inst).clone());
                            if entry.conductor.harmony.is_none() {
                                entry.conductor.harmony = Some(fh);
                            }
                        }
                    }
                }
            }

            for item in &mut next_sec.items {
                let Some(place) = item.as_play_mut() else {
                    continue;
                };
                let Some(&forked_node) = node_map.get(&place.node) else {
                    continue;
                };
                if instances
                    .iter()
                    .all(|i| i.start_step as i32 + place.start_step >= from_i)
                {
                    place.node = forked_node;
                    updated_in_section.insert(place.id);
                    sec_touched = true;
                }
            }
            if sec_touched {
                sec_updates.insert(sec.id, next_sec);
            }
        }

        // 4c. Remaining visible `Sheet::Section` spans at or after `from_step` (from earlier or
        //     straddling section instances) become non-overlapping `Sheet::Instance` overrides
        //     via `project.sheets()`.
        let sheets = project.sheets();
        for lane in &project.lanes {
            for played in sheets.lane(lane.id) {
                if played.sheet != cadence_core::material::Sheet::Section
                    || played.until <= from_step
                {
                    continue;
                }
                let Some(place) = played.as_play() else {
                    continue;
                };
                if updated_in_section.contains(&place.id) {
                    continue;
                }
                let Some(&forked_node) = node_map.get(&place.node) else {
                    continue;
                };
                let Some(inst_at) = played.instance else {
                    continue;
                };
                let seg_from = played.from.max(from_step);
                let seg_until = played.until;
                if seg_from >= seg_until {
                    continue;
                }
                let skip = (i64::from(seg_from) - i64::from(place.start_step)) as u32;
                let len = seg_until - seg_from;
                let mut override_place = place.trimmed(skip, len);
                override_place.id = ids.allocate()?;
                override_place.node = forked_node;
                let mut item = Item::from_placed(lane.id, &override_place, inst_at.start_step);
                if played.item_phase == Some(PhaseMode::Song) {
                    if let Some(p) = item.as_play_mut() {
                        p.phase = PhaseMode::Song;
                        p.offset_steps = override_place.offset_steps;
                    }
                }
                let Some(orig_inst) = project.instance(inst_at.id) else {
                    continue;
                };
                let entry = inst_updates
                    .entry(inst_at.id)
                    .or_insert_with(|| orig_inst.clone());
                entry.overrides.push(item);
            }
        }

        for sec in &project.sections {
            if let Some(updated) = sec_updates.remove(&sec.id) {
                any_sheet_touched = true;
                new_edits.push(Edit::PutSection { section: updated });
            }
        }
        for inst in &project.instances {
            if let Some(updated) = inst_updates.remove(&inst.id) {
                any_sheet_touched = true;
                new_edits.push(Edit::PutInstance { instance: updated });
            }
        }

        // Keep an unnamed forked root alive if no sheet item at or after `from_step` pointed to it,
        // so `gc_unnamed_nodes()` does not collect the node that `selected_node` switches onto.
        if !any_sheet_touched && !orig_node.is_named() {
            let fallback_name = crate::unique_name_in(
                &format!("{} B{bar_num}", orig_node.display_name()),
                existing_node_names.iter().map(String::as_str),
            );
            if let Some(Edit::PutNode { node }) = new_edits.get_mut(0) {
                node.name = Some(fallback_name.clone());
            }
            if let Some(Edit::PutNode { node }) = new_edits.get_mut(1) {
                node.name = Some(fallback_name);
            }
        }

        Ok(Some(FromHereRewrite {
            edits: new_edits,
            fork_id: Some(forked_root),
            status: format!(" · forked from bar {bar_num}"),
        }))
    }
    pub(in crate::controller::dispatch) fn commit_param(
        &mut self,
        address: ParamRef,
        value: f32,
        label: String,
        gesture: Option<CoalesceKey>,
    ) -> Result<Outcome> {
        let (edits, label) = self.build_param_edits(address, value, label)?;
        self.publish_param(address, edits, label, gesture)
    }

    pub(crate) fn build_param_edits(
        &self,
        address: ParamRef,
        value: f32,
        default_label: String,
    ) -> Result<(Vec<Edit>, String)> {
        let edits = self.param_edits(address, value)?;
        let label = match edits.as_slice() {
            [Edit::SetFeel { amount: None }] => "Song feel is straight".into(),
            _ => default_label,
        };
        Ok((edits, label))
    }

    fn param_edits(&self, address: ParamRef, value: f32) -> Result<Vec<Edit>> {
        if let ParamRef::Module {
            rack,
            zone,
            module,
            param: ModuleParam::LoopMode,
        } = address
        {
            let frames = self.module_sample_frames(rack, zone, module);
            let edits = self
                .sampler_module_at(rack, zone, module)
                .context("Sampler module missing")?
                .params()
                .loop_mode_changes(value, frames)?
                .map(|(param, value)| Edit::SetParam {
                    address: ParamRef::Module {
                        rack,
                        zone,
                        module,
                        param,
                    },
                    value,
                })
                .collect();
            return Ok(edits);
        }

        if let ParamRef::Effect {
            device,
            param: cadence_core::mixer::EffectParam::EnvPattern,
        } = address
        {
            if self.effect(device).is_some_and(|(_, dev)| {
                matches!(
                    dev.kind,
                    cadence_core::mixer::EffectKind::Filter(p) if p.env_node_id.is_some()
                )
            }) {
                let edit = self.effect_edit(device, |d| {
                    if let cadence_core::mixer::EffectKind::Filter(fp) = &mut d.kind {
                        fp.env_node_id = None;
                        fp.env_pattern = value
                            .round()
                            .clamp(0.0, f32::from(crate::param_ops::FILTER_BANK_MAX_INDEX))
                            as u8;
                    }
                    Ok(())
                })?;
                return Ok(vec![edit]);
            }
        }

        if let ParamRef::Song {
            slot: cadence_core::params::ConductorSlotParam::Feel,
        } = address
        {
            if value <= 0.0 {
                return Ok(vec![Edit::SetFeel { amount: None }]);
            }
        }

        Ok(vec![Edit::SetParam { address, value }])
    }

    fn publish_param(
        &mut self,
        address: ParamRef,
        edits: Vec<Edit>,
        label: String,
        gesture: Option<CoalesceKey>,
    ) -> Result<Outcome> {
        let focused_mixer_send = if let ParamRef::Send {
            rack: RackRef::Rack(rack_id),
            target,
        } = address
        {
            if self.selected_rack() == RackRef::Rack(rack_id) {
                if let MixerSlot::Send(idx) = self.mixer_ui().slot() {
                    self.mixer_focused_send(idx)
                        .filter(|&(r, t)| r == rack_id && t == target)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let focused_detail_send = matches!(address, ParamRef::Send { .. })
            && matches!(self.detail(), Detail::Rack(_))
            && self
                .control_descriptors()
                .get(self.control_cursor())
                .is_some_and(|c| matches!(c.target, ControlTarget::Param(a) if a == address));

        let gesture = Some((
            gesture.unwrap_or(CoalesceKey::Param(address)),
            gesture.is_some(),
        ));
        let out = if matches!(address, ParamRef::Node { .. }) {
            self.commit_material_gesture(edits, label, gesture, Vec::new())?
        } else {
            self.commit_inner(
                edits,
                label,
                EditEffects {
                    gesture,
                    ..Default::default()
                },
            )?
        };

        if let Some((rack_id, target)) = focused_mixer_send {
            if let Some(new_idx) = self
                .rack_send_targets(rack_id)
                .iter()
                .position(|&(t, _)| t == target)
            {
                self.apply(crate::Cursor::Mixer(MixerSlot::Send(new_idx)));
            }
        }
        if focused_detail_send {
            if let Some(new_idx) = self
                .control_descriptors()
                .iter()
                .position(|c| matches!(c.target, ControlTarget::Param(a) if a == address))
            {
                self.apply(crate::Cursor::Control(new_idx));
            }
        }
        Ok(out)
    }
    pub(in crate::controller::dispatch) fn commit_coalesced(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.commit_material_gesture(edits, label, Some((key, coalesce)), Vec::new())
    }
    fn commit_control_pair(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        if edits.is_empty() {
            let changed = self
                .playback
                .session
                .apply_rides(&self.playback.doc, rides)?;
            self.set_status(label);
            return Ok(Outcome {
                changed,
                ..Outcome::default()
            });
        }
        self.commit_material_gesture(edits, label, Some((key, true)), rides)
    }

    /// A written CC point and the handoff from its live ride share a window
    /// and one recording boundary, including when the point is unchanged.
    fn commit_midi_point(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        target: ParamRef,
        node: Id,
        coalesce: bool,
    ) -> Result<Outcome> {
        let releases = self
            .live()
            .live_value(target)
            .map(|_| Ride::release(target, label.clone()))
            .into_iter()
            .collect();
        self.commit_inner(
            edits,
            label,
            EditEffects {
                gesture: Some((CoalesceKey::MidiCcRecord { target, node }, coalesce)),
                boundary: Some(cadence_core::material::Boundary::Now),
                rides: releases,
                ..Default::default()
            },
        )
    }

    fn commit_inner(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        effects: EditEffects,
    ) -> Result<Outcome> {
        self.on_authored_song(|app| app.publish_edits(edits, label, effects))
    }

    fn publish_edits(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        effects: EditEffects,
    ) -> Result<Outcome> {
        let EditEffects {
            gesture,
            boundary,
            rides,
            sample,
        } = effects;
        let prepared = self.playback.doc.prepare(&edits)?;
        let next = &prepared.project;
        if let Some(generated) = &sample {
            let locator = &generated.decoded().path_label;
            ensure!(
                next.references_sample(locator)
                    && !self
                        .playback
                        .doc
                        .authored_project()
                        .references_sample(locator),
                "Expected a new sampler assignment for {locator}"
            );
        }
        let suspend =
            follow::material_changed(self.project(), next) || follow::points_edited(&edits);
        if next == self.project() {
            let mut out = Outcome::default();
            if !rides.is_empty() {
                out.changed |= self
                    .playback
                    .session
                    .apply_rides(&self.playback.doc, rides)?;
            }
            self.playback.doc.accept_unchanged(prepared);
            if suspend {
                self.suspend_follow();
            }
            self.set_status(label);
            return Ok(out);
        }
        let live = self.playback.session.prepare_song(
            &self.playback.doc,
            CompiledSong {
                project: next,
                score: &prepared.compiled,
            },
            edits,
            boundary,
            &label,
            rides,
        )?;
        if suspend {
            self.suspend_follow();
        }
        let previous = self.project().clone();
        let samples_changed = sample_bindings_changed(&previous, next);
        self.playback
            .doc
            .record_edit(prepared, self.lenses().selection(), gesture);
        self.playback.session.publish(live);
        if let Some(sample) = sample {
            self.assets.register_generated(sample);
        }
        self.editor
            .rebind_song(&previous, self.playback.doc.project());
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.normalize_focus();
        self.set_status(label);
        let mut out = Outcome {
            changed: true,
            samples_changed,
            ..Outcome::default()
        };
        self.validate_active_audition(&mut out)?;
        Ok(out)
    }
    pub(crate) fn grow_active_keeps(&mut self) -> Result<Outcome> {
        let Some(extension) = self.playback.session.plan_growth(&self.playback.doc)? else {
            return Ok(Outcome::default());
        };
        self.on_authored_song(|app| {
            let (edit, edits, next) = app.playback.doc.prepare_extension(extension)?;
            let live =
                app.playback
                    .session
                    .prepare_growth(&app.playback.doc, &edit.project, edits)?;
            app.playback.doc.install(edit, None);
            app.playback.session.publish(live);
            app.playback.session.begin_growth(next);
            Ok(Outcome {
                changed: true,
                ..Outcome::default()
            })
        })
    }

    /// Seal any active take journal before switching documents, stopping cleanly, or exiting.
    pub(in crate::controller::dispatch) fn finish_active_take(&mut self) -> Result<()> {
        self.playback.session.finish_take(self.io.as_ref())
    }

    /// One shutdown path run on every clean exit: seals an active take,
    /// releases held keyboard and MIDI notes, and stops transport/audition.
    pub fn shutdown(&mut self) -> Outcome {
        if let Err(error) = self.finish_take_for_exit() {
            self.set_status(format!("Take save error on exit: {error:#}"));
        }
        let mut out = self.release_all_notes();
        self.playback.session.set_playing(false);
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    /// Reset all document-scoped session, performance and transport state
    /// after New, Open or cross-document undo/redo.
    fn reset_session_for_document(
        &mut self,
        live: PreparedPlayback,
        incoming: assets::ProjectCatalogs,
    ) -> Outcome {
        self.playback.session.reset_document_context(live);

        self.assets.install_project(self.io.as_ref(), incoming);
        self.sync_loaded_samples();
        self.reset_editor_for_document();
        let mut out = self.release_all_notes();
        out.changed = true;
        out.samples_changed = true;
        out.project_boundary = true;
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    /// Undo or redo one transaction.
    pub(in crate::controller::dispatch) fn step_history(
        &mut self,
        step: HistoryStep,
    ) -> Result<Outcome> {
        if step == HistoryStep::Undo {
            if let Some((popped, remaining)) = self.playback.session.pop_staged() {
                let label = popped.label(self.project());
                self.set_status(format!("Unstaged {label} · {remaining} staged"));
                return Ok(Outcome::default());
            }
        }
        self.on_authored_song(|app| app.publish_history(step))
    }

    fn publish_history(&mut self, step: HistoryStep) -> Result<Outcome> {
        let Some(entry) = self.playback.doc.peek_step(step) else {
            self.set_status(match step {
                HistoryStep::Undo => "Nothing to undo",
                HistoryStep::Redo => "Nothing to redo",
            });
            return Ok(Outcome::default());
        };
        let boundary = entry.identity() != self.playback.doc.identity();
        let base_changed = entry.asset_base != *self.playback.doc.asset_base();
        if base_changed {
            self.recording().require_released()?;
        }
        let discover = || {
            self.assets.preset_search().discover(
                self.io.as_ref(),
                entry.destination.path(),
                &entry.asset_base,
                self.config(),
            )
        };
        let selection = self.lenses().selection();
        let mut out = if boundary {
            let catalogs = discover();
            let score = self
                .playback
                .doc
                .prepare_history(entry, catalogs.compiled_bank())?;
            let live = self.playback.session.prepare_new_document(
                CompiledSong {
                    project: entry.project(),
                    score: &score.compiled,
                },
                score.flags(),
            )?;
            self.finish_document_capture()?;
            self.playback.doc.apply_step(step, selection, score)?;
            self.reset_session_for_document(live, catalogs)
        } else {
            let incoming = base_changed.then(discover);
            let bank = incoming.as_ref().map_or_else(
                || self.playback.doc.filter_grooves_bank(),
                assets::ProjectCatalogs::compiled_bank,
            );
            let score = self.playback.doc.prepare_history(entry, bank)?;
            let previous = self.project().clone();
            let edits = cadence_core::take::diff_project_edits(&previous, entry.project());
            let live = self.playback.session.prepare_song(
                &self.playback.doc,
                CompiledSong {
                    project: entry.project(),
                    score: &score.compiled,
                },
                edits,
                None,
                "Undo/redo",
                Vec::new(),
            )?;
            let restored = self.playback.doc.apply_step(step, selection, score)?;
            self.playback.session.publish(live);
            self.playback.session.end_growth();
            if follow::material_changed(&previous, self.project()) {
                self.suspend_follow();
            }
            if let Some(catalogs) = incoming {
                self.assets.install_project(self.io.as_ref(), catalogs);
            }
            let samples_changed =
                base_changed || sample_bindings_changed(&previous, self.project());
            if samples_changed {
                self.sync_loaded_samples();
            }
            self.restore_history_focus(&previous, restored, step);
            let mut out = self.release_held();
            out.changed = true;
            out.samples_changed = samples_changed;
            out
        };
        self.set_status(match step {
            HistoryStep::Undo => "Undid one musical transaction",
            HistoryStep::Redo => "Redid one musical transaction",
        });
        self.validate_active_audition(&mut out)?;
        Ok(out)
    }

    /// Save the previous document for undo only after both scores are ready.
    pub fn restore_recovered_snapshot(&mut self, project: Project, flags: LiveFlags) -> Result<()> {
        self.recording().require_released()?;
        let prepared =
            Document::prepare_snapshot(&project, flags, self.playback.doc.filter_grooves_bank())?;
        let live = self.playback.session.prepare_recovery(
            &self.playback.doc,
            &project,
            prepared.flags(),
        )?;
        self.editor
            .rebind_song(self.playback.doc.project(), &project);
        self.playback.doc.install_recovery(project, prepared);
        self.dismiss_transient_modals();
        self.playback.session.publish_recovery(live);
        self.sync_loaded_samples();
        self.normalize_focus();
        if self.arrange_canvas_focused() && self.selected_lane().is_some() {
            self.select_at_cursor();
        }
        self.set_status("Recovered unsaved changes · Save to keep or undo to revert");
        Ok(())
    }

    fn finish_document_capture(&mut self) -> Result<()> {
        self.recording().require_released()?;
        self.finish_active_take()
    }

    pub(in crate::controller::dispatch) fn replace_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        catalogs: assets::ProjectCatalogs,
        destination: DocumentPath,
    ) -> Result<Outcome> {
        let base = catalogs.base().to_owned();
        let identity = self.playback.doc.next_identity()?;
        let prepared = Document::prepare_snapshot(&project, flags, catalogs.compiled_bank())?;
        let live = self.playback.session.prepare_new_document(
            CompiledSong {
                project: &project,
                score: &prepared.compiled,
            },
            prepared.flags(),
        )?;
        self.finish_document_capture()?;
        let is_new = matches!(destination, DocumentPath::Suggested(_));
        self.playback
            .doc
            .adopt(project, prepared, identity, base, destination);
        let out = self.reset_session_for_document(live, catalogs);
        self.set_status(if is_new {
            "New material workspace"
        } else {
            "Opened retained definitions and relationships"
        });
        Ok(out)
    }
}

fn remap_node_sources(body: &NodeBody, map: &HashMap<Id, Id>) -> NodeBody {
    body.remap_sources(|id| map.get(&id).copied().unwrap_or(id))
}
