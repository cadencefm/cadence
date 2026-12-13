//! Material node, variation, and transform-chain action planners.
use crate::*;
use crate::{
    document::SongEdit,
    workspace::{ChainEdit, EditFocus, Visit},
};
use cadence_core::filter_patterns::{strip_groove_id_prefix, FilterEnvPreset};
use cadence_core::material::{Node, NodeBody, TransformOp, MAX_NAME_LEN};
use cadence_core::mixer::EffectKind;
use cadence_core::music::{NoteEvent, StepChange};
use cadence_core::params::ParamRef;
use std::collections::HashSet;

fn node_name(project: &Project, raw: &str, except: Option<Id>) -> Result<String> {
    let name = crate::drafts::form::validate_printable_name("Node", raw, MAX_NAME_LEN)?;
    ensure!(
        !project.nodes.iter().any(|node| Some(node.id) != except
            && node
                .name_str()
                .is_some_and(|other| other.eq_ignore_ascii_case(&name))),
        "Node '{name}' already exists"
    );
    Ok(name)
}

fn resolve_named_node(
    project: &Project,
    explicit: Option<String>,
    default_base: &str,
) -> Result<String> {
    match explicit {
        Some(raw) => node_name(project, &raw, None),
        None => Ok(crate::unique_name(
            default_base,
            project.nodes.iter().filter_map(Node::name_str),
            Some(MAX_NAME_LEN),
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
                        .then_with(|| a.offset().total_cmp(&b.offset()))
                });
                return Some((*length_steps, merged));
            }
            _ => return None,
        }
    }
}

impl Document {
    /// Where a transform can be added above `node`, or the transform removed: the one
    /// placement, launch slot, or node that reads it as its main input. `Err` says why there
    /// is no single place.
    pub(crate) fn sole_reader_site(&self, node: Id) -> std::result::Result<ChainSite, String> {
        let project = self.authored_project();
        let name = project
            .node(node)
            .map_or_else(|| format!("node {node}"), Node::display_name);
        let mut sites: Vec<ChainSite> = Vec::new();
        for lane in &project.lanes {
            for placement in &lane.placements {
                if placement.node == node {
                    sites.push(ChainSite::Placement(placement.id));
                }
            }
            for (slot, entry) in lane.launch.iter().enumerate() {
                if entry.node == node {
                    sites.push(ChainSite::Launch {
                        lane: lane.id,
                        slot,
                    });
                }
            }
        }
        for item in project.sheet_items() {
            if let Some(placement) = item.as_play() {
                if placement.node == node {
                    sites.push(ChainSite::Placement(placement.id));
                }
            }
        }
        for reader in &project.nodes {
            if reader.body.main_source() == Some(node) {
                sites.push(ChainSite::Node(reader.id));
            }
        }
        match sites.as_slice() {
            [site] => Ok(*site),
            [] if project.consumers(node).is_empty() => Err(format!("Nothing reads {name} yet")),
            [] => Err(format!(
                "{name} is only a side input; change it from the transform that reads it"
            )),
            many => Err(format!(
                "{} things read {name}; do this from the placement, launch slot, or node that should change",
                many.len()
            )),
        }
    }
}

impl Document {
    pub(super) fn value_mode_edit(&self, node: Id, mode: Option<ValueMode>) -> Result<SongEdit> {
        let mut node = self
            .authored_project()
            .node(node)
            .context("Select a value source")?
            .clone();
        let name = node.display_name();
        let NodeBody::Values {
            unit: cadence_core::material::ValueUnit::Normalized,
            mode: interpolation,
            ..
        } = &mut node.body
        else {
            bail!("Degree offsets use Hold; normalized Values support Hold and Ramp")
        };
        *interpolation = mode.unwrap_or_else(|| interpolation.toggle());
        let label = format!("Value mode for '{name}' → {}", interpolation.label());
        Ok(SongEdit::new(vec![Edit::PutNode { node }], label))
    }

    pub(super) fn author_material(
        &self,
        submission: crate::drafts::DraftSubmission,
    ) -> Result<SongEdit> {
        let crate::drafts::DraftSubmission {
            target,
            wrap,
            name,
            mut body,
            inline_sides,
        } = submission;
        let project = self.authored_project();
        ensure!(
            target.is_none() || wrap.is_none(),
            "A node update cannot also insert a stage"
        );
        let mut ids = self.transaction_ids();
        let mut edits = Vec::with_capacity(inline_sides.len() + 2);
        let mut slots = HashSet::new();
        for (index, side_body) in inline_sides {
            let NodeBody::Apply { side, .. } = &mut body else {
                bail!("Only a transform accepts side inputs");
            };
            let slot = side
                .get_mut(index)
                .context("Inline side-input index out of range")?;
            ensure!(slots.insert(index), "Duplicate inline side input");
            *slot = ids.allocate()?;
            edits.push(Edit::PutNode {
                node: Node::new(*slot, side_body),
            });
        }
        if let Some(site) = wrap {
            let (input, reader) = self.chain_site_reads(site)?;
            let body = body
                .with_main_source(input)
                .context("Wrap needs a transform or variation")?;
            return self.insert_wrap(site, reader, body, name, ids.allocate()?, edits);
        }
        if let Some(id) = target {
            let existing = project
                .node(id)
                .context("The edited node no longer exists")?;
            let label = if existing.name == name && existing.body == body {
                "Material unchanged".into()
            } else {
                format!(
                    "Updated node '{}'",
                    name.clone().unwrap_or_else(|| body.summary())
                )
            };
            edits.push(Edit::PutNode {
                node: Node { id, name, body },
            });
            return Ok(SongEdit::new(edits, label).material());
        }
        self.create_material(name, body, None, ids.allocate()?, edits)
    }

    pub(super) fn fork_groove(&self, device_id: Id, preset: &FilterEnvPreset) -> Result<SongEdit> {
        let needs_wrapper = matches!(preset.resolution, 8 | 32);
        let ids = self.fresh_ids(if needs_wrapper { 2 } else { 1 })?;
        let base_id = ids[0];
        let wrapper_id = if needs_wrapper { ids[1] } else { base_id };

        let stem = strip_groove_id_prefix(&preset.name).trim();
        let base_stem = if stem.is_empty() {
            "Filter Groove"
        } else {
            stem
        };
        let base_name = crate::unique_name_in(
            base_stem,
            self.authored_project()
                .nodes
                .iter()
                .filter_map(Node::name_str),
        );
        let wrapper_name = needs_wrapper.then(|| {
            let suffix = if preset.resolution == 32 {
                "1/32"
            } else {
                "1/8"
            };
            crate::unique_name_in(
                &format!("{base_name} {suffix}"),
                self.authored_project()
                    .nodes
                    .iter()
                    .filter_map(Node::name_str)
                    .chain(std::iter::once(base_name.as_str())),
            )
        });
        let (nodes, bound_id) =
            preset.to_project_nodes(base_id, wrapper_id, base_name.clone(), wrapper_name);

        let mut edits: Vec<Edit> = nodes
            .into_iter()
            .map(|node| Edit::PutNode { node })
            .collect();
        edits.push(self.effect_edit(device_id, |device| {
            let EffectKind::Filter(filter) = &mut device.kind else {
                bail!("Select a Filter effect");
            };
            filter.env_node_id = Some(bound_id);
            Ok(())
        })?);
        let label = format!("Forked '{}' → editable node '{base_name}'", preset.name);

        Ok(SongEdit::new(edits, label).focus(EditFocus::LibraryNode(base_id)))
    }

    pub(super) fn apply_create_node(
        &self,
        name: Option<String>,
        body: NodeBody,
        tile: Option<crate::layout::TileId>,
    ) -> Result<SongEdit> {
        self.create_material(
            name,
            body,
            tile,
            self.transaction_ids().allocate()?,
            Vec::new(),
        )
    }

    fn create_material(
        &self,
        name: Option<String>,
        body: NodeBody,
        tile: Option<crate::layout::TileId>,
        id: Id,
        mut edits: Vec<Edit>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let base = match &body {
            NodeBody::Apply { op, main, .. } => crate::derivation_name(project, op, *main),
            _ => body.label().to_string(),
        };
        let name = resolve_named_node(project, name, &base)?;
        let label = format!("Created node '{name}'");
        edits.push(Edit::PutNode {
            node: Node::named(id, name, body),
        });
        Ok(SongEdit::new(edits, label)
            .focus(EditFocus::Visit(Visit::NewMaterial { node: id, tile })))
    }

    pub(super) fn apply_rename_node(&self, node_id: Id, name: Option<String>) -> Result<SongEdit> {
        let (edit, label) = self.plan_node_rename(node_id, name.as_deref())?;
        Ok(SongEdit::new(vec![edit], label))
    }

    pub(crate) fn plan_node_rename(
        &self,
        node_id: Id,
        name: Option<&str>,
    ) -> Result<(Edit, String)> {
        let project = self.authored_project();
        let existing = project.node(node_id).context("Node missing")?;
        let old_label = existing.display_name();
        let next_name = match name {
            Some(raw) if !raw.trim().is_empty() => Some(node_name(project, raw, Some(node_id))?),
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
        Ok((
            Edit::RenameNode {
                id: node_id,
                name: next_name,
            },
            label,
        ))
    }

    pub(super) fn apply_resize_node(&self, node: Id, length: usize) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .node(node)
            .context("Node missing")?
            .display_name();
        Ok(SongEdit::new(
            vec![Edit::ResizeNode { node, length }],
            format!("Resized '{name}' → {length} steps"),
        ))
    }

    pub(super) fn apply_set_note(
        &self,
        node: Id,
        step: u32,
        events: Vec<NoteEvent>,
    ) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .node(node)
            .context("Node missing")?
            .display_name();
        let label = if events.is_empty() {
            format!("Cleared step {} on '{name}'", step + 1)
        } else {
            format!("Updated step {} on '{name}'", step + 1)
        };
        Ok(SongEdit::new(
            vec![Edit::SetNote { node, step, events }],
            label,
        ))
    }

    pub(super) fn apply_set_rhythm(&self, node: Id, step: usize, active: bool) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .node(node)
            .context("Node missing")?
            .display_name();
        let verb = if active { "Set" } else { "Cleared" };
        Ok(SongEdit::new(
            vec![Edit::SetRhythm { node, step, active }],
            format!("{verb} rhythm step {} on '{name}'", step + 1),
        ))
    }

    pub(super) fn apply_set_value(
        &self,
        node: Id,
        step: u32,
        value: Option<f32>,
    ) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .node(node)
            .context("Node missing")?
            .display_name();
        let label = match value {
            Some(v) => format!("Set step {} on '{name}' → {v:.2}", step + 1),
            None => format!("Cleared breakpoint at step {} on '{name}'", step + 1),
        };
        Ok(SongEdit::new(
            vec![Edit::SetValue { node, step, value }],
            label,
        ))
    }

    pub(super) fn apply_vary_node(&self, base: Id, name: Option<String>) -> Result<SongEdit> {
        let project = self.authored_project();
        let base_node = project.node(base).context("Base node missing")?;
        let base_name = base_node.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{base_name} var"))?;
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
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
        )
        .focus(EditFocus::Visit(Visit::Node(id))))
    }

    pub(super) fn apply_detach_node(&self, node_id: Id, name: Option<String>) -> Result<SongEdit> {
        let project = self.authored_project();
        let source = project.node(node_id).context("Node missing")?;
        let source_name = source.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} copy"))?;
        let id = self.fresh_ids(1)?[0];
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
        Ok(SongEdit::new(
            vec![edit],
            format!("Detached '{source_name}' → '{resolved_name}'"),
        )
        .focus(EditFocus::Visit(Visit::Node(id))))
    }

    pub(super) fn apply_set_variation_step(
        &self,
        node: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    ) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .node(node)
            .context("Node missing")?
            .display_name();
        let label = match &events {
            Some(_) => format!("Overrode variation step {} on '{name}'", step + 1),
            None => format!("Reverted variation step {} on '{name}'", step + 1),
        };
        Ok(SongEdit::new(
            vec![Edit::SetVariationStep { node, step, events }],
            label,
        ))
    }

    /// The node `site` reads, and a human-readable label for the reader.
    pub(crate) fn chain_site_reads(&self, site: ChainSite) -> Result<(Id, String)> {
        let project = self.authored_project();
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
        let project = self.authored_project();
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

    pub(super) fn add_control(
        &self,
        site: ChainSite,
        rack: Id,
        target: InstrumentParam,
        curve: Option<Id>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let patch = project.voice_patch(rack).context("Voice Rack missing")?;
        ensure!(
            patch.supports_automatable_param(target),
            "Control parameter missing"
        );
        let target = crate::links_ui::canonical_control_target_name(patch, target);
        let transform = TransformOp::Control { target };
        if let Some(id) = curve {
            return self.apply_wrap(site, transform, vec![id], None);
        }
        let (main, reader) = self.chain_site_reads(site)?;
        let mut ids = self.transaction_ids();
        let id = ids.allocate()?;
        let curve = Node::new(
            id,
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.5,
                }],
            },
        );
        let body = NodeBody::Apply {
            op: transform,
            bypassed: false,
            main,
            side: vec![id],
        };
        Ok(self
            .insert_wrap(
                site,
                reader,
                body,
                None,
                ids.allocate()?,
                vec![Edit::PutNode { node: curve }],
            )?
            .focus(EditFocus::Visit(workspace::Visit::Node(id))))
    }

    pub(super) fn apply_wrap(
        &self,
        site: ChainSite,
        transform: TransformOp,
        side: Vec<Id>,
        name: Option<String>,
    ) -> Result<SongEdit> {
        let (input, reader) = self.chain_site_reads(site)?;
        let body = NodeBody::Apply {
            op: transform,
            bypassed: false,
            main: input,
            side,
        };
        self.insert_wrap(
            site,
            reader,
            body,
            name,
            self.transaction_ids().allocate()?,
            Vec::new(),
        )
    }

    fn insert_wrap(
        &self,
        site: ChainSite,
        reader: String,
        body: NodeBody,
        name: Option<String>,
        id: Id,
        mut edits: Vec<Edit>,
    ) -> Result<SongEdit> {
        let name = name
            .as_deref()
            .filter(|raw| !raw.trim().is_empty())
            .map(|raw| node_name(self.authored_project(), raw, None))
            .transpose()?;
        let display = name.clone().unwrap_or_else(|| body.summary());
        edits.push(Edit::PutNode {
            node: Node { id, name, body },
        });
        edits.push(self.chain_site_edit(site, id)?);
        Ok(
            SongEdit::new(edits, format!("{reader} now plays {display}"))
                .focus(EditFocus::Chain(ChainEdit::Wrap(site, id))),
        )
    }

    pub(super) fn apply_unwrap(&self, site: ChainSite, stage: Id) -> Result<SongEdit> {
        let (top, reader_name) = self.chain_site_reads(site)?;
        let project = self.authored_project();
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
        Ok(SongEdit::new(vec![redirect], label)
            .focus(EditFocus::Chain(ChainEdit::Unwrap { stage, input })))
    }

    pub(super) fn apply_reorder_chain(
        &self,
        site: ChainSite,
        stage: Id,
        direction: i32,
    ) -> Result<Option<SongEdit>> {
        if direction == 0 {
            return Ok(None);
        }
        let (top, reader_name) = self.chain_site_reads(site)?;
        let project = self.authored_project();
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
        Ok(Some(SongEdit::new(edits, label).focus(EditFocus::Chain(
            ChainEdit::Reorder {
                consumer: consumer_site,
                before: second_id,
                after: first_id,
            },
        ))))
    }

    pub(super) fn apply_extract_rhythm(
        &self,
        source: Id,
        name: Option<String>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} rhythm"))?;
        let id = self.fresh_ids(1)?[0];
        let extracted =
            self.authored_project()
                .extract_rhythm(source, id, Some(resolved_name.clone()))?;
        let label = format!("Extracted rhythm '{resolved_name}' from '{source_name}'");
        Ok(
            SongEdit::new(vec![Edit::PutNode { node: extracted }], label)
                .focus(EditFocus::Visit(Visit::Node(id))),
        )
    }

    pub(super) fn apply_extract_contour(
        &self,
        source: Id,
        name: Option<String>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} contour"))?;
        let id = self.fresh_ids(1)?[0];
        let extracted =
            self.authored_project()
                .extract_contour(source, id, Some(resolved_name.clone()))?;
        let label = format!("Extracted contour '{resolved_name}' from '{source_name}'");
        Ok(
            SongEdit::new(vec![Edit::PutNode { node: extracted }], label)
                .focus(EditFocus::Visit(Visit::Node(id))),
        )
    }

    pub(super) fn apply_fork_node(
        &self,
        source: Id,
        name: Option<String>,
        tile: Option<crate::layout::TileId>,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} fork"))?;
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
            vec![Edit::ForkNode {
                source,
                id,
                name: Some(resolved_name),
            }],
            "Forked definition; referenced inputs remain shared".into(),
        )
        .focus(EditFocus::Visit(Visit::NewMaterial { node: id, tile })))
    }

    pub(super) fn apply_freeze_node(
        &self,
        source: Id,
        name: Option<String>,
        start: i64,
        length: usize,
    ) -> Result<SongEdit> {
        let project = self.authored_project();
        let source_name = project.node(source).context("Node missing")?.display_name();
        let resolved_name = resolve_named_node(project, name, &format!("{source_name} frozen"))?;
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
            vec![Edit::FreezeNode {
                source,
                id,
                name: Some(resolved_name),
                start,
                length,
            }],
            "Froze finite range; generating dependencies removed".into(),
        )
        .focus(EditFocus::Visit(Visit::Node(id))))
    }

    pub(crate) fn node_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.authored_project();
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

    pub(super) fn delete_node_safe(&self, id: Id) -> Result<SongEdit> {
        let project = self.authored_project();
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
            format!("Deleted node '{node_name}' (+{extra} dependent items)")
        } else {
            format!("Deleted node '{node_name}'")
        };
        Ok(SongEdit::new(edits, label))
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

/// Creating a driver for an empty Macro slot also materializes the slot.
/// Commit both changes together so a rejected curve cannot leave a Macro.
pub(crate) fn push_modulation(project: &Project, modulation: Modulation, edits: &mut Vec<Edit>) {
    use cadence_core::macros::MacroControl;
    if let ParamRef::Macro { index } = modulation.target {
        if project.macro_control(index).is_none() {
            edits.push(Edit::PutMacro {
                macro_control: MacroControl::new(index, MacroControl::default_name(index)),
            });
        }
    }
    edits.push(Edit::PutModulation { modulation });
}

impl MaterialEdit {
    pub(super) fn plan(self, doc: &Document) -> Result<Option<SongEdit>> {
        match self {
            Self::Edit { edit } => Ok(Some(SongEdit::single(doc, edit))),
            Self::Transaction { edits } => Ok(Some(SongEdit::transaction(edits))),
            Self::CreateNode { name, body } => doc.apply_create_node(name, body, None).map(Some),
            Self::RenameNode { node, name } => doc.apply_rename_node(node, name).map(Some),
            Self::DeleteNode { node } => doc.delete_node_safe(node).map(Some),
            Self::ResizeNode { node, length } => doc.apply_resize_node(node, length).map(Some),
            Self::SetNodeBypass { node, bypassed } => doc
                .apply_set_node_bypass(node, SwitchIntent::Set(bypassed))
                .map(Some),
            Self::SetNote { node, step, events } => {
                doc.apply_set_note(node, step, events).map(Some)
            }
            Self::SetRhythm { node, step, active } => {
                doc.apply_set_rhythm(node, step, active).map(Some)
            }
            Self::SetValue { node, step, value } => {
                doc.apply_set_value(node, step, value).map(Some)
            }
            Self::SetValueMode { node, mode } => doc.value_mode_edit(node, Some(mode)).map(Some),
            Self::VaryNode { base, name } => doc.apply_vary_node(base, name).map(Some),
            Self::DetachNode { node, name } => doc.apply_detach_node(node, name).map(Some),
            Self::SetVariationStep { node, step, events } => {
                doc.apply_set_variation_step(node, step, events).map(Some)
            }
            Self::ForkNode { source, name } => doc.apply_fork_node(source, name, None).map(Some),
            Self::FreezeNode {
                source,
                name,
                start,
                length,
            } => doc.apply_freeze_node(source, name, start, length).map(Some),
            Self::ExtractRhythm { source, name } => {
                doc.apply_extract_rhythm(source, name).map(Some)
            }
            Self::ExtractContour { source, name } => {
                doc.apply_extract_contour(source, name).map(Some)
            }
            Self::Wrap {
                site,
                transform,
                side,
                name,
            } => doc.apply_wrap(site, transform, side, name).map(Some),
            Self::Unwrap { site, stage } => doc.apply_unwrap(site, stage).map(Some),
            Self::ReorderChain {
                site,
                stage,
                direction,
            } => doc.apply_reorder_chain(site, stage, direction),
        }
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
        app.author(crate::ScoreEdit::PlacedLane {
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
        let placement_id = app.document().project().lanes[0].placements[0].id;
        app.author(crate::MaterialEdit::Wrap {
            site: ChainSite::Placement(placement_id),
            transform: TransformOp::Swing { amount: 0.20 },
            side: Vec::new(),
            name: Some("LeadSwing".into()),
        })
        .unwrap();
        let swing_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| n.name_str() == Some("LeadSwing"))
            .unwrap()
            .id;

        app.studio(StudioCommand::GoDeck(layout::DeckKind::Graph))
            .unwrap();
        app.studio(StudioCommand::SetGraphMode(GraphMode::Composition))
            .unwrap();
        crate::pointer::choose_graph(&mut app, CompositionTarget::Node(swing_id));
        assert_eq!(
            app.editor()
                .workspace()
                .selected_composition_target(app.document().project()),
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
        let inline_id = app.document().project().lanes[0].placements[0].node;
        assert_ne!(inline_id, swing_id);
        assert_eq!(app.document().project().node(inline_id).unwrap().name, None);
        assert_eq!(
            app.editor().workspace().selected_composition_target(app.document().project()),
            Some(CompositionTarget::Node(swing_id)),
            "Unnamed single-pointer transform folds inline without stealing Composition Graph box focus"
        );
        app.author(crate::MaterialEdit::Unwrap {
            site: ChainSite::Placement(placement_id),
            stage: inline_id,
        })
        .unwrap();
        assert!(app.document().project().node(inline_id).is_none());
        assert_eq!(
            app.document().project().lanes[0].placements[0].node,
            swing_id
        );

        // Adding a named transform above `LeadSwing`: Composition Graph cursor follows onto the new box,
        // and immediately pressing `x` unwraps it (keeping the named node unused in Bank) and returns focus.
        app.author(crate::MaterialEdit::Wrap {
            site: ChainSite::Placement(placement_id),
            transform: TransformOp::Chance {
                probability: 0.5,
                seed: 1,
            },
            side: Vec::new(),
            name: Some("LeadChance".into()),
        })
        .unwrap();
        let named_id = app.document().project().lanes[0].placements[0].node;
        assert_ne!(named_id, swing_id);
        assert_eq!(
            app.editor()
                .workspace()
                .selected_composition_target(app.document().project()),
            Some(CompositionTarget::Node(named_id)),
            "Composition Graph cursor must follow onto a newly added named transform"
        );

        app.press_keys(["x"]).unwrap();
        assert!(app.document().project().node(named_id).is_some());
        assert!(app.document().project().node(swing_id).is_some());
        assert_eq!(
            app.document().project().lanes[0].placements[0].node,
            swing_id
        );
        assert_eq!(
            app.editor()
                .workspace()
                .selected_composition_target(app.document().project()),
            Some(CompositionTarget::Node(swing_id)),
            "Unwrapping a transform returns Composition Graph focus to its input stage"
        );
    }
}
