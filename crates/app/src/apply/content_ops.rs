//! Parameter, Macro binding, Groove fork/freeze, and node content
//! (`Notes`, `Curve`, `Section` Δ, `Sampler` DSP) action handlers.

use super::live_ops::apply_live_and_transport;
use crate::action::{Action, AppOutcome, ParamValueInput, SampleBufferOp};
use crate::document::CoalesceKey;
use crate::lens::LensKind;
use crate::param_ops::{
    read_param_norm, resolve_param_spec, write_param_if_changed, MAX_SECTION_LOOP_REPEATS,
};
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::dsp::slice::{
    compute_waveform_peaks_window, detect_grid_slices, detect_transient_slices,
    fade_sample_buffers, normalize_sample_buffers, reverse_sample_buffers, trim_sample_buffers,
};
use cadence_core::eval::bake_events_node_to_notes_spec;
use cadence_core::graph::{
    accepts_in_port, CombineMode, InPort, MacroSpec, NodeBody, NodeId, OutPort, ParamTarget,
    Project, ScoreEdge, ScoreTransition, SectionDelta, WireCurve, WireId, WirePayload,
};
use cadence_core::sampler::{normalize_slices, SampleData, SampleSlice, PEAK_BINS};
use std::sync::Arc;

pub fn apply_content_or_live(app: &mut App, action: Action) -> Result<AppOutcome> {
    match action {
        Action::SetParam { .. }
        | Action::ResetParam { .. }
        | Action::BindParamToMacro { .. }
        | Action::AttachModulator { .. }
        | Action::SetNote { .. }
        | Action::SetNotesEvents { .. }
        | Action::DeleteNote { .. }
        | Action::SetNotePitch { .. }
        | Action::SetNoteParamLock { .. }
        | Action::SetEuclidPitch { .. }
        | Action::SetCurvePoint { .. }
        | Action::MoveCurvePoint { .. }
        | Action::DeleteCurvePoint { .. }
        | Action::SetSectionBase { .. }
        | Action::SetSectionKey { .. }
        | Action::SetSectionMeter { .. }
        | Action::SetSectionLoop { .. }
        | Action::SetSectionFlags { .. }
        | Action::SetSectionDelta { .. }
        | Action::SetSectionActivation { .. }
        | Action::SetWirePreFader { .. }
        | Action::AttachBusInsert { .. }
        | Action::DetachBusInsert { .. }
        | Action::LoadSample { .. }
        | Action::SetSamplerRegion { .. }
        | Action::SetSamplerSlices { .. }
        | Action::MoveSamplerSlice { .. }
        | Action::ProcessSample { .. }
        | Action::ForkFilterGroove { .. }
        | Action::FreezeNode { .. } => apply_param_and_content(app, action),
        other => apply_live_and_transport(app, other),
    }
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

fn apply_param_and_content(app: &mut App, action: Action) -> Result<AppOutcome> {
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
                |p| write_param_if_changed(p, target, norm),
            )?;
            if changed {
                let effective =
                    read_param_norm(app.doc.project(), target).unwrap_or(norm.clamp(0.0, 1.0));
                out.mutated_param = Some((target, effective, spec.policy));
            }
        }
        Action::ResetParam { target } => {
            let spec = resolve_param_spec(app.doc.project(), target)?;
            let is_section_opt = matches!(
                target,
                ParamTarget::Node { node, param }
                    if matches!(app.doc.project().graph.node(node).map(|n| &n.body), Some(NodeBody::Section(_)))
                        && matches!(param.0, 1..=3)
            );
            let changed = if is_section_opt {
                let ParamTarget::Node { node, param } = target else {
                    unreachable!()
                };
                app.doc
                    .commit_param_fast("Inherit Section Parameter", None, |p| {
                        let Some(NodeBody::Section(sec)) =
                            p.graph.node_mut(node).map(|n| &mut n.body)
                        else {
                            bail!("Node {node} is not a Section");
                        };
                        Ok(sec.clear_param_override(param))
                    })?
            } else {
                app.doc.commit_param_fast("Reset Parameter", None, |p| {
                    write_param_if_changed(p, target, spec.default_norm)
                })?
            };
            if changed {
                let effective =
                    read_param_norm(app.doc.project(), target).unwrap_or(spec.default_norm);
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
                        WirePayload::activate_default(),
                    );
                }
                Ok((mid, wire))
            })?;
            out.created_node = Some(mod_id);
            out.created_wire = Some(wid);
        }
        Action::ForkFilterGroove { filter_node } => {
            let slot = match app.doc.project().graph.node(filter_node).map(|n| &n.body) {
                Some(NodeBody::Filter(flt)) => flt.env_pattern,
                _ => bail!("Node {filter_node} is not a Filter"),
            };
            let preset = app.filter_grooves.preset(slot);
            let notes_spec = preset.to_notes_spec();
            let node_title = format!("{} Groove", preset.name);
            let active_sec = app.nav.active_section;
            let (notes_id, trig_wire) = app.doc.commit("Fork Filter Groove", None, |p, _| {
                let nid = p
                    .graph
                    .insert_node(node_title.clone(), NodeBody::Notes(notes_spec))?;
                if p.graph
                    .node(active_sec)
                    .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
                {
                    p.graph.connect_wire(
                        (active_sec, OutPort::Activate),
                        (nid, InPort::ScoreActivate),
                        WirePayload::activate_default(),
                    )?;
                }
                let wid = p.graph.connect_wire(
                    (nid, OutPort::Out),
                    (filter_node, InPort::TrigIn),
                    WirePayload::signal_default(),
                )?;
                if let Some(NodeBody::Filter(flt)) =
                    p.graph.node_mut(filter_node).map(|n| &mut n.body)
                {
                    flt.env_pattern = 0;
                    if flt.env_amount.abs() <= 1e-4 {
                        flt.env_amount = 1.5;
                    }
                }
                Ok((nid, wid))
            })?;
            out.created_node = Some(notes_id);
            out.created_wire = Some(trig_wire);
            app.status = Some(format!("Forked groove into '{node_title}'"));
        }
        Action::FreezeNode { node } => {
            let active_sec = app.nav.active_section;
            let baked = bake_events_node_to_notes_spec(app.doc.project(), Some(active_sec), node)?;
            let node_name = app
                .doc
                .project()
                .graph
                .node(node)
                .map_or_else(|| format!("Node {node}"), |n| n.name.clone());
            app.doc.commit("Freeze Events to Notes", None, |p, _| {
                let target_body = NodeBody::Notes(baked);
                let invalid_incoming: Vec<WireId> = p
                    .graph
                    .wires()
                    .iter()
                    .filter_map(|(&wid, w)| {
                        if w.to.0 != node {
                            return None;
                        }
                        match w.to.1 {
                            InPort::Param(pid) => target_body
                                .param_spec(pid)
                                .filter(|s| s.is_modulatable())
                                .is_none()
                                .then_some(wid),
                            port => (!accepts_in_port(&target_body, port)).then_some(wid),
                        }
                    })
                    .collect();
                for wid in invalid_incoming {
                    p.graph.disconnect_wire(wid);
                }

                let has_activate = p
                    .graph
                    .wires()
                    .values()
                    .any(|w| !w.muted && w.to == (node, InPort::ScoreActivate));
                if let Some(n) = p.graph.node_mut(node) {
                    n.body = target_body;
                } else {
                    bail!("Node {node} does not exist");
                }

                // Prune any stale Group macro pins or Section pins referencing removed params on `node`.
                let group_ids: Vec<_> = p.graph.groups().keys().copied().collect();
                for gid in group_ids {
                    let valid_pins: Vec<_> = p
                        .graph
                        .group(gid)
                        .map(|g| {
                            g.macro_pins
                                .iter()
                                .filter(|&&(_, _, mnid, pid)| {
                                    mnid != node
                                        || p.graph.is_valid_param_target(
                                            ParamTarget::node(mnid, pid),
                                            false,
                                        )
                                })
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    if let Some(g) = p.graph.group_mut(gid) {
                        g.macro_pins = valid_pins;
                    }
                }
                let sec_ids: Vec<_> = p
                    .graph
                    .nodes()
                    .iter()
                    .filter_map(|(&sid, sn)| matches!(sn.body, NodeBody::Section(_)).then_some(sid))
                    .collect();
                for sid in sec_ids {
                    let valid_deltas: Option<Vec<_>> = match p.graph.node(sid).map(|sn| &sn.body) {
                        Some(NodeBody::Section(sec)) => Some(
                            sec.deltas
                                .iter()
                                .copied()
                                .filter(|d| match *d {
                                    SectionDelta::Pin { target, .. } => {
                                        p.graph.is_valid_param_target(target, true)
                                    }
                                    _ => true,
                                })
                                .collect(),
                        ),
                        _ => None,
                    };
                    if let (Some(deltas), Some(NodeBody::Section(sec))) =
                        (valid_deltas, p.graph.node_mut(sid).map(|sn| &mut sn.body))
                    {
                        sec.deltas = deltas;
                    }
                }

                if !has_activate
                    && p.graph
                        .node(active_sec)
                        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
                {
                    p.graph.connect_wire(
                        (active_sec, OutPort::Activate),
                        (node, InPort::ScoreActivate),
                        WirePayload::activate_default(),
                    )?;
                }
                Ok(())
            })?;
            for frame in &mut app.starfield.lens_stack {
                if frame.node_id == node {
                    frame.lens_kind = LensKind::PhraseBloom;
                }
            }
            app.status = Some(format!("Froze '{node_name}' to editable Notes"));
        }
        Action::SetNote { node, note } => {
            let coalesce = CoalesceKey::Note {
                node,
                step: note.step_index(),
            };
            app.doc.commit("Set Note", Some(coalesce), |p, _| {
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                if let Some(existing) = ns
                    .events
                    .iter_mut()
                    .find(|ev| ev.start_tick == note.start_tick && ev.notes == note.notes)
                {
                    *existing = note;
                } else {
                    ns.events.push(note);
                    ns.events.sort_by_key(|ev| (ev.start_tick, ev.dur_tick));
                }
                Ok(())
            })?;
        }
        Action::SetNotesEvents {
            node,
            mut events,
            coalesce_step,
        } => {
            let coalesce = coalesce_step.map(|step| CoalesceKey::Note { node, step });
            app.doc.commit("Set Phrase Events", coalesce, |p, _| {
                let time_sig = p.meta.time_signature;
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                let max_tick = ns
                    .total_ticks(time_sig)
                    .max(cadence_core::graph::TICKS_PER_STEP);
                for ev in &events {
                    ev.validate(max_tick)?;
                }
                events.sort_by_key(|ev| (ev.start_tick, ev.dur_tick));
                ns.events = events;
                Ok(())
            })?;
        }
        Action::DeleteNote { node, step, pitch } => {
            app.doc.commit("Delete Note", None, |p, _| {
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                let before = ns.events.len();
                ns.events.retain(|ev| {
                    !(ev.step_index() == step && pitch.is_none_or(|pt| ev.primary_pitch() == pt))
                });
                ensure!(ns.events.len() != before, "No matching note at step {step}");
                Ok(())
            })?;
        }
        Action::SetNotePitch {
            node,
            step,
            old_pitch,
            pitch,
        } => {
            pitch.validate()?;
            app.doc.commit("Set Note Pitch", None, |p, _| {
                let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body) else {
                    bail!("Node {node} is not a Notes generator");
                };
                let ev = ns
                    .events
                    .iter_mut()
                    .find(|ev| {
                        ev.step_index() == step
                            && old_pitch.is_none_or(|op| ev.primary_pitch() == op)
                    })
                    .with_context(|| format!("No matching note at step {step}"))?;
                ev.set_primary_pitch(pitch);
                Ok(())
            })?;
        }
        Action::SetNoteParamLock {
            node,
            step,
            pitch,
            target,
            norm,
        } => {
            if let Some(n) = norm {
                ensure!(
                    n.is_finite() && (0.0..=1.0).contains(&n),
                    "ParamLock norm must be within 0.0..=1.0"
                );
                let spec = resolve_param_spec(app.doc.project(), target)?;
                ensure!(
                    spec.is_modulatable(),
                    "Parameter '{}' is Structural and cannot be locked per note",
                    spec.name
                );
            }
            let coalesce = CoalesceKey::Note { node, step };
            app.doc
                .commit("Set Note Param Lock", Some(coalesce), |p, _| {
                    let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not a Notes generator");
                    };
                    let ev = ns
                        .events
                        .iter_mut()
                        .find(|ev| {
                            ev.step_index() == step
                                && pitch.is_none_or(|pt| ev.primary_pitch() == pt)
                        })
                        .with_context(|| format!("No matching note at step {step}"))?;
                    ev.locks.retain(|&(t, _)| t != target);
                    if let Some(n) = norm {
                        ev.locks.push((target, n.clamp(0.0, 1.0)));
                    }
                    Ok(())
                })?;
        }
        Action::SetEuclidPitch { node, pitch } => {
            pitch.validate()?;
            app.doc.commit("Set Euclidean Pitch", None, |p, _| {
                let Some(NodeBody::Euclidean(eu)) = p.graph.node_mut(node).map(|n| &mut n.body)
                else {
                    bail!("Node {node} is not a Euclidean generator");
                };
                eu.pitch = pitch;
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
        Action::MoveCurvePoint {
            node,
            index,
            step_pos,
            value,
        } => {
            let new_idx = app.doc.commit(
                "Drag Curve Breakpoint",
                Some(CoalesceKey::CurvePoint(node)),
                |p, _| {
                    let Some(NodeBody::Curve(cm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not a Curve");
                    };
                    let (vmin, vmax) = cm.domain.value_bounds();
                    let max_step = f32::from(cm.length_steps.max(1));
                    let Some(pt) = cm.points.get_mut(index) else {
                        bail!("Curve point index out of range");
                    };
                    pt.step_pos = step_pos.clamp(0.0, max_step);
                    pt.value = value.clamp(vmin, vmax);
                    let sorted_idx =
                        crate::param_ops::sort_curve_points_tracking_index(&mut cm.points, index);
                    Ok(sorted_idx)
                },
            )?;
            app.lens.selected_breakpoint = new_idx;
            if let Some(rad) = app.modals.radial_mut() {
                rad.update_curve_point_index(node, new_idx);
            }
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
        Action::SetSectionKey { section, scale } => {
            if let Some(sc) = &scale {
                sc.validate()?;
            }
            app.doc.commit("Set Section Key", None, |p, _| {
                let Some(NodeBody::Section(sec)) = p.graph.node_mut(section).map(|n| &mut n.body)
                else {
                    bail!("Node {section} is not a Section");
                };
                sec.scale = scale;
                Ok(())
            })?;
        }
        Action::SetSectionMeter {
            section,
            time_signature,
        } => {
            if let Some(ts) = time_signature {
                ts.validate()?;
            }
            app.doc.commit("Set Section Meter", None, |p, _| {
                let Some(NodeBody::Section(sec)) = p.graph.node_mut(section).map(|n| &mut n.body)
                else {
                    bail!("Node {section} is not a Section");
                };
                sec.time_signature = time_signature;
                Ok(())
            })?;
        }
        Action::SetSectionLoop { section, passes } => {
            let created = app.doc.commit("Set Section Loop", None, |p, _| {
                ensure!(
                    matches!(
                        p.graph.node(section).map(|n| &n.body),
                        Some(NodeBody::Section(_))
                    ),
                    "Node {section} is not a Section"
                );
                let existing: Vec<WireId> = p
                    .graph
                    .wires()
                    .iter()
                    .filter_map(|(&wid, w)| {
                        (w.from == (section, OutPort::Out)
                            && w.to == (section, InPort::ScoreIn)
                            && matches!(
                                w.payload,
                                WirePayload::Score(ScoreEdge {
                                    transition: ScoreTransition::LoopBack { .. },
                                    ..
                                })
                            ))
                        .then_some(wid)
                    })
                    .collect();
                if passes <= 1 {
                    for wid in existing {
                        p.graph.disconnect_wire(wid);
                    }
                    Ok(None)
                } else {
                    let repeats = passes.saturating_sub(1).clamp(1, MAX_SECTION_LOOP_REPEATS);
                    if let Some(&first_wid) = existing.first() {
                        if let Some(w) = p.graph.wire_mut(first_wid) {
                            let pickup = match w.payload {
                                WirePayload::Score(e) => e.pickup_steps,
                                _ => 0,
                            };
                            w.payload = WirePayload::Score(
                                ScoreEdge::loop_back(repeats).with_pickup(pickup),
                            );
                            w.muted = false;
                        }
                        for &extra in existing.iter().skip(1) {
                            p.graph.disconnect_wire(extra);
                        }
                        Ok(None)
                    } else {
                        let wid = p.graph.connect_wire(
                            (section, OutPort::Out),
                            (section, InPort::ScoreIn),
                            WirePayload::Score(ScoreEdge::loop_back(repeats)),
                        )?;
                        Ok(Some(wid))
                    }
                }
            })?;
            out.created_wire = created;
        }
        Action::SetSectionFlags {
            section,
            is_segno,
            is_coda,
            is_fine,
        } => {
            app.doc.commit("Set Section Flags", None, |p, _| {
                let Some(NodeBody::Section(sec)) = p.graph.node_mut(section).map(|n| &mut n.body)
                else {
                    bail!("Node {section} is not a Section");
                };
                if let Some(v) = is_segno {
                    sec.is_segno = v;
                }
                if let Some(v) = is_coda {
                    sec.is_coda = v;
                }
                if let Some(v) = is_fine {
                    sec.is_fine = v;
                }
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
                match delta {
                    SectionDelta::Pin { target, norm } => {
                        sec.deltas.retain(
                            |d| !matches!(*d, SectionDelta::Pin { target: t, .. } if t == target),
                        );
                        if !remove {
                            sec.deltas.push(SectionDelta::Pin {
                                target,
                                norm: norm.clamp(0.0, 1.0),
                            });
                        }
                    }
                    SectionDelta::MuteOverride { node, muted } => {
                        sec.deltas.retain(|d| {
                            !matches!(*d, SectionDelta::MuteOverride { node: n, .. } if n == node)
                        });
                        if !remove {
                            sec.deltas.push(SectionDelta::MuteOverride { node, muted });
                        }
                    }
                }
                Ok(())
            })?;
        }
        Action::SetSectionActivation {
            section,
            target,
            pass,
            activation,
        } => {
            let created = app.doc.commit("Update Section Activation", None, |p, _| {
                ensure!(
                    matches!(
                        p.graph.node(section).map(|n| &n.body),
                        Some(NodeBody::Section(_))
                    ),
                    "Node {section} is not a Section"
                );
                match activation {
                    Some(mut spec) => {
                        spec.pass = pass.or(spec.pass);
                        let wid = p.graph.upsert_activation_wire(section, target, spec)?;
                        Ok(Some(wid))
                    }
                    None => {
                        p.graph.remove_activation_wire(section, target, pass);
                        Ok(None)
                    }
                }
            })?;
            out.created_wire = created;
        }
        Action::SetWirePreFader { wire, pre_fader } => {
            app.doc.commit("Toggle Send Pre/Post", None, |p, _| {
                p.graph.set_wire_pre_fader(wire, pre_fader)
            })?;
        }
        Action::AttachBusInsert { bus, fx, index } => {
            app.doc.commit("Attach Bus Insert", None, |p, _| {
                p.graph.attach_bus_insert(bus, fx, index)
            })?;
        }
        Action::DetachBusInsert { bus, fx } => {
            app.doc.commit("Detach Bus Insert", None, |p, _| {
                p.graph.detach_bus_insert(bus, fx);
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
        Action::MoveSamplerSlice { node, index, frame } => {
            let buf_frames = app.doc.sample_buffer(node).map(|b| b.frames);
            let new_idx = app.doc.commit(
                "Drag Sampler Slice",
                Some(CoalesceKey::SamplerRegion(node)),
                |p, _| {
                    let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not a Sampler");
                    };
                    let max_frames = buf_frames.unwrap_or_else(|| sm.sample_end.max(frame + 1));
                    let clamped_target = frame.min(max_frames.saturating_sub(1));
                    let Some(sl) = sm.slices.get_mut(index) else {
                        bail!("Sampler slice index out of range");
                    };
                    sl.frame = clamped_target;
                    normalize_slices(&mut sm.slices, Some(max_frames));
                    let sorted_idx = sm
                        .slices
                        .iter()
                        .position(|s| s.frame == clamped_target)
                        .unwrap_or(0);
                    Ok(sorted_idx)
                },
            )?;
            app.lens.selected_slice = new_idx;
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
