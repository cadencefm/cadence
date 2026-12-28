//! Unified Capsule Radial keyboard grammar, pointer operations, and semantic command execution.

use super::{
    PatternNoteTweak, PlacementQuickWrap, RadialCommand, RadialLeader, RadialMenuState,
    RadialOrigin, RadialPetalKind, RadialRing, RadialTarget,
};
use crate::document::CoalesceKey;
use crate::drafts::{Draft, WorkflowKind};
use crate::pointer::HoveredContext;
use crate::state::OverlayCard;
use crate::{
    App, BounceScope, ChainSite, FileHubTab, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
    Outcome, StageChoice, Workspace,
};
use anyhow::{ensure, Context, Result};
use cadence_core::material::{Id, Launchable, Node, TransformOp};
use cadence_core::mixer::RackRef;
use cadence_core::params::{InstrumentParam, ParamRef};
use cadence_core::rack::PanelPin;

impl App {
    /// Inspect the active Capsule Radial state when `ActiveOverlay::Radial` is open
    /// (including when `ActiveOverlay::ValueInput` is stacked directly on top of it via `=`).
    pub fn radial(&self) -> Option<&RadialMenuState> {
        self.overlays().radial()
    }

    pub(crate) fn radial_mut(&mut self) -> Option<&mut RadialMenuState> {
        self.overlays_mut().radial_mut()
    }

    /// Open the `Q` menu for whatever is under the pointer, or for the selection when nothing
    /// is. Focus and selection stay put. An item that works in the pointed lens goes there first.
    pub fn open_target_radial(&mut self) -> Result<Outcome> {
        let (_, origin) = self.radial_target_from_hover_or_focus();
        Ok(self.open_target_radial_at(origin))
    }

    pub(crate) fn open_target_radial_at(&mut self, origin: RadialOrigin) -> Outcome {
        if !self.pointed_is_stale() {
            let (target, _) = self.radial_target_from_hover_or_focus();
            let pointed = self
                .hovered_context()
                .filter(|at| at.radial_target == Some(target));
            self.open_radial_at(target, origin, pointed);
        }
        Outcome::default()
    }

    /// Summon a global Cursor Pie (`G` Go, `T` Transport, `Z` Layout/Zoom, `V` Lens, `Alt+Enter` Stage)
    /// anchored at the current mouse cursor when present (falling back to focused deck/window center).
    pub fn open_leader_radial(&mut self, leader: RadialLeader) {
        let origin =
            self.hovered_context()
                .map_or(RadialOrigin::Keyboard, |h| RadialOrigin::Pointer {
                    x: h.cursor_pos[0],
                    y: h.cursor_pos[1],
                });
        self.open_radial(RadialTarget::Leader(leader), origin);
    }

    /// Open a Capsule Radial for an explicit [`RadialTarget`] and [`RadialOrigin`].
    pub fn open_radial(&mut self, target: RadialTarget, origin: RadialOrigin) {
        self.open_radial_at(target, origin, None);
    }

    fn open_radial_at(
        &mut self,
        target: RadialTarget,
        origin: RadialOrigin,
        pointed: Option<HoveredContext>,
    ) {
        if target == RadialTarget::Leader(RadialLeader::Lens) {
            if let Some(tile_id) = self.hovered_context().and_then(|h| h.tile) {
                self.focus_tile(tile_id);
            }
        }
        let mut ring = self.build_radial_ring_at(target, pointed.as_ref());
        ring.hover_active = matches!(origin, RadialOrigin::Keyboard);
        // If opened on a deck with an active focused parameter control row, pre-focus its petal!
        if !matches!(
            target,
            RadialTarget::Leader(_) | RadialTarget::FocusedParam { .. }
        ) {
            if let Some(focused_addr) = self.focused_automatable_control_param() {
                if let Some(idx) = ring.petals.iter().position(
                    |p| matches!(p.kind, RadialPetalKind::Sculpt { address, .. } if address == focused_addr),
                ) {
                    ring.cursor = idx;
                }
            }
        }
        let title = ring.title.clone();
        let has_sculpt = ring.has_sculpt_petals();
        let leader = match target {
            RadialTarget::Leader(l) => Some(l),
            _ => None,
        };
        let prompt = match leader {
            Some(RadialLeader::Stage) => "Stage · changes pending at launch boundary".into(),
            None if has_sculpt => format!("{title} · Drag to adjust"),
            _ => title,
        };
        let state = RadialMenuState::new(target, origin, ring, pointed);
        self.overlays_mut().open_radial(state);
        self.feedback_mut().show_radial(prompt);
    }

    /// Go to where the menu was opened, once, before an edit that works in that lens. `None`
    /// means the lens no longer shows it, so the edit has nothing to act on.
    fn enter_pointed_lens(&mut self) -> Option<()> {
        let pointed = self.radial_mut().and_then(|menu| menu.pointed.take());
        let entered = pointed.map_or(Some(()), |at| self.select_pointed(at));
        if entered.is_none() {
            self.close_radial();
            self.set_status("That is no longer shown here · open its menu again");
        }
        entered
    }

    /// Runs an item that names what it edits as if from the lens the menu was opened over.
    fn edit_from_menu<R>(&mut self, edit: impl FnOnce(&mut Self) -> R) -> R {
        let tile = self.radial().and_then(|menu| menu.pointed()?.tile);
        self.edit_from(tile, edit)
    }

    pub fn close_radial(&mut self) {
        self.overlays_mut().close_radial();
        self.feedback_mut().close_radial();
    }

    /// Pop one sub-ring up when nested (`Backspace`), or close the radial if at the root ring.
    pub fn radial_pop_or_close(&mut self) -> bool {
        let Some(menu) = self.radial_mut() else {
            return false;
        };
        if !menu.pop() {
            self.close_radial();
        }
        true
    }

    pub(crate) fn radial_step_cursor(&mut self, delta: isize) {
        if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
            let len = ring.petals.len();
            if len == 0 {
                ring.cursor = 0;
                ring.hover_active = false;
                return;
            }
            if !ring.hover_active {
                ring.hover_active = true;
                ring.cursor = if delta >= 0 { 0 } else { len - 1 };
                return;
            }
            let cur = ring.clamped_cursor() as isize;
            ring.cursor = (cur + delta).rem_euclid(len as isize) as usize;
        }
    }

    pub(crate) fn radial_hover_petal(&mut self, index: usize) {
        if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
            if index < ring.petals.len() {
                ring.cursor = index;
                ring.hover_active = true;
            }
        }
    }

    pub(crate) fn radial_clear_hover(&mut self) {
        if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
            ring.hover_active = false;
        }
    }

    /// True when the petal at `index` on the active ring is an automatable `Sculpt` parameter
    /// that can open a `BIND ·` (`Macro / MIDI / Curve`) sub-ring.
    pub fn radial_petal_is_bindable_sculpt(&self, index: usize) -> bool {
        let Some(ring) = self.radial().and_then(RadialMenuState::active_ring) else {
            return false;
        };
        if ring.title.starts_with("BIND · ") {
            return false;
        }
        matches!(
            ring.petals.get(index).map(|p| &p.kind),
            Some(RadialPetalKind::Sculpt { .. })
        )
    }

    pub(crate) fn radial_open_petal_bind(&mut self, index: usize) -> Result<Outcome> {
        let target_bind = self
            .radial()
            .and_then(RadialMenuState::active_ring)
            .filter(|r| !r.title.starts_with("BIND · "))
            .and_then(|r| r.petals.get(index))
            .and_then(|p| match &p.kind {
                RadialPetalKind::Sculpt {
                    address,
                    label_override,
                    ..
                } => Some((
                    *address,
                    label_override.clone().unwrap_or_else(|| p.label.clone()),
                )),
                _ => None,
            });
        if let Some((address, label)) = target_bind {
            if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) {
                ring.cursor = index;
                ring.hover_active = true;
            }
            let mut bind_ring = self.build_param_bind_ring(address, &label);
            let hover_active = self
                .radial()
                .is_some_and(|s| matches!(s.origin, RadialOrigin::Keyboard));
            bind_ring.hover_active = hover_active;
            let prompt = format!("BIND · {label}");
            if let Some(state) = self.radial_mut() {
                state.push(bind_ring);
            }
            self.feedback_mut().show_radial(prompt);
        }
        Ok(Outcome::default())
    }

    pub(crate) fn radial_reset_petal_param(&mut self, index: usize) -> Result<Outcome> {
        let kind = {
            let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
                return Ok(Outcome::default());
            };
            if index >= ring.petals.len() {
                return Ok(Outcome::default());
            }
            ring.cursor = index;
            ring.hover_active = true;
            ring.petals[index].kind.clone()
        };
        match kind {
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled {
                    self.set_status("Load a sample first before adjusting sample frame bounds");
                    return Ok(Outcome::default());
                }
                self.edit_from_menu(|app| app.reset_param_default(address))
            }
            RadialPetalKind::NoteSculpt { step, field, .. } => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                self.reset_note_sculpt_field(step, field)
            }
            _ => Ok(Outcome::default()),
        }
    }

    /// Unified keyboard handler for `ResponderId::Radial` across ALL Pies (`Q`, `G`, `T`, `Z`, `V`,
    /// `Right-Click`, `Stage`, and nested sub-rings) with zero forked `root_leader` tables.
    pub(crate) fn handle_radial_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }

        if key.modifiers.contains(KeyModifiers::ALT) {
            if self.radial().and_then(RadialMenuState::leader) == Some(RadialLeader::Stage)
                && key.code == crate::commands::dialog::ACCEPT
            {
                self.close_radial();
                return self.finish_staging(StageChoice::Fire);
            }
            return Ok(Outcome::default());
        }

        let repeat = key.kind == KeyEventKind::Repeat;
        let in_stage = self.radial().and_then(RadialMenuState::leader) == Some(RadialLeader::Stage);

        if key.code == crate::commands::dialog::CANCEL {
            if !repeat {
                self.close_radial();
                if in_stage {
                    self.set_status("Still staging · finish or discard the staged changes");
                }
            }
            return Ok(Outcome::default());
        }

        // Single-tap left-hand `[tag]` resolution directly against the active `RadialRing`.
        if let KeyCode::Char(c) = key.code {
            if c != ' ' {
                let matched = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .and_then(|ring| ring.match_char(c));
                if let Some(idx) = matched {
                    if repeat {
                        return Ok(Outcome::default());
                    }
                    let was_focused = self
                        .radial()
                        .and_then(RadialMenuState::active_ring)
                        .is_some_and(|r| r.clamped_cursor() == idx);
                    if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut)
                    {
                        ring.cursor = idx;
                        ring.hover_active = true;
                    }
                    let is_sculpt = self
                        .radial()
                        .and_then(RadialMenuState::active_ring)
                        .and_then(|r| r.petals.get(idx))
                        .is_some_and(|p| p.is_sculpt());
                    if is_sculpt {
                        if was_focused && self.radial_petal_is_bindable_sculpt(idx) {
                            return self.radial_open_petal_bind(idx);
                        }
                        return Ok(Outcome::default());
                    }
                    return self.activate_radial_petal(idx);
                }
            }
        }

        match key.code {
            crate::commands::dialog::NEXT | crate::commands::dialog::ADVANCE => {
                self.radial_step_cursor(1);
                Ok(Outcome::default())
            }
            crate::commands::dialog::PREVIOUS | crate::commands::dialog::BACK => {
                self.radial_step_cursor(-1);
                Ok(Outcome::default())
            }
            KeyCode::Right => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.radial_scrub_focused(1, coarse)
            }
            KeyCode::Left => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.radial_scrub_focused(-1, coarse)
            }
            crate::commands::dialog::RESET => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.radial_reset_focused_param()
            }
            crate::commands::dialog::EXACT => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.radial_open_focused_exact_input()
            }
            crate::commands::dialog::ACCEPT | KeyCode::Char(' ') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                let cursor = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .map_or(0, RadialRing::clamped_cursor);
                self.activate_radial_petal(cursor)
            }
            KeyCode::Backspace => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.radial_pop_or_close();
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn focused_radial_sculpt_kind(&self) -> Option<RadialPetalKind> {
        self.radial()
            .and_then(RadialMenuState::active_ring)
            .and_then(RadialRing::focused_petal)
            .filter(|p| p.is_sculpt())
            .map(|p| p.kind.clone())
    }

    fn radial_reset_focused_param(&mut self) -> Result<Outcome> {
        match self.focused_radial_sculpt_kind() {
            Some(RadialPetalKind::Sculpt {
                address, disabled, ..
            }) => {
                if disabled {
                    self.set_status("Load a sample first before adjusting sample frame bounds");
                    return Ok(Outcome::default());
                }
                self.edit_from_menu(|app| app.reset_param_default(address))
            }
            Some(RadialPetalKind::NoteSculpt { step, field, .. }) => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                self.reset_note_sculpt_field(step, field)
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn radial_open_focused_exact_input(&mut self) -> Result<Outcome> {
        match self.focused_radial_sculpt_kind() {
            Some(RadialPetalKind::Sculpt {
                address, disabled, ..
            }) => {
                if disabled {
                    self.set_status("Load a sample first before entering sample frame bounds");
                    return Ok(Outcome::default());
                }
                self.edit_from_menu(|app| app.begin_param_value_input(address, String::new()))
            }
            Some(RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            }) => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                self.begin_note_sculpt_value_input(node_id, step, field)
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn radial_scrub_focused(&mut self, dir: i8, coarse: bool) -> Result<Outcome> {
        match self.focused_radial_sculpt_kind() {
            Some(RadialPetalKind::Sculpt {
                address, disabled, ..
            }) => {
                if disabled {
                    self.set_status("Load a sample first before scrubbing sample frame bounds");
                    return Ok(Outcome::default());
                }
                self.edit_from_menu(|app| app.nudge_param(address, dir, coarse, true))
            }
            Some(RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            }) => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                self.nudge_note_sculpt_field(node_id, step, field, dir, coarse)
            }
            _ => Ok(Outcome::default()),
        }
    }

    /// Directly scrub the `Sculpt` or `NoteSculpt` petal at `index` on the active ring to
    /// normalized `norm` (`0.0..=1.0`), coalescing pointer drags into a single Undo transaction.
    pub(crate) fn scrub_radial_petal_norm(&mut self, index: usize, norm: f32) -> Result<Outcome> {
        let kind = {
            let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
                return Ok(Outcome::default());
            };
            if index >= ring.petals.len() {
                return Ok(Outcome::default());
            }
            ring.cursor = index;
            ring.hover_active = true;
            ring.petals[index].kind.clone()
        };
        match kind {
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled {
                    self.set_status("Load a sample first before scrubbing sample frame bounds");
                    return Ok(Outcome::default());
                }
                let key = self.pointer_drag_session().param_key(address);
                self.edit_from_menu(|app| {
                    app.set_param_normalized_with_key(address, norm, Some(key))
                })
            }
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                let key = self.pointer_drag_session().key(CoalesceKey::NoteSculpt {
                    node: node_id,
                    scope: self.workspace().pattern_scope(),
                    step,
                    field,
                });
                self.set_note_sculpt_field_norm(step, field, norm, key)
            }
            _ => Ok(Outcome::default()),
        }
    }

    /// Activate the petal at `index` on the active [`RadialRing`]:
    /// - `Action`: closes the radial and executes the command
    /// - `SubRing`: pushes the child ring onto the sub-ring stack
    /// - `Sculpt` / `NoteSculpt`: opens exact `ValueInput` stacked on top of the radial (`Esc`/`Enter` returns to radial)
    pub(crate) fn activate_radial_petal(&mut self, index: usize) -> Result<Outcome> {
        let petal = {
            let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
                return Ok(Outcome::default());
            };
            if index >= ring.petals.len() {
                return Ok(Outcome::default());
            }
            ring.cursor = index;
            ring.hover_active = true;
            ring.petals[index].clone()
        };

        match petal.kind {
            RadialPetalKind::SubRing { title, petals } => {
                if let Some(state) = self.radial_mut() {
                    let mut child = RadialRing::new(title, None, petals);
                    child.hover_active = matches!(state.origin, RadialOrigin::Keyboard);
                    state.push(child);
                }
                Ok(Outcome::default())
            }
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled {
                    self.set_status("Load a sample first before entering sample frame bounds");
                    return Ok(Outcome::default());
                }
                self.edit_from_menu(|app| app.begin_param_value_input(address, String::new()))
            }
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => {
                if self.enter_pointed_lens().is_none() {
                    return Ok(Outcome::default());
                }
                self.begin_note_sculpt_value_input(node_id, step, field)
            }
            RadialPetalKind::Action { command, .. } => {
                // `ResetParamDefault` and `ExactParamInput` inside a `BIND ·` sub-ring keep
                // or stack onto the radial cleanly!
                match command {
                    RadialCommand::ResetParamDefault { address } => {
                        self.edit_from_menu(|app| app.reset_param_default(address))
                    }
                    RadialCommand::ExactParamInput { address } => self
                        .edit_from_menu(|app| app.begin_param_value_input(address, String::new())),
                    other => {
                        if other.works_in_lens() && self.enter_pointed_lens().is_none() {
                            return Ok(Outcome::default());
                        }
                        let tile = self.radial().and_then(|menu| menu.pointed()?.tile);
                        self.close_radial();
                        match (other, tile) {
                            (RadialCommand::ResetDeckZoom { deck }, Some(tile)) => {
                                self.reset_zoom_at(deck, Some(tile));
                                Ok(Outcome::default())
                            }
                            (other, tile) => {
                                self.edit_from(tile, |app| app.execute_radial_command(other))
                            }
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn execute_radial_command(&mut self, command: RadialCommand) -> Result<Outcome> {
        match command {
            // ── Shared Entity Verbs ──
            RadialCommand::Object(command) => self.run_object_command(command),

            // ── Arrange Placement ──
            RadialCommand::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.apply_pointer_op(crate::pointer::ScoreOp::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            }),
            RadialCommand::InspectPlacement { placement_id } => {
                self.select_placement(placement_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::WrapPlacement { placement_id, wrap } => {
                let op = match wrap {
                    PlacementQuickWrap::TransposeUpOctave => {
                        TransformOp::Transpose { semitones: 12 }
                    }
                    PlacementQuickWrap::TransposeDownOctave => {
                        TransformOp::Transpose { semitones: -12 }
                    }
                    PlacementQuickWrap::Reverse => TransformOp::Reverse,
                    PlacementQuickWrap::Swing => TransformOp::Swing { amount: 0.18 },
                    PlacementQuickWrap::Chance => TransformOp::Chance {
                        probability: 0.75,
                        seed: 1,
                    },
                    PlacementQuickWrap::RatchetDouble => TransformOp::Ratchet { count: 2 },
                };
                self.apply_wrap(ChainSite::Placement(placement_id), op, Vec::new(), None)
            }
            RadialCommand::OpenWrapPlacementForm { placement_id } => {
                self.begin_wrap(ChainSite::Placement(placement_id))
            }
            RadialCommand::ForkPlacement { placement_id } => self.fork_for_placement(placement_id),
            RadialCommand::OwnSectionBlock {
                placement_id,
                start_step,
            } => {
                let owners = self.owners();
                owners.workspace.focus_score_block(
                    owners.doc.project(),
                    placement_id,
                    start_step,
                )?;
                self.own_section_block(Some(placement_id))
            }
            RadialCommand::RevertSectionBlock { placement_id } => {
                self.revert_section_block(placement_id)
            }
            RadialCommand::ClearPlacementExceptions { placement_id } => {
                self.clear_all_placement_exceptions(placement_id)
            }
            RadialCommand::DuplicatePlacement {
                lane_id,
                placement_id,
                start_step,
            } => {
                ensure!(
                    self.workspace().score_hit(
                        self.doc().project(),
                        lane_id,
                        placement_id,
                        start_step
                    ),
                    "Placement changed"
                );
                let owners = self.owners();
                owners.workspace.focus_score_block(
                    owners.doc.project(),
                    placement_id,
                    start_step,
                )?;
                self.duplicate_placement_to(placement_id, None, None)
            }
            RadialCommand::BounceLane { lane_id } => {
                self.prepare_bounce(Some(BounceScope::Lane(lane_id)), None, true, None)
            }

            // ── Arrange Lane ──
            RadialCommand::CreateAndPlacePatternOnLane { lane_id, step } => {
                self.create_and_place_pattern_on_lane(lane_id, step)
            }
            RadialCommand::PlaceExistingOnLane { lane_id, step } => {
                self.open_place_existing_on_lane_picker(lane_id, step)
            }
            RadialCommand::AuditionLane { lane_id } => {
                if let Ok(out) = self.lane_audition(lane_id) {
                    Ok(out)
                } else if let Some(rack_id) = self.lane(lane_id).map(|l| l.rack) {
                    self.audition_rack_preview(rack_id)
                } else {
                    Ok(Outcome::default())
                }
            }
            RadialCommand::OpenRack { rack } => {
                self.open_rack(rack)?;
                Ok(Outcome::default())
            }
            RadialCommand::ToggleFoldSharedLanes => self.toggle_fold_shared_lanes(),

            // ── Arrange Section ──
            RadialCommand::EditSection { section_id } => {
                self.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            RadialCommand::AppendSectionPass { section_id } => self.append_section_pass(section_id),

            // ── Pattern ──
            RadialCommand::CreateRootMaterial { tile, kind } => {
                self.create_root_material_in_tile(tile, kind)
            }
            RadialCommand::OpenCreateChooser => self.begin_create(),
            RadialCommand::QuantizePatternNotes {
                node_id,
                step,
                mode,
            } => self.quantize_pattern_notes(node_id, step, mode),
            RadialCommand::OpenMaterialInPattern { node_id } => {
                self.select_node(node_id)?;
                self.show_workspace(Workspace::Pattern);
                Ok(Outcome::default())
            }
            RadialCommand::PlaceMaterialOnSelectedLane { node_id } => {
                let lane_id = self
                    .selected_lane()
                    .or_else(|| self.doc().project().lanes.first().map(|l| l.id))
                    .context("No lane available to place material")?;
                self.place_existing_node_on_lane(lane_id, node_id, self.workspace().arrange().step)
            }
            RadialCommand::AddMaterialToLaunch { node_id } => {
                let lane = self
                    .bank_slot()
                    .map(|slot| slot.lane)
                    .context("No lane available for launch slot")?;
                self.add_launchable(lane, Launchable::new(node_id))
            }
            RadialCommand::EditNodeDefinition { node_id } => {
                Draft::edit(self.doc().project(), node_id).and_then(|d| self.begin_authoring(d))
            }
            RadialCommand::PatternTransform { node_id, op } => {
                self.apply_pattern_quick_transform(node_id, op)
            }
            RadialCommand::DerivePattern { node_id } => {
                self.begin_authoring(Draft::derive(Some(node_id)))
            }
            RadialCommand::ForkNode { node_id } => {
                let source = self.node(node_id).context("Node missing")?;
                let name = source.name_str().map(|orig| {
                    crate::unique_name_in(
                        &format!("{orig} fork"),
                        self.doc().project().nodes.iter().filter_map(Node::name_str),
                    )
                });
                self.apply_fork_node(node_id, name, None)
            }
            RadialCommand::AuditionNode { node_id } => {
                if self.audition_node() == Some(node_id) {
                    self.stop_audition()
                } else {
                    self.start_audition(node_id, None)
                }
            }
            RadialCommand::TogglePatternGhosts => Ok(self.toggle_pattern_ghosts()),
            RadialCommand::PatternVoicing { op } => self.apply_phrase_voicing_op(op),
            RadialCommand::PatternStackVoice => self.stack_chord_voice(),
            RadialCommand::PatternTonnetz { op } => self.apply_phrase_plr(op),
            RadialCommand::PatternTieMerge => self.apply_phrase_tie_merge(),
            RadialCommand::PatternTupletSplit { divisor } => {
                self.apply_phrase_tuplet_split(divisor)
            }
            RadialCommand::PatternNoteTweak { step, tweak } => {
                self.set_cursor(step);
                match tweak {
                    PatternNoteTweak::VelocityUp => self.edit_selected_voice_velocity(0.10, false),
                    PatternNoteTweak::VelocityDown => {
                        self.edit_selected_voice_velocity(-0.10, false)
                    }
                    PatternNoteTweak::GateUp => self.edit_selected_voice_gate(0.25, false),
                    PatternNoteTweak::CycleCondition => self.cycle_step_condition(1),
                    PatternNoteTweak::CycleConditionPrev => self.cycle_step_condition(-1),
                    PatternNoteTweak::ProbabilityDown => {
                        self.edit_selected_voice_probability(-0.25, false)
                    }
                    PatternNoteTweak::RetriggerUp => self.edit_selected_voice_retrigger(1),
                    PatternNoteTweak::OffsetFineUp => {
                        self.edit_selected_voice_offset(1, false, false)
                    }
                }
            }
            RadialCommand::InsertPatternNote { step } => {
                self.set_cursor(step);
                self.stack_chord_voice()
            }
            RadialCommand::DeletePatternNote { step } => {
                self.set_cursor(step);
                self.delete_selected_voice()
            }
            RadialCommand::ToggleRhythmStep { node_id, step } => {
                self.edit_rhythm_step(node_id, step, crate::editing::RhythmChange::Toggle)
            }
            RadialCommand::ClearRhythmStep { node_id, step } => {
                self.edit_rhythm_step(node_id, step, crate::editing::RhythmChange::Clear)
            }
            RadialCommand::NewEuclideanNode => {
                if let Some(draft) = Draft::new_node_for_key('e', self.doc().project()) {
                    self.begin_authoring(draft)
                } else {
                    self.begin_create()
                }
            }
            RadialCommand::SetNodeValueMode { node_id, mode } => {
                self.set_value_mode(node_id, Some(mode))
            }
            RadialCommand::DeleteValuePoint { node_id, step } => {
                self.workspace_mut().select_node(Some(node_id));
                self.set_cursor(step);
                self.delete_value_point()
            }
            RadialCommand::AssignValueToParam { node_id } => {
                let mut ctx = self.workflow_context();
                ctx.node = Some(node_id);
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::FreezeNode { node_id } => {
                self.workspace_mut().select_node(Some(node_id));
                self.freeze_selected_node()
            }
            RadialCommand::InspectNode { node_id } => {
                self.workspace_mut().select_node(Some(node_id));
                self.open_card_overlay(OverlayCard::Inspect, 0);
                Ok(Outcome::default())
            }

            // ── Rack Module / Cable / Zone ──
            RadialCommand::RackAddModule {
                rack_id,
                zone_id,
                kind,
            } => self.apply_rack_add_module(rack_id, zone_id, kind, None),
            RadialCommand::RackTogglePinModule {
                rack_id,
                zone_id,
                module_id,
            } => self.radial_toggle_pin_module(rack_id, zone_id, module_id),
            RadialCommand::OpenPresetBrowser { rack_id } => {
                self.set_selected_rack(RackRef::Rack(rack_id));
                self.open_preset_browser()
            }
            RadialCommand::AuditionRack { rack_id } => self.audition_rack_preview(rack_id),
            RadialCommand::RackAddZone { rack_id } => self.open_rack_add_zone_picker(rack_id),
            RadialCommand::BrowseSamples => self.browse_samples(),
            RadialCommand::BrowseRackSamples { rack_id } => {
                self.set_selected_rack(RackRef::Rack(rack_id));
                self.browse_samples()
            }
            RadialCommand::RackOpenWaveform { rack_id } => self.rack_open_waveform(rack_id),
            RadialCommand::RouteRack { rack_id } => self.open_graph_route_rack_picker(rack_id),

            // ── Effect ──
            RadialCommand::OpenGrooveBrowser { device_id } => {
                self.open_groove_browser_for(device_id)
            }
            RadialCommand::ForkGroove { device_id } => {
                self.fork_filter_groove_to_pattern(device_id)
            }
            RadialCommand::MoveEffect { device_id, delta } => {
                self.reorder_effect_in_rack(device_id, delta)
            }
            RadialCommand::MoveEffectRack { device_id } => {
                self.open_move_effect_rack_picker(device_id)
            }
            RadialCommand::ShowModLinks => self.open_focused_links_menu(),
            RadialCommand::AddEffect { rack, kind } => {
                self.apply_add_effect(rack, kind.slug().into())
            }
            RadialCommand::AddRackModulator { rack, kind } => {
                self.apply_rack_add_modulator(rack, kind, None)
            }
            RadialCommand::CycleRackModulatorTriggerLane { rack, modulator } => self
                .apply_pointer_op(crate::pointer::ChainOp::CycleRackModulatorTriggerLane {
                    rack,
                    modulator,
                }),
            RadialCommand::AddRackModLink {
                rack,
                from_mod,
                target,
            } => self.apply_rack_add_mod_link(rack, from_mod, target, 0.5),
            RadialCommand::FocusRackChain { rack, focus } => {
                self.apply_pointer_op(crate::pointer::ChainOp::FocusRackChain { rack, focus })
            }

            // ── Mixer Rack ──
            RadialCommand::OpenChainStage { node_id } => {
                self.select_node(node_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::WrapChainStage { site } => self.begin_wrap(site),
            RadialCommand::UnwrapChainStage { site, node_id } => self.apply_unwrap(site, node_id),
            RadialCommand::AddBusRack => self.begin_workflow(WorkflowKind::BusRack),
            RadialCommand::AddDuck { target } => {
                self.set_selected_rack(target);
                self.begin_workflow(WorkflowKind::Duck)
            }
            RadialCommand::CreateSend { rack } => {
                self.set_selected_rack(rack);
                self.begin_workflow(WorkflowKind::Send)
            }
            RadialCommand::ClearRackMeters { rack } => Ok(self.clear_meters(Some(rack))),

            // ── Sample Deck ──
            RadialCommand::SampleAudition {
                rack_id,
                zone_id,
                module_id,
                slice_index,
            } => self.audition_sample_slice(rack_id, zone_id, module_id, slice_index),
            RadialCommand::SampleDetectTransients {
                rack_id,
                zone_id,
                module_id,
            } => self.auto_slice_transients(rack_id, zone_id, module_id),
            RadialCommand::SampleEqualGridSlice {
                rack_id,
                zone_id,
                module_id,
            } => self.auto_slice_grid(rack_id, zone_id, module_id),
            RadialCommand::SampleRenameSlice {
                rack_id,
                zone_id,
                module_id,
                slice_index,
            } => self.begin_rename_sample_slice(rack_id, zone_id, module_id, slice_index),
            RadialCommand::SampleClearSlices {
                rack_id,
                zone_id,
                module_id,
            } => self.clear_sample_slices(rack_id, zone_id, module_id),
            RadialCommand::SampleProcess {
                rack_id,
                zone_id,
                module_id,
                op,
            } => self.apply_process_sample(rack_id, zone_id, module_id, op),
            RadialCommand::SampleBuildPadKit {
                rack_id,
                zone_id,
                module_id,
            } => self.open_slice_to_kit_picker(rack_id, zone_id, module_id),
            RadialCommand::SampleWriteRiff {
                rack_id,
                zone_id,
                module_id,
            } => self.apply_write_sample_riff_metadata(rack_id, zone_id, module_id),
            RadialCommand::SampleBrowseAssign => self.browse_samples(),

            // ── Bank ──
            RadialCommand::BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = self.doc().project().lanes.get(lane_idx) else {
                    return Ok(Outcome::default());
                };
                let node_id = slot_idx
                    .and_then(|s| lane.launch.get(s))
                    .or_else(|| lane.launch.first())
                    .map(|l| l.node)
                    .or_else(|| lane.placements.first().map(|p| p.node));
                if let Some(id) = node_id {
                    self.select_node(id)?;
                }
                Ok(Outcome::default())
            }
            RadialCommand::BankAudition { lane_idx, slot_idx } => {
                let slot = slot_idx.unwrap_or_else(|| self.bank_ui().slot_index());
                if self
                    .focus_bank_part(crate::workspace::BankTarget::Slot {
                        lane: lane_idx,
                        slot,
                    })
                    .is_none()
                {
                    return Ok(Outcome::default());
                }
                self.bank_parts_audition_part()
            }

            // ── Graph ──
            RadialCommand::GraphOpenNode(target) => self.open_graph_target(target),

            // ── Macros & Per-Parameter Bindings ──
            RadialCommand::MacroAddBinding { index } => {
                let owners = self.owners();
                owners
                    .workspace
                    .focus_macro(owners.doc.project(), usize::from(index), None);
                self.open_macro_bind_picker(index)
            }
            RadialCommand::ClearMacro { index } => self.apply_clear_macro(index),
            RadialCommand::MidiLearnParam { address } => self.arm_midi_learn_param(address),
            RadialCommand::BindParamToMacro { address, slot } => {
                self.apply_bind_macro(slot, address, 0.0, 1.0)
            }
            RadialCommand::AttachModulation { address, node } => {
                let mut ctx = self.workflow_context();
                ctx.mod_target = Some(address);
                if let Some(nid) = node {
                    ctx.node = Some(nid);
                }
                if let ParamRef::Macro { index } = address {
                    ctx.macro_slot = Some(index);
                }
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::UnlinkAllModulations { address } => {
                let ids: Vec<Id> = self
                    .doc()
                    .project()
                    .modulations
                    .iter()
                    .filter(|m| m.target == address)
                    .map(|m| m.id)
                    .collect();
                let mut out = Outcome::default();
                for id in ids {
                    out.merge(self.apply_delete_modulation(id)?);
                }
                Ok(out)
            }
            RadialCommand::ResetParamDefault { address } => self.reset_param_default(address),
            RadialCommand::ExactParamInput { address } => {
                self.begin_param_value_input(address, String::new())
            }

            // ── Global Leader Commands ──
            RadialCommand::GoDeck(deck) => self.open_deck(deck),
            RadialCommand::ToggleOutputMonitor => self.toggle_output_monitor(),
            RadialCommand::EnterJam => Ok(self.enter_jam()),
            RadialCommand::OpenFileHub => {
                self.open_file_hub(FileHubTab::Quick);
                Ok(Outcome::default())
            }
            RadialCommand::OpenLinksMenu => self.open_focused_links_menu(),
            RadialCommand::OpenSongProperties => {
                self.open_song_properties(crate::song_props::SongPropRow::Title, false);
                Ok(Outcome::default())
            }
            RadialCommand::OpenSettings => {
                self.open_settings_overlay();
                Ok(Outcome::default())
            }
            RadialCommand::FollowSource => self.execute_go_follow_source(),
            RadialCommand::NavigateEdge { end } => {
                self.navigate_edge(end);
                self.normalize_focus();
                Ok(Outcome::default())
            }
            RadialCommand::Transport(command) => self.execute_transport(command),
            RadialCommand::WindowCycleFocus => {
                self.cycle_focus();
                Ok(Outcome::default())
            }
            RadialCommand::WindowZoomActive => {
                self.toggle_zoom();
                Ok(Outcome::default())
            }
            RadialCommand::WindowTogglePin => {
                self.toggle_deck_pin()?;
                Ok(Outcome::default())
            }
            RadialCommand::WindowCloseDeck => {
                self.close_deck()?;
                Ok(Outcome::default())
            }
            RadialCommand::WindowOnlyDeck => {
                self.only_deck();
                Ok(Outcome::default())
            }
            RadialCommand::WindowFocusDir(dir) => {
                self.move_deck_focus(dir);
                Ok(Outcome::default())
            }
            RadialCommand::WindowZoomView(dir) => {
                self.zoom_view(dir);
                Ok(Outcome::default())
            }
            RadialCommand::WindowZoomViewReset => {
                self.zoom_view_reset();
                Ok(Outcome::default())
            }
            RadialCommand::WindowLayoutPreset(preset) => {
                self.apply_layout_preset(preset);
                Ok(Outcome::default())
            }
            RadialCommand::SetArrangeView(view) => self.set_arrange_view(view),
            RadialCommand::SetRackTab(tab) => {
                self.set_rack_tab(tab);
                Ok(Outcome::default())
            }
            RadialCommand::SetGraphMode(mode) => {
                self.set_graph_mode(mode);
                Ok(Outcome::default())
            }
            RadialCommand::SetDevicesTab(tab) => {
                self.select_devices_tab(tab);
                Ok(Outcome::default())
            }
            RadialCommand::TogglePhraseBloom => self.toggle_phrase_bloom_halo(None),
            RadialCommand::TogglePatternEditScope => match self.next_pattern_scope() {
                Some(crate::EditScope::Definition) => {
                    self.set_scope(crate::EditScope::Definition);
                    self.set_status("Scope · Node Definition");
                    Ok(Outcome::default())
                }
                Some(crate::EditScope::Placement(id)) => self.apply_open_local_scope(Some(id)),
                None => Ok(Outcome::default()),
            },
            RadialCommand::OpenSectionDetail { instance_id } => {
                self.open_section_detail(instance_id, true);
                Ok(Outcome::default())
            }
            RadialCommand::FinishStaging(choice) => self.finish_staging(choice),
            RadialCommand::SetValueInterpolation(mode) => {
                let id = self.selected_node().context("Select a value source")?;
                self.set_value_mode(id, mode)
            }

            // ── Shared / Generic ──
            RadialCommand::BeginWorkflow(kind) => self.begin_workflow(kind),
            RadialCommand::ResetDeckZoom { deck } => {
                self.apply_pointer_op(crate::pointer::ViewportOp::ResetDeckZoom { deck })
            }
            RadialCommand::OpenPalette => {
                self.open_palette(String::new());
                Ok(Outcome::default())
            }
            RadialCommand::ToggleRackPin { address } => self.rack_toggle_pin_address(address),
            RadialCommand::InvertMacroBinding { index, binding } => {
                self.invert_macro_binding(index, binding)
            }
            RadialCommand::OpenHelp => {
                self.open_help_overlay();
                Ok(Outcome::default())
            }
            RadialCommand::SetTileKind { tile, kind } => {
                self.set_tile_kind(tile, kind);
                Ok(Outcome::default())
            }
            RadialCommand::AddTileKind(kind) => {
                self.split_tile(
                    self.layout().focus(),
                    crate::layout::SplitAxis::Horizontal,
                    Some(kind),
                )?;
                Ok(Outcome::default())
            }
            RadialCommand::BranchPattern {
                tile,
                node_id,
                preset,
            } => self.branch_pattern_node(tile, node_id, preset),
            RadialCommand::ClearPattern { node_id } => self.clear_pattern_node(node_id),
            RadialCommand::ClearPatternPitchRow { node_id, midi } => {
                self.clear_pattern_pitch_row(node_id, midi)
            }
            RadialCommand::KeepTakeSelection => self.keep_take_selection(),
            RadialCommand::DiscardTake => self.request_discard_take(),
            RadialCommand::DevicesRescan => self.apply_rescan_audio(),
            RadialCommand::DevicesRestartAudio => self.apply_restart_audio(),
            RadialCommand::DevicesAudioPanic => self.apply_audio_panic(),
            RadialCommand::DevicesSaveConfig => {
                self.save_config()?;
                self.set_status("Saved audio & MIDI configuration");
                Ok(Outcome::default())
            }
        }
    }

    fn radial_toggle_pin_module(
        &mut self,
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let patch = self.voice_patch(rack_id).context("Voice Rack missing")?;
        if let Some(pin_idx) = patch.panel_pins.iter().position(|pin| {
            matches!(
                pin.target,
                InstrumentParam::Module {
                    zone: z,
                    module: m,
                    ..
                } if z == zone_id && m == module_id
            )
        }) {
            return self.apply_rack_unpin_control(rack_id, pin_idx);
        }
        let zone = patch.zone(zone_id).context("Zone missing")?;
        let module = zone.module(module_id).context("Module missing")?;
        let param = module
            .kind
            .tag()
            .params()
            .iter()
            .copied()
            .find(|p| p.is_automatable())
            .context("Module has no pinnable parameters")?;
        let target = InstrumentParam::Module {
            zone: zone_id,
            module: module_id,
            param,
        };
        let label = self.default_pin_label(patch, target);
        self.apply_rack_pin_control(rack_id, PanelPin { label, target })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::responder::ResponderId;
    use crate::layout::DeckKind;
    use crate::radial::{MAX_RADIAL_PETALS, RESERVED_RADIAL_TAGS};
    use crate::view::OverlayView;
    use crate::{Action, KeyStep};
    use cadence_core::material::Project;
    use cadence_core::mixer::OutParam;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn macro_and_take_menus_only_offer_valid_destinations() {
        let app = App::new_in_memory(Project::demo(), "destinations.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        let ring = app.build_param_bind_ring(target, "Master tone");
        assert!(ring.petals.iter().any(|petal| matches!(
            petal.kind,
            RadialPetalKind::Action {
                command: RadialCommand::MidiLearnParam { .. },
                ..
            }
        )));
        assert!(!ring.petals.iter().any(|petal|
            matches!(&petal.kind, RadialPetalKind::SubRing { petals, .. } if petals.iter().any(|child|
                matches!(child.kind,RadialPetalKind::Action {command:RadialCommand::BindParamToMacro{..},..})))));
        let take = app.build_radial_ring(RadialTarget::DeckGeneric {
            deck: DeckKind::Take,
        });
        assert!(!take.petals.iter().any(|petal| matches!(
            petal.kind,
            RadialPetalKind::Action {
                command: RadialCommand::KeepTakeSelection | RadialCommand::DiscardTake,
                ..
            }
        )));
    }

    fn verify_ring_invariants(ring: &RadialRing, enforce_safe_tags: bool) {
        assert!(
            ring.petals.len() <= MAX_RADIAL_PETALS,
            "ring '{}' has {} petals (> {MAX_RADIAL_PETALS})",
            ring.title,
            ring.petals.len()
        );
        let mut seen_tags = std::collections::HashSet::new();
        for p in &ring.petals {
            if let Some(tag) = p.tag {
                if enforce_safe_tags {
                    assert!(
                        !RESERVED_RADIAL_TAGS.contains(&tag),
                        "ring '{}' petal '{}' uses reserved radial tag '{tag}'",
                        ring.title,
                        p.label
                    );
                }
                assert!(
                    seen_tags.insert(tag),
                    "ring '{}' has duplicate tag '{tag}' on '{}'",
                    ring.title,
                    p.label
                );
            }
            if let RadialPetalKind::SubRing { petals, title } = &p.kind {
                let child = RadialRing::new(title.clone(), None, petals.clone());
                verify_ring_invariants(&child, enforce_safe_tags);
            }
        }
    }

    #[test]
    fn responder_stack_overlay_nesting_and_capsule_radial_grammar_invariants() {
        let mut app = App::new_in_memory(
            Project::demo(),
            PathBuf::from("/tmp/radial-invariants.json"),
        )
        .expect("init app");
        assert_eq!(app.active_responder(), ResponderId::ActiveDeck);

        // 1. Every element & leader radial ring + sub-ring respects `<= 8` petals and unique SafeTags.
        let lane_id = app.project().lanes[0].id;
        let pl_id = app.project().lanes[0].placements[0].id;
        let voice_rack = app.project().racks.iter().find(|r| r.is_voice()).unwrap();
        let rack_id = voice_rack.id;
        let zone_id = voice_rack.voice_patch().unwrap().zones[0].id;
        let mod_id = voice_rack.voice_patch().unwrap().zones[0].modules[0].id;
        let node_id = app.project().nodes[0].id;
        let rack = RackRef::Rack(app.project().racks[0].id);
        for target in [
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id: pl_id,
                start_step: 0,
            },
            RadialTarget::ArrangeLane { lane_id },
            RadialTarget::PatternStep { node_id, step: 0 },
            RadialTarget::RackModule {
                rack_id,
                zone_id,
                module_id: mod_id,
            },
            RadialTarget::VoiceRack { rack_id },
            RadialTarget::RackZone { rack_id, zone_id },
            RadialTarget::MixerRack { rack },
            RadialTarget::MacroSlot { index: 0 },
            RadialTarget::Bank {
                lane_idx: 0,
                slot_idx: Some(0),
            },
            RadialTarget::DeckGeneric {
                deck: DeckKind::Take,
            },
            RadialTarget::DeckGeneric {
                deck: DeckKind::Midi,
            },
        ] {
            let ring = app.build_radial_ring(target);
            verify_ring_invariants(&ring, true);
        }
        for leader in [
            RadialLeader::Go,
            RadialLeader::Transport,
            RadialLeader::Window,
            RadialLeader::Lens,
            RadialLeader::Stage,
            RadialLeader::Interpolation,
        ] {
            let ring = app.build_radial_ring(RadialTarget::Leader(leader));
            verify_ring_invariants(&ring, false);
        }

        // 2. `Q` opens element Capsule Radial; `Left/Right` fine & `Shift+Left/Right` coarse scrub
        //    parameters without pushing/popping sub-rings; `0` resets default; `=` opens inline
        //    crown ValueInput and `Esc` returns to the radial; `Q` on a Sculpt petal opens `BIND ·`
        //    sub-ring; `Backspace` pops one ring; `Esc` cancels the whole radial.
        app.open_deck(DeckKind::Mixer).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ActiveDeck);

        // `?` Help opens cleanly and returns to modeless `STUDIO` on `Esc`.
        app.press_keys(["?"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ModalSheet);
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");

        // Summon radial on Mixer strip.
        app.open_radial(RadialTarget::MixerRack { rack }, RadialOrigin::Keyboard);
        assert_eq!(app.active_responder(), ResponderId::Radial);

        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        let before_gain = app.read_param_normalized(gain_addr).unwrap();
        app.press_keys(["Left"]).unwrap();
        let fine_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(
            fine_gain < before_gain,
            "Left must fine-scrub parameter down"
        );
        app.press_keys(["Shift+Left"]).unwrap();
        let coarse_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(
            coarse_gain < fine_gain,
            "Shift+Left must coarse-scrub parameter down"
        );
        assert_eq!(
            app.radial().unwrap().depth(),
            1,
            "Left/Shift+Left must never pop or push rings"
        );

        // `0` resets to unity default (`0.0 dB`).
        app.press_keys(["0"]).unwrap();
        let reset_gain = app.read_param_native(gain_addr).unwrap();
        assert!(
            (reset_gain - 1.0).abs() < 1e-4,
            "0 must reset fader to unity"
        );

        // `=` stacks ValueInput inline on the radial crown; `Esc` returns to Radial.
        app.press_keys(["="]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ValueEntry);
        app.press_keys([KeyStep::text("-6")]).unwrap();
        let fv = app.frame_view(&AudioSnapshot::default(), "ok");
        match fv.overlay {
            Some(OverlayView::Radial(rv)) => {
                assert_eq!(rv.value_input_text.as_deref(), Some("-6"));
            }
            other => panic!("expected inline Radial crown value input, got {other:?}"),
        }
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::Radial);

        // `[1]` on focused Sculpt petal pushes `BIND ·` sub-ring; `Backspace` pops back to root ring.
        app.press_keys(["1"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 2);
        assert!(app
            .radial()
            .unwrap()
            .active_ring()
            .unwrap()
            .title
            .starts_with("BIND ·"));
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.radial().unwrap().depth(), 1);

        // `Esc` cancels the entire radial and returns to modeless `STUDIO`.
        app.press_keys(["Esc"]).unwrap();
        assert!(app.radial().is_none());
        assert_eq!(app.mode_name(), "STUDIO");

        // 3. `SongProperties -> PickCycleBoundary` (`Esc` returns to `SongProperties`, not `STUDIO`!).
        app.press_keys(["Ctrl+Shift+i"]).unwrap();
        assert_eq!(app.mode_name(), "SONG PROPS");
        app.open_cycle_boundary_picker().unwrap();
        assert_eq!(app.mode_name(), "PICK");
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            app.mode_name(),
            "SONG PROPS",
            "closing Picker stacked over SongProperties must return to SongProperties"
        );
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
    }

    #[test]
    fn radial_focus_isolation_compose_tab_persistence_and_subring_hints() {
        use crate::layout::DeckKind;
        use crate::pointer::HoveredContext;
        use cadence_core::material::{NodeBody, Project};
        use cadence_core::mixer::OutParam;
        use cadence_core::music::{NoteEvent, Pitch};

        let mut app =
            App::new_in_memory(Project::demo(), std::path::PathBuf::from("focus.json")).unwrap();
        let notes_id = app
            .project()
            .nodes
            .iter()
            .find(|n| matches!(n.body, NodeBody::Notes { .. }))
            .unwrap()
            .id;
        app.apply(Action::SelectNode { node: notes_id }).unwrap();

        // 1. Compose preset (`Arrange + Pattern + Rack`): focus Pattern while Rack
        //    is visible in its adjacent tile. Toggling `c` Phrase Bloom on Pattern and pressing `q`
        //    must open `PatternStep`, never the unfocused Instrument's `FocusedParam`.
        app.press_keys(["z", "d", "1", "2", "c"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
        assert_eq!(app.mode_name(), "COMPOSE");
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::PatternStep { node_id, .. }) if node_id == notes_id
        ));
        app.press_keys(["Esc"]).unwrap();

        // 2. Persistent `Phrase Bloom` Compose Halo across keyboard `Tab` deck switches:
        //    write a note with `w` (Step ↑), `Tab` away and back to Pattern, and verify `COMPOSE`
        //    resumes so `w` writes another continuation step instead of Mute.
        app.press_keys(["w"]).unwrap();
        let rev_after_first_note = app.revision();
        app.press_keys(["Tab", "Shift+Tab"]).unwrap();
        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Pattern));
        assert_eq!(app.mode_name(), "COMPOSE");
        app.press_keys(["w"]).unwrap();
        assert!(app.revision() > rev_after_first_note);

        // 3. Hovering a Mixer strip fader and pressing `q` opens `FocusedParam` (Bind Pie) for Gain.
        app.press_keys(["Esc", "4"]).unwrap();
        let rack = app.selected_rack();
        let gain_addr = ParamRef::Out {
            rack,
            param: OutParam::Gain,
        };
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [320.0, 260.0],
            tile: Some(app.layout().focus()),
            deck: Some(DeckKind::Mixer),
            entity: app.frame_view(&AudioSnapshot::default(), "").lens_hover(
                app.layout().focus(),
                crate::pointer::HoverItem::Mixer {
                    rack,
                    slot: Some(crate::MixerSlot::Fader),
                },
            ),
            param: Some(gain_addr),
            radial_target: Some(RadialTarget::FocusedParam { address: gain_addr }),
        }));
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::FocusedParam {
                address: ParamRef::Out {
                    param: OutParam::Gain,
                    ..
                }
            })
        ));
        app.set_hovered_context(None);
        app.press_keys(["Esc"]).unwrap();

        // 4. Nested sub-ring inside `Go` Pie (`g -> e` More Decks) displays `← Center / R-Click` sub-ring navigation hints.
        app.press_keys(["g", "e"]).unwrap();
        assert!(app.radial().unwrap().depth() > 1);
        let hints = app.hints();
        assert!(
            hints.iter().any(|(k, _)| k == "← Center / R-Click"),
            "leader sub-ring hints must advertise ← Center / R-Click back, got {hints:?}"
        );
        app.press_keys(["Esc"]).unwrap();

        // 5. Creating a new note node and toggling `c` activates `pattern_compose`.
        app.apply(Action::CreateNode {
            name: Some("Fresh".into()),
            body: NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::note(0, Pitch::degree(1))],
            },
        })
        .unwrap();
        app.press_keys(["2", "c"]).unwrap();
        assert!(app.workspace().bloom().active());
        app.apply(Action::New { title: None }).unwrap();
        assert!(app.press_keys(["y"]).unwrap()[0].project_boundary);
        assert!(!app.workspace().bloom().active());
    }
}
