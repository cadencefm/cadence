//! Parameter, Macro binding, and Leaf content (`Notes`, `Curve`, `Section` Δ, `Sampler` DSP)
//! action handlers.

use super::live_ops::apply_live_and_transport;
use crate::action::{Action, AppOutcome, ParamValueInput, SampleBufferOp};
use crate::document::CoalesceKey;
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::dsp::slice::{
    compute_waveform_peaks_window, detect_grid_slices, detect_transient_slices,
    fade_sample_buffers, normalize_sample_buffers, reverse_sample_buffers, trim_sample_buffers,
};
use cadence_core::graph::{
    CombineMode, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamSpec, ParamTarget, Project,
    WireCurve, WirePayload,
};
use cadence_core::sampler::{normalize_slices, SampleData, SampleSlice, PEAK_BINS};
use std::sync::Arc;

pub fn apply_leaf_or_live(app: &mut App, action: Action) -> Result<AppOutcome> {
    match action {
        Action::SetParam { .. }
        | Action::ResetParam { .. }
        | Action::BindParamToMacro { .. }
        | Action::AttachModulator { .. }
        | Action::SetNote { .. }
        | Action::DeleteNote { .. }
        | Action::SetCurvePoint { .. }
        | Action::DeleteCurvePoint { .. }
        | Action::SetSectionBase { .. }
        | Action::SetSectionDelta { .. }
        | Action::LoadSample { .. }
        | Action::SetSamplerRegion { .. }
        | Action::SetSamplerSlices { .. }
        | Action::ProcessSample { .. } => apply_param_and_leaf(app, action),
        other => apply_live_and_transport(app, other),
    }
}

pub fn resolve_param_spec(project: &Project, target: ParamTarget) -> Result<&'static ParamSpec> {
    match target {
        ParamTarget::Node { node, param } => project
            .graph
            .node(node)
            .and_then(|n| n.body.param_spec(param))
            .with_context(|| format!("Node {node} does not expose parameter {param}")),
        ParamTarget::Wire { wire, param } => project
            .graph
            .wire(wire)
            .and_then(|w| w.param_spec(param))
            .with_context(|| format!("Wire {wire} does not expose parameter {param}")),
    }
}

pub(crate) fn read_target_norm_in_project(p: &Project, target: ParamTarget) -> Option<f32> {
    match target {
        ParamTarget::Node { node, param } => p.graph.node(node)?.body.read_param_norm(param),
        ParamTarget::Wire { wire, param } => p.graph.wire(wire)?.read_param_norm(param),
    }
}

pub(crate) fn write_target_in_project(
    p: &mut Project,
    target: ParamTarget,
    norm: f32,
) -> Result<()> {
    let clamped = norm.clamp(0.0, 1.0);
    let ok = match target {
        ParamTarget::Node { node, param } => p
            .graph
            .node_mut(node)
            .is_some_and(|n| n.body.write_param_norm(param, clamped)),
        ParamTarget::Wire { wire, param } => p
            .graph
            .wire_mut(wire)
            .is_some_and(|w| w.write_param_norm(param, clamped)),
    };
    ensure!(ok, "Failed to write parameter target {target:?}");
    Ok(())
}

fn write_target_if_changed(p: &mut Project, target: ParamTarget, norm: f32) -> Result<bool> {
    let before = read_target_norm_in_project(p, target);
    write_target_in_project(p, target, norm)?;
    let after = read_target_norm_in_project(p, target);
    Ok(match (before, after) {
        (Some(a), Some(b)) => a.to_bits() != b.to_bits(),
        _ => true,
    })
}

fn target_in_port(p: &Project, target: ParamTarget) -> Result<(NodeId, InPort)> {
    match target {
        ParamTarget::Node { node, param } => Ok((node, InPort::Param(param))),
        ParamTarget::Wire { wire, param } => {
            let w = p.graph.wire(wire).context("Target wire does not exist")?;
            Ok((w.to.0, InPort::WireParam { wire, param }))
        }
    }
}

fn apply_param_and_leaf(app: &mut App, action: Action) -> Result<AppOutcome> {
    let mut out = AppOutcome::default();
    match action {
        Action::SetParam { target, value } => {
            let spec = resolve_param_spec(app.doc.project(), target)?;
            let norm = match value {
                ParamValueInput::Norm(n) => {
                    ensure!(
                        n.is_finite() && (0.0..=1.0).contains(&n),
                        "Normalized parameter value must be within 0.0..=1.0"
                    );
                    n
                }
                ParamValueInput::Text(txt) => spec.parse(&txt)?,
            };
            if let ParamTarget::Node { node, param } = target {
                app.nav.last_sculpted_param = Some((node, param));
            }
            let changed = app.doc.commit_param_fast(
                "Set Parameter",
                Some(CoalesceKey::Param(target)),
                |p| write_target_if_changed(p, target, norm),
            )?;
            if changed {
                let effective = read_target_norm_in_project(app.doc.project(), target)
                    .unwrap_or(norm.clamp(0.0, 1.0));
                out.mutated_param = Some((target, effective, spec.policy));
            }
        }
        Action::ResetParam { target } => {
            let spec = resolve_param_spec(app.doc.project(), target)?;
            let changed = app.doc.commit_param_fast("Reset Parameter", None, |p| {
                write_target_if_changed(p, target, spec.default_norm)
            })?;
            if changed {
                let effective = read_target_norm_in_project(app.doc.project(), target)
                    .unwrap_or(spec.default_norm);
                out.mutated_param = Some((target, effective, spec.policy));
            }
        }
        Action::BindParamToMacro {
            target,
            macro_node,
            amount,
        } => {
            let spec = resolve_param_spec(app.doc.project(), target)?;
            ensure!(
                spec.is_modulatable(),
                "Parameter '{}' is Structural and cannot be modulated",
                spec.name
            );
            let (mac_id, wid) = app.doc.commit("Bind Macro", None, |p, _| {
                let to = target_in_port(p, target)?;
                let mid = match macro_node {
                    Some(existing) => existing,
                    None => p.graph.insert_node(
                        format!("{} Macro", spec.name),
                        NodeBody::Macro(MacroSpec::default()),
                    )?,
                };
                let wire = p.graph.connect_wire(
                    (mid, OutPort::Out),
                    to,
                    WirePayload::Signal {
                        mode: CombineMode::Add,
                        amount: amount.clamp(-2.0, 2.0),
                        range: None,
                        curve: WireCurve::Linear,
                    },
                )?;
                Ok((mid, wire))
            })?;
            out.created_node = Some(mac_id);
            out.created_wire = Some(wid);
        }
        Action::AttachModulator {
            target,
            name,
            body,
            amount,
        } => {
            let spec = resolve_param_spec(app.doc.project(), target)?;
            ensure!(
                spec.is_modulatable(),
                "Parameter '{}' is Structural and cannot be modulated",
                spec.name
            );
            let active_sec = app.nav.active_section;
            let (mod_id, wid) = app.doc.commit("Attach Modulator", None, |p, _| {
                let to = target_in_port(p, target)?;
                let mid = p.graph.insert_node(name, body)?;
                let wire = p.graph.connect_wire(
                    (mid, OutPort::Out),
                    to,
                    WirePayload::Signal {
                        mode: CombineMode::Add,
                        amount: amount.clamp(-2.0, 2.0),
                        range: None,
                        curve: WireCurve::Linear,
                    },
                )?;
                if p.graph
                    .node(active_sec)
                    .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
                {
                    let _ = p.graph.connect_wire(
                        (active_sec, OutPort::Activate),
                        (mid, InPort::ScoreActivate),
                        WirePayload::Activate,
                    );
                }
                Ok((mid, wire))
            })?;
            out.created_node = Some(mod_id);
            out.created_wire = Some(wid);
        }
        Action::SetNote { node, note } => {
            let coalesce = CoalesceKey::Note {
                node,
                step: note.step,
            };
            app.doc.commit("Set Note", Some(coalesce), |p, _| {
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                if let Some(existing) = ns
                    .events
                    .iter_mut()
                    .find(|ev| ev.step == note.step && ev.pitch == note.pitch)
                {
                    *existing = note;
                } else {
                    ns.events.push(note);
                    ns.events.sort_by_key(|ev| ev.step);
                }
                Ok(())
            })?;
        }
        Action::DeleteNote { node, step, pitch } => {
            app.doc.commit("Delete Note", None, |p, _| {
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                let before = ns.events.len();
                ns.events
                    .retain(|ev| !(ev.step == step && pitch.is_none_or(|pt| ev.pitch == pt)));
                ensure!(ns.events.len() != before, "No matching note at step {step}");
                Ok(())
            })?;
        }
        Action::SetCurvePoint { node, point } => {
            app.doc.commit("Set Curve Point", None, |p, _| {
                let Some(NodeBody::Curve(c)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Curve");
                };
                if let Some(existing) = c
                    .points
                    .iter_mut()
                    .find(|pt| (pt.step_pos - point.step_pos).abs() < 1e-4)
                {
                    *existing = point;
                } else {
                    c.points.push(point);
                    c.points.sort_by(|a, b| a.step_pos.total_cmp(&b.step_pos));
                }
                Ok(())
            })?;
        }
        Action::DeleteCurvePoint { node, index } => {
            app.doc.commit("Delete Curve Point", None, |p, _| {
                let Some(NodeBody::Curve(c)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Curve");
                };
                ensure!(index < c.points.len(), "Curve point index out of range");
                c.points.remove(index);
                Ok(())
            })?;
        }
        Action::SetSectionBase {
            section,
            base_section,
        } => {
            app.doc.commit("Set Section Base", None, |p, _| {
                let Some(NodeBody::Section(sec)) = p.graph.node_mut(section).map(|n| &mut n.body)
                else {
                    bail!("Node {section} is not a Section");
                };
                sec.base_section = base_section;
                Ok(())
            })?;
        }
        Action::SetSectionDelta {
            section,
            delta,
            remove,
        } => {
            app.doc.commit("Update Section Delta", None, |p, _| {
                let Some(NodeBody::Section(sec)) = p.graph.node_mut(section).map(|n| &mut n.body)
                else {
                    bail!("Node {section} is not a Section");
                };
                if remove {
                    sec.deltas.retain(|d| *d != delta);
                } else if !sec.deltas.contains(&delta) {
                    sec.deltas.push(delta);
                }
                Ok(())
            })?;
        }
        Action::LoadSample { node, path } => {
            let sample = app.load_sample_via_host(&path)?;
            app.doc.commit("Load Sample", None, |p, samples| {
                let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                else {
                    bail!("Node {node} is not a Sampler");
                };
                sm.apply_sample_defaults(path.clone(), &sample);
                samples.insert(node, sample);
                Ok(())
            })?;
            out.samples_changed = true;
        }
        Action::SetSamplerRegion {
            node,
            sample_start,
            sample_end,
            loop_mode,
            loop_start,
            loop_end,
            loop_xfade_ms,
        } => {
            app.doc.commit(
                "Set Sampler Region",
                Some(CoalesceKey::SamplerRegion(node)),
                |p, _| {
                    let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not a Sampler");
                    };
                    sm.sample_start = sample_start;
                    sm.sample_end = sample_end;
                    sm.loop_mode = loop_mode;
                    sm.loop_start = loop_start;
                    sm.loop_end = loop_end;
                    sm.loop_xfade_ms = loop_xfade_ms;
                    Ok(())
                },
            )?;
        }
        Action::SetSamplerSlices { node, mut slices } => {
            let frames = app.doc.sample_buffer(node).map(|s| s.frames);
            normalize_slices(&mut slices, frames);
            app.doc.commit("Set Sampler Slices", None, |p, _| {
                let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                else {
                    bail!("Node {node} is not a Sampler");
                };
                sm.slices = slices;
                Ok(())
            })?;
        }
        Action::ProcessSample { node, operation } => {
            apply_sample_buffer_op(app, node, operation)?;
            out.samples_changed = true;
        }
        _ => unreachable!(),
    }
    Ok(out)
}

fn apply_sample_buffer_op(app: &mut App, node: NodeId, op: SampleBufferOp) -> Result<()> {
    let cur = app
        .doc
        .sample_buffer(node)
        .cloned()
        .context("Sampler node has no loaded audio buffer")?;

    app.doc.commit("Process Sample", None, |p, samples| {
        let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
            bail!("Node {node} is not a Sampler");
        };
        let end_bound = if sm.sample_end > 0 {
            sm.sample_end.min(cur.frames)
        } else {
            cur.frames
        };
        match op {
            SampleBufferOp::SliceTransients {
                sensitivity,
                min_gap_ms,
                max_slices,
            } => {
                let frames = detect_transient_slices(
                    &cur.left,
                    cur.right.as_deref(),
                    cur.sample_rate,
                    sm.sample_start,
                    end_bound,
                    sensitivity,
                    min_gap_ms,
                    max_slices,
                );
                sm.slices = frames
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| SampleSlice::new(f, Some(format!("Slice {}", i + 1))))
                    .collect();
            }
            SampleBufferOp::SliceGrid {
                divisions,
                snap_zero,
            } => {
                let frames = detect_grid_slices(
                    sm.sample_start,
                    end_bound,
                    divisions,
                    &cur.left,
                    cur.right.as_deref(),
                    cur.sample_rate,
                    snap_zero,
                );
                sm.slices = frames
                    .into_iter()
                    .enumerate()
                    .map(|(i, f)| SampleSlice::new(f, Some(format!("Grid {}", i + 1))))
                    .collect();
            }
            SampleBufferOp::Trim {
                start_frame,
                end_frame,
            } => {
                let (nl, nr) =
                    trim_sample_buffers(&cur.left, cur.right.as_deref(), start_frame, end_frame)?;
                let rebuilt = rebuild_sample_data(&cur, nl, nr);
                sm.sample_start = 0;
                sm.sample_end = rebuilt.frames;
                sm.loop_start = 0;
                sm.loop_end = rebuilt.frames;
                normalize_slices(&mut sm.slices, Some(rebuilt.frames));
                samples.insert(node, rebuilt);
            }
            SampleBufferOp::Normalize { target_dbfs } => {
                let (nl, nr, _) =
                    normalize_sample_buffers(&cur.left, cur.right.as_deref(), target_dbfs)?;
                samples.insert(node, rebuild_sample_data(&cur, nl, nr));
            }
            SampleBufferOp::Reverse => {
                let (nl, nr) = reverse_sample_buffers(&cur.left, cur.right.as_deref())?;
                samples.insert(node, rebuild_sample_data(&cur, nl, nr));
            }
            SampleBufferOp::FadeIn {
                start_frame,
                end_frame,
                fade_frames,
            } => {
                let (nl, nr) = fade_sample_buffers(
                    &cur.left,
                    cur.right.as_deref(),
                    start_frame,
                    end_frame,
                    fade_frames,
                    true,
                )?;
                samples.insert(node, rebuild_sample_data(&cur, nl, nr));
            }
            SampleBufferOp::FadeOut {
                start_frame,
                end_frame,
                fade_frames,
            } => {
                let (nl, nr) = fade_sample_buffers(
                    &cur.left,
                    cur.right.as_deref(),
                    start_frame,
                    end_frame,
                    fade_frames,
                    false,
                )?;
                samples.insert(node, rebuild_sample_data(&cur, nl, nr));
            }
        }
        Ok(())
    })
}

fn rebuild_sample_data(
    base: &SampleData,
    left: Vec<f32>,
    right: Option<Vec<f32>>,
) -> Arc<SampleData> {
    let frames = left.len();
    let peaks = compute_waveform_peaks_window(&left, right.as_deref(), 0, frames, PEAK_BINS);
    Arc::new(SampleData {
        path_label: base.path_label.clone(),
        resolved_path: base.resolved_path.clone(),
        name: base.name.clone(),
        sample_rate: base.sample_rate,
        channels: if right.is_some() { 2 } else { 1 },
        frames,
        left: left.into_boxed_slice(),
        right: right.map(Vec::into_boxed_slice),
        peaks: peaks.into_boxed_slice(),
        meta: base.meta.clone(),
    })
}
