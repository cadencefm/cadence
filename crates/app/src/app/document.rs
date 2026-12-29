//! Loading, saving, committing edits and undo history.
use super::*;
mod history;
mod identity;
mod save;
use history::History;
pub(crate) use identity::ZoneIdentity;
use identity::{Identities, Retirement};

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

pub(crate) fn atomic_save_with_io(
    io: &dyn HostIo,
    project: &Project,
    flags: &LiveFlags,
    to: &saving::Approved,
) -> Result<()> {
    project.validate()?;
    io.save_document(to, project, flags)
}

/// The folder that relative names in `path` start from. For a linked file, that is where the file
/// it points to is.
pub(crate) fn absolute_parent_with_io(io: &dyn HostIo, path: &Path) -> Result<PathBuf> {
    let file = io.canonicalize(path);
    let parent = file
        .as_deref()
        .unwrap_or(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = if parent.is_absolute() {
        parent.to_path_buf()
    } else {
        io.current_dir()?.join(parent)
    };
    Ok(crate::host_io::canonical_location(io, &path))
}

use crate::live_session::Ride;
use crate::workspace::Selection;

/// A suggested filename locates project assets without granting Quick Save
/// permission to replace an existing file.
#[derive(Clone)]
pub(crate) enum DocumentPath {
    Native(PathBuf),
    Suggested(PathBuf),
}

impl DocumentPath {
    pub(crate) fn path(&self) -> &PathBuf {
        match self {
            Self::Native(path) | Self::Suggested(path) => path,
        }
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
    DuckDepth(Id),
    DuckRecovery(Id),
    Macro(u8),
    MidiCcRecord {
        target: ParamRef,
        node: Id,
    },
    SongTimeSignature,
    SongKey,
    SongFeel,
    SongBars,
    SongTiming,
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

/// An open project owns its edit history and the baseline for unsaved
/// changes. A replacement is a fresh document prepared before publication.
pub struct Document {
    project: Project,
    flags: LiveFlags,
    compiled: ScoreWindow,
    revision: u64,
    save_path: DocumentPath,
    asset_base: PathBuf,
    identity: u64,
    identities: Identities,
    /// The highest object ID ever used, so new objects never reuse one.
    high_water: Id,
    history: History,
    saved: Project,
    saved_flags: LiveFlags,
    recoveries_settled: u64,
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
}

impl PreparedFlags {
    pub(crate) fn flags(&self) -> &LiveFlags {
        &self.flags
    }
}

/// An edit that has been checked against the document it came from, ready to install.
pub(crate) struct PreparedEdit {
    retired: Vec<Retirement>,
    project: Project,
    compiled: ScoreWindow,
}

impl PreparedEdit {
    pub(crate) fn project(&self) -> &Project {
        &self.project
    }
}

impl Document {
    pub(crate) fn new(
        project: Project,
        mut flags: LiveFlags,
        save_path: DocumentPath,
        asset_base: PathBuf,
        filter_grooves_bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<Self> {
        project.prune_flags(&mut flags);
        let compiled = project.compile_with_grooves(&flags, &[], filter_grooves_bank)?;
        Ok(Self {
            high_water: project.max_id(),
            identities: Identities::new(&project),
            saved: project.clone(),
            saved_flags: flags.clone(),
            recoveries_settled: 0,
            project,
            flags,
            compiled,
            revision: 0,
            save_path,
            asset_base,
            identity: 0,
            history: History::default(),
        })
    }
    pub(crate) fn set_filter_grooves_bank(
        &mut self,
        bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    ) {
        self.compiled.mixer.filter_grooves = bank;
    }
    pub(crate) fn filter_grooves_bank(
        &self,
    ) -> Arc<[cadence_core::filter_patterns::CompiledFilterPattern]> {
        Arc::clone(&self.compiled.mixer.filter_grooves)
    }
    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn flags(&self) -> &LiveFlags {
        &self.flags
    }
    pub fn compiled(&self) -> &ScoreWindow {
        &self.compiled
    }
    /// Increases with every recorded change, undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn save_path(&self) -> &PathBuf {
        self.save_path.path()
    }
    pub fn is_untitled(&self) -> bool {
        matches!(self.save_path, DocumentPath::Suggested(_))
    }
    /// The directory relative sample paths resolve against.
    pub fn asset_base(&self) -> &PathBuf {
        &self.asset_base
    }
    /// [`App::dirty`] supplies the song without any sound being tried out.
    pub(crate) fn dirty_for(&self, project: &Project) -> bool {
        *project != self.saved || self.flags != self.saved_flags
    }
    /// Changes each time recovered work in the song is saved, or goes because another song
    /// replaces it. While the recovery is undone, saving or replacing the song leaves it alone.
    pub fn recoveries_settled(&self) -> u64 {
        self.recoveries_settled
    }
    /// Whether the song still holds the work [`App::restore_recovered_snapshot`] brought
    /// back. Undoing the recovery takes that work out and redoing it puts it back.
    pub fn contains_recovered_work(&self) -> bool {
        self.history.contains_recovery()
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
    fn score_from(
        &self,
        base: &Project,
        base_flags: &LiveFlags,
        score: &ScoreWindow,
        next: &Project,
        flags: &LiveFlags,
    ) -> Result<ScoreWindow> {
        let grooves = self.filter_grooves_bank();
        if flags.same_lanes(base_flags) && base.sound_patch_compatible(next) {
            next.patch_score_sound_with_grooves(score, flags, grooves)
        } else {
            next.compile_with_grooves(flags, &[], grooves)
        }
    }

    fn score_for(&self, next: &Project, flags: &LiveFlags) -> Result<ScoreWindow> {
        self.score_from(&self.project, &self.flags, &self.compiled, next, flags)
    }

    pub(super) fn prepare(&self, edits: &[Edit]) -> Result<PreparedEdit> {
        let next = self.project.edited(edits)?;
        let compiled = self.score_for(&next, &self.flags)?;
        Ok(PreparedEdit {
            retired: Retirement::for_edits(&self.project, edits),
            project: next,
            compiled,
        })
    }
    /// Update live mute/solo flags without creating an undo entry or advancing revision.
    pub(crate) fn prepare_flags(&self, flags: LiveFlags) -> Result<Option<PreparedFlags>> {
        self.project.validate_flags(&flags)?;
        if flags == self.flags {
            return Ok(None);
        }
        let compiled = self.score_for(&self.project, &flags)?;
        Ok(Some(PreparedFlags { flags, compiled }))
    }

    pub(crate) fn install_flags(&mut self, prepared: PreparedFlags) {
        self.flags = prepared.flags;
        self.compiled = prepared.compiled;
    }

    /// A kept performance spans navigation gestures but ends at the next
    /// authored revision. Only the live passage owner can issue an extension.
    pub(super) fn prepare_extension(
        &self,
        extension: crate::overrides::KeepExtension,
    ) -> Result<(PreparedEdit, Vec<Edit>, crate::overrides::GrowingKeeps)> {
        let (revision, edits, next) = extension.into_parts();
        ensure!(
            revision == self.revision && self.history.can_extend(),
            "Kept passage no longer owns the current revision"
        );
        Ok((self.prepare(&edits)?, edits, next))
    }

    /// A batch may remove a destination and put an identical one back.
    /// End the lifetime without creating an empty undo step.
    pub(super) fn accept_unchanged(&mut self, prepared: PreparedEdit) {
        if !prepared.retired.is_empty() {
            self.identities.observe(&self.project, &prepared.retired);
        }
    }

    pub(super) fn install(&mut self, prepared: PreparedEdit) {
        self.revision += 1;
        self.high_water = self.high_water.max(prepared.project.max_id());
        self.identities
            .observe(&prepared.project, &prepared.retired);
        self.history.retire(prepared.retired);
        prepared.project.prune_flags(&mut self.flags);
        self.project = prepared.project;
        self.compiled = prepared.compiled;
    }

    pub(super) fn record_edit(
        &mut self,
        prepared: PreparedEdit,
        selection: Selection,
        gesture: Option<(CoalesceKey, bool)>,
    ) {
        self.history.record(&self.project, Some(selection), gesture);
        self.install(prepared);
    }

    pub(crate) fn break_coalesce(&mut self) {
        self.history.break_coalesce();
    }

    /// Temporarily swap a Voice Rack's patch starting from an untouched `base` project snapshot
    /// for non-destructive live auditioning (Preset Browser scroll preview).
    ///
    /// Always clones `base` (never a previously previewed project) so scrolling past a preset with
    /// fewer zones (such as `Blank Kit`) never cascades zone-pruning into subsequent
    /// previews or leaks into the real document. Leaves history and the saved baseline intact.
    pub(crate) fn preview_rack_voice_from(
        &mut self,
        base: &Project,
        base_flags: &LiveFlags,
        base_compiled: &ScoreWindow,
        rack_id: Id,
        voice: RackPatch,
    ) -> Result<()> {
        let next = base.edited(&[Edit::UpdateRackVoice { id: rack_id, voice }])?;
        let compiled = self.score_from(base, base_flags, base_compiled, &next, &self.flags)?;
        self.project = next;
        self.compiled = compiled;
        Ok(())
    }

    /// Temporarily switch a `Filter` effect's active groove starting from an untouched `base`
    /// project snapshot for non-destructive live Groove Browser auditioning.
    /// Leaves history and the saved baseline intact.
    pub(crate) fn preview_filter_groove_from(
        &mut self,
        base: &Project,
        base_flags: &LiveFlags,
        base_compiled: &ScoreWindow,
        device_id: Id,
        groove_id: u8,
    ) -> Result<()> {
        let mut next = base.clone();
        let mut found = false;
        for dev in next.all_effects_mut() {
            if dev.id == device_id {
                if let cadence_core::mixer::EffectKind::Filter(fp) = &mut dev.kind {
                    fp.env_node_id = None;
                    fp.env_pattern = groove_id;
                    found = true;
                }
                break;
            }
        }
        ensure!(found, "Filter effect #{device_id} not found");
        next.validate()?;
        let compiled = self.score_from(base, base_flags, base_compiled, &next, &self.flags)?;
        self.project = next;
        self.compiled = compiled;
        Ok(())
    }

    /// Restore the exact pre-preview `Project` verbatim (reusing `base_compiled` when live
    /// mute/solo flags are unchanged, or recompiling under current flags otherwise) without
    /// changing history or the saved baseline.
    pub(crate) fn restore_preview_snapshot(
        &mut self,
        project: Project,
        base_flags: &LiveFlags,
        base_compiled: ScoreWindow,
    ) -> Result<()> {
        let mut compiled = if &self.flags == base_flags {
            base_compiled
        } else {
            project.compile_with_grooves(&self.flags, &[], self.filter_grooves_bank())?
        };
        compiled.mixer.filter_grooves = self.filter_grooves_bank();
        self.project = project;
        self.compiled = compiled;
        Ok(())
    }

    pub(crate) fn peek_step(&self, step: HistoryStep) -> Option<&Project> {
        self.history.peek(step)
    }

    pub(super) fn prepare_history(&self, project: &Project) -> Result<PreparedFlags> {
        let mut flags = self.flags.clone();
        project.prune_flags(&mut flags);
        let compiled = self.score_for(project, &flags)?;
        Ok(PreparedFlags { flags, compiled })
    }

    pub(super) fn apply_step(
        &mut self,
        step: HistoryStep,
        current_selection: Selection,
        prepared: PreparedFlags,
    ) -> Result<Option<Selection>> {
        let selection = self.history.step(
            step,
            &mut self.project,
            &mut self.identities,
            current_selection,
        )?;
        self.install_flags(prepared);
        self.revision += 1;
        Ok(selection)
    }

    pub(super) fn prepare_snapshot(
        &self,
        project: &Project,
        mut flags: LiveFlags,
    ) -> Result<PreparedFlags> {
        project.validate()?;
        project.prune_flags(&mut flags);
        let compiled = project.compile_with_grooves(&flags, &[], self.filter_grooves_bank())?;
        Ok(PreparedFlags { flags, compiled })
    }

    pub(super) fn install_recovery(&mut self, project: Project, prepared: PreparedFlags) {
        self.history.record_recovery(&self.project);
        self.flags = prepared.flags;
        self.install(PreparedEdit {
            retired: vec![Retirement::Snapshot],
            project,
            compiled: prepared.compiled,
        });
    }

    /// Only monotonic session counters carry over to a different document.
    pub(super) fn replacement(
        &self,
        project: Project,
        flags: LiveFlags,
        base: PathBuf,
        path: DocumentPath,
    ) -> Result<Self> {
        let mut next = Self::new(project, flags, path, base, self.filter_grooves_bank())?;
        next.identity = self
            .identity
            .checked_add(1)
            .context("Project identity exhausted")?;
        next.revision = self.revision.checked_add(1).context("Revision exhausted")?;
        next.recoveries_settled = self.recoveries_settled;
        next.recoveries_settled += u64::from(self.contains_recovered_work());
        next.high_water = next.high_water.max(self.high_water);
        Ok(next)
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

/// Fingerprint of every sample-backed Voice Rack, zone, & Sampler module locator so we only
/// re-run `sync_loaded_samples()` / publish a new `SampleBank` when sample
/// paths or Sampler modules actually change.
pub(crate) fn sample_bindings_changed(before: &Project, after: &Project) -> bool {
    type SampleBindingSig<'a> = (Id, &'a str, u16, &'a str, u16, Option<&'a str>);
    fn sig(project: &Project) -> Vec<SampleBindingSig<'_>> {
        let mut out = Vec::new();
        for rack in project.voice_racks() {
            let Some(patch) = rack.voice_patch() else {
                continue;
            };
            for (zone_id, zone, mod_id, smp) in patch.sampler_modules() {
                out.push((
                    rack.id,
                    rack.name.as_str(),
                    zone_id,
                    zone.name.as_str(),
                    mod_id,
                    smp.path.as_deref(),
                ));
            }
        }
        out
    }
    sig(before) != sig(after)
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

impl App {
    pub(crate) fn commit_edit(&mut self, edit: Edit) -> Result<Outcome> {
        let label = self.describe_edit(&edit);
        self.commit(vec![edit], label)
    }

    /// Change the song. An edit to a phrase follows the Edit scope the focused Material Rack shows.
    pub(crate) fn commit(&mut self, edits: Vec<Edit>, label: String) -> Result<Outcome> {
        Ok(self.commit_gesture(edits, label, None, Vec::new())?.0)
    }

    /// As [`Self::commit`], with the copy that took the edit when it is not the node named.
    pub(crate) fn commit_to_copy(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        rides: Vec<Ride>,
    ) -> Result<(Outcome, Option<Id>)> {
        self.commit_gesture(edits, label, None, rides)
    }

    /// The stage an edit to `id` reads and changes now. A visit or section has its own copy after
    /// its first edit, and loses it again on undo.
    pub(crate) fn stage_in_scope(&self, id: Id) -> Id {
        let (scope, project) = (self.workspace().phrase_scope(), self.project());
        let authored = scope.authored_stage_id(project, id);
        project
            .resolve_node_override(scope.override_scope(), authored)
            .0
    }

    /// As [`Self::stage_in_scope`], for one of the stage's controls.
    pub(crate) fn control_in_scope(&self, mut address: ParamRef) -> ParamRef {
        if let ParamRef::Node { node, .. } = &mut address {
            *node = self.stage_in_scope(*node);
        }
        address
    }

    /// The first edit of inherited material installs the replacement and mutates
    /// it in the same transaction. Explicit project commands keep their own IDs.
    /// The outcome comes with the copy that took the edit, for a gesture that continues on it.
    fn commit_gesture(
        &mut self,
        mut edits: Vec<Edit>,
        label: String,
        mut gesture: Option<(CoalesceKey, bool)>,
        rides: Vec<Ride>,
    ) -> Result<(Outcome, Option<Id>)> {
        let scope = self.workspace().phrase_scope();
        // Coalesced gestures also carry sound controls. Only stage edits are
        // restricted here. Step edits are already typed as SetException.
        if scope.local_placement().is_some()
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
            scope.ensure_stage_editable()?;
        }
        if self.session().is_from_here_armed() {
            return self.commit_exactly(edits, label, rides);
        }
        let Some(owner) = scope.override_scope() else {
            return Ok((self.commit_inner(edits, label, gesture, None, rides)?, None));
        };
        // An authoring sheet may already have allocated IDs for new side inputs.
        let high_water = edits
            .iter()
            .fold(self.doc().high_water, |high, edit| match edit {
                Edit::PutNode { node } => high.max(node.id),
                Edit::ForkNode { id, .. } => high.max(*id),
                _ => high,
            });
        let mut ids = TransactionIds { high_water };
        let mut targets = HashMap::new();
        let mut prefix = Vec::new();
        for edit in &mut edits {
            let whole = matches!(edit, Edit::PutNode { .. });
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
            // A whole phrase read from another copy would undo what this one already changed.
            ensure!(
                !whole || effective == source,
                "{} has its own copy here. Select it again to edit that copy",
                self.project().node_name(source)
            );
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
        self.doc().inherit_material_drivers(&mut prefix)?;
        let out = self.commit_inner(prefix, label, gesture, None, rides)?;
        if let Some(id) = next {
            self.workspace_mut().focus_material_replacement(id);
        }
        Ok((out, targets.into_values().next()))
    }

    /// Change exactly the nodes the edits name, whatever scope a Material Rack shows. An action
    /// that names a node uses this, and so does code that has already made its own copy.
    pub(crate) fn commit_by_id(&mut self, edits: Vec<Edit>, label: String) -> Result<Outcome> {
        self.commit_with_rides(edits, label, Vec::new())
    }

    pub(crate) fn commit_with_rides(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        Ok(self.commit_exactly(edits, label, rides)?.0)
    }

    /// As [`Self::commit_by_id`], with the copy "from here" made of the node named.
    pub(crate) fn commit_exactly(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        rides: Vec<Ride>,
    ) -> Result<(Outcome, Option<Id>)> {
        if !self.session().is_from_here_armed() {
            return Ok((self.commit_inner(edits, label, None, None, rides)?, None));
        }
        let (edits, label, fork) = match self.rewrite_edits_from_here(&edits)? {
            Some(rewrite) => (
                rewrite.edits,
                format!("{label}{}", rewrite.status),
                rewrite.fork_id,
            ),
            None => (edits, label, None),
        };
        let out = self.commit_inner(edits, label, None, None, rides)?;
        self.session_mut().set_from_here(false);
        if let Some(id) = fork {
            self.workspace_mut().select_node(Some(id));
        }
        Ok((out, fork))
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
        let project = self.doc().project();
        let target_node = *destination.id;
        let Some(orig_node) = project.node(target_node) else {
            return Ok(None);
        };
        let bar_map = project.bar_map();
        let from_step = if self.session().performance().playing {
            let at = self
                .session()
                .performance()
                .boundary(project, project.timing.launch)?;
            bar_map.snap_bar_down(self.song_position(at)) as u32
        } else {
            bar_map.snap_bar_down(u64::from(self.workspace().arrange().step)) as u32
        };
        let from_i = from_step as i32;
        let bar_num = bar_map.bar_at_step(u64::from(from_step)).bar as u32 + 1;
        let mut ids = self.doc().transaction_ids();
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
    pub(crate) fn commit_param(
        &mut self,
        address: ParamRef,
        value: f32,
        label: String,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.commit_param_with_key(address, value, label, CoalesceKey::Param(address), coalesce)
    }

    pub(crate) fn build_param_edits(
        &self,
        address: ParamRef,
        value: f32,
        default_label: String,
    ) -> Result<(Vec<Edit>, String)> {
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
            return Ok((edits, default_label));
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
                return Ok((vec![edit], default_label));
            }
        }

        if let ParamRef::Song {
            slot: cadence_core::params::ConductorSlotParam::Feel,
        } = address
        {
            if value <= 0.0 {
                let edit = Edit::SetFeel { amount: None };
                return Ok((vec![edit], "Song feel is straight".into()));
            }
        }

        Ok((vec![Edit::SetParam { address, value }], default_label))
    }

    pub(crate) fn commit_param_with_key(
        &mut self,
        address: ParamRef,
        value: f32,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        let focused_mixer_send = match address {
            ParamRef::Send {
                rack: RackRef::Rack(rack_id),
                target,
            } if self.mixer_control() == Some(ControlTarget::Param(address)) => {
                Some((rack_id, target))
            }
            _ => None,
        };
        let focused_detail_send = matches!(address, ParamRef::Send { .. })
            && matches!(self.detail(), Detail::Rack(_))
            && self
                .control_descriptors()
                .get(self.workspace().control_cursor())
                .is_some_and(|c| matches!(c.target, ControlTarget::Param(a) if a == address));

        let (edits, label) = self.build_param_edits(address, value, label)?;
        let out = if matches!(address, ParamRef::Node { .. }) {
            self.commit_gesture(edits, label, Some((key, coalesce)), Vec::new())?
                .0
        } else {
            self.commit_inner(edits, label, Some((key, coalesce)), None, Vec::new())?
        };

        if let Some((rack_id, target)) = focused_mixer_send {
            if let Some(new_idx) = self
                .rack_send_targets(rack_id)
                .iter()
                .position(|&(t, _)| t == target)
            {
                self.set_mixer_slot(MixerSlot::Send(new_idx));
            }
        }
        if focused_detail_send {
            if let Some(new_idx) = self
                .control_descriptors()
                .iter()
                .position(|c| matches!(c.target, ControlTarget::Param(a) if a == address))
            {
                self.set_control_cursor(new_idx);
            }
        }
        Ok(out)
    }
    pub(crate) fn commit_coalesced(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        Ok(self
            .commit_gesture(edits, label, Some((key, coalesce)), Vec::new())?
            .0)
    }
    pub(crate) fn commit_control_pair(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        rides: Vec<Ride>,
    ) -> Result<Outcome> {
        if edits.is_empty() {
            let owners = self.owners();
            let changed = owners.session.apply_rides(owners.doc, rides)?;
            self.set_status(label);
            return Ok(Outcome {
                changed,
                ..Outcome::default()
            });
        }
        Ok(self
            .commit_gesture(edits, label, Some((key, true)), rides)?
            .0)
    }

    /// A written CC point and the handoff from its live ride share a window
    /// and one recording boundary, including when the point is unchanged.
    pub(crate) fn commit_midi_point(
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
            Some((CoalesceKey::MidiCcRecord { target, node }, coalesce)),
            Some(cadence_core::material::Boundary::Now),
            releases,
        )
    }

    /// Seal any active take journal before switching documents, stopping cleanly, or exiting.
    pub(crate) fn finish_active_take(&mut self) -> Result<state::TakeEnd> {
        let owners = self.owners();
        owners.session.finish_take(owners.io)
    }

    /// One shutdown path run on every clean exit: seals an active take,
    /// releases held keyboard and MIDI notes, and stops transport/audition.
    pub fn shutdown(&mut self) -> Outcome {
        if let Err(error) = self.finish_take_for_exit() {
            self.set_status(format!("Take save error on exit: {error:#}"));
        }
        let mut out = self.release_all_notes();
        self.session_mut().set_playing(false);
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }
}

fn remap_node_sources(body: &NodeBody, map: &HashMap<Id, Id>) -> NodeBody {
    body.remap_sources(|id| map.get(&id).copied().unwrap_or(id))
}
