//! Lane, placement, silence, modulation, and sidechain ducking planners.
use crate::controller::dispatch::material::push_modulation;
use crate::document::SongEdit;
use crate::workspace::{EditFocus, PlacementVisit, Visit};
use crate::*;
use cadence_core::material::{ContextMode, Item, NodeBody, VoiceSlots, MAX_NAME_LEN};
use cadence_core::music::NoteEvent;
use cadence_core::params::{ParamRef, VoiceSlotParam};

pub(in crate::controller::dispatch) enum LaneSound {
    Rack(Id),
    Voice(RackPatch),
}

pub(in crate::controller::dispatch) struct PlacedLaneSpec {
    pub name: String,
    pub sound: LaneSound,
    pub length_steps: u32,
    pub events: Vec<NoteEvent>,
    pub start_step: i32,
    pub duration_steps: Option<u32>,
    pub phase: PhaseMode,
    pub voice: VoiceSlots,
}

pub(in crate::controller::dispatch) struct PlaceNodeSpec {
    pub lane: Id,
    pub node: Id,
    pub start_step: i32,
    pub length_steps: u32,
    pub phase: PhaseMode,
    pub offset_steps: i32,
    pub context: ContextMode,
    pub voice: VoiceSlots,
}

pub(in crate::controller::dispatch) struct UpdatePlacementSpec {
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

pub(crate) fn block_label(project: &Project, home: Home, node: Option<Id>) -> String {
    let Some(section) = home.instance().and_then(|at| project.section(at.section)) else {
        return if node.is_some() {
            "placement"
        } else {
            "silence"
        }
        .into();
    };
    let whose = if matches!(home, Home::Instance(_)) {
        "this"
    } else {
        "every"
    };
    let name = node.map_or_else(
        || "Silence".into(),
        |id| {
            project
                .node(id)
                .map_or_else(|| format!("node {id}"), Node::display_name)
        },
    );
    format!("{name} in {whose} {}", section.name)
}

fn new_lane(id: Id, name: String, rack: Id) -> Edit {
    Edit::PutLane {
        lane: Lane {
            id,
            name,
            rack,
            voice: VoiceSlots::default(),
            launch: Vec::new(),
            placements: Vec::new(),
        },
    }
}

impl Document {
    pub(in crate::controller::dispatch) fn quick_add_lane(&self) -> Result<SongEdit> {
        let project = self.authored_project();
        ensure!(
            project.lanes.len() < cadence_core::material::MAX_LANES,
            "Lane limit reached ({})",
            cadence_core::material::MAX_LANES
        );
        ensure!(
            project.voice_rack_count() < cadence_core::mixer::MAX_VOICE_RACKS,
            "Voice Rack limit reached ({})",
            cadence_core::mixer::MAX_VOICE_RACKS
        );
        let base_idx = project.lanes.len() + 1;
        let lane_name = crate::unique_name_in(
            &format!("Track {base_idx}"),
            project.lanes.iter().map(|l| l.name.as_str()),
        );
        let rack_name = crate::unique_name_in(
            &format!("{lane_name} Synth"),
            project.racks.iter().map(|r| r.name.as_str()),
        );
        let ids = self.fresh_ids(2)?;
        let (rack_id, lane_id) = (ids[0], ids[1]);
        let voice =
            cadence_core::rack::RackPatch::from_template(cadence_core::rack::RackTemplate::Synth);
        let edits = vec![
            Edit::CreateRack {
                rack: cadence_core::mixer::Rack::voice(rack_id, rack_name, voice),
            },
            new_lane(lane_id, lane_name.clone(), rack_id),
        ];
        Ok(SongEdit::new(
            edits,
            format!("Added '{lane_name}' · Double-click lane to create a pattern"),
        )
        .focus(EditFocus::NewLane(lane_id)))
    }

    pub(in crate::controller::dispatch) fn apply_create_lane(
        &self,
        name: String,
        rack: Id,
    ) -> Result<SongEdit> {
        let clean = crate::drafts::form::validate_printable_name("Lane", &name, MAX_NAME_LEN)?;
        ensure!(
            self.authored_project().voice_rack(rack).is_some(),
            "Voice Rack {rack} is missing"
        );
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
            vec![new_lane(id, clean.clone(), rack)],
            format!("Created lane '{clean}'"),
        )
        .focus(EditFocus::Visit(Visit::ScoreLane(id))))
    }

    pub(in crate::controller::dispatch) fn apply_update_lane(
        &self,
        lane_id: Id,
        rack: Option<Id>,
        voice: Option<VoiceSlots>,
    ) -> Result<Option<SongEdit>> {
        let mut lane = self
            .authored_project()
            .lane(lane_id)
            .context("Lane missing")?
            .clone();
        if rack.is_none() && voice.is_none() {
            return Ok(None);
        }
        if let Some(rid) = rack {
            ensure!(
                self.authored_project().voice_rack(rid).is_some(),
                "Voice Rack missing"
            );
            lane.rack = rid;
        }
        if let Some(next_voice) = voice {
            validate_voice_slots(&next_voice)?;
            lane.voice = next_voice;
        }
        let label = format!("Updated lane '{}'", lane.name);
        Ok(Some(SongEdit::new(vec![Edit::PutLane { lane }], label)))
    }

    pub(in crate::controller::dispatch) fn apply_place_node(
        &self,
        spec: PlaceNodeSpec,
    ) -> Result<SongEdit> {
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
        ensure!(self.authored_project().lane(lane).is_some(), "Lane missing");
        ensure!(self.authored_project().node(node).is_some(), "Node missing");
        ensure!(start_step >= 0, "Song placement start_step must be >= 0");
        validate_voice_slots(&voice)?;
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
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
                self.authored_project()
                    .bar_map()
                    .bar_at_step(u64::from(start_step.max(0) as u32))
                    .bar
                    + 1
            ),
        )
        .focus(EditFocus::Visit(Visit::Placement(PlacementVisit::Named(
            id,
        )))))
    }

    pub(in crate::controller::dispatch) fn apply_set_exception(
        &self,
        placement: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    ) -> Result<SongEdit> {
        ensure!(
            self.authored_project().any_placement(placement).is_some(),
            "Placement missing"
        );
        let label = match &events {
            Some(_) => format!("Set local exception at step {}", step + 1),
            None => format!("Cleared local exception at step {}", step + 1),
        };
        Ok(SongEdit::new(
            vec![Edit::SetException {
                placement,
                step,
                events,
            }],
            label,
        ))
    }

    pub(in crate::controller::dispatch) fn apply_placed_lane(
        &self,
        spec: PlacedLaneSpec,
    ) -> Result<SongEdit> {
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
        let song_steps = self.authored_project().arrangement_steps() as u32;
        let remaining = song_steps
            .checked_sub(start_step as u32)
            .context("Placement starts beyond the song")?;
        let duration_steps = duration_steps.unwrap_or(remaining);
        let mut ids = self.transaction_ids();
        let node_id = ids.allocate()?;
        let lane_id = ids.allocate()?;
        let (rack_id, new_voice) = match sound {
            LaneSound::Rack(id) => {
                ensure!(
                    self.authored_project().voice_rack(id).is_some(),
                    "Voice Rack {id} is missing"
                );
                (id, None)
            }
            LaneSound::Voice(patch) => (ids.allocate()?, Some(patch)),
        };
        let placement_id = ids.allocate()?;
        // The new placement is the only reader of its unnamed source.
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
                self.authored_project()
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
        let project = self.authored_project();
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
        Ok(
            SongEdit::new(edits, format!("Created lane {name}")).focus(EditFocus::Visit(
                Visit::Placement(PlacementVisit::Named(placement_id)),
            )),
        )
    }

    pub(in crate::controller::dispatch) fn apply_silence_lane(
        &self,
        lane: Id,
        start_step: u32,
        length_steps: u32,
        section: Option<Id>,
        instance: Option<Id>,
    ) -> Result<SongEdit> {
        let lane_obj = self
            .authored_project()
            .lane(lane)
            .context("Lane missing")?
            .clone();
        ensure!(length_steps > 0, "Silence length must be at least 1 step");
        ensure!(
            !(section.is_some() && instance.is_some()),
            "Specify either section or instance, not both"
        );
        let end_step = start_step
            .checked_add(length_steps)
            .context("Silence range overflow")?;
        ensure!(
            end_step <= cadence_core::material::MAX_SONG_STEPS as u32,
            "Silence range exceeds arrangement bounds"
        );
        let mut ids = self.transaction_ids();
        let project = self.authored_project();
        let silence_at = |rel_start: i32| {
            move |item: &Item| {
                item.is_silence()
                    && item.lane() == lane
                    && item.start_step() == rel_start
                    && item.length_steps() == length_steps
            }
        };
        let mut toggle_or_insert = |items: &mut Vec<Item>, rel_start: i32| -> Result<bool> {
            if let Some(pos) = items.iter().position(silence_at(rel_start)) {
                items.remove(pos);
                return Ok(false);
            }
            crate::sections::clear_item_range(
                items,
                lane,
                rel_start,
                rel_start + length_steps as i32,
                &mut ids,
            )?;
            items.push(Item::Silence {
                id: ids.allocate()?,
                lane,
                start_step: rel_start,
                length_steps,
            });
            Ok(true)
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
            let added = toggle_or_insert(&mut inst.overrides, rel_start)?;
            let label = if added {
                format!("Silenced {} in this {sec_name}", lane_obj.name)
            } else {
                format!("Removed silence on {} in this {sec_name}", lane_obj.name)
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
            let added = toggle_or_insert(&mut sec.items, rel_start)?;
            let sec_name = sec.name.clone();
            let label = if added {
                format!("Silenced {} in every {sec_name}", lane_obj.name)
            } else {
                format!("Removed silence on {} in every {sec_name}", lane_obj.name)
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
            let matches_silence = silence_at(rel_start);
            if inst_ref.overrides.iter().any(matches_silence) {
                let mut inst = inst_ref.clone();
                inst.overrides.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in this {}",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutInstance { instance: inst }, label)
            } else if sec_ref.items.iter().any(matches_silence) {
                let mut sec = sec_ref.clone();
                sec.items.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in every {}",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutSection { section: sec }, label)
            } else {
                let mut inst = inst_ref.clone();
                toggle_or_insert(&mut inst.overrides, rel_start)?;
                let label = format!("Silenced {} in this {}", lane_obj.name, sec_ref.name);
                (Edit::PutInstance { instance: inst }, label)
            }
        } else {
            let mut placements = lane_obj.placements.clone();
            crate::overrides::clear_placement_range(
                &mut placements,
                start_step,
                end_step,
                &mut ids,
            )?;
            let bar = project.bar_map().bar_at_step(u64::from(start_step)).bar + 1;
            ensure!(
                placements != lane_obj.placements,
                "No section or song placement covers '{}' at bar {}",
                lane_obj.name,
                bar
            );
            let label = format!("Silenced {} at bar {bar}", lane_obj.name);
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

        Ok(SongEdit::new(vec![edit], label).focus(EditFocus::Reselect))
    }

    pub(in crate::controller::dispatch) fn apply_update_placement(
        &self,
        score: &ArrangeUiState,
        spec: UpdatePlacementSpec,
    ) -> Result<Option<SongEdit>> {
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
        let block = score
            .block(self.authored_project(), placement_id)
            .context("Placement missing")?;
        let has_props = start_step.is_some()
            || length_steps.is_some()
            || node.is_some()
            || context.is_some()
            || voice.is_some();
        let has_clock = phase.is_some() || offset_steps.is_some();
        if !has_props && !has_clock {
            return Ok(None);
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
                self.authored_project()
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
                    self.authored_project()
                        .put_block_clock(&block, next_phase, next_offset)
                        .context("This placement cannot use that clock")?
                } else {
                    let mut p = placement.clone();
                    if let Some(s) = start_step {
                        p.start_step = s;
                    }
                    if let Some(len) = length_steps {
                        p.length_steps = len;
                    }
                    if let Some(nid) = node {
                        ensure!(self.authored_project().node(nid).is_some(), "Node missing");
                        p.node = nid;
                    }
                    if let Some(ctx) = context {
                        p.context = ctx;
                    }
                    if let Some(v) = voice {
                        validate_voice_slots(&v)?;
                        p.voice = v;
                    }
                    let mut edit = self
                        .authored_project()
                        .put_block(block.home, block.lane, p)
                        .context("Placement owner missing")?;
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
                    block_label(
                        self.authored_project(),
                        block.home,
                        Some(node.unwrap_or(placement.node))
                    )
                )
            }
            cadence_core::material::BlockKind::Silence { .. } => {
                format!(
                    "Updated {}",
                    block_label(
                        self.authored_project(),
                        block.home,
                        block.as_play().map(|place| place.node)
                    )
                )
            }
        };
        Ok(Some(SongEdit::new(vec![edit], label)))
    }

    pub(in crate::controller::dispatch) fn apply_add_modulation(
        &self,
        name: String,
        target: ParamRef,
        node: Id,
    ) -> Result<SongEdit> {
        let id = self.fresh_ids(1)?[0];
        let mut edits = Vec::new();
        push_modulation(
            self.authored_project(),
            Modulation {
                id,
                name,
                target,
                node,
            },
            &mut edits,
        );
        Ok(SongEdit::new(
            edits,
            "Created retained control relationship".into(),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_add_duck(
        &self,
        name: String,
        source_lane: Id,
        target: RackRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<SongEdit> {
        let id = self.fresh_ids(1)?[0];
        Ok(SongEdit::new(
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
        ))
    }

    pub(in crate::controller::dispatch) fn apply_rename_lane(
        &self,
        lane: Id,
        name: String,
    ) -> Result<SongEdit> {
        let clean = self.validate_entity_rename(EntityRef::Lane(lane), &name)?;
        let project = self.authored_project();
        let mut target = project.lane(lane).context("Lane missing")?.clone();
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

        Ok(SongEdit::new(edits, format!("Renamed lane to '{clean}'")))
    }

    pub(in crate::controller::dispatch) fn apply_reorder_lane(
        &self,
        lane: Id,
        target_index: usize,
    ) -> Result<SongEdit> {
        let lane_name = self
            .authored_project()
            .lane(lane)
            .context("Lane missing")?
            .name
            .clone();
        Ok(SongEdit::new(
            vec![Edit::ReorderLane { lane, target_index }],
            format!("Moved lane '{lane_name}' to row {}", target_index + 1),
        )
        .focus(EditFocus::LaneRow(lane, target_index)))
    }

    pub(crate) fn lane_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.authored_project();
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

    pub(in crate::controller::dispatch) fn delete_lane_safe(&self, id: Id) -> Result<SongEdit> {
        let project = self.authored_project();
        let lane_name = project.lane(id).context("Lane missing")?.name.clone();
        let old_idx = project.lanes.iter().position(|l| l.id == id).unwrap_or(0);
        let mut edits = Vec::new();
        for duck in &project.ducks {
            if duck.source_lane == id {
                edits.push(Edit::RemoveDuck { id: duck.id });
            }
        }
        edits.push(Edit::RemoveLane { id });
        Ok(SongEdit::new(edits, format!("Deleted lane '{lane_name}'"))
            .focus(EditFocus::LaneRow(id, old_idx)))
    }

    pub(in crate::controller::dispatch) fn apply_delete_placement(
        &self,
        score: &ArrangeUiState,
        id: Id,
    ) -> Result<SongEdit> {
        let block = score
            .block(self.authored_project(), id)
            .context("Placement missing")?;
        let label = match self.placed_section_of(block.home) {
            Some(section) => {
                let subject = block
                    .as_play()
                    .map_or_else(|| "Silence".to_string(), |item| self.node_name(item.node));
                let name = section.name;
                if matches!(block.home, Home::Instance(_)) {
                    format!("Removed this {name}'s own {subject} · the section's plays here again")
                } else {
                    format!("Removed {subject} from every {name}")
                }
            }
            None => "Deleted the placement".into(),
        };
        Ok(SongEdit::new(vec![Edit::RemovePlacement { id }], label).focus(EditFocus::Reselect))
    }

    pub(in crate::controller::dispatch) fn apply_delete_modulation(
        &self,
        id: Id,
    ) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .modulations
            .iter()
            .find(|m| m.id == id)
            .context("Modulation missing")?
            .name
            .clone();
        Ok(SongEdit::new(
            vec![Edit::RemoveModulation { id }],
            format!("Deleted modulation '{name}'"),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_delete_duck(&self, id: Id) -> Result<SongEdit> {
        let name = self
            .authored_project()
            .ducks
            .iter()
            .find(|d| d.id == id)
            .context("Duck missing")?
            .name
            .clone();
        Ok(SongEdit::new(
            vec![Edit::RemoveDuck { id }],
            format!("Deleted duck '{name}'"),
        ))
    }

    pub(in crate::controller::dispatch) fn apply_update_duck(
        &self,
        duck_id: Id,
        name: Option<String>,
        source_lane: Option<Id>,
        target: Option<RackRef>,
        depth: Option<f32>,
        recovery_ms: Option<f32>,
    ) -> Result<Option<SongEdit>> {
        let mut duck = self
            .authored_project()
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
            return Ok(None);
        }
        if let Some(new_name) = name {
            duck.name = new_name;
        }
        if let Some(sl) = source_lane {
            ensure!(self.authored_project().lane(sl).is_some(), "Lane missing");
            duck.source_lane = sl;
        }
        if let Some(r) = target {
            ensure!(
                self.authored_project().rack_ref(r).is_some(),
                "Rack missing"
            );
            duck.target = r;
        }
        if let Some(d) = depth {
            duck.depth = d;
        }
        if let Some(r) = recovery_ms {
            duck.recovery_ms = r;
        }
        let label = format!("Updated duck '{}'", duck.name);
        Ok(Some(SongEdit::new(vec![Edit::PutDuck { duck }], label)))
    }
}
