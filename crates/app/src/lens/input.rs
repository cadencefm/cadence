//! Full-Stage Graphic Lens keyboard handlers with complete input firewall against background Map pan/zoom/roam.

use super::flash::handle_lens_flash_key;
use super::phrase_ops::{
    apply_compose_petal, apply_phrase_degree_punch, apply_phrase_plr_extended,
    apply_phrase_tie_merge, apply_phrase_tuplet_split, cycle_phrase_chord_voicing,
    find_focused_span_index, handle_compose_duration_key, shifted_degree_from_char,
    transpose_focused_phrase_span,
};
use super::{
    activate_orbit_part_action, collect_bus_mix_targets, collect_master_mix_targets,
    effective_section_activation, lens_kind_for_body, ordered_split_zones,
    resolve_section_orbit_parts, BusMixTarget, LensController, LensHandle, LensKind,
    MasterMixTarget, BUS_PARAM_GAIN, BUS_PARAM_PAN, BUS_PARAM_WIDTH, PHRASE_VELOCITY_COARSE_STEP,
    PHRASE_VELOCITY_STEP, WAVEFORM_GRID_SLICE_DIVISIONS, WAVEFORM_MAX_ZOOM_POWER,
    WAVEFORM_PAN_STEP, WAVEFORM_TRANSIENT_MAX_SLICES, WAVEFORM_TRANSIENT_MIN_GAP_MS,
    WAVEFORM_TRANSIENT_SENSITIVITY, WIRE_PARAM_AMOUNT,
};
use crate::action::{Action, SampleBufferOp};
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use crate::param_ops::DEFAULT_CURVE_EXP_K;
use crate::starfield::MoonCorner;
use cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS;
use cadence_core::graph::{
    ActivationSpec, BusRole, CurvePoint, EuclidSpec, NodeBody, NodeId, NoteSpan, ParamId,
    ParamTarget, PitchSpec, Project, SectionDelta, SegmentShape, TupletGroup, WireId,
    SECTION_PHASE_MAX, SECTION_PHASE_MIN, SECTION_TRANSPOSE_MAX, SECTION_TRANSPOSE_MIN,
    TICKS_PER_BEAT, TICKS_PER_STEP,
};
use cadence_core::music::NeoRiemannianOp;

/// Canonical Euclidean parameter IDs matching `EuclidSpec` (`Pulses`, `Steps`, `Rotate`).
const EUCLID_PARAM_STEPS: ParamId = EuclidSpec::PARAM_STEPS;
const EUCLID_PARAM_ROTATE: ParamId = EuclidSpec::PARAM_ROTATE;

/// Default fallback sample frame length when inspecting an unloaded Sampler lens.
const DEFAULT_UNLOADED_SAMPLE_FRAMES: usize = 48_000;
/// Curve breakpoint horizontal step nudge inside `AdsrCurve`.
const CURVE_STEP_NUDGE: f32 = 0.5;
/// Curve breakpoint vertical value nudge inside `AdsrCurve`.
const CURVE_VALUE_NUDGE: f32 = 0.05;
/// Coarse curve breakpoint vertical value nudge inside `AdsrCurve`.
const CURVE_VALUE_COARSE_NUDGE: f32 = 0.20;
/// Minimum fade duration in frames for `WaveformSlice` quick fade operations.
const MIN_FADE_FRAMES: usize = 16;

/// Outcome returned by [`handle_lens_key`] to the strict 7-stage router.
#[derive(Clone, Debug, PartialEq)]
pub enum LensKeyOutcome {
    /// Consumed exclusively by the active Lens (firewall: never leaks to background Map).
    Consumed,
    /// Pass through strictly to higher-priority Corner Moons (`Alt+1..4`/`Tab`) or Global Leaders.
    PassthroughGlobal,
    /// Pop the top `LensFrame` from `lens_stack` and restore exact saved Map camera & selection.
    PopLens,
    /// Push a new `LensFrame` onto `lens_stack` and dive directly into `NodeId`'s Lens
    /// (so `Backspace` returns cleanly to the parent Lens).
    DiveLens(NodeId),
    /// Switch an open `ConductorOrbit` in-place to the previous (`-1`) or next (`+1`) score Section.
    SwitchOrbitSection { delta: i8 },
    /// Focus a Corner Moon (`1..4` inside Lens-local `f`-Flash).
    FocusCornerMoon(MoonCorner),
    /// Open Node Sculpt radial (`e`) anchored on `radial_target` inside the Lens.
    OpenNodeSculpt {
        node: NodeId,
        radial_target: Option<LensHandle>,
    },
    /// Open `Master Out` Mix radial (`e`).
    OpenMasterMixRadial {
        master_id: NodeId,
        radial_target: LensHandle,
    },
    /// Open `Group`/`Return` Bus Mix radial (`e`).
    OpenBusMixRadial {
        bus_id: NodeId,
        allow_dive: bool,
        radial_target: LensHandle,
    },
    /// Open Feeder radial (`e`) inside `Group`/`Return` Bus.
    OpenBusFeederRadial {
        wire_id: WireId,
        source_node: NodeId,
        radial_target: LensHandle,
    },
    /// Open Inline Insert radial (`e`).
    OpenInlineInsertRadial {
        insert_id: NodeId,
        radial_target: LensHandle,
    },
    /// Open Aux FX Send radial (`e`).
    OpenAuxSendRadial {
        bus_id: NodeId,
        wire_id: WireId,
        target_node: NodeId,
        radial_target: LensHandle,
    },
    /// Open Note / Phrase Event radial (`e`) inside `PhraseBloom`.
    OpenNoteSculpt {
        node: NodeId,
        tick: u32,
        step: u16,
        pitch: PitchSpec,
        radial_target: LensHandle,
    },
    /// Open Curve Breakpoint radial (`e`) inside `AdsrCurve`.
    OpenCurvePointSculpt {
        node: NodeId,
        index: usize,
        radial_target: LensHandle,
    },
    /// Open Sampler Slice/Region radial (`e`) inside `WaveformSlice`.
    OpenSliceSculpt {
        node: NodeId,
        slice_index: Option<usize>,
        total_frames: usize,
        radial_target: LensHandle,
    },
    /// Open Wire Sculpt radial (`w` / `e` on Split zone).
    OpenWireSculpt {
        wire: WireId,
        radial_target: LensHandle,
    },
    /// Open `ConductorOrbit` 6-petal Orbit Ring radial (`e` on active part).
    OpenOrbitPartRadial {
        section_id: NodeId,
        part_id: NodeId,
        radial_target: LensHandle,
    },
    /// Open `ConductorOrbit` `+ Activate / Spawn Part` radial (`a`).
    OpenOrbitActivateRadial { section_id: NodeId },
    /// Open `SoundstageMacro::Split` `+ Add Pad Zone` radial (`a`).
    OpenSplitAddZoneRadial { split_id: NodeId },
    /// Dispatch a domain [`Action`] through `App::run_or_banner`.
    DispatchAction(Action),
    /// Nudge a specific parameter target via `ValueScale::nudge`.
    NudgeParam {
        target: ParamTarget,
        steps: i32,
        coarse: bool,
    },
    /// Display a concise auto-expiring status toast.
    StatusToast(String),
}

/// Authoritative SPOT computing the contextual `[e]` Sculpt radial outcome for the active Lens
/// (consumed identically by pressing `'e'` and clicking the header `[e] Sculpt` capsule).
pub fn lens_sculpt_outcome(
    lens: &mut LensController,
    project: &Project,
    active_section: NodeId,
    node_id: NodeId,
    sample_frames: Option<usize>,
) -> LensKeyOutcome {
    let Some(node) = project.graph.node(node_id) else {
        return LensKeyOutcome::Consumed;
    };
    match lens_kind_for_body(&node.body) {
        LensKind::ConductorOrbit => {
            let parts = resolve_section_orbit_parts(project, node_id).orbit_part_ids;
            if parts.is_empty() {
                LensKeyOutcome::OpenNodeSculpt {
                    node: node_id,
                    radial_target: None,
                }
            } else {
                let idx = lens.orbit_selected_part.min(parts.len() - 1);
                LensKeyOutcome::OpenOrbitPartRadial {
                    section_id: node_id,
                    part_id: parts[idx],
                    radial_target: LensHandle::OrbitPart(idx),
                }
            }
        }
        LensKind::PhraseBloom => {
            let Some(NodeBody::Notes(ns)) = project.graph.node(node_id).map(|n| &n.body) else {
                return LensKeyOutcome::Consumed;
            };
            let resolved_sec = project.resolve_section(active_section).ok();
            let time_sig = resolved_sec
                .as_ref()
                .map(|r| r.time_signature)
                .unwrap_or(project.meta.time_signature);
            let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
            let cursor = lens.phrase_cursor_tick % total_ticks;
            let (tick, step, pitch, handle_idx) =
                if let Some(idx) = find_focused_span_index(ns, cursor) {
                    let ev = &ns.events[idx];
                    (ev.start_tick, ev.step_index(), ev.primary_pitch(), idx)
                } else {
                    (
                        cursor,
                        lens.phrase_step_index(),
                        PitchSpec::Midi(lens.phrase_cursor_midi),
                        0usize,
                    )
                };
            LensKeyOutcome::OpenNoteSculpt {
                node: node_id,
                tick,
                step,
                pitch,
                radial_target: LensHandle::NoteEvent(handle_idx),
            }
        }
        LensKind::WaveformSlice => {
            let Some(NodeBody::Sampler(sm)) = project.graph.node(node_id).map(|n| &n.body) else {
                return LensKeyOutcome::Consumed;
            };
            let total_frames = sample_frames
                .unwrap_or_else(|| sm.sample_end.max(DEFAULT_UNLOADED_SAMPLE_FRAMES))
                .max(1);
            let slice_len = sm.slices.len();
            let slice_index = (slice_len > 0).then_some(lens.selected_slice.min(slice_len - 1));
            LensKeyOutcome::OpenSliceSculpt {
                node: node_id,
                slice_index,
                total_frames,
                radial_target: LensHandle::Slice(slice_index.unwrap_or(0)),
            }
        }
        LensKind::AdsrCurve => {
            if let NodeBody::Curve(curve) = &node.body {
                if !curve.points.is_empty() {
                    let idx = lens.selected_breakpoint.min(curve.points.len() - 1);
                    return LensKeyOutcome::OpenCurvePointSculpt {
                        node: node_id,
                        index: idx,
                        radial_target: LensHandle::Point2d(idx),
                    };
                }
                return LensKeyOutcome::OpenNodeSculpt {
                    node: node_id,
                    radial_target: None,
                };
            }
            LensKeyOutcome::OpenNodeSculpt {
                node: node_id,
                radial_target: Some(LensHandle::Point2d(0)),
            }
        }
        LensKind::SoundstageMacro => match &node.body {
            NodeBody::Split(_) => {
                let zones = ordered_split_zones(project, node_id);
                if zones.is_empty() {
                    LensKeyOutcome::OpenNodeSculpt {
                        node: node_id,
                        radial_target: None,
                    }
                } else {
                    let idx = lens.selected_zone.min(zones.len() - 1);
                    LensKeyOutcome::OpenWireSculpt {
                        wire: zones[idx],
                        radial_target: LensHandle::PadZone(idx),
                    }
                }
            }
            NodeBody::Bus(bus) if bus.role == BusRole::Master => {
                let slots = collect_master_mix_targets(project, node_id);
                if slots.is_empty() {
                    return LensKeyOutcome::Consumed;
                }
                let sel = lens.selected_send.min(slots.len() - 1);
                match slots[sel] {
                    MasterMixTarget::UpstreamBus {
                        bus_id,
                        strip_index,
                    } => LensKeyOutcome::OpenBusMixRadial {
                        bus_id,
                        allow_dive: true,
                        radial_target: LensHandle::BusStrip(strip_index),
                    },
                    MasterMixTarget::InlineInsert {
                        insert_id,
                        strip_index,
                        insert_index,
                        ..
                    } => LensKeyOutcome::OpenInlineInsertRadial {
                        insert_id,
                        radial_target: LensHandle::BusInsert {
                            strip: Some(strip_index),
                            insert: insert_index,
                        },
                    },
                    MasterMixTarget::MasterSelf {
                        master_id,
                        strip_index,
                    } => LensKeyOutcome::OpenMasterMixRadial {
                        master_id,
                        radial_target: LensHandle::BusStrip(strip_index),
                    },
                }
            }
            NodeBody::Bus(_) => {
                let targets = collect_bus_mix_targets(project, node_id);
                if targets.is_empty() {
                    return LensKeyOutcome::Consumed;
                }
                let sel = lens.selected_send.min(targets.len() - 1);
                match targets[sel] {
                    BusMixTarget::Feeder {
                        wire_id,
                        source_node,
                    } => {
                        let f_idx = targets
                            .iter()
                            .take(sel)
                            .filter(|t| matches!(t, BusMixTarget::Feeder { .. }))
                            .count();
                        LensKeyOutcome::OpenBusFeederRadial {
                            wire_id,
                            source_node,
                            radial_target: LensHandle::BusFeeder(f_idx),
                        }
                    }
                    BusMixTarget::BusSelf(nid) => LensKeyOutcome::OpenBusMixRadial {
                        bus_id: nid,
                        allow_dive: false,
                        radial_target: LensHandle::BusCore,
                    },
                    BusMixTarget::InlineInsert { insert_id, index } => {
                        LensKeyOutcome::OpenInlineInsertRadial {
                            insert_id,
                            radial_target: LensHandle::BusInsert {
                                strip: None,
                                insert: index,
                            },
                        }
                    }
                    BusMixTarget::AuxSend {
                        wire_id,
                        target_node,
                    } => {
                        let s_idx = targets
                            .iter()
                            .take(sel)
                            .filter(|t| matches!(t, BusMixTarget::AuxSend { .. }))
                            .count();
                        LensKeyOutcome::OpenAuxSendRadial {
                            bus_id: node_id,
                            wire_id,
                            target_node,
                            radial_target: LensHandle::SendBar(s_idx),
                        }
                    }
                }
            }
            _ => LensKeyOutcome::OpenNodeSculpt {
                node: node_id,
                radial_target: Some(LensHandle::Point2d(0)),
            },
        },
        _ => LensKeyOutcome::OpenNodeSculpt {
            node: node_id,
            radial_target: Some(LensHandle::Point2d(0)),
        },
    }
}

/// True when `key` is a Global Leader (`Space`, `g`, lowercase `z`, `;`, `:`, `?`, `t`,
/// `u`, `U`, `C`, `Ctrl+Shift+P`, `Ctrl+Shift+J`) or Corner Moon shortcut (`Alt+1..4`, `Tab`/`Shift+Tab`).
///
/// Crucially:
/// - `'f'` is NEVER passed through to Map Flash — every Lens owns Lens-local `f`-Flash!
/// - Uppercase `Z` (`Shift+Z`) is NOT a global leader so `WaveformSlice` owns `Z`/`Shift+Z` Zero-Snap
///   while lowercase `z` stays reserved globally as the Pin & Group leader.
#[inline]
pub fn is_lens_global_passthrough(key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::ALT) {
        if let KeyCode::Char(d) = key.code {
            if matches!(d, '1' | '2' | '3' | '4') {
                return true;
            }
        }
    }
    if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
        return true;
    }
    key.is_space()
        || key.is_ctrl_shift_p()
        || key.is_ctrl_shift_j()
        || matches!(
            key.plain_char(),
            Some('g' | 'z' | ';' | ':' | '?' | 't' | 'u' | 'U' | 'C')
        )
}

/// Route a single [`KeyEvent`] through the active Graphic Lens.
///
/// Enforces the strict Lens Input Firewall: any Map navigation, Flash (`f`), zoom (`0`, `1`, `-`, `=`),
/// or pan (`Home`, `hjkl`, `HJKL`, arrows, `[`, `]`) key not explicitly delegated to global
/// leaders is consumed locally and NEVER bleeds to the background Starfield Map.
pub fn handle_lens_key(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    active_section: NodeId,
    node_id: NodeId,
    sample_frames: Option<usize>,
) -> LensKeyOutcome {
    let Some(node) = project.graph.node(node_id) else {
        lens.clear_transient_overlays();
        return LensKeyOutcome::PopLens;
    };
    let kind = lens_kind_for_body(&node.body);

    // 1. Active Lens-local `f`-Flash modal captures all non-emergency keys locally!
    if lens.flash_open {
        if key.is_space() || key.is_ctrl_shift_p() || key.is_ctrl_shift_j() {
            return LensKeyOutcome::PassthroughGlobal;
        }
        return handle_lens_flash_key(lens, key, project, active_section, node_id);
    }

    // 2. In `PhraseBloom` `COMPOSE` mode (`a`), `'u'` writes `Step ↑` instead of triggering global Undo!
    let compose_owns_u =
        kind == LensKind::PhraseBloom && lens.compose_mode && key.plain_char() == Some('u');

    if !compose_owns_u && is_lens_global_passthrough(key) {
        return LensKeyOutcome::PassthroughGlobal;
    }

    // 3. Lowercase `'f'` inside ANY Lens opens Lens-local `f`-Flash (never Map `StarfieldFlash`!).
    if key.plain_char() == Some('f') {
        lens.flash_open = true;
        lens.flash_prefix = None;
        lens.flash_dive = false;
        return LensKeyOutcome::Consumed;
    }

    // 4. `Esc` exits sub-modes (`tuplet_split_prompt` -> `compose_mode` -> `phrase_velocity_lane`)
    // cleanly before popping `lens_stack`!
    if key.code == KeyCode::Esc {
        if kind == LensKind::PhraseBloom {
            if lens.tuplet_split_prompt {
                lens.tuplet_split_prompt = false;
                return LensKeyOutcome::StatusToast("Cancelled tuplet split".into());
            }
            if lens.compose_mode {
                lens.compose_mode = false;
                return LensKeyOutcome::StatusToast("Phrase Bloom: Browse Mode".into());
            }
            if lens.phrase_velocity_lane {
                lens.phrase_velocity_lane = false;
                return LensKeyOutcome::StatusToast("Phrase Bloom: Pitch Lane".into());
            }
        }
        lens.clear_transient_overlays();
        return LensKeyOutcome::PopLens;
    }
    if key.code == KeyCode::Backspace {
        if kind == LensKind::PhraseBloom && lens.tuplet_split_prompt {
            lens.tuplet_split_prompt = false;
            return LensKeyOutcome::Consumed;
        }
        lens.clear_transient_overlays();
        return LensKeyOutcome::PopLens;
    }
    if key.plain_char() == Some('o') && !(kind == LensKind::PhraseBloom && lens.compose_mode) {
        lens.clear_transient_overlays();
        return LensKeyOutcome::PopLens;
    }

    match kind {
        LensKind::ConductorOrbit => handle_conductor_orbit(lens, key, project, node_id),
        LensKind::PhraseBloom => handle_phrase_bloom(lens, key, project, active_section, node_id),
        LensKind::WaveformSlice => handle_waveform_slice(
            lens,
            key,
            project,
            node_id,
            sample_frames.unwrap_or(DEFAULT_UNLOADED_SAMPLE_FRAMES),
        ),
        LensKind::PolyrhythmMatrix => handle_polyrhythm_matrix(lens, key, project, node_id),
        LensKind::AdsrCurve => handle_adsr_or_curve(lens, key, project, node_id),
        LensKind::SoundstageMacro => handle_soundstage_macro(lens, key, project, node_id),
        LensKind::BodeEq
        | LensKind::Oscilloscope
        | LensKind::TransferGr
        | LensKind::SpaceTapModal
        | LensKind::TransformDiff => handle_param_lens(lens, key, project, node_id),
    }
}

fn handle_conductor_orbit(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    section_id: NodeId,
) -> LensKeyOutcome {
    let orbit = resolve_section_orbit_parts(project, section_id);
    let resolved = orbit.resolved;
    let parts = orbit.orbit_part_ids;
    if !parts.is_empty() {
        lens.orbit_selected_part = lens.orbit_selected_part.min(parts.len() - 1);
    } else {
        lens.orbit_selected_part = 0;
    }

    match key.code {
        KeyCode::Char('H') => LensKeyOutcome::SwitchOrbitSection { delta: -1 },
        KeyCode::Char('L') => LensKeyOutcome::SwitchOrbitSection { delta: 1 },
        KeyCode::Left if key.modifiers.contains(KeyModifiers::SHIFT) => {
            LensKeyOutcome::SwitchOrbitSection { delta: -1 }
        }
        KeyCode::Right if key.modifiers.contains(KeyModifiers::SHIFT) => {
            LensKeyOutcome::SwitchOrbitSection { delta: 1 }
        }
        KeyCode::Char('h' | 'k') | KeyCode::Left | KeyCode::Up => {
            if !parts.is_empty() {
                lens.orbit_selected_part =
                    (lens.orbit_selected_part + parts.len() - 1) % parts.len();
            }
            LensKeyOutcome::Consumed
        }
        KeyCode::Char('l' | 'j') | KeyCode::Right | KeyCode::Down => {
            if !parts.is_empty() {
                lens.orbit_selected_part = (lens.orbit_selected_part + 1) % parts.len();
            }
            LensKeyOutcome::Consumed
        }
        KeyCode::Char('{' | '}') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let sec_steps = resolved
                .as_ref()
                .map_or(16_u16, |r| {
                    r.bars
                        .max(1)
                        .saturating_mul(r.time_signature.steps_per_bar().max(1) as u16)
                })
                .max(1);
            let step_inc: i32 = if key.modifiers.contains(KeyModifiers::CONTROL) {
                1
            } else {
                4
            };
            let dir: i32 = if matches!(key.code, KeyCode::Char('{')) {
                -step_inc
            } else {
                step_inc
            };
            let mut spec = effective_section_activation(project, section_id, target_node, None);
            spec.suppress = false;
            let (cur_s, cur_e) = spec.window.unwrap_or((0, sec_steps));
            let (next_s, next_e) = if key.modifiers.contains(KeyModifiers::ALT) {
                let ns =
                    (i32::from(cur_s) + dir).clamp(0, i32::from(cur_e.saturating_sub(1))) as u16;
                (ns, cur_e)
            } else {
                let ne = (i32::from(cur_e) + dir)
                    .clamp(i32::from(cur_s.saturating_add(1)), i32::from(sec_steps))
                    as u16;
                (cur_s, ne)
            };
            spec.window = if next_s == 0 && next_e >= sec_steps {
                None
            } else {
                Some((next_s, next_e))
            };
            LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                section: section_id,
                target: target_node,
                pass: None,
                activation: Some(spec),
            })
        }
        KeyCode::Enter if !parts.is_empty() => {
            LensKeyOutcome::DiveLens(parts[lens.orbit_selected_part])
        }
        KeyCode::Char('a') => LensKeyOutcome::OpenOrbitActivateRadial { section_id },
        KeyCode::Char('m') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let currently_muted = resolved
                .as_ref()
                .and_then(|r| r.mute_overrides.get(&target_node).copied())
                .unwrap_or(false);
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::mute_override(target_node, !currently_muted),
                remove: false,
            })
        }
        KeyCode::Char('s') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            if orbit.suppressed_ids.contains(&target_node) {
                LensKeyOutcome::DispatchAction(activate_orbit_part_action(
                    project,
                    section_id,
                    target_node,
                ))
            } else {
                LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                    section: section_id,
                    target: target_node,
                    pass: None,
                    activation: Some(ActivationSpec::suppressed()),
                })
            }
        }
        KeyCode::Char('[') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let mut spec = effective_section_activation(project, section_id, target_node, None);
            spec.suppress = false;
            spec.phase_offset_steps = spec
                .phase_offset_steps
                .saturating_sub(1)
                .clamp(SECTION_PHASE_MIN, SECTION_PHASE_MAX);
            LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                section: section_id,
                target: target_node,
                pass: None,
                activation: Some(spec),
            })
        }
        KeyCode::Char(']') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let mut spec = effective_section_activation(project, section_id, target_node, None);
            spec.suppress = false;
            spec.phase_offset_steps = spec
                .phase_offset_steps
                .saturating_add(1)
                .clamp(SECTION_PHASE_MIN, SECTION_PHASE_MAX);
            LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                section: section_id,
                target: target_node,
                pass: None,
                activation: Some(spec),
            })
        }
        KeyCode::Char('+' | '=') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let mut spec = effective_section_activation(project, section_id, target_node, None);
            spec.suppress = false;
            spec.transpose_semitones = spec
                .transpose_semitones
                .saturating_add(1)
                .clamp(SECTION_TRANSPOSE_MIN, SECTION_TRANSPOSE_MAX);
            LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                section: section_id,
                target: target_node,
                pass: None,
                activation: Some(spec),
            })
        }
        KeyCode::Char('-') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let mut spec = effective_section_activation(project, section_id, target_node, None);
            spec.suppress = false;
            spec.transpose_semitones = spec
                .transpose_semitones
                .saturating_sub(1)
                .clamp(SECTION_TRANSPOSE_MIN, SECTION_TRANSPOSE_MAX);
            LensKeyOutcome::DispatchAction(Action::SetSectionActivation {
                section: section_id,
                target: target_node,
                pass: None,
                activation: Some(spec),
            })
        }
        KeyCode::Char('e') => {
            if !parts.is_empty() {
                let idx = lens.orbit_selected_part;
                LensKeyOutcome::OpenOrbitPartRadial {
                    section_id,
                    part_id: parts[idx],
                    radial_target: LensHandle::OrbitPart(idx),
                }
            } else {
                LensKeyOutcome::OpenNodeSculpt {
                    node: section_id,
                    radial_target: None,
                }
            }
        }
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_phrase_bloom(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    active_section: NodeId,
    node_id: NodeId,
) -> LensKeyOutcome {
    let Some(NodeBody::Notes(ns)) = project.graph.node(node_id).map(|n| &n.body) else {
        return LensKeyOutcome::Consumed;
    };
    let resolved_sec = project.resolve_section(active_section).ok();
    let scale = resolved_sec
        .as_ref()
        .map(|r| r.scale.clone())
        .unwrap_or_else(|| project.meta.scale.clone());
    let time_sig = resolved_sec
        .as_ref()
        .map(|r| r.time_signature)
        .unwrap_or(project.meta.time_signature);

    let total_ticks = ns.total_ticks(time_sig).max(TICKS_PER_STEP);
    let stride = lens.phrase_grid_ticks.max(1);
    lens.phrase_cursor_tick %= total_ticks;

    // 1. Active `/` rational tuplet subdivision prompt (`2`, `3`, `4`, `5` splits focused span!).
    if lens.tuplet_split_prompt {
        if let KeyCode::Char(ch) = key.code {
            match ch {
                '/' => {
                    lens.tuplet_split_prompt = false;
                    return LensKeyOutcome::Consumed;
                }
                '2'..='5' => {
                    return apply_phrase_tuplet_split(
                        lens,
                        ns,
                        node_id,
                        &scale,
                        total_ticks,
                        ch as u8 - b'0',
                    );
                }
                _ => {
                    lens.tuplet_split_prompt = false;
                }
            }
        } else {
            lens.tuplet_split_prompt = false;
        }
    }

    if key.plain_char() == Some('/') {
        lens.tuplet_split_prompt = !lens.tuplet_split_prompt;
        return LensKeyOutcome::StatusToast(if lens.tuplet_split_prompt {
            "Split Span: press 2, 3, 4, or 5 (Esc cancel)".into()
        } else {
            "Cancelled tuplet split".into()
        });
    }

    if key.plain_char() == Some('a') {
        lens.compose_mode = !lens.compose_mode;
        return LensKeyOutcome::StatusToast(if lens.compose_mode {
            "Phrase Bloom: COMPOSE Mode (uiopymnbr · 1-4 dur · . dot · Esc browse)".into()
        } else {
            "Phrase Bloom: Browse Mode".into()
        });
    }

    // 2. `COMPOSE` mode (`uiopymnbr` continuation petals + `1..4` duration + `.` dotted)!
    if lens.compose_mode {
        if let Some(ch) = key.plain_char() {
            if let Some(out) = handle_compose_duration_key(lens, ch) {
                return out;
            }
            if let Some(out) = apply_compose_petal(lens, ns, node_id, &scale, total_ticks, ch) {
                return out;
            }
        }
    }

    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // 3. Browse mode `b` / `B` ghost spans toggle (note: in `compose_mode`, `'b'` was already handled above as `5th ↓`!).
    if !lens.compose_mode && matches!(key.code, KeyCode::Char('b' | 'B')) {
        lens.phrase_ghosts_visible = !lens.phrase_ghosts_visible;
        return LensKeyOutcome::StatusToast(if lens.phrase_ghosts_visible {
            "Sibling Ghost Spans: ON".into()
        } else {
            "Sibling Ghost Spans: OFF".into()
        });
    }

    // 4. Browse mode `1..7` scale-degree punch & `Shift+1..7` (`!@#$%^&`) chord degree stack!
    if !lens.compose_mode {
        if let KeyCode::Char(ch) = key.code {
            if let Some((deg, stack)) = shifted_degree_from_char(ch, shift) {
                return apply_phrase_degree_punch(
                    lens,
                    ns,
                    node_id,
                    &scale,
                    total_ticks,
                    deg,
                    stack,
                );
            }
        }
    }

    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            lens.phrase_cursor_tick =
                (lens.phrase_cursor_tick + total_ticks - (stride % total_ticks)) % total_ticks;
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            lens.phrase_cursor_tick = (lens.phrase_cursor_tick + stride) % total_ticks;
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('H'), _) | (KeyCode::Left, true) => {
            let beat = TICKS_PER_BEAT;
            lens.phrase_cursor_tick = lens.phrase_cursor_tick.saturating_sub(beat);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Right, true) => {
            let beat = TICKS_PER_BEAT;
            lens.phrase_cursor_tick = (lens.phrase_cursor_tick + beat).min(total_ticks - 1);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => {
            if lens.phrase_velocity_lane {
                return nudge_phrase_note_velocity(
                    ns,
                    node_id,
                    lens.phrase_cursor_tick,
                    PHRASE_VELOCITY_STEP,
                );
            }
            transpose_focused_phrase_span(lens, ns, node_id, &scale, total_ticks, 1, false)
        }
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => {
            if lens.phrase_velocity_lane {
                return nudge_phrase_note_velocity(
                    ns,
                    node_id,
                    lens.phrase_cursor_tick,
                    -PHRASE_VELOCITY_STEP,
                );
            }
            transpose_focused_phrase_span(lens, ns, node_id, &scale, total_ticks, -1, false)
        }
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => {
            if lens.phrase_velocity_lane {
                return nudge_phrase_note_velocity(
                    ns,
                    node_id,
                    lens.phrase_cursor_tick,
                    PHRASE_VELOCITY_COARSE_STEP,
                );
            }
            transpose_focused_phrase_span(lens, ns, node_id, &scale, total_ticks, 7, true)
        }
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => {
            if lens.phrase_velocity_lane {
                return nudge_phrase_note_velocity(
                    ns,
                    node_id,
                    lens.phrase_cursor_tick,
                    -PHRASE_VELOCITY_COARSE_STEP,
                );
            }
            transpose_focused_phrase_span(lens, ns, node_id, &scale, total_ticks, -7, true)
        }
        (KeyCode::Char('v'), _) => {
            lens.phrase_velocity_lane = !lens.phrase_velocity_lane;
            LensKeyOutcome::StatusToast(if lens.phrase_velocity_lane {
                "Phrase Bloom: Velocity Lane (k/j sculpt)".into()
            } else {
                "Phrase Bloom: Pitch Lane".into()
            })
        }
        (KeyCode::Char('='), _) => apply_phrase_tie_merge(lens, ns, node_id, total_ticks),
        (KeyCode::Char('P'), _) => apply_phrase_plr_extended(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            &scale,
            NeoRiemannianOp::Parallel,
        ),
        (KeyCode::Char('L'), _) => apply_phrase_plr_extended(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            &scale,
            NeoRiemannianOp::Leittonwechsel,
        ),
        (KeyCode::Char('R'), _) => apply_phrase_plr_extended(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            &scale,
            NeoRiemannianOp::Relative,
        ),
        (KeyCode::Char('c'), _) => {
            cycle_phrase_chord_voicing(lens, ns, node_id, &scale, total_ticks)
        }
        (KeyCode::Enter, _) => {
            let pitch = PitchSpec::Midi(lens.phrase_cursor_midi);
            if let Some(idx) = ns
                .events
                .iter()
                .position(|ev| ev.start_tick == lens.phrase_cursor_tick)
            {
                let mut events = ns.events.clone();
                events.remove(idx);
                LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
                    node: node_id,
                    events,
                    coalesce_step: None,
                })
            } else {
                let mut span = NoteSpan::new(lens.phrase_cursor_tick, stride, pitch);
                if let Some((actual, normal)) = lens.phrase_tuplet_ratio {
                    let idx = ((lens.phrase_cursor_tick / stride) % u32::from(actual)) as u8;
                    span.tuplet_group = Some(TupletGroup::new(actual, normal, idx));
                }
                LensKeyOutcome::DispatchAction(Action::SetNote {
                    node: node_id,
                    note: span,
                })
            }
        }
        (KeyCode::Char('x'), _) => {
            if let Some(idx) = find_focused_span_index(ns, lens.phrase_cursor_tick) {
                let mut events = ns.events.clone();
                events.remove(idx);
                LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
                    node: node_id,
                    events,
                    coalesce_step: None,
                })
            } else {
                LensKeyOutcome::Consumed
            }
        }
        (KeyCode::Char('e'), _) => {
            let focused_idx = find_focused_span_index(ns, lens.phrase_cursor_tick);
            let (tick, step, pitch, handle_idx) = if let Some(idx) = focused_idx {
                let ev = &ns.events[idx];
                (ev.start_tick, ev.step_index(), ev.primary_pitch(), idx)
            } else {
                (
                    lens.phrase_cursor_tick,
                    lens.phrase_step_index(),
                    PitchSpec::Midi(lens.phrase_cursor_midi),
                    0usize,
                )
            };
            LensKeyOutcome::OpenNoteSculpt {
                node: node_id,
                tick,
                step,
                pitch,
                radial_target: LensHandle::NoteEvent(handle_idx),
            }
        }
        _ => LensKeyOutcome::Consumed,
    }
}

fn nudge_phrase_note_velocity(
    ns: &cadence_core::graph::NotesSpec,
    node_id: NodeId,
    tick: u32,
    delta: f32,
) -> LensKeyOutcome {
    let Some(idx) = find_focused_span_index(ns, tick) else {
        return LensKeyOutcome::Consumed;
    };
    let mut events = ns.events.clone();
    events[idx].velocity = (events[idx].velocity + delta).clamp(0.05, 1.0);
    let step = events[idx].step_index();
    LensKeyOutcome::DispatchAction(Action::SetNotesEvents {
        node: node_id,
        events,
        coalesce_step: Some(step),
    })
}

fn handle_waveform_slice(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
    total_frames: usize,
) -> LensKeyOutcome {
    let Some(NodeBody::Sampler(sm)) = project.graph.node(node_id).map(|n| &n.body) else {
        return LensKeyOutcome::Consumed;
    };
    let slice_len = sm.slices.len();
    if slice_len > 0 {
        lens.selected_slice = lens.selected_slice.min(slice_len - 1);
    }
    let end = if sm.sample_end > 0 {
        sm.sample_end
    } else {
        total_frames
    };
    let fade_len = ((end.saturating_sub(sm.sample_start)) / 8).max(MIN_FADE_FRAMES);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    match (key.code, shift) {
        (KeyCode::Char('Z'), _) => {
            let on = lens.toggle_zero_snap();
            LensKeyOutcome::StatusToast(if on {
                "Zero-Snap: ON".into()
            } else {
                "Zero-Snap: OFF".into()
            })
        }
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            if slice_len > 0 {
                lens.selected_slice = (lens.selected_slice + slice_len - 1) % slice_len;
            } else if lens.waveform_zoom_power > 0 {
                lens.pan_waveform(-WAVEFORM_PAN_STEP);
            }
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            if slice_len > 0 {
                lens.selected_slice = (lens.selected_slice + 1) % slice_len;
            } else if lens.waveform_zoom_power > 0 {
                lens.pan_waveform(WAVEFORM_PAN_STEP);
            }
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('H'), _) | (KeyCode::Left, true) | (KeyCode::Char(','), _) => {
            lens.pan_waveform(-WAVEFORM_PAN_STEP);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('L'), _) | (KeyCode::Right, true) | (KeyCode::Char('.'), _) => {
            lens.pan_waveform(WAVEFORM_PAN_STEP);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, _) => {
            lens.waveform_zoom_power = (lens.waveform_zoom_power + 1).min(WAVEFORM_MAX_ZOOM_POWER);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('j'), _) | (KeyCode::Down, _) => {
            lens.waveform_zoom_power = lens.waveform_zoom_power.saturating_sub(1);
            if lens.waveform_zoom_power == 0 {
                lens.waveform_pan = 0.0;
            }
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('s'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::SliceTransients {
                sensitivity: WAVEFORM_TRANSIENT_SENSITIVITY,
                min_gap_ms: WAVEFORM_TRANSIENT_MIN_GAP_MS,
                max_slices: WAVEFORM_TRANSIENT_MAX_SLICES,
            },
        }),
        (KeyCode::Char('S'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::SliceGrid {
                divisions: WAVEFORM_GRID_SLICE_DIVISIONS,
                snap_zero: lens.zero_snap,
            },
        }),
        (KeyCode::Char('T'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Trim {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
            },
        }),
        (KeyCode::Char('N'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Normalize {
                target_dbfs: DEFAULT_NORMALIZE_TARGET_DBFS,
            },
        }),
        (KeyCode::Char('R'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Reverse,
        }),
        (KeyCode::Char('['), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::FadeIn {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
                fade_frames: fade_len,
            },
        }),
        (KeyCode::Char(']'), _) => LensKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::FadeOut {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
                fade_frames: fade_len,
            },
        }),
        (KeyCode::Char('e'), _) => {
            let slice_index = (slice_len > 0).then_some(lens.selected_slice);
            let radial_target = LensHandle::Slice(slice_index.unwrap_or(0));
            LensKeyOutcome::OpenSliceSculpt {
                node: node_id,
                slice_index,
                total_frames,
                radial_target,
            }
        }
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_polyrhythm_matrix(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    let Some(node) = project.graph.node(node_id) else {
        return LensKeyOutcome::Consumed;
    };
    let NodeBody::Euclidean(_) = &node.body else {
        return LensKeyOutcome::Consumed;
    };
    let specs = node.body.param_specs();
    let sel_idx = if specs.is_empty() {
        0
    } else {
        lens.selected_param = lens.selected_param.min(specs.len() - 1);
        lens.selected_param
    };
    let selected_pid = specs
        .get(sel_idx)
        .map_or(EuclidSpec::PARAM_PULSES, |s| s.id);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('['), _) if !specs.is_empty() => {
            lens.selected_param = (sel_idx + specs.len() - 1) % specs.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char(']'), _) if !specs.is_empty() => {
            lens.selected_param = (sel_idx + 1) % specs.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, EUCLID_PARAM_ROTATE),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, EUCLID_PARAM_ROTATE),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, selected_pid),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, selected_pid),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, selected_pid),
            steps: 1,
            coarse: true,
        },
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, selected_pid),
            steps: -1,
            coarse: true,
        },
        (KeyCode::Char('H'), _) | (KeyCode::Left, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, EUCLID_PARAM_STEPS),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('L'), _) | (KeyCode::Right, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, EUCLID_PARAM_STEPS),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt {
            node: node_id,
            radial_target: Some(LensHandle::Point2d(0)),
        },
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_adsr_or_curve(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    if let Some(NodeBody::Curve(curve)) = project.graph.node(node_id).map(|n| &n.body) {
        let count = curve.points.len();
        if count > 0 {
            lens.selected_breakpoint = lens.selected_breakpoint.min(count - 1);
        }
        let (vmin, vmax) = curve.domain.value_bounds();
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        return match (key.code, shift) {
            (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
                if count > 0 {
                    lens.selected_breakpoint = (lens.selected_breakpoint + count - 1) % count;
                }
                LensKeyOutcome::Consumed
            }
            (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
                if count > 0 {
                    lens.selected_breakpoint = (lens.selected_breakpoint + 1) % count;
                }
                LensKeyOutcome::Consumed
            }
            (KeyCode::Char('H'), _) | (KeyCode::Left, true) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.step_pos = (pt.step_pos - CURVE_STEP_NUDGE).max(0.0);
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('L'), _) | (KeyCode::Right, true) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.step_pos =
                    (pt.step_pos + CURVE_STEP_NUDGE).min(f32::from(curve.length_steps.max(1)));
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('k'), _) | (KeyCode::Up, false) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.value = (pt.value + CURVE_VALUE_NUDGE).clamp(vmin, vmax);
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('j'), _) | (KeyCode::Down, false) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.value = (pt.value - CURVE_VALUE_NUDGE).clamp(vmin, vmax);
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('K'), _) | (KeyCode::Up, true) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.value = (pt.value + CURVE_VALUE_COARSE_NUDGE).clamp(vmin, vmax);
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('J'), _) | (KeyCode::Down, true) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.value = (pt.value - CURVE_VALUE_COARSE_NUDGE).clamp(vmin, vmax);
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Char('s'), _) if count > 0 => {
                let mut pt = curve.points[lens.selected_breakpoint];
                pt.shape = match pt.shape {
                    SegmentShape::Hold => SegmentShape::Linear,
                    SegmentShape::Linear => SegmentShape::Smooth,
                    SegmentShape::Smooth => SegmentShape::Exp(DEFAULT_CURVE_EXP_K),
                    SegmentShape::Exp(_) => SegmentShape::Hold,
                };
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Enter, _) => {
                let next_pos = curve.points.last().map_or(0.0, |p| {
                    (p.step_pos + 2.0).min(f32::from(curve.length_steps))
                });
                LensKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: CurvePoint {
                        step_pos: next_pos,
                        value: 0.5,
                        shape: SegmentShape::Linear,
                    },
                })
            }
            (KeyCode::Char('x'), _) if count > 0 => {
                LensKeyOutcome::DispatchAction(Action::DeleteCurvePoint {
                    node: node_id,
                    index: lens.selected_breakpoint,
                })
            }
            (KeyCode::Char('e'), _) if count > 0 => LensKeyOutcome::OpenCurvePointSculpt {
                node: node_id,
                index: lens.selected_breakpoint,
                radial_target: LensHandle::Point2d(lens.selected_breakpoint),
            },
            (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt {
                node: node_id,
                radial_target: None,
            },
            _ => LensKeyOutcome::Consumed,
        };
    }

    handle_param_lens(lens, key, project, node_id)
}

fn handle_soundstage_macro(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    match project.graph.node(node_id).map(|n| &n.body) {
        Some(NodeBody::Split(_)) => handle_split_soundstage(lens, key, project, node_id),
        Some(NodeBody::Bus(bus)) if bus.role == BusRole::Master => {
            handle_master_bus_soundstage(lens, key, project, node_id)
        }
        Some(NodeBody::Bus(_)) => handle_group_bus_soundstage(lens, key, project, node_id),
        _ => handle_param_lens(lens, key, project, node_id),
    }
}

fn handle_split_soundstage(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    if key.plain_char() == Some('a') {
        return LensKeyOutcome::OpenSplitAddZoneRadial { split_id: node_id };
    }
    let zones = ordered_split_zones(project, node_id);
    if zones.is_empty() {
        return if key.plain_char() == Some('e') {
            LensKeyOutcome::OpenNodeSculpt {
                node: node_id,
                radial_target: None,
            }
        } else {
            LensKeyOutcome::Consumed
        };
    }
    lens.selected_zone = lens.selected_zone.min(zones.len() - 1);
    let wid = zones[lens.selected_zone];
    match key.code {
        KeyCode::Char('h') | KeyCode::Left => {
            lens.selected_zone = (lens.selected_zone + zones.len() - 1) % zones.len();
            LensKeyOutcome::Consumed
        }
        KeyCode::Char('l') | KeyCode::Right => {
            lens.selected_zone = (lens.selected_zone + 1) % zones.len();
            LensKeyOutcome::Consumed
        }
        KeyCode::Char('m') => {
            if let Some(w) = project.graph.wire(wid) {
                LensKeyOutcome::DispatchAction(Action::UpdateWire {
                    wire: wid,
                    payload: w.payload,
                    muted: Some(!w.muted),
                })
            } else {
                LensKeyOutcome::Consumed
            }
        }
        KeyCode::Char('e' | 'w') => LensKeyOutcome::OpenWireSculpt {
            wire: wid,
            radial_target: LensHandle::PadZone(lens.selected_zone),
        },
        KeyCode::Char('p') => project
            .graph
            .wire(wid)
            .map_or(LensKeyOutcome::Consumed, |w| {
                LensKeyOutcome::DispatchAction(Action::AuditionNode { node: Some(w.to.0) })
            }),
        KeyCode::Enter => project
            .graph
            .wire(wid)
            .map_or(LensKeyOutcome::Consumed, |w| {
                LensKeyOutcome::DiveLens(w.to.0)
            }),
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_master_bus_soundstage(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    master_id: NodeId,
) -> LensKeyOutcome {
    let slots = collect_master_mix_targets(project, master_id);
    if slots.is_empty() {
        return handle_param_lens(lens, key, project, master_id);
    }
    lens.selected_send = lens.selected_send.min(slots.len() - 1);
    let selected = slots[lens.selected_send];
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    let target_node = match selected {
        MasterMixTarget::UpstreamBus { bus_id, .. } => bus_id,
        MasterMixTarget::InlineInsert { insert_id, .. } => insert_id,
        MasterMixTarget::MasterSelf { master_id, .. } => master_id,
    };
    let primary_level_target = match selected {
        MasterMixTarget::UpstreamBus { bus_id, .. } => ParamTarget::node(bus_id, BUS_PARAM_GAIN),
        MasterMixTarget::MasterSelf { master_id, .. } => {
            ParamTarget::node(master_id, BUS_PARAM_GAIN)
        }
        MasterMixTarget::InlineInsert { insert_id, .. } => {
            let pid = project
                .graph
                .node(insert_id)
                .and_then(|n| n.body.param_specs().first().map(|s| s.id))
                .unwrap_or(ParamId(0));
            ParamTarget::node(insert_id, pid)
        }
    };
    let bus_for_pan_width = match selected {
        MasterMixTarget::UpstreamBus { bus_id, .. } => bus_id,
        MasterMixTarget::InlineInsert { bus_id, .. } => bus_id,
        MasterMixTarget::MasterSelf { master_id, .. } => master_id,
    };

    match (key.code, shift) {
        (KeyCode::Char('h'), false) | (KeyCode::Left, false) => {
            lens.selected_send = (lens.selected_send + slots.len() - 1) % slots.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), false) | (KeyCode::Right, false) => {
            lens.selected_send = (lens.selected_send + 1) % slots.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), false) | (KeyCode::Up, false) => LensKeyOutcome::NudgeParam {
            target: primary_level_target,
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), false) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: primary_level_target,
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Char('k'), true) | (KeyCode::Up, true) => {
            LensKeyOutcome::NudgeParam {
                target: primary_level_target,
                steps: 1,
                coarse: true,
            }
        }
        (KeyCode::Char('J'), _) | (KeyCode::Char('j'), true) | (KeyCode::Down, true) => {
            LensKeyOutcome::NudgeParam {
                target: primary_level_target,
                steps: -1,
                coarse: true,
            }
        }
        (KeyCode::Char('H'), _) | (KeyCode::Char('h'), true) | (KeyCode::Left, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(bus_for_pan_width, BUS_PARAM_PAN),
                steps: -1,
                coarse: false,
            }
        }
        (KeyCode::Char('L'), _) | (KeyCode::Char('l'), true) | (KeyCode::Right, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(bus_for_pan_width, BUS_PARAM_PAN),
                steps: 1,
                coarse: false,
            }
        }
        (KeyCode::Char('['), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_for_pan_width, BUS_PARAM_WIDTH),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char(']'), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_for_pan_width, BUS_PARAM_WIDTH),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('m'), false) => {
            let currently_muted = project.graph.node(target_node).is_some_and(|n| n.muted);
            LensKeyOutcome::DispatchAction(Action::SetNodeMute {
                node: target_node,
                muted: !currently_muted,
            })
        }
        (KeyCode::Char('s'), false) => {
            let currently_solo = project.graph.node(target_node).is_some_and(|n| n.solo);
            LensKeyOutcome::DispatchAction(Action::SetNodeSolo {
                node: target_node,
                solo: !currently_solo,
            })
        }
        (KeyCode::Enter, _) => match selected {
            MasterMixTarget::UpstreamBus { bus_id, .. } => LensKeyOutcome::DiveLens(bus_id),
            MasterMixTarget::InlineInsert { insert_id, .. } => LensKeyOutcome::DiveLens(insert_id),
            MasterMixTarget::MasterSelf { .. } => LensKeyOutcome::Consumed,
        },
        (KeyCode::Char('e'), false) => match selected {
            MasterMixTarget::UpstreamBus {
                bus_id,
                strip_index,
            } => LensKeyOutcome::OpenBusMixRadial {
                bus_id,
                allow_dive: true,
                radial_target: LensHandle::BusStrip(strip_index),
            },
            MasterMixTarget::InlineInsert {
                insert_id,
                strip_index,
                insert_index,
                ..
            } => LensKeyOutcome::OpenInlineInsertRadial {
                insert_id,
                radial_target: LensHandle::BusInsert {
                    strip: Some(strip_index),
                    insert: insert_index,
                },
            },
            MasterMixTarget::MasterSelf {
                master_id,
                strip_index,
            } => LensKeyOutcome::OpenMasterMixRadial {
                master_id,
                radial_target: LensHandle::BusStrip(strip_index),
            },
        },
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_group_bus_soundstage(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    bus_id: NodeId,
) -> LensKeyOutcome {
    let targets = collect_bus_mix_targets(project, bus_id);
    if targets.is_empty() {
        return handle_param_lens(lens, key, project, bus_id);
    }
    lens.selected_send = lens.selected_send.min(targets.len() - 1);
    let selected = targets[lens.selected_send];
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    let level_target = match selected {
        BusMixTarget::Feeder { wire_id, .. } | BusMixTarget::AuxSend { wire_id, .. } => {
            ParamTarget::wire(wire_id, WIRE_PARAM_AMOUNT)
        }
        BusMixTarget::BusSelf(nid) => ParamTarget::node(nid, BUS_PARAM_GAIN),
        BusMixTarget::InlineInsert { insert_id, .. } => {
            let pid = project
                .graph
                .node(insert_id)
                .and_then(|n| n.body.param_specs().first().map(|s| s.id))
                .unwrap_or(ParamId(0));
            ParamTarget::node(insert_id, pid)
        }
    };

    match (key.code, shift) {
        (KeyCode::Char('h'), false) | (KeyCode::Left, false) => {
            lens.selected_send = (lens.selected_send + targets.len() - 1) % targets.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), false) | (KeyCode::Right, false) => {
            lens.selected_send = (lens.selected_send + 1) % targets.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), false) | (KeyCode::Up, false) => LensKeyOutcome::NudgeParam {
            target: level_target,
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), false) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: level_target,
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Char('k'), true) | (KeyCode::Up, true) => {
            LensKeyOutcome::NudgeParam {
                target: level_target,
                steps: 1,
                coarse: true,
            }
        }
        (KeyCode::Char('J'), _) | (KeyCode::Char('j'), true) | (KeyCode::Down, true) => {
            LensKeyOutcome::NudgeParam {
                target: level_target,
                steps: -1,
                coarse: true,
            }
        }
        (KeyCode::Char('H'), _) | (KeyCode::Char('h'), true) | (KeyCode::Left, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(bus_id, BUS_PARAM_PAN),
                steps: -1,
                coarse: false,
            }
        }
        (KeyCode::Char('L'), _) | (KeyCode::Char('l'), true) | (KeyCode::Right, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(bus_id, BUS_PARAM_PAN),
                steps: 1,
                coarse: false,
            }
        }
        (KeyCode::Char('['), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, BUS_PARAM_WIDTH),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char(']'), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, BUS_PARAM_WIDTH),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('m'), false) => match selected {
            BusMixTarget::Feeder { source_node, .. } => {
                let muted = project.graph.node(source_node).is_some_and(|n| n.muted);
                LensKeyOutcome::DispatchAction(Action::SetNodeMute {
                    node: source_node,
                    muted: !muted,
                })
            }
            BusMixTarget::BusSelf(nid) => {
                let muted = project.graph.node(nid).is_some_and(|n| n.muted);
                LensKeyOutcome::DispatchAction(Action::SetNodeMute {
                    node: nid,
                    muted: !muted,
                })
            }
            BusMixTarget::InlineInsert { insert_id, .. } => {
                let muted = project.graph.node(insert_id).is_some_and(|n| n.muted);
                LensKeyOutcome::DispatchAction(Action::SetNodeMute {
                    node: insert_id,
                    muted: !muted,
                })
            }
            BusMixTarget::AuxSend { wire_id, .. } => {
                project
                    .graph
                    .wire(wire_id)
                    .map_or(LensKeyOutcome::Consumed, |w| {
                        LensKeyOutcome::DispatchAction(Action::UpdateWire {
                            wire: wire_id,
                            payload: w.payload,
                            muted: Some(!w.muted),
                        })
                    })
            }
        },
        (KeyCode::Char('s'), false) => {
            let solo_node = match selected {
                BusMixTarget::Feeder { source_node, .. } => source_node,
                BusMixTarget::BusSelf(nid) => nid,
                BusMixTarget::InlineInsert { insert_id, .. } => insert_id,
                BusMixTarget::AuxSend { target_node, .. } => target_node,
            };
            let solo = project.graph.node(solo_node).is_some_and(|n| n.solo);
            LensKeyOutcome::DispatchAction(Action::SetNodeSolo {
                node: solo_node,
                solo: !solo,
            })
        }
        (KeyCode::Enter, _) => match selected {
            BusMixTarget::Feeder { source_node, .. } => LensKeyOutcome::DiveLens(source_node),
            BusMixTarget::InlineInsert { insert_id, .. } => LensKeyOutcome::DiveLens(insert_id),
            BusMixTarget::AuxSend { target_node, .. } => LensKeyOutcome::DiveLens(target_node),
            BusMixTarget::BusSelf(_) => LensKeyOutcome::Consumed,
        },
        (KeyCode::Char('w'), false) => match selected {
            BusMixTarget::Feeder { wire_id, .. } => {
                let f_idx = targets
                    .iter()
                    .take(lens.selected_send)
                    .filter(|t| matches!(t, BusMixTarget::Feeder { .. }))
                    .count();
                LensKeyOutcome::OpenWireSculpt {
                    wire: wire_id,
                    radial_target: LensHandle::BusFeeder(f_idx),
                }
            }
            BusMixTarget::AuxSend {
                wire_id,
                target_node,
            } => {
                let s_idx = targets
                    .iter()
                    .take(lens.selected_send)
                    .filter(|t| matches!(t, BusMixTarget::AuxSend { .. }))
                    .count();
                LensKeyOutcome::OpenAuxSendRadial {
                    bus_id,
                    wire_id,
                    target_node,
                    radial_target: LensHandle::SendBar(s_idx),
                }
            }
            BusMixTarget::InlineInsert { insert_id, index } => {
                LensKeyOutcome::OpenInlineInsertRadial {
                    insert_id,
                    radial_target: LensHandle::BusInsert {
                        strip: None,
                        insert: index,
                    },
                }
            }
            BusMixTarget::BusSelf(nid) => LensKeyOutcome::OpenBusMixRadial {
                bus_id: nid,
                allow_dive: false,
                radial_target: LensHandle::BusCore,
            },
        },
        (KeyCode::Char('e'), false) => match selected {
            BusMixTarget::Feeder {
                wire_id,
                source_node,
            } => {
                let f_idx = targets
                    .iter()
                    .take(lens.selected_send)
                    .filter(|t| matches!(t, BusMixTarget::Feeder { .. }))
                    .count();
                LensKeyOutcome::OpenBusFeederRadial {
                    wire_id,
                    source_node,
                    radial_target: LensHandle::BusFeeder(f_idx),
                }
            }
            BusMixTarget::BusSelf(nid) => LensKeyOutcome::OpenBusMixRadial {
                bus_id: nid,
                allow_dive: false,
                radial_target: LensHandle::BusCore,
            },
            BusMixTarget::InlineInsert { insert_id, index } => {
                LensKeyOutcome::OpenInlineInsertRadial {
                    insert_id,
                    radial_target: LensHandle::BusInsert {
                        strip: None,
                        insert: index,
                    },
                }
            }
            BusMixTarget::AuxSend {
                wire_id,
                target_node,
            } => {
                let s_idx = targets
                    .iter()
                    .take(lens.selected_send)
                    .filter(|t| matches!(t, BusMixTarget::AuxSend { .. }))
                    .count();
                LensKeyOutcome::OpenAuxSendRadial {
                    bus_id,
                    wire_id,
                    target_node,
                    radial_target: LensHandle::SendBar(s_idx),
                }
            }
        },
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_param_lens(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    let specs = project
        .graph
        .node(node_id)
        .map(|n| n.body.param_specs())
        .unwrap_or(&[]);
    if specs.is_empty() {
        return if key.plain_char() == Some('e') {
            LensKeyOutcome::OpenNodeSculpt {
                node: node_id,
                radial_target: None,
            }
        } else {
            LensKeyOutcome::Consumed
        };
    }
    lens.selected_param = lens.selected_param.min(specs.len() - 1);
    let pid = specs[lens.selected_param].id;
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            lens.selected_param = (lens.selected_param + specs.len() - 1) % specs.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            lens.selected_param = (lens.selected_param + 1) % specs.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: 1,
            coarse: true,
        },
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: -1,
            coarse: true,
        },
        (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt {
            node: node_id,
            radial_target: Some(LensHandle::Point2d(0)),
        },
        _ => LensKeyOutcome::Consumed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::collect_master_console_buses;
    use crate::{App, KeySequence, KeyStep, MemoryHostIo, WorkspaceMode};
    use cadence_core::graph::demo::canonical_open_graph_project;
    use std::sync::Arc;

    fn send_keys(app: &mut App, strokes: &[&str]) {
        let steps: Vec<_> = strokes.iter().copied().map(KeyStep::stroke).collect();
        let seq = KeySequence::from_steps(steps).expect("valid key sequence");
        let _ = app.handle_key_sequence(&seq);
    }

    fn find_node(app: &App, name: &str) -> NodeId {
        app.project()
            .graph
            .nodes()
            .values()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("missing node '{name}'"))
            .id
    }

    fn bus_spec(app: &App, id: NodeId) -> cadence_core::graph::BusSpec {
        match app.project().graph.node(id).map(|n| &n.body) {
            Some(NodeBody::Bus(b)) => b.clone(),
            other => panic!("expected Bus for {id}, got {other:?}"),
        }
    }

    #[test]
    fn master_soundstage_cycles_buses_inserts_sculpts_and_dives_with_stack() {
        let project = canonical_open_graph_project();
        let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
        let master = app.project().graph.master_bus_id().unwrap();
        let drums_bus = find_node(&app, "Drums Bus");
        let synth_bus = find_node(&app, "Synth Bus");
        let hall_return = find_node(&app, "Hall Return");
        let synth_duck = find_node(&app, "Synth Duck");

        let buses = collect_master_console_buses(app.project(), master);
        assert!(buses.contains(&drums_bus));
        assert!(buses.contains(&synth_bus));
        assert!(buses.contains(&hall_return));
        assert_eq!(buses.last().copied(), Some(master));

        let master_slots = collect_master_mix_targets(app.project(), master);
        assert!(
            master_slots.iter().any(|s| matches!(
                s,
                MasterMixTarget::InlineInsert { insert_id, .. } if *insert_id == synth_duck
            )),
            "Synth Duck inline insert must be a first-class focusable slot on Master"
        );

        app.starfield_mut().set_zoom(1.35);
        app.starfield_mut().pan_by(42.0, -18.0);
        let expected_pan_x = app.starfield().pan_x;
        let expected_pan_y = app.starfield().pan_y;
        app.commit_center(master);
        assert!(app.dive_active_lens());
        assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
        assert_eq!(app.starfield().lens_stack.len(), 1);
        assert_eq!(app.lens().selected_send, 0);

        send_keys(&mut app, &["l"]);
        assert_eq!(app.lens().selected_send, 1);
        let sel_bus = buses[1];
        let before = bus_spec(&app, sel_bus);

        send_keys(&mut app, &["k", "Shift+l", "]", "m", "s"]);
        let after = bus_spec(&app, sel_bus);
        assert!(after.gain > before.gain);
        assert!(after.pan > before.pan);
        assert!(after.width > before.width);
        assert!(app.project().graph.node(sel_bus).unwrap().muted);
        assert!(app.project().graph.node(sel_bus).unwrap().solo);

        send_keys(&mut app, &["Shift+j", "Shift+h", "[", "m", "s"]);
        let after_rev = bus_spec(&app, sel_bus);
        assert!(after_rev.gain < after.gain);
        assert!(after_rev.pan < after.pan);
        assert!(after_rev.width < after.width);
        assert!(!app.project().graph.node(sel_bus).unwrap().muted);
        assert!(!app.project().graph.node(sel_bus).unwrap().solo);

        send_keys(&mut app, &["Enter"]);
        assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
        assert_eq!(app.starfield().lens_stack.len(), 2);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(sel_bus)
        );

        send_keys(&mut app, &["Backspace"]);
        assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
        assert_eq!(app.starfield().lens_stack.len(), 1);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(master)
        );

        send_keys(&mut app, &["Backspace"]);
        assert_eq!(app.workspace_mode(), WorkspaceMode::Map);
        assert_eq!(app.starfield().lens_stack.len(), 0);
        assert!((app.starfield().cam_zoom - 1.35).abs() < 1e-5);
        assert!((app.starfield().pan_x - expected_pan_x).abs() < 1e-5);
        assert!((app.starfield().pan_y - expected_pan_y).abs() < 1e-5);
    }

    #[test]
    fn group_bus_soundstage_cycles_feeders_self_inserts_and_sends_and_dives() {
        let project = canonical_open_graph_project();
        let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
        let synth_bus = find_node(&app, "Synth Bus");
        let poly_vca = find_node(&app, "Poly VCA");
        let synth_duck = find_node(&app, "Synth Duck");
        let hall_return = find_node(&app, "Hall Return");

        let targets = collect_bus_mix_targets(app.project(), synth_bus);
        assert!(
            matches!(targets.first(), Some(BusMixTarget::Feeder { source_node, .. }) if *source_node == poly_vca),
            "expected Poly VCA feeder first: {targets:?}"
        );
        let self_idx = targets
            .iter()
            .position(|t| *t == BusMixTarget::BusSelf(synth_bus))
            .expect("BusSelf lane present");
        let ins_idx = targets
            .iter()
            .position(
                |t| matches!(t, BusMixTarget::InlineInsert { insert_id, .. } if *insert_id == synth_duck),
            )
            .expect("Synth Duck InlineInsert lane present");
        let send_idx = targets
            .iter()
            .position(|t| matches!(t, BusMixTarget::AuxSend { target_node, .. } if *target_node == hall_return))
            .expect("Hall Return AuxSend lane present");
        assert!(self_idx < ins_idx && ins_idx < send_idx);
        let BusMixTarget::AuxSend {
            wire_id: send_wire, ..
        } = targets[send_idx]
        else {
            unreachable!();
        };

        app.commit_center(synth_bus);
        assert!(app.dive_active_lens());
        assert_eq!(app.lens().selected_send, 0);

        send_keys(&mut app, &["m", "s"]);
        assert!(app.project().graph.node(poly_vca).unwrap().muted);
        assert!(app.project().graph.node(poly_vca).unwrap().solo);
        send_keys(&mut app, &["m", "s"]);
        assert!(!app.project().graph.node(poly_vca).unwrap().muted);
        assert!(!app.project().graph.node(poly_vca).unwrap().solo);

        for _ in 0..self_idx {
            send_keys(&mut app, &["l"]);
        }
        assert_eq!(app.lens().selected_send, self_idx);
        let gain_before = bus_spec(&app, synth_bus).gain;
        send_keys(&mut app, &["k"]);
        assert!(bus_spec(&app, synth_bus).gain > gain_before);

        for _ in self_idx..ins_idx {
            send_keys(&mut app, &["l"]);
        }
        assert_eq!(app.lens().selected_send, ins_idx);
        send_keys(&mut app, &["Enter"]);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(synth_duck),
            "Enter on InlineInsert must dive straight into FX Lens"
        );
        send_keys(&mut app, &["Backspace"]);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(synth_bus)
        );

        app.lens_mut().selected_send = send_idx;
        let send_before = app
            .project()
            .graph
            .wire(send_wire)
            .unwrap()
            .read_param_norm(WIRE_PARAM_AMOUNT)
            .unwrap();
        send_keys(&mut app, &["k", "m"]);
        let send_wire_after = app.project().graph.wire(send_wire).unwrap();
        let send_after = send_wire_after.read_param_norm(WIRE_PARAM_AMOUNT).unwrap();
        assert!(send_after > send_before);
        assert!(send_wire_after.muted);

        app.lens_mut().selected_send = 0;
        send_keys(&mut app, &["Enter"]);
        assert_eq!(app.starfield().lens_stack.len(), 2);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(poly_vca)
        );

        send_keys(&mut app, &["Backspace"]);
        assert_eq!(app.starfield().lens_stack.len(), 1);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(synth_bus)
        );
    }
}
