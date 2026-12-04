//! Strict Option A Lens keyboard handlers with complete input firewall against background Map pan/zoom/roam.

use super::{
    collect_bus_mix_targets, collect_master_console_buses, lens_kind_for_body, BusMixTarget,
    LensController, LensKind, BUS_PARAM_GAIN, BUS_PARAM_PAN, BUS_PARAM_WIDTH,
    PHRASE_VELOCITY_COARSE_STEP, PHRASE_VELOCITY_STEP, WAVEFORM_GRID_SLICE_DIVISIONS,
    WAVEFORM_MAX_ZOOM_POWER, WAVEFORM_PAN_STEP, WAVEFORM_TRANSIENT_MAX_SLICES,
    WAVEFORM_TRANSIENT_MIN_GAP_MS, WAVEFORM_TRANSIENT_SENSITIVITY, WIRE_PARAM_AMOUNT,
};
use crate::action::{Action, SampleBufferOp};
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use crate::leaf::LeafController;
use cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS;
use cadence_core::graph::{
    BusRole, CurvePoint, NodeBody, NodeId, NoteSpan, ParamId, ParamTarget, PitchSpec, Project,
    SectionDelta, SegmentShape, TupletGroup, WireId, MAX_CHORD_TONES, TICKS_PER_BEAT,
    TICKS_PER_STEP,
};
use cadence_core::music::{transform_midi_triad, NeoRiemannianOp};

/// Canonical Euclidean parameter IDs matching `EuclidSpec` (`Pulses`, `Steps`, `Rotate`).
const EUCLID_PARAM_PULSES: ParamId = ParamId(0);
const EUCLID_PARAM_STEPS: ParamId = ParamId(1);
const EUCLID_PARAM_ROTATE: ParamId = ParamId(2);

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
    /// Open Node Sculpt radial (`e`) anchored cleanly over the Lens.
    OpenNodeSculpt(NodeId),
    /// Open Note Sculpt radial (`e`) for a specific step/pitch inside `PhraseBloom`.
    OpenNoteSculpt {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    /// Open Curve Breakpoint radial (`e`) inside `AdsrCurve`.
    OpenCurvePointSculpt { node: NodeId, index: usize },
    /// Open Sampler Slice/Region radial (`e`) inside `WaveformSlice`.
    OpenSliceSculpt {
        node: NodeId,
        slice_index: Option<usize>,
        total_frames: usize,
    },
    /// Open Wire Sculpt radial (`e`/`w`) for a selected Split zone or Bus send.
    OpenWireSculpt(WireId),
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

/// True when `key` is a Global Leader (`Space`, `g`, lowercase `z`, `f`, `;`, `:`, `?`, `t`, `c`,
/// `u`, `U`, `C`, `Ctrl+Shift+P`, `Ctrl+Shift+J`) or Corner Moon shortcut (`Alt+1..4`, `Tab`/`Shift+Tab`).
///
/// Crucially, uppercase `Z` (`Shift+Z`) is NOT a global leader so `WaveformSlice` owns `Z`/`Shift+Z`
/// Zero-Snap cleanly while lowercase `z` stays reserved globally as the Pin & Group leader.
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
            Some('g' | 'z' | 'f' | ';' | ':' | '?' | 't' | 'u' | 'U' | 'C')
        )
}

/// Route a single [`KeyEvent`] through the active Option A Graphic Lens.
///
/// Enforces the strict Lens Input Firewall: any Map navigation, zoom (`0`, `1`, `-`, `=`),
/// or pan (`Home`, `hjkl`, `HJKL`, arrows, `[`, `]`) key not explicitly delegated to global
/// leaders is consumed locally and NEVER bleeds to the background Starfield Map.
pub fn handle_lens_key(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
    sample_frames: Option<usize>,
) -> LensKeyOutcome {
    if is_lens_global_passthrough(key) {
        return LensKeyOutcome::PassthroughGlobal;
    }

    let Some(node) = project.graph.node(node_id) else {
        return LensKeyOutcome::PopLens;
    };
    let kind = lens_kind_for_body(&node.body);

    // `Esc` or `Backspace` at top of Lens pops `lens_stack` cleanly back to exact saved Map state.
    if key.code == KeyCode::Esc {
        if kind == LensKind::PhraseBloom && lens.phrase_velocity_lane {
            lens.phrase_velocity_lane = false;
            return LensKeyOutcome::StatusToast("Phrase Bloom: Pitch Lane".into());
        }
        return LensKeyOutcome::PopLens;
    }
    if key.code == KeyCode::Backspace {
        return LensKeyOutcome::PopLens;
    }

    match kind {
        LensKind::ConductorOrbit => handle_conductor_orbit(lens, key, project, node_id),
        LensKind::PhraseBloom => handle_phrase_bloom(lens, key, project, node_id),
        LensKind::WaveformSlice => handle_waveform_slice(
            lens,
            key,
            project,
            node_id,
            sample_frames.unwrap_or(DEFAULT_UNLOADED_SAMPLE_FRAMES),
        ),
        LensKind::PolyrhythmMatrix => handle_polyrhythm_matrix(key, project, node_id),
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
    let resolved = project.resolve_section_orchestration(section_id).ok();
    let parts: Vec<NodeId> = resolved
        .as_ref()
        .map(|r| r.active_nodes.iter().copied().collect())
        .unwrap_or_default();
    if !parts.is_empty() {
        lens.orbit_selected_part = lens.orbit_selected_part.min(parts.len() - 1);
    } else {
        lens.orbit_selected_part = 0;
    }

    match key.code {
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
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::suppress(target_node),
                remove: false,
            })
        }
        KeyCode::Char('[') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let cur = resolved
                .as_ref()
                .and_then(|r| r.phase_offsets.get(&target_node).copied())
                .unwrap_or(0);
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::phase_offset(target_node, cur.saturating_sub(1)),
                remove: false,
            })
        }
        KeyCode::Char(']') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let cur = resolved
                .as_ref()
                .and_then(|r| r.phase_offsets.get(&target_node).copied())
                .unwrap_or(0);
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::phase_offset(target_node, cur.saturating_add(1)),
                remove: false,
            })
        }
        KeyCode::Char('+' | '=') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let cur = resolved
                .as_ref()
                .and_then(|r| r.transposes.get(&target_node).copied())
                .unwrap_or(0);
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::transpose(target_node, cur.saturating_add(1).clamp(-24, 24)),
                remove: false,
            })
        }
        KeyCode::Char('-') if !parts.is_empty() => {
            let target_node = parts[lens.orbit_selected_part];
            let cur = resolved
                .as_ref()
                .and_then(|r| r.transposes.get(&target_node).copied())
                .unwrap_or(0);
            LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                section: section_id,
                delta: SectionDelta::transpose(target_node, cur.saturating_sub(1).clamp(-24, 24)),
                remove: false,
            })
        }
        KeyCode::Char('e') => LensKeyOutcome::OpenNodeSculpt(section_id),
        // Strict firewall: absorb every other key so nothing bleeds to Map.
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_phrase_bloom(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LensKeyOutcome {
    let Some(NodeBody::Notes(ns)) = project.graph.node(node_id).map(|n| &n.body) else {
        return LensKeyOutcome::Consumed;
    };
    let total_ticks = ns
        .total_ticks(project.meta.time_signature)
        .max(TICKS_PER_STEP);
    let stride = lens.phrase_grid_ticks.max(1);
    lens.phrase_cursor_tick %= total_ticks;

    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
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
            lens.phrase_cursor_midi = (lens.phrase_cursor_midi + 1).min(127);
            LensKeyOutcome::Consumed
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
            lens.phrase_cursor_midi = lens.phrase_cursor_midi.saturating_sub(1);
            LensKeyOutcome::Consumed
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
            lens.phrase_cursor_midi = lens.phrase_cursor_midi.saturating_add(12).min(127);
            LensKeyOutcome::Consumed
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
            lens.phrase_cursor_midi = lens.phrase_cursor_midi.saturating_sub(12);
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('v'), _) => {
            lens.phrase_velocity_lane = !lens.phrase_velocity_lane;
            LensKeyOutcome::StatusToast(if lens.phrase_velocity_lane {
                "Phrase Bloom: Velocity Lane (k/j sculpt)".into()
            } else {
                "Phrase Bloom: Pitch Lane".into()
            })
        }
        (KeyCode::Char('2'), _) => {
            lens.set_phrase_subdivision(2);
            LensKeyOutcome::StatusToast(format!("Grid: {}", lens.phrase_grid_label()))
        }
        (KeyCode::Char('3'), _) => {
            lens.set_phrase_subdivision(3);
            LensKeyOutcome::StatusToast(format!("Grid: {}", lens.phrase_grid_label()))
        }
        (KeyCode::Char('4'), _) => {
            lens.set_phrase_subdivision(4);
            LensKeyOutcome::StatusToast(format!("Grid: {}", lens.phrase_grid_label()))
        }
        (KeyCode::Char('5'), _) => {
            lens.set_phrase_subdivision(5);
            LensKeyOutcome::StatusToast(format!("Grid: {}", lens.phrase_grid_label()))
        }
        (KeyCode::Char('='), _) => {
            // Toggle rational tie (`tie_next`) on the span at `phrase_cursor_tick`.
            if let Some(mut span) = find_span_at_tick(ns, lens.phrase_cursor_tick).cloned() {
                span.tie_next = !span.tie_next;
                LensKeyOutcome::DispatchAction(Action::SetNote {
                    node: node_id,
                    note: span,
                })
            } else {
                LensKeyOutcome::Consumed
            }
        }
        (KeyCode::Char('P'), _) => apply_phrase_plr(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            NeoRiemannianOp::Parallel,
        ),
        (KeyCode::Char('L'), _) => apply_phrase_plr(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            NeoRiemannianOp::Leittonwechsel,
        ),
        (KeyCode::Char('R'), _) => apply_phrase_plr(
            ns,
            node_id,
            lens.phrase_cursor_tick,
            NeoRiemannianOp::Relative,
        ),
        (KeyCode::Char('c'), _) => {
            // Add/stack chord tone (`cursor_midi`) onto an existing span at `phrase_cursor_tick`
            // or create a consonant major triad at `phrase_cursor_tick` if empty.
            let pitch = PitchSpec::Midi(lens.phrase_cursor_midi);
            if let Some(existing) = find_span_at_tick(ns, lens.phrase_cursor_tick) {
                let mut updated = existing.clone();
                if !updated.notes.contains(&pitch) && updated.notes.len() < MAX_CHORD_TONES {
                    updated.notes.push(pitch);
                    return LensKeyOutcome::DispatchAction(Action::Transaction {
                        actions: vec![
                            Action::DeleteNote {
                                node: node_id,
                                step: existing.step_index(),
                                pitch: Some(existing.primary_pitch()),
                            },
                            Action::SetNote {
                                node: node_id,
                                note: updated,
                            },
                        ],
                    });
                }
                LensKeyOutcome::Consumed
            } else {
                let root = lens.phrase_cursor_midi;
                let notes = vec![
                    PitchSpec::Midi(root),
                    PitchSpec::Midi(root.saturating_add(4).min(127)),
                    PitchSpec::Midi(root.saturating_add(7).min(127)),
                ];
                let mut span = NoteSpan::chord(lens.phrase_cursor_tick, stride, notes);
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
        (KeyCode::Enter, _) => {
            let pitch = PitchSpec::Midi(lens.phrase_cursor_midi);
            if ns
                .events
                .iter()
                .any(|ev| ev.start_tick == lens.phrase_cursor_tick && ev.primary_pitch() == pitch)
            {
                LensKeyOutcome::DispatchAction(Action::DeleteNote {
                    node: node_id,
                    step: lens.phrase_step_index(),
                    pitch: Some(pitch),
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
        (KeyCode::Char('x'), _) => LensKeyOutcome::DispatchAction(Action::DeleteNote {
            node: node_id,
            step: lens.phrase_step_index(),
            pitch: None,
        }),
        (KeyCode::Char('e'), _) => {
            let step = lens.phrase_step_index();
            let pitch = find_span_at_tick(ns, lens.phrase_cursor_tick)
                .or_else(|| ns.events.iter().find(|ev| ev.step_index() == step))
                .map_or(
                    PitchSpec::Midi(lens.phrase_cursor_midi),
                    NoteSpan::primary_pitch,
                );
            LensKeyOutcome::OpenNoteSculpt {
                node: node_id,
                step,
                pitch,
            }
        }
        // Strict firewall: block Map zoom (`0`/`1`/`-`) and all other unbound keys.
        _ => LensKeyOutcome::Consumed,
    }
}

fn find_span_at_tick(ns: &cadence_core::graph::NotesSpec, tick: u32) -> Option<&NoteSpan> {
    ns.events
        .iter()
        .find(|ev| ev.start_tick == tick)
        .or_else(|| {
            let step = (tick / TICKS_PER_STEP) as u16;
            ns.events.iter().find(|ev| ev.step_index() == step)
        })
}

fn nudge_phrase_note_velocity(
    ns: &cadence_core::graph::NotesSpec,
    node_id: NodeId,
    tick: u32,
    delta: f32,
) -> LensKeyOutcome {
    let Some(mut span) = find_span_at_tick(ns, tick).cloned() else {
        return LensKeyOutcome::Consumed;
    };
    span.velocity = (span.velocity + delta).clamp(0.05, 1.0);
    LensKeyOutcome::DispatchAction(Action::SetNote {
        node: node_id,
        note: span,
    })
}

fn apply_phrase_plr(
    ns: &cadence_core::graph::NotesSpec,
    node_id: NodeId,
    tick: u32,
    op: NeoRiemannianOp,
) -> LensKeyOutcome {
    let Some(existing) = find_span_at_tick(ns, tick) else {
        return LensKeyOutcome::Consumed;
    };
    let midi_notes: Vec<u8> = existing
        .notes
        .iter()
        .filter_map(|p| match *p {
            PitchSpec::Midi(m) => Some(m),
            _ => None,
        })
        .collect();
    let Some(transformed) = transform_midi_triad(&midi_notes, op) else {
        return LensKeyOutcome::StatusToast(
            "P/L/R requires a consonant Major/Minor triad at cursor".into(),
        );
    };
    let mut updated = existing.clone();
    updated.notes = transformed.into_iter().map(PitchSpec::Midi).collect();
    LensKeyOutcome::DispatchAction(Action::Transaction {
        actions: vec![
            Action::DeleteNote {
                node: node_id,
                step: existing.step_index(),
                pitch: Some(existing.primary_pitch()),
            },
            Action::SetNote {
                node: node_id,
                note: updated,
            },
        ],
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
        // `Z` (`Shift+Z`) toggles Zero-Snap strictly inside WaveformSlice; lowercase `z` stays global Pin/Group leader!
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
        (KeyCode::Char('e'), _) => LensKeyOutcome::OpenSliceSculpt {
            node: node_id,
            slice_index: (slice_len > 0).then_some(lens.selected_slice),
            total_frames,
        },
        _ => LensKeyOutcome::Consumed,
    }
}

fn handle_polyrhythm_matrix(key: KeyEvent, project: &Project, node_id: NodeId) -> LensKeyOutcome {
    let Some(NodeBody::Euclidean(_)) = project.graph.node(node_id).map(|n| &n.body) else {
        return LensKeyOutcome::Consumed;
    };
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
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
            target: ParamTarget::node(node_id, EUCLID_PARAM_PULSES),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, EUCLID_PARAM_PULSES),
            steps: -1,
            coarse: false,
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
        (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt(node_id),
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
                    SegmentShape::Smooth => SegmentShape::Exp(2.5),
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
            },
            (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt(node_id),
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
    let zones = LeafController::ordered_split_zones(project, node_id);
    if zones.is_empty() {
        return if key.plain_char() == Some('e') {
            LensKeyOutcome::OpenNodeSculpt(node_id)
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
        KeyCode::Char('e' | 'w') => LensKeyOutcome::OpenWireSculpt(wid),
        KeyCode::Char('p') => project
            .graph
            .wire(wid)
            .map_or(LensKeyOutcome::Consumed, |w| {
                LensKeyOutcome::DispatchAction(Action::AuditionNode { node: Some(w.to.0) })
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
    let buses = collect_master_console_buses(project, master_id);
    if buses.is_empty() {
        return handle_param_lens(lens, key, project, master_id);
    }
    lens.selected_send = lens.selected_send.min(buses.len() - 1);
    let target_bus = buses[lens.selected_send];
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    match (key.code, shift) {
        (KeyCode::Char('h'), false) | (KeyCode::Left, false) => {
            lens.selected_send = (lens.selected_send + buses.len() - 1) % buses.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), false) | (KeyCode::Right, false) => {
            lens.selected_send = (lens.selected_send + 1) % buses.len();
            LensKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), false) | (KeyCode::Up, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(target_bus, BUS_PARAM_GAIN),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), false) | (KeyCode::Down, false) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(target_bus, BUS_PARAM_GAIN),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Char('k'), true) | (KeyCode::Up, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(target_bus, BUS_PARAM_GAIN),
                steps: 1,
                coarse: true,
            }
        }
        (KeyCode::Char('J'), _) | (KeyCode::Char('j'), true) | (KeyCode::Down, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(target_bus, BUS_PARAM_GAIN),
                steps: -1,
                coarse: true,
            }
        }
        (KeyCode::Char('H'), _) | (KeyCode::Char('h'), true) | (KeyCode::Left, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(target_bus, BUS_PARAM_PAN),
                steps: -1,
                coarse: false,
            }
        }
        (KeyCode::Char('L'), _) | (KeyCode::Char('l'), true) | (KeyCode::Right, true) => {
            LensKeyOutcome::NudgeParam {
                target: ParamTarget::node(target_bus, BUS_PARAM_PAN),
                steps: 1,
                coarse: false,
            }
        }
        (KeyCode::Char('['), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(target_bus, BUS_PARAM_WIDTH),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char(']'), _) => LensKeyOutcome::NudgeParam {
            target: ParamTarget::node(target_bus, BUS_PARAM_WIDTH),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('m'), false) => {
            let currently_muted = project.graph.node(target_bus).is_some_and(|n| n.muted);
            LensKeyOutcome::DispatchAction(Action::SetNodeMute {
                node: target_bus,
                muted: !currently_muted,
            })
        }
        (KeyCode::Char('s'), false) => {
            let currently_solo = project.graph.node(target_bus).is_some_and(|n| n.solo);
            LensKeyOutcome::DispatchAction(Action::SetNodeSolo {
                node: target_bus,
                solo: !currently_solo,
            })
        }
        (KeyCode::Enter, _) => {
            if target_bus != master_id {
                LensKeyOutcome::DiveLens(target_bus)
            } else {
                LensKeyOutcome::Consumed
            }
        }
        (KeyCode::Char('e'), false) => LensKeyOutcome::OpenNodeSculpt(target_bus),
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
            BusMixTarget::AuxSend { target_node, .. } => LensKeyOutcome::DiveLens(target_node),
            BusMixTarget::BusSelf(_) => LensKeyOutcome::Consumed,
        },
        (KeyCode::Char('w'), false) => match selected {
            BusMixTarget::Feeder { wire_id, .. } | BusMixTarget::AuxSend { wire_id, .. } => {
                LensKeyOutcome::OpenWireSculpt(wire_id)
            }
            BusMixTarget::BusSelf(nid) => LensKeyOutcome::OpenNodeSculpt(nid),
        },
        (KeyCode::Char('e'), false) => match selected {
            BusMixTarget::Feeder { source_node, .. } => LensKeyOutcome::OpenNodeSculpt(source_node),
            BusMixTarget::BusSelf(nid) => LensKeyOutcome::OpenNodeSculpt(nid),
            BusMixTarget::AuxSend { wire_id, .. } => LensKeyOutcome::OpenWireSculpt(wire_id),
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
            LensKeyOutcome::OpenNodeSculpt(node_id)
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
        (KeyCode::Char('e'), _) => LensKeyOutcome::OpenNodeSculpt(node_id),
        _ => LensKeyOutcome::Consumed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            Some(NodeBody::Bus(b)) => *b,
            other => panic!("expected Bus for {id}, got {other:?}"),
        }
    }

    #[test]
    fn master_soundstage_cycles_buses_sculpts_gain_pan_width_mute_solo_and_dives_with_stack() {
        let project = canonical_open_graph_project();
        let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
        let master = app.project().graph.master_bus_id().unwrap();
        let drums_bus = find_node(&app, "Drums Bus");
        let synth_bus = find_node(&app, "Synth Bus");
        let hall_return = find_node(&app, "Hall Return");

        let buses = collect_master_console_buses(app.project(), master);
        assert!(buses.contains(&drums_bus));
        assert!(
            buses.contains(&synth_bus),
            "insert-chained Synth Bus -> Synth Duck -> Master must be discovered"
        );
        assert!(
            buses.contains(&hall_return),
            "insert-chained Hall Return -> Hall Reverb -> Master must be discovered"
        );
        assert_eq!(buses.last().copied(), Some(master));

        // Enter Master Out SoundstageMacro Lens with a custom saved camera state.
        app.starfield_mut().set_zoom(1.35);
        app.starfield_mut().pan_by(42.0, -18.0);
        app.commit_center(master);
        assert!(app.dive_active_lens());
        assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
        assert_eq!(app.starfield().lens_stack.len(), 1);
        assert_eq!(app.lens().selected_send, 0);

        // `l` moves selection to the second upstream bus (`buses[1]`).
        send_keys(&mut app, &["l"]);
        assert_eq!(app.lens().selected_send, 1);
        let sel_bus = buses[1];
        let before = bus_spec(&app, sel_bus);

        // `k` / `Shift+Up` sculpt Gain, `Shift+l` sculpts Pan, `]` sculpts Width, `m`/`s` toggle Mute/Solo.
        send_keys(&mut app, &["k", "Shift+l", "]", "m", "s"]);
        let after = bus_spec(&app, sel_bus);
        assert!(
            after.gain > before.gain,
            "k must raise selected bus Gain: before={} after={}",
            before.gain,
            after.gain
        );
        assert!(
            after.pan > before.pan,
            "Shift+l must pan selected bus right: before={} after={}",
            before.pan,
            after.pan
        );
        assert!(
            after.width > before.width,
            "] must widen selected bus stereo width: before={} after={}",
            before.width,
            after.width
        );
        assert!(app.project().graph.node(sel_bus).unwrap().muted);
        assert!(app.project().graph.node(sel_bus).unwrap().solo);

        // `Shift+j` coarse lowers Gain; `Shift+h` pans left; `[` narrows Width; `m`/`s` unmute/unsolo.
        send_keys(&mut app, &["Shift+j", "Shift+h", "[", "m", "s"]);
        let after_rev = bus_spec(&app, sel_bus);
        assert!(after_rev.gain < after.gain);
        assert!(after_rev.pan < after.pan);
        assert!(after_rev.width < after.width);
        assert!(!app.project().graph.node(sel_bus).unwrap().muted);
        assert!(!app.project().graph.node(sel_bus).unwrap().solo);

        // `Enter` on upstream bus dives straight into its Confluence Lens onto `lens_stack`!
        send_keys(&mut app, &["Enter"]);
        assert_eq!(app.workspace_mode(), WorkspaceMode::Lens);
        assert_eq!(app.starfield().lens_stack.len(), 2);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(sel_bus)
        );

        // `Backspace` pops straight back to `Master Out`, and a second `Backspace` restores Map camera!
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
        assert!((app.starfield().pan_x - 42.0).abs() < 1e-5);
        assert!((app.starfield().pan_y - (-18.0)).abs() < 1e-5);
    }

    #[test]
    fn group_bus_soundstage_cycles_feeders_self_and_sends_and_dives_to_feeder() {
        let project = canonical_open_graph_project();
        let mut app = App::from_project(project, Arc::new(MemoryHostIo::default()));
        let synth_bus = find_node(&app, "Synth Bus");
        let poly_vca = find_node(&app, "Poly VCA");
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
        let send_idx = targets
            .iter()
            .position(|t| matches!(t, BusMixTarget::AuxSend { target_node, .. } if *target_node == hall_return))
            .expect("Hall Return AuxSend lane present");
        let BusMixTarget::AuxSend {
            wire_id: send_wire, ..
        } = targets[send_idx]
        else {
            unreachable!();
        };

        app.commit_center(synth_bus);
        assert!(app.dive_active_lens());
        assert_eq!(app.lens().selected_send, 0);

        // On Feeder (`Poly VCA`): `m`/`s` mute/solo feeder.
        send_keys(&mut app, &["m", "s"]);
        assert!(app.project().graph.node(poly_vca).unwrap().muted);
        assert!(app.project().graph.node(poly_vca).unwrap().solo);
        send_keys(&mut app, &["m", "s"]);
        assert!(!app.project().graph.node(poly_vca).unwrap().muted);
        assert!(!app.project().graph.node(poly_vca).unwrap().solo);

        // Cycle to `BusSelf` and raise Bus Gain via `k`.
        for _ in 0..self_idx {
            send_keys(&mut app, &["l"]);
        }
        assert_eq!(app.lens().selected_send, self_idx);
        let gain_before = bus_spec(&app, synth_bus).gain;
        send_keys(&mut app, &["k"]);
        assert!(bus_spec(&app, synth_bus).gain > gain_before);

        // Cycle to `AuxSend` (`Synth Bus -> Hall Return`) and sculpt send amount via `k`, mute wire via `m`.
        for _ in self_idx..send_idx {
            send_keys(&mut app, &["l"]);
        }
        assert_eq!(app.lens().selected_send, send_idx);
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
        assert!(
            send_after > send_before,
            "k on AuxSend must raise send wire amount: before={send_before} after={send_after}"
        );
        assert!(
            send_wire_after.muted,
            "m on AuxSend must toggle send wire mute"
        );

        // Wrap back to index 0 (`Poly VCA` feeder) and press `Enter` to dive straight into `Poly VCA`!
        app.lens_mut().selected_send = 0;
        send_keys(&mut app, &["Enter"]);
        assert_eq!(app.starfield().lens_stack.len(), 2);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(poly_vca)
        );

        // `Backspace` returns cleanly to `Synth Bus`.
        send_keys(&mut app, &["Backspace"]);
        assert_eq!(app.starfield().lens_stack.len(), 1);
        assert_eq!(
            app.starfield().active_lens().map(|f| f.node_id),
            Some(synth_bus)
        );
    }
}
