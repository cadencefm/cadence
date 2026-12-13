//! Cursor, voice, marquee and pitch locks travel with their Material Rack tile.
use super::{DeckState, EditScope, Target, TileId, Workspace};
use crate::layout::{Deck, MaterialEditScope, MaterialOccurrence, MaterialRackTab};
use crate::selection::PatternSelection;
use crate::{DeckKind, Id, NodeType, Project};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;
use std::sync::Arc;

impl MaterialOccurrence {
    /// All reads of a stage at one output step, including side inputs.
    /// Navigation can rank readings. Writing requires an unambiguous clock.
    pub(super) fn stage_readings(
        trace: &cadence_core::material::StepTrace,
        node: Id,
    ) -> impl Iterator<Item = (bool, i64, Id)> + '_ {
        trace.stages.iter().flat_map(move |stage| {
            let main = (stage.effective_node == node || stage.authored_node == node).then_some((
                !stage.output.active(),
                stage.stage_time,
                stage.effective_node,
            ));
            let sides = stage
                .side_inputs
                .iter()
                .filter(move |input| input.effective_node == node || input.authored_node == node)
                .map(|input| {
                    (
                        !input.value.active(),
                        input.stage_time,
                        input.effective_node,
                    )
                });
            main.into_iter().chain(sides)
        })
    }
    /// When a transform combines several source clocks, prefer the earliest
    /// active contribution to the inspected step. A trace-row click supplies
    /// its own explicit step and can select any other contribution.
    fn stage_step(
        self,
        project: &Project,
        node: Id,
        live: &[(crate::ParamRef, f32)],
    ) -> Result<Option<usize>> {
        let trace = project.trace_step(self.lane, self.song_step, live)?;
        let placement = match trace.resolution {
            cadence_core::material::StepResolution::ExplicitSilence {
                occluded_placement, ..
            } => occluded_placement,
            _ => trace.placement,
        };
        if placement != Some(self.placement) {
            return Ok(None);
        }
        let clocks = Self::stage_readings(&trace, node).map(|(inactive, time, _)| (inactive, time));
        clocks
            .min()
            .map(|(_, at)| project.editor_step(node, at))
            .transpose()
    }
}

impl crate::layout::MaterialRackState {
    pub(crate) fn output_for(&self, project: &Project, focused: Id) -> Id {
        self.output_node
            .filter(|&output| {
                project.contains_material(output, focused, self.edit_scope.override_scope())
            })
            .unwrap_or(focused)
    }

    /// Pan bounds and rendered positions share the same postorder walk.
    /// Main inputs land on row zero. Shared inputs retain all of their ports.
    pub(crate) fn patchbay_columns(
        project: &Project,
        output: Id,
        scope: Option<cadence_core::material::NodeOverrideScope>,
        mut place: impl FnMut(&crate::Node, usize, usize, &[(Id, &'static str)]),
    ) -> Vec<usize> {
        use std::collections::{hash_map::Entry, HashMap};
        let mut pending = vec![(output, false)];
        let mut dependencies = HashMap::new();
        let mut columns: HashMap<Id, usize> = HashMap::new();
        let mut rows = Vec::new();
        while let Some((id, expanded)) = pending.pop() {
            if !expanded {
                let Entry::Vacant(slot) = dependencies.entry(id) else {
                    continue;
                };
                let Some(node) = project.node(id) else {
                    continue;
                };
                let mut ports = node.body.source_roles();
                for (source, _) in &mut ports {
                    *source = project.resolve_node_override(scope, *source).0;
                }
                pending.push((id, true));
                pending.extend(ports.iter().rev().map(|&(source, _)| (source, false)));
                slot.insert((node, ports));
                continue;
            }
            let (node, ports) = &dependencies[&id];
            let col = ports
                .iter()
                .filter_map(|(id, _)| columns.get(id))
                .max()
                .map_or(0, |c| c + 1);
            columns.insert(id, col);
            if col == rows.len() {
                rows.push(0);
            }
            place(node, col, rows[col], ports);
            rows[col] += 1;
        }
        rows
    }

    /// Keep the requested scope even if its target is gone. The subject
    /// resolver rejects an expired local edit before it can reach a source.
    pub(crate) fn step_scope(&self) -> EditScope {
        self.edit_scope
            .local_placement()
            .map_or(EditScope::Definition, EditScope::Placement)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialPosition {
    step: usize,
    voice: usize,
    source: usize,
    selection: Arc<PatternSelection>,
    pitch_lock: Option<(Id, EditScope, u8, u8)>,
}

impl MaterialPosition {
    /// The selected voice is an index into pitch order at this musical step.
    fn move_to(
        &mut self,
        context: &super::MaterialContext<'_>,
        step: usize,
        voice: usize,
        resolve_pitch: bool,
    ) -> Option<u8> {
        self.step = context.clamped_step(step);
        if voice == 0 && !resolve_pitch {
            self.voice = 0;
            return None;
        }
        let voices = context.voices_at(self.step);
        self.voice = voice.min(voices.len().saturating_sub(1));
        voices
            .get(self.voice)
            .filter(|_| resolve_pitch)
            .map(|v| v.midi)
    }

    pub fn step(&self) -> usize {
        self.step
    }
    pub fn voice(&self) -> usize {
        self.voice
    }
    pub fn source(&self) -> usize {
        self.source
    }
    pub(crate) fn selection(&self) -> &PatternSelection {
        &self.selection
    }
    pub(crate) fn locked_range(&self, node: Id, scope: EditScope) -> Option<(u8, u8)> {
        self.pitch_lock
            .filter(|&(id, owner, ..)| id == node && owner == scope)
            .map(|(_, _, lo, hi)| (lo, hi))
    }
    pub(super) fn clear_pitch_lock(&mut self) {
        self.pitch_lock = None;
    }

    fn focus_stage(&mut self, step: usize) {
        self.step = step;
        self.source = 0;
        self.voice = 0;
    }
}

pub(crate) enum MaterialPick {
    Step,
    Voice(usize),
    Cell { midi: u8, voice: Option<usize> },
}

pub(crate) enum MaterialRange {
    Notes {
        start: (usize, u8),
        end: (usize, u8),
    },
    Steps(usize, usize),
    ExtendNotes(usize, u8),
    ExtendSteps(usize),
    All,
}

impl Deck {
    pub(super) fn bind_placement(&mut self, at: MaterialOccurrence, output: Id, cursor: usize) {
        let target = Target::Node(output);
        if self.target != target {
            self.target = target;
            self.state.reset_for_retarget();
        }
        if self
            .state
            .material
            .occurrence
            .is_some_and(|old| (old.visit, old.placement) != (at.visit, at.placement))
        {
            self.state
                .set_material_scope(MaterialEditScope::SharedSource);
        }
        let material = &mut self.state.material;
        material.occurrence = Some(at);
        material.output_node = Some(output);
        self.state.position.step = cursor;
    }
}

impl DeckState {
    pub(super) fn set_material_scope(&mut self, scope: MaterialEditScope) {
        if self.material.edit_scope != scope {
            self.material.edit_scope = scope;
            self.material.center_patchbay();
            self.position.selection = Arc::default();
            self.position.clear_pitch_lock();
        }
    }

    pub(super) fn focus_stage(&mut self, output: Id, step: usize) {
        if self.material.edit_scope.local_placement().is_some() {
            self.set_material_scope(MaterialEditScope::SharedSource);
        }
        self.material.output_node = Some(output);
        self.material.center_patchbay();
        self.position.focus_stage(step);
    }
}

impl Workspace {
    pub(in crate::controller) fn next_pattern_scope(&self, project: &Project) -> Option<EditScope> {
        match self.pattern_scope() {
            EditScope::Placement(_) => Some(EditScope::Definition),
            EditScope::Definition => self
                .material_context(project)
                .available_placement()
                .map(EditScope::Placement),
        }
    }

    fn material_deck_mut(&mut self, tile: TileId) -> Result<&mut Deck> {
        self.layout
            .deck_mut(tile)
            .filter(|deck| deck.kind == DeckKind::Pattern)
            .context("Material Rack closed")
    }

    pub(in crate::controller::editor) fn change_material_scope(
        &mut self,
        project: &Project,
        tile: TileId,
        scope: MaterialEditScope,
    ) -> Result<()> {
        match scope {
            MaterialEditScope::ThisVisit(id) => {
                ensure!(project.instance(id).is_some(), "Missing section visit")
            }
            MaterialEditScope::SharedSection(id) => {
                ensure!(project.section(id).is_some(), "Missing section")
            }
            MaterialEditScope::PlacementLocal(id) => {
                ensure!(project.any_placement(id).is_some(), "Missing placement")
            }
            MaterialEditScope::SharedSource => {}
        }
        let deck = self.material_deck_mut(tile)?;
        if let Target::Node(id) = deck.target {
            let authored = deck
                .state
                .material
                .edit_scope
                .authored_stage_id(project, id);
            deck.target = Target::Node(
                project
                    .resolve_node_override(scope.override_scope(), authored)
                    .0,
            );
        }
        deck.state.set_material_scope(scope);
        Ok(())
    }

    pub(super) fn inspect_stage(
        &mut self,
        project: &Project,
        tile: TileId,
        node: Id,
        step: Option<usize>,
        promote_output: bool,
        live: &[(crate::ParamRef, f32)],
    ) -> Result<()> {
        ensure!(project.node(node).is_some(), "Node missing");
        let deck = self.material_deck_mut(tile)?;
        let rack = &deck.state.material;
        let anchor = rack.output_node.or(match deck.target {
            Target::Node(id) => Some(id),
            _ => None,
        });
        let output = anchor
            .filter(|&root| {
                !promote_output
                    && project.node(root).is_some()
                    && project.contains_material(root, node, rack.edit_scope.override_scope())
            })
            .unwrap_or(node);
        let step = match (step, rack.occurrence) {
            (Some(step), _) => step % project.editor_period(node)?,
            (None, _) if deck.target == Target::Node(node) => deck.state.position.step,
            (None, Some(at)) if !promote_output => {
                at.stage_step(project, node, live)?.unwrap_or_default()
            }
            _ => 0,
        };
        deck.target = Target::Node(node);
        deck.state.focus_stage(output, step);
        self.layout.set_focus(tile);
        self.select_node(Some(node));
        self.sync_pattern_selection();
        Ok(())
    }

    pub fn pattern_selection(&self) -> &PatternSelection {
        self.pattern_state().position.selection()
    }

    fn selection_mut(&mut self) -> &mut PatternSelection {
        let node = self.subject.node();
        let scope = self.pattern_scope();
        let selection = Arc::make_mut(&mut self.pattern_state_mut().position.selection);
        selection.sync_context(node, scope);
        selection
    }

    pub(crate) fn sync_pattern_selection(&mut self) {
        if !self
            .pattern_selection()
            .matches_context(self.subject.node(), self.pattern_scope())
        {
            self.selection_mut();
        }
    }

    pub(crate) fn clear_pattern_selection(&mut self) {
        self.selection_mut().clear_multi();
    }

    pub(crate) fn set_paste_anchor(&mut self, midi: u8) {
        self.selection_mut().target_midi = Some(midi);
    }

    /// Scoped edits can create a replacement node for this same gesture.
    pub(crate) fn retain_drag_selection(&mut self, mut selection: PatternSelection) {
        if selection.scope == Some(self.pattern_scope()) {
            selection.node_id = self.subject.node();
            self.pattern_state_mut().position.selection = Arc::new(selection);
        }
    }

    pub(super) fn move_material_cursor(&mut self, project: &Project, step: usize, voice: usize) {
        self.position_material(project, step, voice, false);
    }

    fn position_material(
        &mut self,
        project: &Project,
        step: usize,
        voice: usize,
        resolve_pitch: bool,
    ) -> Option<u8> {
        let ctx = self.material_context(project);
        self.pattern_state_mut()
            .position
            .move_to(&ctx, step, voice, resolve_pitch)
    }

    pub(super) fn select_source(&mut self, project: &Project, source: usize) {
        let count = self
            .subject
            .node()
            .and_then(|n| project.node(n))
            .map_or(0, |n| n.body.source_ids().count());
        self.pattern_state_mut().position.source = source.min(count.saturating_sub(1));
    }

    pub(crate) fn begin_material(&mut self, scope: EditScope) {
        let state = self.pattern_state_mut();
        if state
            .material
            .occurrence
            .is_some_and(|at| matches!(scope, EditScope::Placement(id) if id != at.placement))
        {
            state.material.reset_for_retarget();
        }
        self.set_pattern_scope(scope);
        self.pattern_state_mut().position.focus_stage(0);
        self.sync_pattern_selection();
    }

    pub(crate) fn begin_definition(&mut self) {
        self.pattern_state_mut().material.reset_for_retarget();
        self.begin_material(EditScope::Definition);
        self.reset_pitch_viewport();
    }

    /// Browsing away from local edits must keep a way back to the original occurrence.
    pub(in crate::controller::editor) fn browse_material(&mut self, node: Option<Id>) {
        if self.selection().node() == node {
            return;
        }
        if matches!(self.pattern_scope(), EditScope::Placement(_)) {
            self.push_navigation(self.navigation(false));
        }
        self.select_library_material(node);
    }

    pub(in crate::controller::editor) fn select_library_material(&mut self, node: Option<Id>) {
        self.select_node(node);
        if self
            .layout
            .active_tile_id_for_kind(DeckKind::Pattern)
            .is_some_and(|id| self.layout.is_pinned(id) && id != self.layout.focus())
        {
            return;
        }
        self.begin_definition();
    }

    pub(crate) fn reset_pitch_viewport(&mut self) {
        let state = self.pattern_state_mut();
        state.pattern_pitch_scroll = 0;
        state.position.clear_pitch_lock();
    }

    pub(crate) fn lock_pitch_range(
        &mut self,
        node: Id,
        scope: EditScope,
        (lo, hi): (u8, u8),
        midi: Option<u8>,
    ) {
        let (lo, hi) = midi.map_or((lo, hi), |m| (lo.min(m), hi.max(m)));
        self.pattern_state_mut().position.pitch_lock = Some((node, scope, lo, hi));
    }

    pub(crate) fn detach_material(
        &mut self,
        tile: Option<TileId>,
        output: Id,
    ) -> anyhow::Result<()> {
        let state = self
            .material_viewport_mut(tile)
            .ok_or_else(|| anyhow::anyhow!("Material Rack closed"))?;
        state.material.reset_for_retarget();
        state.material.output_node = Some(output);
        state.position = MaterialPosition::default();
        Ok(())
    }

    /// A graph gesture never changes the Panel's time window or note selection.
    pub(crate) fn pan_material_patchbay(
        &mut self,
        project: &Project,
        tile: Option<TileId>,
        dx: isize,
        dy: isize,
        window: Option<super::GraphWindow>,
    ) -> bool {
        let Some(deck) = self.lens_at(DeckKind::Pattern, tile) else {
            return false;
        };
        let material = deck.state.material;
        if material.tab != MaterialRackTab::Patchbay {
            return false;
        }
        let Target::Node(focused) = deck.target else {
            return true;
        };
        let scope = material.edit_scope.override_scope();
        let output = project
            .resolve_node_override(scope, material.output_for(project, focused))
            .0;
        let mut position = None;
        let lengths = crate::layout::MaterialRackState::patchbay_columns(
            project,
            output,
            scope,
            |node, col, row, _| {
                if node.id == focused {
                    position = Some((col, row));
                }
            },
        );
        if let Some(view) = self.material_viewport_mut(tile) {
            let anchor = position.unwrap_or((lengths.len().saturating_sub(1), 0));
            view.material.pan_patchbay(anchor, &lengths, dx, dy, window);
        }
        true
    }

    pub(crate) fn pan_material(
        &mut self,
        tile: Option<TileId>,
        start: usize,
        visible: usize,
        max_start: usize,
        dx: isize,
        dy: isize,
    ) -> bool {
        const FINE_PAN_SPAN: usize = 8;
        const COARSE_PAN_STEPS: isize = 4;
        const PITCH_SPAN: isize = 127;
        let Some(state) = self.material_viewport_mut(tile) else {
            return false;
        };
        let stride = if visible <= FINE_PAN_SPAN {
            1
        } else {
            COARSE_PAN_STEPS
        };
        state.pattern_free_pan = true;
        state.pattern_step_scroll = start
            .saturating_add_signed(dx.saturating_mul(stride))
            .min(max_start);
        state.pattern_pitch_scroll = state
            .pattern_pitch_scroll
            .saturating_add(dy)
            .clamp(-PITCH_SPAN, PITCH_SPAN);
        true
    }

    pub(crate) fn set_material_tab(&mut self, tab: MaterialRackTab) {
        self.material_state_mut().tab = tab;
    }

    pub(crate) fn toggle_material_trace(&mut self) -> bool {
        let state = self.material_state_mut();
        state.trace_open = !state.trace_open;
        state.trace_open
    }

    pub(crate) fn pick_material(&mut self, project: &Project, step: usize, pick: MaterialPick) {
        let current = self.pattern_state().position.voice;
        let (voice, midi) = match pick {
            MaterialPick::Step => (current, None),
            MaterialPick::Cell { midi, voice } => (voice.unwrap_or(current), Some(midi.min(127))),
            MaterialPick::Voice(voice) => (voice, None),
        };
        let pitch =
            self.position_material(project, step, voice, matches!(pick, MaterialPick::Voice(_)));
        let step = self.pattern_state().position.step;
        let midi = midi.or(pitch);
        let selection = self.selection_mut();
        selection.clear_multi();
        selection.step_anchor = Some(step);
        if let Some(midi) = midi {
            selection.note_anchor = Some((step, midi));
            selection.target_midi = Some(midi);
        }
    }

    pub(crate) fn select_material_range(
        &mut self,
        project: &Project,
        range: MaterialRange,
    ) -> Option<String> {
        let node = self.subject.node()?;
        let ctx = self.material_context(project);
        let last = ctx.length().saturating_sub(1);
        let cursor = self.pattern_state().position.step;
        let all = matches!(range, MaterialRange::All);
        let (start, end, pitches) = match range {
            MaterialRange::Steps(a, b) => (a, b, None),
            MaterialRange::Notes {
                start: (a, lo),
                end: (b, hi),
            } => (a, b, Some((lo.min(hi).min(127), hi.max(lo).min(127)))),
            MaterialRange::ExtendSteps(end) => {
                let start = *self.selection_mut().step_anchor.get_or_insert(cursor);
                (start, end, None)
            }
            MaterialRange::ExtendNotes(end, midi) => {
                let voice = self.pattern_state().position.voice;
                let (start, anchor) = *self.selection_mut().note_anchor.get_or_insert_with(|| {
                    let voices = ctx.voices_at(cursor);
                    (
                        cursor,
                        voices
                            .get(voice)
                            .or_else(|| voices.first())
                            .map_or(midi, |v| v.midi),
                    )
                });
                (
                    start,
                    end,
                    Some((anchor.min(midi).min(127), anchor.max(midi).min(127))),
                )
            }
            MaterialRange::All => {
                let notes = matches!(self.pattern_scope(), EditScope::Placement(_))
                    || matches!(project.node_type(node), Ok(NodeType::Notes));
                (0, last, notes.then_some((0, 127)))
            }
        };
        let steps = (start.min(end).min(last), start.max(end).min(last));
        let (first, last) = steps;
        let (count, unit) = if let Some((lo, hi)) = pitches {
            let mut notes = BTreeSet::new();
            for step in first..=last {
                for voice in ctx.voices_at(step) {
                    if (lo..=hi).contains(&voice.midi) {
                        notes.insert((step, voice.midi));
                    }
                }
            }
            let count = notes.len();
            self.select_written_notes(project, notes, steps, (!all).then_some((lo, hi)));
            (count, "note")
        } else {
            let selection = self.selection_mut();
            selection.clear_multi();
            selection.step_range = Some(steps);
            self.move_material_cursor(project, first, self.pattern_state().position.voice);
            (last - first + 1, "step")
        };
        Some(format!(
            "Selected {count} {unit}{} ({}–{})",
            if count == 1 { "" } else { "s" },
            first + 1,
            last + 1
        ))
    }

    pub(crate) fn select_written_notes(
        &mut self,
        project: &Project,
        notes: BTreeSet<(usize, u8)>,
        steps: (usize, usize),
        pitches: Option<(u8, u8)>,
    ) {
        let bounds =
            pitches.unwrap_or_else(|| crate::selection::pitch_bounds(&notes).unwrap_or((0, 127)));
        let selection = self.selection_mut();
        selection.selected_notes = notes;
        selection.note_box = Some((steps, bounds));
        selection.step_range = Some(steps);
        self.move_material_cursor(project, steps.0, self.pattern_state().position.voice);
    }
}

impl Workspace {
    pub(in crate::controller::editor) fn focus_material(
        &mut self,
        project: &Project,
        tile: TileId,
    ) -> Result<()> {
        self.material_deck_mut(tile)?;
        self.layout.set_focus(tile);
        self.activate_focused_lens(project);
        Ok(())
    }

    pub(in crate::controller::editor) fn toggle_material_monitor(
        &mut self,
        project: &Project,
        node_id: Id,
    ) -> Result<String> {
        let current = self
            .selection()
            .node()
            .context("Material Rack has no source")?;
        Ok(self
            .material_state_mut()
            .toggle_monitor(node_id, current, project)
            .into())
    }

    /// Snapshot and freeze the active Pattern Notes vertical pitch viewport before a pointer
    /// note edit so consecutive note placements stay pinned under the pointer without jumping.
    pub(in crate::controller::editor) fn lock_pattern_pitch_viewport_for_edit(
        &mut self,
        playback: &crate::Playback,
        midi: Option<u8>,
    ) {
        let Some(node_id) = self.selection().node() else {
            return;
        };
        let scope = self.pattern_scope();
        if let Some(bounds) = self.pattern_state().position.locked_range(node_id, scope) {
            self.lock_pitch_range(node_id, scope, bounds, midi);
            return;
        }
        let project = playback.document().project();
        let context = self.material_context(project);
        let (key_root, _) = context.key_at(self.pattern_state().position.step());
        let length = context.length().max(1);
        let meter = context.meter_at(self.pattern_state().position.step());
        let (visible_steps, _) = Self::pattern_window(
            length,
            meter.steps_per_bar(),
            self.pattern_state().pattern_zoom(),
        );
        let page_start = if self.pattern_state().pattern_free_pan {
            self.pattern_state()
                .pattern_step_scroll
                .min(length.saturating_sub(visible_steps))
        } else {
            ((self.pattern_state().position.step() / visible_steps) * visible_steps)
                .min(length.saturating_sub(1))
        };
        let page_steps = visible_steps.min(length.saturating_sub(page_start)).max(1);
        let mut min_midi = 127u8;
        let mut max_midi = 0u8;
        for step_index in page_start..page_start + page_steps {
            for voice in context.voices_at(step_index) {
                min_midi = min_midi.min(voice.midi);
                max_midi = max_midi.max(voice.midi);
            }
        }
        let node_rack = context.destination().ok().flatten();
        let kit_layout = node_rack.and_then(|id| crate::navigation::kit_zone_layout(project, id));
        if kit_layout.is_none() && self.bloom().ghosts_visible() {
            let _ = self.collect_sibling_ghost_notes(
                playback,
                node_id,
                scope,
                self.material_state().occurrence,
                page_start..page_start + page_steps,
                (&mut min_midi, &mut max_midi),
            );
        }
        let (lo, hi) = crate::view::resolve_notes_pitch_range(
            min_midi,
            max_midi,
            kit_layout.as_ref(),
            key_root,
        );
        self.lock_pitch_range(node_id, scope, (lo, hi), midi);
    }
}
