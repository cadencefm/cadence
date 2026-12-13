//! Selected material and Score groups are planned against the authored
//! document. Selection changes follow successful publication.
mod notes;
mod phrase;
mod stage;
use super::EditDecision;
use crate::document::SongEdit;
use crate::editing::{
    insert_voice_into_step_events, remove_midis_from_step_events, step_voices_sorted_in_key,
};
use crate::selection::{pitch_bounds, CopiedNoteVoice, CopiedPlacementItem};
use crate::workspace::{EditFocus, MaterialContext, PlacementVisit, Visit};
use crate::*;
use cadence_core::material::{SheetEdits, MAX_BARS};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(crate) enum GroupOperation {
    Move,
    Duplicate,
}

pub(in crate::controller) enum SelectionEdit {
    ControlTransform {
        site: ChainSite,
        rack: Id,
        target: InstrumentParam,
        curve: Option<Id>,
    },
    Unlink(Vec<crate::view::GraphCable>),
    Stage(editing::StageEdit),
    Song {
        change: song_props::SongChange,
        repeat: bool,
    },
    ExactNote {
        target: editing::NoteTarget,
        field: editing::NoteField,
        native: f32,
    },
    ExactValue {
        node: Id,
        step: usize,
        unit: ValueUnit,
        value: f32,
    },
    RenamePin {
        rack: Id,
        pin_index: usize,
        target: cadence_core::params::InstrumentParam,
        label: String,
    },
    RenameNode {
        node: Id,
        name: String,
    },
    DuckField {
        id: Id,
        field: crate::DuckField,
        edit: crate::controls::DuckEdit,
    },
    Phrase(phrase_bloom::PhraseEdit),
    Step {
        node: Id,
        step: usize,
        change: editing::StepEdit,
    },
    PaintNote {
        step: usize,
        midi: u8,
        gate: Option<f32>,
    },
    MoveNote {
        operation: GroupOperation,
        from: pointer::PatternNoteSource,
        to_step: usize,
        to_midi: u8,
    },
    Voice {
        step: usize,
        voice: usize,
        change: editing::VoiceAdjustment,
    },
    ValuePoint {
        index: usize,
        value: f32,
    },
    DeleteVoice {
        step: usize,
        voice: usize,
        midi: Option<u8>,
    },
    AddLane,
    ForkGroove(Id, Box<cadence_core::filter_patterns::FilterEnvPreset>),
    Groove(Id, u8, String),
    Launch {
        lane: Id,
        node: Option<Id>,
    },
    Repatch {
        rack: Id,
        zone: u16,
        cable: u16,
        to: u16,
        port: InPort,
    },
    ReplacePlacement {
        placement: Id,
        node: Id,
    },
    ClearExceptions(Id),
    VaryPlacement(Id),
    ForkPlacement(Id),
    CreatePlacement {
        lane: Id,
        step: u32,
    },
    PlaceNode {
        lane: Id,
        node: Id,
        step: u32,
    },
    DuplicatePlacement {
        placement: Id,
        source: Option<(Id, u32)>,
        lane: Option<Id>,
        step: Option<u32>,
    },
    DeleteMaterial,
    DeletePlacements,
    DuplicateMaterial,
    DuplicatePlacements,
    Notes {
        delta_step: isize,
        delta_midi: i16,
        operation: GroupOperation,
    },
    Placements {
        items: Vec<(Id, usize, u32)>,
        delta_lane: isize,
        delta_steps: i64,
        operation: GroupOperation,
    },
}

pub(super) struct SelectionPlan<'a> {
    pub(super) document: &'a Document,
    pub(super) workspace: &'a workspace::Workspace,
    pub(super) material: MaterialContext<'a>,
    drag: PointerDragSession,
}

impl<'a> SelectionPlan<'a> {
    pub(super) fn new(
        document: &'a Document,
        workspace: &'a workspace::Workspace,
        drag: PointerDragSession,
    ) -> Self {
        Self {
            document,
            workspace,
            material: workspace.material_context(document.authored_project()),
            drag,
        }
    }

    pub(super) fn plan(&self, edit: SelectionEdit) -> Result<EditDecision> {
        use SelectionEdit::*;
        match edit {
            ControlTransform {
                site,
                rack,
                target,
                curve,
            } => Ok(EditDecision::Write(
                self.document.add_control(site, rack, target, curve)?,
            )),
            Unlink(cables) => Ok(EditDecision::Write(
                self.document.unlink_graph_cables(&cables)?,
            )),
            Stage(op) => self.stage(op),
            Song { change, repeat } => {
                use crate::document::CoalesceKey;
                use crate::song_props::SongChange;
                let (plan, key) = match change {
                    SongChange::Meter(ts) => (
                        self.document.apply_set_time_signature(ts)?,
                        CoalesceKey::SongTimeSignature,
                    ),
                    SongChange::Key(root, scale) => (
                        self.document.apply_set_key(root, scale)?,
                        CoalesceKey::SongKey,
                    ),
                    SongChange::Bars(bars) => {
                        (self.document.apply_set_bars(bars)?, CoalesceKey::SongBars)
                    }
                };
                Ok(EditDecision::Write(plan.gesture(key, repeat)))
            }

            ExactNote {
                target,
                field,
                native,
            } => {
                let edit = target.plan(self.document, self.workspace, field, native)?;
                Ok(EditDecision::Write(
                    SongEdit::single(self.document, edit).material(),
                ))
            }
            ExactValue {
                node,
                step,
                unit,
                value,
            } => {
                ensure!(
                    self.document
                        .authored_project()
                        .node(node)
                        .is_some_and(|n| matches!(&n.body,NodeBody::Values{unit:u,..} if *u==unit)),
                    "The value source changed. Reopen the field."
                );
                Ok(EditDecision::Write(
                    self.document
                        .apply_set_value(node, step as u32, Some(value))?
                        .material(),
                ))
            }
            RenameNode { node, name } => Ok(EditDecision::Write(
                self.document
                    .apply_rename_node(node, Some(name))?
                    .material(),
            )),
            RenamePin {
                rack,
                pin_index,
                target,
                label,
            } => {
                let pin = self
                    .document
                    .authored_project()
                    .voice_patch(rack)
                    .and_then(|patch| patch.panel_pins().get(pin_index))
                    .context("Quick Panel pin missing")?;
                ensure!(
                    pin.target == target,
                    "Pin target changed. Reopen the field."
                );
                let edit = Edit::PinPanelControl {
                    rack,
                    pin: cadence_core::rack::PanelPin {
                        target,
                        label: label.clone(),
                    },
                    index: Some(pin_index),
                };
                Ok(EditDecision::Write(SongEdit::new(
                    vec![edit],
                    format!("Renamed Quick Pin → '{label}'"),
                )))
            }
            DuckField { id, field, edit } => {
                let value = field.resolve(self.document.duck(id)?, edit)?;
                let (depth, recovery) = match field {
                    crate::DuckField::Depth => (Some(value), None),
                    crate::DuckField::Recovery => (None, Some(value)),
                };
                let Some(mut plan) = self
                    .document
                    .apply_update_duck(id, None, None, None, depth, recovery)?
                else {
                    return Ok(EditDecision::Unchanged);
                };
                if let crate::controls::DuckEdit::Nudge { coalesce, .. } = edit {
                    plan = plan.gesture(
                        self.drag.key(document::CoalesceKey::DuckField(id, field)),
                        coalesce,
                    );
                }
                Ok(EditDecision::Write(plan))
            }
            Phrase(op) => self.phrase(op),
            Step { node, step, change } => self.step(node, step, change),
            PaintNote { step, midi, gate } => self.paint(step, midi, gate),
            MoveNote {
                from,
                to_step,
                to_midi,
                operation,
            } => self.move_note(from, to_step, to_midi, operation),
            Voice {
                step,
                voice,
                change,
            } => self.adjust_pattern_voices(step, voice, change),
            DeleteVoice { step, voice, midi } => self.delete_voice(step, voice, midi),
            ValuePoint { index, value } => self.value_point(index, value),
            VaryPlacement(id) => self.derive_placement(id, true),
            ForkPlacement(id) => self.derive_placement(id, false),
            ReplacePlacement { placement, node } => self.edit_placement(placement, Some(node)),
            ClearExceptions(id) => self.edit_placement(id, None),
            Repatch {
                rack,
                zone,
                cable,
                to,
                port,
            } => self
                .document
                .apply_rack_repatch_cable(rack, zone, cable, to, port)
                .map(EditDecision::Write),
            Launch { lane, node } => {
                let project = self.document.authored_project();
                let lane_name = &project.lane(lane).context("Lane missing")?.name;
                let mut edits = Vec::new();
                let node = if let Some(id) = node {
                    id
                } else {
                    let id = self.document.transaction_ids().allocate()?;
                    let name = crate::unique_name_in(
                        &format!("{lane_name} clip"),
                        project.nodes.iter().filter_map(Node::name_str),
                    );
                    edits.push(Edit::PutNode {
                        node: Node::named(
                            id,
                            name,
                            NodeBody::Notes {
                                length_steps: project.time_signature_at(0).steps_per_bar() as u32,
                                events: Vec::new(),
                            },
                        ),
                    });
                    id
                };
                edits.push(Edit::AddLaunchable {
                    lane,
                    entry: Launchable::new(node),
                });
                Ok(EditDecision::Write(
                    SongEdit::new(edits, format!("Added launch slot on {lane_name}"))
                        .focus(EditFocus::BankPart { lane, node }),
                ))
            }
            ForkGroove(device, preset) => self
                .document
                .fork_groove(device, &preset)
                .map(EditDecision::Write),
            Groove(device, pattern, name) => {
                let edit = crate::param_ops::groove_edit(
                    self.document.authored_project(),
                    device,
                    pattern,
                )?;
                Ok(EditDecision::Write(SongEdit::new(
                    vec![edit],
                    format!("Filter groove → {name}"),
                )))
            }
            AddLane => self.document.quick_add_lane().map(EditDecision::Write),
            CreatePlacement { lane, step } => self.place(lane, step, None),
            PlaceNode { lane, node, step } => self.place(lane, step, Some(node)),
            DuplicatePlacement {
                placement,
                source,
                lane,
                step,
            } => self.duplicate_placement(placement, source, lane, step),
            DeleteMaterial => self.delete_pattern_multi_selection(),
            DeletePlacements => self.delete_arrange_multi_selection(),
            DuplicateMaterial => self.duplicate_material(),
            DuplicatePlacements => self.duplicate_arrange_multi_selection(),
            Notes {
                delta_step,
                delta_midi,
                operation,
            } => self.shift_notes(delta_step, delta_midi, operation),
            Placements {
                items,
                delta_lane,
                delta_steps,
                operation,
            } => self.shift_placements(&items, delta_lane, delta_steps, operation),
        }
    }

    /// Start new placements on the containing bar. In a section, fill at most
    /// four bars, with the material itself looping every local bar.
    fn place(&self, lane_id: Id, step: u32, existing: Option<Id>) -> Result<EditDecision> {
        const SECTION_BARS: u32 = 4;
        let project = self.document.authored_project();
        let lane_name = &project.lane(lane_id).context("Lane missing")?.name;
        let span = project.bar_map().bar_at_step(u64::from(step));
        let start = span.start_step;
        let step = u32::try_from(start).context("Placement start out of bounds")?;
        let bar = span.length_steps.max(1);
        let length_steps = project
            .instance_at(start)
            .map_or(bar, |(instance, section)| {
                let remaining = instance
                    .start_step
                    .saturating_add(section.length_steps)
                    .saturating_sub(step);
                remaining.clamp(bar, bar.saturating_mul(SECTION_BARS))
            });
        let mut edits = Vec::new();
        let (node, placement, label) = if let Some(node) = existing {
            let name = project
                .node(node)
                .context("Material missing")?
                .display_name();
            (
                node,
                self.document.fresh_ids(1)?[0],
                format!("Placed '{name}' on '{lane_name}'"),
            )
        } else {
            let name = crate::unique_name_in(
                &format!("{lane_name} clip"),
                project.nodes.iter().filter_map(Node::name_str),
            );
            let ids = self.document.fresh_ids(2)?;
            let label = format!("Created '{name}' on '{lane_name}'");
            edits.push(Edit::PutNode {
                node: Node::named(
                    ids[0],
                    name,
                    NodeBody::Notes {
                        length_steps: span.meter.steps_per_bar() as u32,
                        events: Vec::new(),
                    },
                ),
            });
            (ids[0], ids[1], label)
        };
        edits.push(Edit::PutPlacement {
            lane: lane_id,
            placement: Placement {
                id: placement,
                node,
                start_step: i32::try_from(step).context("Placement start out of bounds")?,
                length_steps,
                phase: PhaseMode::Song,
                offset_steps: 0,
                context: ContextMode::Follow,
                voice: VoiceSlots::default(),
                exceptions: Vec::new(),
            },
        });
        let plan = SongEdit::new(edits, label);
        Ok(if existing.is_some() {
            EditDecision::Write(plan.focus(EditFocus::Position { placement, step }))
        } else {
            EditDecision::WriteAndCue(
                plan.focus(EditFocus::Visit(Visit::Placement(PlacementVisit::Named(
                    placement,
                )))),
                step,
            )
        })
    }

    fn edit_placement(&self, id: Id, replacement: Option<Id>) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let block = self
            .workspace
            .arrange()
            .block(project, id)
            .context("Placement missing")?;
        let mut placement = block
            .as_play()
            .context("Select a playable placement")?
            .clone();
        let label = if let Some(with) = replacement {
            if placement.node == with {
                return Ok(EditDecision::Notice("Already playing that".into()));
            }
            let source = project.node(with).context("Material missing")?;
            placement.node = with;
            format!("Placement → {}", source.display_name())
        } else {
            let count = placement.exceptions.len();
            if count == 0 {
                return Ok(EditDecision::Notice(
                    "Placement has no local exceptions to clear".into(),
                ));
            }
            placement.exceptions.clear();
            format!(
                "Cleared {count} local exception{}",
                if count == 1 { "" } else { "s" }
            )
        };
        let edit = project
            .put_block(block.home, block.lane, placement)
            .context("Placement owner missing")?;
        Ok(EditDecision::Write(SongEdit::new(vec![edit], label).focus(
            EditFocus::Position {
                placement: id,
                step: block.start_step().max(0) as u32,
            },
        )))
    }

    fn derive_placement(&self, id: Id, variation: bool) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let block = self
            .workspace
            .arrange()
            .block(project, id)
            .context("Placement missing")?;
        let mut placement = block
            .as_play()
            .context("Select a playable placement")?
            .clone();
        let source = project.node(placement.node).context("Material missing")?;
        let new_id = self.document.fresh_ids(1)?[0];
        let name = |suffix: &str| {
            crate::unique_name_in(
                &format!("{} {suffix}", source.display_name()),
                project.nodes.iter().filter_map(Node::name_str),
            )
        };
        let (create, label) = if variation {
            let node = Node::named(
                new_id,
                name("variation"),
                NodeBody::Variation {
                    base: source.id,
                    changes: Vec::new(),
                },
            );
            (
                Edit::PutNode { node },
                format!("Varied '{}' for this placement", source.display_name()),
            )
        } else {
            (
                Edit::ForkNode {
                    source: source.id,
                    id: new_id,
                    name: source.name_str().map(|_| name("fork")),
                },
                format!("Forked '{}' for this placement", source.display_name()),
            )
        };
        placement.node = new_id;
        let replace = project
            .put_block(block.home, block.lane, placement)
            .context("Placement owner missing")?;
        Ok(EditDecision::Write(
            SongEdit::new(vec![create, replace], label).focus(EditFocus::Position {
                placement: id,
                step: block.start_step().max(0) as u32,
            }),
        ))
    }

    fn duplicate_placement(
        &self,
        id: Id,
        source: Option<(Id, u32)>,
        target_lane: Option<Id>,
        target_start_step: Option<u32>,
    ) -> Result<EditDecision> {
        let project = self.document.authored_project();
        let block = match source {
            Some((source_lane, source_step)) => {
                self.workspace
                    .arrange()
                    .block_at(project, id, Some(source_lane), source_step)
            }
            None => self.workspace.arrange().block(project, id),
        }
        .context("Placement missing")?;
        let lane_id = target_lane.unwrap_or(block.lane);
        project.lane(lane_id).context("Destination lane missing")?;
        let duplicated = block
            .as_play()
            .context("Cannot duplicate a silence block")?
            .clone();
        let start_step = match target_start_step {
            Some(s) => s,
            None => {
                let start_step_i64 =
                    i64::from(duplicated.start_step) + i64::from(duplicated.length_steps);
                u32::try_from(start_step_i64)
                    .ok()
                    .context("Duplicated placement start is outside song bounds")?
            }
        };
        let home = if target_start_step.is_some() {
            match project.instance_at(u64::from(start_step)) {
                Some((inst_at, _)) if block.home != Home::Song => Home::Section(inst_at.into()),
                _ => Home::Song,
            }
        } else {
            block.home
        };
        self.place_copy(duplicated, home, lane_id, start_step, "Duplicated")
    }

    fn drag_edit(&self, edit: SongEdit) -> SongEdit {
        if self.drag.is_active() {
            edit.gesture(self.drag.group_key(), true)
        } else {
            edit
        }
    }

    fn delete_pattern_multi_selection(&self) -> Result<EditDecision> {
        let node_id = self.workspace.selection().node().context("Select a node")?;
        if self.workspace.has_pattern_notes_multi_selection() {
            ensure!(
                self.material.can_edit_current_node_notes(),
                "Open a literal note source, variation, or local occurrence first"
            );
            let selected = &self.workspace.pattern_selection().selected_notes;
            if selected.is_empty() {
                return Ok(EditDecision::Notice("Cleared empty note selection".into()));
            }
            let mut by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
            for &(step, midi) in selected {
                by_step.entry(step).or_default().insert(midi);
            }
            let mut edits = Vec::new();
            let mut removed_count = 0usize;
            for (step, midis) in by_step {
                let mut events = self.material.notes_at(step)?;
                let (root_midi, scale) = self.material.key_at(step);
                let removed = remove_midis_from_step_events(root_midi, scale, &mut events, &midis);
                if !removed.is_empty() {
                    removed_count += removed.len();
                    edits.push(self.material.edits_for_notes_at_step(step, events)?);
                }
            }
            if edits.is_empty() {
                return Ok(EditDecision::Unchanged);
            }
            let out = SongEdit::new(
                edits,
                format!(
                    "Deleted {removed_count} selected note{}",
                    if removed_count == 1 { "" } else { "s" }
                ),
            );
            return Ok(EditDecision::Write(
                out.material().focus(EditFocus::ClearMaterial),
            ));
        }

        let position = &self.workspace.pattern_state().position;
        let (s0, s1) = self
            .workspace
            .pattern_selection()
            .step_range
            .unwrap_or((position.step(), position.step()));
        ensure!(
            self.workspace.pattern_scope() == EditScope::Definition,
            "Switch to Definition scope to clear rhythm/value spans"
        );
        let node = self
            .document
            .authored_project()
            .node(node_id)
            .context("Node missing")?;
        let result = match &node.body {
            NodeBody::Rhythm { steps } => {
                let len = steps.len().max(1);
                let start = s0.min(len - 1);
                let end = s1.min(len - 1).max(start);
                let edits: Vec<Edit> = (start..=end)
                    .filter(|&st| steps.get(st).copied().unwrap_or(false))
                    .map(|step| Edit::SetRhythm {
                        node: node_id,
                        step,
                        active: false,
                    })
                    .collect();
                if edits.is_empty() {
                    return Ok(EditDecision::Notice(
                        "Selected rhythm steps already clear".into(),
                    ));
                }
                let cleared = edits.len();
                SongEdit::new(
                    edits,
                    format!(
                        "Cleared {cleared} rhythm hit{}",
                        if cleared == 1 { "" } else { "s" }
                    ),
                )
            }
            NodeBody::Values { points, period, .. } => {
                let len = (*period as usize).max(1);
                let start = s0.min(len - 1) as u32;
                let end = s1.min(len - 1).max(start as usize) as u32;
                let edits: Vec<Edit> = points
                    .iter()
                    .filter(|p| p.step >= start && p.step <= end)
                    .map(|p| Edit::SetValue {
                        node: node_id,
                        step: p.step,
                        value: None,
                    })
                    .collect();
                if edits.is_empty() {
                    return Ok(EditDecision::Notice(
                        "No value breakpoints inside selected span".into(),
                    ));
                }
                let cleared = edits.len();
                SongEdit::new(
                    edits,
                    format!(
                        "Deleted {cleared} value point{}",
                        if cleared == 1 { "" } else { "s" }
                    ),
                )
            }
            _ => bail!("Select a literal Notes, Rhythm, or Values node to delete span"),
        };
        Ok(EditDecision::Write(
            result.material().focus(EditFocus::ClearMaterial),
        ))
    }

    /// Shared atomic writer for pasting or duplicating a `NotesBox` at `dest_start`
    /// with semitone transposition `delta_midi` (clamped to `0..=127`).
    pub(super) fn paste_notes_box_at(
        &self,
        dest_start: usize,
        delta_midi: i16,
        span: usize,
        voices: &[CopiedNoteVoice],
        verb: &str,
    ) -> Result<EditDecision> {
        ensure!(
            self.material.can_edit_current_node_notes(),
            "Open a literal note source, variation, or local occurrence first"
        );
        let len = self.material.length().max(1);
        let start = dest_start.min(len - 1);
        let mut by_step: BTreeMap<usize, Vec<(u8, CopiedNoteVoice)>> = BTreeMap::new();
        for &v in voices {
            let dst_step = start + v.rel_step;
            if dst_step >= len {
                continue;
            }
            let dst_midi = (i16::from(v.midi) + delta_midi).clamp(0, 127) as u8;
            by_step.entry(dst_step).or_default().push((dst_midi, v));
        }
        ensure!(!by_step.is_empty(), "Nothing fits at step {}", start + 1);

        let mut edits = Vec::new();
        let mut new_selected = BTreeSet::new();
        for (dst_step, step_voices) in by_step {
            let mut dst_events = self.material.notes_at(dst_step)?;
            let (step_root, step_scale) = self.material.key_at(dst_step);
            for (dst_midi, v) in step_voices {
                let new_pitch = self.material.pitch_for_midi_at(dst_step, dst_midi);

                let resolved_midi = insert_voice_into_step_events(
                    step_root,
                    step_scale,
                    &mut dst_events,
                    dst_step,
                    new_pitch,
                    v.properties,
                )?;
                new_selected.insert((dst_step, resolved_midi));
            }
            edits.push(
                self.material
                    .edits_for_notes_at_step(dst_step, dst_events)?,
            );
        }

        let written_count = new_selected.len();
        let out = SongEdit::new(
            edits,
            format!(
                "{verb} {written_count} note{} at step {}",
                if written_count == 1 { "" } else { "s" },
                start + 1
            ),
        );
        let end_step = (start + span.saturating_sub(1)).min(len - 1);
        Ok(EditDecision::Write(out.material().focus(
            EditFocus::Notes {
                notes: new_selected,
                steps: (start, end_step),
            },
        )))
    }

    fn shift_notes(
        &self,
        delta_step: isize,
        delta_midi: i16,
        operation: GroupOperation,
    ) -> Result<EditDecision> {
        let duplicate = matches!(operation, GroupOperation::Duplicate);
        if !self.material.can_edit_current_node_notes() {
            return Ok(EditDecision::Unchanged);
        }
        let selected = &self.workspace.pattern_selection().selected_notes;
        let len = self.material.length().max(1);
        let Some((&(min_s, _), &(max_s, _))) = selected.first().zip(selected.last()) else {
            return Ok(EditDecision::Unchanged);
        };
        ensure!(max_s < len, "The selection extends beyond the material");
        let (min_s, max_s) = (min_s as isize, max_s as isize);
        let (low, high) = pitch_bounds(selected).context("Select notes first")?;
        let (min_m, max_m) = (i16::from(low), i16::from(high));
        let clamped_ds = delta_step.clamp(-min_s, (len as isize - 1) - max_s);
        let clamped_dm = delta_midi.clamp(-min_m, 127 - max_m);
        if clamped_ds == 0 && clamped_dm == 0 {
            return Ok(EditDecision::Unchanged);
        }

        let mut src_by_step: BTreeMap<usize, BTreeSet<u8>> = BTreeMap::new();
        for &(s, m) in selected {
            src_by_step.entry(s).or_default().insert(m);
        }

        let mut step_buffers: BTreeMap<usize, Vec<NoteEvent>> = BTreeMap::new();
        let mut extracted: Vec<(usize, u8, editing::StepVoiceInfo)> = Vec::new();
        for (src_step, midis) in src_by_step {
            let mut events = self.material.notes_at(src_step)?;
            let (root_midi, scale) = self.material.key_at(src_step);
            let voices = if duplicate {
                step_voices_sorted_in_key(root_midi, scale, &events)
                    .into_iter()
                    .filter(|v| midis.contains(&v.midi))
                    .collect()
            } else {
                let removed = remove_midis_from_step_events(root_midi, scale, &mut events, &midis);
                step_buffers.insert(src_step, events);
                removed
            };
            let step = (src_step as isize + clamped_ds) as usize;
            for v in voices {
                extracted.push((step, (i16::from(v.midi) + clamped_dm) as u8, v));
            }
        }

        if extracted.is_empty() {
            return Ok(EditDecision::Unchanged);
        }

        let mut new_selected = BTreeSet::new();
        for (dst_step, dst_midi, v) in extracted {
            let (step_root, step_scale) = self.material.key_at(dst_step);
            let new_pitch = self.material.pitch_for_midi_at(dst_step, dst_midi);
            let dst_events = match step_buffers.entry(dst_step) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(self.material.notes_at(dst_step)?)
                }
            };
            // Only departures have been removed from the buffers. If one new cell
            // is occupied, keep the whole selection at its last valid position.
            if !duplicate
                && !new_selected.contains(&(dst_step, dst_midi))
                && dst_events.iter().any(|event| {
                    editing::event_contains_midi(event, step_root, step_scale, dst_midi)
                })
            {
                return Ok(EditDecision::Unchanged);
            }
            let resolved_midi = insert_voice_into_step_events(
                step_root,
                step_scale,
                dst_events,
                dst_step,
                new_pitch,
                v.properties,
            )?;
            new_selected.insert((dst_step, resolved_midi));
        }
        let mut edits = Vec::with_capacity(step_buffers.len());
        for (step, events) in step_buffers {
            edits.push(self.material.edits_for_notes_at_step(step, events)?);
        }

        let count = new_selected.len();
        let verb = if duplicate { "Duplicated" } else { "Moved" };
        let label = format!("{verb} {count} note{}", if count == 1 { "" } else { "s" });
        let mut edit = SongEdit::new(edits, label).material();
        if !duplicate {
            edit = self.drag_edit(edit);
        }
        if let Some((&(first, _), &(last, _))) = new_selected.first().zip(new_selected.last()) {
            edit = edit.focus(EditFocus::Notes {
                notes: new_selected,
                steps: (first, last),
            });
        }
        Ok(EditDecision::Write(edit))
    }

    /// Delete all placements in the active Arrange multi-selection in 1 atomic undo commit.
    fn delete_arrange_multi_selection(&self) -> Result<EditDecision> {
        let ids: Vec<Id> = self
            .workspace
            .arrange_selection()
            .blocks(self.document.authored_project())
            .map(|block| block.id())
            .collect();
        if ids.is_empty() {
            return Ok(EditDecision::Notice(
                "Cleared empty arrangement selection".into(),
            ));
        }
        let count = ids.len();
        let edits: Vec<Edit> = ids
            .into_iter()
            .map(|id| Edit::RemovePlacement { id })
            .collect();
        let out = SongEdit::new(
            edits,
            format!(
                "Deleted {count} selected placement{}",
                if count == 1 { "" } else { "s" }
            ),
        );
        Ok(EditDecision::Write(out.focus(EditFocus::ClearPlacements)))
    }

    /// Duplicate all placements in the active Arrange multi-selection immediately after
    /// the selection's bounding span in one undo commit.
    fn duplicate_arrange_multi_selection(&self) -> Result<EditDecision> {
        let (span_steps, items) = self
            .workspace
            .build_selected_placements_clip(self.document.authored_project())?;
        let project = self.document.authored_project();
        let mut min_lane = usize::MAX;
        let mut min_step = u32::MAX;
        for block in self
            .workspace
            .arrange_selection()
            .blocks(project)
            .filter(|b| b.as_play().is_some())
        {
            if let Some(li) = project.lanes.iter().position(|l| l.id == block.lane) {
                min_lane = min_lane.min(li);
                min_step = min_step.min(block.start_step().max(0) as u32);
            }
        }
        ensure!(
            min_lane < usize::MAX && min_step < u32::MAX,
            "Select at least one playable placement to duplicate"
        );
        let dest_step = min_step
            .checked_add(span_steps)
            .context("Duplicated placements extend past arrangement bounds")?;
        self.paste_placements_group_at(min_lane, dest_step, &items, "Duplicated")
    }

    /// Shared atomic writer for pasting or duplicating a `Clip::Placements` group
    /// anchored at `(target_lane_idx, target_step)`.
    pub(super) fn paste_placements_group_at(
        &self,
        target_lane_idx: usize,
        target_step: u32,
        items: &[CopiedPlacementItem],
        verb: &str,
    ) -> Result<EditDecision> {
        let lane_ids: Vec<Id> = self
            .document
            .authored_project()
            .lanes
            .iter()
            .map(|l| l.id)
            .collect();
        ensure!(!lane_ids.is_empty(), "Create a lane first");
        let bar_map = self.document.authored_project().bar_map();

        let mut planned: Vec<(Id, Placement)> = Vec::new();
        let mut max_end_bar = self.document.authored_project().bars.get();
        for item in items {
            let dst_lane_isize = target_lane_idx as isize + item.rel_lane_offset;
            if dst_lane_isize < 0 || (dst_lane_isize as usize) >= lane_ids.len() {
                continue;
            }
            let lane_id = lane_ids[dst_lane_isize as usize];
            let dst_start = target_step
                .checked_add(item.rel_step_offset)
                .context("Pasted placement extends past arrangement bounds")?;
            let dst_end = dst_start
                .checked_add(item.placement.length_steps)
                .context("Pasted placement extends past arrangement bounds")?;
            let end_bar = bar_map.bars_covering(u64::from(dst_end));
            ensure!(
                end_bar <= MAX_BARS,
                "Cannot paste placements past the {MAX_BARS}-bar arrangement limit"
            );
            max_end_bar = max_end_bar.max(end_bar);
            let mut pl = item.placement.clone();
            pl.start_step = dst_start as i32;
            planned.push((lane_id, pl));
        }
        ensure!(
            !planned.is_empty(),
            "No placements in clipboard fit on the target lanes"
        );

        let fresh = self.document.fresh_ids(planned.len())?;
        let mut plan = SheetEdits::new(self.document.authored_project());
        plan.extend_to(max_end_bar)?;
        let mut new_selected = BTreeSet::new();
        let mut min_step = u32::MAX;
        let mut max_step = 0u32;
        let mut first_pair: Option<(Id, Id, u32)> = None;
        for ((lane_id, mut pl), new_id) in planned.into_iter().zip(fresh) {
            pl.id = new_id;
            let s = pl.start_step.max(0) as u32;
            let e = s.saturating_add(pl.length_steps);
            min_step = min_step.min(s);
            max_step = max_step.max(e);
            if first_pair.is_none() {
                first_pair = Some((lane_id, new_id, s));
            }
            new_selected.insert(new_id);
            plan.paste(lane_id, pl)?;
        }
        let edits = plan.into_edits();

        let count = new_selected.len();
        let out = SongEdit::new(
            edits,
            format!(
                "{verb} {count} placement{}",
                if count == 1 { "" } else { "s" }
            ),
        );
        Ok(EditDecision::Write(out.focus(EditFocus::Placements {
            ids: Some(new_selected),
            steps: (min_step, max_step),
            first: first_pair.context("No placements to write")?,
        })))
    }

    fn shift_placements(
        &self,
        items: &[(Id, usize, u32)],
        delta_lane: isize,
        delta_steps: i64,
        operation: GroupOperation,
    ) -> Result<EditDecision> {
        let duplicate = matches!(operation, GroupOperation::Duplicate);
        if items.is_empty() {
            return Ok(EditDecision::Unchanged);
        }
        let lane_ids: Vec<Id> = self
            .document
            .authored_project()
            .lanes
            .iter()
            .map(|l| l.id)
            .collect();
        if lane_ids.is_empty() {
            return Ok(EditDecision::Unchanged);
        }

        let min_l = items.iter().map(|(_, l, _)| *l).min().unwrap_or(0) as isize;
        let max_l = items.iter().map(|(_, l, _)| *l).max().unwrap_or(0) as isize;
        let min_s = items
            .iter()
            .map(|(_, _, s)| i64::from(*s))
            .min()
            .unwrap_or(0);
        ensure!(
            max_l < lane_ids.len() as isize,
            "The selected lane is no longer available"
        );
        let clamped_dl = delta_lane.clamp(-min_l, (lane_ids.len() as isize - 1) - max_l);
        let clamped_ds = delta_steps.max(-min_s);

        if duplicate {
            let anchor_lane = min_l as usize;
            let anchor_step = min_s as u32;
            let mut copied = Vec::with_capacity(items.len());
            for &(pid, orig_lane, orig_step) in items {
                let block = self
                    .workspace
                    .arrange_selection()
                    .block_at(self.document.authored_project(), pid, orig_step)
                    .context("The selected occurrence is no longer available")?;
                if let Some(play) = block.as_play() {
                    let mut pl = play.clone();
                    pl.length_steps = block.length_steps();
                    copied.push(CopiedPlacementItem {
                        rel_lane_offset: orig_lane as isize - anchor_lane as isize,
                        rel_step_offset: orig_step.saturating_sub(anchor_step),
                        placement: pl,
                    });
                }
            }
            let dst_lane = (anchor_lane as isize + clamped_dl) as usize;
            let dst_step = u32::try_from(i64::from(anchor_step).saturating_add(clamped_ds))
                .context("Placement start out of bounds")?;
            return self.paste_placements_group_at(dst_lane, dst_step, &copied, "Duplicated");
        }

        let bar_map = self.document.authored_project().bar_map();
        let mut plan = SheetEdits::new(self.document.authored_project());
        let mut max_end_bar = self.document.authored_project().bars.get();
        let mut first_moved: Option<(Id, Id, u32)> = None;
        let mut min_dst_step = u32::MAX;
        let mut max_dst_end = 0u32;

        for &(pid, orig_lane, orig_step) in items {
            let block = self
                .workspace
                .arrange_selection()
                .block_at(self.document.authored_project(), pid, orig_step)
                .context("The selected occurrence is no longer available")?;
            let dst_lane_idx = (orig_lane as isize + clamped_dl) as usize;
            let dst_lane = lane_ids[dst_lane_idx];
            let dst_start = i64::from(orig_step)
                .checked_add(clamped_ds)
                .context("Placement start out of bounds")?
                .max(0);
            let length = i64::from(block.length_steps());
            let end_step = dst_start
                .checked_add(length)
                .context("Placement end out of bounds")?;
            let end_bar = bar_map.bars_covering(end_step as u64);
            ensure!(
                end_bar <= MAX_BARS,
                "Placement cannot extend past the {MAX_BARS}-bar arrangement limit"
            );
            if block.home == Home::Song {
                max_end_bar = max_end_bar.max(end_bar);
            }
            let start_i32 = i32::try_from(dst_start).context("Placement start out of bounds")?;
            let length_u32 = block.length_steps();
            let s_u32 = dst_start as u32;
            min_dst_step = min_dst_step.min(s_u32);
            max_dst_end = max_dst_end.max(s_u32.saturating_add(length_u32));
            if first_moved.is_none() {
                first_moved = Some((dst_lane, pid, s_u32));
            }
            if block.lane == dst_lane && block.start_step() == start_i32 {
                continue;
            }
            plan.move_block(block, dst_lane, start_i32)?;
        }
        let mut edits = plan.into_edits();
        if edits.is_empty() {
            return Ok(EditDecision::Unchanged);
        }
        let moved_count = edits.len();
        if max_end_bar > self.document.authored_project().bars.get() {
            edits.insert(0, Edit::SetBars { bars: max_end_bar });
        }
        let label = format!(
            "Moved {moved_count} placement{}",
            if moved_count == 1 { "" } else { "s" }
        );
        let mut edit = SongEdit::new(edits, label);
        if !duplicate {
            edit = self.drag_edit(edit);
        }
        Ok(EditDecision::Write(edit.focus(EditFocus::Placements {
            ids: None,
            steps: (min_dst_step, max_dst_end),
            first: first_moved.context("No placements to move")?,
        })))
    }
}
