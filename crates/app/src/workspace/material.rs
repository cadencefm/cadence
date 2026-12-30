//! Cursor, voice, marquee and pitch locks travel with their Material Rack tile.
use super::{DeckState, EditScope, Target, TileId, Workspace};
use crate::layout::{Deck, MaterialEditScope, MaterialOccurrence, MaterialRackTab};
use crate::selection::PatternSelection;
use crate::view::RollHeight;
use crate::{DeckKind, Id, NodeType, Project};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;
use std::sync::Arc;

impl MaterialOccurrence {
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
        let clocks = trace.stages.iter().flat_map(|stage| {
            let main = (stage.effective_node == node || stage.authored_node == node)
                .then_some((!stage.output.active(), stage.stage_time));
            let sides = stage
                .side_inputs
                .iter()
                .filter(|input| input.effective_node == node || input.authored_node == node)
                .map(|input| (!input.value.active(), input.stage_time));
            main.into_iter().chain(sides)
        });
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

    /// Only a playable placement can host local step exceptions.
    pub(crate) fn step_scope(&self, project: &Project) -> EditScope {
        let visit = self.occurrence.and_then(|at| at.visit);
        self.edit_scope
            .local_placement()
            .filter(|&id| {
                project
                    .block(id, visit)
                    .is_some_and(|b| b.as_play().is_some())
            })
            .map_or(EditScope::Definition, EditScope::Placement)
    }
}

/// The furthest a Notes lens can scroll from where it opened, in rows.
const PITCH_SPAN: isize = 127;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MaterialPosition {
    step: usize,
    voice: usize,
    source: usize,
    selection: Arc<PatternSelection>,
    held_pitches: Option<(Id, EditScope, PitchWindow)>,
    clicked: Option<ClickedNote>,
}

/// The pitches a Notes lens shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PitchWindow {
    /// Lowest and highest pitch with a row of its own.
    pub range: (u8, u8),
    /// The pitch to keep in the middle when the rows are too tall to fit. Otherwise the middle of
    /// the range.
    pub center: Option<u8>,
}

/// A selection made with the pointer, and the pitch that was in the middle of the lens. It stays
/// there while the selection does, so a click never moves the rows under the hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClickedNote {
    pub node: Id,
    pub scope: EditScope,
    pub step: usize,
    pub midi: Option<u8>,
    pub center: Option<u8>,
}

impl MaterialPosition {
    pub(crate) fn step(&self) -> usize {
        self.step
    }
    pub(crate) fn voice(&self) -> usize {
        self.voice
    }
    pub(crate) fn source(&self) -> usize {
        self.source
    }
    pub(crate) fn selection(&self) -> &PatternSelection {
        &self.selection
    }
    pub(crate) fn held_pitches(&self, node: Id, scope: EditScope) -> Option<PitchWindow> {
        self.held_pitches
            .filter(|&(id, owner, _)| id == node && owner == scope)
            .map(|(.., window)| window)
    }
    pub(crate) fn clicked(&self) -> Option<ClickedNote> {
        self.clicked
    }
    pub(super) fn release_pitches(&mut self) {
        self.held_pitches = None;
        self.clicked = None;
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
            self.position.release_pitches();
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
    /// The scope a phrase edit follows. A focused Material Rack edits in the scope it shows, and
    /// every other lens edits the shared source.
    pub(crate) fn phrase_scope(&self) -> MaterialEditScope {
        self.layout
            .focused()
            .filter(|deck| deck.kind == DeckKind::Pattern)
            .map_or_else(MaterialEditScope::default, |deck| {
                deck.state.material.edit_scope
            })
    }

    fn material_deck_mut(&mut self, tile: TileId) -> Result<&mut Deck> {
        self.layout
            .deck_mut(tile)
            .filter(|deck| deck.kind == DeckKind::Pattern)
            .context("Material Rack closed")
    }

    pub(super) fn change_material_scope(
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

    pub(crate) fn pattern_selection(&self) -> &PatternSelection {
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

    pub(crate) fn move_material_cursor(&mut self, project: &Project, step: usize, voice: usize) {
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
        let step = ctx.clamped_step(step);
        let position = &mut self.pattern_state_mut().position;
        position.step = step;
        if voice == 0 && !resolve_pitch {
            position.voice = 0;
            return None;
        }
        let voices = ctx.voices_at(step);
        position.voice = voice.min(voices.len().saturating_sub(1));
        voices
            .get(position.voice)
            .filter(|_| resolve_pitch)
            .map(|v| v.midi)
    }

    pub(crate) fn select_source(&mut self, project: &Project, source: usize) {
        let count = self
            .subject
            .node()
            .and_then(|n| project.node(n))
            .map_or(0, |n| n.body.source_ids().count());
        self.pattern_state_mut().position.source = source.min(count.saturating_sub(1));
    }

    pub(crate) fn begin_material(&mut self, scope: EditScope) {
        self.set_pattern_scope(scope);
        self.pattern_state_mut().position.focus_stage(0);
        self.sync_pattern_selection();
    }

    pub(crate) fn select_library_material(&mut self, node: Option<Id>) {
        self.select_node(node);
        self.begin_material(EditScope::Definition);
        self.reset_pitch_viewport();
    }

    pub(crate) fn reset_pitch_viewport(&mut self) {
        let state = self.pattern_state_mut();
        state.pattern_pitch_scroll = 0;
        state.position.release_pitches();
    }

    /// Keep showing `window` until the lens changes material or its zoom is reset.
    pub(crate) fn hold_pitches(&mut self, node: Id, scope: EditScope, window: PitchWindow) {
        self.pattern_state_mut().position.held_pitches = Some((node, scope, window));
    }

    pub(crate) fn set_roll_height(&mut self, tile: TileId, height: RollHeight) {
        if let Some(state) = self.material_viewport_mut(Some(tile)) {
            state.roll_height = Some(height);
        }
    }

    pub(crate) fn remember_click(&mut self, click: ClickedNote) {
        self.pattern_state_mut().position.clicked = Some(click);
    }

    /// Scroll the Notes lens by whole rows, downward when positive.
    pub(crate) fn scroll_pitches(&mut self, rows: isize) {
        let state = self.pattern_state_mut();
        state.pattern_pitch_scroll =
            (state.pattern_pitch_scroll + rows).clamp(-PITCH_SPAN, PITCH_SPAN);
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
