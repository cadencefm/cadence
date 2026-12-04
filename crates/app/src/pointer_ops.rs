//! First-class pointer & trackpad controller API (`App::pointer_*`) with Undo coalescing
//! (`begin_continuous_gesture` / `end_continuous_gesture`) covering Starfield nodes, radials,
//! sub-rings, Corner Moons, Arrangement Ribbon, top Chrome Bar, port drag-connect, and all 11 Lenses.

use crate::action::{Action, AppOutcome, ParamValueInput};
use crate::apply::{leaf_ops, live_ops};
use crate::authoring::plan_cord_plug;
use crate::document::CoalesceKey;
use crate::keys::CompassDir;
use crate::leaf::LeafController;
use crate::lens::{
    apply_phrase_plr_extended, collect_bus_inline_insert_ids, collect_bus_mix_targets,
    collect_master_console_buses, collect_master_mix_targets, expand_note_span_midi_pitches,
    BusMixTarget, MasterMixTarget, BUS_PARAM_GAIN, BUS_PARAM_PAN, BUS_PARAM_WIDTH,
    LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_DESTINATION,
    LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CLOSE,
    LENS_HANDLE_CORNER_MOON, LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FADER, LENS_HANDLE_FILTER_MODE,
    LENS_HANDLE_HARMONY_OP, LENS_HANDLE_LOOP_REGION, LENS_HANDLE_MACRO_TARGET,
    LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_ORBIT_PART, LENS_HANDLE_ORBIT_STANDBY,
    LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW, LENS_HANDLE_SEND_BAR, LENS_HANDLE_SLICE,
    LENS_HANDLE_ZERO_SNAP, MASTER_INSERT_HANDLE_STRIDE, WAVEFORM_MAX_ZOOM_POWER, WIRE_PARAM_AMOUNT,
};
use crate::radial::{
    leaf_menus, lens_menus, menus, read_sculpt_norm, topology_menus, PetalRole, RadialEffect,
    SculptTarget, SheetRequest,
};
use crate::router;
use crate::score_walk::walk_score_with_live;
use crate::starfield::ribbon_moons::{resolve_bl_moon_targets, resolve_br_moon_targets};
use crate::starfield::{
    solve_starfield, MoonCorner, WorkspaceMode, STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::view::{DspPlotKind, RadialAnchor};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::dsp::snap_to_zero_crossing;
use cadence_core::graph::{
    BusRole, ClusterEndpoint, GroupId, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamId,
    ParamTarget, PitchSpec, SectionDelta, ValueScale, WireId, WirePayload, MAX_DUR_TICKS,
    MIN_DUR_TICKS, TICKS_PER_STEP,
};
use cadence_core::music::NeoRiemannianOp;
use std::collections::BTreeSet;

/// Top Chrome Bar hit-slot constants matching `crates/gui/src/widgets/chrome_bar.rs`.
pub const CHROME_SLOT_MODE: u16 = 1;
pub const CHROME_SLOT_PLAY_STOP: u16 = 2;
pub const CHROME_SLOT_TEMPO: u16 = 3;
pub const CHROME_SLOT_KEY_SCALE: u16 = 4;
pub const CHROME_SLOT_SECTION: u16 = 5;
pub const CHROME_SLOT_VAMP: u16 = 6;
pub const CHROME_SLOT_FOLLOW: u16 = 7;
pub const CHROME_SLOT_AUDIO_HEALTH: u16 = 8;
pub const CHROME_SLOT_CLEAR_CLIPS: u16 = 9;
pub const CHROME_SLOT_TITLE: u16 = 10;
pub const CHROME_SLOT_ZOOM_FIT: u16 = 11;
pub const CHROME_SLOT_ZOOM_1X: u16 = 12;
pub const CHROME_SLOT_RIBBON: u16 = 13;
pub const CHROME_SLOT_BREADCRUMB: u16 = 14;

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
    LensHandle {
        kind: u16,
        index: u32,
    },
}

/// Result returned by [`App::pointer_activate_radial_petal`].
#[derive(Clone, Debug)]
pub enum RadialActivateResult {
    NoRadial,
    OpenedSubRing,
    SelectedParam,
    ExecutedAndClosed(Box<AppOutcome>),
}

/// Typed pointer & trackpad interactions across all 11 Option A Graphic Lenses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LensPointerOp {
    /// Click or double-click a `LENS_HANDLE_*` `(kind, index)` target inside the active Lens.
    ClickHandle {
        kind: u16,
        index: u32,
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
    BusFaderDrag { kind: u16, index: u32, norm: f32 },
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
                    self.transport.playing,
                    self.transport.vamp,
                    &self.starfield,
                    corner,
                    RadialAnchor::Drawer,
                );
                self.lens.active_radial_target =
                    Some((LENS_HANDLE_CORNER_MOON, corner.index() as u32));
                self.modals.open_radial(rad);
            }
            ContextRadialTarget::EmptySky { dir, anchor } => {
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
            ContextRadialTarget::LensHandle { kind, index } => {
                self.open_lens_handle_radial(kind, index);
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
            PetalRole::Action(_effect) => {
                self.lens.active_radial_target = None;
                self.doc.break_coalesce();
                // Re-insert radial and drive `Enter` through `route_radial` so every single
                // `RadialEffect` executes through the exact single authoritative SPOT!
                self.modals.open_radial(rad);
                let out = router::radial_exec::route_radial(
                    self,
                    crate::keys::KeyEvent::new(
                        crate::keys::KeyCode::Enter,
                        crate::keys::KeyModifiers::NONE,
                    ),
                );
                RadialActivateResult::ExecutedAndClosed(Box::new(out))
            }
        }
    }

    /// Continuously scrub `petal_idx` on the open Radial Halo by normalized `delta_norm` (`fine` halves sensitivity).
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
        match live_ops::write_sculpt_norm(self, target, scale, next) {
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

    /// Click or double-click item `index` on Corner Moon `quadrant` (`0=TL, 1=TR, 2=BL, 3=BR`).
    pub fn pointer_click_corner_moon(
        &mut self,
        quadrant: u8,
        index: usize,
        double_click: bool,
    ) -> AppOutcome {
        let corner = match quadrant {
            0 => MoonCorner::TopLeft,
            1 => MoonCorner::TopRight,
            2 => MoonCorner::BottomLeft,
            _ => MoonCorner::BottomRight,
        };
        self.starfield.focus_moon(corner);
        self.starfield.moon_item_index[corner.index()] = index;

        match corner {
            MoonCorner::TopLeft => match index % 3 {
                0 => self.run_or_banner(Action::SetPlay {
                    playing: !self.transport.playing,
                }),
                1 => {
                    if double_click {
                        if let Some(master) = self.doc.project().graph.master_bus_id() {
                            self.dive_lens_to(master);
                        }
                    }
                    self.empty_outcome()
                }
                _ => self.run_or_banner(Action::SetVamp {
                    enabled: !self.transport.vamp,
                }),
            },
            MoonCorner::TopRight => {
                let op = match index % 3 {
                    0 => NeoRiemannianOp::Parallel,
                    1 => NeoRiemannianOp::Leittonwechsel,
                    _ => NeoRiemannianOp::Relative,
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

    /// Click unrolled pass `stage_idx` in the Arrangement Ribbon to cue/select that section pass.
    pub fn pointer_click_ribbon_stage(&mut self, stage_idx: usize) -> AppOutcome {
        let tl = walk_score_with_live(self.doc.project(), Some(&self.live_values));
        let Some(sp) = tl.spans.get(stage_idx) else {
            return self.empty_outcome();
        };
        self.nav.active_section = sp.section_id;
        if self.transport.playing {
            self.run_or_banner(Action::CueSection {
                section: Some(sp.section_id),
                pass: Some(sp.pass),
            })
        } else {
            self.run_or_banner(Action::SeekStep {
                step: sp.start_step,
            })
        }
    }

    /// Click a top Chrome Bar slot (`CHROME_SLOT_*`).
    pub fn pointer_click_chrome(&mut self, slot_id: u16) -> AppOutcome {
        self.clear_status_toast();
        match slot_id {
            CHROME_SLOT_MODE => {
                if self.starfield.mode == WorkspaceMode::Lens {
                    self.pop_lens();
                } else {
                    self.dive_active_lens();
                }
                self.empty_outcome()
            }
            CHROME_SLOT_PLAY_STOP => {
                if self.audition.is_active() {
                    self.stop_audition()
                } else {
                    let next = !self.transport.playing;
                    self.run_or_banner(Action::SetPlay { playing: next })
                }
            }
            CHROME_SLOT_TEMPO | CHROME_SLOT_TITLE => {
                self.open_sheet_request(SheetRequest::SongProperties);
                self.empty_outcome()
            }
            CHROME_SLOT_KEY_SCALE => {
                let rad = menus::build_section_key_subring(
                    self.doc.project(),
                    self.nav.active_section,
                    RadialAnchor::Drawer,
                );
                self.modals.open_radial(rad);
                self.empty_outcome()
            }
            CHROME_SLOT_SECTION => {
                let rad = crate::radial::global_menus::build_cue_radial(
                    self.doc.project(),
                    RadialAnchor::Drawer,
                );
                self.modals.open_radial(rad);
                self.empty_outcome()
            }
            CHROME_SLOT_VAMP => self.run_or_banner(Action::SetVamp {
                enabled: !self.transport.vamp,
            }),
            CHROME_SLOT_FOLLOW => self.run_or_banner(Action::SetFollow {
                enabled: !self.transport.follow,
            }),
            CHROME_SLOT_AUDIO_HEALTH => {
                self.open_sheet_request(SheetRequest::Devices);
                self.empty_outcome()
            }
            CHROME_SLOT_CLEAR_CLIPS => self.run_or_banner(Action::ClearClips),
            CHROME_SLOT_ZOOM_FIT => {
                if let Some(restored) = self.starfield.pop_all_to_map() {
                    self.nav.center_id = restored.center_id;
                    self.nav.focus = restored.focus_id;
                    self.lens.clear_transient_overlays();
                }
                let layout =
                    solve_starfield(self.doc.project(), self.nav.active_section, &self.starfield);
                self.starfield
                    .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
                self.empty_outcome()
            }
            CHROME_SLOT_ZOOM_1X => {
                if let Some(restored) = self.starfield.pop_all_to_map() {
                    self.nav.center_id = restored.center_id;
                    self.nav.focus = restored.focus_id;
                    self.lens.clear_transient_overlays();
                }
                self.starfield.zoom_one_to_one();
                self.empty_outcome()
            }
            CHROME_SLOT_RIBBON => {
                self.starfield.toggle_ribbon();
                self.empty_outcome()
            }
            CHROME_SLOT_BREADCRUMB => {
                self.pop_lens();
                self.empty_outcome()
            }
            _ => self.empty_outcome(),
        }
    }

    /// Drag-connect an output port on `from_node` onto `to_node` using cycle-safe `plan_cord_plug`
    /// (`infer_best_connection`).
    pub fn pointer_connect_ports(&mut self, from_node: NodeId, to_node: NodeId) -> AppOutcome {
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

    /// Dispatch a typed pointer/trackpad operation inside the active Option A Graphic Lens.
    pub fn pointer_lens_action(&mut self, op: LensPointerOp) -> AppOutcome {
        let Some(frame) = self.starfield.active_lens().copied() else {
            return self.empty_outcome();
        };
        let node_id = frame.node_id;

        match op {
            LensPointerOp::ClickHandle {
                kind,
                index,
                double_click,
            } => self.handle_lens_pointer_click(node_id, kind, index, double_click),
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
                if let Ok(spec) = leaf_ops::resolve_param_spec(self.doc.project(), target) {
                    let cur = self.read_param_norm(target).unwrap_or(spec.default_norm);
                    let next = spec.scale.nudge(cur, delta_steps, false);
                    return self.run_or_banner(Action::SetParam {
                        target,
                        value: ParamValueInput::Norm(next),
                    });
                }
                self.empty_outcome()
            }
            LensPointerOp::BusFaderDrag { kind, index, norm } => {
                let clamped = norm.clamp(0.0, 1.0);
                let Some(param_target) = self.resolve_bus_fader_target(node_id, kind, index) else {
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
                let next_step = step_norm.clamp(0.0, 1.0) * max_step;
                let next_val = vmin + value_norm.clamp(0.0, 1.0) * (vmax - vmin);
                let res = self.doc.commit(
                    "Drag Curve Breakpoint",
                    Some(CoalesceKey::CurvePoint(node_id)),
                    |p, _| {
                        let Some(NodeBody::Curve(cm)) =
                            p.graph.node_mut(node_id).map(|n| &mut n.body)
                        else {
                            anyhow::bail!("Node is not Curve");
                        };
                        let Some(pt) = cm.points.get_mut(point_index) else {
                            anyhow::bail!("Curve point index out of range");
                        };
                        pt.step_pos = next_step;
                        pt.value = next_val.clamp(vmin, vmax);
                        let mut tagged: Vec<(bool, cadence_core::graph::CurvePoint)> = cm
                            .points
                            .drain(..)
                            .enumerate()
                            .map(|(i, cp)| (i == point_index, cp))
                            .collect();
                        tagged.sort_by(|a, b| a.1.step_pos.total_cmp(&b.1.step_pos));
                        let new_idx = tagged.iter().position(|(s, _)| *s).unwrap_or(0);
                        cm.points = tagged.into_iter().map(|(_, cp)| cp).collect();
                        Ok(new_idx)
                    },
                );
                if let Ok(new_idx) = res {
                    self.lens.selected_breakpoint = new_idx;
                }
                self.empty_outcome()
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
                let _ = self.doc.commit(
                    "Drag Sampler Marker",
                    Some(CoalesceKey::SamplerRegion(node_id)),
                    |p, _| {
                        let Some(NodeBody::Sampler(sm)) =
                            p.graph.node_mut(node_id).map(|n| &mut n.body)
                        else {
                            anyhow::bail!("Node is not Sampler");
                        };
                        if let Some(idx) = slice_index {
                            if let Some(sl) = sm.slices.get_mut(idx) {
                                sl.frame = snapped_frame;
                            }
                        } else if is_loop {
                            if is_end {
                                sm.loop_end = snapped_frame.max(sm.loop_start.saturating_add(1));
                            } else {
                                sm.loop_start = snapped_frame;
                            }
                        } else if is_end {
                            sm.sample_end = snapped_frame.max(sm.sample_start.saturating_add(1));
                        } else {
                            sm.sample_start = snapped_frame;
                        }
                        Ok(())
                    },
                );
                self.empty_outcome()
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
        kind: u16,
        index: u32,
    ) -> Option<ParamTarget> {
        let node = self.doc.project().graph.node(lens_node_id)?;
        match &node.body {
            NodeBody::Macro(_) if kind == LENS_HANDLE_FADER => {
                Some(ParamTarget::node(lens_node_id, MacroSpec::PARAM_VALUE))
            }
            NodeBody::Bus(bus) if bus.role == BusRole::Master => {
                let buses = collect_master_console_buses(self.doc.project(), lens_node_id);
                let target_bus = buses.get(index as usize).copied().unwrap_or(lens_node_id);
                Some(ParamTarget::node(target_bus, BUS_PARAM_GAIN))
            }
            NodeBody::Bus(_) => match kind {
                LENS_HANDLE_FADER | LENS_HANDLE_BUS_CORE => {
                    Some(ParamTarget::node(lens_node_id, BUS_PARAM_GAIN))
                }
                LENS_HANDLE_BUS_FEEDER => {
                    let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
                    targets
                        .into_iter()
                        .filter_map(|t| match t {
                            BusMixTarget::Feeder { wire_id, .. } => Some(wire_id),
                            _ => None,
                        })
                        .nth(index as usize)
                        .map(|wid| ParamTarget::wire(wid, WIRE_PARAM_AMOUNT))
                }
                LENS_HANDLE_SEND_BAR => {
                    let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
                    targets
                        .into_iter()
                        .filter_map(|t| match t {
                            BusMixTarget::AuxSend { wire_id, .. } => Some(wire_id),
                            _ => None,
                        })
                        .nth(index as usize)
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
        kind: u16,
        index: u32,
        double_click: bool,
    ) -> AppOutcome {
        match kind {
            LENS_HANDLE_CLOSE => {
                self.pop_lens();
                self.empty_outcome()
            }
            LENS_HANDLE_PARAM_ROW => {
                self.lens.selected_param = index as usize;
                self.empty_outcome()
            }
            LENS_HANDLE_FILTER_MODE => {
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
            LENS_HANDLE_ZERO_SNAP => {
                self.lens.toggle_zero_snap();
                self.empty_outcome()
            }
            LENS_HANDLE_SLICE => {
                self.lens.selected_slice = index as usize;
                self.empty_outcome()
            }
            LENS_HANDLE_NOTE_EVENT => {
                if let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                {
                    if let Some(ev) = ns.events.get(index as usize) {
                        if double_click {
                            let mut events = ns.events.clone();
                            events.remove(index as usize);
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
            LENS_HANDLE_HARMONY_OP => {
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
            LENS_HANDLE_ORBIT_PART => {
                self.lens.orbit_selected_part = index as usize;
                if double_click {
                    let parts = collect_orbit_parts(self.doc.project(), node_id);
                    if let Some(&pid) = parts.get(index as usize) {
                        self.dive_lens_to(pid);
                    }
                }
                self.empty_outcome()
            }
            LENS_HANDLE_ORBIT_STANDBY => {
                let standby = collect_orbit_standby(self.doc.project(), node_id);
                if let Some(&sb_id) = standby.get(index as usize) {
                    if double_click {
                        self.dive_lens_to(sb_id);
                        return self.empty_outcome();
                    }
                    return self.run_or_banner(Action::ConnectWire {
                        from: (node_id, OutPort::Activate),
                        to: (sb_id, InPort::ScoreActivate),
                        payload: WirePayload::Activate,
                    });
                }
                self.empty_outcome()
            }
            LENS_HANDLE_EUCLID_STEP => {
                if let Some(NodeBody::Euclidean(eu)) = self
                    .doc
                    .project()
                    .graph
                    .node(node_id)
                    .map(|n| &n.body)
                    .cloned()
                {
                    let cur_hit = eu.hit(i64::from(index));
                    let next_pulses = if cur_hit {
                        eu.pulses.saturating_sub(1)
                    } else {
                        (eu.pulses + 1).min(eu.steps.max(1))
                    };
                    let norm = f32::from(next_pulses) / 64.0;
                    return self.run_or_banner(Action::SetParam {
                        target: ParamTarget::node(node_id, ParamId(0)),
                        value: ParamValueInput::Norm(norm.clamp(0.0, 1.0)),
                    });
                }
                self.empty_outcome()
            }
            LENS_HANDLE_PAD_ZONE => {
                self.lens.selected_zone = index as usize;
                let zones = LeafController::ordered_split_zones(self.doc.project(), node_id);
                if let Some(&wid) = zones.get(index as usize) {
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
            LENS_HANDLE_MACRO_TARGET => {
                self.lens.selected_send = index as usize;
                if double_click {
                    let targets: Vec<NodeId> = self
                        .doc
                        .project()
                        .graph
                        .wires()
                        .values()
                        .filter_map(|w| (w.from.0 == node_id).then_some(w.to.0))
                        .collect();
                    if let Some(&dst) = targets.get(index as usize) {
                        self.dive_lens_to(dst);
                    }
                }
                self.empty_outcome()
            }
            LENS_HANDLE_BUS_STRIP => {
                let slots = collect_master_mix_targets(self.doc.project(), node_id);
                if let Some(slot_pos) = slots.iter().position(|s| match s {
                    MasterMixTarget::UpstreamBus { strip_index, .. }
                    | MasterMixTarget::MasterSelf { strip_index, .. } => {
                        *strip_index == index as usize
                    }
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
            LENS_HANDLE_BUS_FEEDER => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                let mut f_ord = 0u32;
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
            LENS_HANDLE_SEND_BAR => {
                let targets = collect_bus_mix_targets(self.doc.project(), node_id);
                let mut s_ord = 0u32;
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
            LENS_HANDLE_BUS_INSERT => {
                if let Some(ins_id) = self.resolve_bus_insert_handle(node_id, index) {
                    if double_click {
                        self.dive_lens_to(ins_id);
                    }
                }
                self.empty_outcome()
            }
            LENS_HANDLE_BUS_DESTINATION => {
                if let Some(master) = self.doc.project().graph.master_bus_id() {
                    if master != node_id {
                        self.dive_lens_to(master);
                    }
                }
                self.empty_outcome()
            }
            LENS_HANDLE_2D_POINT => {
                match self.doc.project().graph.node(node_id).map(|n| &n.body) {
                    Some(NodeBody::Curve(_)) => {
                        self.lens.selected_breakpoint = index as usize;
                    }
                    Some(NodeBody::Eq(_)) => {
                        if let Some(sel) = eq_handle_primary_param_index(index as usize) {
                            self.lens.selected_param = sel;
                        }
                    }
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master => {
                        let buses = collect_master_console_buses(self.doc.project(), node_id);
                        if let Some(&bid) = buses.get(index as usize) {
                            if double_click && bid != node_id {
                                self.dive_lens_to(bid);
                            } else {
                                self.lens.selected_send = index as usize;
                            }
                        }
                    }
                    _ => {}
                }
                self.empty_outcome()
            }
            _ => self.empty_outcome(),
        }
    }

    fn resolve_bus_insert_handle(&mut self, lens_node_id: NodeId, index: u32) -> Option<NodeId> {
        let NodeBody::Bus(bus) = &self.doc.project().graph.node(lens_node_id)?.body else {
            return None;
        };
        if bus.role == BusRole::Master {
            let strip_idx = (index as usize) / MASTER_INSERT_HANDLE_STRIDE;
            let ins_idx = (index as usize) % MASTER_INSERT_HANDLE_STRIDE;
            let slots = collect_master_mix_targets(self.doc.project(), lens_node_id);
            if let Some((pos, slot)) = slots.iter().enumerate().find(|(_, s)| {
                matches!(
                    s,
                    MasterMixTarget::InlineInsert {
                        strip_index,
                        insert_index,
                        ..
                    } if *strip_index == strip_idx && *insert_index == ins_idx
                )
            }) {
                self.lens.selected_send = pos;
                if let MasterMixTarget::InlineInsert { insert_id, .. } = *slot {
                    return Some(insert_id);
                }
            }
            let own =
                collect_bus_inline_insert_ids(self.doc.project(), lens_node_id, BusRole::Master);
            own.get(index as usize).copied()
        } else {
            let targets = collect_bus_mix_targets(self.doc.project(), lens_node_id);
            for (pos, t) in targets.into_iter().enumerate() {
                if let BusMixTarget::InlineInsert {
                    insert_id,
                    index: ii,
                } = t
                {
                    if ii == index as usize {
                        self.lens.selected_send = pos;
                        return Some(insert_id);
                    }
                }
            }
            None
        }
    }

    fn open_lens_handle_radial(&mut self, kind: u16, index: u32) {
        let Some(frame) = self.starfield.active_lens().copied() else {
            return;
        };
        let node_id = frame.node_id;
        let anchor = RadialAnchor::Drawer;
        self.lens.active_radial_target = Some((kind, index));

        match kind {
            LENS_HANDLE_BUS_STRIP => {
                let buses = collect_master_console_buses(self.doc.project(), node_id);
                if let Some(&bid) = buses.get(index as usize) {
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
            LENS_HANDLE_BUS_CORE | LENS_HANDLE_FADER => {
                if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master
                ) {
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
            LENS_HANDLE_BUS_FEEDER => {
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
                    .nth(index as usize)
                {
                    self.modals.open_radial(lens_menus::build_bus_feeder_radial(
                        self.doc.project(),
                        wid,
                        src,
                        anchor,
                    ));
                }
            }
            LENS_HANDLE_BUS_INSERT => {
                if let Some(ins_id) = self.resolve_bus_insert_handle(node_id, index) {
                    if let Some(rad) =
                        lens_menus::build_inline_insert_radial(self.doc.project(), ins_id, anchor)
                    {
                        self.modals.open_radial(rad);
                    }
                }
            }
            LENS_HANDLE_SEND_BAR => {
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
                    .nth(index as usize)
                {
                    let is_pre = self
                        .doc
                        .project()
                        .graph
                        .wire(wid)
                        .is_some_and(|w| w.from.0 != node_id)
                        || self.lens.pre_fader_sends.contains(&wid);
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
            LENS_HANDLE_NOTE_EVENT => {
                if let Some(NodeBody::Notes(ns)) =
                    self.doc.project().graph.node(node_id).map(|n| &n.body)
                {
                    if let Some(ev) = ns.events.get(index as usize) {
                        self.modals
                            .open_radial(leaf_menus::build_note_sculpt_radial_at_tick(
                                node_id,
                                ev.start_tick,
                                ev.step_index(),
                                ev.primary_pitch(),
                                anchor,
                            ));
                    }
                }
            }
            LENS_HANDLE_ORBIT_PART => {
                let parts = collect_orbit_parts(self.doc.project(), node_id);
                if let Some(&pid) = parts.get(index as usize) {
                    self.modals.open_radial(lens_menus::build_orbit_ring_radial(
                        self.doc.project(),
                        node_id,
                        pid,
                        anchor,
                    ));
                }
            }
            LENS_HANDLE_ORBIT_STANDBY => {
                self.modals
                    .open_radial(lens_menus::build_orbit_activate_radial(
                        self.doc.project(),
                        node_id,
                        anchor,
                    ));
            }
            LENS_HANDLE_SLICE | LENS_HANDLE_LOOP_REGION | LENS_HANDLE_ZERO_SNAP => {
                let total_frames = self.doc.sample_buffer(node_id).map_or(48_000, |s| s.frames);
                let slice_idx = (kind == LENS_HANDLE_SLICE).then_some(index as usize);
                if let Some(rad) = leaf_menus::build_slice_radial(
                    self.doc.project(),
                    node_id,
                    slice_idx,
                    total_frames,
                    anchor,
                ) {
                    self.modals.open_radial(rad);
                }
            }
            LENS_HANDLE_PAD_ZONE => {
                let zones = LeafController::ordered_split_zones(self.doc.project(), node_id);
                if let Some(&wid) = zones.get(index as usize) {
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
            LENS_HANDLE_2D_POINT => {
                if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Curve(_))
                ) {
                    if let Some(rad) = leaf_menus::build_curve_point_radial(
                        self.doc.project(),
                        node_id,
                        index as usize,
                        anchor,
                    ) {
                        self.modals.open_radial(rad);
                    }
                } else if matches!(
                    self.doc.project().graph.node(node_id).map(|n| &n.body),
                    Some(NodeBody::Bus(b)) if b.role == BusRole::Master
                ) {
                    let buses = collect_master_console_buses(self.doc.project(), node_id);
                    if let Some(&bid) = buses.get(index as usize) {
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
                        eq_handle_primary_param_index(index as usize)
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

fn collect_orbit_parts(project: &cadence_core::graph::Project, section_id: NodeId) -> Vec<NodeId> {
    let resolved = project.resolve_section_orchestration(section_id).ok();
    let suppressed: BTreeSet<NodeId> = match project.graph.node(section_id).map(|n| &n.body) {
        Some(NodeBody::Section(sec)) => sec
            .deltas
            .iter()
            .filter_map(|d| match *d {
                SectionDelta::Suppress { node } => Some(node),
                _ => None,
            })
            .collect(),
        _ => BTreeSet::new(),
    };
    let mut all_ids: BTreeSet<NodeId> = resolved.map(|r| r.active_nodes).unwrap_or_default();
    all_ids.extend(suppressed);
    all_ids.into_iter().collect()
}

fn collect_orbit_standby(
    project: &cadence_core::graph::Project,
    section_id: NodeId,
) -> Vec<NodeId> {
    let active: BTreeSet<NodeId> = collect_orbit_parts(project, section_id)
        .into_iter()
        .collect();
    project
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| {
            (!active.contains(&nid)
                && matches!(
                    n.body,
                    NodeBody::Notes(_)
                        | NodeBody::Euclidean(_)
                        | NodeBody::Transform(_)
                        | NodeBody::Curve(_)
                ))
            .then_some(nid)
        })
        .collect()
}
