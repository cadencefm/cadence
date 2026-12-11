//! Material, arrangement, modulation, and ducking action handlers.
use crate::*;
use cadence_core::material::{
    ConductorSlots, ContextMode, Node, NodeBody, TransformOp, VoiceSlots,
};
use cadence_core::music::{NoteEvent, StepChange};
use cadence_core::params::{ConductorSlotParam, ParamRef, VoiceSlotParam};
use std::collections::HashSet;

pub(super) struct PlacedLaneSpec {
    pub name: String,
    pub sound: PlacedSound,
    pub length_steps: u32,
    pub events: Vec<NoteEvent>,
    pub start_step: i32,
    pub duration_steps: Option<u32>,
    pub phase: PhaseMode,
    pub voice: VoiceSlots,
}

pub(super) struct PlaceNodeSpec {
    pub lane: Id,
    pub node: Id,
    pub start_step: i32,
    pub length_steps: u32,
    pub phase: PhaseMode,
    pub offset_steps: i32,
    pub context: ContextMode,
    pub voice: VoiceSlots,
}

pub(super) struct UpdatePlacementSpec {
    pub placement: Id,
    pub node: Option<Id>,
    pub start_step: Option<i32>,
    pub length_steps: Option<u32>,
    pub phase: Option<PhaseMode>,
    pub offset_steps: Option<i32>,
    pub context: Option<ContextMode>,
    pub voice: Option<VoiceSlots>,
}

fn validate_voice_slots(voice: &VoiceSlots) -> Result<()> {
    if let Some(tr) = voice.transpose {
        VoiceSlotParam::Transpose.validate_native(f32::from(tr))?;
    }
    if let Some(dyn_val) = voice.dynamics {
        VoiceSlotParam::Dynamics.validate_native(dyn_val)?;
    }
    if let Some(feel) = voice.feel {
        VoiceSlotParam::Feel.validate_native(feel)?;
    }
    Ok(())
}

fn validate_conductor_slots(project: &Project, conductor: &ConductorSlots) -> Result<()> {
    if let Some(hid) = conductor.harmony {
        ensure!(project.node(hid).is_some(), "Harmony node missing");
    }
    if let Some(bpm) = conductor.tempo {
        ensure!(bpm.is_finite(), "Section tempo must be finite");
        ConductorSlotParam::Tempo.validate_native(bpm as f32)?;
    }
    if let Some(feel) = conductor.feel {
        ConductorSlotParam::Feel.validate_native(feel)?;
    }
    Ok(())
}

fn resolve_named_node(
    project: &Project,
    explicit: Option<String>,
    default_base: &str,
) -> Result<String> {
    match explicit {
        Some(raw) => {
            let clean = crate::drafts::form::validate_printable_name("Node", &raw, 120)?;
            ensure!(
                !project
                    .nodes
                    .iter()
                    .any(|n| n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                "Node '{clean}' already exists"
            );
            Ok(clean)
        }
        None => Ok(crate::unique_name(
            default_base,
            project.nodes.iter().filter_map(|n| n.name_str()),
            Some(120),
        )),
    }
}

/// If `id` is a `Variation` (or chain of `Variation`s) whose root base is a literal `Notes` node,
/// flatten its step overrides losslessly into `(length_steps, merged_events)`.
fn flatten_literal_variation(project: &Project, id: Id) -> Option<(u32, Vec<NoteEvent>)> {
    let mut layers: Vec<&[StepChange]> = Vec::new();
    let mut visited = HashSet::new();
    let mut cur = id;
    loop {
        if !visited.insert(cur) {
            return None;
        }
        let node = project.node(cur)?;
        match &node.body {
            NodeBody::Variation { base, changes } => {
                layers.push(changes.as_slice());
                cur = *base;
            }
            NodeBody::Notes {
                length_steps,
                events,
            } => {
                if layers.is_empty() {
                    return None;
                }
                let mut merged = events.clone();
                for changes in layers.into_iter().rev() {
                    for change in changes {
                        merged.retain(|ev| ev.step != change.step);
                        for ev in &change.events {
                            let mut next = ev.clone();
                            next.step = change.step;
                            merged.push(next);
                        }
                    }
                }
                merged.sort_by(|a, b| {
                    a.step
                        .cmp(&b.step)
                        .then_with(|| a.offset.total_cmp(&b.offset))
                });
                return Some((*length_steps, merged));
            }
            _ => return None,
        }
    }
}

impl App {
    pub(super) fn apply_inspect_arrangement_event(
        &self,
        event: Option<EventKey>,
    ) -> Result<Outcome> {
        let key = event
            .or_else(|| self.selected_arrangement_event().map(|n| n.key))
            .context("Select an evaluated note event")?;
        Ok(Outcome {
            inspection: Some(InspectionReport::ArrangementEvent(Box::new(
                self.inspect_arrangement_key(key)?,
            ))),
            ..Outcome::default()
        })
    }

    pub(super) fn apply_create_node(
        &mut self,
        name: Option<String>,
        body: NodeBody,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        // Standalone newly created nodes have 0 incoming pointers, so ensure a non-empty name
        // to keep them visible in the Bank rather than being collected as unused unnamed nodes.
        let default_base = match &body {
            NodeBody::Apply { op, main, .. } => crate::derivation_name(project, op, *main),
            _ => body.label().to_string(),
        };
        let resolved_name = resolve_named_node(project, name, &default_base)?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutNode {
                node: Node::named(id, resolved_name.clone(), body),
            }],
            format!("Created node '{resolved_name}'"),
        )?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_rename_node(
        &mut self,
        node_id: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let existing = project.node(node_id).context("Node missing")?;
        let old_label = existing.display_name();
        let next_name = match name {
            Some(raw) if !raw.trim().is_empty() => {
                let clean = crate::drafts::form::validate_printable_name("Node", &raw, 120)?;
                ensure!(
                    !project.nodes.iter().any(|n| n.id != node_id
                        && n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                    "Node '{clean}' already exists"
                );
                Some(clean)
            }
            _ => {
                ensure!(
                    !project.consumers(node_id).is_empty(),
                    "Cannot clear the name of unused node '{old_label}'; delete it or place it first"
                );
                None
            }
        };
        let label = match &next_name {
            Some(clean) => format!("Renamed node '{old_label}' → '{clean}'"),
            None => format!("Cleared name on '{old_label}' (inline)"),
        };
        self.commit(
            vec![Edit::RenameNode {
                id: node_id,
                name: next_name,
            }],
            label,
        )
    }

    pub(super) fn apply_resize_node(&mut self, node: Id, length: usize) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        self.commit(
            vec![Edit::ResizeNode { node, length }],
            format!("Resized '{name}' → {length} steps"),
        )
    }

    pub(super) fn apply_set_node_bypass(&mut self, node: Id, bypassed: bool) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        let state = if bypassed { "bypassed" } else { "active" };
        self.commit(
            vec![Edit::SetNodeBypass { node, bypassed }],
            format!("Node '{name}' {state}"),
        )
    }

    pub(super) fn apply_set_note(
        &mut self,
        node: Id,
        step: u32,
        events: Vec<NoteEvent>,
    ) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        let label = if events.is_empty() {
            format!("Cleared step {} on '{name}'", step + 1)
        } else {
            format!("Updated step {} on '{name}'", step + 1)
        };
        self.commit(vec![Edit::SetNote { node, step, events }], label)
    }

    pub(super) fn apply_set_rhythm(
        &mut self,
        node: Id,
        step: usize,
        active: bool,
    ) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        let verb = if active { "Set" } else { "Cleared" };
        self.commit(
            vec![Edit::SetRhythm { node, step, active }],
            format!("{verb} rhythm step {} on '{name}'", step + 1),
        )
    }

    pub(super) fn apply_set_value(
        &mut self,
        node: Id,
        step: u32,
        value: Option<f32>,
    ) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        let label = match value {
            Some(v) => format!("Set step {} on '{name}' → {v:.2}", step + 1),
            None => format!("Cleared breakpoint at step {} on '{name}'", step + 1),
        };
        self.commit(vec![Edit::SetValue { node, step, value }], label)
    }

    pub(super) fn apply_vary_node(&mut self, base: Id, name: Option<String>) -> Result<Outcome> {
        let project = self.doc.project();
        let base_node = project.node(base).context("Base node missing")?;
        let base_name = base_node.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{base_name} var"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutNode {
                node: Node::named(
                    id,
                    resolved_name.clone(),
                    NodeBody::Variation {
                        base,
                        changes: Vec::new(),
                    },
                ),
            }],
            format!("Created variation '{resolved_name}' over '{base_name}'"),
        )?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_detach_node(
        &mut self,
        node_id: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let source = project.node(node_id).context("Node missing")?;
        let source_name = source.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} copy"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let edit = if let Some((length_steps, events)) = flatten_literal_variation(project, node_id)
        {
            Edit::PutNode {
                node: Node::named(
                    id,
                    resolved_name.clone(),
                    NodeBody::Notes {
                        length_steps,
                        events,
                    },
                ),
            }
        } else if source.body.is_literal() {
            Edit::ForkNode {
                source: node_id,
                id,
                name: Some(resolved_name.clone()),
            }
        } else {
            let period = project.node_period(node_id)?;
            ensure!(
                period >= 1 && period <= cadence_core::material::MAX_LITERAL_STEPS as u64,
                "Cannot detach '{source_name}': period {period} exceeds maximum literal length {}",
                cadence_core::material::MAX_LITERAL_STEPS
            );
            Edit::FreezeNode {
                source: node_id,
                id,
                name: Some(resolved_name.clone()),
                start: 0,
                length: period as usize,
            }
        };
        let out = self.commit(
            vec![edit],
            format!("Detached '{source_name}' → '{resolved_name}'"),
        )?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_set_variation_step(
        &mut self,
        node: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    ) -> Result<Outcome> {
        let name = self.node(node).context("Node missing")?.display_name();
        let label = match &events {
            Some(_) => format!("Overrode variation step {} on '{name}'", step + 1),
            None => format!("Reverted variation step {} on '{name}'", step + 1),
        };
        self.commit(vec![Edit::SetVariationStep { node, step, events }], label)
    }

    pub(super) fn apply_create_lane(&mut self, name: String, rack: Id) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Lane", &name, 120)?;
        ensure!(
            self.voice_rack(rack).is_some(),
            "Voice Rack {rack} is missing"
        );
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutLane {
                lane: Lane {
                    id,
                    name: clean.clone(),
                    rack,
                    voice: VoiceSlots::default(),
                    launch: Vec::new(),
                    placements: Vec::new(),
                },
            }],
            format!("Created lane '{clean}'"),
        )?;
        self.selected_lane = Some(id);
        self.show_workspace(Workspace::Arrange);
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_update_lane(
        &mut self,
        lane_id: Id,
        rack: Option<Id>,
        voice: Option<VoiceSlots>,
    ) -> Result<Outcome> {
        let mut lane = self.lane(lane_id).context("Lane missing")?.clone();
        if rack.is_none() && voice.is_none() {
            return Ok(Outcome::default());
        }
        if let Some(rid) = rack {
            ensure!(self.voice_rack(rid).is_some(), "Voice Rack missing");
            lane.rack = rid;
        }
        if let Some(next_voice) = voice {
            validate_voice_slots(&next_voice)?;
            lane.voice = next_voice;
        }
        let label = format!("Updated lane '{}'", lane.name);
        self.commit(vec![Edit::PutLane { lane }], label)
    }

    pub(super) fn apply_place_node(&mut self, spec: PlaceNodeSpec) -> Result<Outcome> {
        let PlaceNodeSpec {
            lane,
            node,
            start_step,
            length_steps,
            phase,
            offset_steps,
            context,
            voice,
        } = spec;
        ensure!(self.lane(lane).is_some(), "Lane missing");
        ensure!(self.node(node).is_some(), "Node missing");
        ensure!(start_step >= 0, "Song placement start_step must be >= 0");
        validate_voice_slots(&voice)?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutPlacement {
                lane,
                placement: Placement {
                    id,
                    node,
                    start_step,
                    length_steps,
                    phase,
                    offset_steps,
                    context,
                    voice,
                    exceptions: Vec::new(),
                },
            }],
            format!(
                "Placed node at bar {}",
                self.doc
                    .project()
                    .bar_map()
                    .bar_at_step(u64::from(start_step.max(0) as u32))
                    .bar
                    + 1
            ),
        )?;
        self.show_workspace(Workspace::Arrange);
        self.select_placement(id)?;
        Ok(out)
    }

    pub(super) fn apply_set_exception(
        &mut self,
        placement: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    ) -> Result<Outcome> {
        ensure!(self.block(placement).is_some(), "Placement missing");
        let label = match &events {
            Some(_) => format!("Set local exception at step {}", step + 1),
            None => format!("Cleared local exception at step {}", step + 1),
        };
        self.commit(
            vec![Edit::SetException {
                placement,
                step,
                events,
            }],
            label,
        )
    }

    pub(super) fn apply_placed_lane(&mut self, spec: PlacedLaneSpec) -> Result<Outcome> {
        let PlacedLaneSpec {
            name,
            sound,
            length_steps,
            events,
            start_step,
            duration_steps,
            phase,
            voice,
        } = spec;
        ensure!(start_step >= 0, "Song placement start_step must be >= 0");
        validate_voice_slots(&voice)?;
        let new_voice = match &sound {
            PlacedSound::New(choice) => Some(self.materialize_sound_choice(choice, false)?),
            PlacedSound::Rack(id) => {
                ensure!(self.voice_rack(*id).is_some(), "Voice Rack {id} is missing");
                None
            }
        };
        let song_steps = self.doc.project().arrangement_steps() as u32;
        let remaining = song_steps
            .checked_sub(start_step as u32)
            .context("Placement starts beyond the song")?;
        let duration_steps = duration_steps.unwrap_or(remaining);
        let (node_id, lane_id, rack_id, placement_id) = match &sound {
            PlacedSound::Rack(id) => {
                let ids = self.doc.fresh_ids(3)?;
                (ids[0], ids[1], *id, ids[2])
            }
            PlacedSound::New(_) => {
                let ids = self.doc.fresh_ids(4)?;
                (ids[0], ids[1], ids[2], ids[3])
            }
        };
        // Inline unnamed 1-pointer Notes node owned by the new placement (spec §3.1).
        let mut edits = vec![Edit::PutNode {
            node: Node::new(
                node_id,
                NodeBody::Notes {
                    length_steps,
                    events,
                },
            ),
        }];
        if let Some(voice_patch) = new_voice {
            let rack_name = crate::unique_name_in(
                &name,
                self.doc
                    .project()
                    .racks
                    .iter()
                    .map(|r| r.name.as_str())
                    .chain(std::iter::once("Master")),
            );
            edits.push(Edit::CreateRack {
                rack: Rack::voice(rack_id, rack_name, voice_patch),
            });
        }
        edits.extend([
            Edit::PutLane {
                lane: Lane {
                    id: lane_id,
                    name: name.clone(),
                    rack: rack_id,
                    voice,
                    launch: Vec::new(),
                    placements: Vec::new(),
                },
            },
            Edit::PutPlacement {
                lane: lane_id,
                placement: Placement {
                    id: placement_id,
                    node: node_id,
                    start_step,
                    length_steps: duration_steps,
                    phase,
                    offset_steps: 0,
                    context: ContextMode::Follow,
                    voice: VoiceSlots::default(),
                    exceptions: Vec::new(),
                },
            },
        ]);
        // A lane on a Voice Rack that other lanes play goes directly below the last of them.
        let project = self.doc.project();
        if let Some(last) = project
            .lanes
            .iter()
            .rposition(|other| project.lane_plays(other, rack_id))
        {
            edits.push(Edit::ReorderLane {
                lane: lane_id,
                target_index: last + 1,
            });
        }
        let out = self.commit(
            edits,
            format!("Created lane {name} · one transaction · Space plays"),
        )?;
        self.show_workspace(Workspace::Arrange);
        self.select_placement(placement_id)?;
        Ok(out)
    }

    /// The node `site` reads, and a human-readable label for the reader.
    pub(crate) fn chain_site_reads(&self, site: ChainSite) -> Result<(Id, String)> {
        let project = self.doc.project();
        match site {
            ChainSite::Placement(id) => {
                for lane in &project.lanes {
                    if let Some(pl) = lane.placements.iter().find(|p| p.id == id) {
                        return Ok((pl.node, lane.name.clone()));
                    }
                }
                for section in &project.sections {
                    if let Some(item) = section.items.iter().find(|i| i.id() == id) {
                        let pl = item.as_play().context("Silence block has no chain")?;
                        let lane_name = project
                            .lane(item.lane())
                            .map_or("Lane", |l| l.name.as_str());
                        return Ok((pl.node, format!("{} · {lane_name}", section.name)));
                    }
                }
                for instance in &project.instances {
                    if let Some(item) = instance.overrides.iter().find(|i| i.id() == id) {
                        let pl = item.as_play().context("Silence block has no chain")?;
                        let sec_name = project
                            .section(instance.section)
                            .map_or("Section", |s| s.name.as_str());
                        let lane_name = project
                            .lane(item.lane())
                            .map_or("Lane", |l| l.name.as_str());
                        return Ok((pl.node, format!("{sec_name} · {lane_name}")));
                    }
                }
                bail!("Placement missing")
            }
            ChainSite::Node(id) => {
                let node = project.node(id).context("Node missing")?;
                let input = node.body.main_source().with_context(|| {
                    format!("'{}' is a source node with no input", node.display_name())
                })?;
                Ok((input, node.display_name()))
            }
            ChainSite::Launch { lane, slot } => {
                let lane_obj = project.lane(lane).context("Lane missing")?;
                let entry = lane_obj.launch.get(slot).with_context(|| {
                    format!("Launch slot {} missing on '{}'", slot + 1, lane_obj.name)
                })?;
                Ok((entry.node, format!("{} slot {}", lane_obj.name, slot + 1)))
            }
        }
    }

    /// The edit that redirects `site` to read `node`.
    pub(crate) fn chain_site_edit(&self, site: ChainSite, node: Id) -> Result<Edit> {
        let project = self.doc.project();
        match site {
            ChainSite::Placement(id) => {
                for lane in &project.lanes {
                    if let Some(pl) = lane.placements.iter().find(|p| p.id == id) {
                        let mut updated = pl.clone();
                        updated.node = node;
                        return Ok(Edit::PutPlacement {
                            lane: lane.id,
                            placement: updated,
                        });
                    }
                }
                for section in &project.sections {
                    if section.items.iter().any(|i| i.id() == id) {
                        let mut updated = section.clone();
                        let item = updated
                            .items
                            .iter_mut()
                            .find(|i| i.id() == id)
                            .context("Placement missing")?;
                        let pl = item.as_play_mut().context("Silence block has no chain")?;
                        pl.node = node;
                        return Ok(Edit::PutSection { section: updated });
                    }
                }
                for instance in &project.instances {
                    if instance.overrides.iter().any(|i| i.id() == id) {
                        let mut updated = instance.clone();
                        let item = updated
                            .overrides
                            .iter_mut()
                            .find(|i| i.id() == id)
                            .context("Placement missing")?;
                        let pl = item.as_play_mut().context("Silence block has no chain")?;
                        pl.node = node;
                        return Ok(Edit::PutInstance { instance: updated });
                    }
                }
                bail!("Placement missing")
            }
            ChainSite::Node(id) => {
                let reader = project.node(id).context("Node missing")?.clone();
                let body = reader
                    .body
                    .with_main_source(node)
                    .context("A source node has no input")?;
                Ok(Edit::PutNode {
                    node: Node { body, ..reader },
                })
            }
            ChainSite::Launch { lane, slot } => {
                let mut updated = project.lane(lane).context("Lane missing")?.clone();
                let entry = updated.launch.get_mut(slot).with_context(|| {
                    format!("Launch slot {} missing on '{}'", slot + 1, updated.name)
                })?;
                entry.node = node;
                Ok(Edit::PutLane { lane: updated })
            }
        }
    }

    /// Keep the detail deck's cursor on the chain row for `node` after the chain changed.
    pub(crate) fn focus_chain_row(&mut self, node: Id) {
        if let Some(row) = self
            .control_descriptors()
            .iter()
            .position(|c| matches!(c.target, ControlTarget::Chain { node: n, .. } if n == node))
        {
            self.control_cursor = row;
        }
    }

    /// Keep the Composition Graph's cursor on `target` after a chain change alters columns.
    pub(crate) fn focus_composition_target(&mut self, target: crate::view::CompositionTarget) {
        for (col, rows) in self.composition_columns().iter().enumerate() {
            if let Some(row) = rows.iter().position(|&t| t == target) {
                self.view_state.composition_col = col;
                self.view_state.composition_row = row;
                return;
            }
        }
    }

    pub(super) fn apply_wrap(
        &mut self,
        site: ChainSite,
        transform: TransformOp,
        side: Vec<Id>,
        name: Option<String>,
    ) -> Result<Outcome> {
        let (input, reader) = self.chain_site_reads(site)?;
        let validated_name = match name {
            Some(raw) if !raw.trim().is_empty() => {
                let clean = crate::drafts::form::validate_printable_name("Node", &raw, 120)?;
                ensure!(
                    !self
                        .doc
                        .project()
                        .nodes
                        .iter()
                        .any(|n| n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                    "Node '{clean}' already exists"
                );
                Some(clean)
            }
            _ => None,
        };
        let body = NodeBody::Apply {
            op: transform,
            bypassed: false,
            main: input,
            side,
        };
        let id = self.doc.fresh_ids(1)?[0];
        let display = validated_name.clone().unwrap_or_else(|| body.summary());
        let label = format!("{reader} now plays {display}");
        let redirect = self.chain_site_edit(site, id)?;
        let out = self.commit(
            vec![
                Edit::PutNode {
                    node: Node {
                        id,
                        name: validated_name,
                        body,
                    },
                },
                redirect,
            ],
            label,
        )?;
        if matches!(site, ChainSite::Placement(_) | ChainSite::Launch { .. }) {
            self.selected_node = Some(id);
        }
        self.sync_view();
        self.focus_chain_row(id);
        if self.graph_focused() && self.view_state.graph_mode == GraphMode::Composition {
            self.focus_composition_target(crate::view::CompositionTarget::Node(id));
        }
        Ok(out)
    }

    pub(super) fn apply_unwrap(&mut self, site: ChainSite, stage: Id) -> Result<Outcome> {
        let prev_comp_target = (self.graph_focused()
            && self.view_state.graph_mode == GraphMode::Composition)
            .then(|| self.selected_composition_target())
            .flatten();
        let (top, reader_name) = self.chain_site_reads(site)?;
        let project = self.doc.project();
        let chain = project.chain(top);
        let pos = chain
            .iter()
            .position(|&id| id == stage)
            .with_context(|| format!("Node #{stage} is not in {reader_name}'s chain"))?;
        let transform = project.node(stage).context("Node missing")?.clone();
        let input = transform.body.main_source().with_context(|| {
            format!(
                "'{}' is the source, not a transform; rebind {reader_name} to change it",
                transform.display_name()
            )
        })?;
        let (before, after) = (project.node_type(input)?, project.node_type(stage)?);
        ensure!(
            before == after,
            "'{}' turns {} into {}, so {reader_name} cannot read its input directly",
            transform.display_name(),
            crate::node_type_label(before).to_lowercase(),
            crate::node_type_label(after).to_lowercase()
        );
        let consumer_site = if pos + 1 < chain.len() {
            ChainSite::Node(chain[pos + 1])
        } else {
            site
        };
        let redirect = self.chain_site_edit(consumer_site, input)?;
        let mut remaining = project.clone();
        remaining.apply(redirect.clone())?;
        let still_read = !remaining.consumers(stage).is_empty();
        let stage_label = transform.display_name();
        let label = if still_read {
            format!("{reader_name} no longer plays {stage_label} (still used elsewhere)")
        } else if transform.is_named() {
            format!("{reader_name} no longer plays {stage_label} (kept unused in Bank)")
        } else {
            format!("Removed {stage_label} from {reader_name}")
        };
        // Unnamed stages with 0 remaining pointers are collected automatically by transaction GC;
        // named stages remain unused in the Bank per spec §3.1.
        let out = self.commit(vec![redirect], label)?;
        if self.selected_node == Some(stage) {
            self.selected_node = Some(input);
        }
        self.sync_view();
        self.focus_chain_row(input);
        if let Some(prev) = prev_comp_target {
            let next = match prev {
                crate::view::CompositionTarget::Node(n) if n == stage => {
                    crate::view::CompositionTarget::Node(input)
                }
                other => other,
            };
            self.focus_composition_target(next);
        }
        Ok(out)
    }

    pub(super) fn apply_reorder_chain(
        &mut self,
        site: ChainSite,
        stage: Id,
        direction: i32,
    ) -> Result<Outcome> {
        if direction == 0 {
            return Ok(Outcome::default());
        }
        let (top, reader_name) = self.chain_site_reads(site)?;
        let project = self.doc.project();
        let chain = project.chain(top);
        ensure!(
            chain.len() >= 3,
            "Chain for '{reader_name}' needs at least two transforms to reorder"
        );
        let index = chain
            .iter()
            .position(|&id| id == stage)
            .with_context(|| format!("Node #{stage} is not in '{reader_name}'s chain"))?;
        ensure!(
            index > 0,
            "Cannot reorder the source node at the start of a chain"
        );
        let other_idx = if direction < 0 {
            ensure!(index >= 2, "Transform is already first in the chain");
            index - 1
        } else {
            ensure!(
                index + 1 < chain.len(),
                "Transform is already last in the chain"
            );
            index + 1
        };
        let lo = index.min(other_idx);
        let hi = lo + 1;
        let input_id = chain[lo - 1];
        let first_id = chain[lo];
        let second_id = chain[hi];
        let moved_id = chain[index];
        let consumer_site = if hi + 1 < chain.len() {
            ChainSite::Node(chain[hi + 1])
        } else {
            site
        };
        let first = project.node(first_id).context("Node missing")?.clone();
        let second = project.node(second_id).context("Node missing")?.clone();
        let first_readers = project.consumers(first_id).len();
        ensure!(
            first_readers <= 1,
            "Cannot reorder '{}': it is shared by {first_readers} readers",
            first.display_name()
        );
        let second_readers = project.consumers(second_id).len();
        ensure!(
            second_readers <= 1,
            "Cannot reorder '{}': it is shared by {second_readers} readers",
            second.display_name()
        );
        ensure!(
            second
                .body
                .sources()
                .iter()
                .filter(|&&s| s == first_id)
                .count()
                == 1,
            "Cannot reorder '{}': '{}' also reads it as a side input",
            first.display_name(),
            second.display_name()
        );
        let second_body = second.body.with_main_source(input_id).with_context(|| {
            format!("'{}' is a source node with no input", second.display_name())
        })?;
        let first_body = first.body.with_main_source(second_id).with_context(|| {
            format!("'{}' is a source node with no input", first.display_name())
        })?;
        let consumer_edit = self.chain_site_edit(consumer_site, first_id)?;
        let edits = vec![
            Edit::PutNode {
                node: Node {
                    body: second_body,
                    ..second.clone()
                },
            },
            Edit::PutNode {
                node: Node {
                    body: first_body,
                    ..first.clone()
                },
            },
            consumer_edit,
        ];
        let mut probe = project.clone();
        if let Err(err) = probe.apply_transaction_validated(&edits) {
            bail!(
                "Cannot reorder '{}' and '{}': incompatible types ({err:#})",
                first.display_name(),
                second.display_name()
            );
        }
        let label = format!(
            "Reordered '{}' and '{}' in {reader_name}",
            first.display_name(),
            second.display_name()
        );
        let out = self.commit(edits, label)?;
        if matches!(
            consumer_site,
            ChainSite::Placement(_) | ChainSite::Launch { .. }
        ) && self.selected_node == Some(second_id)
        {
            self.selected_node = Some(first_id);
        }
        self.sync_view();
        self.focus_chain_row(moved_id);
        Ok(out)
    }

    pub(super) fn apply_extract_rhythm(
        &mut self,
        source: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} rhythm"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let extracted =
            self.doc
                .project()
                .extract_rhythm(source, id, Some(resolved_name.clone()))?;
        let label =
            format!("Extracted rhythm '{resolved_name}' from '{source_name}' · Cmd/Ctrl+Z undoes");
        let out = self.commit(vec![Edit::PutNode { node: extracted }], label)?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_extract_contour(
        &mut self,
        source: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} contour"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let extracted =
            self.doc
                .project()
                .extract_contour(source, id, Some(resolved_name.clone()))?;
        let label =
            format!("Extracted contour '{resolved_name}' from '{source_name}' · Cmd/Ctrl+Z undoes");
        let out = self.commit(vec![Edit::PutNode { node: extracted }], label)?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_fork_node(&mut self, source: Id, name: Option<String>) -> Result<Outcome> {
        let project = self.doc.project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} fork"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::ForkNode {
                source,
                id,
                name: Some(resolved_name),
            }],
            "Forked definition; referenced inputs remain shared".into(),
        )?;
        self.select_node(id)?;
        Ok(out)
    }

    pub(super) fn apply_freeze_node(
        &mut self,
        source: Id,
        name: Option<String>,
        start: i64,
        length: usize,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} frozen"))?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::FreezeNode {
                source,
                id,
                name: Some(resolved_name),
                start,
                length,
            }],
            "Froze finite range; generating dependencies removed".into(),
        )?;
        self.select_node(id)?;
        Ok(out)
    }

    /// The edit that makes the song long enough to hold `end_step`, if it is not already.
    pub(crate) fn grow_song_to(&self, end_step: u32) -> Vec<Edit> {
        let bars = self
            .doc
            .project()
            .bar_map()
            .bars_covering(u64::from(end_step));
        if bars > self.doc.project().bars {
            vec![Edit::SetBars { bars }]
        } else {
            Vec::new()
        }
    }

    pub(super) fn apply_create_section(
        &mut self,
        name: String,
        start_step: u32,
        length_steps: u32,
    ) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Section", &name, 120)?;
        ensure!(
            !self
                .doc
                .project()
                .sections
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&clean)),
            "Section '{clean}' exists"
        );
        let ids = self.doc.fresh_ids(2)?;
        let label = format!("Created section {clean} and placed it");
        let mut edits = self.grow_song_to(start_step.saturating_add(length_steps));
        edits.push(Edit::PutSection {
            section: Section::new(ids[0], clean, length_steps),
        });
        edits.push(Edit::PutInstance {
            instance: SectionInstance::new(ids[1], ids[0], start_step),
        });
        self.commit(edits, label)
    }

    pub(super) fn apply_place_section(
        &mut self,
        section_id: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let id = self.doc.fresh_ids(1)?[0];
        let instance = SectionInstance::new(id, section.id, start_step);
        let label = format!(
            "Placed {} at bar {}",
            section.name,
            self.doc
                .project()
                .bar_map()
                .bar_at_step(u64::from(start_step))
                .bar
                + 1
        );
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance });
        let out = self.commit(edits, label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_unplace_section(&mut self, instance_id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?;
        let name = section.name.clone();
        let left = project.instances_of(section.id).len().saturating_sub(1);
        let has_local = !instance.overrides.is_empty()
            || !instance.conductor.is_empty()
            || !instance.values.is_empty();
        let label = format!(
            "Took {name} off bar {} · {left} left{}",
            project
                .bar_map()
                .bar_at_step(u64::from(instance.start_step))
                .bar
                + 1,
            if has_local {
                " · what it played of its own went with it · Cmd/Ctrl+Z undoes"
            } else {
                ""
            }
        );
        let out = self.commit(vec![Edit::RemoveInstance { id: instance_id }], label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_move_section_instance(
        &mut self,
        instance_id: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?
            .clone();
        let moved = SectionInstance {
            start_step,
            ..instance
        };
        let label = format!(
            "Moved {} to bar {}",
            section.name,
            project.bar_map().bar_at_step(u64::from(start_step)).bar + 1
        );
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance: moved });
        let out = self.commit(edits, label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    fn commit_section_update(&mut self, section: Section, label: String) -> Result<Outcome> {
        self.commit_section_update_coalesced(section, label, None)
    }

    fn commit_section_update_coalesced(
        &mut self,
        section: Section,
        label: String,
        coalesce: Option<(document::CoalesceKey, bool)>,
    ) -> Result<Outcome> {
        let last_end = self
            .doc
            .project()
            .instances_of(section.id)
            .last()
            .map_or(0, |instance| {
                instance.start_step.saturating_add(section.length_steps)
            });
        let mut edits = self.grow_song_to(last_end);
        edits.push(Edit::PutSection { section });
        match coalesce {
            Some((key, merge)) => self.commit_coalesced(edits, label, key, merge),
            None => self.commit(edits, label),
        }
    }

    pub(super) fn apply_rename_section(&mut self, section_id: Id, name: String) -> Result<Outcome> {
        let trimmed = crate::drafts::form::validate_printable_name("Section", &name, 120)?;
        ensure!(
            !self
                .doc
                .project()
                .sections
                .iter()
                .any(|s| s.id != section_id && s.name.eq_ignore_ascii_case(&trimmed)),
            "Section '{trimmed}' exists"
        );
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let old = section.name.clone();
        section.name = trimmed.clone();
        self.commit_section_update(section, format!("Renamed section {old} → {trimmed}"))
    }

    pub(super) fn apply_resize_section(
        &mut self,
        section_id: Id,
        length_steps: u32,
    ) -> Result<Outcome> {
        self.apply_resize_section_with_coalesce(section_id, length_steps, None)
    }

    pub(crate) fn apply_resize_section_with_coalesce(
        &mut self,
        section_id: Id,
        length_steps: u32,
        coalesce: Option<bool>,
    ) -> Result<Outcome> {
        ensure!(length_steps > 0, "Section length must be at least 1 bar");
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let sec_spb = section
            .conductor
            .time_signature
            .unwrap_or(self.doc.project().time_signature)
            .steps_per_bar() as u32;
        section.length_steps = length_steps;
        let label = format!(
            "Resized {} → {} bars",
            section.name,
            length_steps.div_ceil(sec_spb)
        );
        let out = self.commit_section_update_coalesced(
            section,
            label,
            coalesce.map(|merge| (document::CoalesceKey::SectionLength(section_id), merge)),
        )?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_set_section_key(
        &mut self,
        section_id: Id,
        key: Option<cadence_core::material::Key>,
    ) -> Result<Outcome> {
        self.apply_set_section_key_with_coalesce(section_id, key, None)
    }

    pub(crate) fn apply_set_section_key_with_coalesce(
        &mut self,
        section_id: Id,
        key: Option<cadence_core::material::Key>,
        coalesce: Option<bool>,
    ) -> Result<Outcome> {
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.key = key;
        let label = match &section.conductor.key {
            Some(k) => format!(
                "{} key → {} {}",
                section.name,
                cadence_core::music::note_name(k.root_midi),
                cadence_core::music::scale_label(&k.scale)
            ),
            None => format!("{} key → Song", section.name),
        };
        self.commit_section_update_coalesced(
            section,
            label,
            coalesce.map(|merge| (document::CoalesceKey::SectionKey(section_id), merge)),
        )
    }

    pub(super) fn apply_set_section_harmony(
        &mut self,
        section_id: Id,
        harmony: Option<Id>,
    ) -> Result<Outcome> {
        if let Some(nid) = harmony {
            ensure!(self.node(nid).is_some(), "Node missing");
        }
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.harmony = harmony;
        let label = match harmony.and_then(|nid| self.node(nid)) {
            Some(node) => format!("{} harmony → {}", section.name, node.display_name()),
            None => format!("{} harmony → Song", section.name),
        };
        self.commit_section_update(section, label)
    }

    pub(super) fn apply_set_section_tempo(
        &mut self,
        section_id: Id,
        bpm: Option<f64>,
    ) -> Result<Outcome> {
        if let Some(v) = bpm {
            ensure!(v.is_finite(), "Section tempo must be finite");
            ConductorSlotParam::Tempo.validate_native(v as f32)?;
        }
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.tempo = bpm;
        let label = match bpm {
            Some(v) => format!("{} tempo → {v:.1} BPM", section.name),
            None => format!("{} tempo → Song", section.name),
        };
        self.commit_section_update(section, label)
    }

    pub(super) fn apply_set_section_time_signature(
        &mut self,
        section_id: Id,
        time_signature: Option<cadence_core::music::TimeSignature>,
    ) -> Result<Outcome> {
        self.apply_set_section_time_signature_coalesced(section_id, time_signature, false)
    }

    pub(crate) fn apply_set_section_time_signature_coalesced(
        &mut self,
        section_id: Id,
        time_signature: Option<cadence_core::music::TimeSignature>,
        coalesce: bool,
    ) -> Result<Outcome> {
        if let Some(ts) = time_signature {
            ts.validate()?;
        }
        let project = self.doc.project();
        let mut section = project
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.conductor.time_signature = time_signature;
        let label = match time_signature {
            Some(ts) => format!("{} meter → {ts}", section.name),
            None => format!("{} meter → Song", section.name),
        };
        let mut candidate = project.clone();
        if let Some(s) = candidate.sections.iter_mut().find(|s| s.id == section.id) {
            s.conductor.time_signature = time_signature;
        }
        let min_steps = candidate.minimum_occupied_steps();
        let candidate_map = candidate.bar_map();
        let needed_bars = candidate_map
            .bars_covering(min_steps)
            .max(candidate.bars)
            .min(cadence_core::material::MAX_BARS);
        let mut edits = vec![Edit::PutSection { section }];
        if needed_bars > project.bars {
            edits.push(Edit::SetBars { bars: needed_bars });
        }
        self.commit_coalesced(
            edits,
            label,
            document::CoalesceKey::SectionTimeSignature(section_id),
            coalesce,
        )
    }

    pub(super) fn apply_set_section_feel(
        &mut self,
        section_id: Id,
        amount: Option<f32>,
    ) -> Result<Outcome> {
        if let Some(v) = amount {
            ConductorSlotParam::Feel.validate_native(v)?;
        }
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        // Preserve `Some(0.0)` explicitly: a section can override a swung Song to straight.
        section.conductor.feel = amount;
        let label = match amount {
            Some(v) if v <= 0.0 => format!("{} feel → Straight", section.name),
            Some(v) => format!("{} feel → {:.0}%", section.name, v * 100.0),
            None => format!("{} feel → Song", section.name),
        };
        self.commit_section_update(section, label)
    }

    pub(super) fn apply_set_section_value(
        &mut self,
        section_id: Id,
        address: ParamRef,
        value: Option<f32>,
    ) -> Result<Outcome> {
        self.apply_set_section_value_with_coalesce(section_id, address, value, None)
    }

    pub(crate) fn apply_set_section_value_with_coalesce(
        &mut self,
        section_id: Id,
        address: ParamRef,
        value: Option<f32>,
        coalesce: Option<bool>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let sec_name = project
            .section(section_id)
            .context("Section missing")?
            .name
            .clone();
        project.validate_address(address)?;
        let param_label = self.param_label(address);
        let label = match value {
            Some(v) => format!("{sec_name} · {param_label} → {v:.3}"),
            None => format!("Cleared {sec_name} · {param_label}"),
        };
        let edits = vec![Edit::SetSectionValue {
            section: section_id,
            address,
            value,
        }];
        match coalesce {
            Some(merge) => self.commit_coalesced(
                edits,
                label,
                document::CoalesceKey::SectionValue {
                    section: section_id,
                    address,
                },
                merge,
            ),
            None => self.commit(edits, label),
        }
    }

    pub(super) fn apply_set_instance_conductor(
        &mut self,
        instance_id: Id,
        conductor: ConductorSlots,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        validate_conductor_slots(project, &conductor)?;
        let mut instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let sec_name = project
            .section(instance.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        instance.conductor = conductor;
        self.commit(
            vec![Edit::PutInstance { instance }],
            format!("Updated conductor overrides on {sec_name}"),
        )
    }

    pub(super) fn apply_set_instance_value(
        &mut self,
        instance_id: Id,
        address: ParamRef,
        value: Option<f32>,
    ) -> Result<Outcome> {
        self.apply_set_instance_value_with_coalesce(instance_id, address, value, None)
    }

    pub(crate) fn apply_set_instance_value_with_coalesce(
        &mut self,
        instance_id: Id,
        address: ParamRef,
        value: Option<f32>,
        coalesce: Option<bool>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?;
        let sec_name = project
            .section(instance.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        project.validate_address(address)?;
        let param_label = self.param_label(address);
        let label = match value {
            Some(v) => format!("This {sec_name} · {param_label} → {v:.3}"),
            None => format!("Cleared this {sec_name} · {param_label}"),
        };
        let edits = vec![Edit::SetInstanceValue {
            instance: instance_id,
            address,
            value,
        }];
        match coalesce {
            Some(merge) => self.commit_coalesced(
                edits,
                label,
                document::CoalesceKey::InstanceValue {
                    instance: instance_id,
                    address,
                },
                merge,
            ),
            None => self.commit(edits, label),
        }
    }

    pub(super) fn apply_set_section_node_override(
        &mut self,
        section_id: Id,
        target: Id,
        replacement: Option<Id>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let sec_name = project
            .section(section_id)
            .context("Section missing")?
            .name
            .clone();
        let target_name = project
            .node(target)
            .context("Target node missing")?
            .display_name();
        let label = match replacement {
            Some(rep) => {
                let rep_name = project
                    .node(rep)
                    .context("Replacement node missing")?
                    .display_name();
                format!("{sec_name} · {target_name} → {rep_name}")
            }
            None => format!("Cleared {sec_name} · {target_name} override"),
        };
        self.commit(
            vec![Edit::SetSectionNodeOverride {
                section: section_id,
                target,
                replacement,
            }],
            label,
        )
    }

    pub(super) fn apply_set_instance_node_override(
        &mut self,
        instance_id: Id,
        target: Id,
        replacement: Option<Id>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?;
        let sec_name = project
            .section(instance.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        let target_name = project
            .node(target)
            .context("Target node missing")?
            .display_name();
        let label = match replacement {
            Some(rep) => {
                let rep_name = project
                    .node(rep)
                    .context("Replacement node missing")?
                    .display_name();
                format!("This {sec_name} · {target_name} → {rep_name}")
            }
            None => format!("Cleared this {sec_name} · {target_name} override"),
        };
        self.commit(
            vec![Edit::SetInstanceNodeOverride {
                instance: instance_id,
                target,
                replacement,
            }],
            label,
        )
    }

    pub(super) fn apply_loop_section(&mut self, section_id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .name
            .clone();
        let placed = self
            .next_instance_of(section_id)
            .with_context(|| format!("Section '{name}' is not placed on the song"))?;
        self.activate_loop(placed.region())
    }

    pub(super) fn apply_open_local_scope(&mut self, placement: Option<Id>) -> Result<Outcome> {
        let id = placement
            .or(self.selected_placement)
            .context("Select a placement")?;
        ensure!(self.placement(id).is_some(), "Placement missing");
        self.push_back();
        self.set_placement_context(id)?;
        self.show_workspace(Workspace::Pattern);
        self.scope = EditScope::Placement(id);
        self.cursor = 0;
        self.clamp_note_voice();
        self.status = "Placement-relative exceptions · shared sources remain linked".into();
        Ok(Outcome::default())
    }

    pub(super) fn apply_silence_lane(
        &mut self,
        lane: Id,
        start_step: u32,
        length_steps: u32,
        section: Option<Id>,
        instance: Option<Id>,
    ) -> Result<Outcome> {
        let lane_obj = self.lane(lane).context("Lane missing")?.clone();
        ensure!(length_steps > 0, "Silence length must be at least 1 step");
        ensure!(
            !(section.is_some() && instance.is_some()),
            "Specify either section or instance, not both"
        );
        let end_step = start_step
            .checked_add(length_steps)
            .context("Silence range overflow")?;
        ensure!(
            end_step
                <= (cadence_core::material::MAX_BARS * cadence_core::material::MAX_STEPS_PER_BAR)
                    as u32,
            "Silence range exceeds arrangement bounds"
        );
        let mut next_id = self.doc.fresh_ids(1)?[0];
        let project = self.doc.project();

        let toggle_or_insert =
            |items: &mut Vec<cadence_core::material::Item>, rel_start: i32, next_id: &mut Id| {
                if let Some(pos) = items.iter().position(|item| {
                    matches!(
                        item,
                        cadence_core::material::Item::Silence {
                            lane: l,
                            start_step: s,
                            length_steps: len,
                            ..
                        } if *l == lane && *s == rel_start && *len == length_steps
                    )
                }) {
                    items.remove(pos);
                    return false;
                }
                crate::sections::clear_item_range(
                    items,
                    lane,
                    rel_start,
                    rel_start + length_steps as i32,
                    next_id,
                );
                let id = *next_id;
                *next_id += 1;
                items.push(cadence_core::material::Item::Silence {
                    id,
                    lane,
                    start_step: rel_start,
                    length_steps,
                });
                true
            };

        let (edit, label) = if let Some(inst_id) = instance {
            let mut inst = project
                .instances
                .iter()
                .find(|i| i.id == inst_id)
                .context("Section instance missing")?
                .clone();
            let sec_name = project
                .section(inst.section)
                .context("Section missing")?
                .name
                .clone();
            let rel_start = start_step as i32 - inst.start_step as i32;
            let added = toggle_or_insert(&mut inst.overrides, rel_start, &mut next_id);
            let label = if added {
                format!(
                    "Silenced {} in this {sec_name} · Cmd/Ctrl+Z undoes",
                    lane_obj.name
                )
            } else {
                format!(
                    "Removed silence on {} in this {sec_name} · Cmd/Ctrl+Z undoes",
                    lane_obj.name
                )
            };
            (Edit::PutInstance { instance: inst }, label)
        } else if let Some(sec_id) = section {
            let mut sec = project.section(sec_id).context("Section missing")?.clone();
            let origin = project
                .instances_of(sec_id)
                .into_iter()
                .find(|i| (i.start_step..i.start_step + sec.length_steps).contains(&start_step))
                .or_else(|| project.instances_of(sec_id).into_iter().next())
                .map_or(0u32, |i| i.start_step);
            let rel_start = start_step as i32 - origin as i32;
            let added = toggle_or_insert(&mut sec.items, rel_start, &mut next_id);
            let sec_name = sec.name.clone();
            let label = if added {
                format!(
                    "Silenced {} in every {sec_name} · Cmd/Ctrl+Z undoes",
                    lane_obj.name
                )
            } else {
                format!(
                    "Removed silence on {} in every {sec_name} · Cmd/Ctrl+Z undoes",
                    lane_obj.name
                )
            };
            (Edit::PutSection { section: sec }, label)
        } else if let Some((inst_ref, sec_ref)) = project
            .sheets()
            .at(lane, u64::from(start_step))
            .and_then(|played| played.instance)
            .and_then(|at| {
                let inst = project.instances.iter().find(|i| i.id == at.id)?;
                let sec = project.section(inst.section)?;
                Some((inst, sec))
            })
            .or_else(|| project.instance_at(u64::from(start_step)))
        {
            let rel_start = start_step as i32 - inst_ref.start_step as i32;
            let matches_silence = |item: &cadence_core::material::Item| {
                matches!(
                    item,
                    cadence_core::material::Item::Silence {
                        lane: l,
                        start_step: s,
                        length_steps: len,
                        ..
                    } if *l == lane && *s == rel_start && *len == length_steps
                )
            };
            if inst_ref.overrides.iter().any(matches_silence) {
                let mut inst = inst_ref.clone();
                inst.overrides.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in this {} · Cmd/Ctrl+Z undoes",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutInstance { instance: inst }, label)
            } else if sec_ref.items.iter().any(matches_silence) {
                let mut sec = sec_ref.clone();
                sec.items.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in every {} · Cmd/Ctrl+Z undoes",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutSection { section: sec }, label)
            } else {
                let mut inst = inst_ref.clone();
                toggle_or_insert(&mut inst.overrides, rel_start, &mut next_id);
                let label = format!(
                    "Silenced {} in this {} · Cmd/Ctrl+Z undoes",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutInstance { instance: inst }, label)
            }
        } else {
            let mut placements = lane_obj.placements.clone();
            crate::overrides::clear_placement_range(
                &mut placements,
                start_step,
                end_step,
                &mut next_id,
            );
            let bar = project.bar_map().bar_at_step(u64::from(start_step)).bar + 1;
            ensure!(
                placements != lane_obj.placements,
                "No section or song placement covers '{}' at bar {}",
                lane_obj.name,
                bar
            );
            let label = format!(
                "Silenced {} at bar {bar} · Cmd/Ctrl+Z undoes",
                lane_obj.name
            );
            (
                Edit::PutLane {
                    lane: Lane {
                        placements,
                        ..lane_obj
                    },
                },
                label,
            )
        };

        let out = self.commit(vec![edit], label)?;
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_update_placement(&mut self, spec: UpdatePlacementSpec) -> Result<Outcome> {
        let UpdatePlacementSpec {
            placement: placement_id,
            node,
            start_step,
            length_steps,
            phase,
            offset_steps,
            context,
            voice,
        } = spec;
        let block = self.block(placement_id).context("Placement missing")?;
        let has_props = start_step.is_some()
            || length_steps.is_some()
            || node.is_some()
            || context.is_some()
            || voice.is_some();
        let has_clock = phase.is_some() || offset_steps.is_some();
        if !has_props && !has_clock {
            return Ok(Outcome::default());
        }
        let edit = match &block.kind {
            cadence_core::material::BlockKind::Silence {
                id,
                start_step: cur_start,
                length_steps: cur_len,
            } => {
                ensure!(
                    node.is_none() && context.is_none() && voice.is_none() && !has_clock,
                    "Silence blocks only support start_step and length_steps updates"
                );
                let next_start = start_step.unwrap_or(*cur_start);
                let next_len = length_steps.unwrap_or(*cur_len);
                self.doc
                    .project()
                    .put_silence(block.home, *id, block.lane, next_start, next_len)
                    .context("The section this silence block belongs to is gone")?
            }
            cadence_core::material::BlockKind::Play {
                placement,
                phase: cur_phase,
                offset_steps: cur_offset,
            } => {
                let next_phase = phase.unwrap_or(*cur_phase);
                let next_offset = offset_steps.unwrap_or(*cur_offset);
                if !has_props {
                    self.put_placement_clock(placement_id, next_phase, next_offset)?
                } else {
                    let mut p = placement.clone();
                    if let Some(s) = start_step {
                        p.start_step = s;
                    }
                    if let Some(len) = length_steps {
                        p.length_steps = len;
                    }
                    if let Some(nid) = node {
                        ensure!(self.node(nid).is_some(), "Node missing");
                        p.node = nid;
                    }
                    if let Some(ctx) = context {
                        p.context = ctx;
                    }
                    if let Some(v) = voice {
                        validate_voice_slots(&v)?;
                        p.voice = v;
                    }
                    let mut edit = self.put_placement(block.lane, p)?;
                    if has_clock {
                        ensure!(
                            block.home.phases().contains(&next_phase),
                            "A placement on the song reads the song's clock or restarts · phase is song or restart"
                        );
                        match &mut edit {
                            Edit::PutPlacement { placement, .. } => {
                                placement.phase = next_phase;
                                placement.offset_steps = next_offset;
                            }
                            Edit::PutSection { section } => {
                                if let Some(item) =
                                    section.items.iter_mut().find(|i| i.id() == placement_id)
                                {
                                    if let Some(pl) = item.as_play_mut() {
                                        pl.phase = next_phase;
                                        pl.offset_steps = next_offset;
                                    }
                                }
                            }
                            Edit::PutInstance { instance } => {
                                if let Some(item) = instance
                                    .overrides
                                    .iter_mut()
                                    .find(|i| i.id() == placement_id)
                                {
                                    if let Some(pl) = item.as_play_mut() {
                                        pl.phase = next_phase;
                                        pl.offset_steps = next_offset;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    edit
                }
            }
        };
        let label = match &block.kind {
            cadence_core::material::BlockKind::Play { placement, .. } => {
                format!(
                    "Updated {}",
                    self.block_name(block.home, node.unwrap_or(placement.node))
                )
            }
            cadence_core::material::BlockKind::Silence { .. } => {
                format!("Updated {}", self.block_label(&block))
            }
        };
        self.commit(vec![edit], label)
    }

    pub(super) fn apply_add_modulation(
        &mut self,
        name: String,
        target: ParamRef,
        node: Id,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        self.commit(
            vec![Edit::PutModulation {
                modulation: Modulation {
                    id,
                    name,
                    target,
                    node,
                },
            }],
            "Created retained control relationship".into(),
        )
    }

    pub(super) fn apply_add_duck(
        &mut self,
        name: String,
        source_lane: Id,
        target: RackRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        self.commit(
            vec![Edit::PutDuck {
                duck: Duck {
                    id,
                    name,
                    source_lane,
                    target,
                    depth,
                    recovery_ms,
                },
            }],
            "Created duck; Rack out gain remains independent".into(),
        )
    }

    pub(super) fn apply_rename_lane(&mut self, lane: Id, name: String) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Lane", &name, 120)?;
        let project = self.doc.project();
        let mut target = project.lane(lane).context("Lane missing")?.clone();
        ensure!(
            !project
                .lanes
                .iter()
                .any(|l| l.id != lane && l.name.eq_ignore_ascii_case(&clean)),
            "Lane '{clean}' already exists"
        );
        let old_name = target.name.clone();
        target.name = clean.clone();

        let mut edits = vec![Edit::PutLane {
            lane: target.clone(),
        }];

        // When a lane owns a dedicated single-lane Voice Rack still carrying its auto-generated
        // default name (`"Track 1 Synth"` / `"Track 1"`), rename it in sync in the same atomic
        // commit so Rack, Mixer, and Arrange stay coherent.
        let single_lane_owner = project
            .lanes
            .iter()
            .filter(|l| l.rack == target.rack)
            .count()
            == 1;
        if single_lane_owner {
            if let Some(rack) = project.voice_rack(target.rack) {
                let default_synth_name = format!("{old_name} Synth");
                let synced_rack_name = if rack.name.eq_ignore_ascii_case(&default_synth_name) {
                    Some(format!("{clean} Synth"))
                } else if rack.name.eq_ignore_ascii_case(&old_name) {
                    Some(clean.clone())
                } else {
                    None
                };
                if let Some(new_rack_name) = synced_rack_name {
                    let collides = new_rack_name.eq_ignore_ascii_case("Master")
                        || project.racks.iter().any(|r| {
                            r.id != rack.id && r.name.eq_ignore_ascii_case(&new_rack_name)
                        });
                    if !collides {
                        edits.push(Edit::UpdateRackMeta {
                            id: rack.id,
                            name: Some(new_rack_name),
                            output: None,
                            sends: None,
                        });
                    }
                }
            }
        }

        self.commit(edits, format!("Renamed lane to '{clean}'"))
    }

    pub(super) fn apply_reorder_lane(&mut self, lane: Id, target_index: usize) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let out = self.commit(
            vec![Edit::ReorderLane { lane, target_index }],
            format!("Moved lane '{lane_name}' to row {}", target_index + 1),
        )?;
        self.selected_lane = Some(lane);
        if let Some(idx) = self.doc.project().lanes.iter().position(|l| l.id == lane) {
            self.view_state.bank_lane_idx = idx;
        }
        Ok(out)
    }

    pub(crate) fn node_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.doc.project();
        let node = project.node(id).context("Node missing")?;
        let impact = collect_node_delete_impact(project, id);
        let derived = impact.ordered_nodes.len().saturating_sub(1);
        let mut notes = Vec::new();
        if derived > 0 {
            notes.push(format!("{derived} derived"));
        }
        if impact.placements > 0 {
            notes.push(format!(
                "{} placement{}",
                impact.placements,
                if impact.placements == 1 { "" } else { "s" }
            ));
        }
        if impact.launch_slots > 0 {
            notes.push(format!(
                "{} launch slot{}",
                impact.launch_slots,
                if impact.launch_slots == 1 { "" } else { "s" }
            ));
        }
        if impact.mods > 0 {
            notes.push(format!(
                "{} mod{}",
                impact.mods,
                if impact.mods == 1 { "" } else { "s" }
            ));
        }
        if impact.harmonies > 0 {
            notes.push(format!(
                "{} harmony link{}",
                impact.harmonies,
                if impact.harmonies == 1 { "" } else { "s" }
            ));
        }
        if impact.filters > 0 {
            notes.push(format!(
                "{} filter groove{}",
                impact.filters,
                if impact.filters == 1 { "" } else { "s" }
            ));
        }
        if impact.resets_cycle {
            notes.push("cycle timing".into());
        }
        let display = node.display_name();
        if notes.is_empty() {
            Ok(format!("Delete node '{display}'?"))
        } else {
            Ok(format!(
                "Delete node '{display}' (removes/clears {})?",
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_node(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.node_delete_summary(id)?;
        self.open_confirm_overlay(ConfirmAction::DeleteNode(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_node_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let node_name = project.node(id).context("Node missing")?.display_name();
        let impact = collect_node_delete_impact(project, id);
        let del_nodes: HashSet<Id> = impact.ordered_nodes.iter().copied().collect();

        let mut edits = Vec::new();
        for placement_id in project.placements_playing(|node| del_nodes.contains(&node)) {
            edits.push(Edit::RemovePlacement { id: placement_id });
        }
        for lane in &project.lanes {
            for entry in &lane.launch {
                if del_nodes.contains(&entry.node) {
                    edits.push(Edit::DropLaunchable {
                        lane: lane.id,
                        node: entry.node,
                    });
                }
            }
        }
        for m in &project.modulations {
            let targets_dead =
                matches!(m.target, ParamRef::Node { node, .. } if del_nodes.contains(&node));
            if del_nodes.contains(&m.node) || targets_dead {
                edits.push(Edit::RemoveModulation { id: m.id });
            }
        }
        super::mixer::push_clear_pinned_values(
            project,
            |addr| matches!(addr, ParamRef::Node { node, .. } if del_nodes.contains(&node)),
            &mut edits,
        );
        if project.harmony.is_some_and(|h| del_nodes.contains(&h)) {
            edits.push(Edit::SetHarmony { node: None });
        }
        for section in &project.sections {
            if section
                .conductor
                .harmony
                .is_some_and(|h| del_nodes.contains(&h))
            {
                let mut updated = section.clone();
                updated.conductor.harmony = None;
                edits.push(Edit::PutSection { section: updated });
            }
        }
        for instance in &project.instances {
            if instance
                .conductor
                .harmony
                .is_some_and(|h| del_nodes.contains(&h))
            {
                let mut updated = instance.clone();
                updated.conductor.harmony = None;
                edits.push(Edit::PutInstance { instance: updated });
            }
        }
        for dev in project.all_effects() {
            if let cadence_core::mixer::EffectKind::Filter(mut patch) = dev.kind {
                if patch
                    .env_node_id
                    .is_some_and(|env_id| del_nodes.contains(&env_id))
                {
                    patch.env_node_id = None;
                    edits.push(Edit::UpdateEffect {
                        device: dev.id,
                        name: None,
                        bypassed: None,
                        kind: Some(cadence_core::mixer::EffectKind::Filter(patch)),
                    });
                }
            }
        }
        if impact.resets_cycle {
            let mut timing = project.timing;
            timing.launch = cadence_core::material::Boundary::Bar;
            edits.push(Edit::SetLiveTiming { timing });
        }
        // Remove dependent derived nodes before their sources.
        for node_id in impact.ordered_nodes.iter().rev() {
            edits.push(Edit::RemoveNode { id: *node_id });
        }

        let extra = impact.ordered_nodes.len().saturating_sub(1) + impact.placements;
        let label = if extra > 0 {
            format!("Deleted node '{node_name}' (+{extra} dependent items) · Cmd/Ctrl+Z undoes")
        } else {
            format!("Deleted node '{node_name}' · Cmd/Ctrl+Z undoes")
        };
        let out = self.commit(edits, label)?;
        if self
            .selected_node
            .is_some_and(|sid| del_nodes.contains(&sid))
        {
            self.selected_node = self.doc.project().nodes.first().map(|n| n.id);
        }
        self.normalize_focus();
        Ok(out)
    }

    pub(crate) fn lane_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.doc.project();
        let lane = project.lane(id).context("Lane missing")?;
        let placements = project.placements_on(lane);
        let launch_slots = lane.launch.len();
        let ducks = project.ducks.iter().filter(|d| d.source_lane == id).count();
        let mut notes = Vec::new();
        if placements > 0 {
            notes.push(format!(
                "{placements} placement{}",
                if placements == 1 { "" } else { "s" }
            ));
        }
        if launch_slots > 0 {
            notes.push(format!(
                "{launch_slots} launch slot{}",
                if launch_slots == 1 { "" } else { "s" }
            ));
        }
        if ducks > 0 {
            notes.push(format!("{ducks} duck{}", if ducks == 1 { "" } else { "s" }));
        }
        if notes.is_empty() {
            Ok(format!("Delete lane '{}'?", lane.name))
        } else {
            Ok(format!(
                "Delete lane '{}' (removes {})?",
                lane.name,
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_lane(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.lane_delete_summary(id)?;
        self.open_confirm_overlay(ConfirmAction::DeleteLane(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_lane_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let lane_name = project.lane(id).context("Lane missing")?.name.clone();
        let old_idx = project.lanes.iter().position(|l| l.id == id).unwrap_or(0);
        let mut edits = Vec::new();
        for duck in &project.ducks {
            if duck.source_lane == id {
                edits.push(Edit::RemoveDuck { id: duck.id });
            }
        }
        edits.push(Edit::RemoveLane { id });
        let out = self.commit(
            edits,
            format!("Deleted lane '{lane_name}' · Cmd/Ctrl+Z undoes"),
        )?;
        if self.detail == Detail::Lane(id) {
            self.detail = Detail::None;
        }
        let lanes = &self.doc.project().lanes;
        if lanes.is_empty() {
            self.selected_lane = None;
            self.view_state.bank_lane_idx = 0;
        } else {
            let next_idx = old_idx.min(lanes.len() - 1);
            self.selected_lane = Some(lanes[next_idx].id);
            self.view_state.bank_lane_idx = next_idx;
        }
        self.normalize_focus();
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_delete_placement(&mut self, id: Id) -> Result<Outcome> {
        let label = match self.block(id) {
            Some(block) => format!("Removed {} · Cmd/Ctrl+Z undoes", self.block_label(&block)),
            None => "Removed placement · Cmd/Ctrl+Z undoes".into(),
        };
        let out = self.commit(vec![Edit::RemovePlacement { id }], label)?;
        if self.detail == Detail::Placement(id) {
            self.detail = Detail::None;
        }
        self.normalize_focus();
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_delete_modulation(&mut self, id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .modulations
            .iter()
            .find(|m| m.id == id)
            .context("Modulation missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::RemoveModulation { id }],
            format!("Deleted modulation '{name}' · Cmd/Ctrl+Z undoes"),
        )
    }

    pub(super) fn apply_delete_duck(&mut self, id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == id)
            .context("Duck missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::RemoveDuck { id }],
            format!("Deleted duck '{name}' · Cmd/Ctrl+Z undoes"),
        )
    }

    pub(super) fn apply_update_duck(
        &mut self,
        duck_id: Id,
        name: Option<String>,
        source_lane: Option<Id>,
        target: Option<RackRef>,
        depth: Option<f32>,
        recovery_ms: Option<f32>,
    ) -> Result<Outcome> {
        let mut duck = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck_id)
            .context("Duck missing")?
            .clone();
        if name.is_none()
            && source_lane.is_none()
            && target.is_none()
            && depth.is_none()
            && recovery_ms.is_none()
        {
            return Ok(Outcome::default());
        }
        if let Some(new_name) = name {
            duck.name = new_name;
        }
        if let Some(sl) = source_lane {
            ensure!(self.lane(sl).is_some(), "Lane missing");
            duck.source_lane = sl;
        }
        if let Some(r) = target {
            ensure!(self.rack_ref(r).is_some(), "Rack missing");
            duck.target = r;
        }
        if let Some(d) = depth {
            duck.depth = d;
        }
        if let Some(r) = recovery_ms {
            duck.recovery_ms = r;
        }
        let label = format!("Updated duck '{}'", duck.name);
        self.commit(vec![Edit::PutDuck { duck }], label)
    }

    pub(super) fn apply_set_tempo(&mut self, bpm: f64) -> Result<Outcome> {
        self.commit(vec![Edit::SetTempo { bpm }], format!("Tempo {bpm:.1} BPM"))
    }

    /// Build atomic edits for changing the song time signature, expanding `bars` in the same
    /// transaction if a shorter meter would otherwise clip existing placements or sections.
    pub(crate) fn song_time_signature_edits(
        &self,
        time_signature: cadence_core::music::TimeSignature,
    ) -> Vec<Edit> {
        let project = self.doc.project();
        let mut candidate = project.clone();
        candidate.time_signature = time_signature;
        let min_steps = candidate.minimum_occupied_steps();
        let candidate_map = candidate.bar_map();
        let needed_bars = candidate_map
            .bars_covering(min_steps)
            .max(project.bars)
            .min(cadence_core::material::MAX_BARS);
        let mut edits = vec![Edit::SetTimeSignature { time_signature }];
        if needed_bars > project.bars {
            edits.push(Edit::SetBars { bars: needed_bars });
        }
        edits
    }

    pub(super) fn apply_set_time_signature(
        &mut self,
        time_signature: cadence_core::music::TimeSignature,
    ) -> Result<Outcome> {
        time_signature.validate()?;
        let edits = self.song_time_signature_edits(time_signature);
        self.commit(edits, format!("Time signature {time_signature}"))
    }

    pub(super) fn apply_set_bars(&mut self, bars: u32) -> Result<Outcome> {
        self.commit(
            vec![Edit::SetBars {
                bars: bars as usize,
            }],
            format!("Song length {bars} bars"),
        )
    }

    pub(super) fn apply_set_key(&mut self, root_midi: u8, scale: Vec<i8>) -> Result<Outcome> {
        let label = format!(
            "Key {} {}",
            cadence_core::music::note_name(root_midi),
            cadence_core::music::scale_label(&scale)
        );
        self.commit(vec![Edit::SetKey { root_midi, scale }], label)
    }

    pub(super) fn apply_set_title(&mut self, title: String) -> Result<Outcome> {
        let label = format!("Song title {title}");
        self.commit(vec![Edit::RenameProject { title }], label)
    }

    pub(super) fn apply_set_timing(
        &mut self,
        launch: Option<cadence_core::material::Boundary>,
        edits: Option<cadence_core::material::EditTiming>,
        late_tolerance_steps: Option<u32>,
    ) -> Result<Outcome> {
        if launch.is_none() && edits.is_none() && late_tolerance_steps.is_none() {
            return Ok(Outcome::default());
        }
        let mut timing = self.doc.project().timing;
        if let Some(boundary) = launch {
            timing.launch = boundary;
        }
        if let Some(edit_timing) = edits {
            timing.edits = edit_timing;
        }
        if let Some(steps) = late_tolerance_steps {
            timing.late_tolerance_steps = steps;
        }
        let label = format!(
            "Live timing · launch {} · edits {} · late tolerance {} steps",
            timing.launch.label(self.doc.project()),
            match timing.edits {
                cadence_core::material::EditTiming::Now => "now",
                cadence_core::material::EditTiming::Launch => "follow launch",
            },
            timing.late_tolerance_steps
        );
        self.commit(vec![Edit::SetLiveTiming { timing }], label)
    }
}

struct NodeDeleteImpact {
    ordered_nodes: Vec<Id>,
    placements: usize,
    launch_slots: usize,
    mods: usize,
    harmonies: usize,
    filters: usize,
    resets_cycle: bool,
}

fn collect_node_delete_impact(project: &Project, root_id: Id) -> NodeDeleteImpact {
    let mut ordered = vec![root_id];
    let mut visited: HashSet<Id> = HashSet::from([root_id]);
    let mut idx = 0;
    while idx < ordered.len() {
        let cur = ordered[idx];
        idx += 1;
        for node in &project.nodes {
            if !visited.contains(&node.id) && node.body.sources().contains(&cur) {
                visited.insert(node.id);
                ordered.push(node.id);
            }
        }
    }
    let placements = project
        .placements_playing(|node| visited.contains(&node))
        .len();
    let launch_slots: usize = project
        .lanes
        .iter()
        .flat_map(|l| l.launch.iter())
        .filter(|e| visited.contains(&e.node))
        .count();
    let mods = project
        .modulations
        .iter()
        .filter(|m| {
            visited.contains(&m.node)
                || matches!(m.target, ParamRef::Node { node, .. } if visited.contains(&node))
        })
        .count();
    let harmonies = usize::from(project.harmony.is_some_and(|h| visited.contains(&h)))
        + project
            .sections
            .iter()
            .filter(|s| s.conductor.harmony.is_some_and(|h| visited.contains(&h)))
            .count()
        + project
            .instances
            .iter()
            .filter(|i| i.conductor.harmony.is_some_and(|h| visited.contains(&h)))
            .count();
    let filters = project
        .all_effects()
        .filter(|dev| {
            matches!(
                dev.kind,
                cadence_core::mixer::EffectKind::Filter(patch)
                    if patch.env_node_id.is_some_and(|env_id| visited.contains(&env_id))
            )
        })
        .count();
    let resets_cycle = matches!(
        project.timing.launch,
        cadence_core::material::Boundary::Cycle { node } if visited.contains(&node)
    );
    NodeDeleteImpact {
        ordered_nodes: ordered,
        placements,
        launch_slots,
        mods,
        harmonies,
        filters,
        resets_cycle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::CompositionTarget;
    use cadence_core::material::{TransformOp, VoiceSlots};
    use cadence_core::music::NoteEvent;
    use cadence_core::rack::RackTemplate;
    use std::path::PathBuf;

    fn degree_events(degrees: &[Option<i16>]) -> Vec<NoteEvent> {
        degrees
            .iter()
            .enumerate()
            .filter_map(|(step, deg)| deg.map(|d| NoteEvent::degree(step as u32, d)))
            .collect()
    }

    #[test]
    fn composition_graph_add_transform_follows_cursor_onto_new_stage() {
        let mut app = App::new_in_memory(Project::empty(), PathBuf::from("/tmp/comp-wrap.json"))
            .expect("init app");
        app.apply(Action::PlacedLane {
            name: "Lead".into(),
            sound: PlacedSound::New(crate::workflow::SoundChoice::Template(RackTemplate::Synth)),
            length_steps: 8,
            events: degree_events(&[Some(1), None, Some(3), None, Some(5), None, None, None]),
            start_step: 0,
            duration_steps: None,
            phase: PhaseMode::Song,
            voice: VoiceSlots::default(),
        })
        .unwrap();
        let placement_id = app.project().lanes[0].placements[0].id;
        app.apply(Action::Wrap {
            site: ChainSite::Placement(placement_id),
            transform: TransformOp::Swing { amount: 0.20 },
            side: Vec::new(),
            name: Some("LeadSwing".into()),
        })
        .unwrap();
        let swing_id = app
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("LeadSwing"))
            .unwrap()
            .id;

        app.open_deck(layout::DeckKind::Graph).unwrap();
        app.set_graph_mode(GraphMode::Composition);
        app.focus_composition_target(CompositionTarget::Node(swing_id));
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Node(swing_id))
        );

        // Adding an unnamed inline transform (`d` -> `Chance 50%`) folds inline without creating
        // a separate graph box, keeping focus on `LeadSwing`, and unwrapping auto-collects it.
        app.press_keys(["d"]).unwrap();
        app.press_keys([
            KeyStep::text("c50%"),
            KeyStep::stroke("Enter"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
        let inline_id = app.project().lanes[0].placements[0].node;
        assert_ne!(inline_id, swing_id);
        assert_eq!(app.node(inline_id).unwrap().name, None);
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Node(swing_id)),
            "Unnamed single-pointer transform folds inline without stealing Composition Graph box focus"
        );
        app.apply(Action::Unwrap {
            site: ChainSite::Placement(placement_id),
            stage: inline_id,
        })
        .unwrap();
        assert!(app.node(inline_id).is_none());
        assert_eq!(app.project().lanes[0].placements[0].node, swing_id);

        // Adding a named transform above `LeadSwing`: Composition Graph cursor follows onto the new box,
        // and immediately pressing `x` unwraps it (keeping the named node unused in Bank) and returns focus.
        app.apply(Action::Wrap {
            site: ChainSite::Placement(placement_id),
            transform: TransformOp::Chance {
                probability: 0.5,
                seed: 1,
            },
            side: Vec::new(),
            name: Some("LeadChance".into()),
        })
        .unwrap();
        let named_id = app.project().lanes[0].placements[0].node;
        assert_ne!(named_id, swing_id);
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Node(named_id)),
            "Composition Graph cursor must follow onto a newly added named transform"
        );

        app.press_keys(["x"]).unwrap();
        assert!(app.node(named_id).is_some());
        assert!(app.node(swing_id).is_some());
        assert_eq!(app.project().lanes[0].placements[0].node, swing_id);
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Node(swing_id)),
            "Unwrapping a transform returns Composition Graph focus to its input stage"
        );
    }
}
