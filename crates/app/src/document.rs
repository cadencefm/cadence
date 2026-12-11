//! Loading, saving, committing edits and undo history.
use super::*;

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

pub(super) fn atomic_save_with_io(
    io: &dyn HostIo,
    project: &Project,
    flags: &LiveFlags,
    path: &Path,
) -> Result<()> {
    project.validate()?;
    io.save_document(path, project, flags)
}

pub(super) fn absolute_parent_with_io(io: &dyn HostIo, path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = if parent.is_absolute() {
        parent.to_path_buf()
    } else {
        io.current_dir()?.join(parent)
    };
    Ok(io.canonicalize(&path).unwrap_or(path))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SelectionSnapshot {
    pub selected_node: Option<Id>,
    pub selected_lane: Option<Id>,
    pub selected_placement: Option<Id>,
    pub selected_rack: RackRef,
}

pub(super) struct History {
    project: Project,
    /// Saved only to restore the previous document's flags across a New/Open boundary;
    /// same-document undo and redo never touch live flags.
    boundary_flags: LiveFlags,
    asset_base: PathBuf,
    save_path: PathBuf,
    untitled: bool,
    identity: u64,
    selection: Option<SelectionSnapshot>,
}

impl History {
    pub(super) fn identity(&self) -> u64 {
        self.identity
    }
    pub(super) fn project(&self) -> &Project {
        &self.project
    }
}

/// Which way to move through undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HistoryStep {
    Undo,
    Redo,
}

/// Key identifying consecutive held nudges or continuous gestures that coalesce into a single undo entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CoalesceKey {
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

/// The authored document: the project and its compiled score, its live flags
/// (outside undo), its identity across New and Open, its save state and undo
/// history. Every change to the project goes through `install`, `restore` or
/// `adopt`, so the revision, the object-ID high-water mark and history always agree.
pub struct Document {
    project: Project,
    flags: LiveFlags,
    compiled: ScoreWindow,
    filter_grooves_bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    revision: u64,
    save_path: PathBuf,
    untitled: bool,
    asset_base: PathBuf,
    /// Distinguishes documents across New and Open; undo can cross them.
    identity: u64,
    identity_high_water: u64,
    /// The highest object ID ever used, so new objects never reuse one.
    high_water: Id,
    undo: Vec<History>,
    redo: Vec<History>,
    coalesce_key: Option<CoalesceKey>,
    saved: Project,
    saved_flags: LiveFlags,
    saved_asset_base: PathBuf,
}

impl Document {
    pub(super) fn new(
        project: Project,
        mut flags: LiveFlags,
        save_path: PathBuf,
        asset_base: PathBuf,
        filter_grooves_bank: Arc<[cadence_core::filter_patterns::CompiledFilterPattern]>,
    ) -> Result<Self> {
        project.prune_flags(&mut flags);
        let compiled =
            project.compile_with_grooves(&flags, &[], Arc::clone(&filter_grooves_bank))?;
        Ok(Self {
            high_water: project.max_id(),
            saved: project.clone(),
            saved_flags: flags.clone(),
            saved_asset_base: asset_base.clone(),
            project,
            flags,
            compiled,
            filter_grooves_bank,
            revision: 0,
            save_path,
            untitled: false,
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
        self.compiled.mixer.filter_grooves = Arc::clone(&bank);
        self.filter_grooves_bank = bank;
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
        &self.save_path
    }
    pub fn is_untitled(&self) -> bool {
        self.untitled
    }
    /// The directory relative sample paths resolve against.
    pub fn asset_base(&self) -> &PathBuf {
        &self.asset_base
    }
    pub fn dirty(&self) -> bool {
        self.dirty_for(&self.project)
    }
    pub(super) fn dirty_for(&self, project: &Project) -> bool {
        *project != self.saved
            || self.flags != self.saved_flags
            || self.asset_base != self.saved_asset_base
    }
    pub(super) fn identity(&self) -> u64 {
        self.identity
    }
    /// Scope-local copies keep the controls that shaped their input. Rebind
    /// the authored links in the same transaction so undo and replay see no
    /// intermediate, undriven version of the node.
    pub(super) fn inherit_material_drivers(&self, edits: &mut Vec<Edit>) -> Result<()> {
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
        for driver in &self.project.modulations {
            if let Some(target) = copy_target(driver.target) {
                high = Self::fresh_id_after(high, 0)?;
                let name =
                    crate::unique_name(&driver.name, names.iter().map(String::as_str), Some(120));
                names.push(name.clone());
                edits.push(Edit::PutModulation {
                    modulation: cadence_core::material::Modulation {
                        id: high,
                        name,
                        node: driver.node,
                        target,
                    },
                });
            }
        }
        Ok(())
    }

    fn fresh_id_after(high_water: Id, index: usize) -> Result<Id> {
        high_water
            .checked_add(index as u64)
            .and_then(|n| n.checked_add(1))
            .context("Object identity space exhausted")
    }

    pub(super) fn fresh_ids(&self, count: usize) -> Result<Vec<Id>> {
        (0..count)
            .map(|i| Self::fresh_id_after(self.high_water, i))
            .collect()
    }
    /// Validate a transaction against a copy of the project, taking the sound-only
    /// fast path strictly when `self.project.sound_patch_compatible(&next)` holds.
    pub(super) fn prepare(&self, edits: &[Edit]) -> Result<(Project, ScoreWindow)> {
        let mut next = self.project.clone();
        next.apply_transaction_validated(edits)?;
        let compiled = if self.project.sound_patch_compatible(&next) {
            next.patch_score_sound_with_grooves(
                &self.compiled,
                &self.flags,
                Arc::clone(&self.filter_grooves_bank),
            )?
        } else {
            next.compile_with_grooves(&self.flags, &[], Arc::clone(&self.filter_grooves_bank))?
        };
        Ok((next, compiled))
    }
    /// Update live mute/solo flags without creating an undo entry or advancing revision.
    pub(super) fn set_flags(&mut self, flags: LiveFlags) -> Result<bool> {
        self.project.validate_flags(&flags)?;
        if flags == self.flags {
            return Ok(false);
        }
        let compiled = if flags.muted_lanes == self.flags.muted_lanes
            && flags.solo_lanes == self.flags.solo_lanes
        {
            self.project.patch_score_sound_with_grooves(
                &self.compiled,
                &flags,
                Arc::clone(&self.filter_grooves_bank),
            )?
        } else {
            self.project
                .compile_with_grooves(&flags, &[], Arc::clone(&self.filter_grooves_bank))?
        };
        self.flags = flags;
        self.compiled = compiled;
        Ok(true)
    }
    /// Install a recorded project revision with an undo entry.
    pub(super) fn install(
        &mut self,
        project: Project,
        compiled: ScoreWindow,
        selection: Option<SelectionSnapshot>,
    ) {
        self.coalesce_key = None;
        self.push_undo_with_selection(selection);
        self.revision += 1;
        self.high_water = self.high_water.max(project.max_id());
        project.prune_flags(&mut self.flags);
        self.project = project;
        self.compiled = compiled;
    }
    /// Update the current revision in place without adding a new undo entry.
    ///
    /// Required by Growing Keep (`overrides.rs::grow_active_keeps`): unlike interactive
    /// knob/MIDI coalescing (whose `CoalesceKey` is deliberately cleared on every non-edit
    /// keystroke via `break_coalesce`), a live Song-mode kept passage must keep extending
    /// bar-by-bar under its initial single undo entry while the performer navigates or jams,
    /// terminating only when `growing_keep_revision` diverges from a real document edit or
    /// the transport switches to Loop.
    pub(super) fn install_in_place(&mut self, project: Project, compiled: ScoreWindow) {
        self.coalesce_key = None;
        self.revision += 1;
        self.high_water = self.high_water.max(project.max_id());
        project.prune_flags(&mut self.flags);
        self.project = project;
        self.compiled = compiled;
    }
    /// Install an edit, coalescing consecutive held nudges sharing the same `CoalesceKey`
    /// into a single undo entry while still advancing revision.
    pub(super) fn install_coalesced(
        &mut self,
        project: Project,
        compiled: ScoreWindow,
        key: CoalesceKey,
        coalesce: bool,
        selection: Option<SelectionSnapshot>,
    ) {
        let reuse = coalesce
            && self.coalesce_key == Some(key)
            && !self.undo.is_empty()
            && self.redo.is_empty();
        if !reuse {
            self.push_undo_with_selection(selection);
        }
        self.coalesce_key = Some(key);
        self.revision += 1;
        self.high_water = self.high_water.max(project.max_id());
        project.prune_flags(&mut self.flags);
        self.project = project;
        self.compiled = compiled;
    }
    pub(super) fn break_coalesce(&mut self) {
        self.coalesce_key = None;
    }
    /// Temporarily swap a Voice Rack's patch starting from an untouched `base` project snapshot
    /// for non-destructive live auditioning (Preset Browser scroll preview).
    ///
    /// Always clones `base` (never a previously previewed project) so scrolling past a preset with
    /// fewer zones (such as `Blank Kit`) never cascades zone-pruning into subsequent
    /// previews or leaks into the real document. Never touches `undo`, `redo`, `saved`, `revision`,
    /// `high_water`, or `coalesce_key`.
    pub(super) fn preview_rack_voice_from(
        &mut self,
        base: &Project,
        base_flags: &LiveFlags,
        base_compiled: &ScoreWindow,
        rack_id: Id,
        voice: RackPatch,
    ) -> Result<()> {
        let mut next = base.clone();
        next.apply_transaction_validated(&[Edit::UpdateRackVoice { id: rack_id, voice }])?;
        let compiled = if &self.flags == base_flags && base.sound_patch_compatible(&next) {
            next.patch_score_sound_with_grooves(
                base_compiled,
                &self.flags,
                Arc::clone(&self.filter_grooves_bank),
            )?
        } else {
            next.compile_with_grooves(&self.flags, &[], Arc::clone(&self.filter_grooves_bank))?
        };
        self.project = next;
        self.compiled = compiled;
        Ok(())
    }

    /// Temporarily switch a `Filter` effect's active groove starting from an untouched `base`
    /// project snapshot for non-destructive live Groove Browser auditioning.
    /// Never touches `undo`, `redo`, `saved`, `revision`, `high_water`, or `coalesce_key`.
    pub(super) fn preview_filter_groove_from(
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
        let compiled = if &self.flags == base_flags && base.sound_patch_compatible(&next) {
            next.patch_score_sound_with_grooves(
                base_compiled,
                &self.flags,
                Arc::clone(&self.filter_grooves_bank),
            )?
        } else {
            next.compile_with_grooves(&self.flags, &[], Arc::clone(&self.filter_grooves_bank))?
        };
        self.project = next;
        self.compiled = compiled;
        Ok(())
    }

    /// Restore the exact pre-preview `Project` verbatim (reusing `base_compiled` when live
    /// mute/solo flags are unchanged, or recompiling under current flags otherwise) without
    /// touching `undo`, `redo`, `saved`, `revision`, `high_water`, or `coalesce_key`.
    pub(super) fn restore_preview_snapshot(
        &mut self,
        project: Project,
        base_flags: &LiveFlags,
        base_compiled: ScoreWindow,
    ) -> Result<()> {
        let mut compiled = if &self.flags == base_flags {
            base_compiled
        } else {
            project.compile_with_grooves(&self.flags, &[], Arc::clone(&self.filter_grooves_bank))?
        };
        compiled.mixer.filter_grooves = Arc::clone(&self.filter_grooves_bank);
        self.project = project;
        self.compiled = compiled;
        Ok(())
    }
    /// Snapshot the current project as an undo entry and clear redo.
    pub(super) fn push_undo(&mut self) {
        self.push_undo_with_selection(None);
    }
    pub(super) fn push_undo_with_selection(&mut self, selection: Option<SelectionSnapshot>) {
        if self.undo.len() >= HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(self.snapshot(selection));
        self.redo.clear();
    }
    pub(super) fn peek_step(&self, step: HistoryStep) -> Option<&History> {
        match step {
            HistoryStep::Undo => self.undo.last(),
            HistoryStep::Redo => self.redo.last(),
        }
    }
    /// Compile and restore the top undo/redo entry atomically: if compilation fails,
    /// neither the undo nor redo stack is mutated. Same-document undo/redo preserves
    /// current live flags untouched. Returns `(crossed_document_boundary, restored_selection)`.
    pub(super) fn apply_step(
        &mut self,
        step: HistoryStep,
        current_selection: SelectionSnapshot,
    ) -> Result<(bool, Option<SelectionSnapshot>)> {
        let entry = self.peek_step(step).context("History entry missing")?;
        let boundary = entry.identity != self.identity;
        let mut flags = if boundary {
            entry.boundary_flags.clone()
        } else {
            self.flags.clone()
        };
        entry.project.prune_flags(&mut flags);
        let compiled = entry.project.compile_with_grooves(
            &flags,
            &[],
            Arc::clone(&self.filter_grooves_bank),
        )?;
        // Compilation succeeded; now mutate history stacks atomically.
        self.coalesce_key = None;
        let entry = match step {
            HistoryStep::Undo => self.undo.pop(),
            HistoryStep::Redo => self.redo.pop(),
        }
        .context("History entry missing")?;
        let current = self.snapshot(Some(current_selection));
        match step {
            HistoryStep::Undo => self.redo.push(current),
            HistoryStep::Redo => self.undo.push(current),
        }
        let restored_selection = entry.selection;
        self.high_water = self.high_water.max(entry.project.max_id());
        self.project = entry.project;
        self.flags = flags;
        self.compiled = compiled;
        self.asset_base = entry.asset_base;
        self.save_path = entry.save_path;
        self.untitled = entry.untitled;
        self.identity = entry.identity;
        self.revision += 1;
        Ok((boundary, restored_selection))
    }
    /// Validate, prune flags, and compile a crash-recovery snapshot inside `Document`
    /// using the active filter-groove bank, installing it cleanly on the undo stack.
    pub(super) fn install_recovered(
        &mut self,
        project: Project,
        mut flags: LiveFlags,
    ) -> Result<()> {
        project.validate()?;
        project.prune_flags(&mut flags);
        let compiled =
            project.compile_with_grooves(&flags, &[], Arc::clone(&self.filter_grooves_bank))?;
        self.coalesce_key = None;
        self.push_undo();
        self.revision += 1;
        self.high_water = self.high_water.max(project.max_id());
        self.project = project;
        self.flags = flags;
        self.compiled = compiled;
        Ok(())
    }
    /// Replace the document for New or Open. The previous one stays reachable
    /// through undo. Compiles strictly inside `Document` using the active groove bank.
    pub(super) fn adopt(
        &mut self,
        project: Project,
        mut flags: LiveFlags,
        base: PathBuf,
        path: PathBuf,
        is_new: bool,
    ) -> Result<()> {
        project.prune_flags(&mut flags);
        let compiled =
            project.compile_with_grooves(&flags, &[], Arc::clone(&self.filter_grooves_bank))?;
        self.coalesce_key = None;
        let identity = self
            .identity_high_water
            .checked_add(1)
            .context("Project identity exhausted")?;
        if self.undo.len() >= HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(self.snapshot(None));
        self.redo.clear();
        self.high_water = self.high_water.max(project.max_id());
        self.project = project;
        self.flags = flags;
        self.compiled = compiled;
        self.asset_base = base;
        self.save_path = path;
        self.untitled = is_new;
        self.identity_high_water = identity;
        self.identity = identity;
        self.revision += 1;
        if !is_new {
            self.mark_saved();
        }
        Ok(())
    }
    /// Record that the project on disk now matches at `path` / `asset_base`, updating
    /// in-memory relativized sample locators when saving to a new directory.
    pub(super) fn record_saved_at(&mut self, project: Project, asset_base: PathBuf, path: PathBuf) {
        self.project = project;
        self.asset_base = asset_base;
        self.save_path = path;
        self.mark_saved();
    }
    /// Record that the project on disk now matches, at `path` if given.
    pub(super) fn mark_saved(&mut self) {
        self.saved = self.project.clone();
        self.saved_flags = self.flags.clone();
        self.saved_asset_base = self.asset_base.clone();
        self.untitled = false;
    }
    fn snapshot(&self, selection: Option<SelectionSnapshot>) -> History {
        History {
            project: self.project.clone(),
            boundary_flags: self.flags.clone(),
            asset_base: self.asset_base.clone(),
            save_path: self.save_path.clone(),
            untitled: self.untitled,
            identity: self.identity,
            selection,
        }
    }
}

/// Computes a portable relative path (`./...` or `../...`) from `from_dir` to `to_file`.
pub(super) fn relative_path(from_dir: &Path, to_file: &Path) -> Option<String> {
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
pub(super) fn sample_bindings_changed(before: &Project, after: &Project) -> bool {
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
    pub(crate) fn relativize_sample_locator(
        &self,
        sample_key: cadence_core::rack::ModuleSampleKey,
        locator: &str,
        parent: &Path,
    ) -> Option<String> {
        let candidate = Path::new(locator);
        let resolved = match self.overlays.preview_document(&self.doc) {
            Some(base) => base.samples.get(&sample_key).cloned(),
            None => self
                .assets
                .samples
                .get(&sample_key)
                .map(|s| s.resolved_path.clone()),
        }
        .or_else(|| self.resolve_library_sample_path(locator))
        .or_else(|| {
            if locator.starts_with("./") || locator.starts_with("../") {
                Some(self.doc.asset_base().join(candidate))
            } else {
                None
            }
        })?;
        let resolved = self.io.canonicalize(&resolved).unwrap_or(resolved);
        let explicit_relative = locator.starts_with("./") || locator.starts_with("../");
        if let Ok(relative) = resolved.strip_prefix(parent) {
            Some(format!(
                "./{}",
                relative.to_string_lossy().replace('\\', "/")
            ))
        } else if !explicit_relative {
            if let Some(label) = self.assets.library.catalog_label_for(&resolved) {
                Some(label)
            } else {
                relative_path(parent, &resolved)
            }
        } else {
            relative_path(parent, &resolved)
        }
    }

    pub(crate) fn build_saved_project(&self, parent: &Path) -> Project {
        let mut saved = self
            .overlays
            .preview_document(&self.doc)
            .map_or_else(|| self.doc.project(), |base| &base.project)
            .clone();
        for rack in saved.voice_racks_mut() {
            let rack_id = rack.id;
            let Some(patch) = rack.voice_patch_mut() else {
                continue;
            };
            for (zone_id, mod_id, smp) in patch.sampler_modules_mut() {
                if let Some(locator) = smp.path.as_deref() {
                    let key = module_sample_key(rack_id, zone_id, mod_id);
                    if let Some(next) = self.relativize_sample_locator(key, locator, parent) {
                        smp.path = Some(next);
                    }
                }
            }
        }
        saved
    }

    pub fn save_project(&self, path: &Path) -> Result<()> {
        let parent = absolute_parent_with_io(self.io.as_ref(), path)?;
        let saved = self.build_saved_project(&parent);
        atomic_save_with_io(self.io.as_ref(), &saved, self.doc.flags(), path)
    }
    pub(crate) fn commit_material_edit(&mut self, edit: Edit) -> Result<Outcome> {
        let label = self.describe_edit(&edit);
        self.commit_material(vec![edit], label)
    }

    pub(crate) fn commit_material(&mut self, edits: Vec<Edit>, label: String) -> Result<Outcome> {
        self.commit_material_gesture(edits, label, None)
    }

    /// The first edit of inherited material installs the replacement and mutates
    /// it in the same transaction. Explicit project commands keep their own IDs.
    fn commit_material_gesture(
        &mut self,
        mut edits: Vec<Edit>,
        label: String,
        mut gesture: Option<(CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let scope = self.workspace.material_state().edit_scope;
        let in_material_rack = self.focused_deck_kind() == Some(DeckKind::Pattern);
        // Coalesced gestures also carry sound controls. Only stage edits are
        // restricted here. Step edits are already typed as SetException.
        if in_material_rack
            && scope.local_placement().is_some()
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
        if self.from_here {
            return self.commit(edits, label);
        }
        let Some(owner) = scope.override_scope().filter(|_| in_material_rack) else {
            return self.commit_inner(edits, label, gesture, None);
        };
        // An authoring sheet may already have allocated IDs for new side inputs.
        let high_water = edits
            .iter()
            .fold(self.doc.high_water, |high, edit| match edit {
                Edit::PutNode { node } => high.max(node.id),
                Edit::ForkNode { id, .. } => high.max(*id),
                _ => high,
            });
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
                let id = Document::fresh_id_after(high_water, targets.len())?;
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
            .selected_node
            .and_then(|id| targets.get(&scope.authored_stage_id(self.project(), id)))
            .copied();
        prefix.append(&mut edits);
        self.doc.inherit_material_drivers(&mut prefix)?;
        let out = self.commit_inner(prefix, label, gesture, None)?;
        if let Some(id) = next {
            self.selected_node = Some(id);
            if let Some(deck) = self.workspace.layout.focused_mut() {
                deck.target = layout::Target::Node(id);
            }
        }
        Ok(out)
    }

    pub(super) fn commit(&mut self, edits: Vec<Edit>, label: String) -> Result<Outcome> {
        if self.from_here {
            self.from_here = false;
            if let Some(rewrite) = self.rewrite_edits_from_here(&edits)? {
                let out = self.commit_inner(
                    rewrite.edits,
                    format!("{label}{}", rewrite.status),
                    None,
                    None,
                )?;
                if let Some(id) = rewrite.fork_id {
                    self.selected_node = Some(id);
                }
                return Ok(out);
            }
        }
        self.commit_inner(edits, label, None, None)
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
        let project = self.doc.project();
        let target_node = *destination.id;
        let Some(orig_node) = project.node(target_node) else {
            return Ok(None);
        };
        let bar_map = project.bar_map();
        let from_step = if self.session.perf.playing {
            let at = self
                .session
                .perf
                .boundary(project, project.timing.launch)
                .unwrap_or(self.session.perf.next_step);
            bar_map.snap_bar_down(self.song_position(at)) as u32
        } else {
            bar_map.snap_bar_down(u64::from(self.arrange_ui.step)) as u32
        };
        let from_i = from_step as i32;
        let bar_num = bar_map.bar_at_step(u64::from(from_step)).bar as u32 + 1;
        let mut high = self.doc.high_water;
        let mut allocate = || -> Result<Id> {
            high = Document::fresh_id_after(high, 0)?;
            Ok(high)
        };
        let mut node_map: HashMap<Id, Id> = HashMap::new();
        let mut new_edits: Vec<Edit> = Vec::new();
        let mut existing_node_names: Vec<String> = project
            .nodes
            .iter()
            .filter_map(|n| n.name_str().map(str::to_string))
            .collect();

        // 1. Fork the target node itself, then apply the incoming edit to the fork.
        let forked_root = allocate()?;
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
                    let fid = allocate()?;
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
                    tail.id = allocate()?;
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
                    tail.id = allocate()?;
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
                override_place.id = allocate()?;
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
    pub(super) fn commit_param(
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
            rack: rack_id,
            zone,
            module,
            param: cadence_core::params::ModuleParam::LoopMode,
        } = address
        {
            let mut voice = self
                .voice_patch(rack_id)
                .context("Voice Rack missing")?
                .clone();
            let ip = cadence_core::params::InstrumentParam::Module {
                zone,
                module,
                param: cadence_core::params::ModuleParam::LoopMode,
            };
            let frames = self.total_frames_for_voice_param(rack_id, ip);
            voice.write_param_native(ip, value)?;
            if let Some(cadence_core::rack::ModuleKind::Sampler(smp)) = voice
                .zone_mut(zone)
                .and_then(|z| z.module_mut(module))
                .map(|m| &mut m.kind)
            {
                if smp.loop_mode != cadence_core::sampler::SampleLoopMode::Off {
                    smp.one_shot = false;
                    if smp.loop_end <= smp.loop_start && frames > 1 {
                        smp.loop_end = frames;
                    }
                }
            }
            let formatted = voice
                .format_param(ip, frames)
                .unwrap_or_else(|| "Off".into());
            let label = if default_label.starts_with("Reset ") {
                default_label
            } else {
                format!("{} → {formatted}", self.param_label(address))
            };
            return Ok((vec![Edit::UpdateRackVoice { id: rack_id, voice }], label));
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
                let label = if default_label.starts_with("Reset ") {
                    default_label
                } else {
                    "Song feel is straight".into()
                };
                return Ok((vec![Edit::SetFeel { amount: None }], label));
            }
        }

        Ok((vec![Edit::SetParam { address, value }], default_label))
    }

    pub(super) fn commit_param_with_key(
        &mut self,
        address: ParamRef,
        value: f32,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        let focused_mixer_send = if let ParamRef::Send {
            rack: RackRef::Rack(rack_id),
            target,
        } = address
        {
            if self.selected_rack == RackRef::Rack(rack_id) {
                if let MixerSlot::Send(idx) = self.view_state.mixer_slot {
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
            && matches!(self.detail, Detail::Rack(_))
            && self
                .control_descriptors()
                .get(self.workspace.control_cursor())
                .is_some_and(|c| matches!(c.target, ControlTarget::Param(a) if a == address));

        let (edits, label) = self.build_param_edits(address, value, label)?;
        let out = if matches!(address, ParamRef::Node { .. }) {
            self.commit_material_gesture(edits, label, Some((key, coalesce)))?
        } else {
            self.commit_inner(edits, label, Some((key, coalesce)), None)?
        };

        if let Some((rack_id, target)) = focused_mixer_send {
            if let Some(new_idx) = self
                .rack_send_targets(rack_id)
                .iter()
                .position(|&(t, _)| t == target)
            {
                self.view_state.mixer_slot = MixerSlot::Send(new_idx);
            }
        }
        if focused_detail_send {
            if let Some(new_idx) = self
                .control_descriptors()
                .iter()
                .position(|c| matches!(c.target, ControlTarget::Param(a) if a == address))
            {
                self.workspace.set_control_cursor(new_idx);
            }
        }
        Ok(out)
    }
    pub(super) fn commit_coalesced(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.commit_material_gesture(edits, label, Some((key, coalesce)))
    }
    /// Coalesced commit that lands immediately on `Boundary::Now` (for live MIDI CC recording).
    pub(super) fn commit_coalesced_immediate(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        key: CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.commit_inner(
            edits,
            label,
            Some((key, coalesce)),
            Some(cadence_core::material::Boundary::Now),
        )
    }
    fn commit_inner(
        &mut self,
        edits: Vec<Edit>,
        label: String,
        coalesce_key: Option<(CoalesceKey, bool)>,
        live_boundary: Option<cadence_core::material::Boundary>,
    ) -> Result<Outcome> {
        // A concurrent editor command must branch from the last authored
        // document, never carry a transient patch into history or persistence.
        let preview = self.cancel_active_preview_browser()?;
        let previous = self.doc.project().clone();
        let (next, compiled) = self.doc.prepare(&edits)?;
        if follow::material_changed(self.doc.project(), &next) || follow::points_edited(&edits) {
            self.suspend_follow();
        }
        if &next == self.doc.project() {
            self.status = label;
            return Ok(preview);
        }
        let samples_changed = sample_bindings_changed(&previous, &next);
        let pre_sel = self.selection_snapshot();
        if let Some((key, coalesce)) = coalesce_key {
            self.doc
                .install_coalesced(next, compiled, key, coalesce, Some(pre_sel));
        } else {
            self.doc.install(next, compiled, Some(pre_sel));
        }
        self.workspace
            .layout
            .rebind_materials(&previous, self.doc.project());
        self.workspace.last_edit = Some(edits.clone());
        if samples_changed {
            self.sync_loaded_samples();
        }
        self.normalize_focus();
        if let Some(boundary) = live_boundary {
            self.live_song_changed(&previous, Some(edits), boundary, &label)?;
        } else {
            self.live_after_commit(&previous, Some(edits), &label)?;
        }
        self.status = label;
        let mut out = Outcome {
            changed: true,
            samples_changed,
            ..Outcome::default()
        };
        out.merge(preview);
        self.validate_active_audition(&mut out)?;
        Ok(out)
    }
    /// Seal any active take journal before switching documents, stopping cleanly, or exiting.
    pub(super) fn finish_active_take(&mut self) -> Result<()> {
        if let Some(mut journal) = self.session.takes.take_active() {
            let path = journal.path.clone();
            let landed = self.session.perf.land_due();
            journal.record(&landed);
            if let Some(sealed) = journal.seal(self.session.perf.next_step)? {
                self.session.takes.set_last(Some(sealed));
                self.session.takes.last_sealed_path = path;
                if let Some(dir) = &self.session.takes.session_dir {
                    let _ = self
                        .io
                        .prune_takes_dir(dir, cadence_core::store::DEFAULT_UNKEPT_TAKES);
                }
            }
        }
        Ok(())
    }

    /// One shutdown path run on every clean exit: seals an active take,
    /// releases held keyboard and MIDI notes, and stops transport/audition.
    pub fn shutdown(&mut self) -> Outcome {
        if let Err(error) = self.finish_active_take() {
            self.status = format!("Take save error on exit: {error:#}");
        }
        let mut out = self.release_held();
        out.live_notes_off
            .extend(self.release_midi().live_notes_off);
        self.session.perf.playing = false;
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        out
    }

    /// Reset all document-scoped session, performance and transport state
    /// after New, Open or cross-document undo/redo.
    fn reset_session_for_document(&mut self, invalidate_cache: bool) -> Result<Outcome> {
        self.session.follow.clear_anchors();
        self.arrange_ui.zoom = 1.0;
        self.arrange_ui.v_zoom = 1.0;
        self.arrange_ui.page_steps = None;
        self.arrange_ui.step = 0;
        self.arrange_ui.viewport_start_step = 0;
        self.arrange_ui.event = None;
        self.arrange_ui.pitch_anchor = None;
        self.arrange_ui.pitch_lane = None;
        self.arrange_ui.source_cursor = 0;
        self.arrange_ui.folded_racks.clear();
        self.arrange_ui.inspection_cache.borrow_mut().take();
        self.workspace.reset_fallbacks();
        self.view_state.pattern_pitch_range_lock = None;
        self.view_state.pattern_compose = crate::state::PatternComposeState::default();
        self.view_state.graph_zoom = 1.0;
        self.view_state.graph_v_zoom = 1.0;
        self.view_state.mixer_slot = MixerSlot::Fader;
        self.view_state.mixer_scroll = 0;
        self.view_state.mixer_detail_scroll = 0;
        self.view_state.mixer_detail_rack = None;
        self.view_state.bank_lane_idx = 0;
        self.view_state.bank_launch_idx = 0;
        self.view_state.graph_col = 0;
        self.view_state.graph_row = 0;
        self.view_state.composition_col = 0;
        self.view_state.composition_row = 0;
        self.view_state.macro_cursor = 0;
        self.view_state.macro_binding_cursor = None;
        self.sample_ui = SampleDeckUiState::default();
        self.pointer_drag = PointerDragSession::default();
        self.selected_node = None;
        self.selected_lane = None;
        self.selected_placement = None;
        self.selected_rack = RackRef::Master;
        self.note_voice = 0;
        self.assets
            .library
            .set_project_path(&self.doc.asset_base().join("project.json"));
        if !self.assets.custom_presets {
            self.reload_presets();
        } else {
            self.reload_filter_grooves();
        }
        if invalidate_cache {
            self.assets.library.invalidate_decoded_cache();
        }
        self.sync_loaded_samples();
        self.session.perf = cadence_core::live::Performance::new_with_flags(
            self.doc.project(),
            self.doc.flags().clone(),
        );
        self.session.clear_staging();
        self.from_here = false;
        self.session.takes.growing_keeps.clear();
        self.session.takes.growing_keep_revision = None;
        self.session.transport = Transport::default();
        self.workspace.set_pattern_scope(EditScope::Definition);
        self.reset_layout();
        self.workspace.back.clear();
        self.dismiss_transient_modals();
        self.input.workspace_mode = crate::state::WorkspaceMode::Normal;
        self.input.lane_layer = None;
        self.input.focused_lane = None;
        self.query.clear();
        self.normalize_focus();
        self.select_at_cursor();
        self.refresh_audio()?;
        let mut out = self.release_held();
        out.live_notes_off
            .extend(self.release_midi().live_notes_off);
        out.changed = true;
        out.samples_changed = true;
        out.project_boundary = true;
        out.merge(self.stop_preview_audition_silent());
        out.transport.push(TransportIntent::Reset { step: 0 });
        Ok(out)
    }

    /// Undo or redo one transaction.
    pub(super) fn step_history(&mut self, step: HistoryStep) -> Result<Outcome> {
        let mut preview = self.cancel_active_preview_browser()?;
        self.session.takes.growing_keeps.clear();
        self.session.takes.growing_keep_revision = None;
        let Some(peeked) = self.doc.peek_step(step) else {
            self.status = match step {
                HistoryStep::Undo => "Nothing to undo",
                HistoryStep::Redo => "Nothing to redo",
            }
            .into();
            return Ok(preview);
        };
        let boundary = peeked.identity() != self.doc.identity();
        let cancel_rec = if boundary && self.capture.recording.is_active() {
            self.cancel_audio_recording()?
        } else {
            Outcome::default()
        };
        if boundary {
            self.finish_active_take()?;
        }
        let (boundary_out, samples_changed) = self.restore_history(step)?;
        self.status = match step {
            HistoryStep::Undo => "Undid one musical transaction",
            HistoryStep::Redo => "Redid one musical transaction",
        }
        .into();
        if let Some(mut replaced) = boundary_out {
            if cancel_rec.recording_command.is_some() {
                replaced.recording_command = cancel_rec.recording_command;
            }
            preview.merge(replaced);
            return Ok(preview);
        }
        let mut out = self.release_held();
        out.changed = true;
        out.samples_changed = samples_changed;
        self.validate_active_audition(&mut out)?;
        preview.merge(out);
        Ok(preview)
    }
    fn selection_snapshot(&self) -> SelectionSnapshot {
        SelectionSnapshot {
            selected_node: self.selected_node,
            selected_lane: self.selected_lane,
            selected_placement: self.selected_placement,
            selected_rack: self.selected_rack,
        }
    }

    pub(super) fn restore_history(&mut self, step: HistoryStep) -> Result<(Option<Outcome>, bool)> {
        let (boundary, material_changed) = {
            let entry = self.doc.peek_step(step).context("History entry missing")?;
            let boundary = entry.identity() != self.doc.identity();
            let changed =
                !boundary && follow::material_changed(self.doc.project(), entry.project());
            (boundary, changed)
        };
        let previous = (!boundary).then(|| self.doc.project().clone());
        let current_sel = self.selection_snapshot();
        let (restored_boundary, restored_sel) = self.doc.apply_step(step, current_sel)?;
        if material_changed {
            self.suspend_follow();
        }
        if restored_boundary {
            return Ok((Some(self.reset_session_for_document(false)?), true));
        }
        self.assets
            .library
            .set_project_path(&self.doc.asset_base().join("project.json"));
        let samples_changed = previous
            .as_ref()
            .is_none_or(|prev| sample_bindings_changed(prev, self.doc.project()));
        if samples_changed {
            self.sync_loaded_samples();
        }
        if let Some(previous_proj) = &previous {
            self.workspace
                .layout
                .rebind_materials(previous_proj, self.doc.project());
            self.sync_selection_from_focused_tile();
            let edits = cadence_core::take::diff_project_edits(previous_proj, self.doc.project());
            self.live_after_commit(previous_proj, Some(edits), "Undo/redo")?;
        }
        let mut restored_selection_focus = false;
        if let Some(sel) = restored_sel {
            let proj = self.doc.project();
            let prev = previous.as_ref();
            let is_redo = step == HistoryStep::Redo;
            let mut cleared_mismatched_placement = false;
            if let Some(node_id) = sel.selected_node.filter(|id| proj.node(*id).is_some()) {
                let current_invalid = self
                    .selected_node
                    .is_none_or(|cur| proj.node(cur).is_none());
                let recreated = is_redo && prev.is_some_and(|p| p.node(node_id).is_none());
                if current_invalid || recreated {
                    self.selected_node = Some(node_id);
                    if recreated {
                        restored_selection_focus = true;
                        let placement_matches_node = sel
                            .selected_placement
                            .and_then(|pid| proj.block(pid, None))
                            .is_some_and(|b| b.as_play().is_some_and(|p| p.node == node_id));
                        if !placement_matches_node {
                            self.selected_placement = None;
                            self.workspace.set_pattern_scope(EditScope::Definition);
                            cleared_mismatched_placement = true;
                        }
                    }
                }
            }
            if let Some(lane_id) = sel.selected_lane.filter(|id| proj.lane(*id).is_some()) {
                let current_invalid = self
                    .selected_lane
                    .is_none_or(|cur| proj.lane(cur).is_none());
                let recreated = is_redo && prev.is_some_and(|p| p.lane(lane_id).is_none());
                if current_invalid || recreated {
                    self.selected_lane = Some(lane_id);
                }
            }
            if !cleared_mismatched_placement {
                if let Some(pl_id) = sel
                    .selected_placement
                    .filter(|id| proj.block(*id, None).is_some())
                {
                    let current_invalid = self
                        .selected_placement
                        .is_none_or(|cur| proj.block(cur, None).is_none());
                    let recreated = is_redo && prev.is_some_and(|p| p.block(pl_id, None).is_none());
                    if current_invalid || recreated {
                        self.selected_placement = Some(pl_id);
                        restored_selection_focus = true;
                    }
                }
            }
            let rack_exists = proj.rack_ref(sel.selected_rack).is_some();
            if rack_exists {
                let current_invalid = proj.rack_ref(self.selected_rack).is_none();
                let recreated = is_redo
                    && matches!(sel.selected_rack, RackRef::Rack(rid) if prev.is_some_and(|p| p.rack(rid).is_none()));
                if current_invalid || recreated {
                    self.selected_rack = sel.selected_rack;
                }
            }
        }
        self.normalize_focus();
        if !restored_selection_focus
            && self.arrange_canvas_focused()
            && self.selected_lane.is_some()
        {
            self.select_at_cursor();
        }
        Ok((None, samples_changed))
    }
    /// Install a crash-recovery snapshot on top of the on-disk document without
    /// modifying the saved file. The document remains dirty and `u` reverts to disk.
    pub fn restore_recovered_snapshot(&mut self, project: Project, flags: LiveFlags) -> Result<()> {
        self.doc.install_recovered(project, flags)?;
        self.sync_loaded_samples();
        self.session
            .perf
            .reset_heard(self.doc.project(), self.doc.flags());
        self.normalize_focus();
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        self.refresh_audio()?;
        self.status = "Recovered unsaved changes · Ctrl+s saves to disk · u reverts".into();
        Ok(())
    }

    pub(super) fn replace_document(
        &mut self,
        project: Project,
        flags: LiveFlags,
        base: PathBuf,
        path: PathBuf,
        is_new: bool,
    ) -> Result<Outcome> {
        let cancel_rec = if self.capture.recording.is_active() {
            self.cancel_audio_recording()?
        } else {
            Outcome::default()
        };
        self.finish_active_take()?;
        self.doc.adopt(project, flags, base, path, is_new)?;
        let mut out = self.reset_session_for_document(true)?;
        if cancel_rec.recording_command.is_some() {
            out.recording_command = cancel_rec.recording_command;
        }
        self.status = if is_new {
            "New material workspace"
        } else {
            "Opened retained definitions and relationships"
        }
        .into();
        Ok(out)
    }
}

fn remap_node_sources(body: &NodeBody, map: &HashMap<Id, Id>) -> NodeBody {
    body.remap_sources(|id| map.get(&id).copied().unwrap_or(id))
}
