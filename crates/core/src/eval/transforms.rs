//! Execution semantics for all 16 atomic [`TransformOp`] operators (`Transpose`, `Fold`, `Arp`,
//! `Follow`, `Velocity`, `TimeScale`, `Swing`, `Rotate`, `Reverse`, `Ratchet`, `Degrade`,
//! `Every`, `Mask`, `Shape`, `Concat`, `Stack`).

use super::control::{evaluate_control_node, resolve_node_param_denorm, sample_harmony_degrees};
use super::events::{
    evaluate_node_raw, event_node_period_depth, sort_eval_events, upstream_control_source,
    upstream_event_source, EvalEvent, EventEvalEnv, MAX_EVENT_DAG_DEPTH,
};
use super::transforms_pitch::{apply_follow_to_pitch, eval_arp, fold_pitch, transpose_pitch};
use crate::evaluate::det_hash;
use crate::graph::{
    CurveDomain, InPort, NodeBody, NodeId, ParamId, ProjectGraph, TransformOp, MAX_RATCHET,
};
use crate::music::{MAX_GATE_STEPS, MIN_GATE_STEPS};
use anyhow::{ensure, Result};

#[inline]
fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Least-common-multiple period in 16th-note steps (quantized at 1/16th of a step for triplets).
pub(crate) fn lcm_period(a: f64, b: f64) -> f64 {
    let qa = (a * 12.0).round().max(1.0) as u64;
    let qb = (b * 12.0).round().max(1.0) as u64;
    let g = gcd_u64(qa, qb);
    let lcm_q = qa.saturating_div(g).saturating_mul(qb);
    ((lcm_q as f64) / 12.0).clamp(0.25, 8_192.0)
}

pub(crate) fn apply_swing_window(
    events: Vec<EvalEvent>,
    swing_amount: f32,
    win_start: f64,
    win_end: f64,
) -> Vec<EvalEvent> {
    let shift = f64::from(swing_amount.clamp(0.0, 0.5));
    events
        .into_iter()
        .filter_map(|mut ev| {
            let step_idx = ev.step_pos.floor() as i64;
            if step_idx.rem_euclid(2) == 1 {
                ev.step_pos += shift;
            }
            (ev.step_pos >= win_start - 1e-9 && ev.step_pos < win_end - 1e-9).then_some(ev)
        })
        .collect()
}

/// Exhaustively evaluate any of the 16 [`TransformOp`] operators over `[win_start, win_end)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_transform_op(
    graph: &ProjectGraph,
    node_id: NodeId,
    op: &TransformOp,
    main_id: NodeId,
    env: &EventEvalEnv<'_>,
    win_start: f64,
    win_end: f64,
    depth: usize,
) -> Result<Vec<EvalEvent>> {
    ensure!(
        depth <= MAX_EVENT_DAG_DEPTH,
        "Transform nesting exceeds {MAX_EVENT_DAG_DEPTH}"
    );
    if win_end <= win_start {
        return Ok(Vec::new());
    }

    // Notice: when inside `Every { op }`, `node.body` is `Every`, not `op`; `read_op_param` checks
    // whether `node_id` actually carries `op`'s own parameter table before querying live modulation.
    let direct_node_op = matches!(
        graph.node(node_id).map(|n| &n.body),
        Some(NodeBody::Transform(top)) if std::mem::discriminant(top) == std::mem::discriminant(op)
            && !matches!(op, TransformOp::Every { .. })
    );

    match op {
        TransformOp::Transpose { amount, mode } => {
            let mut events = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            for ev in &mut events {
                let amt = if direct_node_op {
                    resolve_node_param_denorm(
                        graph,
                        node_id,
                        ParamId(0),
                        &env.control_ctx(ev.step_pos),
                    )
                    .map_or(*amount, |v| v.round() as i16)
                } else {
                    *amount
                };
                transpose_pitch(&mut ev.pitch, amt, *mode, env.scale);
            }
            Ok(events)
        }

        TransformOp::Fold {
            low_midi,
            high_midi,
        } => {
            let mut events = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            for ev in &mut events {
                let cctx = env.control_ctx(ev.step_pos);
                let (lo, hi) = if direct_node_op {
                    let l = resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx)
                        .map_or(*low_midi, |v| v.round().clamp(0.0, 127.0) as u8);
                    let h = resolve_node_param_denorm(graph, node_id, ParamId(1), &cctx)
                        .map_or(*high_midi, |v| v.round().clamp(0.0, 127.0) as u8);
                    (l.min(h), l.max(h))
                } else {
                    ((*low_midi).min(*high_midi), (*low_midi).max(*high_midi))
                };
                let harmony = env.harmony_at(graph, ev.step_pos);
                fold_pitch(&mut ev.pitch, lo, hi, env.scale, harmony);
            }
            Ok(events)
        }

        TransformOp::Arp {
            mode,
            rate_div,
            octaves,
            gate,
        } => eval_arp(
            graph,
            node_id,
            direct_node_op,
            *mode,
            *rate_div,
            *octaves,
            *gate,
            main_id,
            env,
            win_start,
            win_end,
            depth,
        ),

        TransformOp::Follow { voice_lead } => {
            let mut events = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            let side_ctl =
                upstream_control_source(graph, node_id, InPort::SideIn).or(env.harmony_source);
            let Some(ctl_id) = side_ctl else {
                return Ok(events);
            };
            for ev in &mut events {
                let cctx = env.control_ctx(ev.step_pos);
                let lead = if direct_node_op {
                    resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx)
                        .map_or(*voice_lead, |v| v >= 0.5)
                } else {
                    *voice_lead
                };
                let deg_shift = sample_harmony_degrees(graph, ctl_id, &cctx);
                apply_follow_to_pitch(&mut ev.pitch, deg_shift, lead, env.scale);
            }
            Ok(events)
        }

        TransformOp::Velocity { scale } => {
            let mut events = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            for ev in &mut events {
                let factor = if direct_node_op {
                    resolve_node_param_denorm(
                        graph,
                        node_id,
                        ParamId(0),
                        &env.control_ctx(ev.step_pos),
                    )
                    .unwrap_or(*scale)
                } else {
                    *scale
                }
                .clamp(0.0, 2.0);
                ev.velocity = (ev.velocity * factor).clamp(0.0, 1.0);
            }
            Ok(events)
        }

        TransformOp::TimeScale { num, den } => {
            let rate = f64::from((*num).max(1)) / f64::from((*den).max(1));
            let src_events =
                evaluate_node_raw(graph, main_id, env, win_start * rate, win_end * rate, depth)?;
            let mut out = Vec::with_capacity(src_events.len());
            for mut ev in src_events {
                ev.step_pos /= rate;
                ev.gate = (ev.gate / (rate as f32)).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
                if ev.step_pos >= win_start - 1e-9 && ev.step_pos < win_end - 1e-9 {
                    out.push(ev);
                }
            }
            Ok(out)
        }

        TransformOp::Swing { amount } => {
            let raw =
                evaluate_node_raw(graph, main_id, env, win_start - 0.6, win_end + 0.1, depth)?;
            let mut out = Vec::with_capacity(raw.len());
            for mut ev in raw {
                let step_idx = ev.step_pos.floor() as i64;
                if step_idx.rem_euclid(2) == 1 {
                    let eff_amt = if direct_node_op {
                        resolve_node_param_denorm(
                            graph,
                            node_id,
                            ParamId(0),
                            &env.control_ctx(ev.step_pos),
                        )
                        .unwrap_or(*amount)
                    } else {
                        *amount
                    }
                    .clamp(0.0, 0.5);
                    ev.step_pos += f64::from(eff_amt);
                }
                if ev.step_pos >= win_start - 1e-9 && ev.step_pos < win_end - 1e-9 {
                    out.push(ev);
                }
            }
            sort_eval_events(&mut out);
            Ok(out)
        }

        TransformOp::Rotate { steps } => {
            let mid_ctx = env.control_ctx(win_start);
            let shift = if direct_node_op {
                resolve_node_param_denorm(graph, node_id, ParamId(0), &mid_ctx)
                    .map_or(f64::from(*steps), |v| {
                        f64::from(v.round().clamp(-64.0, 64.0))
                    })
            } else {
                f64::from(*steps)
            };
            let mut events = evaluate_node_raw(
                graph,
                main_id,
                env,
                win_start - shift,
                win_end - shift,
                depth,
            )?;
            for ev in &mut events {
                ev.step_pos += shift;
            }
            Ok(events)
        }

        TransformOp::Reverse => {
            let period = event_node_period_depth(graph, main_id, depth)?.max(1.0);
            let step_unit = period.min(1.0);
            let first_cycle = (win_start / period).floor() as i64;
            let last_cycle = ((win_end - 1e-9) / period).floor() as i64;
            let mut out = Vec::new();
            for c in first_cycle..=last_cycle {
                let c_start = (c as f64) * period;
                let c_end = c_start + period;
                let cycle_events = evaluate_node_raw(graph, main_id, env, c_start, c_end, depth)?;
                for mut ev in cycle_events {
                    let rel = (ev.step_pos - c_start).clamp(0.0, period - 1e-9);
                    let rev_rel = ((period - step_unit) - rel).rem_euclid(period);
                    ev.step_pos = c_start + rev_rel;
                    if ev.step_pos >= win_start - 1e-9 && ev.step_pos < win_end - 1e-9 {
                        out.push(ev);
                    }
                }
            }
            sort_eval_events(&mut out);
            Ok(out)
        }

        TransformOp::Ratchet { count, decay } => {
            let raw = evaluate_node_raw(graph, main_id, env, win_start - 1.0, win_end, depth)?;
            let mut out = Vec::new();
            for ev in raw {
                let cctx = env.control_ctx(ev.step_pos);
                let n = if direct_node_op {
                    resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx)
                        .map_or(*count, |v| v.round().clamp(1.0, MAX_RATCHET as f32) as u8)
                } else {
                    (*count).clamp(1, MAX_RATCHET)
                };
                let dec = if direct_node_op {
                    resolve_node_param_denorm(graph, node_id, ParamId(1), &cctx)
                        .unwrap_or(*decay)
                        .clamp(-1.0, 1.0)
                } else {
                    (*decay).clamp(-1.0, 1.0)
                };
                if n <= 1 {
                    if ev.step_pos >= win_start - 1e-9 && ev.step_pos < win_end - 1e-9 {
                        out.push(ev);
                    }
                    continue;
                }
                let span = 1.0 / f64::from(n);
                let sub_gate = (ev.gate / f32::from(n)).clamp(MIN_GATE_STEPS, MAX_GATE_STEPS);
                for k in 0..n {
                    let pos = ev.step_pos + f64::from(k) * span;
                    if pos < win_start - 1e-9 || pos >= win_end - 1e-9 {
                        continue;
                    }
                    let t = f32::from(k) / f32::from(n);
                    let vel_scale = if dec >= 0.0 {
                        (1.0 - dec * t).clamp(0.05, 1.0)
                    } else {
                        (1.0 + dec * (1.0 - t)).clamp(0.05, 1.0)
                    };
                    out.push(EvalEvent {
                        step_pos: pos,
                        gate: sub_gate,
                        pitch: ev.pitch.clone(),
                        velocity: (ev.velocity * vel_scale).clamp(0.01, 1.0),
                        slide: ev.slide && (k + 1 == n),
                        locks: ev.locks.clone(),
                        source_node: ev.source_node,
                    });
                }
            }
            sort_eval_events(&mut out);
            Ok(out)
        }

        TransformOp::Degrade { prob, seed } => {
            let mut raw = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            sort_eval_events(&mut raw);
            let mut out = Vec::with_capacity(raw.len());
            for (ord, ev) in raw.into_iter().enumerate() {
                let cctx = env.control_ctx(ev.step_pos);
                let eff_prob = if direct_node_op {
                    resolve_node_param_denorm(graph, node_id, ParamId(0), &cctx).unwrap_or(*prob)
                } else {
                    *prob
                }
                .clamp(0.0, 1.0);
                let eff_seed = if direct_node_op {
                    resolve_node_param_denorm(graph, node_id, ParamId(1), &cctx)
                        .map_or(*seed, |v| v.round().max(0.0) as u32)
                } else {
                    *seed
                };
                if eff_prob >= 1.0
                    || (eff_prob > 0.0
                        && det_hash(
                            eff_seed,
                            node_id.get(),
                            ev.step_pos.floor() as i64,
                            ord as u32,
                        ) < eff_prob)
                {
                    out.push(ev);
                }
            }
            Ok(out)
        }

        TransformOp::Every {
            period,
            cycle_hit,
            op: inner,
        } => {
            let main_p = event_node_period_depth(graph, main_id, depth)?.max(1.0);
            let per = i64::from((*period).max(1));
            let hit = (*cycle_hit).clamp(1, (*period).max(1));
            let first_cycle = (win_start / main_p).floor() as i64;
            let last_cycle = ((win_end - 1e-9) / main_p).floor() as i64;
            let mut out = Vec::new();
            for c in first_cycle..=last_cycle {
                let c_start = ((c as f64) * main_p).max(win_start);
                let c_end = (((c + 1) as f64) * main_p).min(win_end);
                if c_end <= c_start {
                    continue;
                }
                let pass_one_based = (c.rem_euclid(per) as u8) + 1;
                let mut slice = if pass_one_based == hit {
                    apply_transform_op(
                        graph,
                        node_id,
                        inner,
                        main_id,
                        env,
                        c_start,
                        c_end,
                        depth + 1,
                    )?
                } else {
                    evaluate_node_raw(graph, main_id, env, c_start, c_end, depth)?
                };
                out.append(&mut slice);
            }
            sort_eval_events(&mut out);
            Ok(out)
        }

        TransformOp::Mask => {
            let main_events = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) else {
                return Ok(main_events);
            };
            let side_events = evaluate_node_raw(
                graph,
                side_id,
                env,
                win_start - f64::from(MAX_GATE_STEPS),
                win_end,
                depth,
            )?;
            let out = main_events
                .into_iter()
                .filter(|m| {
                    side_events.iter().any(|s| {
                        let span = f64::from(s.gate).max(0.25);
                        m.step_pos >= s.step_pos - 1e-6 && m.step_pos < s.step_pos + span - 1e-6
                    })
                })
                .collect();
            Ok(out)
        }

        TransformOp::Shape => {
            let mut main_events =
                evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            let Some(side_id) = upstream_control_source(graph, node_id, InPort::SideIn) else {
                return Ok(main_events);
            };
            let is_bipolar_src = match graph.node(side_id).map(|n| &n.body) {
                Some(NodeBody::Curve(c)) => c.domain == CurveDomain::Bipolar,
                Some(NodeBody::Macro(m)) => m.bipolar,
                Some(NodeBody::Lfo(l)) => l.bipolar,
                _ => false,
            };
            for ev in &mut main_events {
                let raw = evaluate_control_node(graph, side_id, &env.control_ctx(ev.step_pos));
                let unipolar = if is_bipolar_src {
                    ((raw + 1.0) * 0.5).clamp(0.0, 1.0)
                } else {
                    raw.clamp(0.0, 1.0)
                };
                ev.velocity = (ev.velocity * unipolar).clamp(0.01, 1.0);
            }
            Ok(main_events)
        }

        TransformOp::Concat => {
            let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) else {
                return evaluate_node_raw(graph, main_id, env, win_start, win_end, depth);
            };
            let p_a = event_node_period_depth(graph, main_id, depth)?.max(1.0);
            let p_b = event_node_period_depth(graph, side_id, depth)?.max(1.0);
            let p_tot = p_a + p_b;
            let first_cycle = (win_start / p_tot).floor() as i64;
            let last_cycle = ((win_end - 1e-9) / p_tot).floor() as i64;
            let mut out = Vec::new();

            for c in first_cycle..=last_cycle {
                let base_tot = (c as f64) * p_tot;
                let a_win_lo = win_start.max(base_tot);
                let a_win_hi = win_end.min(base_tot + p_a);
                if a_win_hi > a_win_lo {
                    let shift_a = (c as f64) * p_b;
                    let evs_a = evaluate_node_raw(
                        graph,
                        main_id,
                        env,
                        a_win_lo - shift_a,
                        a_win_hi - shift_a,
                        depth,
                    )?;
                    for mut ev in evs_a {
                        ev.step_pos += shift_a;
                        out.push(ev);
                    }
                }

                let b_start = base_tot + p_a;
                let b_win_lo = win_start.max(b_start);
                let b_win_hi = win_end.min(base_tot + p_tot);
                if b_win_hi > b_win_lo {
                    let shift_b = ((c + 1) as f64) * p_a;
                    let evs_b = evaluate_node_raw(
                        graph,
                        side_id,
                        env,
                        b_win_lo - shift_b,
                        b_win_hi - shift_b,
                        depth,
                    )?;
                    for mut ev in evs_b {
                        ev.step_pos += shift_b;
                        out.push(ev);
                    }
                }
            }
            sort_eval_events(&mut out);
            Ok(out)
        }

        TransformOp::Stack => {
            let mut out = evaluate_node_raw(graph, main_id, env, win_start, win_end, depth)?;
            if let Some(side_id) = upstream_event_source(graph, node_id, InPort::SideIn) {
                let mut side = evaluate_node_raw(graph, side_id, env, win_start, win_end, depth)?;
                out.append(&mut side);
                sort_eval_events(&mut out);
            }
            Ok(out)
        }
    }
}
