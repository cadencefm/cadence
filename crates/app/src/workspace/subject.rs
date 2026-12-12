//! Read-only musical context for one Material Rack. Step queries resolve
//! harmony, authored voices and placement exceptions without moving the cursor.
use super::{Selection, Workspace};
use crate::editing::{step_voices_sorted_in_key, StepVoiceInfo};
use crate::{Edit, EditScope, NodeBody, NodeType, NodeValue, NoteEvent, Project, StepCondition};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::{Block, Id};

#[derive(Clone, Copy)]
pub(crate) struct MaterialContext<'a> {
    project: &'a Project,
    selection: Selection,
    song_step: u32,
    scope: EditScope,
    occurrence: Option<crate::layout::MaterialOccurrence>,
}

impl Workspace {
    pub(crate) fn material_context<'a>(&self, project: &'a Project) -> MaterialContext<'a> {
        MaterialContext {
            project,
            selection: self.selection,
            song_step: self.arrange.step,
            scope: self.pattern_scope(),
            occurrence: self.material_state().occurrence,
        }
    }
}

impl<'a> MaterialContext<'a> {
    pub(crate) fn length(&self) -> usize {
        self.length_of(self.selection.node(), self.scope)
    }

    pub(crate) fn clamped_step(&self, step: usize) -> usize {
        step.min(self.length().saturating_sub(1))
    }

    pub(crate) fn block(&self, id: Id) -> Option<Block> {
        let project = self.project;
        let step = self.song_step;
        let view = self
            .selection
            .lane()
            .and_then(|lane| {
                project
                    .sheets()
                    .at(lane, u64::from(step))
                    .filter(|played| played.id() == id)
                    .and_then(|played| played.instance.map(|inst| inst.id))
            })
            .or_else(|| {
                project
                    .instance_at(u64::from(step))
                    .map(|(instance, _)| instance.id)
            });
        project.block(id, view)
    }
    pub(crate) fn length_of(&self, node: Option<Id>, scope: EditScope) -> usize {
        match scope {
            EditScope::Placement(id) => self
                .block(id)
                .and_then(|b| b.as_play().map(|p| p.length_steps as usize))
                .unwrap_or(1),
            EditScope::Definition => node
                .and_then(|id| self.project.editor_period(id).ok())
                .unwrap_or(1),
        }
    }
    pub(crate) fn value_of(
        &self,
        node: Option<Id>,
        scope: EditScope,
        step: usize,
    ) -> Result<NodeValue> {
        match scope {
            EditScope::Definition => {
                let id = node.context("Select a node")?;
                if matches!(
                    self.project.node(id).map(|n| &n.body),
                    Some(NodeBody::Notes { .. } | NodeBody::Variation { .. })
                ) {
                    let step_u32 = u32::try_from(step).context("Step is out of range")?;
                    return Ok(NodeValue::Notes(self.authored_notes_at(id, step_u32)?));
                }
                self.project.evaluate_node(id, step as i64)
            }
            EditScope::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                let place = block.as_play().context("Placement missing")?;
                ensure!(
                    step < place.length_steps as usize,
                    "Step is outside this placement"
                );
                if let Some(local) = place.exceptions.iter().find(|o| o.step as usize == step) {
                    Ok(NodeValue::Notes(local.events.clone()))
                } else {
                    self.project.evaluate_node(
                        place.node,
                        place.pattern_time(i64::from(place.start_step) + step as i64),
                    )
                }
            }
        }
    }
    /// Resolve a conductor-scoped property (`key_for`, `time_signature_for`, etc.) active for the
    /// current editing scope, placement, or uniquely-referenced section.
    fn resolve_editing_conductor<T: PartialEq>(
        &self,
        step: usize,
        song_default: T,
        query: impl Fn(&'a Project, u64, cadence_core::material::ConductorAnchor) -> T,
    ) -> T {
        let project = self.project;
        if let EditScope::Placement(pid) = self.scope {
            if let Some(block) = self.block(pid) {
                if let Some(pl) = block.as_play() {
                    let song_step = (i64::from(pl.start_step) + step as i64).max(0) as u64;
                    let owner =
                        project.conductor_owner(song_step, pl.context, block.home.instance());
                    return query(project, song_step, owner);
                }
            }
        }
        if let Some(node_id) = self.selection.node() {
            if let Some(pid) = self.selection.placement() {
                if let Some(block) = self.block(pid) {
                    if let Some(pl) = block.as_play() {
                        if project.contains_material(pl.node, node_id, None) {
                            let local =
                                (step as i64).min(i64::from(pl.length_steps.saturating_sub(1)));
                            let song_step = (i64::from(pl.start_step) + local).max(0) as u64;
                            let owner = project.conductor_owner(
                                song_step,
                                pl.context,
                                block.home.instance(),
                            );
                            return query(project, song_step, owner);
                        }
                    }
                }
            }
            let sheets = project.sheets();
            let mut common: Option<T> = None;
            for lane in &project.lanes {
                for played in sheets.lane(lane.id) {
                    let Some(pl) = played.as_play() else {
                        continue;
                    };
                    if !project.contains_material(pl.node, node_id, None) {
                        continue;
                    }
                    let song_step = u64::from(played.from);
                    let owner = project.conductor_owner(song_step, pl.context, played.instance);
                    let val = query(project, song_step, owner);
                    match &common {
                        None => common = Some(val),
                        Some(prev) if *prev == val => {}
                        Some(_) => return song_default,
                    }
                }
            }
            if let Some(val) = common {
                return val;
            }
        }
        song_default
    }

    /// Resolve the musical key `(root_midi, scale)` active for the current editing scope,
    /// placement, or section via `project.key_for(song_step, owner)`.
    pub(crate) fn key_at(&self, step: usize) -> (u8, &'a [i8]) {
        let project = self.project;
        if matches!(self.scope, EditScope::Definition) {
            if let Some(at) = self.occurrence {
                return project.key_at(u64::from(at.song_step));
            }
        }
        self.resolve_editing_conductor(
            step,
            (project.root_midi, project.scale.as_slice()),
            Project::key_for,
        )
    }

    /// Resolve the time signature active for the current editing scope, placement, or section
    /// via `project.time_signature_for(song_step, owner)`.
    pub(crate) fn meter_at(&self, step: usize) -> cadence_core::music::TimeSignature {
        let project = self.project;
        self.resolve_editing_conductor(step, project.time_signature, Project::time_signature_for)
    }

    pub(crate) fn edits_for_notes_at_step(
        &self,
        step: usize,
        mut events: Vec<NoteEvent>,
    ) -> Result<Edit> {
        let step_u32 = u32::try_from(step).context("Step is out of range")?;
        for ev in &mut events {
            ev.step = step_u32;
        }
        match self.scope {
            EditScope::Definition => {
                let id = self.selection.node().context("Select a node")?;
                match self.project.node(id).map(|n| &n.body) {
                    Some(NodeBody::Notes { .. }) => Ok(Edit::SetNote {
                        node: id,
                        step: step_u32,
                        events,
                    }),
                    Some(NodeBody::Variation { .. }) => Ok(Edit::SetVariationStep {
                        node: id,
                        step: step_u32,
                        events: Some(events),
                    }),
                    _ => bail!(
                        "Derived material is a preview: open a source, vary this node, open local occurrence, or freeze"
                    ),
                }
            }
            EditScope::Placement(placement) => {
                // One-off placement exception; source conditions were already evaluated at its clock.
                for ev in &mut events {
                    ev.condition = StepCondition::ALWAYS;
                }
                Ok(Edit::SetException {
                    placement,
                    step: step_u32,
                    events: Some(events),
                })
            }
        }
    }

    pub(crate) fn authored_notes_at(&self, mut node_id: Id, step: u32) -> Result<Vec<NoteEvent>> {
        let mut seen = Vec::new();
        while !seen.contains(&node_id) {
            seen.push(node_id);
            match self.project.node(node_id).map(|n| &n.body) {
                Some(NodeBody::Notes {
                    length_steps,
                    events,
                }) => {
                    let wrapped = step % (*length_steps).max(1);
                    return Ok(events
                        .iter()
                        .filter(|ev| ev.step == wrapped)
                        .cloned()
                        .collect());
                }
                Some(NodeBody::Variation { base, changes }) => {
                    let len = self.project.node_period(node_id)?.max(1);
                    let wrapped = (u64::from(step) % len) as u32;
                    if let Some(change) = changes.iter().find(|c| c.step == wrapped) {
                        return Ok(change.events.clone());
                    }
                    node_id = *base;
                }
                _ => {
                    return match self.project.evaluate_node(node_id, i64::from(step))? {
                        NodeValue::Notes(events) => Ok(events),
                        _ => bail!("Select note material"),
                    };
                }
            }
        }
        bail!("Cyclic variation chain")
    }

    pub(crate) fn notes_at(&self, step: usize) -> Result<Vec<NoteEvent>> {
        match self.value_of(self.selection.node(), self.scope, step)? {
            NodeValue::Notes(events) => Ok(events),
            _ => bail!("Select note material"),
        }
    }

    pub(crate) fn voices_at(&self, step: usize) -> Vec<StepVoiceInfo> {
        let Ok(events) = self.notes_at(step) else {
            return Vec::new();
        };
        if events.is_empty() {
            return Vec::new();
        }
        let (root, scale) = self.key_at(step);
        step_voices_sorted_in_key(root, scale, &events)
    }

    pub(crate) fn can_edit_current_node_notes(&self) -> bool {
        let Some(id) = self.selection.node() else {
            return false;
        };
        match self.scope {
            EditScope::Definition => self.project.node(id).is_some_and(|n| {
                matches!(n.body, NodeBody::Notes { .. } | NodeBody::Variation { .. })
            }),
            EditScope::Placement(_) => self
                .project
                .node_type(id)
                .is_ok_and(|nt| nt == NodeType::Notes),
        }
    }
}
