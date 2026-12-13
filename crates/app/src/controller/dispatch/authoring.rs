//! Single-use submissions from an authoring sheet. Compound object creation
//! shares one identity allocator and one publication with its nested objects.
use super::*;
use crate::document::SongEdit;
use crate::drafts::{
    DraftSubmission, LaneChoice, LaneSpec, ModNodeChoice, NodeChoice, PlacementSpec, RackChoice,
    RackSpec, ReturnChoice, WorkflowPlan,
};
use crate::workspace::{EditFocus, PlacementVisit, Visit};

pub(in crate::controller) enum Submission {
    Material(DraftSubmission),
    Workflow(Box<WorkflowPlan>),
}

pub(super) enum Plan {
    Author(SongOp),
    Session(SessionOp),
    Hardware(HardwareOp),
    Save(AssetSave),
    Write(SongEdit),
}

/// A compound workflow can introduce a rack, lane and placement. Allocate
/// each identity when its object is admitted to the transaction.
struct PlanBuilder<'a> {
    ids: document::TransactionIds,
    edits: Vec<Edit>,
    destination: Option<EditFocus>,
    assets: &'a mut AssetCatalogs,
    io: &'a dyn HostIo,
}

impl PlanBuilder<'_> {
    fn node(&mut self, choice: &NodeChoice) -> Result<Id> {
        match choice {
            NodeChoice::Existing(id) => Ok(*id),
            NodeChoice::NewNotes { name, length } => {
                let id = self.ids.allocate()?;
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
                Ok(id)
            }
        }
    }

    fn rack(&mut self, spec: &RackSpec) -> Result<Id> {
        let patch = self
            .assets
            .materialize_sound_choice(self.io, &spec.sound, true)?;
        let id = self.ids.allocate()?;
        let mut rack = Rack::voice(id, spec.name.clone(), patch);
        rack.out.output = spec.output;
        self.edits.push(Edit::CreateRack { rack });
        self.destination = Some(EditFocus::Visit(Visit::Rack(RackRef::Rack(id))));
        Ok(id)
    }

    fn lane(&mut self, spec: &LaneSpec) -> Result<Id> {
        let rack = match &spec.rack {
            RackChoice::Existing(id) => *id,
            RackChoice::New(spec) => self.rack(spec)?,
        };
        let id = self.ids.allocate()?;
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
        self.destination = Some(EditFocus::Visit(Visit::LaneRack(id)));
        Ok(id)
    }

    fn placement(&mut self, spec: &PlacementSpec) -> Result<()> {
        let node = self.node(&spec.node)?;
        let lane = match &spec.lane {
            LaneChoice::Existing(id) => *id,
            LaneChoice::New(spec) => self.lane(spec)?,
        };
        let id = self.ids.allocate()?;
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
        self.destination = Some(EditFocus::Visit(Visit::Placement(PlacementVisit::Named(
            id,
        ))));
        Ok(())
    }
}

impl Submission {
    pub(super) fn prepare(
        self,
        document: &Document,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
        graph: bool,
    ) -> Result<Plan> {
        match self {
            Self::Workflow(plan) => plan.prepare(document, assets, io, graph),
            Self::Material(submission) => document.author_material(submission).map(Plan::Write),
        }
    }
}

impl WorkflowPlan {
    fn prepare(
        &self,
        document: &Document,
        assets: &mut AssetCatalogs,
        io: &dyn HostIo,
        graph: bool,
    ) -> Result<Plan> {
        let project = document.authored_project();
        self.validate(project)?;
        let mut builder = PlanBuilder {
            ids: document.transaction_ids(),
            edits: Vec::new(),
            destination: None,
            assets,
            io,
        };
        let label: String = match self {
            Self::EditLaunchable { lane, entry } => {
                return Ok(Plan::Author(
                    ScoreEdit::AddLaunchable {
                        lane: *lane,
                        entry: *entry,
                    }
                    .into(),
                ))
            }
            Self::FreezeNode {
                node,
                name,
                start,
                length,
            } => {
                return Ok(Plan::Author(
                    MaterialEdit::FreezeNode {
                        source: *node,
                        name: Some(name.clone()),
                        start: *start,
                        length: *length,
                    }
                    .into(),
                ))
            }
            Self::Effect { rack, kind } => {
                return Ok(Plan::Author(
                    RackOp::AddEffect {
                        rack: *rack,
                        kind: *kind,
                    }
                    .into(),
                ))
            }
            Self::Send {
                source,
                target: ReturnChoice::Existing(target),
                amount,
            } => {
                return Ok(Plan::Author(
                    RackOp::SetRackSend {
                        rack: *source,
                        target: *target,
                        amount: (*amount > 0.0001).then_some(*amount),
                    }
                    .into(),
                ))
            }
            Self::ZoneImportFolder { rack, folder } => {
                return Ok(Plan::Author(
                    RackOp::ZoneImportFolder {
                        rack: Some(*rack),
                        folder: folder.clone(),
                    }
                    .into(),
                ))
            }
            Self::SavePreset {
                rack,
                name,
                category,
            } => {
                return Ok(Plan::Save(AssetSave::Draft {
                    rack: *rack,
                    name: name.to_owned(),
                    category: category.to_owned(),
                }))
            }
            Self::Bounce {
                scope,
                name,
                create_lane,
                target,
            } => {
                return Ok(Plan::Session(SessionOp::Bounce {
                    scope: Some(*scope),
                    name: name.clone(),
                    create_lane: *create_lane,
                    target: Some(target.clone()),
                }))
            }
            Self::Record {
                mode,
                bars,
                name,
                place_in_arrange,
                target,
            } => {
                return Ok(Plan::Hardware(HardwareOp::StartAudioRecord(
                    StartRecordingOpts {
                        mode: Some(*mode),
                        target: Some(target.clone()),
                        place_in_arrange: Some(*place_in_arrange),
                        bars: *bars,
                        name: name.clone(),
                    },
                )))
            }
            WorkflowPlan::Rack(r) => {
                builder.rack(r)?;
                format!("Created Sound Rack '{}'", r.name)
            }
            WorkflowPlan::Lane(l) => {
                builder.lane(l)?;
                format!("Created lane '{}'", l.name)
            }
            WorkflowPlan::Place(p) | WorkflowPlan::PlacedLane(p) => {
                builder.placement(p)?;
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
                let sec_id = id.map_or_else(|| builder.ids.allocate(), Ok)?;
                // Editing a section keeps its section values and items while updating name,
                // length, and ConductorSlots (key, harmony, tempo, feel).
                let carried = id.and_then(|edited| {
                    project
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
                    project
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
                    None => SectionInstance::new(builder.ids.allocate()?, sec_id, *start_step),
                };
                builder.edits.push(Edit::PutInstance { instance: placed });
                builder.destination = Some(EditFocus::Visit(Visit::Section {
                    id: sec_id,
                    focus: false,
                }));
                if id.is_some() {
                    format!("Updated section {name}")
                } else {
                    format!("Created section {name}")
                }
            }
            WorkflowPlan::BusRack { name, role, output } => {
                let id = builder.ids.allocate()?;
                let mut rack = match role {
                    RackRole::Return => Rack::return_rack(id, name.clone()),
                    _ => Rack::bus(id, name.clone()),
                };
                if rack.role() == RackRole::Bus {
                    rack.out.output = *output;
                }
                builder.edits.push(Edit::CreateRack { rack });
                builder.destination = Some(EditFocus::Visit(Visit::Rack(RackRef::Rack(id))));
                format!("Created {} Rack {name}", role.label())
            }
            WorkflowPlan::Send {
                source,
                target: ReturnChoice::New { name },
                amount,
            } => {
                let ret_id = builder.ids.allocate()?;
                builder.edits.push(Edit::CreateRack {
                    rack: Rack::return_rack(ret_id, name.clone()),
                });
                super::push_rack_send(project, *source, ret_id, Some(*amount), &mut builder.edits)?;
                if !graph {
                    builder.destination =
                        Some(EditFocus::Visit(Visit::Rack(RackRef::Rack(*source))));
                }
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
                let duck_id = id.map_or_else(|| builder.ids.allocate(), Ok)?;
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
                if !graph {
                    builder.destination = Some(EditFocus::Visit(Visit::Rack(*target)));
                }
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
                        let nid = builder.ids.allocate()?;
                        builder.edits.push(Edit::PutNode {
                            node: Node {
                                id: nid,
                                name: node_name.clone(),
                                body: crate::drafts::pattern::InlineCurve::Control.body(),
                            },
                        });
                        nid
                    }
                };
                let mod_id = id.map_or_else(|| builder.ids.allocate(), Ok)?;
                super::push_modulation(
                    project,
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

        let mut edit = SongEdit::new(builder.edits, label);
        if let Some(destination) = builder.destination {
            edit = edit.focus(destination);
        }
        Ok(Plan::Write(edit))
    }
}

#[cfg(test)]
mod tests {
    use crate::{App, WorkflowKind};
    use cadence_core::material::Project;

    #[test]
    fn bounce_and_record_sheets_offer_immediate_capture_and_target_settings() {
        let mut app = App::new_in_memory(Project::demo(), "wf-spot.json".into()).unwrap();

        app.studio(crate::StudioCommand::Workflow(
            crate::drafts::WorkflowKind::Bounce,
        ))
        .unwrap();
        assert_eq!(app.bindings().mode_name(), "WORKFLOW");
        assert_eq!(
            app.editor().overlays().workflow().map(|w| w.kind()),
            Some(WorkflowKind::Bounce)
        );
        let bounce = app.projection(&Default::default()).authoring().unwrap();
        assert_eq!(app.status(), WorkflowKind::Bounce.title());
        assert_eq!(
            bounce.candidates[bounce.selected.unwrap()].label,
            "Bounce now"
        );
        assert!(bounce
            .candidates
            .iter()
            .any(|item| item.label == "Arrange lane"));

        app.studio(crate::StudioCommand::Workflow(
            crate::drafts::WorkflowKind::Record,
        ))
        .unwrap();
        assert_eq!(app.bindings().mode_name(), "WORKFLOW");
        assert_eq!(
            app.editor().overlays().workflow().map(|w| w.kind()),
            Some(WorkflowKind::Record)
        );
        let record = app.projection(&Default::default()).authoring().unwrap();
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
        let lanes_before = app.document().project().lanes.len();
        app.studio(crate::StudioCommand::Workflow(WorkflowKind::PlacedLane))
            .unwrap();
        app.key(ctrl_enter).unwrap();
        assert_eq!(app.document().project().lanes.len(), lanes_before + 1);
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        let new_lane = app.document().project().lanes.last().unwrap();
        assert_eq!(new_lane.placements.len(), 1);
        let inline_notes = app
            .document()
            .project()
            .node(new_lane.placements[0].node)
            .expect("inline Notes node survives GC");
        assert!(inline_notes.name.is_none());

        // 2. Section + EditSection commit and preserve all 4 ConductorSlots (key, harmony, tempo, feel).
        app.view(crate::Cursor::Score(None, next_free_step))
            .unwrap();
        let sections_before = app.document().project().sections.len();
        app.studio(crate::StudioCommand::Workflow(WorkflowKind::Section))
            .unwrap();
        // Step through Name -> Start -> Duration -> SectionKey -> SectionHarmony -> SectionTempo -> SectionFeel.
        for _ in 0..3 {
            app.key(key(KeyCode::Enter)).unwrap();
        }
        for c in "F major".chars() {
            app.key(key(KeyCode::Char(c))).unwrap();
        }
        app.key(key(KeyCode::Enter)).unwrap(); // accept Key -> Harmony
        app.key(key(KeyCode::Enter)).unwrap(); // accept Harmony -> Tempo
        for c in "132".chars() {
            app.key(key(KeyCode::Char(c))).unwrap();
        }
        app.key(key(KeyCode::Enter)).unwrap(); // accept Tempo -> Feel
        for c in "15%".chars() {
            app.key(key(KeyCode::Char(c))).unwrap();
        }
        app.key(ctrl_enter).unwrap();
        assert_eq!(
            app.document().project().sections.len(),
            sections_before + 1,
            "Section commit failed: {}",
            app.status()
        );
        let sec = app.document().project().sections.last().unwrap().clone();
        assert_eq!(sec.conductor.key.as_ref().map(|k| k.root_midi), Some(65));
        assert_eq!(sec.conductor.tempo, Some(132.0));
        assert!(sec.conductor.feel.is_some_and(|f| (f - 0.15).abs() < 1e-4));

        // Round-trip through EditSection without modifying conductor fields.
        app.studio(crate::StudioCommand::Workflow(WorkflowKind::EditSection(
            sec.id,
        )))
        .unwrap();
        app.key(ctrl_enter).unwrap();
        let edited = app.document().project().section(sec.id).unwrap();
        assert_eq!(edited.conductor, sec.conductor);

        // 3. Duck commits cleanly with `source_lane`.
        let ducks_before = app.document().project().ducks.len();
        app.studio(crate::StudioCommand::Workflow(WorkflowKind::Duck))
            .unwrap();
        app.key(ctrl_enter).unwrap();
        assert_eq!(app.document().project().ducks.len(), ducks_before + 1);
        let duck = app.document().project().ducks.last().unwrap();
        assert!(app.document().project().lane(duck.source_lane).is_some());

        // 4. Modulation commits a Score `ParamRef::Lane` target atomically.
        let mods_before = app.document().project().modulations.len();
        let lane_target = ParamRef::Lane {
            lane: app.document().project().lanes[0].id,
            slot: VoiceSlotParam::Dynamics,
        };
        crate::pointer::choose_petal(
            &mut app,
            crate::RadialTarget::FocusedParam {
                address: lane_target,
            },
            |cmd| matches!(cmd,crate::RadialCommand::AttachModulation{address,..}if *address==lane_target),
        );
        app.key(ctrl_enter).unwrap();
        assert_eq!(app.document().project().modulations.len(), mods_before + 1);
        assert_eq!(
            app.document().project().modulations.last().unwrap().target,
            lane_target
        );
    }
}
