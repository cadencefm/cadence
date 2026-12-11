//! Unified Capsule Radial keyboard grammar, pointer operations, and semantic command execution.

use super::{
    PatternNoteTweak, PlacementQuickWrap, RadialCommand, RadialLeader, RadialMenuState,
    RadialOrigin, RadialPetalKind, RadialRing, RadialTarget,
};
use crate::document::CoalesceKey;
use crate::drafts::{Draft, WorkflowKind};
use crate::state::ActiveOverlay;
use crate::{
    value_editor, Action, App, BounceScope, ChainSite, FileHubTab, GraphMode, KeyCode, KeyEvent,
    KeyEventKind, KeyModifiers, Outcome, StageChoice, Workspace,
};
use anyhow::{ensure, Context, Result};
use cadence_core::material::{Id, Launchable, Node, NodeBody, TransformOp, MAX_BARS};
use cadence_core::midi_map::MidiTarget;
use cadence_core::mixer::ChannelRef;
use cadence_core::params::{InstrumentParam, ParamAddress};
use cadence_core::rack::PanelPin;

impl App {
    /// Inspect the active Capsule Radial state when `ActiveOverlay::Radial` is open
    /// (including when `ActiveOverlay::ValueInput` is stacked directly on top of it via `=`).
    pub fn radial(&self) -> Option<&RadialMenuState> {
        self.overlays.radial()
    }

    pub(crate) fn radial_mut(&mut self) -> Option<&mut RadialMenuState> {
        self.overlays.radial_mut()
    }

    /// Summon the Target/Context Pie (`Q`), targeting whatever entity or parameter knob/bar
    /// is hovered under the cursor and falling back cleanly to the active deck's selection.
    pub fn open_radial_from_focus(&mut self) -> Result<Outcome> {
        let (target, origin) = self.radial_target_from_hover_or_focus();
        self.sync_hovered_selection_for_action();
        self.open_radial(target, origin);
        Ok(Outcome::default())
    }

    /// Summon a global Cursor Pie (`G` Go, `T` Transport, `Z` Layout/Zoom, `V` Lens, `Alt+Enter` Stage)
    /// anchored at the current mouse cursor when present (falling back to focused deck/window center).
    pub fn open_leader_radial(&mut self, leader: RadialLeader) {
        if leader == RadialLeader::Lens {
            if let Some(tile_id) = self.hovered_context().and_then(|h| h.tile) {
                self.focus_tile_if_focusable(tile_id);
            }
        }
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
        let mut ring = self.build_radial_ring(target);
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
        let saved_status = self
            .radial()
            .map_or_else(|| self.status.clone(), |r| r.saved_status.clone());
        let prompt = match leader {
            Some(RadialLeader::Stage) => {
                "Staged change · F/Enter fire on boundary · X discard · Esc keep staging".into()
            }
            Some(_) => {
                format!("{title} · flick & release or tap [tag] · ← Center / R-Click back · Esc close")
            }
            None if has_sculpt => format!(
                "{title} · drag/←→ scrub · 0 reset · = exact · [tag] action · ← Center / R-Click back · Esc close"
            ),
            None => {
                format!("{title} · flick & release or tap [tag] · ← Center / R-Click back · Esc close")
            }
        };
        let state = RadialMenuState {
            target,
            origin,
            stack: vec![ring],
            saved_status,
            transient_prompt: prompt.clone(),
        };
        self.overlays
            .open_radial(ActiveOverlay::Radial(Box::new(state)));
        self.status = prompt;
    }

    /// Cancel and close the entire open Capsule Radial immediately, restoring the pre-radial
    /// status message if `self.status` still displays the radial's transient prompt.
    pub fn close_radial(&mut self) {
        let restore = self
            .overlays
            .radial()
            .filter(|r| self.status == r.transient_prompt)
            .map(|r| r.saved_status.clone());
        self.overlays.close_radial();
        if let Some(prev) = restore {
            self.status = prev;
        }
    }

    /// Pop one sub-ring up when nested (`Backspace`), or close the radial if at the root ring.
    pub fn radial_pop_or_close(&mut self) -> bool {
        let should_close = match self.radial_mut() {
            Some(state) if state.stack.len() > 1 => {
                state.stack.pop();
                false
            }
            Some(_) => true,
            None => return false,
        };
        if should_close {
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
            let prompt =
                format!("BIND · {label} · tap [tag] · ← Center / R-Click back · Esc close");
            if let Some(state) = self.radial_mut() {
                state.stack.push(bind_ring);
                state.transient_prompt = prompt.clone();
            }
            self.status = prompt;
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
                    self.status = "Load a sample first before adjusting sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.reset_param_default(address)
            }
            RadialPetalKind::NoteSculpt { step, field, .. } => {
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
                && key.code == KeyCode::Enter
            {
                self.close_radial();
                return self.apply(Action::FinishStaging {
                    choice: StageChoice::Fire,
                });
            }
            return Ok(Outcome::default());
        }

        let repeat = key.kind == KeyEventKind::Repeat;
        let in_stage = self.radial().and_then(RadialMenuState::leader) == Some(RadialLeader::Stage);

        if key.code == KeyCode::Esc {
            if !repeat {
                self.close_radial();
                if in_stage {
                    self.status = "Still staging · Alt+Enter finishes".into();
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
            KeyCode::Down | KeyCode::Tab => {
                self.radial_step_cursor(1);
                Ok(Outcome::default())
            }
            KeyCode::Up | KeyCode::BackTab => {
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
            KeyCode::Char('0') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.radial_reset_focused_param()
            }
            KeyCode::Char('=') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                self.radial_open_focused_exact_input()
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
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
                    self.status = "Load a sample first before adjusting sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.reset_param_default(address)
            }
            Some(RadialPetalKind::NoteSculpt { step, field, .. }) => {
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
                    self.status = "Load a sample first before entering sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.begin_param_value_input(address, String::new())
            }
            Some(RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            }) => self.begin_note_sculpt_value_input(node_id, step, field),
            _ => Ok(Outcome::default()),
        }
    }

    fn radial_scrub_focused(&mut self, dir: i8, coarse: bool) -> Result<Outcome> {
        match self.focused_radial_sculpt_kind() {
            Some(RadialPetalKind::Sculpt {
                address, disabled, ..
            }) => {
                if disabled {
                    self.status = "Load a sample first before scrubbing sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.nudge_param(address, dir, coarse, true)
            }
            Some(RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            }) => self.nudge_note_sculpt_field(node_id, step, field, dir, coarse),
            _ => Ok(Outcome::default()),
        }
    }

    /// Read the live normalized (`0.0..=1.0`) position of an interactive `Sculpt` or `NoteSculpt`
    /// petal at `index` on the active ring (`None` if disabled or not a sculpt petal).
    pub fn radial_petal_scrub_norm(&self, index: usize) -> Option<f32> {
        let petal = self.radial()?.active_ring()?.petals.get(index)?;
        match petal.kind {
            RadialPetalKind::Sculpt {
                address,
                disabled: false,
                ..
            } => Some(self.read_param_normalized(address).unwrap_or(0.5)),
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => self
                .read_note_sculpt_field(node_id, step, field)
                .map(|(norm, _, _)| norm),
            _ => None,
        }
    }

    /// Directly scrub the `Sculpt` or `NoteSculpt` petal at `index` on the active ring to
    /// normalized `norm` (`0.0..=1.0`), coalescing pointer drags into a single Undo transaction.
    pub(crate) fn scrub_radial_petal_norm(
        &mut self,
        index: usize,
        norm: f32,
        coalesce_key: CoalesceKey,
    ) -> Result<Outcome> {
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
                    self.status = "Load a sample first before scrubbing sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.set_param_normalized_with_key(address, norm, Some(coalesce_key))
            }
            RadialPetalKind::NoteSculpt { step, field, .. } => {
                self.set_note_sculpt_field_norm(step, field, norm, coalesce_key)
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
                    state.stack.push(child);
                }
                Ok(Outcome::default())
            }
            RadialPetalKind::Sculpt {
                address, disabled, ..
            } => {
                if disabled {
                    self.status = "Load a sample first before entering sample frame bounds".into();
                    return Ok(Outcome::default());
                }
                self.begin_param_value_input(address, String::new())
            }
            RadialPetalKind::NoteSculpt {
                node_id,
                step,
                field,
            } => self.begin_note_sculpt_value_input(node_id, step, field),
            RadialPetalKind::Action { command, .. } => {
                // `ResetParamDefault` and `ExactParamInput` inside a `BIND ·` sub-ring keep
                // or stack onto the radial cleanly!
                match command {
                    RadialCommand::ResetParamDefault { address } => {
                        self.reset_param_default(address)
                    }
                    RadialCommand::ExactParamInput { address } => {
                        self.begin_param_value_input(address, String::new())
                    }
                    other => {
                        self.close_radial();
                        self.execute_radial_command(other)
                    }
                }
            }
        }
    }

    pub(crate) fn execute_radial_command(&mut self, command: RadialCommand) -> Result<Outcome> {
        match command {
            // ── Arrange Placement ──
            RadialCommand::OpenArrangePlacement {
                lane_id,
                placement_id,
                start_step,
            } => self.apply_pointer_op(crate::PointerOp::OpenArrangePlacement {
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
                self.apply(Action::Wrap {
                    site: ChainSite::Placement(placement_id),
                    transform: op,
                    side: Vec::new(),
                    name: None,
                })
            }
            RadialCommand::OpenWrapPlacementForm { placement_id } => {
                self.begin_wrap(ChainSite::Placement(placement_id))
            }
            RadialCommand::ForkPlacement { placement_id } => self.fork_for_placement(placement_id),
            RadialCommand::OwnSectionBlock {
                placement_id,
                start_step,
            } => {
                self.arrange_ui.step = start_step;
                self.selected_placement = Some(placement_id);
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
                self.selected_lane = Some(lane_id);
                self.selected_placement = Some(placement_id);
                self.arrange_ui.step = start_step;
                self.duplicate_selected_placement()
            }
            RadialCommand::BounceLane { lane_id } => self.apply(Action::Bounce {
                scope: Some(BounceScope::Lane(lane_id)),
                name: None,
                create_lane: true,
                target: None,
            }),
            RadialCommand::DeletePlacement { placement_id } => {
                self.apply(Action::DeletePlacement {
                    placement: placement_id,
                })
            }

            // ── Arrange Lane ──
            RadialCommand::CreateAndPlacePatternOnLane { lane_id } => {
                self.create_and_place_pattern_on_lane(lane_id, self.arrange_ui.step)
            }
            RadialCommand::PlaceExistingOnLane { lane_id } => {
                self.open_place_existing_on_lane_picker(lane_id, self.arrange_ui.step)
            }
            RadialCommand::ToggleLaneMute { lane_id } => self.apply(Action::SetLaneMuted {
                lane: lane_id,
                muted: !self.effective_lane_muted(lane_id),
            }),
            RadialCommand::ToggleLaneSolo { lane_id } => self.apply(Action::SetLaneSolo {
                lane: lane_id,
                solo: !self.effective_lane_solo(lane_id),
            }),
            RadialCommand::AuditionLane { lane_id } => {
                if let Ok(out) = self.lane_audition(lane_id) {
                    Ok(out)
                } else if let Some(inst_id) = self.lane(lane_id).map(|l| l.instrument) {
                    self.audition_instrument_preview(inst_id)
                } else {
                    Ok(Outcome::default())
                }
            }
            RadialCommand::OpenInstrument { instrument_id } => {
                self.open_instrument(instrument_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::RenameLane { lane_id } => {
                self.begin_rename_entity(value_editor::RenameEntity::Lane(lane_id))
            }
            RadialCommand::ToggleFoldSharedLanes => self.toggle_fold_shared_lanes(),
            RadialCommand::DeleteLane { lane_id } => self.request_delete_lane(lane_id),

            // ── Arrange Section ──
            RadialCommand::EditSection { section_id } => {
                self.begin_workflow(WorkflowKind::EditSection(section_id))
            }
            RadialCommand::DuplicateSection { instance_id } => {
                self.duplicate_section_instance(instance_id)
            }
            RadialCommand::DeleteSection { section_id } => self.request_delete_section(section_id),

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
            RadialCommand::RenameNode { node_id } => {
                self.begin_rename_entity(value_editor::RenameEntity::Node(node_id))
            }
            RadialCommand::OpenMaterialInPattern { node_id } => {
                self.select_node(node_id)?;
                self.show_workspace(Workspace::Pattern);
                Ok(Outcome::default())
            }
            RadialCommand::PlaceMaterialOnSelectedLane { node_id } => {
                let lane_id = self
                    .selected_lane
                    .or_else(|| self.doc.project().lanes.first().map(|l| l.id))
                    .context("No lane available to place material")?;
                self.place_existing_node_on_lane(lane_id, node_id, self.arrange_ui.step)
            }
            RadialCommand::AddMaterialToLaunch { node_id } => {
                let lane = self
                    .doc
                    .project()
                    .lanes
                    .get(self.view_state.bank_lane_idx)
                    .or_else(|| self.selected_lane.and_then(|id| self.lane(id)))
                    .or_else(|| self.doc.project().lanes.first())
                    .map(|l| l.id)
                    .context("No lane available for launch slot")?;
                self.apply(Action::AddLaunchable {
                    lane,
                    entry: Launchable::new(node_id),
                })
            }
            RadialCommand::EditNodeDefinition { node_id } => {
                Draft::edit(self.doc.project(), node_id).and_then(|d| self.begin_authoring(d))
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
                        self.doc.project().nodes.iter().filter_map(Node::name_str),
                    )
                });
                self.apply(Action::ForkNode {
                    source: node_id,
                    name,
                })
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
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                self.clamp_note_voice();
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
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                self.stack_chord_voice()
            }
            RadialCommand::DeletePatternNote { step } => {
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                self.clamp_note_voice();
                self.delete_selected_voice()
            }
            RadialCommand::ToggleRhythmStep { node_id, step } => {
                self.selected_node = Some(node_id);
                if let Some(NodeBody::Rhythm { steps }) =
                    self.node(node_id).map(|n| &n.body).cloned()
                {
                    if !steps.is_empty() {
                        let idx = step % steps.len();
                        self.cursor = idx;
                        return self.apply(Action::Edit {
                            edit: cadence_core::material::Edit::SetRhythm {
                                node: node_id,
                                step: idx,
                                active: !steps[idx],
                            },
                        });
                    }
                }
                Ok(Outcome::default())
            }
            RadialCommand::ClearRhythmStep { node_id, step } => {
                self.selected_node = Some(node_id);
                if let Some(NodeBody::Rhythm { steps }) =
                    self.node(node_id).map(|n| &n.body).cloned()
                {
                    if !steps.is_empty() {
                        let idx = step % steps.len();
                        self.cursor = idx;
                        return self.apply(Action::Edit {
                            edit: cadence_core::material::Edit::SetRhythm {
                                node: node_id,
                                step: idx,
                                active: false,
                            },
                        });
                    }
                }
                Ok(Outcome::default())
            }
            RadialCommand::NewEuclideanNode => {
                if let Some(draft) = Draft::new_node_for_key('e', self.doc.project()) {
                    self.begin_authoring(draft)
                } else {
                    self.begin_create()
                }
            }
            RadialCommand::SetNodeValueMode { node_id, mode } => {
                self.set_value_mode(node_id, Some(mode))
            }
            RadialCommand::DeleteValuePoint { node_id, step } => {
                self.selected_node = Some(node_id);
                let max_step = self.current_length().saturating_sub(1);
                self.cursor = step.min(max_step);
                self.delete_value_point()
            }
            RadialCommand::AssignValueToParam { node_id } => {
                let mut ctx = self.workflow_context();
                ctx.node = Some(node_id);
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::FreezeNode { node_id } => {
                self.selected_node = Some(node_id);
                self.freeze_selected_node()
            }
            RadialCommand::InspectNode { node_id } => {
                self.selected_node = Some(node_id);
                self.help_ui.overlay_scroll = 0;
                self.open_sheet_overlay(ActiveOverlay::Inspect);
                self.status = "Inspect · ↑/↓ scroll · Esc close".into();
                Ok(Outcome::default())
            }
            RadialCommand::DeleteNode { node_id } => self.request_delete_node(node_id),

            // ── Rack Module / Cable / Zone ──
            RadialCommand::RackAddModule {
                instrument_id,
                zone_id,
                kind,
            } => self.apply(Action::RackAddModule {
                instrument: instrument_id,
                zone: zone_id,
                kind,
                name: None,
            }),
            RadialCommand::RackTogglePinModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.radial_toggle_pin_module(instrument_id, zone_id, module_id),
            RadialCommand::RackRenameModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.begin_rack_rename_module(instrument_id, zone_id, module_id),
            RadialCommand::RackToggleModuleBypass {
                instrument_id,
                zone_id,
                module_id,
            } => {
                let bypassed = self
                    .instrument(instrument_id)
                    .and_then(|i| i.rack.zone(zone_id)?.module(module_id))
                    .is_some_and(|m| m.bypassed);
                self.apply(Action::RackSetModuleBypass {
                    instrument: instrument_id,
                    zone: zone_id,
                    module: module_id,
                    bypassed: !bypassed,
                })
            }
            RadialCommand::RackToggleZoneMuted {
                instrument_id,
                zone_id,
            } => {
                let muted = self
                    .instrument(instrument_id)
                    .and_then(|i| i.rack.zone(zone_id))
                    .is_some_and(|z| z.muted);
                self.apply(Action::RackSetZoneMuted {
                    instrument: instrument_id,
                    zone: zone_id,
                    muted: !muted,
                })
            }
            RadialCommand::RackToggleZoneSolo {
                instrument_id,
                zone_id,
            } => {
                let solo = self
                    .instrument(instrument_id)
                    .and_then(|i| i.rack.zone(zone_id))
                    .is_some_and(|z| z.solo);
                self.apply(Action::RackSetZoneSolo {
                    instrument: instrument_id,
                    zone: zone_id,
                    solo: !solo,
                })
            }
            RadialCommand::OpenPresetBrowser { instrument_id } => {
                self.selected_instrument = Some(instrument_id);
                self.open_preset_browser()
            }
            RadialCommand::AuditionInstrument { instrument_id } => {
                self.audition_instrument_preview(instrument_id)
            }
            RadialCommand::RackRemoveModule {
                instrument_id,
                zone_id,
                module_id,
            } => self.apply(Action::RackRemoveModule {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
            }),
            RadialCommand::RackDisconnectCable {
                instrument_id,
                zone_id,
                cable_id,
            } => {
                if self.rack_ui.patchbay_cable_id == Some(cable_id) {
                    self.rack_ui.patchbay_cable_id = None;
                }
                self.apply(Action::RackDisconnectCable {
                    instrument: instrument_id,
                    zone: zone_id,
                    cable: cable_id,
                })
            }
            RadialCommand::RackAddZone { instrument_id } => {
                self.open_rack_add_zone_picker(instrument_id)
            }
            RadialCommand::BrowseSamples => self.browse_samples(),
            RadialCommand::RackOpenWaveform { instrument_id } => {
                self.rack_open_waveform(instrument_id)
            }
            RadialCommand::RackDeleteZone {
                instrument_id,
                zone_id,
            } => {
                let z_idx = self
                    .instrument(instrument_id)
                    .and_then(|i| i.rack.zones.iter().position(|z| z.id == zone_id));
                if let Some(idx) = z_idx {
                    self.rack_ui.zone_cursor = idx;
                }
                self.delete_active_rack_zone(instrument_id)
            }
            RadialCommand::RouteInstrument { instrument_id } => {
                self.open_graph_route_instrument_picker(instrument_id)
            }
            RadialCommand::DeleteInstrument { instrument_id } => {
                self.request_delete_instrument(instrument_id)
            }

            // ── Effect ──
            RadialCommand::ToggleEffectBypass { device_id } => self.toggle_effect_bypass(device_id),
            RadialCommand::OpenGrooveBrowser { device_id } => {
                self.open_groove_browser_for(device_id)
            }
            RadialCommand::ForkGroove { device_id } => {
                self.detail = crate::Detail::Effect(device_id);
                self.fork_active_filter_groove()
            }
            RadialCommand::MoveEffect { device_id, delta } => {
                self.reorder_effect_in_channel(device_id, delta)
            }
            RadialCommand::MoveEffectChannel { device_id } => {
                self.open_move_effect_channel_picker(device_id)
            }
            RadialCommand::ShowModLinks => self.open_focused_links_menu(),
            RadialCommand::AddEffect { channel, kind } => self.apply(Action::AddEffect {
                channel,
                kind: kind.slug().into(),
            }),
            RadialCommand::DeleteEffect { device_id } => self.request_delete_effect(device_id),

            // ── Mixer Channel ──
            RadialCommand::ToggleChannelMute { channel } => self.apply(Action::SetChannelMuted {
                channel,
                muted: !self.doc.flags().channel_muted(channel),
            }),
            RadialCommand::ToggleChannelSolo { channel } => {
                if channel == ChannelRef::Master {
                    return Ok(Outcome::default());
                }
                self.apply(Action::SetChannelSolo {
                    channel,
                    solo: !self.doc.flags().channel_solo(channel),
                })
            }
            RadialCommand::OpenChainStage { node_id } => {
                self.select_node(node_id)?;
                Ok(Outcome::default())
            }
            RadialCommand::ToggleChainStageBypass { node_id } => {
                let bypassed = self.node(node_id).is_some_and(|n| n.body.is_bypassed());
                self.apply(Action::SetNodeBypass {
                    node: node_id,
                    bypassed: !bypassed,
                })
            }
            RadialCommand::WrapChainStage { site } => self.begin_wrap(site),
            RadialCommand::UnwrapChainStage { site, node_id } => self.apply(Action::Unwrap {
                site,
                stage: node_id,
            }),
            RadialCommand::OpenChannelDetail { channel } => {
                self.open_channel(channel)?;
                Ok(Outcome::default())
            }
            RadialCommand::AddChannel => self.begin_workflow(WorkflowKind::Channel),
            RadialCommand::AddDuck { target } => {
                self.selected_channel = target;
                self.begin_workflow(WorkflowKind::Duck)
            }
            RadialCommand::CreateSend { channel } => {
                self.selected_channel = channel;
                self.begin_workflow(WorkflowKind::Send)
            }
            RadialCommand::RouteChannel { channel } => {
                self.open_graph_route_channel_picker(channel)
            }
            RadialCommand::ClearChannelMeters { channel } => self.apply(Action::ClearMeters {
                channel: Some(channel),
            }),
            RadialCommand::DeleteChannel { channel } => self.request_delete_channel(channel),

            // ── Sample Deck ──
            RadialCommand::SampleAudition {
                instrument_id,
                zone_id,
                module_id,
            } => self.audition_active_sample_slice(instrument_id, zone_id, module_id),
            RadialCommand::SampleDetectTransients {
                instrument_id,
                zone_id,
                module_id,
            } => self.auto_slice_transients(instrument_id, zone_id, module_id),
            RadialCommand::SampleEqualGridSlice {
                instrument_id,
                zone_id,
                module_id,
            } => self.auto_slice_grid(instrument_id, zone_id, module_id),
            RadialCommand::SampleRenameSlice {
                instrument_id,
                zone_id,
                module_id,
                slice_index: _,
            } => self.begin_rename_active_slice(instrument_id, zone_id, module_id),
            RadialCommand::SampleClearSlices {
                instrument_id,
                zone_id,
                module_id,
            } => self.clear_sample_slices(instrument_id, zone_id, module_id),
            RadialCommand::SampleProcess {
                instrument_id,
                zone_id,
                module_id,
                op,
            } => self.apply(Action::ProcessSample {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
                edit: op,
            }),
            RadialCommand::SampleBuildPadKit {
                instrument_id,
                zone_id,
                module_id,
            } => self.open_slice_to_kit_picker(instrument_id, zone_id, module_id),
            RadialCommand::SampleWriteRiff {
                instrument_id,
                zone_id,
                module_id,
            } => self.apply(Action::WriteSampleRiffMetadata {
                instrument: instrument_id,
                zone: zone_id,
                module: module_id,
            }),
            RadialCommand::SampleBrowseAssign => self.sample_deck_browse_assign(),

            // ── Bank ──
            RadialCommand::BankOpenPattern { lane_idx, slot_idx } => {
                let Some(lane) = self.doc.project().lanes.get(lane_idx) else {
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
            RadialCommand::BankToggleLaneMute { lane_idx } => {
                let Some(lane_id) = self.doc.project().lanes.get(lane_idx).map(|l| l.id) else {
                    return Ok(Outcome::default());
                };
                self.apply(Action::SetLaneMuted {
                    lane: lane_id,
                    muted: !self.effective_lane_muted(lane_id),
                })
            }
            RadialCommand::BankToggleLaneSolo { lane_idx } => {
                let Some(lane_id) = self.doc.project().lanes.get(lane_idx).map(|l| l.id) else {
                    return Ok(Outcome::default());
                };
                self.apply(Action::SetLaneSolo {
                    lane: lane_id,
                    solo: !self.effective_lane_solo(lane_id),
                })
            }
            RadialCommand::BankAudition { lane_idx, slot_idx } => {
                self.view_state.bank_material_active = false;
                self.view_state.bank_lane_idx = lane_idx;
                if let Some(slot) = slot_idx {
                    self.view_state.bank_launch_idx = slot;
                }
                self.bank_parts_audition_part()
            }

            // ── Graph ──
            RadialCommand::GraphOpenNode {
                is_composition,
                col,
                row,
            } => {
                if is_composition {
                    self.view_state.graph_mode = GraphMode::Composition;
                    self.view_state.composition_col = col;
                    self.view_state.composition_row = row;
                    self.comp_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()))
                } else {
                    self.view_state.graph_mode = GraphMode::Signal;
                    self.view_state.graph_col = col;
                    self.view_state.graph_row = row;
                    self.signal_graph_open_target()
                        .unwrap_or_else(|| Ok(Outcome::default()))
                }
            }
            RadialCommand::GraphToggleBypass {
                is_composition,
                col,
                row,
            } => self.radial_graph_toggle_bypass(is_composition, col, row),

            // ── Macros & Per-Parameter Bindings ──
            RadialCommand::RenameMacro { index } => {
                self.view_state.macro_cursor = usize::from(index);
                self.begin_rename_entity(value_editor::RenameEntity::Macro(index))
            }
            RadialCommand::MacroAddBinding { index } => {
                self.view_state.macro_cursor = usize::from(index);
                self.open_macro_bind_picker(index)
            }
            RadialCommand::MidiLearnMacro { index } => {
                let label = self.param_label(ParamAddress::Macro { index });
                Ok(self.arm_midi_learn_target(
                    MidiTarget::ProjectMacro {
                        slot: usize::from(index),
                    },
                    label,
                ))
            }
            RadialCommand::ClearMacro { index } => self.apply(Action::ClearMacro { index }),
            RadialCommand::MidiLearnParam { address } => {
                let label = self.param_label(address);
                Ok(self.arm_midi_learn_target(MidiTarget::Param { address }, label))
            }
            RadialCommand::BindParamToMacro { address, slot } => self.apply(Action::BindMacro {
                index: slot,
                target: address,
                min: 0.0,
                max: 1.0,
            }),
            RadialCommand::AttachModulation { address, node } => {
                let mut ctx = self.workflow_context();
                ctx.mod_target = Some(address);
                if let Some(nid) = node {
                    ctx.node = Some(nid);
                }
                if let ParamAddress::Macro { index } = address {
                    ctx.macro_slot = Some(index);
                }
                self.begin_workflow_with_context(WorkflowKind::Modulation, ctx)
            }
            RadialCommand::UnlinkAllModulations { address } => {
                let ids: Vec<Id> = self
                    .doc
                    .project()
                    .modulations
                    .iter()
                    .filter(|m| m.target == address)
                    .map(|m| m.id)
                    .collect();
                let mut out = Outcome::default();
                for id in ids {
                    out.merge(self.apply(Action::DeleteModulation { modulation: id })?);
                }
                Ok(out)
            }
            RadialCommand::ResetParamDefault { address } => self.reset_param_default(address),
            RadialCommand::ExactParamInput { address } => {
                self.begin_param_value_input(address, String::new())
            }

            // ── Global Leader Commands ──
            RadialCommand::GoDeck(deck) => self.focus_docked_deck(deck),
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
            RadialCommand::TransportToggleFollow => self.apply(Action::ToggleFollow),
            RadialCommand::TransportCueBar => self.begin_cue_bar_value_input(),
            RadialCommand::TransportLoopSection => self.loop_section_at_cursor(),
            RadialCommand::TransportClearLoop => self.apply(Action::ClearLoop),
            RadialCommand::TransportCancelAllPending => {
                self.apply(Action::CancelPending { all: true })
            }
            RadialCommand::TransportCycleLaunchBoundary => self.cycle_launch_boundary(1),
            RadialCommand::TransportOpenCyclePicker => self.open_cycle_boundary_picker(),
            RadialCommand::TransportToggleEditTiming => self.toggle_edit_timing(),
            RadialCommand::TransportCycleEndRule => self.apply(Action::SetEndRule {
                rule: self.end_rule().next(),
            }),
            RadialCommand::TransportStop => self.apply(Action::Stop),
            RadialCommand::TransportToggleTakeArmed => self.apply(Action::ToggleTakeArmed),
            RadialCommand::TransportRestartLoop => self.apply(Action::RestartLoop),
            RadialCommand::TransportToggleAudioRecord => self.apply(Action::ToggleAudioRecord),
            RadialCommand::TransportOpenRecordDialog => self.open_record_dialog(),
            RadialCommand::TransportCycleInputMonitor => self.apply(Action::CycleInputMonitor),
            RadialCommand::TransportCueCursor { play } => self.apply(Action::CueSelection { play }),
            RadialCommand::TransportClearMeters => {
                self.apply(Action::ClearMeters { channel: None })
            }
            RadialCommand::TransportOpenBounceDialog => self.open_bounce_dialog(),
            RadialCommand::WindowCycleFocus => {
                self.cycle_focus();
                Ok(Outcome::default())
            }
            RadialCommand::WindowZoomActive => {
                self.zoom_active();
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
            RadialCommand::SetArrangeView(view) => self.apply(Action::SetArrangeView { view }),
            RadialCommand::SetRackTab(tab) => {
                self.rack_ui.tab = tab;
                self.control_cursor = 0;
                self.status = format!("Rack · {}", tab.label());
                Ok(Outcome::default())
            }
            RadialCommand::SetObjectStageMode(mode) => {
                self.view_state.object_stage_mode = mode;
                self.status = match mode {
                    crate::ObjectStageMode::Orbit => "Stage · Conductor Orbit".into(),
                    crate::ObjectStageMode::Roll => "Stage · Linear Roll".into(),
                };
                Ok(Outcome::default())
            }
            RadialCommand::SetGraphMode(mode) => {
                self.view_state.graph_mode = mode;
                self.status = match mode {
                    GraphMode::Signal => "Graph · Signal Routing".into(),
                    GraphMode::Composition => "Graph · Material Composition".into(),
                };
                Ok(Outcome::default())
            }
            RadialCommand::SetDevicesTab(tab) => {
                self.devices.tab = tab;
                self.control_cursor = 0;
                self.status = format!("Devices · {}", tab.label());
                Ok(Outcome::default())
            }
            RadialCommand::TogglePhraseBloom => self.toggle_phrase_bloom_halo(None),
            RadialCommand::TogglePatternEditScope => match self.scope {
                crate::EditScope::Placement(_) => {
                    self.set_scope(crate::EditScope::Definition);
                    self.status = "Scope · Node Definition".into();
                    Ok(Outcome::default())
                }
                crate::EditScope::Definition => self.apply(Action::OpenLocalScope {
                    placement: self.selected_placement,
                }),
            },
            RadialCommand::OpenSectionDetail { instance_id } => {
                self.open_section_detail(instance_id, true);
                Ok(Outcome::default())
            }
            RadialCommand::FinishStaging(choice) => self.apply(Action::FinishStaging { choice }),
            RadialCommand::SetValueInterpolation(mode) => {
                let id = self.selected_node.context("Select a value source")?;
                self.set_value_mode(id, mode)
            }

            // ── Shared / Generic ──
            RadialCommand::BeginWorkflow(kind) => self.begin_workflow(kind),
            RadialCommand::ResetDeckZoom { deck } => {
                self.apply_pointer_op(crate::PointerOp::ResetDeckZoom { deck })
            }
            RadialCommand::ToggleDeckZoom => {
                self.zoom_active();
                Ok(Outcome::default())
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
                    self.layout.focus(),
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
            RadialCommand::DiscardTake => self.discard_take_action(),
            RadialCommand::DevicesRescan => self.apply_rescan_audio(),
            RadialCommand::DevicesRestartAudio => self.apply_restart_audio(),
            RadialCommand::DevicesAudioPanic => self.apply_audio_panic(),
            RadialCommand::DevicesSaveConfig => {
                self.save_config()?;
                self.status = "Saved audio & MIDI configuration".into();
                Ok(Outcome::default())
            }
        }
    }

    fn duplicate_section_instance(&mut self, instance_id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let inst = project
            .instance(instance_id)
            .context("Section instance missing")?;
        let sec = project.section(inst.section).context("Section missing")?;
        let next_start = inst
            .start_step
            .checked_add(sec.length_steps)
            .context("Duplicated section exceeds timeline range")?;
        let next_end = next_start
            .checked_add(sec.length_steps)
            .context("Duplicated section exceeds timeline range")?;
        let end_bar = project.bar_map().bars_covering(u64::from(next_end));
        ensure!(
            end_bar <= MAX_BARS,
            "Duplicated section exceeds the {MAX_BARS}-bar arrangement limit"
        );
        self.apply(Action::PlaceSection {
            section: inst.section,
            start_step: next_start,
        })
    }

    fn radial_toggle_pin_module(
        &mut self,
        instrument_id: Id,
        zone_id: u16,
        module_id: u16,
    ) -> Result<Outcome> {
        let inst = self
            .instrument(instrument_id)
            .context("Instrument missing")?;
        if let Some(pin_idx) = inst.rack.panel_pins.iter().position(|pin| {
            matches!(
                pin.target,
                InstrumentParam::Module {
                    zone: z,
                    module: m,
                    ..
                } if z == zone_id && m == module_id
            )
        }) {
            return self.apply(Action::RackUnpinControl {
                instrument: instrument_id,
                index: pin_idx,
            });
        }
        let zone = inst.rack.zone(zone_id).context("Zone missing")?;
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
        let label = self.default_pin_label(&inst.rack, target);
        self.apply(Action::RackPinControl {
            instrument: instrument_id,
            pin: PanelPin { label, target },
        })
    }

    fn radial_graph_toggle_bypass(
        &mut self,
        is_composition: bool,
        col: usize,
        row: usize,
    ) -> Result<Outcome> {
        if is_composition {
            self.view_state.graph_mode = GraphMode::Composition;
            self.view_state.composition_col = col;
            self.view_state.composition_row = row;
            if let Some(crate::view::CompositionTarget::Node(node_id)) =
                self.selected_composition_target()
            {
                if let Some(node) = self.node(node_id) {
                    if let NodeBody::Apply { op, bypassed, .. } = &node.body {
                        if op.can_bypass() {
                            return self.apply(Action::SetNodeBypass {
                                node: node_id,
                                bypassed: !bypassed,
                            });
                        }
                        self.status = format!("{} cannot be bypassed", op.label());
                        return Ok(Outcome::default());
                    }
                }
            }
            self.status = "Select a bypassable transform node".into();
            return Ok(Outcome::default());
        }

        self.view_state.graph_mode = GraphMode::Signal;
        self.view_state.graph_col = col;
        self.view_state.graph_row = row;
        match self.selected_graph_target() {
            Some(crate::view::GraphTarget::Effect(device_id)) => {
                self.toggle_effect_bypass(device_id)
            }
            Some(crate::view::GraphTarget::Channel(channel)) => {
                self.apply(Action::SetChannelMuted {
                    channel,
                    muted: !self.doc.flags().channel_muted(channel),
                })
            }
            Some(crate::view::GraphTarget::Lane(lane)) => self.apply(Action::SetLaneMuted {
                lane,
                muted: !self.effective_lane_muted(lane),
            }),
            _ => {
                self.status =
                    "Select an Effect, Channel, or Lane node to toggle bypass/mute".into();
                Ok(Outcome::default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::responder::ResponderId;
    use crate::layout::DeckKind;
    use crate::radial::{MAX_RADIAL_PETALS, RESERVED_RADIAL_TAGS};
    use crate::view::OverlayView;
    use crate::KeyStep;
    use cadence_core::material::Project;
    use cadence_core::mixer::ChannelParam;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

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
        let inst_id = app.project().instruments[0].id;
        let zone_id = app.project().instruments[0].rack.zones[0].id;
        let mod_id = app.project().instruments[0].rack.zones[0].modules[0].id;
        let node_id = app.project().nodes[0].id;
        let ch = ChannelRef::Channel(app.project().mixer.channels[0].id);
        for target in [
            RadialTarget::ArrangePlacement {
                lane_id,
                placement_id: pl_id,
                start_step: 0,
            },
            RadialTarget::ArrangeLane { lane_id },
            RadialTarget::PatternStep { node_id, step: 0 },
            RadialTarget::RackModule {
                instrument_id: inst_id,
                zone_id,
                module_id: mod_id,
            },
            RadialTarget::RackZone {
                instrument_id: inst_id,
                zone_id,
            },
            RadialTarget::MixerChannel { channel: ch },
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
        app.open_radial(
            RadialTarget::MixerChannel { channel: ch },
            RadialOrigin::Keyboard,
        );
        assert_eq!(app.active_responder(), ResponderId::Radial);

        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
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
            app.radial().unwrap().stack.len(),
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
        assert_eq!(app.radial().unwrap().stack.len(), 2);
        assert!(app
            .radial()
            .unwrap()
            .active_ring()
            .unwrap()
            .title
            .starts_with("BIND ·"));
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.radial().unwrap().stack.len(), 1);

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
        use crate::pointer::{HoveredContext, HoveredEntity};
        use cadence_core::material::{NodeBody, Project};
        use cadence_core::mixer::ChannelParam;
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
        let ch = app.selected_channel();
        let gain_addr = ParamAddress::Channel {
            channel: ch,
            param: ChannelParam::Gain,
        };
        app.set_hovered_context(Some(HoveredContext {
            cursor_pos: [320.0, 260.0],
            tile: None,
            deck: Some(DeckKind::Mixer),
            entity: Some(HoveredEntity::MixerChannel {
                channel: ch,
                slot: Some(crate::MixerSlot::Fader),
            }),
            param: Some(gain_addr),
            radial_target: Some(RadialTarget::FocusedParam { address: gain_addr }),
        }));
        app.press_keys(["q"]).unwrap();
        assert!(matches!(
            app.radial().map(|r| r.target),
            Some(RadialTarget::FocusedParam {
                address: ParamAddress::Channel {
                    param: ChannelParam::Gain,
                    ..
                }
            })
        ));
        app.set_hovered_context(None);
        app.press_keys(["Esc"]).unwrap();

        // 4. Nested sub-ring inside `Go` Pie (`g -> e` More Decks) displays `← Center / R-Click` sub-ring navigation hints.
        app.press_keys(["g", "e"]).unwrap();
        assert!(app.radial().unwrap().stack.len() > 1);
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
        assert!(app.view_state.pattern_compose.active);
        app.apply(Action::New { title: None }).unwrap();
        assert!(!app.view_state.pattern_compose.active);
    }
}
