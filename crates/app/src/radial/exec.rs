//! Unified Capsule Radial keyboard grammar, pointer operations, and semantic command execution.

use super::leaders::resolve_leader_chord;
use super::{
    PatternQuickTransform, PlacementQuickWrap, RadialCommand, RadialLeader, RadialMenuState,
    RadialOrigin, RadialPetalKind, RadialRing, RadialTarget, FINE_SCRUB_NORM_STEP,
};
use crate::document::CoalesceKey;
use crate::drafts::{Draft, WorkflowKind};
use crate::state::ActiveOverlay;
use crate::{
    Action, App, BankMode, BounceScope, ChainSite, Detail, FileHubTab, GraphMode, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, Outcome, StageChoice,
};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::{
    Edit, Id, Node, NodeBody, NodeType, TransformOp, ValuePoint, ValueUnit, MAX_BARS,
    MAX_LITERAL_STEPS,
};
use cadence_core::midi_map::MidiTarget;
use cadence_core::mixer::ChannelRef;
use cadence_core::music::{NoteEvent, Pitch};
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

    /// Summon the keyboard-anchored Capsule Radial (`;`) for whichever entity or parameter
    /// currently owns keyboard focus.
    pub fn open_radial_from_focus(&mut self) -> Result<Outcome> {
        let target = self.radial_target_from_focus();
        self.open_radial(target, RadialOrigin::Keyboard);
        Ok(Outcome::default())
    }

    /// Summon a global leader Capsule Radial (`g`, `t`, `z`, `v`, `Alt+Enter` Stage, `m` Interpolation).
    pub fn open_leader_radial(&mut self, leader: RadialLeader) {
        self.open_radial(RadialTarget::Leader(leader), RadialOrigin::Keyboard);
    }

    /// Open a Capsule Radial for an explicit [`RadialTarget`] and [`RadialOrigin`].
    pub fn open_radial(&mut self, target: RadialTarget, origin: RadialOrigin) {
        let mut ring = self.build_radial_ring(target);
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
        let state = RadialMenuState {
            target,
            origin,
            stack: vec![ring],
        };
        self.overlays
            .open_radial(ActiveOverlay::Radial(Box::new(state)));
        self.status = match leader {
            Some(RadialLeader::Stage) => {
                "Staged change · Enter/f/S fire on the boundary · x discard · Esc keep staging"
                    .into()
            }
            Some(_) => format!("{title} · press tag or j/k · Enter run · Esc cancel"),
            None if has_sculpt => format!(
                "{title} · j/k move · h/l fine · H/L coarse · 0 reset · = exact · ; bind · Esc close"
            ),
            None => format!("{title} · j/k move · Enter/tag activate · Backspace up · Esc close"),
        };
    }

    /// Cancel and close the entire open Capsule Radial immediately.
    pub fn close_radial(&mut self) {
        self.overlays.close_radial();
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
            }
        }
    }

    /// Keyboard handler for `ResponderId::Radial`.
    pub(crate) fn handle_radial_key(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(Outcome::default());
        }

        // `Alt+Enter` while `RadialLeader::Stage` is open fires staged changes immediately.
        if key.modifiers.contains(KeyModifiers::ALT) {
            if self.radial().and_then(RadialMenuState::leader) == Some(RadialLeader::Stage)
                && key.code == KeyCode::Enter
            {
                self.close_radial();
                return self.apply(Action::FinishStaging {
                    choice: StageChoice::Fire,
                });
            }
            // `Alt+h`/`Alt+l` (`Alt+Left`/`Alt+Right`) performs ultra-fine normalized scrubbing.
            return match key.code {
                KeyCode::Char('h') | KeyCode::Left => self.radial_scrub_focused(-1, false, true),
                KeyCode::Char('l') | KeyCode::Right => self.radial_scrub_focused(1, false, true),
                _ => Ok(Outcome::default()),
            };
        }

        let repeat = key.kind == KeyEventKind::Repeat;
        let root_leader = self
            .radial()
            .filter(|r| r.stack.len() == 1)
            .and_then(RadialMenuState::leader);

        if key.code == KeyCode::Esc {
            if !repeat {
                if root_leader == Some(RadialLeader::Stage) {
                    self.status = "Still staging · Alt+Enter or S finishes".into();
                }
                self.close_radial();
            }
            return Ok(Outcome::default());
        }

        // On root Global Leader Radials (`g`, `t`, `z`, `v`, Stage, Interpolation), resolve
        // 1-stroke 2-key muscle-memory chords first (`gj`, `gk`, `zh`/`zj`/`zk`/`zl`, `z0`, `z=`, `te`, etc.).
        if let Some(leader) = root_leader {
            if repeat {
                return Ok(Outcome::default());
            }
            if let Some(cmd) = resolve_leader_chord(leader, key.code, self.arrange_ui.view) {
                self.close_radial();
                return self.execute_radial_command(cmd);
            }
            // Arrow keys / Tab still navigate petals visually on Leader Radials, and `j`/`k`
            // navigates petals on leaders that don't bind `j`/`k` (`Transport`, `ArrangeViews`, `Stage`, `Interpolation`).
            match key.code {
                KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                    self.radial_step_cursor(1);
                    return Ok(Outcome::default());
                }
                KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                    self.radial_step_cursor(-1);
                    return Ok(Outcome::default());
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    let cursor = self
                        .radial()
                        .and_then(RadialMenuState::active_ring)
                        .map_or(0, RadialRing::clamped_cursor);
                    return self.activate_radial_petal(cursor);
                }
                KeyCode::Char(c) => {
                    if let Some(idx) = self
                        .radial()
                        .and_then(RadialMenuState::active_ring)
                        .and_then(|ring| ring.petals.iter().position(|p| p.tag == Some(c)))
                    {
                        return self.activate_radial_petal(idx);
                    }
                    // Unbound key on a root Leader Radial cancels cleanly with leader hint.
                    self.close_radial();
                    match leader {
                        RadialLeader::Transport => {
                            self.status = "Transport cancelled · t shows actions".into();
                        }
                        RadialLeader::Window => {
                            self.status = "Deck action cancelled · z shows choices".into();
                        }
                        RadialLeader::Stage => {
                            self.status = "Still staging · Alt+Enter or S finishes".into();
                        }
                        RadialLeader::Go => {
                            self.normalize_focus();
                        }
                        RadialLeader::ArrangeViews | RadialLeader::Interpolation => {}
                    }
                    return Ok(Outcome::default());
                }
                _ => {
                    self.close_radial();
                    return Ok(Outcome::default());
                }
            }
        }

        // Unified Element / Sub-Ring Capsule Radial Grammar:
        // - `j/k` cycles petals
        // - `h/l` fine & `H/L` coarse horizontal parameter scrub (NEVER navigates sub-rings!)
        // - `0` resets focused parameter default (`0` reserved out of `SafeTag`)
        // - `=/Enter` opens exact value entry on parameter petal (or dives/fires sub-ring/action)
        // - `;` on a parameter petal pushes its Bind Sub-Ring (`Macro / MIDI Learn / Curve`), else closes
        // - `Backspace` pops one sub-ring up
        // - `<1-char SafeTag>` jumps to parameter petal or dives/fires sub-ring/action
        match key.code {
            KeyCode::Char(';') => {
                if repeat {
                    return Ok(Outcome::default());
                }
                let bind_param = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .filter(|ring| !ring.title.starts_with("BIND · "))
                    .and_then(RadialRing::focused_petal)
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
                if let Some((address, label)) = bind_param {
                    let bind_ring = self.build_param_bind_ring(address, &label);
                    if let Some(state) = self.radial_mut() {
                        state.stack.push(bind_ring);
                    }
                    self.status = format!(
                        "BIND · {label} · m Macro · i MIDI Learn · c Curve · Backspace up · Esc close"
                    );
                } else {
                    self.close_radial();
                }
                Ok(Outcome::default())
            }
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
                self.radial_step_cursor(1);
                Ok(Outcome::default())
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                self.radial_step_cursor(-1);
                Ok(Outcome::default())
            }
            KeyCode::Char('l') => self.radial_scrub_focused(1, false, false),
            KeyCode::Char('L') => self.radial_scrub_focused(1, true, false),
            KeyCode::Right => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.radial_scrub_focused(1, coarse, false)
            }
            KeyCode::Char('h') => self.radial_scrub_focused(-1, false, false),
            KeyCode::Char('H') => self.radial_scrub_focused(-1, true, false),
            KeyCode::Left => {
                let coarse = key.modifiers.contains(KeyModifiers::SHIFT);
                self.radial_scrub_focused(-1, coarse, false)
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
            KeyCode::Char(c) if !repeat => {
                let hit_idx = self
                    .radial()
                    .and_then(RadialMenuState::active_ring)
                    .and_then(|ring| ring.petals.iter().position(|p| p.tag == Some(c)));
                if let Some(idx) = hit_idx {
                    if let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut)
                    {
                        ring.cursor = idx;
                    }
                    let is_sculpt = self
                        .radial()
                        .and_then(RadialMenuState::active_ring)
                        .and_then(|r| r.petals.get(idx))
                        .is_some_and(|p| matches!(p.kind, RadialPetalKind::Sculpt { .. }));
                    if is_sculpt {
                        // Jumping to a parameter capsule via `<SafeTag>` parks focus for `h/l`, `0`, `=`, `;`.
                        return Ok(Outcome::default());
                    }
                    return self.activate_radial_petal(idx);
                }
                Ok(Outcome::default())
            }
            _ => Ok(Outcome::default()),
        }
    }

    fn focused_radial_sculpt_param(&self) -> Option<(ParamAddress, bool)> {
        self.radial()
            .and_then(RadialMenuState::active_ring)
            .and_then(RadialRing::focused_petal)
            .and_then(|p| match p.kind {
                RadialPetalKind::Sculpt {
                    address, disabled, ..
                } => Some((address, disabled)),
                _ => None,
            })
    }

    fn radial_reset_focused_param(&mut self) -> Result<Outcome> {
        let Some((addr, disabled)) = self.focused_radial_sculpt_param() else {
            return Ok(Outcome::default());
        };
        if disabled {
            self.status = "Load a sample first before adjusting sample frame bounds".into();
            return Ok(Outcome::default());
        }
        self.reset_param_default(addr)
    }

    fn radial_open_focused_exact_input(&mut self) -> Result<Outcome> {
        let Some((addr, disabled)) = self.focused_radial_sculpt_param() else {
            return Ok(Outcome::default());
        };
        if disabled {
            self.status = "Load a sample first before entering sample frame bounds".into();
            return Ok(Outcome::default());
        }
        self.begin_param_value_input(addr, String::new())
    }

    fn radial_scrub_focused(&mut self, dir: i8, coarse: bool, fine: bool) -> Result<Outcome> {
        let Some((addr, disabled)) = self.focused_radial_sculpt_param() else {
            return Ok(Outcome::default());
        };
        if disabled {
            self.status = "Load a sample first before scrubbing sample frame bounds".into();
            return Ok(Outcome::default());
        }
        if fine && !addr.is_discrete() {
            let cur = self
                .live
                .live_value(addr)
                .or_else(|| self.read_param_normalized(addr))
                .unwrap_or(0.5);
            let next = (cur + f32::from(dir) * FINE_SCRUB_NORM_STEP).clamp(0.0, 1.0);
            return self.set_param_normalized_with_key(addr, next, Some(CoalesceKey::Param(addr)));
        }
        self.nudge_param(addr, dir, coarse, true)
    }

    /// Directly scrub the `Sculpt` petal at `index` on the active ring to normalized `norm`
    /// (`0.0..=1.0`), coalescing pointer drags into a single Undo transaction.
    pub(crate) fn scrub_radial_petal_norm(
        &mut self,
        index: usize,
        norm: f32,
        coalesce_key: CoalesceKey,
    ) -> Result<Outcome> {
        let (addr, disabled) = {
            let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
                return Ok(Outcome::default());
            };
            if index >= ring.petals.len() {
                return Ok(Outcome::default());
            }
            ring.cursor = index;
            match &ring.petals[index].kind {
                RadialPetalKind::Sculpt {
                    address, disabled, ..
                } => (*address, *disabled),
                _ => return Ok(Outcome::default()),
            }
        };
        if disabled {
            self.status = "Load a sample first before scrubbing sample frame bounds".into();
            return Ok(Outcome::default());
        }
        self.set_param_normalized_with_key(addr, norm, Some(coalesce_key))
    }

    /// Activate the petal at `index` on the active [`RadialRing`]:
    /// - `Action`: closes the radial and executes the command
    /// - `SubRing`: pushes the child ring onto the sub-ring stack
    /// - `Sculpt`: opens exact `ValueInput` stacked on top of the radial (`Esc`/`Enter` returns to radial)
    pub(crate) fn activate_radial_petal(&mut self, index: usize) -> Result<Outcome> {
        let petal = {
            let Some(ring) = self.radial_mut().and_then(RadialMenuState::active_ring_mut) else {
                return Ok(Outcome::default());
            };
            if index >= ring.petals.len() {
                return Ok(Outcome::default());
            }
            ring.cursor = index;
            ring.petals[index].clone()
        };

        match petal.kind {
            RadialPetalKind::SubRing { title, petals } => {
                if let Some(state) = self.radial_mut() {
                    state.stack.push(RadialRing::new(title, None, petals));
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
                self.begin_workflow(WorkflowKind::RenameLane(lane_id))
            }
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
            RadialCommand::EnterEditMode => {
                let scope = self.normal_scope();
                self.enter_edit_mode(scope)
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

            // ── Effect ──
            RadialCommand::ToggleEffectBypass { device_id } => self.toggle_effect_bypass(device_id),
            RadialCommand::OpenGrooveBrowser { device_id } => {
                self.detail = Detail::Effect(device_id);
                self.open_groove_browser()
            }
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
                self.view_state.bank_mode = BankMode::Launch;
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
                self.begin_workflow(WorkflowKind::RenameMacro(index))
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
            RadialCommand::OpenHelp => {
                self.open_help_overlay();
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

    pub(crate) fn apply_pattern_quick_transform(
        &mut self,
        node_id: Id,
        op: PatternQuickTransform,
    ) -> Result<Outcome> {
        let mut node = self.node(node_id).context("Pattern node missing")?.clone();
        let scale_len = self.doc.project().scale.len().max(1) as i16;
        let mut clamp_cursor_to: Option<usize> = None;

        let label = match (&mut node.body, op) {
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Transpose(semi),
            ) => {
                let shift_pitch = |p: &mut Pitch| match p {
                    Pitch::Midi(m) => {
                        *m = (*m as i16 + i16::from(semi)).clamp(0, 127) as u8;
                    }
                    Pitch::Degree { degree, .. } => {
                        let octaves = i16::from(semi) / 12;
                        if octaves != 0 {
                            *degree = degree
                                .saturating_add(octaves.saturating_mul(scale_len))
                                .clamp(-63, 63);
                        } else {
                            *degree = degree.saturating_add(i16::from(semi)).clamp(-63, 63);
                        }
                    }
                };
                for ev in events.iter_mut() {
                    shift_pitch(&mut ev.pitch);
                    for tone in &mut ev.chord {
                        shift_pitch(&mut tone.pitch);
                    }
                }
                let _ = length_steps;
                format!("Transposed '{}' {semi:+} st", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::Reverse,
            ) => {
                let len = (*length_steps).max(1);
                for ev in events.iter_mut() {
                    ev.step = len.saturating_sub(1).saturating_sub(ev.step.min(len - 1));
                }
                events.sort_by(|a, b| {
                    a.step
                        .cmp(&b.step)
                        .then_with(|| a.offset.total_cmp(&b.offset))
                });
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Notes { events, .. }, PatternQuickTransform::Invert) => {
                if let Some(first_pitch) = events.first().map(|e| e.pitch) {
                    let pivot_midi = self.editing_midi_of(first_pitch);
                    let pivot_deg = match first_pitch {
                        Pitch::Degree { degree, .. } => Some(degree),
                        Pitch::Midi(_) => None,
                    };
                    let invert_pitch = |p: &mut Pitch| match (*p, pivot_deg) {
                        (Pitch::Degree { degree, accidental }, Some(pdeg)) => {
                            *p = Pitch::Degree {
                                degree: (pdeg.saturating_mul(2).saturating_sub(degree))
                                    .clamp(-63, 63),
                                accidental: accidental.saturating_neg().clamp(-2, 2),
                            };
                        }
                        _ => {
                            let m = self.editing_midi_of(*p);
                            let mirrored =
                                (i16::from(pivot_midi) * 2 - i16::from(m)).clamp(0, 127) as u8;
                            *p = Pitch::Midi(mirrored);
                        }
                    };
                    for ev in events.iter_mut() {
                        invert_pitch(&mut ev.pitch);
                        for tone in &mut ev.chord {
                            invert_pitch(&mut tone.pitch);
                        }
                    }
                }
                format!("Inverted '{}'", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::DoubleLength,
            ) => {
                let old_len = (*length_steps).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<NoteEvent> = events
                    .iter()
                    .map(|e| {
                        let mut c = e.clone();
                        c.step = c.step.saturating_add(old_len);
                        c
                    })
                    .collect();
                events.extend(extra);
                *length_steps = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (
                NodeBody::Notes {
                    length_steps,
                    events,
                },
                PatternQuickTransform::HalveLength,
            ) => {
                let new_len = (*length_steps / 2).max(1);
                events.retain(|e| e.step < new_len);
                *length_steps = new_len;
                clamp_cursor_to = Some(new_len as usize);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Reverse) => {
                steps.reverse();
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::Invert) => {
                for hit in steps.iter_mut() {
                    *hit = !*hit;
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::DoubleLength) => {
                let new_len = steps.len().saturating_mul(2);
                ensure!(
                    new_len <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let copy = steps.clone();
                steps.extend(copy);
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Rhythm { steps }, PatternQuickTransform::HalveLength) => {
                let new_len = (steps.len() / 2).max(1);
                steps.truncate(new_len);
                clamp_cursor_to = Some(new_len);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::Reverse) => {
                let len = (*period).max(1);
                for pt in points.iter_mut() {
                    pt.step = len.saturating_sub(1).saturating_sub(pt.step.min(len - 1));
                }
                points.sort_by_key(|p| p.step);
                format!("Reversed '{}'", node.display_name())
            }
            (NodeBody::Values { unit, points, .. }, PatternQuickTransform::Invert) => {
                for pt in points.iter_mut() {
                    pt.value = match unit {
                        ValueUnit::Normalized => (1.0 - pt.value).clamp(0.0, 1.0),
                        ValueUnit::Degrees => (-pt.value).clamp(-63.0, 63.0),
                    };
                }
                format!("Inverted '{}'", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::DoubleLength) => {
                let old_len = (*period).max(1);
                let new_len = old_len.saturating_mul(2);
                ensure!(
                    new_len as usize <= MAX_LITERAL_STEPS,
                    "Doubled length exceeds {MAX_LITERAL_STEPS}-step limit"
                );
                let extra: Vec<ValuePoint> = points
                    .iter()
                    .map(|p| ValuePoint {
                        step: p.step.saturating_add(old_len),
                        value: p.value,
                    })
                    .collect();
                points.extend(extra);
                *period = new_len;
                format!("Doubled '{}' to {new_len} steps", node.display_name())
            }
            (NodeBody::Values { period, points, .. }, PatternQuickTransform::HalveLength) => {
                let new_len = (*period / 2).max(1);
                points.retain(|p| p.step < new_len);
                if points.is_empty() {
                    points.push(ValuePoint {
                        step: 0,
                        value: 0.0,
                    });
                }
                *period = new_len;
                clamp_cursor_to = Some(new_len as usize);
                format!("Halved '{}' to {new_len} steps", node.display_name())
            }
            (_, PatternQuickTransform::Transpose(semi))
                if self.doc.project().node_type(node_id).ok() == Some(NodeType::Notes) =>
            {
                return self.apply(Action::Wrap {
                    site: ChainSite::Node(node_id),
                    transform: TransformOp::Transpose {
                        semitones: i16::from(semi),
                    },
                    side: Vec::new(),
                    name: None,
                });
            }
            _ => bail!("Quick transform applies to literal Notes, Rhythm, or Values patterns"),
        };

        let out = self.commit(vec![Edit::PutNode { node }], label)?;
        if let Some(new_len) = clamp_cursor_to {
            self.cursor = self.cursor.min(new_len.saturating_sub(1));
            self.note_voice = 0;
        }
        Ok(out)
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
            RadialLeader::ArrangeViews,
            RadialLeader::Stage,
            RadialLeader::Interpolation,
        ] {
            let ring = app.build_radial_ring(RadialTarget::Leader(leader));
            verify_ring_invariants(&ring, false);
        }

        // 2. `;` opens element Capsule Radial; `h/l` fine & `H/L` coarse scrub parameters without
        //    pushing/popping sub-rings; `0` resets default; `=` opens inline crown ValueInput and
        //    `Esc` returns to the radial; `;` on a Sculpt petal opens `BIND ·` sub-ring; `Backspace`
        //    pops one ring; `Esc` cancels the whole radial.
        app.open_deck(DeckKind::Mixer).unwrap();
        app.press_keys(["e"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::InPlaceStageEdit);

        // `?` Help opened from `Edit` preserves `Edit` on `Esc`!
        app.press_keys(["?"]).unwrap();
        assert_eq!(app.active_responder(), ResponderId::ModalSheet);
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "EDIT");

        // Summon `;` radial on Mixer strip from `Edit`.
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
        app.press_keys(["h"]).unwrap();
        let fine_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(fine_gain < before_gain, "h must fine-scrub parameter down");
        app.press_keys(["H"]).unwrap();
        let coarse_gain = app.read_param_normalized(gain_addr).unwrap();
        assert!(
            coarse_gain < fine_gain,
            "H must coarse-scrub parameter down"
        );
        assert_eq!(
            app.radial().unwrap().stack.len(),
            1,
            "h/H must never pop or push rings"
        );

        // `0` resets to unity default (`0.0 dB`).
        app.press_keys(["0"]).unwrap();
        let reset_gain = app.read_param_native(gain_addr).unwrap();
        assert!(
            (reset_gain - 1.0).abs() < 1e-4,
            "0 must reset fader to unity"
        );

        // `=` stacks ValueInput inline on the radial crown; `Esc` returns to Radial (sole exception!).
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

        // `;` on focused Sculpt petal pushes `BIND ·` sub-ring; `Backspace` pops back to root ring.
        app.press_keys([";"]).unwrap();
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

        // `Esc` cancels the entire radial and preserves underlying `Edit` workspace mode!
        app.press_keys(["Esc"]).unwrap();
        assert!(app.radial().is_none());
        assert_eq!(app.mode_name(), "EDIT");

        // 3. `SongProperties -> PickCycleBoundary` (`Esc` returns to `SongProperties`, not `Normal`!).
        app.press_keys(["Esc", "g", "P"]).unwrap();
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
        assert_eq!(app.mode_name(), "NORMAL");
    }
}
