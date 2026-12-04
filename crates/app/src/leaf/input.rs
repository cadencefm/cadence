//! Per-mode keyboard handlers for docked Leaf Drawers (`PianoRoll`, `EnsembleStave`,
//! `Curve`, `Waveform`, `SplitStrip`, `ConsoleStrip`, and `MacroStrip`).

use super::{LeafController, LeafMode};
use crate::action::{Action, SampleBufferOp};
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use cadence_core::dsp::DEFAULT_NORMALIZE_TARGET_DBFS;
use cadence_core::graph::{
    CurvePoint, MacroSpec, NodeBody, NodeId, NoteSpan, ParamId, ParamTarget, PitchSpec, Project,
    SegmentShape, WireId,
};
use cadence_core::midi_map::MidiTarget;

#[derive(Clone, Debug, PartialEq)]
pub enum LeafKeyOutcome {
    Consumed,
    Passthrough,
    CloseDrawer,
    FocusCluster,
    CommitCenter(NodeId),
    OpenNodeSculpt(NodeId),
    OpenWireSculpt(WireId),
    AuditionPad(NodeId),
    OpenNoteSculpt {
        node: NodeId,
        step: u16,
        pitch: PitchSpec,
    },
    OpenCurvePointSculpt {
        node: NodeId,
        index: usize,
    },
    OpenSliceSculpt {
        node: NodeId,
        slice_index: Option<usize>,
        total_frames: usize,
    },
    DispatchAction(Action),
    NudgeParam {
        target: ParamTarget,
        steps: i32,
        coarse: bool,
    },
    NudgeCurvePoint {
        node: NodeId,
        index: usize,
        steps: i32,
        coarse: bool,
    },
    NudgeCurvePointStep {
        node: NodeId,
        index: usize,
        delta_steps: f32,
    },
}

/// True when `key` is a global leader or transport/overlay shortcut that non-text
/// Studio Docks must always pass through to the workspace router.
#[inline]
pub fn is_global_leader_passthrough(key: KeyEvent) -> bool {
    key.is_space()
        || key.is_ctrl_shift_p()
        || key.is_ctrl_shift_j()
        || matches!(
            key.plain_char(),
            Some('g' | 't' | 'c' | ';' | ':' | '?' | 'u' | 'U')
        )
}

pub fn handle_leaf_key(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    center_id: NodeId,
    sample_frames: Option<usize>,
) -> LeafKeyOutcome {
    if key.code == KeyCode::Tab {
        return LeafKeyOutcome::FocusCluster;
    }
    if key.code == KeyCode::Esc || key.plain_char() == Some('o') {
        return LeafKeyOutcome::CloseDrawer;
    }
    if !leaf.is_text_entry() && is_global_leader_passthrough(key) {
        return LeafKeyOutcome::Passthrough;
    }

    let Some(mode) = leaf.active_mode(project, center_id) else {
        return LeafKeyOutcome::CloseDrawer;
    };
    match mode {
        LeafMode::PianoRoll(nid) => handle_piano_roll(leaf, key, project, nid),
        LeafMode::EnsembleStave(sec_id) => handle_ensemble(leaf, key, project, sec_id),
        LeafMode::Curve(nid) => handle_curve(leaf, key, project, nid),
        LeafMode::Waveform(nid) => {
            handle_waveform(leaf, key, project, nid, sample_frames.unwrap_or(48_000))
        }
        LeafMode::SplitStrip(nid) => handle_split_strip(leaf, key, project, nid),
        LeafMode::ConsoleStrip => handle_console(leaf, key, project),
        LeafMode::MacroStrip => handle_macro_strip(leaf, key, project),
    }
}

fn handle_piano_roll(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LeafKeyOutcome {
    let len = match project.graph.node(node_id).map(|n| &n.body) {
        Some(NodeBody::Notes(ns)) => ns.total_steps(project.meta.time_signature).max(1),
        Some(NodeBody::Euclidean(eu)) => u16::from(eu.steps.max(1)),
        _ => 16,
    };
    leaf.cursor_step = leaf.cursor_step.min(len - 1);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            leaf.cursor_step = (leaf.cursor_step + len - 1) % len;
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            leaf.cursor_step = (leaf.cursor_step + 1) % len;
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('H'), _) | (KeyCode::Left, true) => {
            leaf.cursor_step = leaf.cursor_step.saturating_sub(4);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('L'), _) | (KeyCode::Right, true) => {
            leaf.cursor_step = (leaf.cursor_step + 4).min(len - 1);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => {
            leaf.cursor_midi = (leaf.cursor_midi + 1).min(127);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => {
            leaf.cursor_midi = leaf.cursor_midi.saturating_sub(1);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => {
            leaf.cursor_midi = leaf.cursor_midi.saturating_add(12).min(127);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => {
            leaf.cursor_midi = leaf.cursor_midi.saturating_sub(12);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Enter, _) => {
            let Some(NodeBody::Notes(ns)) = project.graph.node(node_id).map(|n| &n.body) else {
                return LeafKeyOutcome::OpenNodeSculpt(node_id);
            };
            let pitch = PitchSpec::Midi(leaf.cursor_midi);
            if ns
                .events
                .iter()
                .any(|ev| ev.step_index() == leaf.cursor_step && ev.primary_pitch() == pitch)
            {
                LeafKeyOutcome::DispatchAction(Action::DeleteNote {
                    node: node_id,
                    step: leaf.cursor_step,
                    pitch: Some(pitch),
                })
            } else {
                LeafKeyOutcome::DispatchAction(Action::SetNote {
                    node: node_id,
                    note: NoteSpan::at_step(leaf.cursor_step, pitch),
                })
            }
        }
        (KeyCode::Char('x'), _) | (KeyCode::Backspace, _) => {
            LeafKeyOutcome::DispatchAction(Action::DeleteNote {
                node: node_id,
                step: leaf.cursor_step,
                pitch: None,
            })
        }
        (KeyCode::Char('e'), _) => {
            if let Some(NodeBody::Notes(ns)) = project.graph.node(node_id).map(|n| &n.body) {
                let target_pitch = ns
                    .events
                    .iter()
                    .find(|ev| {
                        ev.step_index() == leaf.cursor_step
                            && ev.primary_pitch() == PitchSpec::Midi(leaf.cursor_midi)
                    })
                    .or_else(|| {
                        ns.events
                            .iter()
                            .find(|ev| ev.step_index() == leaf.cursor_step)
                    })
                    .map_or(PitchSpec::Midi(leaf.cursor_midi), NoteSpan::primary_pitch);
                LeafKeyOutcome::OpenNoteSculpt {
                    node: node_id,
                    step: leaf.cursor_step,
                    pitch: target_pitch,
                }
            } else {
                LeafKeyOutcome::OpenNodeSculpt(node_id)
            }
        }
        _ => LeafKeyOutcome::Consumed,
    }
}

fn handle_ensemble(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    section_id: NodeId,
) -> LeafKeyOutcome {
    let gens = LeafController::section_stave_generators(project, section_id);
    if gens.is_empty() {
        return if key.plain_char() == Some('e') {
            LeafKeyOutcome::OpenNodeSculpt(section_id)
        } else {
            LeafKeyOutcome::Consumed
        };
    }
    leaf.cursor_lane = leaf.cursor_lane.min(gens.len() - 1);
    let active_gen = gens[leaf.cursor_lane];
    match key.code {
        KeyCode::Char('k') | KeyCode::Up => {
            leaf.cursor_lane = leaf.cursor_lane.saturating_sub(1);
            LeafKeyOutcome::Consumed
        }
        KeyCode::Char('j') | KeyCode::Down => {
            leaf.cursor_lane = (leaf.cursor_lane + 1).min(gens.len() - 1);
            LeafKeyOutcome::Consumed
        }
        _ => handle_piano_roll(leaf, key, project, active_gen),
    }
}

fn handle_curve(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
) -> LeafKeyOutcome {
    if let Some(NodeBody::Curve(curve)) = project.graph.node(node_id).map(|n| &n.body) {
        let count = curve.points.len();
        if count > 0 {
            leaf.selected_point = leaf.selected_point.min(count - 1);
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        return match (key.code, shift) {
            (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
                if count > 0 {
                    leaf.selected_point = (leaf.selected_point + count - 1) % count;
                }
                LeafKeyOutcome::Consumed
            }
            (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
                if count > 0 {
                    leaf.selected_point = (leaf.selected_point + 1) % count;
                }
                LeafKeyOutcome::Consumed
            }
            (KeyCode::Char('H'), _) | (KeyCode::Left, true) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePointStep {
                    node: node_id,
                    index: leaf.selected_point,
                    delta_steps: -0.5,
                }
            }
            (KeyCode::Char('L'), _) | (KeyCode::Right, true) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePointStep {
                    node: node_id,
                    index: leaf.selected_point,
                    delta_steps: 0.5,
                }
            }
            (KeyCode::Char('k'), _) | (KeyCode::Up, false) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePoint {
                    node: node_id,
                    index: leaf.selected_point,
                    steps: 1,
                    coarse: false,
                }
            }
            (KeyCode::Char('j'), _) | (KeyCode::Down, false) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePoint {
                    node: node_id,
                    index: leaf.selected_point,
                    steps: -1,
                    coarse: false,
                }
            }
            (KeyCode::Char('K'), _) | (KeyCode::Up, true) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePoint {
                    node: node_id,
                    index: leaf.selected_point,
                    steps: 1,
                    coarse: true,
                }
            }
            (KeyCode::Char('J'), _) | (KeyCode::Down, true) if count > 0 => {
                LeafKeyOutcome::NudgeCurvePoint {
                    node: node_id,
                    index: leaf.selected_point,
                    steps: -1,
                    coarse: true,
                }
            }
            (KeyCode::Char('s'), _) if count > 0 => {
                let mut pt = curve.points[leaf.selected_point];
                pt.shape = match pt.shape {
                    SegmentShape::Hold => SegmentShape::Linear,
                    SegmentShape::Linear => SegmentShape::Smooth,
                    SegmentShape::Smooth => SegmentShape::Exp(2.5),
                    SegmentShape::Exp(_) => SegmentShape::Hold,
                };
                LeafKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: pt,
                })
            }
            (KeyCode::Enter, _) => {
                let next_pos = curve.points.last().map_or(0.0, |p| {
                    (p.step_pos + 2.0).min(f32::from(curve.length_steps))
                });
                LeafKeyOutcome::DispatchAction(Action::SetCurvePoint {
                    node: node_id,
                    point: CurvePoint {
                        step_pos: next_pos,
                        value: 0.5,
                        shape: SegmentShape::Linear,
                    },
                })
            }
            (KeyCode::Char('x'), _) | (KeyCode::Backspace, _) if count > 0 => {
                LeafKeyOutcome::DispatchAction(Action::DeleteCurvePoint {
                    node: node_id,
                    index: leaf.selected_point,
                })
            }
            (KeyCode::Char('e'), _) if count > 0 => LeafKeyOutcome::OpenCurvePointSculpt {
                node: node_id,
                index: leaf.selected_point,
            },
            (KeyCode::Char('e'), _) => LeafKeyOutcome::OpenNodeSculpt(node_id),
            _ => LeafKeyOutcome::Consumed,
        };
    }

    let specs = project
        .graph
        .node(node_id)
        .map(|n| n.body.param_specs())
        .unwrap_or(&[]);
    if specs.is_empty() {
        return LeafKeyOutcome::Consumed;
    }
    leaf.selected_curve_param = leaf.selected_curve_param.min(specs.len() - 1);
    let pid = specs[leaf.selected_curve_param].id;
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            leaf.selected_curve_param = (leaf.selected_curve_param + specs.len() - 1) % specs.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            leaf.selected_curve_param = (leaf.selected_curve_param + 1) % specs.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: 1,
            coarse: true,
        },
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(node_id, pid),
            steps: -1,
            coarse: true,
        },
        (KeyCode::Backspace, _) => LeafKeyOutcome::DispatchAction(Action::ResetParam {
            target: ParamTarget::node(node_id, pid),
        }),
        (KeyCode::Char('e'), _) => LeafKeyOutcome::OpenNodeSculpt(node_id),
        _ => LeafKeyOutcome::Consumed,
    }
}

fn handle_waveform(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    node_id: NodeId,
    total_frames: usize,
) -> LeafKeyOutcome {
    let Some(NodeBody::Sampler(sm)) = project.graph.node(node_id).map(|n| &n.body) else {
        return LeafKeyOutcome::Consumed;
    };
    let slice_len = sm.slices.len();
    if slice_len > 0 {
        leaf.selected_slice = leaf.selected_slice.min(slice_len - 1);
    }
    let end = if sm.sample_end > 0 {
        sm.sample_end
    } else {
        total_frames
    };
    let fade_len = ((end.saturating_sub(sm.sample_start)) / 8).max(16);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            if slice_len > 0 {
                leaf.selected_slice = (leaf.selected_slice + slice_len - 1) % slice_len;
                leaf.ensure_frame_visible(sm.slices[leaf.selected_slice].frame, total_frames);
            } else if leaf.zoom_power > 0 {
                leaf.pan_waveform(-0.12);
            }
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            if slice_len > 0 {
                leaf.selected_slice = (leaf.selected_slice + 1) % slice_len;
                leaf.ensure_frame_visible(sm.slices[leaf.selected_slice].frame, total_frames);
            } else if leaf.zoom_power > 0 {
                leaf.pan_waveform(0.12);
            }
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('H'), _) | (KeyCode::Left, true) | (KeyCode::Char(','), _) => {
            leaf.pan_waveform(-0.12);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('L'), _) | (KeyCode::Right, true) | (KeyCode::Char('.'), _) => {
            leaf.pan_waveform(0.12);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, _) => {
            leaf.zoom_power = (leaf.zoom_power + 1).min(6);
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('j'), _) | (KeyCode::Down, _) => {
            leaf.zoom_power = leaf.zoom_power.saturating_sub(1);
            if leaf.zoom_power == 0 {
                leaf.waveform_pan = 0.0;
            }
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('s'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::SliceTransients {
                sensitivity: 0.55,
                min_gap_ms: 50.0,
                max_slices: 16,
            },
        }),
        (KeyCode::Char('S'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::SliceGrid {
                divisions: 8,
                snap_zero: true,
            },
        }),
        (KeyCode::Char('T'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Trim {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
            },
        }),
        (KeyCode::Char('N'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Normalize {
                target_dbfs: DEFAULT_NORMALIZE_TARGET_DBFS,
            },
        }),
        (KeyCode::Char('R'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::Reverse,
        }),
        (KeyCode::Char('['), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::FadeIn {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
                fade_frames: fade_len,
            },
        }),
        (KeyCode::Char(']'), _) => LeafKeyOutcome::DispatchAction(Action::ProcessSample {
            node: node_id,
            operation: SampleBufferOp::FadeOut {
                start_frame: sm.sample_start,
                end_frame: end.max(sm.sample_start + 1),
                fade_frames: fade_len,
            },
        }),
        (KeyCode::Char('e'), _) => LeafKeyOutcome::OpenSliceSculpt {
            node: node_id,
            slice_index: (slice_len > 0).then_some(leaf.selected_slice),
            total_frames,
        },
        _ => LeafKeyOutcome::Consumed,
    }
}

fn handle_split_strip(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
    split_id: NodeId,
) -> LeafKeyOutcome {
    let zones = LeafController::ordered_split_zones(project, split_id);
    if zones.is_empty() {
        return LeafKeyOutcome::Consumed;
    }
    leaf.selected_split_zone = leaf.selected_split_zone.min(zones.len() - 1);
    let wid = zones[leaf.selected_split_zone];
    let Some(wire) = project.graph.wire(wid) else {
        return LeafKeyOutcome::Consumed;
    };
    let target_node = wire.to.0;
    match key.code {
        KeyCode::Char('h') | KeyCode::Left => {
            leaf.selected_split_zone = (leaf.selected_split_zone + zones.len() - 1) % zones.len();
            LeafKeyOutcome::Consumed
        }
        KeyCode::Char('l') | KeyCode::Right => {
            leaf.selected_split_zone = (leaf.selected_split_zone + 1) % zones.len();
            LeafKeyOutcome::Consumed
        }
        KeyCode::Char('m') => LeafKeyOutcome::DispatchAction(Action::UpdateWire {
            wire: wid,
            payload: wire.payload,
            muted: Some(!wire.muted),
        }),
        KeyCode::Enter => LeafKeyOutcome::CommitCenter(target_node),
        KeyCode::Char('e') | KeyCode::Char('w') => LeafKeyOutcome::OpenWireSculpt(wid),
        KeyCode::Char('p') | KeyCode::Char('v') => LeafKeyOutcome::AuditionPad(target_node),
        _ => LeafKeyOutcome::Consumed,
    }
}

fn handle_console(leaf: &mut LeafController, key: KeyEvent, project: &Project) -> LeafKeyOutcome {
    let buses = LeafController::ordered_buses(project);
    if buses.is_empty() {
        return LeafKeyOutcome::Consumed;
    }
    leaf.selected_bus = leaf.selected_bus.min(buses.len() - 1);
    let bus_id = buses[leaf.selected_bus];
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            leaf.selected_bus = (leaf.selected_bus + buses.len() - 1) % buses.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            leaf.selected_bus = (leaf.selected_bus + 1) % buses.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, ParamId(0)),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, ParamId(0)),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, ParamId(0)),
            steps: 1,
            coarse: true,
        },
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(bus_id, ParamId(0)),
            steps: -1,
            coarse: true,
        },
        (KeyCode::Char('m'), _) => {
            let cur = project.graph.node(bus_id).is_some_and(|n| n.muted);
            LeafKeyOutcome::DispatchAction(Action::SetNodeMute {
                node: bus_id,
                muted: !cur,
            })
        }
        (KeyCode::Char('s'), _) => {
            let cur = project.graph.node(bus_id).is_some_and(|n| n.solo);
            LeafKeyOutcome::DispatchAction(Action::SetNodeSolo {
                node: bus_id,
                solo: !cur,
            })
        }
        (KeyCode::Enter, _) => LeafKeyOutcome::CommitCenter(bus_id),
        (KeyCode::Char('e'), _) => LeafKeyOutcome::OpenNodeSculpt(bus_id),
        _ => LeafKeyOutcome::Consumed,
    }
}

fn handle_macro_strip(
    leaf: &mut LeafController,
    key: KeyEvent,
    project: &Project,
) -> LeafKeyOutcome {
    let macros = LeafController::ordered_macros(project);
    if key.code == KeyCode::Char('n') {
        let next_idx = macros.len() + 1;
        return LeafKeyOutcome::DispatchAction(Action::CreateNode {
            name: format!("Macro {next_idx}"),
            body: NodeBody::Macro(MacroSpec::default()),
            group: None,
        });
    }
    if macros.is_empty() {
        return LeafKeyOutcome::Consumed;
    }
    leaf.selected_macro = leaf.selected_macro.min(macros.len() - 1);
    let macro_id = macros[leaf.selected_macro];
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, shift) {
        (KeyCode::Char('h'), _) | (KeyCode::Left, false) => {
            leaf.selected_macro = (leaf.selected_macro + macros.len() - 1) % macros.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('l'), _) | (KeyCode::Right, false) => {
            leaf.selected_macro = (leaf.selected_macro + 1) % macros.len();
            LeafKeyOutcome::Consumed
        }
        (KeyCode::Char('k'), _) | (KeyCode::Up, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
            steps: 1,
            coarse: false,
        },
        (KeyCode::Char('j'), _) | (KeyCode::Down, false) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
            steps: -1,
            coarse: false,
        },
        (KeyCode::Char('K'), _) | (KeyCode::Up, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
            steps: 1,
            coarse: true,
        },
        (KeyCode::Char('J'), _) | (KeyCode::Down, true) => LeafKeyOutcome::NudgeParam {
            target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
            steps: -1,
            coarse: true,
        },
        (KeyCode::Backspace, _) => LeafKeyOutcome::DispatchAction(Action::ResetParam {
            target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
        }),
        (KeyCode::Char('i'), _) => LeafKeyOutcome::DispatchAction(Action::ArmMidiLearn {
            target: Some(MidiTarget::Param {
                target: ParamTarget::node(macro_id, MacroSpec::PARAM_VALUE),
            }),
        }),
        (KeyCode::Enter, _) => LeafKeyOutcome::CommitCenter(macro_id),
        (KeyCode::Char('e'), _) => LeafKeyOutcome::OpenNodeSculpt(macro_id),
        _ => LeafKeyOutcome::Consumed,
    }
}
