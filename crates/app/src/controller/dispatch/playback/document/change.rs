//! A musical operation describes a single edit batch and its timing. The
//! planner borrows the authored song and cannot publish, rebind or save it.
use super::*;
use crate::live_session::Ride;
use crate::workspace::{EditFocus, EditResult, MaterialBinding, RackEdit};
use cadence_core::sampler::GeneratedSample;

enum Target {
    Song,
    Material,
    PerformancePoint,
    Keep(overrides::KeptLanes),
}

/// All edits and rides in a batch share one evaluation and undo decision.
pub(in crate::controller::dispatch) struct SongEdit {
    edits: Vec<Edit>,
    label: String,
    target: Target,
    focus: Option<EditFocus>,
    gesture: Option<(CoalesceKey, bool)>,
    rides: Vec<Ride>,
    sample: Option<GeneratedSample>,
}

impl SongEdit {
    pub(in crate::controller::dispatch) fn single(document: &Document, edit: Edit) -> Self {
        let label = document.describe_edit(&edit);
        Self::new(vec![edit], label)
    }

    pub(in crate::controller::dispatch) fn transaction(edits: Vec<Edit>) -> Self {
        Self::new(edits, "Committed musical transaction".into())
    }

    pub(in crate::controller::dispatch) fn new(edits: Vec<Edit>, label: String) -> Self {
        Self {
            edits,
            label,
            target: Target::Song,
            focus: None,
            gesture: None,
            rides: Vec::new(),
            sample: None,
        }
    }

    pub(in crate::controller::dispatch) fn focus(mut self, target: EditFocus) -> Self {
        self.focus = Some(target);
        self
    }

    pub(in crate::controller::dispatch) fn rack(self, target: RackEdit) -> Self {
        self.focus(EditFocus::Rack(target))
    }

    pub(in crate::controller::dispatch::playback) fn keep(
        mut self,
        lanes: overrides::KeptLanes,
    ) -> Self {
        self.target = Target::Keep(lanes);
        self
    }

    pub(in crate::controller::dispatch) fn material(mut self) -> Self {
        self.target = Target::Material;
        self
    }

    pub(in crate::controller::dispatch) fn gesture(
        mut self,
        key: CoalesceKey,
        continuing: bool,
    ) -> Self {
        self.gesture = Some((key, continuing));
        self
    }

    pub(in crate::controller::dispatch) fn with_rides(mut self, rides: Vec<Ride>) -> Self {
        self.rides = rides;
        self
    }

    pub(in crate::controller::dispatch) fn generated(mut self, sample: GeneratedSample) -> Self {
        self.sample = Some(sample);
        self
    }

    /// The written point replaces its live ride at the same audible boundary.
    pub(in crate::controller::dispatch) fn midi_point(
        edits: Vec<Edit>,
        label: String,
        target: ParamRef,
        node: Id,
        continuing: bool,
        performance: &cadence_core::live::Performance,
    ) -> Self {
        let mut batch =
            Self::new(edits, label).gesture(CoalesceKey::MidiCcRecord { target, node }, continuing);
        batch.target = Target::PerformancePoint;
        if performance.live_value(target).is_some() {
            batch.rides.push(Ride::release(target, batch.label.clone()));
        }
        batch
    }

    pub(in crate::controller::dispatch::playback) fn prepare(
        mut self,
        document: &Document,
        live: &LiveSession,
        workspace: &workspace::Workspace,
    ) -> Result<PreparedSong> {
        ensure!(
            document.preview.is_none(),
            "Finish the audible trial before editing"
        );
        let project = document.authored_project();
        let material =
            matches!(self.target, Target::Material) && workspace.pattern_canvas_focused();
        if material
            && self.edits.iter_mut().any(|edit| {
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
            workspace.material_context(project).check()?;
            workspace
                .material_state()
                .edit_scope
                .ensure_stage_editable()?;
        }
        let immediate = matches!(self.target, Target::PerformancePoint);
        let from_here = live.is_from_here_armed() && !immediate;
        let mut consume_from_here = false;
        let mut binding = None;
        if from_here {
            if let Some(rewrite) = document.rewrite_edits_from_here(
                &self.edits,
                live,
                workspace.arrange().step,
                workspace.selection().node(),
            )? {
                self.edits = rewrite.edits;
                self.label.push_str(&rewrite.status);
                if let Some((key, _)) = &mut self.gesture {
                    key.remap_material(|id| rewrite.node_map.get(&id).copied().unwrap_or(id));
                }
                binding = rewrite.fork_id.map(MaterialBinding::Fork);
                consume_from_here = true;
            }
        }
        if !consume_from_here && material {
            let scope = workspace.material_state().edit_scope;
            if let Some(owner) = scope.override_scope() {
                binding = self
                    .localize(document, scope, owner, workspace.selection().node())?
                    .map(MaterialBinding::Replacement);
            }
        }
        let candidate = document.prepare(&self.edits)?;
        if let Some(sample) = &self.sample {
            let locator = &sample.decoded().path_label;
            ensure!(
                candidate.project.references_sample(locator) && !project.references_sample(locator),
                "Expected a new sampler assignment for {locator}"
            );
        }
        let changed = &candidate.project != project;
        let suspend = follow::material_changed(project, &candidate.project)
            || follow::points_edited(&self.edits);
        Ok(PreparedSong {
            candidate,
            edits: self.edits,
            label: self.label,
            gesture: self.gesture,
            rides: self.rides,
            sample: self.sample,
            boundary: immediate.then_some(Boundary::Now),
            changed,
            suspend,
            consume_from_here,
            keep: match self.target {
                Target::Keep(lanes) => Some(lanes),
                Target::Song | Target::Material | Target::PerformancePoint => None,
            },
            result: EditResult {
                binding,
                focus: self.focus,
            },
        })
    }

    /// Fork each inherited stage once, even when several edits address it.
    fn localize(
        &mut self,
        document: &Document,
        scope: MaterialEditScope,
        owner: cadence_core::material::NodeOverrideScope,
        selected: Option<Id>,
    ) -> Result<Option<Id>> {
        let project = document.authored_project();
        let mut ids = document.transaction_ids();
        for edit in &self.edits {
            let id = match edit {
                Edit::PutNode { node } => node.id,
                Edit::ForkNode { id, .. } => *id,
                _ => continue,
            };
            ids.high_water = ids.high_water.max(id);
        }
        let mut targets = HashMap::new();
        let mut redirected = HashMap::new();
        let mut prefix = Vec::new();
        for edit in &mut self.edits {
            let Some(destination) = node_edit_target(edit) else {
                continue;
            };
            let source = *destination.id;
            let Some(node) = project.node(source) else {
                continue;
            };
            let authored = scope.authored_stage_id(project, source);
            let (effective, installed) = project.resolve_node_override(Some(owner), authored);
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
            redirected.insert(source, target);
            if source != target {
                destination.redirect(
                    target,
                    node.name_str(),
                    project.node(target).and_then(Node::name_str),
                );
            }
        }
        if !redirected.is_empty() {
            if let Some((key, _)) = &mut self.gesture {
                key.remap_material(|id| redirected.get(&id).copied().unwrap_or(id));
            }
        }
        prefix.append(&mut self.edits);
        document.inherit_material_drivers(&mut prefix)?;
        self.edits = prefix;
        Ok(selected.and_then(|id| targets.get(&scope.authored_stage_id(project, id)).copied()))
    }
}

#[must_use]
pub(in crate::controller::dispatch) struct PublishedEdit {
    pub(in crate::controller::dispatch) suspend: bool,
    pub(in crate::controller::dispatch) outcome: Outcome,
    pub(in crate::controller::dispatch) previous: Option<Project>,
    pub(in crate::controller::dispatch) result: EditResult,
    pub(in crate::controller::dispatch) sample: Option<GeneratedSample>,
    pub(in crate::controller::dispatch) message: String,
}

pub(in crate::controller::dispatch::playback) struct PreparedSong {
    candidate: PreparedEdit,
    edits: Vec<Edit>,
    label: String,
    gesture: Option<(CoalesceKey, bool)>,
    rides: Vec<Ride>,
    sample: Option<GeneratedSample>,
    boundary: Option<Boundary>,
    changed: bool,
    suspend: bool,
    consume_from_here: bool,
    keep: Option<overrides::KeptLanes>,
    result: EditResult,
}

impl PreparedSong {
    pub(in crate::controller::dispatch::playback) fn publish(
        self,
        document: &mut Document,
        live: &mut LiveSession,
        selection: Selection,
    ) -> Result<PublishedEdit> {
        let mut outcome = Outcome::default();
        let previous = if self.changed {
            let next = CompiledSong {
                project: &self.candidate.project,
                score: &self.candidate.compiled,
            };
            outcome.samples_changed =
                sample_bindings_changed(document.authored_project(), next.project());
            let performance = live.prepare_song(
                document,
                next,
                self.edits,
                self.boundary,
                &self.label,
                self.rides,
            )?;
            let previous = document.record_edit(self.candidate, selection, self.gesture);
            live.publish(performance);
            outcome.changed = true;
            Some(previous)
        } else {
            if !self.rides.is_empty() {
                outcome.changed = live.apply_rides(document, self.rides)?;
            }
            document.accept_unchanged(self.candidate);
            None
        };
        if let Some(keep) = self.keep {
            live.begin_growth(keep.at(document.revision()));
        }
        if self.consume_from_here {
            live.set_from_here(false);
        }
        Ok(PublishedEdit {
            suspend: self.suspend,
            outcome,
            previous,
            result: self.result,
            sample: self.sample,
            message: self.label,
        })
    }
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

fn node_edit_target_id(edit: &Edit) -> Option<Id> {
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
        } => Some(*node),
        Edit::RenameNode { id, .. } => Some(*id),
        Edit::PutNode { node } => Some(node.id),
        _ => None,
    }
}

impl CoalesceKey {
    fn remap_material(&mut self, remap: impl Fn(Id) -> Id) {
        let remap_param = |address: &mut ParamRef| {
            if let ParamRef::Node { node, .. } = address {
                *node = remap(*node);
            }
        };
        match self {
            Self::NodeStep { node, .. } | Self::NoteSculpt { node, .. } => *node = remap(*node),
            Self::Param(address) | Self::PointerParamDrag { address, .. } => remap_param(address),
            Self::ParamPair(a, b) | Self::PointerParamPairDrag { a, b, .. } => {
                remap_param(a);
                remap_param(b);
            }
            Self::MidiCcRecord { target, node } => {
                remap_param(target);
                *node = remap(*node);
            }
            Self::ScorePin(pin) => remap_param(&mut pin.address),
            _ => {}
        }
    }
}

struct FromHereRewrite {
    edits: Vec<Edit>,
    node_map: HashMap<Id, Id>,
    fork_id: Option<Id>,
    status: String,
}

impl Document {
    /// Rewrite a node-edit batch when `'` ("from here") is armed: forks every edited node
    /// (plus any downstream nodes that depend on them), redirects the edits onto the forks,
    /// and splits/retargets Song placements as well as Section and Instance items from the
    /// boundary bar onward so everything before `from_step` stays untouched — all in one
    /// undoable transaction.
    fn rewrite_edits_from_here(
        &self,
        edits: &[Edit],
        live: &LiveSession,
        cursor: u32,
        selected_node: Option<Id>,
    ) -> Result<Option<FromHereRewrite>> {
        if edits.is_empty() {
            return Ok(None);
        }
        let project = self.authored_project();
        let mut targeted_roots: Vec<Id> = Vec::new();
        for edit in edits {
            if let Some(id) = node_edit_target_id(edit) {
                if project.node(id).is_none() {
                    return Ok(None);
                }
                if !targeted_roots.contains(&id) {
                    targeted_roots.push(id);
                }
            } else if !matches!(edit, Edit::SetParam { .. }) {
                return Ok(None);
            }
        }
        if targeted_roots.is_empty() {
            return Ok(None);
        }
        let bar_map = project.bar_map();
        let from_step = if live.performance().playing {
            let at = live
                .performance()
                .boundary(project, project.timing.launch)?;
            bar_map.snap_bar_down(live.song_position(project, at)) as u32
        } else {
            bar_map.snap_bar_down(u64::from(cursor)) as u32
        };
        let from_i = from_step as i32;
        let bar_num = bar_map.bar_at_step(u64::from(from_step)).bar as u32 + 1;
        let mut ids = self.transaction_ids();
        let mut node_map: HashMap<Id, Id> = HashMap::new();
        let mut forked_names: HashMap<Id, Option<String>> = HashMap::new();
        let mut new_edits: Vec<Edit> = Vec::new();
        let mut existing_node_names: Vec<String> = project
            .nodes
            .iter()
            .filter_map(|n| n.name_str().map(str::to_string))
            .collect();

        // 1. Fork every edited root node, then apply the incoming edits to the forks.
        let mut forked_roots: Vec<Node> = Vec::with_capacity(targeted_roots.len());
        for &target_node in &targeted_roots {
            let orig_node = project.node(target_node).context("Node missing")?;
            let forked_id = ids.allocate()?;
            let mut root_copy = orig_node.clone();
            root_copy.id = forked_id;
            root_copy.name = orig_node.name_str().map(|orig_name| {
                let unique = crate::unique_name_in(
                    &format!("{orig_name} B{bar_num}"),
                    existing_node_names.iter().map(String::as_str),
                );
                existing_node_names.push(unique.clone());
                unique
            });
            node_map.insert(target_node, forked_id);
            forked_names.insert(target_node, root_copy.name.clone());
            forked_roots.push(root_copy);
        }
        for mut root_copy in forked_roots {
            root_copy.body = remap_node_sources(&root_copy.body, &node_map);
            new_edits.push(Edit::PutNode { node: root_copy });
        }
        for edit in edits {
            let mut redirected = edit.clone();
            if let Some(destination) = node_edit_target(&mut redirected) {
                let target_node = *destination.id;
                let forked_id = node_map[&target_node];
                let orig_name = project.node(target_node).and_then(Node::name_str);
                let forked_name = forked_names
                    .get(&target_node)
                    .and_then(|name| name.as_deref());
                destination.redirect(forked_id, orig_name, forked_name);
            }
            new_edits.push(redirected);
        }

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

        // Keep any unnamed forked root alive if no sheet item at or after `from_step` pointed
        // to it, so `gc_unnamed_nodes()` does not collect the node that `selected_node` switches
        // onto.
        if !any_sheet_touched {
            for &target_node in &targeted_roots {
                let Some(orig_node) = project.node(target_node) else {
                    continue;
                };
                if orig_node.is_named() {
                    continue;
                }
                let forked_root = node_map[&target_node];
                let fallback_name = crate::unique_name_in(
                    &format!("{} B{bar_num}", orig_node.display_name()),
                    existing_node_names.iter().map(String::as_str),
                );
                existing_node_names.push(fallback_name.clone());
                for edit in &mut new_edits {
                    if let Edit::PutNode { node } = edit {
                        if node.id == forked_root && node.name.is_none() {
                            node.name = Some(fallback_name.clone());
                        }
                    }
                }
            }
        }

        let fork_id = selected_node
            .and_then(|id| node_map.get(&id).copied())
            .or_else(|| {
                targeted_roots
                    .first()
                    .and_then(|id| node_map.get(id).copied())
            });

        Ok(Some(FromHereRewrite {
            edits: new_edits,
            node_map,
            fork_id,
            status: format!(" · forked from bar {bar_num}"),
        }))
    }
}

fn remap_node_sources(body: &NodeBody, map: &HashMap<Id, Id>) -> NodeBody {
    body.remap_sources(|id| map.get(&id).copied().unwrap_or(id))
}
