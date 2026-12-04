//! Pitch-domain and arpeggiator helpers (`Arp`, `Transpose`, `Fold`, `Follow`)
//! composed by [`super::transforms::apply_transform_op`].

use super::control::resolve_node_param_denorm;
use super::det_hash;
use super::events::{evaluate_port_input_raw, EvalEvent, EvalPitch, EventEvalEnv};
use crate::graph::{ArpMode, InPort, NodeId, ParamId, ProjectGraph, ScaleSpec, TransposeMode};
use crate::music::{midi_to_degree, MAX_GATE_STEPS, MIN_GATE_STEPS};
use anyhow::Result;

#[allow(clippy::too_many_arguments)]
pub(super) fn eval_arp(
    graph: &ProjectGraph,
    node_id: NodeId,
    direct_node_op: bool,
    base_mode: ArpMode,
    base_rate_div: u8,
    base_octaves: u8,
    base_gate: f32,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    let upstream = evaluate_port_input_raw(
        graph,
        node_id,
        InPort::MainIn,
        env,
        win_start - f64::from(MAX_GATE_STEPS),
        win_end,
        depth,
    )?;
    if upstream.is_empty() {
        return Ok(Vec::new());
    }

    let c0 = env.control_ctx(win_start);
    let rate_div = if direct_node_op {
        resolve_node_param_denorm(graph, node_id, ParamId(1), &c0)
            .map_or(base_rate_div, |v| v.round().clamp(1.0, 16.0) as u8)
    } else {
        base_rate_div.clamp(1, 16)
    };
    let tick_span = 1.0 / f64::from(rate_div.max(1));
    let first_tick = (win_start / tick_span).floor() as i64;
    let last_tick = ((win_end - 1e-9) / tick_span).floor() as i64;

    let mut out = Vec::new();
    for tick_idx in first_tick..=last_tick {
        let pos = (tick_idx as f64) * tick_span;
        if pos < win_start - 1e-9 || pos >= win_end - 1e-9 {
            continue;
        }
        let active: Vec<&EvalEvent> = upstream
            .iter()
            .filter(|ev| pos >= ev.step_pos - 1e-6 && pos < ev.step_pos + f64::from(ev.gate) - 1e-6)
            .collect();
        if active.is_empty() {
            continue;
        }

        let cctx = env.control_ctx(pos);
        let mode = if direct_node_op {
            resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx).map_or(base_mode, |v| {
                match v.round() as usize {
                    1 => ArpMode::Down,
                    2 => ArpMode::UpDown,
                    3 => ArpMode::Random,
                    _ => ArpMode::Up,
                }
            })
        } else {
            base_mode
        };
        let octaves = if direct_node_op {
            resolve_node_param_denorm(graph, node_id, ParamId(2), &cctx)
                .map_or(base_octaves, |v| v.round().clamp(1.0, 4.0) as u8)
        } else {
            base_octaves.clamp(1, 4)
        };
        let gate = if direct_node_op {
            resolve_node_param_denorm(graph, node_id, ParamId(3), &cctx).unwrap_or(base_gate)
        } else {
            base_gate
        }
        .clamp(MIN_GATE_STEPS, 4.0);

        let harmony = env.harmony_at(graph, pos);
        let mut pool: Vec<(u8, f32, &EvalEvent)> = Vec::new();
        let mut trigger_template: Option<&EvalEvent> = None;

        for &ev in &active {
            match ev.pitch.resolve_tones(env.scale, harmony) {
                Some(tones) => {
                    for base_m in tones {
                        for oct in 0..octaves {
                            let m = (u16::from(base_m) + u16::from(oct) * 12).min(127) as u8;
                            pool.push((m, ev.velocity, ev));
                        }
                    }
                }
                None => {
                    trigger_template = Some(ev);
                }
            }
        }

        if pool.is_empty() {
            if let Some(tpl) = trigger_template {
                out.push(EvalEvent {
                    step_pos: pos,
                    gate,
                    pitch: EvalPitch::Trigger,
                    velocity: tpl.velocity,
                    slide: false,
                    locks: tpl.locks.clone(),
                    source_node: tpl.source_node,
                });
            }
            continue;
        }

        pool.sort_by_key(|&(m, _, _)| m);
        pool.dedup_by_key(|&mut (m, _, _)| m);
        let n = pool.len();
        let chosen_idx = match mode {
            ArpMode::Up => tick_idx.rem_euclid(n as i64) as usize,
            ArpMode::Down => (n - 1) - (tick_idx.rem_euclid(n as i64) as usize),
            ArpMode::UpDown => {
                if n <= 2 {
                    tick_idx.rem_euclid(n as i64) as usize
                } else {
                    let cycle = (2 * n - 2) as i64;
                    let pos_in_cycle = tick_idx.rem_euclid(cycle) as usize;
                    if pos_in_cycle < n {
                        pos_in_cycle
                    } else {
                        2 * n - 2 - pos_in_cycle
                    }
                }
            }
            ArpMode::Random => {
                let h = det_hash(0, node_id.get(), tick_idx, 0xA270);
                ((h * (n as f32)).floor() as usize).min(n - 1)
            }
        };

        let (midi, vel, src_ev) = pool[chosen_idx];
        out.push(EvalEvent {
            step_pos: pos,
            gate,
            pitch: EvalPitch::Midi(i16::from(midi)),
            velocity: vel,
            slide: false,
            locks: src_ev.locks.clone(),
            source_node: src_ev.source_node,
        });
    }
    Ok(out)
}

pub(super) fn transpose_pitch(
    pitch: &mut EvalPitch,
    amount: i16,
    mode: TransposeMode,
    scale: &ScaleSpec,
) {
    if amount == 0 {
        return;
    }
    match (pitch, mode) {
        (EvalPitch::Trigger, _) => {}
        (EvalPitch::Midi(m), TransposeMode::Semitones) => {
            *m = m.saturating_add(amount).clamp(0, 127);
        }
        (EvalPitch::Midi(m), TransposeMode::Degrees) => {
            let cur = (*m).clamp(0, 127) as u8;
            let (deg, acc) = midi_to_degree(scale.root_midi, &scale.intervals, cur, 0);
            let next = scale.degree_to_midi(deg.saturating_add(amount), acc, 0);
            *m = i16::from(next);
        }
        (
            EvalPitch::Degree {
                semitone_offset, ..
            },
            TransposeMode::Semitones,
        ) => {
            *semitone_offset = semitone_offset.saturating_add(amount);
        }
        (EvalPitch::Degree { degree, .. }, TransposeMode::Degrees) => {
            *degree = degree.saturating_add(amount);
        }
        (EvalPitch::Voices(tones), TransposeMode::Semitones) => {
            for t in tones {
                *t = (i32::from(*t) + i32::from(amount)).clamp(0, 127) as u8;
            }
        }
        (EvalPitch::Voices(tones), TransposeMode::Degrees) => {
            for t in tones {
                let (deg, acc) = midi_to_degree(scale.root_midi, &scale.intervals, *t, 0);
                *t = scale.degree_to_midi(deg.saturating_add(amount), acc, 0);
            }
        }
        (EvalPitch::Chord(items), mode) => {
            for item in items {
                transpose_pitch(item, amount, mode, scale);
            }
        }
    }
}

fn fold_midi_into_range(midi: u8, lo: u8, hi: u8) -> u8 {
    if lo >= hi {
        return lo;
    }
    let mut m = i32::from(midi);
    let lo_i = i32::from(lo);
    let hi_i = i32::from(hi);
    while m < lo_i {
        m += 12;
    }
    while m > hi_i {
        if m - 12 >= lo_i {
            m -= 12;
        } else {
            break;
        }
    }
    m.clamp(lo_i, hi_i) as u8
}

pub(super) fn fold_pitch(pitch: &mut EvalPitch, lo: u8, hi: u8, scale: &ScaleSpec, harmony: i16) {
    let Some(tones) = pitch.resolve_tones(scale, harmony) else {
        return;
    };
    if tones.len() == 1 {
        *pitch = EvalPitch::Midi(i16::from(fold_midi_into_range(tones[0], lo, hi)));
    } else {
        let mut folded: Vec<u8> = tones
            .into_iter()
            .map(|t| fold_midi_into_range(t, lo, hi))
            .collect();
        folded.sort_unstable();
        folded.dedup();
        *pitch = EvalPitch::Voices(folded);
    }
}

pub(super) fn apply_follow_to_pitch(
    pitch: &mut EvalPitch,
    deg_shift: i16,
    voice_lead: bool,
    scale: &ScaleSpec,
) {
    if !voice_lead {
        pitch.apply_harmony_shift(deg_shift);
        return;
    }

    let has_degree = match pitch {
        EvalPitch::Degree { .. } => true,
        EvalPitch::Chord(items) => items.iter().any(|p| matches!(p, EvalPitch::Degree { .. })),
        _ => false,
    };
    if !has_degree {
        return;
    }
    let Some(orig_tones) = pitch.resolve_tones(scale, 0) else {
        return;
    };
    let Some(shifted_tones) = pitch.resolve_tones(scale, deg_shift) else {
        return;
    };
    if orig_tones.is_empty() || shifted_tones.is_empty() {
        return;
    }
    let centroid: f32 =
        orig_tones.iter().map(|&m| f32::from(m)).sum::<f32>() / (orig_tones.len() as f32);

    let mut led: Vec<u8> = shifted_tones
        .into_iter()
        .map(|m| {
            let mut best = i32::from(m);
            let mut best_dist = (best as f32 - centroid).abs();
            for oct in -4..=4 {
                let cand = i32::from(m) + oct * 12;
                if (0..=127).contains(&cand) {
                    let dist = (cand as f32 - centroid).abs();
                    if dist < best_dist {
                        best = cand;
                        best_dist = dist;
                    }
                }
            }
            best as u8
        })
        .collect();
    led.sort_unstable();
    led.dedup();
    if led.len() == 1 {
        *pitch = EvalPitch::Midi(i16::from(led[0]));
    } else {
        *pitch = EvalPitch::Voices(led);
    }
}
