//! First-class pointer & trackpad controller API (`App::pointer_*`) with Undo coalescing
//! (`begin_continuous_gesture` / `end_continuous_gesture`) covering Starfield nodes, radials,
//! sub-rings, Corner Moons, Arrangement Ribbon, top Chrome Bar, port drag-connect, modals, and all 11 Lenses.

use crate::action::{Action, AppOutcome, ParamValueInput};
use crate::authoring::plan_cord_plug;
use crate::keys::CompassDir;
use crate::lens::{
    activate_orbit_part_action, apply_phrase_plr_extended, apply_phrase_tuplet_split,
    collect_bus_inline_insert_ids, collect_bus_mix_targets, collect_master_console_buses,
    collect_master_mix_targets, expand_note_span_midi_pitches, ordered_split_zones,
    phrase_ops::apply_compose_petal, resolve_bus_destination_node, resolve_section_orbit_parts,
    BusMixTarget, LensHandle, MasterMixTarget, BUS_PARAM_GAIN, BUS_PARAM_PAN, BUS_PARAM_WIDTH,
    COMPOSE_PETAL_SPECS, WAVEFORM_MAX_ZOOM_POWER, WIRE_PARAM_AMOUNT,
};
use crate::modal::ConfirmButton;
use crate::param_ops::{nudge_param_action, read_sculpt_norm, write_sculpt_norm};
use crate::radial::{
    element_menus, lens_menus, menus, topology_menus, PetalRole, RadialEffect, SculptTarget,
    SheetRequest,
};
use crate::router;
use crate::starfield::ribbon_moons::{resolve_bl_moon_targets, resolve_br_moon_targets};
use crate::starfield::{
    solve_starfield_with_timeline, MoonCorner, WorkspaceMode, STARFIELD_VIEWPORT_H,
    STARFIELD_VIEWPORT_W,
};
use crate::view::{DspPlotKind, RadialAnchor};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::dsp::snap_to_zero_crossing;
use cadence_core::graph::{
    BusRole, ClusterEndpoint, EuclidSpec, GroupId, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    ParamTarget, PitchSpec, ValueScale, WireId, MAX_DUR_TICKS, MIN_DUR_TICKS, TICKS_PER_STEP,
};
use cadence_core::music::NeoRiemannianOp;
use cadence_core::sampler::SampleLoopMode;

/// Typed interactive slots on the Top Chrome Bar & Footer Breadcrumb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChromeSlot {
    Mode,
    PlayStop,
    Tempo,
    KeyScale,
    Section,
    Vamp,
    Follow,
    AudioHealth,
    ClearClips,
    Title,
    ZoomFit,
    Zoom1x,
    Ribbon,
    MixFocus,
    Breadcrumb,
}

/// Clickable actions inside the anchored Inline Event Provenance card (`Catch ⇧C`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceAction {
    AuditionRootA,
    AuditionOutputB,
    KeepHereFreeze,
    KeepSharedRoot,
    OpenFullLens,
    Close,
}

/// Ergonomic endpoint conversion allowing `pointer_click_node` to accept `NodeId`, `GroupId`, or `ClusterEndpoint`.
pub trait PointerNodeTarget {
    fn into_cluster_endpoint(self) -> ClusterEndpoint;
}

impl PointerNodeTarget for NodeId {
    #[inline]
    fn into_cluster_endpoint(self) -> ClusterEndpoint {
        ClusterEndpoint::Node(self)
    }
}

impl PointerNodeTarget for GroupId {
    #[inline]
    fn into_cluster_endpoint(self) -> ClusterEndpoint {
        ClusterEndpoint::FoldedGroup(self)
    }
}

impl PointerNodeTarget for ClusterEndpoint {
    #[inline]
    fn into_cluster_endpoint(self) -> ClusterEndpoint {
        self
    }
}

/// Target descriptor for right-click / long-press [`App::pointer_open_context_radial`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContextRadialTarget {
    Node {
        endpoint: ClusterEndpoint,
        anchor: [f32; 2],
    },
    Wire {
        wire_id: WireId,
        midpoint: [f32; 2],
    },
    CornerMoon(MoonCorner),
    EmptySky {
        dir: CompassDir,
        anchor: [f32; 2],
    },
    LensHandle(LensHandle),
}

/// Result returned by [`App::pointer_activate_radial_petal`].
#[derive(Clone, Debug)]
pub enum RadialActivateResult {
    NoRadial,
    OpenedSubRing,
    SelectedParam,
    ExecutedAndClosed(Box<AppOutcome>),
}

/// Typed pointer & trackpad interactions across all 11 Full-Stage Graphic Lenses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LensPointerOp {
    /// Click or double-click a typed [`LensHandle`] inside the active Lens.
    ClickHandle {
        handle: LensHandle,
        double_click: bool,
    },
    /// Drag a 2D orb in `SoundstageMacro::Bus` (`pan_norm` in `0..=1`, `gain_norm` in `0..=1`).
    SoundstageOrbDrag {
        strip_index: Option<usize>,
        pan_norm: f32,
        gain_norm: f32,
    },
    /// Scroll wheel over a 2D orb in `SoundstageMacro::Bus` to widen/narrow stereo width.
    SoundstageWidthWheel {
        strip_index: Option<usize>,
        delta_steps: i32,
    },
    /// Drag a vertical/horizontal fader or send bar (`norm` in `0..=1`).
    BusFaderDrag { handle: LensHandle, norm: f32 },
    /// Drag a 2D handle `(x_norm, y_norm)` inside `BodeEq` (`cutoff` / `resonance` or EQ band freq/gain)
    /// or `TransferGr` / `SpaceTapModal` / `Oscilloscope`.
    Dsp2dDrag {
        handle_index: usize,
        x_norm: f32,
        y_norm: f32,
    },
    /// Drag a `Curve` breakpoint `(step_norm, value_norm)` inside `AdsrCurve`.
    CurveBreakpointDrag {
        point_index: usize,
        step_norm: f32,
        value_norm: f32,
    },
    /// Drag a `WaveformSlice` marker or sample/loop boundary to `frame`.
    SamplerMarkerDrag {
        slice_index: Option<usize>,
        is_end: bool,
        is_loop: bool,
        frame: usize,
    },
    /// Wheel zoom (`zoom_delta != 0`) or horizontal pan (`pan_delta`) inside `WaveformSlice`.
    SamplerViewportWheel { zoom_delta: i8, pan_delta: f32 },
    /// 2D note move/gate/velocity drag on `span_index` inside `PhraseBloom`.
    PhraseNoteDrag {
        span_index: usize,
        start_tick: Option<u32>,
        dur_tick: Option<u32>,
        midi_pitch: Option<u8>,
        velocity: Option<f32>,
    },
    /// Double-click at `(tick, midi_pitch)` inside `PhraseBloom` to toggle a note span on/off.
    PhraseToggleAt { tick: u32, midi_pitch: u8 },
    /// Drag a circular `ActivationSpec.window` start/end arc handle on `ConductorOrbit` ring `part_index`.
    OrbitArcDrag {
        part_index: usize,
        is_end: bool,
        step: u16,
    },
}

impl App {
    /// Mark the start of a continuous pointer drag/scrub gesture so intermediate frames coalesce
    /// into a single Undo entry on `Document`.
    #[inline]
    pub fn begin_continuous_gesture(&mut self) {
        self.doc.begin_gesture_session();
    }

    /// Seal a continuous pointer drag/scrub gesture so subsequent edits record a fresh Undo entry.
    #[inline]
    pub fn end_continuous_gesture(&mut self) {
        self.doc.end_gesture_session();
    }

    /// Handle single-click, `Shift+Click` (`shift_focus_only`), or `Double-Click` on a Starfield node/group.
    pub fn pointer_click_node(
        &mut self,
        target: impl PointerNodeTarget,
        shift_focus_only: bool,
        double_click: bool,
    ) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        self.lens.active_radial_target = None;
        let endpoint = target.into_cluster_endpoint();

        if shift_focus_only {
            self.set_focus(endpoint);
            return self.empty_outcome();
        }

        if double_click {
            match endpoint {
                ClusterEndpoint::Node(nid) => {
                    self.commit_center(nid);
                    self.dive_active_lens();
                    return self.empty_outcome();
                }
                ClusterEndpoint::FoldedGroup(gid) => {
                    return router::commit_cluster_endpoint(
                        self,
                        ClusterEndpoint::FoldedGroup(gid),
                    );
                }
            }
        }

        match endpoint {
            ClusterEndpoint::Node(nid) => {
                self.commit_center(nid);
                self.empty_outcome()
            }
            ClusterEndpoint::FoldedGroup(_) => {
                self.set_focus(endpoint);
                self.empty_outcome()
            }
        }
    }

    /// Open a context radial on right-click / long-press across Starfield nodes, wires, Moons,
    /// Empty Sky (`a` Attach), or active `LensHandle` elements.
    pub fn pointer_open_context_radial(&mut self, target: ContextRadialTarget) -> AppOutcome {
        self.clear_status_toast();
        self.doc.break_coalesce();
        match target {
            ContextRadialTarget::Node { endpoint, anchor } => {
                self.starfield.clear_moon_focus();
                self.lens.active_radial_target = None;
                self.set_focus(endpoint);
                let rad_anchor = if self.starfield.mode == WorkspaceMode::Lens {
                    RadialAnchor::Drawer
                } else {
                    RadialAnchor::Cluster(anchor)
                };
                let maybe_rad = match endpoint {
                    ClusterEndpoint::Node(nid) => menus::build_node_sculpt_radial(
                        self.doc.project(),
                        nid,
                        rad_anchor,
                        self.nav.last_sculpted_param,
                    ),
                    ClusterEndpoint::FoldedGroup(gid) => {
                        menus::build_folded_group_sculpt_radial(self.doc.project(), gid, rad_anchor)
                    }
                };
                if let Some(rad) = maybe_rad {
                    self.modals.open_radial(rad);
                }
            }
            ContextRadialTarget::Wire { wire_id, midpoint } => {
                self.starfield.clear_moon_focus();
                self.lens.active_radial_target = None;
                if let Some(mut rad) =
                    topology_menus::build_wire_sculpt_radial(self.doc.project(), wire_id, midpoint)
                {
                    if self.starfield.mode == WorkspaceMode::Lens {
                        rad.anchor = RadialAnchor::Drawer;
                    }
                    self.modals.open_radial(rad);
                }
            }
            ContextRadialTarget::CornerMoon(corner) => {
                self.starfield.focus_moon(corner);
                let rad = lens_menus::build_corner_moon_radial(
                    self.doc.project(),
                    self.nav.active_section,
                    &self.starfield,
                    corner,
                    RadialAnchor::Drawer,
                );
                self.lens.active_radial_target = Some(LensHandle::CornerMoon(corner));
                self.modals.open_radial(rad);
            }
            ContextRadialTarget::EmptySky { dir, anchor } => {
                self.starfield.clear_moon_focus();
                self.lens.active_radial_target = None;
                let rad_anchor = if self.starfield.mode == WorkspaceMode::Lens {
                    RadialAnchor::Drawer
                } else {
                    RadialAnchor::Cluster(anchor)
                };
                if let Some(rad) = topology_menus::build_attach_sector_radial(
                    self.doc.project(),
                    self.starfield.center_id,
                    dir,
                    rad_anchor,
                ) {
                    self.modals.open_radial(rad);
                }
            }
            ContextRadialTarget::LensHandle(handle) => {
                self.starfield.clear_moon_focus();
                self.open_lens_handle_radial(handle);
            }
        }
        self.empty_outcome()
    }

    /// Click/activate `petal_idx` on the currently open Radial Halo:
    /// - Pushes composable sub-ring and returns `OpenedSubRing`
    /// - Selects `Sculpt` petal and returns `SelectedParam`
    /// - Executes `Action` petal, closes radial (unless effect opens a child sheet/radial), and returns `ExecutedAndClosed`
    pub fn pointer_activate_radial_petal(&mut self, petal_idx: usize) -> RadialActivateResult {
        let Some(mut rad) = self.modals.take_radial() else {
            return RadialActivateResult::NoRadial;
        };
        if petal_idx >= rad.petals.len() {
            self.modals.open_radial(rad);
            return RadialActivateResult::NoRadial;
        }
        rad.selected = petal_idx;
        let anchor = rad.anchor;
        let role = rad.petals[petal_idx].role.clone();

        match role {
            PetalRole::Action(RadialEffect::PushSubRing(sub)) => {
                let child = topology_menus::build_subring(self.doc.project(), sub, anchor);
                rad.push_subring(child);
                self.modals.open_radial(rad);
                RadialActivateResult::OpenedSubRing
            }
            PetalRole::Sculpt { target, .. } => {
                if let SculptTarget::Param(ParamTarget::Node { node, param }) = target {
                    self.nav.last_sculpted_param = Some((node, param));
                }
                self.modals.open_radial(rad);
                RadialActivateResult::SelectedParam
            }
            PetalRole::Action(effect) => {
                self.lens.active_radial_target = None;
                self.doc.break_coalesce();
                let out = router::radial_exec::execute_radial_effect(self, effect, anchor);
                RadialActivateResult::ExecutedAndClosed(Box::new(out))
            }
        }
    }

    /// Continuously scrub `petal_idx` on the open Radial Halo by normalized `delta_norm` (`fine` quarters sensitivity).
    pub fn pointer_scrub_radial_petal(
        &mut self,
        petal_idx: usize,
        delta_norm: f32,
        fine: bool,
    ) -> AppOutcome {
        if !delta_norm.is_finite() {
            return self.empty_outcome();
        }
        let Some((target, scale)) = self.modals.radial_mut().and_then(|rad| {
            if petal_idx >= rad.petals.len() {
                return None;
            }
            rad.selected = petal_idx;
            match rad.petals[petal_idx].role {
                PetalRole::Sculpt { target, scale, .. } => Some((target, scale)),
                PetalRole::Action(_) => None,
            }
        }) else {
            return self.empty_outcome();
        };
        if let SculptTarget::Param(ParamTarget::Node { node, param }) = target {
            self.nav.last_sculpted_param = Some((node, param));
        }
        let cur = read_sculpt_norm(self.doc.project(), target, scale).unwrap_or(0.0);
        let eff_delta = if fine { delta_norm * 0.25 } else { delta_norm };
        let next = (cur + eff_delta).clamp(0.0, 1.0);
        match write_sculpt_norm(self, target, scale, next) {
            Ok(out) => out,
            Err(e) => {
                self.status = Some(format!("{e:#}"));
                self.empty_outcome()
            }
        }
    }

    /// Pop one sub-ring from the open Radial Halo, or close the Radial Halo if at the root ring.
    /// Returns `true` if a radial ring was popped or closed.
    pub fn pointer_pop_or_close_radial(&mut self) -> bool {
        let Some(mut rad) = self.modals.take_radial() else {
            return false;
        };
        self.doc.break_coalesce();
        if rad.pop_subring() {
            self.modals.open_radial(rad);
            true
        } else {
            self.lens.active_radial_target = None;
            true
        }
    }

    /// Click a button (`Accept`, `SaveAndContinue`, or `Cancel`) on the open [`crate::ConfirmDialog`].
    pub fn pointer_confirm_button(&mut self, button: ConfirmButton) -> AppOutcome {
        match button {
            ConfirmButton::Accept => {
                let Some(dialog) = self.modals.take_confirm() else {
                    return self.empty_outcome();
                };
                self.modals.discard_suspended_sheet();
                self.pending_confirm_action = None;
                self.execute_confirm_action(dialog.action)
            }
            ConfirmButton::SaveAndContinue => {
                let Some(dialog) = self.modals.confirm().cloned() else {
                    return self.empty_outcome();
                };
                if dialog.save_and_continue_label.is_some() {
                    self.modals.discard_suspended_sheet();
                    router::sheet_exec::confirm_save_and_continue(self, dialog.action)
                } else {
                    self.empty_outcome()
                }
            }
            ConfirmButton::Cancel => self.confirm_cancel(),
        }
    }

    /// Select top-level `tab_index` in the open floating `Sheet` in O(1).
    pub fn pointer_sheet_select_tab(&mut self, tab_index: usize) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| sheet.select_tab_direct(tab_index))
    }

    /// Select scope pill `scope_index` in an open `FilterList` `Sheet` in O(1).
    pub fn pointer_sheet_select_scope(&mut self, scope_index: usize) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| sheet.select_scope_direct(scope_index))
    }

    /// Focus the search query bar in an open `FilterList` `Sheet` in O(1).
    pub fn pointer_sheet_focus_search(&mut self) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| sheet.focus_search_direct())
    }

    /// Toggle `Browser (gs)` auto-audition in O(1).
    pub fn pointer_sheet_toggle_auto_audition(&mut self) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| sheet.toggle_auto_audition_direct())
    }

    /// Select or activate (`activate == true` or clicking already-selected row) `row_index` in a `FilterList` `Sheet` in O(1).
    pub fn pointer_sheet_click_filter_row(
        &mut self,
        row_index: usize,
        activate: bool,
    ) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| {
            sheet.click_filter_row_direct(row_index, activate)
        })
    }

    /// Activate or step (`delta`) `row_index` in a `TaggedForm` `Sheet` in O(1).
    pub fn pointer_sheet_click_form_row(
        &mut self,
        row_index: usize,
        delta: Option<i32>,
    ) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| {
            sheet.click_form_row_direct(row_index, delta)
        })
    }

    /// Scroll rows in the open `FilterList` or `TaggedForm` `Sheet` by `delta_rows`
    /// (`< 0` up, `> 0` down) in O(1) without synthesizing key events.
    pub fn pointer_sheet_scroll_rows(&mut self, delta_rows: isize) -> AppOutcome {
        router::sheet_exec::execute_sheet_step(self, |sheet| sheet.scroll_rows_direct(delta_rows))
    }

    /// Execute one of the 9 `PhraseBloom` `COMPOSE` continuation petals by index (`0..9`).
    pub fn pointer_click_compose_petal(&mut self, petal_index: usize) -> Option<AppOutcome> {
        if !self.lens.compose_mode {
            return None;
        }
        let spec = COMPOSE_PETAL_SPECS.get(petal_index)?;
        let node_id = self.starfield.active_lens()?.node_id;
        let NodeBody::Notes(ns) = self.doc.project().graph.node(node_id)?.body.clone() else {
            return None;
        };
        let resolved_sec = self
            .doc
            .project()
            .resolve_section(self.nav.active_section)
            .ok();
        let scale = resolved_sec
            .as_ref()
            .map(|r| r.scale.clone())
            .unwrap_or_else(|| self.doc.project().meta.scale.clone());
        let time_sig = resolved_sec
            .as_ref()
            .map(|r| r.time_signature)
            .unwrap_or(self.doc.project().meta.time_signature);
        let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
        let lens_out =
            apply_compose_petal(&mut self.lens, &ns, node_id, &scale, total_ticks, spec.key)?;
        router::lens_jam_exec::apply_lens_key_outcome(self, lens_out)
    }

    /// Click or double-click item `index` on Corner Moon `quadrant` (`0=TL, 1=TR, 2=BL, 3=BR`).
    pub fn pointer_click_corner_moon(
        &mut self,
        quadrant: u8,
        index: usize,
        double_click: bool,
    ) -> AppOutcome {
        self.clear_status_toast();
        let corner = MoonCorner::from_index(quadrant);
        self.starfield.focus_moon(corner);
        self.starfield.moon_item_index[corner.index()] = index;

        match corner {
            MoonCorner::TopRight => {
                let op = match index {
                    0 => NeoRiemannianOp::Parallel,
                    1 => NeoRiemannianOp::Leittonwechsel,
                    2 => NeoRiemannianOp::Relative,
                    _ => return self.empty_outcome(),
                };
                router::execute_tonnetz_flip(self, op)
            }
            MoonCorner::BottomLeft => {
                let items = resolve_bl_moon_targets(self.doc.project(), &self.starfield);
                if double_click {
                    if let Some(item) = items.get(index) {
                        self.dive_lens_to(item.node_id);
                    }
                }
                self.empty_outcome()
            }
            MoonCorner::BottomRight => {
                let items = resolve_br_moon_targets(self.doc.project(), &self.starfield);
                if double_click {
                    if let Some(item) = items.get(index) {
                        self.dive_lens_to(item.node_id);
                    }
                }
                self.empty_outcome()
            }
        }
    }

    /// Handle an action on the anchored Inline Event Provenance card (`Catch ⇧C`).
    pub fn pointer_provenance_action(&mut self, action: ProvenanceAction) -> AppOutcome {
        self.clear_status_toast();
        let Some(mut prov) = self.starfield.provenance else {
            return self.empty_outcome();
        };
        let root_id =
            crate::view::starfield::resolve_provenance_chain(self.doc.project(), prov.node_id)
                .first()
                .copied()
                .filter(|&rid| rid != prov.node_id);
        match action {
            ProvenanceAction::Close => {
                self.starfield.provenance = None;
                self.stop_audition()
            }
            ProvenanceAction::AuditionRootA => {
                prov.compare_root_a = true;
                self.starfield.provenance = Some(prov);
                let target = root_id.unwrap_or(prov.node_id);
                self.start_audition(crate::action::AuditionCommand::Node(target))
            }
            ProvenanceAction::AuditionOutputB => {
                prov.compare_root_a = false;
                self.starfield.provenance = Some(prov);
                self.start_audition(crate::action::AuditionCommand::Node(prov.node_id))
            }
            ProvenanceAction::KeepHereFreeze => {
                self.starfield.provenance = None;
                let node = prov.node_id;
                let can_freeze = matches!(
                    self.doc.project().graph.node(node).map(|n| &n.body),
                    Some(NodeBody::Transform(_) | NodeBody::Euclidean(_) | NodeBody::Variation(_))
                );
                if can_freeze {
                    self.run_or_banner(Action::FreezeNode { node })
                } else {
                    self.dive_lens_to(node);
                    self.empty_outcome()
                }
            }
            ProvenanceAction::KeepSharedRoot => {
                self.starfield.provenance = None;
                let target = root_id.unwrap_or(prov.node_id);
                self.dive_lens_to(target);
                self.empty_outcome()
            }
            ProvenanceAction::OpenFullLens => {
                self.starfield.provenance = None;
                self.dive_lens_to(prov.node_id);
                self.empty_outcome()
            }
        }
    }

    /// Compute the bar-aligned song step inside `stage_idx` at `local_frac` (`0.0..=1.0`).
    fn ribbon_bar_step(&self, stage_idx: usize, local_frac: f32) -> Option<(NodeId, u8, u64, u64)> {
        let tl = self.cached_timeline();
        let sp = tl.spans.get(stage_idx)?;
        let bars = sp.bars.max(1);
        let bar_idx = (local_frac.clamp(0.0, 0.999) * f32::from(bars)).floor() as u64;
        let steps_per_bar = sp.resolved.time_signature.steps_per_bar().max(1) as u64;
        let target_step = sp
            .start_step
            .saturating_add(bar_idx.saturating_mul(steps_per_bar))
            .min(sp.end_step().saturating_sub(1).max(sp.start_step));
        Some((sp.section_id, sp.pass, sp.start_step, target_step))
    }

    /// Click unrolled pass `stage_idx` in the Arrangement Ribbon to cue/seek bar-accurately
    /// and switch an already-open `ConductorOrbit` to that Section in-place.
    pub fn pointer_click_ribbon_stage(&mut self, stage_idx: usize, local_frac: f32) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        let Some((section_id, pass, start_step, target_step)) =
            self.ribbon_bar_step(stage_idx, local_frac)
        else {
            return self.empty_outcome();
        };
        self.nav.active_section = section_id;
        // If ConductorOrbit is currently open, switch it in-place to the clicked Section!
        if self
            .starfield
            .active_lens()
            .is_some_and(|f| f.lens_kind == crate::lens::LensKind::ConductorOrbit)
        {
            if let Some(top) = self.starfield.lens_stack.last_mut() {
                top.node_id = section_id;
            }
            self.starfield.promote_center(section_id);
            self.lens.orbit_selected_part = 0;
        }
        let clicked_playing_span = self.transport.playing
            && self
                .cached_timeline()
                .span_at_step(self.transport.step)
                .is_some_and(|cur| cur.index == stage_idx);
        if self.transport.playing && !clicked_playing_span && target_step == start_step {
            self.run_or_banner(Action::CueSection {
                section: Some(section_id),
                pass: Some(pass),
            })
        } else {
            self.run_or_banner(Action::SeekStep { step: target_step })
        }
    }

    /// Drag-scrub bar-accurately across Arrangement Ribbon spans.
    pub fn pointer_scrub_ribbon_stage(&mut self, stage_idx: usize, local_frac: f32) -> AppOutcome {
        let Some((section_id, _, _, target_step)) = self.ribbon_bar_step(stage_idx, local_frac)
        else {
            return self.empty_outcome();
        };
        if self.transport.step == target_step && self.nav.active_section == section_id {
            return self.empty_outcome();
        }
        self.nav.active_section = section_id;
        self.run_or_banner(Action::SeekStep { step: target_step })
    }

    /// Double-click unrolled pass `stage_idx` in the Arrangement Ribbon to dive directly into
    /// (or switch in-place to) that Section's `ConductorOrbit` Lens.
    pub fn pointer_dblclick_ribbon_stage(&mut self, stage_idx: usize) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        let Some((section_id, _, _, _)) = self.ribbon_bar_step(stage_idx, 0.0) else {
            return self.empty_outcome();
        };
        self.nav.active_section = section_id;
        if self
            .starfield
            .active_lens()
            .is_some_and(|f| f.lens_kind == crate::lens::LensKind::ConductorOrbit)
        {
            if let Some(top) = self.starfield.lens_stack.last_mut() {
                top.node_id = section_id;
            }
            self.starfield.promote_center(section_id);
            self.lens.orbit_selected_part = 0;
        } else {
            self.dive_lens_to(section_id);
        }
        self.empty_outcome()
    }

    /// `Alt+Click` unrolled pass `stage_idx` in the Arrangement Ribbon to toggle Vamp locked
    /// cleanly onto that exact pass.
    pub fn pointer_alt_click_ribbon_stage(&mut self, stage_idx: usize) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        let Some((section_id, pass, start_step, _)) = self.ribbon_bar_step(stage_idx, 0.0) else {
            return self.empty_outcome();
        };
        let already_on_span = self
            .cached_timeline()
            .span_at_step(self.transport.step)
            .is_some_and(|cur| cur.index == stage_idx);
        self.nav.active_section = section_id;
        if self.transport.vamp && already_on_span {
            let out = self.run_or_banner(Action::SetVamp { enabled: false });
            self.set_status_toast("Vamp: OFF", DEFAULT_TOAST_TTL_SECS);
            out
        } else {
            let mut out = self.run_or_banner(Action::SeekStep { step: start_step });
            out.merge(self.run_or_banner(Action::SetVamp { enabled: true }));
            let name = self
                .project()
                .graph
                .node(section_id)
                .map_or("Section", |n| n.name.as_str());
            self.set_status_toast(
                format!("Vamp Locked: § {name} (Pass {pass})"),
                DEFAULT_TOAST_TTL_SECS,
            );
            out
        }
    }

    /// Click the `− <Group>` fold chip on an unfolded translucent Group halo in the Starfield.
    /// Session-local peeks unpeek cleanly without dirtying the document; persisted unfolded groups
    /// fold through undoable `Action::ToggleGroupFold`.
    pub fn pointer_toggle_group_fold(&mut self, gid: GroupId) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        let is_persisted_folded = self
            .doc
            .project()
            .graph
            .group(gid)
            .is_some_and(|g| g.folded);
        if is_persisted_folded && self.starfield.ephemeral_unfolded_groups.contains(&gid) {
            self.starfield.unpeek_group(gid);
            self.set_focus(ClusterEndpoint::FoldedGroup(gid));
            self.empty_outcome()
        } else {
            self.toggle_group_fold_and_step_out(gid)
        }
    }

    /// Click a top Chrome Bar slot ([`ChromeSlot`]).
    pub fn pointer_click_chrome(&mut self, slot: ChromeSlot) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        self.lens.active_radial_target = None;
        match slot {
            ChromeSlot::Mode => {
                if self.starfield.mode == WorkspaceMode::Lens {
                    self.pop_lens();
                } else {
                    self.dive_active_lens();
                }
                self.empty_outcome()
            }
            ChromeSlot::PlayStop => {
                if self.audition.is_active() {
                    self.stop_audition()
                } else {
                    let next = !self.transport.playing;
                    self.run_or_banner(Action::SetPlay { playing: next })
                }
            }
            ChromeSlot::Tempo | ChromeSlot::Title => {
                self.open_sheet_request(SheetRequest::SongProperties);
                self.empty_outcome()
            }
            ChromeSlot::KeyScale => {
                let rad = menus::build_section_key_subring(
                    self.doc.project(),
                    self.nav.active_section,
                    RadialAnchor::Drawer,
                );
                self.modals.open_radial(rad);
                self.empty_outcome()
            }
            ChromeSlot::Section => {
                let rad = crate::radial::global_menus::build_cue_radial(
                    self.doc.project(),
                    RadialAnchor::Drawer,
                );
                self.modals.open_radial(rad);
                self.empty_outcome()
            }
            ChromeSlot::Vamp => self.run_or_banner(Action::SetVamp {
                enabled: !self.transport.vamp,
            }),
            ChromeSlot::Follow => self.run_or_banner(Action::SetFollow {
                enabled: !self.transport.follow,
            }),
            ChromeSlot::AudioHealth => {
                self.open_sheet_request(SheetRequest::Devices);
                self.empty_outcome()
            }
            ChromeSlot::ClearClips => self.run_or_banner(Action::ClearClips),
            ChromeSlot::ZoomFit => {
                self.pop_all_lenses_to_map();
                let timeline = self.cached_timeline();
                let layout = solve_starfield_with_timeline(
                    self.doc.project(),
                    self.nav.active_section,
                    &self.starfield,
                    &timeline,
                );
                self.starfield
                    .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
                self.empty_outcome()
            }
            ChromeSlot::Zoom1x => {
                self.pop_all_lenses_to_map();
                let layout = crate::starfield::solve_starfield(
                    self.project(),
                    self.nav.active_section,
                    &self.starfield,
                );
                self.starfield.zoom_one_to_one(&layout);
                self.empty_outcome()
            }
            ChromeSlot::Ribbon => {
                self.starfield.toggle_ribbon();
                self.empty_outcome()
            }
            ChromeSlot::MixFocus => crate::commands::execute_ui_command(
                self,
                crate::commands::UiCommand::ToggleMixFocus,
            ),
            ChromeSlot::Breadcrumb => {
                self.pop_lens();
                self.empty_outcome()
            }
        }
    }

    /// Drag-connect an output port on `from_node` onto `to_node` using cycle-safe `plan_cord_plug`
    /// (`infer_best_connection`).
    pub fn pointer_connect_ports(&mut self, from_node: NodeId, to_node: NodeId) -> AppOutcome {
        self.clear_status_toast();
        self.starfield.clear_moon_focus();
        if from_node == to_node {
            self.set_status_toast("Cannot patch a node into itself", DEFAULT_TOAST_TTL_SECS);
            return self.empty_outcome();
        }
        if matches!(
            self.doc.project().graph.node(from_node).map(|n| &n.body),
            Some(NodeBody::Bus(b)) if b.role == BusRole::Master
        ) {
            self.set_status_toast(
                "Master Out is a terminal sink and cannot source wires",
                DEFAULT_TOAST_TTL_SECS,
            );
            return self.empty_outcome();
        }
        match plan_cord_plug(
            self.doc.project(),
            (from_node, OutPort::Out),
            ClusterEndpoint::Node(to_node),
            self.nav.last_sculpted_param,
        ) {
            Ok(actions) => self.run_or_banner(Action::Transaction { actions }),
            Err(e) => {
                self.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
                self.empty_outcome()
            }
        }
    }

    /// Dispatch a typed pointer/trackpad operation inside the active Full-Stage Graphic Lens.
    pub fn pointer_lens_action(&mut self, op: LensPointerOp) -> AppOutcome {
        self.starfield.clear_moon_focus();
        let Some(frame) = self.starfield.active_lens().copied() else {
            return self.empty_outcome();
        };
        let node_id = frame.node_id;

        match op {
            LensPointerOp::ClickHandle {
                handle,
                double_click,
            } => self.handle_lens_pointer_click(node_id, handle, double_click),
            LensPointerOp::SoundstageOrbDrag {
                strip_index,
                pan_norm,
                gain_norm,
            } => {
                let Some(target_bus) = self.resolve_soundstage_bus_target(node_id, strip_index)
                else {
                    return self.empty_outcome();
                };
                let mut out = self.run_or_banner(Action::SetParam {
                    target: ParamTarget::node(target_bus, BUS_PARAM_PAN),
                    value: ParamValueInput::Norm(pan_norm.clamp(0.0, 1.0)),
                });
                out.merge(self.run_or_banner(Action::SetParam {
                    target: ParamTarget::node(target_bus, BUS_PARAM_GAIN),
                    value: ParamValueInput::Norm(gain_norm.clamp(0.0, 1.0)),
                }));
                out
            }
            LensPointerOp::SoundstageWidthWheel {
                strip_index,
                delta_steps,
            } => {
                let Some(target_bus) = self.resolve_soundstage_bus_target(node_id, strip_index)
                else {
                    return self.empty_outcome();
                };
                let target = ParamTarget::node(target_bus, BUS_PARAM_WIDTH);
                if let Some(action) =
                    nudge_param_action(self.doc.project(), target, delta_steps, false)
                {
                    return self.run_or_banner(action);
                }
                self.empty_outcome()
            }
            LensPointerOp::BusFaderDrag { handle, norm } => {
                let clamped = norm.clamp(0.0, 1.0);
                let Some(param_target) = self.resolve_bus_fader_target(node_id, handle) else {
                    return self.empty_outcome();
                };
                self.run_or_banner(Action::SetParam {
                    target: param_target,
                    value: ParamValueInput::Norm(clamped),
                })
            }
            LensPointerOp::Dsp2dDrag {
                handle_index,
                x_norm,
                y_norm,
            } => {
                let Some((x_pid, y_pid)) = self.resolve_dsp_2d_params(node_id, handle_index) else {
                    return self.empty_outcome();
                };
                if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Eq(_))
                ) {
                    if let Some(sel) = eq_handle_primary_param_index(handle_index) {
                        self.lens.selected_param = sel;
                    }
                }
                let mut out = self.empty_outcome();
                if let Some(pid) = x_pid {
                    out.merge(self.run_or_banner(Action::SetParam {
                        target: ParamTarget::node(node_id, pid),
                        value: ParamValueInput::Norm(x_norm.clamp(0.0, 1.0)),
                    }));
                }
                if let Some(pid) = y_pid {
                    out.merge(self.run_or_banner(Action::SetParam {
                        target: ParamTarget::node(node_id, pid),
                        value: ParamValueInput::Norm(y_norm.clamp(0.0, 1.0)),
                    }));
                }
                out
            }
            LensPointerOp::CurveBreakpointDrag {
                point_index,
                step_norm,
                value_norm,
            } => {
                let Some(NodeBody::Curve(c)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                else {
                    return self.empty_outcome();
                };
                if point_index >= c.points.len() {
                    return self.empty_outcome();
                }
                let (vmin, vmax) = c.domain.value_bounds();
                let max_step = f32::from(c.length_steps.max(1));
                let step_pos = step_norm.clamp(0.0, 1.0) * max_step;
                let value = vmin + value_norm.clamp(0.0, 1.0) * (vmax - vmin);
                self.run_or_banner(Action::MoveCurvePoint {
                    node: node_id,
                    index: point_index,
                    step_pos,
                    value,
                })
            }
            LensPointerOp::SamplerMarkerDrag {
                slice_index,
                is_end,
                is_loop,
                frame,
            } => {
                let snapped_frame = if self.lens.zero_snap {
                    if let Some(buf) = self.doc.sample_buffer(node_id) {
                        let radius = ((buf.sample_rate as usize) / 100).max(64);
                        snap_to_zero_crossing(
                            &buf.left,
                            buf.right.as_deref(),
                            frame.min(buf.frames),
                            0,
                            buf.frames.saturating_sub(1),
                            radius,
                        )
                    } else {
                        frame
                    }
                } else {
                    frame
                };
                if let Some(idx) = slice_index {
                    return self.run_or_banner(Action::MoveSamplerSlice {
                        node: node_id,
                        index: idx,
                        frame: snapped_frame,
                    });
                }
                let Some(NodeBody::Sampler(sm)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| &n.body)
                    .cloned()
                else {
                    return self.empty_outcome();
                };
                let (mut sample_start, mut sample_end, mut loop_start, mut loop_end) =
                    (sm.sample_start, sm.sample_end, sm.loop_start, sm.loop_end);
                if is_loop {
                    if is_end {
                        loop_end = snapped_frame.max(loop_start.saturating_add(1));
                    } else {
                        loop_start = snapped_frame;
                        if loop_end <= loop_start {
                            loop_end = loop_start.saturating_add(1);
                        }
                    }
                } else if is_end {
                    sample_end = snapped_frame.max(sample_start.saturating_add(1));
                } else {
                    sample_start = snapped_frame;
                    if sample_end > 0 && sample_end <= sample_start {
                        sample_end = sample_start.saturating_add(1);
                    }
                }
                self.run_or_banner(Action::SetSamplerRegion {
                    node: node_id,
                    sample_start,
                    sample_end,
                    loop_mode: sm.loop_mode,
                    loop_start,
                    loop_end,
                    loop_xfade_ms: sm.loop_xfade_ms,
                })
            }
            LensPointerOp::SamplerViewportWheel {
                zoom_delta,
                pan_delta,
            } => {
                if zoom_delta > 0 {
                    self.lens.waveform_zoom_power =
                        (self.lens.waveform_zoom_power + 1).min(WAVEFORM_MAX_ZOOM_POWER);
                } else if zoom_delta < 0 {
                    self.lens.waveform_zoom_power = self.lens.waveform_zoom_power.saturating_sub(1);
                    if self.lens.waveform_zoom_power == 0 {
                        self.lens.waveform_pan = 0.0;
                    }
                }
                if pan_delta.abs() > 0.0 {
                    self.lens.pan_waveform(pan_delta);
                }
                self.empty_outcome()
            }
            LensPointerOp::PhraseNoteDrag {
                span_index,
                start_tick,
                dur_tick,
                midi_pitch,
                velocity,
            } => {
                let scale = self
                    .doc
                    .project()
                    .resolve_section(self.nav.active_section)
                    .map(|r| r.scale)
                    .unwrap_or_else(|_| self.doc.project().meta.scale.clone());
                let time_sig = self
                    .doc
                    .project()
                    .resolve_section(self.nav.active_section)
                    .map_or(self.doc.project().meta.time_signature, |r| r.time_signature);
                let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                else {
                    return self.empty_outcome();
                };
                if span_index >= ns.events.len() {
                    return self.empty_outcome();
                }
                let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
                let mut events = ns.events.clone();
                let step_key = events[span_index].step_index();

                if let Some(st) = start_tick {
                    let clamped_st = st.min(total_ticks.saturating_sub(MIN_DUR_TICKS));
                    events[span_index].start_tick = clamped_st;
                    self.lens.phrase_cursor_tick = clamped_st;
                }
                if let Some(dt) = dur_tick {
                    let max_rem = total_ticks
                        .saturating_sub(events[span_index].start_tick)
                        .max(MIN_DUR_TICKS);
                    events[span_index].dur_tick =
                        dt.clamp(MIN_DUR_TICKS, max_rem.min(MAX_DUR_TICKS));
                }
                if let Some(mp) = midi_pitch {
                    let cur_pitches = expand_note_span_midi_pitches(&events[span_index], &scale);
                    let base = cur_pitches.first().copied().unwrap_or(mp);
                    let delta = i16::from(mp) - i16::from(base);
                    let mut shifted: Vec<u8> = cur_pitches
                        .into_iter()
                        .map(|m| (i16::from(m) + delta).clamp(0, 127) as u8)
                        .collect();
                    if shifted.is_empty() {
                        shifted.push(mp.min(127));
                    }
                    shifted.sort_unstable();
                    shifted.dedup();
                    events[span_index].notes = shifted.into_iter().map(PitchSpec::Midi).collect();
                    self.lens.phrase_cursor_midi = mp.min(127);
                }
                if let Some(vel) = velocity {
                    events[span_index].velocity = vel.clamp(0.05, 1.0);
                }

                self.run_or_banner(Action::SetNotesEvents {
                    node: node_id,
                    events,
                    coalesce_step: Some(step_key),
                })
            }
            LensPointerOp::PhraseToggleAt { tick, midi_pitch } => {
                let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                else {
                    return self.empty_outcome();
                };
                let scale = self
                    .doc
                    .project()
                    .resolve_section(self.nav.active_section)
                    .map(|r| r.scale)
                    .unwrap_or_else(|_| self.doc.project().meta.scale.clone());
                let stride = self.lens.phrase_grid_ticks.max(MIN_DUR_TICKS);
                let quantized = (tick / stride) * stride;
                let target_midi = midi_pitch.min(127);
                self.lens.phrase_cursor_tick = quantized;
                self.lens.phrase_cursor_midi = target_midi;
                let mut events = ns.events.clone();
                if let Some(idx) = events.iter().position(|ev| {
                    ev.start_tick <= tick
                        && tick < ev.start_tick.saturating_add(ev.dur_tick)
                        && expand_note_span_midi_pitches(ev, &scale).contains(&target_midi)
                }) {
                    events.remove(idx);
                } else {
                    events.push(cadence_core::graph::NoteSpan::new(
                        quantized,
                        stride,
                        PitchSpec::Midi(target_midi),
                    ));
                }
                self.run_or_banner(Action::SetNotesEvents {
                    node: node_id,
                    events,
                    coalesce_step: None,
                })
            }
            LensPointerOp::OrbitArcDrag {
                part_index,
                is_end,
                step,
            } => {
                let orbit = resolve_section_orbit_parts(self.doc.project(), node_id);
                let Some(&part_id) = orbit.orbit_part_ids.get(part_index) else {
                    return self.empty_outcome();
                };
                self.lens.orbit_selected_part = part_index;
                let sec_steps = self
                    .doc
                    .project()
                    .resolve_section(node_id)
                    .map(|r| {
                        r.bars
                            .max(1)
                            .saturating_mul(r.time_signature.steps_per_bar().max(1) as u16)
                    })
                    .unwrap_or(16)
                    .max(1);
                let mut spec = crate::lens::effective_section_activation(
                    self.doc.project(),
                    node_id,
                    part_id,
                    None,
                );
                spec.suppress = false;
                let (cur_s, cur_e) = spec.window.unwrap_or((0, sec_steps));
                let (next_s, next_e) = if is_end {
                    let ne = step.clamp(cur_s.saturating_add(1), sec_steps);
                    (cur_s, ne)
                } else {
                    let ns = step.min(cur_e.saturating_sub(1));
                    (ns, cur_e)
                };
                spec.window = if next_s == 0 && next_e >= sec_steps {
                    None
                } else {
                    Some((next_s, next_e))
                };
                self.run_or_banner(Action::SetSectionActivation {
                    section: node_id,
                    target: part_id,
                    pass: None,
                    activation: Some(spec),
                })
            }
        }
    }

    fn resolve_soundstage_bus_target(
        &self,
        lens_node_id: NodeId,
        strip_index: Option<usize>,
    ) -> Option<NodeId> {
        let NodeBody::Bus(bus) = &self.doc.project().graph.node(lens_node_id)?.body else {
            return None;
        };
        if bus.role == BusRole::Master {
            let buses = collect_master_console_buses(self.doc.project(), lens_node_id);
            match strip_index {
                Some(idx) => buses.get(idx).copied().or(Some(lens_node_id)),
                None => Some(lens_node_id),
            }
        } else {
            Some(lens_node_id)
        }
    }

    fn resolve_bus_fader_target(
        &self,
        lens_node_id: NodeId,
        handle: LensHandle,
    ) -> Option<ParamTarget> {
        let node = self.doc.project().graph.node(lens_node_id)?;
        match &node.body {
            NodeBody::Macro(_) if matches!(handle, LensHandle::Fader(_)) => {
                Some(ParamTarget::node(lens_node_id, MacroSpec::PARAM_VALUE))
            }
            NodeBody::Bus(bus) if bus.role == BusRole::Master => match handle {
                LensHandle::BusCore => Some(ParamTarget::node(lens_node_id, BUS_PARAM_GAIN)),
                LensHandle::Fader(idx) | LensHandle::BusStrip(idx) => {
                    let buses = collect_master_console_buses(self.doc.project(), lens_node_id);
                    let target_bus = buses.get(idx).copied().unwrap_or(lens_node_id);
                    Some(ParamTarget::node(target_bus, BUS_PARAM_GAIN))
                }
                _ => None,
            },
            NodeBody::Bus(_) => match handle {
                LensHandle::Fader(_) | LensHandle::BusCore => {
                    Some(ParamTarget::node(lens_node_id, BUS_PARAM_GAIN))
                }
                LensHandle::BusFeeder(idx) => {
                    let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
                    targets
                        .into_iter()
                        .filter_map(|t| match t {
                            BusMixTarget::Feeder { wire_id, .. } => Some(wire_id),
                            _ => None,
                        })
                        .nth(idx)
                        .map(|wid| ParamTarget::wire(wid, WIRE_PARAM_AMOUNT))
                }
                LensHandle::SendBar(idx) => {
                    let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
                    targets
                        .into_iter()
                        .filter_map(|t| match t {
                            BusMixTarget::AuxSend { wire_id, .. } => Some(wire_id),
                            _ => None,
                        })
                        .nth(idx)
                        .map(|wid| ParamTarget::wire(wid, WIRE_PARAM_AMOUNT))
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn resolve_dsp_2d_params(
        &self,
        node_id: NodeId,
        handle_index: usize,
    ) -> Option<(Option<ParamId>, Option<ParamId>)> {
        let body = &self.doc.project().graph.node(node_id)?.body;
        let specs = body.param_specs();
        let plot_kind = match body {
            NodeBody::Filter(_) => DspPlotKind::Filter,
            NodeBody::Eq(_) => DspPlotKind::Eq,
            NodeBody::Drive(_) => DspPlotKind::Drive,
            NodeBody::Compressor(_) => DspPlotKind::Compressor,
            NodeBody::Limiter(_) => DspPlotKind::Limiter,
            NodeBody::LoFi(_) => DspPlotKind::LoFi,
            NodeBody::Delay(_) => DspPlotKind::Delay,
            NodeBody::Reverb(_) => DspPlotKind::Reverb,
            NodeBody::Chorus(_) => DspPlotKind::Chorus,
            NodeBody::Vco(_) => DspPlotKind::Vco,
            NodeBody::Resonator(_) => DspPlotKind::Resonator,
            NodeBody::Noise(_) => DspPlotKind::Noise,
            NodeBody::Env(_) => DspPlotKind::Env,
            NodeBody::Lfo(_) => DspPlotKind::Lfo,
            NodeBody::Euclidean(_) => {
                // Direct polygon 2D drag: X = Steps (ParamId(1)), Y = Pulses (ParamId(0)).
                return Some((Some(ParamId(1)), Some(ParamId(0))));
            }
            NodeBody::Transform(_) | NodeBody::Variation(_) => {
                let x_pid = specs.first().map(|s| s.id);
                let y_pid = specs.get(1).map(|s| s.id);
                return (x_pid.is_some() || y_pid.is_some()).then_some((x_pid, y_pid));
            }
            _ => {
                if specs.len() < 2 {
                    return None;
                }
                DspPlotKind::Generic
            }
        };
        let (xi, yi) = plot_kind.drag_param_indices(handle_index)?;
        let x_pid = xi.and_then(|i| specs.get(i).map(|s| s.id));
        let y_pid = yi.and_then(|i| specs.get(i).map(|s| s.id));
        if x_pid.is_none() && y_pid.is_none() {
            None
        } else {
            Some((x_pid, y_pid))
        }
    }

    fn handle_lens_pointer_click(
        &mut self,
        node_id: NodeId,
        handle: LensHandle,
        double_click: bool,
    ) -> AppOutcome {
        match handle {
            LensHandle::Close => {
                self.pop_lens();
                self.empty_outcome()
            }
            LensHandle::Sculpt => {
                let sample_frames = self.doc.sample_buffer(node_id).map(|s| s.frames);
                let lens_out = crate::lens::input::lens_sculpt_outcome(
                    &mut self.lens,
                    self.doc.project(),
                    self.nav.active_section,
                    node_id,
                    sample_frames,
                );
                router::lens_jam_exec::apply_lens_key_outcome(self, lens_out)
                    .unwrap_or_else(|| self.empty_outcome())
            }
            LensHandle::PhraseGhosts => {
                let next = !self.lens.phrase_ghosts_visible;
                self.lens.phrase_ghosts_visible = next;
                self.set_status_toast(
                    if next {
                        "Phrase ghosts: ON"
                    } else {
                        "Phrase ghosts: OFF"
                    },
                    DEFAULT_TOAST_TTL_SECS,
                );
                self.empty_outcome()
            }
            LensHandle::PhraseCompose => {
                self.lens.compose_mode = !self.lens.compose_mode;
                self.set_status_toast(
                    if self.lens.compose_mode {
                        "Phrase Bloom: COMPOSE Mode (uiopymnbr · 1-4 dur · . dot · Esc browse)"
                    } else {
                        "Phrase Bloom: Browse Mode"
                    },
                    DEFAULT_TOAST_TTL_SECS,
                );
                self.empty_outcome()
            }
            LensHandle::TupletOption(divisor_opt) => {
                let Some(divisor) = divisor_opt else {
                    self.lens.tuplet_split_prompt = false;
                    return self.empty_outcome();
                };
                let Some(NodeBody::Notes(ns)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| n.body.clone())
                else {
                    self.lens.tuplet_split_prompt = false;
                    return self.empty_outcome();
                };
                let resolved_sec = self
                    .doc
                    .project()
                    .resolve_section(self.nav.active_section)
                    .ok();
                let scale = resolved_sec
                    .as_ref()
                    .map(|r| r.scale.clone())
                    .unwrap_or_else(|| self.doc.project().meta.scale.clone());
                let time_sig = resolved_sec
                    .as_ref()
                    .map(|r| r.time_signature)
                    .unwrap_or(self.doc.project().meta.time_signature);
                let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
                let lens_out = apply_phrase_tuplet_split(
                    &mut self.lens,
                    &ns,
                    node_id,
                    &scale,
                    total_ticks,
                    divisor,
                );
                router::lens_jam_exec::apply_lens_key_outcome(self, lens_out)
                    .unwrap_or_else(|| self.empty_outcome())
            }
            LensHandle::TupletBackdrop => self.empty_outcome(),
            LensHandle::SamplerLoopMode => {
                let Some(NodeBody::Sampler(sm)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| &n.body)
                    .cloned()
                else {
                    return self.empty_outcome();
                };
                let total_frames = self
                    .doc
                    .sample_buffer(node_id)
                    .map_or(sm.sample_end, |b| b.frames);
                let next_mode = match sm.loop_mode {
                    SampleLoopMode::Off => SampleLoopMode::Forward,
                    SampleLoopMode::Forward => SampleLoopMode::PingPong,
                    SampleLoopMode::PingPong => SampleLoopMode::Off,
                };
                let fallback_end = sm.sample_end.max(total_frames);
                let loop_end = if sm.loop_end <= sm.loop_start && fallback_end > sm.loop_start {
                    fallback_end
                } else {
                    sm.loop_end
                };
                self.run_or_banner(Action::SetSamplerRegion {
                    node: node_id,
                    sample_start: sm.sample_start,
                    sample_end: sm.sample_end,
                    loop_mode: next_mode,
                    loop_start: sm.loop_start,
                    loop_end,
                    loop_xfade_ms: sm.loop_xfade_ms,
                })
            }
            LensHandle::FilterMode(index) => {
                let Some(node) = self.doc.project().graph.node(node_id) else {
                    return self.empty_outcome();
                };
                if let Some(ValueScale::Choice(choices)) =
                    node.body.param_spec(ParamId(0)).map(|s| s.scale)
                {
                    let denom = choices.len().saturating_sub(1).max(1) as f32;
                    let norm = (index as f32 / denom).clamp(0.0, 1.0);
                    return self.run_or_banner(Action::SetParam {
                        target: ParamTarget::node(node_id, ParamId(0)),
                        value: ParamValueInput::Norm(norm),
                    });
                }
                self.empty_outcome()
            }
            LensHandle::ZeroSnap => {
                self.lens.toggle_zero_snap();
                self.empty_outcome()
            }
            LensHandle::Slice(index) => {
                self.lens.selected_slice = index;
                self.empty_outcome()
            }
            LensHandle::NoteEvent(index) | LensHandle::NoteGate(index) => {
                let is_note_event = matches!(handle, LensHandle::NoteEvent(_));
                if let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                {
                    if let Some(ev) = ns.events.get(index) {
                        if double_click && is_note_event {
                            let mut events = ns.events.clone();
                            events.remove(index);
                            return self.run_or_banner(Action::SetNotesEvents {
                                node: node_id,
                                events,
                                coalesce_step: None,
                            });
                        }
                        let scale = self
                            .doc
                            .project()
                            .resolve_section(self.nav.active_section)
                            .map(|r| r.scale)
                            .unwrap_or_else(|_| self.doc.project().meta.scale.clone());
                        let pitches = expand_note_span_midi_pitches(ev, &scale);
                        self.lens.phrase_cursor_tick = ev.start_tick;
                        if let Some(&m) = pitches.first() {
                            self.lens.phrase_cursor_midi = m;
                        }
                    }
                }
                self.empty_outcome()
            }
            LensHandle::HarmonyOp(index) => {
                let op = match index {
                    0 => NeoRiemannianOp::Parallel,
                    1 => NeoRiemannianOp::Leittonwechsel,
                    _ => NeoRiemannianOp::Relative,
                };
                let scale = self
                    .doc
                    .project()
                    .resolve_section(self.nav.active_section)
                    .map(|r| r.scale)
                    .unwrap_or_else(|_| self.doc.project().meta.scale.clone());
                if let Some(NodeBody::Notes(ns)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| n.body.clone())
                {
                    if let crate::lens::LensKeyOutcome::DispatchAction(act) =
                        apply_phrase_plr_extended(
                            &ns,
                            node_id,
                            self.lens.phrase_cursor_tick,
                            &scale,
                            op,
                        )
                    {
                        return self.run_or_banner(act);
                    }
                }
                self.empty_outcome()
            }
            LensHandle::OrbitPart(index)
            | LensHandle::OrbitArcStart(index)
            | LensHandle::OrbitArcEnd(index) => {
                self.lens.orbit_selected_part = index;
                if double_click && matches!(handle, LensHandle::OrbitPart(_)) {
                    let orbit = resolve_section_orbit_parts(self.doc.project(), node_id);
                    if let Some(&part_id) = orbit.orbit_part_ids.get(index) {
                        self.dive_lens_to(part_id);
                    }
                }
                self.empty_outcome()
            }
            LensHandle::OrbitPin(_) => {
                if let Some(rad) = crate::radial::menus::build_section_pins_radial(
                    self.doc.project(),
                    node_id,
                    self.nav.last_sculpted_param,
                    crate::view::RadialAnchor::Drawer,
                ) {
                    self.lens.active_radial_target = Some(handle);
                    self.modals.open_radial(rad);
                }
                self.empty_outcome()
            }
            LensHandle::OrbitStandby(index) => {
                let orbit = resolve_section_orbit_parts(self.doc.project(), node_id);
                if let Some(&sb_id) = orbit.standby_ids.get(index) {
                    if double_click {
                        self.dive_lens_to(sb_id);
                        return self.empty_outcome();
                    }
                    let act = activate_orbit_part_action(self.doc.project(), node_id, sb_id);
                    return self.run_or_banner(act);
                }
                self.empty_outcome()
            }
            LensHandle::EuclidStep(index) => {
                if let Some(NodeBody::Euclidean(eu)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| &n.body)
                    .cloned()
                {
                    let cur_hit = eu.hit(index as i64);
                    let next_pulses = if cur_hit {
                        eu.pulses.saturating_sub(1)
                    } else {
                        (eu.pulses + 1).min(eu.steps.max(1))
                    };
                    let norm = self
                        .doc
                        .project()
                        .graph
                        .node(node_id)
                        .and_then(|n| n.body.param_spec(EuclidSpec::PARAM_PULSES))
                        .map_or_else(
                            || f32::from(next_pulses) / 64.0,
                            |spec| spec.scale.normalize(f32::from(next_pulses)),
                        );
                    return self.run_or_banner(Action::SetParam {
                        target: ParamTarget::node(node_id, EuclidSpec::PARAM_PULSES),
                        value: ParamValueInput::Norm(norm.clamp(0.0, 1.0)),
                    });
                }
                self.empty_outcome()
            }
            LensHandle::PadZone(index) => {
                self.lens.selected_zone = index;
                let zones = ordered_split_zones(self.doc.project(), node_id);
                if let Some(&wid) = zones.get(index) {
                    if let Some(dst) = self.doc.project().graph.wire(wid).map(|w| w.to.0) {
                        if double_click {
                            self.dive_lens_to(dst);
                            return self.empty_outcome();
                        }
                        return self.run_or_banner(Action::AuditionNode { node: Some(dst) });
                    }
                }
                self.empty_outcome()
            }
            LensHandle::MacroTarget(index) => {
                self.lens.selected_send = index;
                if double_click {
                    let targets: Vec<NodeId> = self
                        .doc
                        .project()
                        .graph
                        .wires()
                        .values()
                        .filter_map(|w| (w.from.0 == node_id).then_some(w.to.0))
                        .collect();
                    if let Some(&dst) = targets.get(index) {
                        self.dive_lens_to(dst);
                    }
                }
                self.empty_outcome()
            }
            LensHandle::Fader(index) => {
                match self.doc.project().graph.node(node_id).map(|n| &n.body) {
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master => {
                        let slots = collect_master_mix_targets(self.doc.project(), node_id);
                        if let Some(pos) = slots.iter().position(|s| match s {
                            MasterMixTarget::UpstreamBus { strip_index, .. }
                            | MasterMixTarget::MasterSelf { strip_index, .. } => {
                                *strip_index == index
                            }
                            _ => false,
                        }) {
                            self.lens.selected_send = pos;
                            if double_click {
                                if let MasterMixTarget::UpstreamBus { bus_id, .. } = slots[pos] {
                                    self.dive_lens_to(bus_id);
                                }
                            }
                        }
                    }
                    Some(NodeBody::Bus(_)) => {
                        let slots = collect_bus_mix_targets(self.doc.project(), node_id);
                        if let Some(pos) = slots
                            .iter()
                            .position(|s| matches!(s, BusMixTarget::BusSelf(_)))
                        {
                            self.lens.selected_send = pos;
                        }
                    }
                    _ => {}
                }
                self.empty_outcome()
            }
            LensHandle::BusCore => {
                match self.doc.project().graph.node(node_id).map(|n| &n.body) {
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master => {
                        let slots = collect_master_mix_targets(self.doc.project(), node_id);
                        if let Some(pos) = slots
                            .iter()
                            .position(|s| matches!(s, MasterMixTarget::MasterSelf { .. }))
                        {
                            self.lens.selected_send = pos;
                        }
                    }
                    Some(NodeBody::Bus(_)) => {
                        let slots = collect_bus_mix_targets(self.doc.project(), node_id);
                        if let Some(pos) = slots
                            .iter()
                            .position(|s| matches!(s, BusMixTarget::BusSelf(_)))
                        {
                            self.lens.selected_send = pos;
                        }
                    }
                    _ => {}
                }
                self.empty_outcome()
            }
            LensHandle::BusStrip(index) => {
                let slots = collect_master_mix_targets(self.doc.project(), node_id);
                if let Some(slot_pos) = slots.iter().position(|s| match s {
                    MasterMixTarget::UpstreamBus { strip_index, .. }
                    | MasterMixTarget::MasterSelf { strip_index, .. } => *strip_index == index,
                    _ => false,
                }) {
                    self.lens.selected_send = slot_pos;
                    if double_click {
                        if let MasterMixTarget::UpstreamBus { bus_id, .. } = slots[slot_pos] {
                            self.dive_lens_to(bus_id);
                        }
                    }
                }
                self.empty_outcome()
            }
            LensHandle::BusFeeder(index) => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                let mut f_ord = 0usize;
                for (slot_idx, t) in targets.into_iter().enumerate() {
                    if let BusMixTarget::Feeder { source_node, .. } = t {
                        if f_ord == index {
                            self.lens.selected_send = slot_idx;
                            if double_click {
                                self.dive_lens_to(source_node);
                            }
                            break;
                        }
                        f_ord += 1;
                    }
                }
                self.empty_outcome()
            }
            LensHandle::SendBar(index) => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                let mut s_ord = 0usize;
                for (slot_idx, t) in targets.into_iter().enumerate() {
                    if let BusMixTarget::AuxSend { target_node, .. } = t {
                        if s_ord == index {
                            self.lens.selected_send = slot_idx;
                            if double_click {
                                self.dive_lens_to(target_node);
                            }
                            break;
                        }
                        s_ord += 1;
                    }
                }
                self.empty_outcome()
            }
            LensHandle::BusInsert { strip, insert } => {
                if let Some(ins_id) = self.resolve_bus_insert_handle(node_id, strip, insert) {
                    if double_click {
                        self.dive_lens_to(ins_id);
                    }
                }
                self.empty_outcome()
            }
            LensHandle::BusDestination => {
                if let Some(dest_bus) = resolve_bus_destination_node(self.doc.project(), node_id) {
                    if dest_bus != node_id {
                        self.dive_lens_to(dest_bus);
                    }
                }
                self.empty_outcome()
            }
            LensHandle::Point2d(index) | LensHandle::CurvePointPill(index) => {
                match self.doc.project().graph.node(node_id).map(|n| &n.body) {
                    Some(NodeBody::Curve(_)) => {
                        self.lens.selected_breakpoint = index;
                    }
                    Some(NodeBody::Eq(_)) => {
                        if let Some(sel) = eq_handle_primary_param_index(index) {
                            self.lens.selected_param = sel;
                        }
                    }
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master => {
                        let buses = collect_master_console_buses(self.doc.project(), node_id);
                        if let Some(&bid) = buses.get(index) {
                            if double_click && bid != node_id {
                                self.dive_lens_to(bid);
                            } else {
                                let slots = collect_master_mix_targets(self.doc.project(), node_id);
                                if let Some(pos) = slots.iter().position(|s| match s {
                                    MasterMixTarget::UpstreamBus { strip_index, .. }
                                    | MasterMixTarget::MasterSelf { strip_index, .. } => {
                                        *strip_index == index
                                    }
                                    _ => false,
                                }) {
                                    self.lens.selected_send = pos;
                                }
                            }
                        }
                    }
                    _ => {}
                }
                self.empty_outcome()
            }
            LensHandle::LoopRegion | LensHandle::CornerMoon(_) => self.empty_outcome(),
        }
    }

    fn resolve_bus_insert_handle(
        &mut self,
        lens_node_id: NodeId,
        strip: Option<usize>,
        insert: usize,
    ) -> Option<NodeId> {
        let NodeBody::Bus(bus) = &self.doc.project().graph.node(lens_node_id)?.body else {
            return None;
        };
        if bus.role == BusRole::Master {
            let slots = collect_master_mix_targets(self.doc.project(), lens_node_id);
            if let Some(strip_idx) = strip {
                if let Some((pos, slot)) = slots.iter().enumerate().find(|(_, s)| {
                    matches!(
                        s,
                        MasterMixTarget::InlineInsert {
                            strip_index,
                            insert_index,
                            ..
                        } if *strip_index == strip_idx && *insert_index == insert
                    )
                }) {
                    self.lens.selected_send = pos;
                    if let MasterMixTarget::InlineInsert { insert_id, .. } = *slot {
                        return Some(insert_id);
                    }
                }
            }
            let own =
                collect_bus_inline_insert_ids(self.doc.project(), lens_node_id, BusRole::Master);
            own.get(insert).copied()
        } else {
            let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
            for (pos, t) in targets.into_iter().enumerate() {
                if let BusMixTarget::InlineInsert {
                    insert_id,
                    index: ii,
                } = t
                {
                    if ii == insert {
                        self.lens.selected_send = pos;
                        return Some(insert_id);
                    }
                }
            }
            None
        }
    }

    fn open_lens_handle_radial(&mut self, handle: LensHandle) {
        let Some(frame) = self.starfield.active_lens().copied() else {
            return;
        };
        let node_id = frame.node_id;
        let anchor = RadialAnchor::Drawer;
        self.lens.active_radial_target = Some(handle);

        match handle {
            LensHandle::BusStrip(index) => {
                let buses = collect_master_console_buses(self.doc.project(), node_id);
                if let Some(&bid) = buses.get(index) {
                    if bid == node_id {
                        self.modals.open_radial(lens_menus::build_master_mix_radial(
                            self.doc.project(),
                            bid,
                            anchor,
                        ));
                    } else {
                        self.modals.open_radial(lens_menus::build_bus_mix_radial(
                            self.doc.project(),
                            bid,
                            true,
                            anchor,
                        ));
                    }
                }
            }
            LensHandle::BusCore | LensHandle::Fader(_) => {
                if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master
                ) {
                    if let LensHandle::Fader(index) = handle {
                        let buses = collect_master_console_buses(self.doc.project(), node_id);
                        if let Some(&bid) = buses.get(index) {
                            if bid != node_id {
                                self.modals.open_radial(lens_menus::build_bus_mix_radial(
                                    self.doc.project(),
                                    bid,
                                    true,
                                    anchor,
                                ));
                                return;
                            }
                        }
                    }
                    self.modals.open_radial(lens_menus::build_master_mix_radial(
                        self.doc.project(),
                        node_id,
                        anchor,
                    ));
                } else if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(_))
                ) {
                    self.modals.open_radial(lens_menus::build_bus_mix_radial(
                        self.doc.project(),
                        node_id,
                        false,
                        anchor,
                    ));
                } else if let Some(rad) = menus::build_node_sculpt_radial(
                    self.doc.project(),
                    node_id,
                    anchor,
                    self.nav.last_sculpted_param,
                ) {
                    self.modals.open_radial(rad);
                }
            }
            LensHandle::BusFeeder(index) => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                if let Some((wid, src)) = targets
                    .into_iter()
                    .filter_map(|t| match t {
                        BusMixTarget::Feeder {
                            wire_id,
                            source_node,
                        } => Some((wire_id, source_node)),
                        _ => None,
                    })
                    .nth(index)
                {
                    self.modals.open_radial(lens_menus::build_bus_feeder_radial(
                        self.doc.project(),
                        wid,
                        src,
                        anchor,
                    ));
                }
            }
            LensHandle::BusInsert { strip, insert } => {
                if let Some(ins_id) = self.resolve_bus_insert_handle(node_id, strip, insert) {
                    if let Some(rad) =
                        lens_menus::build_inline_insert_radial(self.doc.project(), ins_id, anchor)
                    {
                        self.modals.open_radial(rad);
                    }
                }
            }
            LensHandle::SendBar(index) => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                if let Some((wid, dst)) = targets
                    .into_iter()
                    .filter_map(|t| match t {
                        BusMixTarget::AuxSend {
                            wire_id,
                            target_node,
                        } => Some((wire_id, target_node)),
                        _ => None,
                    })
                    .nth(index)
                {
                    let is_pre = self
                        .doc
                        .project()
                        .graph
                        .wire(wid)
                        .is_some_and(|w| w.pre_fader);
                    self.modals.open_radial(lens_menus::build_aux_send_radial(
                        self.doc.project(),
                        node_id,
                        wid,
                        dst,
                        is_pre,
                        anchor,
                    ));
                }
            }
            LensHandle::NoteEvent(index) | LensHandle::NoteGate(index) => {
                if let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                {
                    if let Some(ev) = ns.events.get(index) {
                        self.modals
                            .open_radial(element_menus::build_note_sculpt_radial_at_tick(
                                node_id,
                                ev.start_tick,
                                ev.step_index(),
                                ev.primary_pitch(),
                                anchor,
                            ));
                    }
                }
            }
            LensHandle::OrbitPart(index)
            | LensHandle::OrbitArcStart(index)
            | LensHandle::OrbitArcEnd(index) => {
                let orbit = resolve_section_orbit_parts(self.doc.project(), node_id);
                if let Some(&part_id) = orbit.orbit_part_ids.get(index) {
                    self.modals.open_radial(lens_menus::build_orbit_ring_radial(
                        self.doc.project(),
                        node_id,
                        part_id,
                        anchor,
                    ));
                }
            }
            LensHandle::OrbitPin(_) => {
                if let Some(rad) = crate::radial::menus::build_section_pins_radial(
                    self.doc.project(),
                    node_id,
                    self.nav.last_sculpted_param,
                    anchor,
                ) {
                    self.modals.open_radial(rad);
                }
            }
            LensHandle::OrbitStandby(_) => {
                self.modals
                    .open_radial(lens_menus::build_orbit_activate_radial(
                        self.doc.project(),
                        node_id,
                        anchor,
                    ));
            }
            LensHandle::Slice(_)
            | LensHandle::LoopRegion
            | LensHandle::SamplerLoopMode
            | LensHandle::ZeroSnap => {
                let total_frames = self.doc.sample_buffer(node_id).map_or(48_000, |s| s.frames);
                let slice_idx = match handle {
                    LensHandle::Slice(idx) => Some(idx),
                    _ => None,
                };
                if let Some(rad) = element_menus::build_slice_radial(
                    self.doc.project(),
                    node_id,
                    slice_idx,
                    total_frames,
                    anchor,
                ) {
                    self.modals.open_radial(rad);
                }
            }
            LensHandle::PadZone(index) => {
                let zones = ordered_split_zones(self.doc.project(), node_id);
                if let Some(&wid) = zones.get(index) {
                    if let Some(mut rad) = topology_menus::build_wire_sculpt_radial(
                        self.doc.project(),
                        wid,
                        [0.0, 0.0],
                    ) {
                        rad.anchor = anchor;
                        self.modals.open_radial(rad);
                    }
                }
            }
            LensHandle::Point2d(index) | LensHandle::CurvePointPill(index) => {
                if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Curve(_))
                ) {
                    if let Some(rad) = element_menus::build_curve_point_radial(
                        self.doc.project(),
                        node_id,
                        index,
                        anchor,
                    ) {
                        self.modals.open_radial(rad);
                    }
                } else if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master
                ) {
                    let buses = collect_master_console_buses(self.doc.project(), node_id);
                    if let Some(&bid) = buses.get(index) {
                        if bid == node_id {
                            self.modals.open_radial(lens_menus::build_master_mix_radial(
                                self.doc.project(),
                                bid,
                                anchor,
                            ));
                        } else {
                            self.modals.open_radial(lens_menus::build_bus_mix_radial(
                                self.doc.project(),
                                bid,
                                true,
                                anchor,
                            ));
                        }
                    }
                } else if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(_))
                ) {
                    self.modals.open_radial(lens_menus::build_bus_mix_radial(
                        self.doc.project(),
                        node_id,
                        false,
                        anchor,
                    ));
                } else {
                    let param_hint = if matches!(
                        self.doc.project().graph.node(node_id).map(|n| &n.body),
                        Some(NodeBody::Eq(_))
                    ) {
                        eq_handle_primary_param_index(index)
                            .map(|pi| (node_id, ParamId(pi as u16)))
                            .or(self.nav.last_sculpted_param)
                    } else {
                        self.nav.last_sculpted_param
                    };
                    if let Some(rad) = menus::build_node_sculpt_radial(
                        self.doc.project(),
                        node_id,
                        anchor,
                        param_hint,
                    ) {
                        self.modals.open_radial(rad);
                    }
                }
            }
            _ => {
                if let Some(rad) = menus::build_node_sculpt_radial(
                    self.doc.project(),
                    node_id,
                    anchor,
                    self.nav.last_sculpted_param,
                ) {
                    self.modals.open_radial(rad);
                }
            }
        }
    }
}

#[inline]
const fn eq_handle_primary_param_index(handle_index: usize) -> Option<usize> {
    match handle_index {
        0 => Some(0),
        1 => Some(1),
        2 => Some(2),
        3 => Some(5),
        _ => None,
    }
}
