//! Structural score plans read one workspace occurrence and the authored song.
use super::*;

mod globals;
mod lanes;
mod sections;

use crate::document::{CoalesceKey, SongEdit};
use crate::workspace::EditFocus;
use cadence_core::material::MAX_DERIVED_OFFSET;
use cadence_core::music::TimeSignature;
pub(crate) use globals::{TimingChange, TimingField};
pub(in crate::controller::dispatch) use lanes::{
    block_label, LaneSound, PlaceNodeSpec, PlacedLaneSpec, UpdatePlacementSpec,
};

pub(in crate::controller) const MIN_PLACEMENT_STEPS: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScoreGesture {
    AppendSection,
    Nudge {
        target: ScoreControl,
        direction: i8,
        coarse: bool,
        repeat: bool,
    },
    Reset(ScoreControl),
    Pin {
        pin: ScorePin,
        value: Option<f32>,
    },
    AppendPass(Id),
    Offset {
        placement: Id,
        steps: i32,
    },
    Span {
        placement: Id,
        lane: Option<Id>,
        start: i64,
        length: i64,
        edge: SpanEdge,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanEdge {
    Move,
    Pickup,
    Resize,
}

pub(super) struct ScorePlanner<'a> {
    pub(super) document: &'a Document,
    pub(super) score: &'a ArrangeUiState,
    pub(super) parameters: Parameters<'a>,
    pub(super) drag: PointerDragSession,
}

impl ScorePlanner<'_> {
    pub(super) fn plan(&self, gesture: ScoreGesture) -> Result<Option<SongEdit>> {
        match gesture {
            ScoreGesture::AppendSection => self.append_section().map(Some),
            ScoreGesture::Nudge {
                target,
                direction,
                coarse,
                repeat,
            } => self.nudge(target, direction, coarse, repeat),
            ScoreGesture::Reset(target) => self.reset(target),
            ScoreGesture::Pin { pin, value } => self.pin(pin, value, None).map(Some),
            ScoreGesture::AppendPass(section) => self.append_pass(section).map(Some),
            ScoreGesture::Offset { placement, steps } => self
                .offset(placement, steps, self.drag.is_active())
                .map(Some),
            ScoreGesture::Span {
                placement,
                lane,
                start,
                length,
                edge,
            } => self
                .span(placement, lane, start, length, edge, self.drag.is_active())
                .map(Some),
        }
    }

    fn block(&self, id: Id) -> Result<Block> {
        self.score
            .block(self.document.authored_project(), id)
            .context("Placement missing")
    }

    fn pin(&self, pin: ScorePin, value: Option<f32>, coalesce: Option<bool>) -> Result<SongEdit> {
        let project = self.document.authored_project();
        let ScorePin { scope, address } = pin;
        project.validate_address(address)?;
        let owner = scope.label(project)?;
        let label = match value {
            Some(native) => format!(
                "{owner} · {}",
                self.parameters.describe_param(address, native)
            ),
            None => format!("Cleared {owner} · {}", project.param_label(address)),
        };
        let edit = match scope {
            PinScope::Section(section) => Edit::SetSectionValue {
                section,
                address,
                value,
            },
            PinScope::Instance(instance) => Edit::SetInstanceValue {
                instance,
                address,
                value,
            },
        };
        let batch = SongEdit::new(vec![edit], label);
        Ok(match coalesce {
            Some(merge) => batch.gesture(self.drag.key(CoalesceKey::ScorePin(pin)), merge),
            None => batch,
        })
    }

    fn append_section(&self) -> Result<SongEdit> {
        const DEFAULT_BARS: u32 = 4;
        let project = self.document.authored_project();
        let start = self
            .form_end()
            .unwrap_or_else(|| project.bar_map().snap_bar_down(self.score.step.into()) as u32);
        let length = (project.time_signature.steps_per_bar() as u32).saturating_mul(DEFAULT_BARS);
        let mut n = project.sections.len() + 1;
        let name = loop {
            let candidate = format!("Section {n}");
            if !project
                .sections
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&candidate))
            {
                break candidate;
            }
            n += 1;
        };
        Ok(self
            .document
            .apply_create_section(name, start, length)?
            .focus(EditFocus::Form(start)))
    }

    fn form_end(&self) -> Option<u32> {
        self.document
            .authored_project()
            .placed_sections()
            .map(|(visit, section)| visit.start_step.saturating_add(section.length_steps))
            .max()
    }

    fn append_pass(&self, section: Id) -> Result<SongEdit> {
        self.document
            .apply_place_section(section, self.form_end().unwrap_or(0))
    }

    fn context(&self, id: Id, direction: Option<i8>, repeat: bool) -> Result<SongEdit> {
        let project = self.document.authored_project();
        let block = self.block(id)?;
        let mut placement = block
            .as_play()
            .context("Silence block has no context")?
            .clone();
        placement.context = match direction {
            None if block.home == Home::Song => ContextMode::Follow,
            None => ContextMode::Own,
            Some(delta) => {
                let candidates = crate::controls::context_mode_candidates(project, block.home);
                let index = candidates
                    .iter()
                    .position(|&mode| mode == placement.context)
                    .unwrap_or(0);
                let next = (index as isize + isize::from(delta))
                    .rem_euclid(candidates.len() as isize) as usize;
                candidates[next]
            }
        };
        let label = if direction.is_some() {
            format!(
                "Updated {}",
                block_label(project, block.home, Some(placement.node))
            )
        } else {
            "Reset placement context".into()
        };
        let edit = project
            .put_block(block.home, block.lane, placement)
            .context("Placement owner missing")?;
        Ok(SongEdit::new(vec![edit], label)
            .gesture(self.drag.key(CoalesceKey::PlacementContext(id)), repeat))
    }

    fn phase(&self, id: Id, direction: Option<i8>, repeat: bool) -> Result<SongEdit> {
        let block = self.block(id)?;
        let current = block.phase().context("Silence block has no phase")?;
        let offset = block
            .offset_steps()
            .context("Silence block has no offset")?;
        let phases = block.home.phases();
        let index = direction
            .and_then(|delta| {
                phases.iter().position(|&p| p == current).map(|i| {
                    (i as isize + isize::from(delta)).rem_euclid(phases.len() as isize) as usize
                })
            })
            .unwrap_or(0);
        let phase = phases[index];
        let edit = self
            .document
            .authored_project()
            .put_block_clock(&block, phase, offset)
            .context("Unsupported placement clock")?;
        let name = if direction.is_none() {
            "Reset placement phase"
        } else {
            "Placement phase"
        };
        Ok(
            SongEdit::new(vec![edit], format!("{name} → {}", phase.label()))
                .gesture(self.drag.key(CoalesceKey::PlacementPhase(id)), repeat),
        )
    }

    fn offset(&self, id: Id, offset: i32, repeat: bool) -> Result<SongEdit> {
        let block = self.block(id)?;
        let limit = MAX_DERIVED_OFFSET as i32;
        let offset = offset.clamp(-limit, limit);
        let phase = block.phase().context("Silence block has no offset")?;
        let edit = self
            .document
            .authored_project()
            .put_block_clock(&block, phase, offset)
            .context("Unsupported placement clock")?;
        Ok(
            SongEdit::new(vec![edit], format!("Placement offset → {offset:+} steps"))
                .gesture(self.drag.key(CoalesceKey::PlacementOffset(id)), repeat),
        )
    }

    fn stride(&self, block: &Block, coarse: bool) -> i64 {
        let step = block.start_step().max(0) as u64;
        let meter = self
            .document
            .authored_project()
            .bar_map()
            .bar_at_step(step)
            .meter;
        if coarse {
            meter.steps_per_bar() as i64
        } else {
            meter.steps_per_beat() as i64
        }
    }

    fn reset(&self, target: ScoreControl) -> Result<Option<SongEdit>> {
        let edit = match target {
            ScoreControl::Pin(pin) => self.pin(pin, None, None)?,
            ScoreControl::SectionKey(id) => self.document.apply_set_section_key(id, None, None)?,
            ScoreControl::SectionTimeSignature(id) => self
                .document
                .apply_set_section_time_signature(id, None, false)?,
            ScoreControl::PlacementContext(id) => self.context(id, None, false)?,
            ScoreControl::PlacementScope(id) => match self.block(id)?.home {
                Home::Instance(_) => self.revert_section_block(id)?,
                Home::Section(_) | Home::Song => return Ok(None),
            },
            ScoreControl::PlacementOffset(id) => self.offset(id, 0, false)?,
            ScoreControl::PlacementPhase(id) => self.phase(id, None, false)?,
            ScoreControl::PlacementStart(_)
            | ScoreControl::PlacementLength(_)
            | ScoreControl::SectionLength(_)
            | ScoreControl::SectionRepeat(_) => return Ok(None),
        };
        Ok(Some(edit))
    }
    fn nudge(
        &self,
        target: ScoreControl,
        direction: i8,
        coarse: bool,
        repeat: bool,
    ) -> Result<Option<SongEdit>> {
        if direction == 0 {
            return Ok(None);
        }
        let project = self.document.authored_project();
        let sign = direction.signum();
        let edit = match target {
            ScoreControl::Pin(pin) => {
                let current = self.parameters.score_pin_native(pin)?;
                let next = self
                    .parameters
                    .editable_parameter(pin.address)?
                    .nudge(current, direction, coarse);
                self.pin(pin, Some(next), Some(repeat))?
            }
            ScoreControl::SectionLength(section) => {
                let sec = project.section(section).context("Section missing")?;
                let steps = sec
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature)
                    .steps_per_bar() as i64;
                let bars = if coarse { 4 } else { 1 } * i64::from(sign);
                let next = (i64::from(sec.length_steps) + bars * steps)
                    .clamp(steps, cadence_core::material::MAX_SONG_STEPS as i64)
                    as u32;
                self.document
                    .apply_resize_section(section, next, Some(repeat))?
            }
            ScoreControl::SectionRepeat(section) => {
                project.section(section).context("Section missing")?;
                if sign > 0 {
                    self.append_pass(section)?
                } else {
                    match project.instances_of(section).as_slice() {
                        [_, .., last] => self.document.apply_unplace_section(last.id)?,
                        _ => return Ok(None),
                    }
                }
            }
            ScoreControl::SectionKey(section) => {
                let sec = project.section(section).context("Section missing")?;
                let key = match &sec.conductor.key {
                    Some(key) => Key {
                        root_midi: key.root_midi.saturating_add_signed(sign).min(127),
                        scale: key.scale.clone(),
                    },
                    None => Key {
                        root_midi: project.root_midi,
                        scale: project.scale.clone(),
                    },
                };
                self.document
                    .apply_set_section_key(section, Some(key), Some(repeat))?
            }
            ScoreControl::SectionTimeSignature(section) => {
                let meter = project
                    .section(section)
                    .context("Section missing")?
                    .conductor
                    .time_signature;
                let choices = TimeSignature::PRESETS;
                let index = choices
                    .iter()
                    .position(|&t| Some(t) == meter)
                    .map_or(0, |i| i + 1);
                let step = if coarse { 3 } else { 1 } * isize::from(sign);
                let next = (index as isize + step).rem_euclid(choices.len() as isize + 1) as usize;
                let meter = next.checked_sub(1).map(|i| choices[i]);
                self.document
                    .apply_set_section_time_signature(section, meter, repeat)?
            }
            ScoreControl::PlacementScope(id) => match self.block(id)?.home {
                Home::Section(_) => self.own_section_block(Some(id))?,
                Home::Instance(_) => self.revert_section_block(id)?,
                Home::Song => return Ok(None),
            },
            ScoreControl::PlacementContext(id) => self.context(id, Some(sign), repeat)?,
            ScoreControl::PlacementStart(id) | ScoreControl::PlacementLength(id) => {
                let block = self.block(id)?;
                let delta = i64::from(direction) * self.stride(&block, coarse);
                let start = i64::from(block.start_step());
                let len = i64::from(block.length_steps());
                if matches!(target, ScoreControl::PlacementStart(_)) {
                    self.span(id, None, start + delta, len, SpanEdge::Move, repeat)?
                } else {
                    self.span(id, None, start, len + delta, SpanEdge::Resize, repeat)?
                }
            }
            ScoreControl::PlacementPhase(id) => self.phase(id, Some(direction), repeat)?,
            ScoreControl::PlacementOffset(id) => {
                let block = self.block(id)?;
                let current = block
                    .offset_steps()
                    .context("Silence block has no offset")?;
                let stride = if coarse {
                    self.stride(&block, true) as i32
                } else {
                    1
                };
                self.offset(
                    id,
                    current.saturating_add(i32::from(direction) * stride),
                    repeat,
                )?
            }
        };
        Ok(Some(edit))
    }

    fn span(
        &self,
        id: Id,
        lane: Option<Id>,
        start: i64,
        length: i64,
        edge: SpanEdge,
        repeat: bool,
    ) -> Result<SongEdit> {
        let project = self.document.authored_project();
        let moved_start = edge != SpanEdge::Resize;
        let allow_negative_pickup = edge == SpanEdge::Pickup;
        let block = self.block(id)?;
        let lane = lane.unwrap_or(block.lane);
        project.lane(lane).context("Target lane missing")?;
        let home = block.home;
        ensure!(
            length >= i64::from(MIN_PLACEMENT_STEPS),
            "A placement is at least {MIN_PLACEMENT_STEPS} steps long"
        );
        let length_u32 = u32::try_from(length).context("Placement length exceeds step bounds")?;
        if let Some(placement) = block.as_play() {
            ensure!(
                placement.exceptions.iter().all(|e| e.step < length_u32),
                "Local exception lies past the shortened end"
            );
        }
        let end_step = start
            .checked_add(length)
            .context("Placement extends past arrangement bounds")?;
        if home == Home::Song {
            ensure!(start >= 0, "Song placements cannot start before bar 1");
        } else if !allow_negative_pickup && moved_start && start < i64::from(block.start_step()) {
            ensure!(start >= 0, "The placement already starts at bar 1");
        }
        ensure!(end_step > 0, "Placement must end after bar 1");
        let start_i32 = i32::try_from(start).context("Placement start exceeds step bounds")?;
        let bar_map = project.bar_map();
        let end_bar = bar_map.bars_covering(end_step as u64);
        ensure!(
            end_bar <= cadence_core::material::MAX_BARS,
            "Placement cannot extend past the {}-bar arrangement limit",
            cadence_core::material::MAX_BARS
        );
        let within = home.instance().and_then(|at| {
            project
                .section(at.section)
                .map(|sec| crate::sections::PlacedSection::from((&at, sec)))
        });
        if let Some(placed) = &within {
            let local = start - i64::from(placed.start_step);
            ensure!(
                local.unsigned_abs() <= cadence_core::material::MAX_SONG_STEPS as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        let mut edits = Vec::new();
        if home == Home::Song && end_bar > project.bars.get() {
            edits.push(Edit::SetBars { bars: end_bar });
        }
        let what = block_label(project, home, block.as_play().map(|pl| pl.node));
        let label = match (&within, moved_start) {
            (None, true) => {
                let span = bar_map.bar_at_step(start as u64);
                format!(
                    "Moved {what} → bar {} · step {}",
                    span.bar + 1,
                    start as u64 - span.start_step + 1
                )
            }
            (Some(placed), true) => {
                let local = start - i64::from(placed.start_step);
                if local < 0 {
                    format!("Moved {what} → pickup {local} steps before {}", placed.name)
                } else {
                    let sec_spb = project
                        .section(placed.section)
                        .and_then(|s| s.conductor.time_signature)
                        .unwrap_or(project.time_signature)
                        .steps_per_bar() as i64;
                    format!(
                        "Moved {what} → its bar {} · step {}",
                        local / sec_spb + 1,
                        local % sec_spb + 1
                    )
                }
            }
            (_, false) => format!("Resized {what} → {length} steps"),
        };
        let edit = match block.kind {
            BlockKind::Play { mut placement, .. } => {
                placement.start_step = start_i32;
                placement.length_steps = length_u32;
                project
                    .put_block(home, lane, placement)
                    .context("Placement owner missing")?
            }
            BlockKind::Silence { id, .. } => project
                .put_silence(home, id, lane, start_i32, length_u32)
                .context("The section this silence block belongs to is gone")?,
        };
        edits.push(edit);

        let first = start.max(0) as u32;
        let step = if moved_start {
            first
        } else {
            self.score.step.clamp(first, (end_step - 1).max(0) as u32)
        };
        Ok(SongEdit::new(edits, label)
            .gesture(self.drag.key(CoalesceKey::PlacementShape(id)), repeat)
            .focus(EditFocus::Position {
                placement: id,
                step,
            }))
    }
    /// Make a section's block (`placement`, or the selected block) this instance's own: a copy
    /// of it as an override (preserving full relative start including negative pickups, phase,
    /// offset, and exceptions), so that edits change this instance and no other.
    pub(super) fn own_section_block(&self, placement: Option<Id>) -> Result<SongEdit> {
        self.own_section_block_at(placement, None)
    }

    pub(super) fn own_section_block_at(
        &self,
        placement: Option<Id>,
        start_step: Option<u32>,
    ) -> Result<SongEdit> {
        let target_id = placement
            .or(self.score.placement())
            .context("No section block selected")?;
        let block = match start_step {
            Some(step) => self
                .score
                .block_at(self.document.authored_project(), target_id, None, step)
                .context("Placement missing")?,
            None => self.block(target_id)?,
        };
        let placed = block
            .home
            .instance()
            .and_then(|at| self.document.authored_project().section(at.section))
            .context("No section block under the cursor")?;
        let Home::Section(at) = block.home else {
            bail!("This block is already this {}'s own", placed.name);
        };
        let mut own_item = self
            .document
            .authored_project()
            .section(at.section)
            .and_then(|s| s.items.iter().find(|i| i.id() == target_id))
            .context("Section item missing")?
            .clone();
        let own_id = self.document.fresh_ids(1)?[0];
        let subject = match &mut own_item {
            Item::Play { placement, .. } => {
                placement.id = own_id;
                self.document
                    .authored_project()
                    .node(placement.node)
                    .map_or_else(|| "node".into(), Node::display_name)
            }
            Item::Silence { id, .. } => {
                *id = own_id;
                "Silence".to_string()
            }
        };
        let mut instance = self
            .document
            .authored_project()
            .instances
            .iter()
            .find(|i| i.id == at.id)
            .context("Section instance missing")?
            .clone();
        instance.overrides.push(own_item);
        let label = format!(
            "{subject} is this {}'s own here · edits stay on this instance · Revert to share with every {}",
            placed.name, placed.name
        );
        Ok(
            SongEdit::new(vec![Edit::PutInstance { instance }], label)
                .focus(EditFocus::Own(own_id)),
        )
    }

    /// Remove an instance-owned override block (`placement`) so the section's shared block plays
    /// here again.
    pub(super) fn revert_section_block(&self, placement: Id) -> Result<SongEdit> {
        let block = self.block(placement)?;
        let Home::Instance(at) = block.home else {
            bail!("This block is already shared across the section");
        };
        let placed = block
            .home
            .instance()
            .and_then(|at| self.document.authored_project().section(at.section))
            .context("No section block under the cursor")?;
        let lane = block.lane;
        let start_step = block.start_step().max(0) as u32;
        let subject = match &block.kind {
            BlockKind::Play { placement, .. } => self
                .document
                .authored_project()
                .node(placement.node)
                .map_or_else(|| "node".into(), Node::display_name),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let status = format!(
            "Reverted this {}'s {} · every {} plays here again",
            placed.name, subject, placed.name
        );
        Ok(
            SongEdit::new(vec![Edit::RemovePlacement { id: placement }], status).focus(
                EditFocus::RevealShared {
                    lane,
                    start: start_step,
                    instance: at.id,
                },
            ),
        )
    }

    pub(super) fn plan_edit(&self, op: ScoreEdit) -> Result<EditDecision> {
        let doc = self.document;
        let opt = |res: Result<Option<SongEdit>>| -> Result<EditDecision> {
            Ok(res?.map_or(EditDecision::Unchanged, EditDecision::Write))
        };
        let one = |res: Result<SongEdit>| -> Result<EditDecision> { res.map(EditDecision::Write) };
        match op {
            ScoreEdit::CreateLane { name, rack } => one(doc.apply_create_lane(name, rack)),
            ScoreEdit::UpdateLane { lane, rack, voice } => {
                opt(doc.apply_update_lane(lane, rack, voice))
            }
            ScoreEdit::RenameLane { lane, name } => one(doc.apply_rename_lane(lane, name)),
            ScoreEdit::ReorderLane { lane, target_index } => {
                one(doc.apply_reorder_lane(lane, target_index))
            }
            ScoreEdit::DeleteLane { lane } => one(doc.delete_lane_safe(lane)),
            ScoreEdit::PlacedLane {
                name,
                sound: PlacedSound::Rack(id),
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            } => one(doc.apply_placed_lane(PlacedLaneSpec {
                name,
                sound: LaneSound::Rack(id),
                length_steps,
                events,
                start_step,
                duration_steps,
                phase,
                voice,
            })),
            ScoreEdit::PlacedLane {
                sound: PlacedSound::New(_),
                ..
            } => unreachable!("new rack sound materialized before ScorePlanner::plan_edit"),
            ScoreEdit::PlaceNode {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => one(doc.apply_place_node(PlaceNodeSpec {
                lane,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            })),
            ScoreEdit::UpdatePlacement {
                placement,
                node,
                start_step,
                length_steps,
                phase,
                offset_steps,
                context,
                voice,
            } => opt(doc.apply_update_placement(
                self.score,
                UpdatePlacementSpec {
                    placement,
                    node,
                    start_step,
                    length_steps,
                    phase,
                    offset_steps,
                    context,
                    voice,
                },
            )),
            ScoreEdit::DeletePlacement { placement } => {
                one(doc.apply_delete_placement(self.score, placement))
            }
            ScoreEdit::SetException {
                placement,
                step,
                events,
            } => one(doc.apply_set_exception(placement, step, events)),
            ScoreEdit::SilenceLane {
                lane,
                start_step,
                length_steps,
                section,
                instance,
            } => one(doc.apply_silence_lane(lane, start_step, length_steps, section, instance)),
            ScoreEdit::CreateSection {
                name,
                start_step,
                length_steps,
            } => one(doc.apply_create_section(name, start_step, length_steps)),
            ScoreEdit::PlaceSection {
                section,
                start_step,
            } => one(doc.apply_place_section(section, start_step)),
            ScoreEdit::UnplaceSection { instance } => one(doc.apply_unplace_section(instance)),
            ScoreEdit::MoveSectionInstance {
                instance,
                start_step,
            } => one(doc.apply_move_section_instance(instance, start_step)),
            ScoreEdit::RenameSection { section, name } => {
                one(doc.apply_rename_section(section, name))
            }
            ScoreEdit::ResizeSection {
                section,
                length_steps,
            } => one(doc.apply_resize_section(section, length_steps, None)),
            ScoreEdit::DeleteSection { section } => one(doc.delete_section(section)),
            ScoreEdit::SetSectionKey { section, key } => {
                one(doc.apply_set_section_key(section, key, None))
            }
            ScoreEdit::SetSectionHarmony { section, harmony } => {
                one(doc.apply_set_section_harmony(section, harmony))
            }
            ScoreEdit::SetSectionTempo { section, bpm } => {
                one(doc.apply_set_section_tempo(section, bpm))
            }
            ScoreEdit::SetSectionTimeSignature {
                section,
                time_signature,
            } => one(doc.apply_set_section_time_signature(section, time_signature, false)),
            ScoreEdit::SetSectionFeel { section, amount } => {
                one(doc.apply_set_section_feel(section, amount))
            }
            ScoreEdit::SetSectionValue {
                section,
                address,
                value,
            } => opt(self.plan(ScoreGesture::Pin {
                pin: ScorePin::section(section, address),
                value,
            })),
            ScoreEdit::SetInstanceConductor {
                instance,
                conductor,
            } => one(doc.apply_set_instance_conductor(instance, conductor)),
            ScoreEdit::SetInstanceValue {
                instance,
                address,
                value,
            } => opt(self.plan(ScoreGesture::Pin {
                pin: ScorePin::instance(instance, address),
                value,
            })),
            ScoreEdit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => one(doc.apply_set_section_node_override(section, target, replacement)),
            ScoreEdit::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            } => one(doc.apply_set_instance_node_override(instance, target, replacement)),
            ScoreEdit::CaptureSection { section, at_step } => {
                doc.capture_section(self.score.step, section, at_step)
            }
            ScoreEdit::DetachSection { section, at_step } => {
                doc.detach_section(self.score.step, section, at_step)
            }
            ScoreEdit::OwnSectionBlock { placement } => one(self.own_section_block(placement)),
            ScoreEdit::RevertSectionBlock { placement } => {
                one(self.revert_section_block(placement))
            }
            ScoreEdit::SetTempo { bpm } => one(doc.apply_set_tempo(bpm)),
            ScoreEdit::SetTimeSignature { time_signature } => {
                one(doc.apply_set_time_signature(time_signature))
            }
            ScoreEdit::SetBars { bars } => one(doc.apply_set_bars(bars)),
            ScoreEdit::SetKey { root_midi, scale } => one(doc.apply_set_key(root_midi, scale)),
            ScoreEdit::SetTitle { title } => one(doc.apply_set_title(title)),
            ScoreEdit::SetTiming {
                launch,
                edits,
                late_tolerance_steps,
            } => opt(TimingChange::Set {
                launch,
                edits,
                late_tolerance_steps,
            }
            .plan(doc.authored_project())),
            ScoreEdit::SetSongHarmony { node } => one(doc.set_song_harmony(node)),
            ScoreEdit::SetSongFeel { amount } => one(doc.set_song_feel(amount, false)),
            ScoreEdit::SetEndRule { rule } => {
                let label = match rule {
                    EndRule::Loop => "loop to the start",
                    EndRule::Stop => "stop",
                    EndRule::Continue => "keep playing",
                };
                Ok(EditDecision::Write(SongEdit::new(
                    vec![Edit::SetEndRule { end: rule }],
                    format!("At the end the song will {label}"),
                )))
            }
            ScoreEdit::AddLaunchable { lane, entry } => one(doc.add_launchable(lane, entry)),
            ScoreEdit::DropLaunchable { lane, node } => one(doc.drop_launchable(lane, node)),
            ScoreEdit::Gesture(gesture) => opt(self.plan(gesture)),
        }
    }
}
