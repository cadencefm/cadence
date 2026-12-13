//! Modal object workflows and authoring draft submission.
//! All pending objects are materialized in one atomic validated transaction.
use super::form::{validate_printable_name, DraftField, DraftInput, DraftSubmission, DraftView};
use super::pattern_choices::CREATE_CHOICES;
use super::plan::{
    LaneChoice, LaneSpec, ModNodeChoice, NodeChoice, PlacementSpec, RackChoice, RackSpec,
    ReturnChoice, WorkflowContext, WorkflowKind, WorkflowOutcome, WorkflowPlan,
};
use super::workflow::WorkflowDraft;
use crate::*;
use cadence_core::material::MAX_NAME_LEN;

#[derive(Default)]
struct CommittedSelection {
    node: Option<Id>,
    new_node: bool,
    rack: Option<RackRef>,
    lane: Option<Id>,
    placement: Option<Id>,
    section_start: Option<u32>,
}

struct PlanBuilder {
    ids: std::vec::IntoIter<Id>,
    edits: Vec<Edit>,
    selected: CommittedSelection,
}

impl PlanBuilder {
    fn id(&mut self) -> Result<Id> {
        self.ids
            .next()
            .context("Plan requested more object identities than reserved")
    }

    fn existing_or_new(&mut self, id: Option<Id>) -> Result<Id> {
        id.map_or_else(|| self.id(), Ok)
    }

    fn node(&mut self, choice: &NodeChoice) -> Result<Id> {
        match choice {
            NodeChoice::Existing(id) => Ok(*id),
            NodeChoice::NewNotes { name, length } => {
                let id = self.id()?;
                self.edits.push(Edit::PutNode {
                    node: Node {
                        id,
                        name: name.clone(),
                        body: NodeBody::Notes {
                            length_steps: *length as u32,
                            events: Vec::new(),
                        },
                    },
                });
                self.selected.new_node = true;
                Ok(id)
            }
        }
    }

    fn rack(&mut self, app: &mut App, spec: &RackSpec) -> Result<Id> {
        let patch = app.materialize_sound_choice(&spec.sound, true)?;
        let id = self.id()?;
        let mut rack = Rack::voice(id, spec.name.clone(), patch);
        rack.out.output = spec.output;
        self.edits.push(Edit::CreateRack { rack });
        self.selected.rack = Some(RackRef::Rack(id));
        Ok(id)
    }

    fn lane(&mut self, app: &mut App, spec: &LaneSpec) -> Result<Id> {
        let rack = match &spec.rack {
            RackChoice::Existing(id) => *id,
            RackChoice::New(spec) => self.rack(app, spec)?,
        };
        let id = self.id()?;
        self.edits.push(Edit::PutLane {
            lane: Lane {
                id,
                name: spec.name.clone(),
                rack,
                voice: spec.voice,
                launch: Vec::new(),
                placements: Vec::new(),
            },
        });
        self.selected.rack = Some(RackRef::Rack(rack));
        self.selected.lane = Some(id);
        Ok(id)
    }

    fn placement(&mut self, app: &mut App, spec: &PlacementSpec) -> Result<()> {
        let node = self.node(&spec.node)?;
        let lane = match &spec.lane {
            LaneChoice::Existing(id) => *id,
            LaneChoice::New(spec) => self.lane(app, spec)?,
        };
        let id = self.id()?;
        self.edits.push(Edit::PutPlacement {
            lane,
            placement: Placement {
                id,
                node,
                start_step: spec.start_step as i32,
                length_steps: spec.length_steps,
                phase: spec.phase,
                offset_steps: spec.offset_steps,
                context: ContextMode::Follow,
                voice: VoiceSlots::default(),
                exceptions: Vec::new(),
            },
        });
        self.selected.node = Some(node);
        self.selected.lane = Some(lane);
        self.selected.placement = Some(id);
        Ok(())
    }
}

fn materialize_inline_sides(
    ids: &mut std::vec::IntoIter<Id>,
    edits: &mut Vec<Edit>,
    body: &mut NodeBody,
    inline_sides: Vec<(usize, NodeBody)>,
) -> Result<()> {
    for (side_idx, side_body) in inline_sides {
        let side_id = ids.next().context("Allocated ID count mismatch")?;
        edits.push(Edit::PutNode {
            node: Node::new(side_id, side_body),
        });
        if let NodeBody::Apply { side, .. } = body {
            ensure!(
                side_idx < side.len(),
                "Inline side-input index out of range"
            );
            side[side_idx] = side_id;
        }
    }
    Ok(())
}

impl App {
    /// Commit a validated [`DraftSubmission`] from the authoring overlay, atomically
    /// materializing any inline side-input nodes in the same transaction as the parent node.
    pub(crate) fn commit_authoring(&mut self, mut submission: DraftSubmission) -> Result<Outcome> {
        if let Some(site) = submission.wrap {
            if submission.inline_sides.is_empty() {
                if let NodeBody::Apply {
                    op,
                    bypassed: false,
                    side,
                    ..
                } = submission.body
                {
                    return self.apply(Action::Wrap {
                        site,
                        transform: op,
                        side,
                        name: submission.name,
                    });
                }
            }
            let (input, reader) = self.chain_site_reads(site)?;
            let validated_name =
                match submission.name {
                    Some(raw) if !raw.trim().is_empty() => {
                        let clean = validate_printable_name("Node", &raw, MAX_NAME_LEN)?;
                        ensure!(
                            !self.project().nodes.iter().any(|n| n
                                .name_str()
                                .is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                            "Node '{clean}' already exists"
                        );
                        Some(clean)
                    }
                    _ => None,
                };
            match &mut submission.body {
                NodeBody::Apply { main, .. } => *main = input,
                NodeBody::Variation { base, .. } => *base = input,
                _ => bail!("Wrap submission must be a transform or variation node"),
            }
            let mut ids = self
                .document()
                .fresh_ids(1 + submission.inline_sides.len())?
                .into_iter();
            let mut edits = Vec::with_capacity(2 + submission.inline_sides.len());
            materialize_inline_sides(
                &mut ids,
                &mut edits,
                &mut submission.body,
                submission.inline_sides,
            )?;
            let main_id = ids.next().context("Allocated ID count mismatch")?;
            let display = validated_name
                .clone()
                .unwrap_or_else(|| submission.body.summary());
            let label = format!("{reader} now plays {display}");
            edits.push(Edit::PutNode {
                node: Node {
                    id: main_id,
                    name: validated_name,
                    body: submission.body,
                },
            });
            edits.push(self.chain_site_edit(site, main_id)?);
            let out = self.apply(Write::Project(edits, label))?;
            if matches!(site, ChainSite::Placement(_) | ChainSite::Launch { .. }) {
                self.choose_node(Some(main_id));
            }
            self.sync_view();
            self.focus_chain_row(main_id);
            if self.graph_focused() && self.lenses().graph().mode() == GraphMode::Composition {
                self.focus_composition_target(crate::view::CompositionTarget::Node(main_id));
            }
            return Ok(out);
        }

        if let Some(id) = submission.target {
            let existing = self.node(id).context("The edited node no longer exists")?;
            if submission.inline_sides.is_empty() {
                if existing.name == submission.name && existing.body == submission.body {
                    self.set_status("Material unchanged");
                    return Ok(Outcome::default());
                }
                return self.apply(Write::Step(Edit::PutNode {
                    node: Node {
                        id,
                        name: submission.name,
                        body: submission.body,
                    },
                }));
            }
            let mut ids = self
                .document()
                .fresh_ids(submission.inline_sides.len())?
                .into_iter();
            let mut edits = Vec::with_capacity(1 + submission.inline_sides.len());
            materialize_inline_sides(
                &mut ids,
                &mut edits,
                &mut submission.body,
                submission.inline_sides,
            )?;
            let display = submission
                .name
                .clone()
                .unwrap_or_else(|| submission.body.summary());
            edits.push(Edit::PutNode {
                node: Node {
                    id,
                    name: submission.name,
                    body: submission.body,
                },
            });
            return self.apply(Write::Material(edits, format!("Updated node '{display}'")));
        }

        if submission.inline_sides.is_empty() {
            return self.apply(Action::CreateNode {
                name: submission.name,
                body: submission.body,
            });
        }

        let project = self.project();
        let resolved_name = match submission.name {
            Some(raw) if !raw.trim().is_empty() => {
                let clean = validate_printable_name("Node", &raw, MAX_NAME_LEN)?;
                ensure!(
                    !project
                        .nodes
                        .iter()
                        .any(|n| n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(&clean))),
                    "Node '{clean}' already exists"
                );
                clean
            }
            _ => {
                let default_base = match &submission.body {
                    NodeBody::Apply { op, main, .. } => crate::derivation_name(project, op, *main),
                    _ => submission.body.label().to_string(),
                };
                crate::unique_name(
                    &default_base,
                    project.nodes.iter().filter_map(|n| n.name_str()),
                    Some(MAX_NAME_LEN),
                )
            }
        };
        let mut ids = self
            .document()
            .fresh_ids(1 + submission.inline_sides.len())?
            .into_iter();
        let mut edits = Vec::with_capacity(1 + submission.inline_sides.len());
        materialize_inline_sides(
            &mut ids,
            &mut edits,
            &mut submission.body,
            submission.inline_sides,
        )?;
        let new_id = ids.next().context("Allocated ID count mismatch")?;
        edits.push(Edit::PutNode {
            node: Node::named(new_id, resolved_name.clone(), submission.body),
        });
        let out = self.apply(Write::Project(
            edits,
            format!("Created node '{resolved_name}'"),
        ))?;
        self.reveal_after_edit(StudioCommand::OpenNode(new_id));
        Ok(out)
    }

    pub(crate) fn workflow_context(&self) -> WorkflowContext {
        let graph = self
            .graph_focused()
            .then(|| self.focused_graph_entity())
            .flatten();
        let rack = match self.focused_deck_kind() {
            Some(
                DeckKind::Rack
                | DeckKind::Effect
                | DeckKind::Sample
                | DeckKind::Pattern
                | DeckKind::Graph,
            ) => self.lenses().track_rack(self.project(), || graph),
            _ => Some(self.selected_rack()),
        };
        let mut ctx = WorkflowContext {
            node: self.selected_node(),
            rack,
            lane: self.selected_lane(),
            effect: None,
            macro_slot: self.macros_focused().then_some(self.macro_ui().slot()),
            mod_target: None,
            send_target: None,
            arrange_step: self.arrange_ui().step,
        };
        if let Some(target) = graph {
            use crate::view::GraphTarget;
            match target {
                GraphTarget::Node(id) => ctx.node = Some(id),
                GraphTarget::Lane(id) => {
                    ctx.lane = Some(id);
                    if let Some(lane) = self.lane(id) {
                        ctx.node = lane
                            .launch
                            .first()
                            .map(|l| l.node)
                            .or_else(|| self.project().lane_nodes(lane).next())
                            .or(ctx.node);
                    }
                }
                GraphTarget::Macro(slot) => ctx.macro_slot = Some(slot),
                GraphTarget::Rack(RackRef::Rack(id)) => {
                    ctx.send_target = self
                        .rack(id)
                        .filter(|rack| rack.role() == RackRole::Return)
                        .map(|rack| rack.id);
                }
                GraphTarget::Rack(RackRef::Master) => {}
                GraphTarget::Effect(device) => ctx.effect = Some(device),
            }
        }
        if self.mixer_canvas_focused() || self.deck_focused() {
            ctx.mod_target = self
                .focused_automatable_control_param()
                .filter(|&address| self.project().validate_address(address).is_ok());
            if let Some(ParamRef::Send { target, .. }) = ctx.mod_target {
                ctx.send_target = Some(target);
            }
            if self.mixer_canvas_focused() {
                if let MixerSlot::Insert(idx) = self.mixer_ui().slot() {
                    ctx.effect = self.mixer_focused_insert(idx);
                }
            } else if let Detail::Effect(device) = self.detail() {
                ctx.effect = Some(device);
            } else if ctx.mod_target.is_none() {
                if let Some(ControlTarget::Effect(device)) =
                    self.selected_control().map(|c| c.target)
                {
                    ctx.effect = Some(device);
                }
            }
        }
        ctx
    }

    pub(crate) fn begin_create(&mut self) -> Result<Outcome> {
        self.clear_entry_state();
        let origin = Some(self.navigation());
        self.open_sheet_overlay(ActiveOverlay::Properties(PropertySheet::create(origin)));
        Ok(self.release_held())
    }

    pub(super) fn create_view(cursor: usize) -> DraftView {
        DraftView {
            title: "NEW · choose an object".into(),
            fields: Vec::new(),
            field: DraftField::Kind,
            field_label: "Create".into(),
            input: DraftInput::Choice,
            text: String::new(),
            replace_on_type: false,
            query: String::new(),
            searching: false,
            candidates: CREATE_CHOICES
                .iter()
                .map(|choice| choice.candidate())
                .collect(),
            selected: Some(cursor),
            scroll_offset: None,
            summary: "Choose a type; the pending form is cancellable and commits once.".into(),
            preview: Vec::new(),
            error: None,
            can_commit: false,
        }
    }

    pub(crate) fn open_workflow_draft(&mut self, draft: WorkflowDraft, origin: Option<Navigation>) {
        let status = draft.kind().title().to_owned();
        self.open_sheet_overlay(ActiveOverlay::Properties(PropertySheet::for_workflow(
            draft, origin,
        )));
        self.set_status(status);
    }

    pub(crate) fn begin_workflow(&mut self, kind: WorkflowKind) -> Result<Outcome> {
        let ctx = self.workflow_context();
        self.begin_workflow_with_context(kind, ctx)
    }

    pub(crate) fn begin_workflow_with_context(
        &mut self,
        kind: WorkflowKind,
        ctx: WorkflowContext,
    ) -> Result<Outcome> {
        self.clear_entry_state();
        let origin = Some(self.navigation());
        let draft = WorkflowDraft::new(kind, self.project(), ctx, self.presets());
        self.open_workflow_draft(draft, origin);
        Ok(self.release_held())
    }

    pub(crate) fn apply_workflow_outcome(&mut self, outcome: WorkflowOutcome) -> Result<Outcome> {
        match outcome {
            WorkflowOutcome::Continue => Ok(Outcome::default()),
            WorkflowOutcome::Cancel => {
                self.cancel_workflow_origin();
                self.apply(AuditionRequest::EndPreview)
            }
            WorkflowOutcome::ChooseSample => self.begin_sample_browser(BrowserTarget::Workflow),
            WorkflowOutcome::BrowseFolder => self.request_workflow_folder(),
            WorkflowOutcome::AuditionPreset(preset_id) => {
                let (name, rack) = match &preset_id {
                    Some(id) => {
                        let preset = self
                            .presets()
                            .entries()
                            .iter()
                            .find(|entry| &entry.id == id)
                            .context("Selected preset is no longer available")?;
                        (preset.name.clone(), preset.patch.clone())
                    }
                    None => {
                        let template = self
                            .overlays()
                            .workflow()
                            .and_then(WorkflowDraft::sound)
                            .context("Sound Rack draft missing")?
                            .rack_template;
                        (
                            template.default_preset_name().into(),
                            RackPatch::from_template(template),
                        )
                    }
                };
                self.apply(AuditionRequest::Preset {
                    preset_id,
                    patch: rack,
                    name,
                })
            }
            WorkflowOutcome::Submit(plan) => match self.commit_workflow(&plan) {
                Ok(outcome) => Ok(outcome),
                Err(error) => Ok(self.authoring_error(error)),
            },
        }
    }

    fn commit_workflow(&mut self, plan: &WorkflowPlan) -> Result<Outcome> {
        plan.validate(self.project())?;
        let mut builder = PlanBuilder {
            ids: self
                .document()
                .fresh_ids(plan.new_object_count())?
                .into_iter(),
            edits: Vec::new(),
            selected: CommittedSelection::default(),
        };
        let label: String = match plan {
            WorkflowPlan::EditLaunchable { lane, entry } => {
                self.restore_workflow_origin();
                let out = self.apply(Action::AddLaunchable {
                    lane: *lane,
                    entry: *entry,
                })?;
                let node_name = self
                    .node(entry.node)
                    .map_or_else(|| format!("Node #{}", entry.node), Node::display_name);
                let lane_name = self
                    .lane(*lane)
                    .map_or("Lane", |l| l.name.as_str())
                    .to_string();
                self.set_status(format!(
                    "Updated '{node_name}' on '{lane_name}' ({:?}, {:+} steps)",
                    entry.phase, entry.offset_steps
                ));
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::FreezeNode {
                node,
                name,
                start,
                length,
            } => {
                self.restore_workflow_origin();
                let out = self.apply(Action::FreezeNode {
                    source: *node,
                    name: Some(name.clone()),
                    start: *start,
                    length: *length,
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Effect { rack, kind } => {
                self.restore_workflow_origin();
                let out = self.apply(Action::AddEffect {
                    rack: *rack,
                    kind: *kind,
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Send {
                source,
                target: ReturnChoice::Existing(ret_id),
                amount,
            } if *amount <= 0.0001 => {
                self.restore_workflow_origin();
                let out = self.apply(Action::SetRackSend {
                    rack: *source,
                    target: *ret_id,
                    amount: None,
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::ZoneImportFolder { rack, folder } => {
                self.restore_workflow_origin();
                let out = self.apply(Action::ZoneImportFolder {
                    rack: Some(*rack),
                    folder: folder.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::SavePreset {
                rack,
                name,
                category,
            } => {
                return self.apply(Request::SaveAsset(
                    crate::controller::dispatch::AssetSave::Draft {
                        rack: *rack,
                        name: name.to_owned(),
                        category: category.to_owned(),
                    },
                ));
            }
            WorkflowPlan::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => {
                self.restore_workflow_origin();
                let out = self.prepare_bounce(
                    Some(*scope),
                    name.clone(),
                    *create_lane,
                    Some(target.clone()),
                )?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Record {
                mode,
                bars,
                name,
                place_in_arrange,
                target,
            } => {
                self.restore_workflow_origin();
                let out = self.apply(Action::StartAudioRecord {
                    mode: Some(*mode),
                    target: Some(target.clone()),
                    place_in_arrange: Some(*place_in_arrange),
                    bars: *bars,
                    name: name.clone(),
                })?;
                return self.finish_workflow_action(out);
            }
            WorkflowPlan::Rack(r) => {
                builder.rack(self, r)?;
                format!("Created Sound Rack '{}'", r.name)
            }
            WorkflowPlan::Lane(l) => {
                builder.lane(self, l)?;
                format!("Created lane '{}'", l.name)
            }
            WorkflowPlan::Place(p) | WorkflowPlan::PlacedLane(p) => {
                builder.placement(self, p)?;
                "Created workflow objects in one transaction".into()
            }
            WorkflowPlan::Section {
                id,
                instance,
                name,
                start_step,
                length_steps,
                conductor,
            } => {
                let sec_id = builder.existing_or_new(*id)?;
                // Editing a section keeps its section values and items while updating name,
                // length, and ConductorSlots (key, harmony, tempo, feel).
                let carried = id.and_then(|edited| {
                    self.project()
                        .sections
                        .iter()
                        .find(|section| section.id == edited)
                        .cloned()
                });
                builder.edits.push(Edit::PutSection {
                    section: Section {
                        id: sec_id,
                        name: name.clone(),
                        length_steps: *length_steps,
                        conductor: conductor.clone(),
                        ..carried.unwrap_or_else(|| Section::new(sec_id, "", *length_steps))
                    },
                });
                // An instance that is moved keeps what it plays of its own.
                let moved = instance.and_then(|moved| {
                    self.project()
                        .instances
                        .iter()
                        .find(|existing| existing.id == moved)
                        .cloned()
                });
                let placed = match moved {
                    Some(existing) => SectionInstance {
                        start_step: *start_step,
                        ..existing
                    },
                    None => SectionInstance::new(builder.id()?, sec_id, *start_step),
                };
                builder.edits.push(Edit::PutInstance { instance: placed });
                builder.selected.section_start = Some(*start_step);
                if id.is_some() {
                    format!("Updated section {name}")
                } else {
                    format!("Created section {name}")
                }
            }
            WorkflowPlan::BusRack { name, role, output } => {
                let id = builder.id()?;
                let mut rack = match role {
                    RackRole::Return => Rack::return_rack(id, name.clone()),
                    _ => Rack::bus(id, name.clone()),
                };
                if rack.role() == RackRole::Bus {
                    rack.out.output = *output;
                }
                builder.edits.push(Edit::CreateRack { rack });
                builder.selected.rack = Some(RackRef::Rack(id));
                format!("Created {} Rack {name}", role.label())
            }
            WorkflowPlan::Send {
                source,
                target,
                amount,
            } => {
                let ret_id = match target {
                    ReturnChoice::Existing(id) => *id,
                    ReturnChoice::New { name } => {
                        let id = builder.id()?;
                        builder.edits.push(Edit::CreateRack {
                            rack: Rack::return_rack(id, name.clone()),
                        });
                        id
                    }
                };
                crate::controller::dispatch::push_rack_send(
                    self.project(),
                    *source,
                    ret_id,
                    Some(*amount),
                    &mut builder.edits,
                )?;
                builder.selected.rack = Some(RackRef::Rack(*source));
                "Updated Rack send".into()
            }
            WorkflowPlan::Duck {
                id,
                name,
                source_lane,
                target,
                depth,
                recovery_ms,
            } => {
                let duck_id = builder.existing_or_new(*id)?;
                builder.edits.push(Edit::PutDuck {
                    duck: Duck {
                        id: duck_id,
                        name: name.clone(),
                        source_lane: *source_lane,
                        target: *target,
                        depth: *depth,
                        recovery_ms: *recovery_ms,
                    },
                });
                builder.selected.rack = Some(*target);
                if id.is_some() {
                    format!("Updated duck {name}")
                } else {
                    format!("Created duck {name}")
                }
            }
            WorkflowPlan::Modulation {
                id,
                name,
                node,
                target,
            } => {
                let node_id = match node {
                    ModNodeChoice::Existing(nid) => *nid,
                    ModNodeChoice::NewValues { name: node_name } => {
                        let nid = builder.id()?;
                        builder.edits.push(Edit::PutNode {
                            node: Node {
                                id: nid,
                                name: node_name.clone(),
                                body: super::pattern::InlineCurve::Control.body(),
                            },
                        });
                        nid
                    }
                };
                let mod_id = builder.existing_or_new(*id)?;
                crate::controller::dispatch::push_modulation(
                    self.project(),
                    Modulation {
                        id: mod_id,
                        name: name.clone(),
                        node: node_id,
                        target: *target,
                    },
                    &mut builder.edits,
                );
                if id.is_some() {
                    format!("Updated modulation {name}")
                } else {
                    format!("Created modulation {name}")
                }
            }
        };
        ensure!(
            builder.ids.len() == 0,
            "Plan did not materialize every reserved object"
        );
        let selected = builder.selected;
        let committed = self.apply(Write::Project(builder.edits, label))?;
        let outcome = self.finish_workflow_action(committed)?;
        let stay_in_graph = self.graph_focused()
            && matches!(
                plan,
                WorkflowPlan::Send { .. }
                    | WorkflowPlan::Duck { .. }
                    | WorkflowPlan::Modulation { .. }
            );
        if stay_in_graph {
            return Ok(outcome);
        }
        if let Some(id) = selected.placement {
            self.show_workspace(Workspace::Arrange);
            if self.reveal_after_edit(StudioCommand::OpenPlacement(id))
                && selected.new_node
                && matches!(plan, WorkflowPlan::PlacedLane(_))
            {
                if let Some(node) = selected.node {
                    if self.reveal_after_edit(StudioCommand::OpenNode(node)) {
                        self.set_status("Lane created · click or drag to write notes");
                    }
                }
            }
        } else if let Some(id) = selected.lane {
            self.reveal_after_edit(StudioCommand::InspectLane(id));
        } else if let Some(rack_ref) = selected.rack {
            self.reveal_after_edit(StudioCommand::OpenRack(rack_ref));
        } else if let Some(start_step) = selected.section_start {
            self.show_workspace(Workspace::Arrange);
            self.move_score_cursor(None, start_step);
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::CREATE_CHOICES;
    use crate::{App, WorkflowKind};
    use cadence_core::material::Project;
    use std::collections::HashSet;

    #[test]
    fn creation_shortcuts_and_rows_open_the_same_draft() {
        use crate::{KeyCode, KeyEvent, KeyModifiers};
        const RESERVED: [char; 3] = ['j', 'k', '/'];
        let project = Project::demo();
        let mut menu = crate::drafts::PropertySheet::create(None);
        let mut seen = HashSet::new();
        for (index, choice) in CREATE_CHOICES.iter().enumerate() {
            let (key, label, detail) = (choice.key, choice.label, choice.detail);
            let lower = key.to_ascii_lowercase();
            assert_eq!(key, lower, "Create menu '{label}' key must be lowercase");
            assert!(
                !RESERVED.contains(&lower),
                "Create menu '{label}' key '{key}' collides with {RESERVED:?}"
            );
            assert!(
                seen.insert(lower),
                "Create menu has duplicate shortcut '{key}' on '{label}'"
            );
            assert!(
                !label.is_empty() && !detail.is_empty(),
                "Create menu entry '{key}' must have a non-empty label and description"
            );
            assert!(menu.select_candidate(&project, index));
            for code in [KeyCode::Enter, KeyCode::Char(key)] {
                let action = menu.handle_key(&project, KeyEvent::new(code, KeyModifiers::NONE));
                assert!(
                    matches!(action, crate::drafts::SheetAction::Create(selected) if selected == choice.value)
                );
            }
        }
        assert!(CREATE_CHOICES
            .iter()
            .any(|choice| choice.label == "Section"));
    }

    #[test]
    fn bounce_and_record_sheets_offer_immediate_capture_and_target_settings() {
        let mut app = App::new_in_memory(Project::demo(), "wf-spot.json".into()).unwrap();

        app.open_bounce_dialog().unwrap();
        assert_eq!(app.mode_name(), "WORKFLOW");
        assert_eq!(
            app.overlays().workflow().map(|w| w.kind()),
            Some(WorkflowKind::Bounce)
        );
        let bounce = app.authoring_view().unwrap();
        assert_eq!(app.status(), WorkflowKind::Bounce.title());
        assert_eq!(
            bounce.candidates[bounce.selected.unwrap()].label,
            "Bounce now"
        );
        assert!(bounce
            .candidates
            .iter()
            .any(|item| item.label == "Arrange lane"));

        app.open_record_dialog().unwrap();
        assert_eq!(app.mode_name(), "WORKFLOW");
        assert_eq!(
            app.overlays().workflow().map(|w| w.kind()),
            Some(WorkflowKind::Record)
        );
        let record = app.authoring_view().unwrap();
        assert_eq!(app.status(), WorkflowKind::Record.title());
        assert_eq!(
            record.candidates[record.selected.unwrap()].label,
            "Record now"
        );
        assert!(record
            .candidates
            .iter()
            .any(|item| item.label == "Change target"));
    }

    #[test]
    fn visit_stage_and_new_inline_inputs_get_distinct_ids_in_one_transaction() {
        use crate::drafts::DraftSubmission;
        use crate::{Action, DeckKind, MaterialEditScope, NodeBody, TransformOp};

        let original = Project::demo();
        let visit = original.instances[0].id;
        let source = original.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(original.clone(), "inline.json".into()).unwrap();
        app.apply(Action::SelectNode { node: source }).unwrap();
        let tile = app.layout().find_kind(DeckKind::Pattern).unwrap();
        app.apply_pointer_op(crate::pointer::MaterialOp::SetMaterialEditScope {
            tile,
            scope: MaterialEditScope::ThisVisit(visit),
        })
        .unwrap();
        let main = original.lanes[2].placements[0].node;
        app.commit_authoring(DraftSubmission {
            target: Some(source),
            wrap: None,
            name: original.node(source).unwrap().name.clone(),
            body: NodeBody::Apply {
                op: TransformOp::Mask,
                main,
                side: vec![super::super::form::INLINE_SIDE_PLACEHOLDER_ID],
                bypassed: false,
            },
            inline_sides: vec![(
                0,
                NodeBody::Rhythm {
                    steps: vec![true, false],
                },
            )],
        })
        .unwrap();
        let project = app.project();
        assert_eq!(project.nodes.len(), original.nodes.len() + 2);
        let [(authored, replacement)] = project.instances[0].node_overrides.as_slice() else {
            panic!("expected a visit stage override")
        };
        assert_eq!(*authored, source);
        let stage = project.node(*replacement).unwrap();
        assert!(stage.name.is_none());
        let NodeBody::Apply { side, .. } = &stage.body else {
            panic!("missing mask")
        };
        assert!(matches!(
            project.node(side[0]).unwrap().body,
            NodeBody::Rhythm { .. }
        ));
        assert_eq!(project.node(source), original.node(source));
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &original);
    }

    #[test]
    fn commit_authoring_wraps_control_with_inline_side_curve_and_variation_atomically() {
        use crate::drafts::{Draft, DraftOutcome};
        use crate::{Action, ChainSite, KeyCode, KeyEvent, KeyModifiers, NodeBody, TransformOp};

        let mut app = App::new_in_memory(Project::demo(), "author-commit.json".into()).unwrap();
        let placement_id = app.project().lanes[0].placements[0].id;
        let orig_node = app.project().lanes[0].placements[0].node;
        let site = ChainSite::Placement(placement_id);

        // 1. Wrap Placement with Control + newly allocated inline Values curve in one transaction.
        let mut draft = Draft::wrap_control(
            app.project(),
            site,
            orig_node,
            "Placement".into(),
            Some("cutoff".into()),
        );
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        // Move to "+ New inline control curve" (last reference candidate) and submit.
        let count = draft.view(app.project()).candidates.len();
        for _ in 0..count {
            draft.handle_key(app.project(), key(KeyCode::Down));
        }
        let DraftOutcome::Submit(sub) = draft.handle_key(
            app.project(),
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        ) else {
            panic!("Control wrap submission failed: {:?}", draft.input.error);
        };
        assert_eq!(sub.name, None);
        assert_eq!(sub.inline_sides.len(), 1);

        let before_nodes = app.project().nodes.len();
        app.commit_authoring(sub).unwrap();
        // Both unnamed Control stage AND unnamed side Values curve survive GC at 1 pointer each.
        assert_eq!(app.project().nodes.len(), before_nodes + 2);
        let new_head = app.project().lanes[0].placements[0].node;
        assert_ne!(new_head, orig_node);
        let head_node = app.node(new_head).expect("new Control node exists");
        assert!(head_node.name.is_none());
        let NodeBody::Apply {
            op: TransformOp::Control { ref target },
            main,
            ref side,
            ..
        } = head_node.body
        else {
            panic!("expected Apply(Control), got {:?}", head_node.body);
        };
        assert_eq!(target, "cutoff");
        assert_eq!(main, orig_node);
        assert_eq!(side.len(), 1);
        let side_node = app.node(side[0]).expect("inline side curve survived GC");
        assert!(side_node.name.is_none());
        assert!(matches!(side_node.body, NodeBody::Values { .. }));

        // Single Undo removes both unnamed nodes and restores the original placement head.
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project().lanes[0].placements[0].node, orig_node);
        assert_eq!(app.project().nodes.len(), before_nodes);

        // 2. Wrap Placement with an unnamed inline Variation node.
        let mut var_draft = Draft::wrap(app.project(), site, orig_node, "Placement".into());
        var_draft.handle_key(app.project(), key(KeyCode::Char('a')));
        let DraftOutcome::Submit(var_sub) = var_draft.handle_key(
            app.project(),
            KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL),
        ) else {
            panic!(
                "Variation wrap submission failed: {:?}",
                var_draft.input.error
            );
        };
        assert_eq!(var_sub.name, None);
        app.commit_authoring(var_sub).unwrap();
        let var_head = app.project().lanes[0].placements[0].node;
        let var_node = app.node(var_head).expect("Variation node survived GC");
        assert!(var_node.name.is_none());
        assert!(matches!(
            var_node.body,
            NodeBody::Variation { base, ref changes } if base == orig_node && changes.is_empty()
        ));
    }

    #[test]
    fn commit_workflows_create_placed_lane_conductor_section_duck_and_score_modulation() {
        use crate::{KeyCode, KeyEvent, KeyModifiers, ParamRef, VoiceSlotParam};

        let mut project = Project::demo();
        let next_free_step = project
            .instances
            .iter()
            .filter_map(|i| {
                project
                    .section(i.section)
                    .map(|s| i.start_step + s.length_steps)
            })
            .max()
            .unwrap_or(0);
        project.bars = (project.bar_map().bars_covering(u64::from(next_free_step)) + 8)
            .max(project.bars.get())
            .try_into()
            .unwrap();
        let mut app = App::new_in_memory(project, "wf-commit.json".into()).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let ctrl_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);

        // 1. PlacedLane creates an unnamed inline Notes node + lane + placement and stays in modeless STUDIO.
        let lanes_before = app.project().lanes.len();
        app.begin_workflow(WorkflowKind::PlacedLane).unwrap();
        app.handle_property_sheet(ctrl_enter).unwrap();
        assert_eq!(app.project().lanes.len(), lanes_before + 1);
        assert_eq!(app.mode_name(), "STUDIO");
        let new_lane = app.project().lanes.last().unwrap();
        assert_eq!(new_lane.placements.len(), 1);
        let inline_notes = app
            .node(new_lane.placements[0].node)
            .expect("inline Notes node survives GC");
        assert!(inline_notes.name.is_none());

        // 2. Section + EditSection commit and preserve all 4 ConductorSlots (key, harmony, tempo, feel).
        app.apply(crate::Cursor::Score(None, next_free_step));
        let sections_before = app.project().sections.len();
        app.begin_workflow(WorkflowKind::Section).unwrap();
        // Step through Name -> Start -> Duration -> SectionKey -> SectionHarmony -> SectionTempo -> SectionFeel.
        for _ in 0..3 {
            app.handle_property_sheet(key(KeyCode::Enter)).unwrap();
        }
        for c in "F major".chars() {
            app.handle_property_sheet(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_property_sheet(key(KeyCode::Enter)).unwrap(); // accept Key -> Harmony
        app.handle_property_sheet(key(KeyCode::Enter)).unwrap(); // accept Harmony -> Tempo
        for c in "132".chars() {
            app.handle_property_sheet(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_property_sheet(key(KeyCode::Enter)).unwrap(); // accept Tempo -> Feel
        for c in "15%".chars() {
            app.handle_property_sheet(key(KeyCode::Char(c))).unwrap();
        }
        app.handle_property_sheet(ctrl_enter).unwrap();
        assert_eq!(
            app.project().sections.len(),
            sections_before + 1,
            "Section commit failed: {}",
            app.status()
        );
        let sec = app.project().sections.last().unwrap().clone();
        assert_eq!(sec.conductor.key.as_ref().map(|k| k.root_midi), Some(65));
        assert_eq!(sec.conductor.tempo, Some(132.0));
        assert!(sec.conductor.feel.is_some_and(|f| (f - 0.15).abs() < 1e-4));

        // Round-trip through EditSection without modifying conductor fields.
        app.begin_workflow(WorkflowKind::EditSection(sec.id))
            .unwrap();
        app.handle_property_sheet(ctrl_enter).unwrap();
        let edited = app.project().section(sec.id).unwrap();
        assert_eq!(edited.conductor, sec.conductor);

        // 3. Duck commits cleanly with `source_lane`.
        let ducks_before = app.project().ducks.len();
        app.begin_workflow(WorkflowKind::Duck).unwrap();
        app.handle_property_sheet(ctrl_enter).unwrap();
        assert_eq!(app.project().ducks.len(), ducks_before + 1);
        let duck = app.project().ducks.last().unwrap();
        assert!(app.lane(duck.source_lane).is_some());

        // 4. Modulation commits a Score `ParamRef::Lane` target atomically.
        let mods_before = app.project().modulations.len();
        let lane_target = ParamRef::Lane {
            lane: app.project().lanes[0].id,
            slot: VoiceSlotParam::Dynamics,
        };
        let mut ctx = app.workflow_context();
        ctx.mod_target = Some(lane_target);
        app.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            .unwrap();
        app.handle_property_sheet(ctrl_enter).unwrap();
        assert_eq!(app.project().modulations.len(), mods_before + 1);
        assert_eq!(
            app.project().modulations.last().unwrap().target,
            lane_target
        );
    }
}
