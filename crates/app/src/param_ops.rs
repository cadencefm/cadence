//! Unified parameter & sculpt resolution, reading, writing, nudging, resetting,
//! and Groove-aware formatting (`AGENTS.md` §2 Single Point of Truth).

use crate::action::{Action, AppOutcome, ParamValueInput};
use crate::document::CoalesceKey;
use crate::lens::{effective_section_activation, section_inherits_active_part};
use crate::radial::{
    element_menus, menus, CurvePointSculptField, NoteSculptField, SculptTarget, SliceSculptField,
};
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::filter_patterns::{strip_groove_id_prefix, FilterGrooveCatalog};
use cadence_core::graph::{
    wire_param_specs, ActivationSpec, BusRole, BusSpec, ChordVoicing, CurvePoint, GroupScope,
    InPort, NodeBody, NodeId, OutPort, ParamId, ParamSpec, ParamTarget, PitchSpec, Project,
    ScaleSpec, ScoreEdge, ScoreTransition, SectionDelta, SegmentShape, ValueScale, WireId,
    WirePayload, MAX_POLY_VOICES_PER_GROUP, SECTION_PHASE_MAX, SECTION_PHASE_MIN,
    SECTION_TRANSPOSE_MAX, SECTION_TRANSPOSE_MIN, WIRE_PARAM_AMOUNT,
};
use cadence_core::mixer::LimiterPatch;
use cadence_core::music::{DEFAULT_BPM, MAX_BPM, MIN_BPM, NAMED_SCALES};
use cadence_core::rack::FilterModule;
use cadence_core::sampler::{normalize_slices, SampleLoopMode};

/// Maximum section passes expressible via the `SectionLoop` radial (`Off`, `×2`..`×16`).
pub const MAX_SECTION_LOOP_PASSES: u8 = 16;
/// Maximum `LoopBack` repeat count corresponding to [`MAX_SECTION_LOOP_PASSES`] (`passes - 1`).
pub const MAX_SECTION_LOOP_REPEATS: u8 = MAX_SECTION_LOOP_PASSES - 1;
/// Canonical exponential segment curvature `k` for `SegmentShape::Exp(k)` across Lenses & Radials.
pub const DEFAULT_CURVE_EXP_K: f32 = 2.0;

/// Canonical `ValueScale` for project-level tempo (`20..=300 BPM`, `0.5 BPM` step).
pub const PROJECT_BPM_SCALE: ValueScale = ValueScale::Linear {
    min: MIN_BPM as f32,
    max: MAX_BPM as f32,
    step: 0.5,
    unit: "BPM",
};
/// Default normalized position for [`PROJECT_BPM_SCALE`] (`120.0 BPM`).
pub const PROJECT_BPM_DEFAULT_NORM: f32 = ((DEFAULT_BPM - MIN_BPM) / (MAX_BPM - MIN_BPM)) as f32;

/// Canonical `ValueScale` for project-level and section-level swing (`0.00..=0.50`).
pub const PROJECT_SWING_SCALE: ValueScale = ValueScale::Linear {
    min: 0.0,
    max: 0.5,
    step: 0.01,
    unit: "",
};

/// Return the authoritative `BusSpec` [`ParamSpec`] for `param` (`Gain`, `Pan`, `Width`, `SC Release`, `SC Depth`).
pub fn bus_param_spec(param: ParamId) -> &'static ParamSpec {
    static BUS_BODY: NodeBody = NodeBody::Bus(BusSpec::group());
    BUS_BODY
        .param_spec(param)
        .expect("BusSpec parameter ID must exist in BUS_SPECS")
}

/// Return the authoritative `LimiterPatch` ceiling [`ParamSpec`].
pub fn limiter_ceiling_spec() -> &'static ParamSpec {
    static LIMITER_BODY: NodeBody = NodeBody::Limiter(LimiterPatch {
        ceiling_db: -0.3,
        input_drive_db: 0.0,
        release_ms: 80.0,
        mix: 1.0,
    });
    LIMITER_BODY
        .param_spec(LimiterPatch::PARAM_CEILING)
        .expect("LimiterPatch::PARAM_CEILING must exist in LIMITER_SPECS")
}

/// Return the authoritative `SmartWire` control/send amount [`ParamSpec`].
pub fn wire_amount_spec() -> &'static ParamSpec {
    wire_param_specs()
        .iter()
        .find(|s| s.id == WIRE_PARAM_AMOUNT)
        .expect("WIRE_PARAM_AMOUNT must exist in wire_param_specs()")
}

/// Resolve the static [`ParamSpec`] for any [`ParamTarget`] in `project`.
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

/// Read the normalized `[0.0, 1.0]` value of `target` in `project`, resolving inherited
/// `Section` conductor overrides (`BPM`, `Swing`, `Capo`) through `Project::resolve_section`.
pub fn read_param_norm(project: &Project, target: ParamTarget) -> Option<f32> {
    match target {
        ParamTarget::Node { node, param } => {
            let n = project.graph.node(node)?;
            if let NodeBody::Section(sec) = &n.body {
                if let Ok(resolved) = project.resolve_section(node) {
                    return sec.read_resolved_param_norm(param, &resolved);
                }
            }
            n.body.read_param_norm(param)
        }
        ParamTarget::Wire { wire, param } => project.graph.wire(wire)?.read_param_norm(param),
    }
}

/// Write a normalized `[0.0, 1.0]` value onto `target` in `project`.
pub fn write_param_norm(project: &mut Project, target: ParamTarget, norm: f32) -> Result<()> {
    let clamped = norm.clamp(0.0, 1.0);
    let ok = match target {
        ParamTarget::Node { node, param } => project
            .graph
            .node_mut(node)
            .is_some_and(|n| n.body.write_param_norm(param, clamped)),
        ParamTarget::Wire { wire, param } => project
            .graph
            .wire_mut(wire)
            .is_some_and(|w| w.write_param_norm(param, clamped)),
    };
    ensure!(ok, "Failed to write parameter target {target:?}");
    Ok(())
}

/// Write `norm` onto `target` in `project`, returning `Ok(true)` iff the stored value changed.
pub fn write_param_if_changed(
    project: &mut Project,
    target: ParamTarget,
    norm: f32,
) -> Result<bool> {
    let before = read_param_norm(project, target);
    write_param_norm(project, target, norm)?;
    let after = read_param_norm(project, target);
    Ok(match (before, after) {
        (Some(a), Some(b)) => a.to_bits() != b.to_bits(),
        _ => true,
    })
}

/// Build a stepped `Action::SetParam` nudge for `target` using `ParamSpec::scale` and
/// inheritance-aware [`read_param_norm`].
pub fn nudge_param_action(
    project: &Project,
    target: ParamTarget,
    steps: i32,
    coarse: bool,
) -> Option<Action> {
    let spec = resolve_param_spec(project, target).ok()?;
    let cur = read_param_norm(project, target).unwrap_or(spec.default_norm);
    let next = spec.scale.nudge(cur, steps, coarse);
    Some(Action::SetParam {
        target,
        value: ParamValueInput::Norm(next),
    })
}

/// Resolve `(owner_name, param_name, spec)` for any valid [`ParamTarget`] in `project`.
pub fn describe_param_target_parts(
    project: &Project,
    target: ParamTarget,
) -> Option<(String, &'static str, &'static ParamSpec)> {
    match target {
        ParamTarget::Node { node, param } => {
            let n = project.graph.node(node)?;
            let spec = n.body.param_spec(param)?;
            Some((n.name.clone(), spec.name, spec))
        }
        ParamTarget::Wire { wire, param } => {
            let w = project.graph.wire(wire)?;
            let spec = w.param_spec(param)?;
            let src = project
                .graph
                .node(w.from.0)
                .map_or("?", |n| n.name.as_str());
            let dst = project.graph.node(w.to.0).map_or("?", |n| n.name.as_str());
            Some((format!("{src} → {dst}"), spec.name, spec))
        }
    }
}

/// Human-readable `"<Owner> · <Param>"` label for any [`ParamTarget`].
pub fn describe_param_target(project: &Project, target: ParamTarget) -> String {
    if let Some((owner, param_name, _)) = describe_param_target_parts(project, target) {
        format!("{owner} · {param_name}")
    } else {
        match target {
            ParamTarget::Node { node, param } => format!("Node {node} · {param}"),
            ParamTarget::Wire { wire, param } => format!("Wire {wire} · {param}"),
        }
    }
}

/// Format a normalized `[0.0, 1.0]` parameter value, enriching `FilterModule::PARAM_ENV_PATTERN`
/// with the active [`FilterGrooveCatalog`] bank entry name (`"[00] Straight 16th"`).
pub fn format_param_value_with_grooves(
    project: &Project,
    target: ParamTarget,
    scale: ValueScale,
    norm: f32,
    grooves: &FilterGrooveCatalog,
) -> String {
    if let ParamTarget::Node { node, param } = target {
        if param == FilterModule::PARAM_ENV_PATTERN
            && matches!(
                project.graph.node(node).map(|n| &n.body),
                Some(NodeBody::Filter(_))
            )
        {
            let slot = scale.denormalize(norm).round().clamp(0.0, 127.0) as u8;
            if let Some(preset) = grooves.get(slot) {
                return format!("[{slot:02}] {}", strip_groove_id_prefix(&preset.name));
            }
            if slot == 0 {
                return "Off".into();
            }
            return format!("[{slot:02}] Groove #{slot:02}");
        }
    }
    scale.format(norm)
}

/// Format a normalized `[0.0, 1.0]` [`SculptTarget`] value with Groove Bank and signed-step awareness.
pub fn format_sculpt_value_with_grooves(
    project: &Project,
    target: SculptTarget,
    scale: ValueScale,
    norm: f32,
    grooves: &FilterGrooveCatalog,
) -> String {
    match target {
        SculptTarget::Param(pt) | SculptTarget::SectionPin { target: pt, .. } => {
            format_param_value_with_grooves(project, pt, scale, norm, grooves)
        }
        _ => target.format_value(scale, norm),
    }
}

/// Read the normalized `[0.0, 1.0]` value of any [`SculptTarget`] in `project`.
pub fn read_sculpt_norm(project: &Project, target: SculptTarget, scale: ValueScale) -> Result<f32> {
    let norm = match target {
        SculptTarget::Param(pt) => read_param_norm(project, pt).unwrap_or(0.0),
        SculptTarget::Note {
            node,
            step,
            pitch,
            field,
        } => element_menus::read_note_sculpt_norm(project, node, step, pitch, field, scale),
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => project
            .graph
            .node(node)
            .and_then(|n| match &n.body {
                NodeBody::Notes(ns) => ns
                    .events
                    .iter()
                    .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
                    .or_else(|| ns.events.iter().find(|ev| ev.step_index() == step))
                    .and_then(|ev| {
                        ev.locks
                            .iter()
                            .find_map(|&(t, v)| (t == lock_target).then_some(v))
                    }),
                _ => None,
            })
            .unwrap_or(0.0),
        SculptTarget::CurvePoint { node, index, field } => {
            element_menus::read_curve_point_sculpt_norm(project, node, index, field, scale)
        }
        SculptTarget::Slice {
            node,
            slice_index,
            field,
        } => element_menus::read_slice_sculpt_norm(project, node, slice_index, field, scale),
        SculptTarget::SectionLoop(section) => {
            let idx = project
                .graph
                .wires()
                .values()
                .find_map(|w| {
                    if !w.muted
                        && w.from == (section, OutPort::Out)
                        && w.to == (section, InPort::ScoreIn)
                    {
                        if let WirePayload::Score(ScoreEdge {
                            transition: ScoreTransition::LoopBack { repeats },
                            ..
                        }) = w.payload
                        {
                            return Some(
                                usize::from(repeats)
                                    .clamp(1, usize::from(MAX_SECTION_LOOP_REPEATS)),
                            );
                        }
                    }
                    None
                })
                .unwrap_or(0);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionKeyRoot(section) => {
            let pc = project
                .resolve_section(section)
                .map_or(project.meta.scale.root_midi % 12, |r| {
                    r.scale.root_midi % 12
                });
            scale.normalize(f32::from(pc))
        }
        SculptTarget::SectionScale(section) => {
            let sc = project
                .resolve_section(section)
                .map_or_else(|_| project.meta.scale.clone(), |r| r.scale);
            let idx = NAMED_SCALES
                .iter()
                .position(|ns| ns.intervals == sc.intervals.as_slice())
                .unwrap_or(0);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionMeter(section) => {
            let ts = project
                .resolve_section(section)
                .map_or(project.meta.time_signature, |r| r.time_signature);
            let idx = menus::METER_PRESETS
                .iter()
                .position(|&m| m == ts)
                .unwrap_or(2);
            scale.normalize(idx as f32)
        }
        SculptTarget::SectionPin {
            section,
            target: pin_target,
        } => project
            .graph
            .node(section)
            .and_then(|n| match &n.body {
                NodeBody::Section(sec) => sec.deltas.iter().rev().find_map(|d| match *d {
                    SectionDelta::Pin { target: t, norm } if t == pin_target => Some(norm),
                    _ => None,
                }),
                _ => None,
            })
            .or_else(|| {
                project
                    .resolve_section(section)
                    .ok()
                    .and_then(|r| r.pins.get(&pin_target).copied())
            })
            .unwrap_or(0.0),
        SculptTarget::PolyVoices(gid) => {
            let voices = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { voices, .. }) => {
                    f32::from((*voices).clamp(1, MAX_POLY_VOICES_PER_GROUP))
                }
                _ => 8.0,
            };
            scale.normalize(voices)
        }
        SculptTarget::PolyLegato(gid) => {
            let leg = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { legato, .. }) => f32::from(u8::from(*legato)),
                _ => 0.0,
            };
            scale.normalize(leg)
        }
        SculptTarget::PolyGlide(gid) => {
            let glide = match project.graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { glide_ms, .. }) => *glide_ms,
                _ => 0.0,
            };
            scale.normalize(glide)
        }
        SculptTarget::MasterLimiterCeiling(master_id) => {
            crate::lens::collect_bus_inline_insert_ids(project, master_id, BusRole::Master)
                .into_iter()
                .find_map(|ins_id| {
                    let n = project.graph.node(ins_id)?;
                    matches!(n.body, NodeBody::Limiter(_))
                        .then(|| n.body.read_param_norm(LimiterPatch::PARAM_CEILING))
                        .flatten()
                })
                .unwrap_or_else(|| limiter_ceiling_spec().default_norm)
        }
        SculptTarget::SectionPartTranspose { section, part } => {
            let semi = project
                .resolve_section(section)
                .ok()
                .and_then(|r| r.transposes.get(&part).copied())
                .unwrap_or(0);
            scale.normalize(f32::from(semi))
        }
        SculptTarget::SectionPartPhase { section, part } => {
            let ph = project
                .resolve_section(section)
                .ok()
                .and_then(|r| r.phase_offsets.get(&part).copied())
                .unwrap_or(0);
            scale.normalize(f32::from(ph))
        }
        SculptTarget::ProjectBpm => scale.normalize(project.meta.bpm as f32),
        SculptTarget::ProjectSwing => scale.normalize(project.meta.swing),
    };
    Ok(norm.clamp(0.0, 1.0))
}

/// Write a normalized `[0.0, 1.0]` value onto any [`SculptTarget`] with undo coalescing.
pub fn write_sculpt_norm(
    app: &mut App,
    target: SculptTarget,
    scale: ValueScale,
    norm: f32,
) -> Result<AppOutcome> {
    let clamped = norm.clamp(0.0, 1.0);
    match target {
        SculptTarget::Param(pt) => crate::apply::execute_action(
            app,
            Action::SetParam {
                target: pt,
                value: ParamValueInput::Norm(clamped),
            },
        ),
        SculptTarget::ProjectBpm => crate::apply::execute_action(
            app,
            Action::SetTempo {
                bpm: f64::from(scale.denormalize(clamped)),
            },
        ),
        SculptTarget::ProjectSwing => crate::apply::execute_action(
            app,
            Action::SetSwing {
                swing: scale.denormalize(clamped),
            },
        ),
        SculptTarget::Note {
            node,
            step,
            pitch,
            field,
        } => {
            let v = scale.denormalize(clamped);
            let active_sec = app.nav.active_section;
            let new_pitch = app.doc.commit(
                "Sculpt Note",
                Some(CoalesceKey::Note { node, step }),
                |p, _| {
                    let resolved_scale = p
                        .resolve_section(active_sec)
                        .map(|r| r.scale)
                        .unwrap_or_else(|_| p.meta.scale.clone());
                    let time_sig = p.meta.time_signature;
                    let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not Notes");
                    };
                    let max_ticks = ns.total_ticks(time_sig);
                    let idx = ns
                        .events
                        .iter()
                        .position(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
                        .or_else(|| ns.events.iter().position(|ev| ev.step_index() == step))
                        .context("Target note does not exist")?;
                    let span = &mut ns.events[idx];
                    match field {
                        NoteSculptField::Velocity => span.velocity = v.clamp(0.0, 1.0),
                        NoteSculptField::Gate => span.set_gate_steps(v),
                        NoteSculptField::Probability => span.probability = v.clamp(0.0, 1.0),
                        NoteSculptField::Ratchet => span.ratchet = v.round().clamp(1.0, 8.0) as u8,
                        NoteSculptField::Micro => {
                            span.set_micro_percent(v.round().clamp(-45.0, 45.0) as i8, max_ticks);
                        }
                        NoteSculptField::Slide => span.slide = v >= 0.5,
                        NoteSculptField::Octave => {
                            let oct = v.round().clamp(-5.0, 5.0) as i8;
                            let next = match span.primary_pitch() {
                                PitchSpec::Degree {
                                    degree,
                                    accidental,
                                    chord,
                                    ..
                                } => PitchSpec::Degree {
                                    degree,
                                    accidental,
                                    octave: oct,
                                    chord,
                                },
                                PitchSpec::Midi(m) => {
                                    let pc = (m % 12) as i16;
                                    PitchSpec::Midi(
                                        ((i16::from(oct) + 5) * 12 + pc).clamp(0, 127) as u8
                                    )
                                }
                                PitchSpec::Trigger => {
                                    PitchSpec::Midi((60 + oct * 12).clamp(0, 127) as u8)
                                }
                            };
                            span.set_primary_pitch(next);
                        }
                        NoteSculptField::ChordVoicing => {
                            let chord = ChordVoicing::ALL
                                [(v.round().max(0.0) as usize).min(ChordVoicing::ALL.len() - 1)];
                            let scale = &resolved_scale;
                            match span.primary_pitch() {
                                PitchSpec::Degree {
                                    degree,
                                    accidental,
                                    octave,
                                    ..
                                } => {
                                    span.notes = vec![PitchSpec::Degree {
                                        degree,
                                        accidental,
                                        octave,
                                        chord,
                                    }];
                                }
                                PitchSpec::Midi(m) => {
                                    let root = cadence_core::music::analyze_chord(
                                        &span
                                            .notes
                                            .iter()
                                            .filter_map(|pt| match *pt {
                                                PitchSpec::Midi(n) => Some(n),
                                                _ => None,
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                                    .and_then(|ca| {
                                        span.notes.iter().find_map(|pt| match *pt {
                                            PitchSpec::Midi(n) if n % 12 == ca.root_pc => Some(n),
                                            _ => None,
                                        })
                                    })
                                    .unwrap_or(m);
                                    let mut midi_tones: Vec<u8> = chord
                                        .degree_offsets()
                                        .iter()
                                        .map(|&off| {
                                            cadence_core::music::step_midi_in_scale(
                                                root,
                                                i16::from(off),
                                                scale.root_midi,
                                                &scale.intervals,
                                            )
                                        })
                                        .collect();
                                    midi_tones.sort_unstable();
                                    midi_tones.dedup();
                                    span.notes =
                                        midi_tones.into_iter().map(PitchSpec::Midi).collect();
                                }
                                PitchSpec::Trigger => {
                                    span.notes = vec![PitchSpec::Degree {
                                        degree: 1,
                                        accidental: 0,
                                        octave: 0,
                                        chord,
                                    }];
                                }
                            }
                        }
                        NoteSculptField::PitchMode => {
                            let idx = v.round().max(0.0) as usize;
                            let next = match idx {
                                0 => PitchSpec::Trigger,
                                1 => match span.primary_pitch() {
                                    PitchSpec::Midi(m) => PitchSpec::Midi(m),
                                    _ => PitchSpec::Midi(60),
                                },
                                _ => match span.primary_pitch() {
                                    d @ PitchSpec::Degree { .. } => d,
                                    _ => PitchSpec::degree(1),
                                },
                            };
                            span.set_primary_pitch(next);
                        }
                        NoteSculptField::Degree => {
                            let raw = v.round().clamp(-14.0, 14.0) as i8;
                            let deg = if raw == 0 { 1 } else { raw };
                            let next = match span.primary_pitch() {
                                PitchSpec::Degree {
                                    accidental,
                                    octave,
                                    chord,
                                    ..
                                } => PitchSpec::Degree {
                                    degree: deg,
                                    accidental,
                                    octave,
                                    chord,
                                },
                                _ => PitchSpec::degree(deg),
                            };
                            span.set_primary_pitch(next);
                        }
                    }
                    Ok(span.primary_pitch())
                },
            )?;
            if new_pitch != pitch {
                if let Some(rad) = app.modals.radial_mut() {
                    rad.update_note_pitch(node, step, new_pitch);
                }
                if let PitchSpec::Midi(m) = new_pitch {
                    app.lens.phrase_cursor_midi = m;
                }
            }
            Ok(app.empty_outcome())
        }
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => crate::apply::execute_action(
            app,
            Action::SetNoteParamLock {
                node,
                step,
                pitch: Some(pitch),
                target: lock_target,
                norm: Some(clamped),
            },
        ),
        SculptTarget::SectionLoop(section) => {
            let idx = scale.denormalize(clamped).round().max(0.0) as usize;
            let passes = if idx == 0 {
                0
            } else {
                (idx + 1).min(usize::from(MAX_SECTION_LOOP_PASSES)) as u8
            };
            crate::apply::execute_action(app, Action::SetSectionLoop { section, passes })
        }
        SculptTarget::SectionKeyRoot(section) => {
            let pc = scale.denormalize(clamped).round().clamp(0.0, 11.0) as u8;
            let resolved = app
                .doc
                .project()
                .resolve_section(section)
                .map(|r| r.scale)
                .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
            let next = ScaleSpec {
                root_midi: 60 + pc,
                intervals: resolved.intervals,
            };
            crate::apply::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: Some(next),
                },
            )
        }
        SculptTarget::SectionScale(section) => {
            let idx = (scale.denormalize(clamped).round().max(0.0) as usize)
                .min(NAMED_SCALES.len().saturating_sub(1));
            let resolved = app
                .doc
                .project()
                .resolve_section(section)
                .map(|r| r.scale)
                .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
            let next = ScaleSpec {
                root_midi: resolved.root_midi,
                intervals: NAMED_SCALES[idx].intervals.to_vec(),
            };
            crate::apply::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: Some(next),
                },
            )
        }
        SculptTarget::SectionMeter(section) => {
            let idx = (scale.denormalize(clamped).round().max(0.0) as usize)
                .min(menus::METER_PRESETS.len().saturating_sub(1));
            let ts = menus::METER_PRESETS[idx];
            crate::apply::execute_action(
                app,
                Action::SetSectionMeter {
                    section,
                    time_signature: Some(ts),
                },
            )
        }
        SculptTarget::SectionPin {
            section,
            target: pin_target,
        } => crate::apply::execute_action(
            app,
            Action::SetSectionDelta {
                section,
                delta: SectionDelta::Pin {
                    target: pin_target,
                    norm: clamped,
                },
                remove: false,
            },
        ),
        SculptTarget::PolyVoices(gid) => {
            let voices = scale
                .denormalize(clamped)
                .round()
                .clamp(1.0, f32::from(MAX_POLY_VOICES_PER_GROUP)) as u8;
            let scope = match app.doc.project().graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly {
                    legato, glide_ms, ..
                }) => GroupScope::Poly {
                    voices,
                    legato: *legato,
                    glide_ms: *glide_ms,
                },
                _ => GroupScope::Poly {
                    voices,
                    legato: false,
                    glide_ms: 0.0,
                },
            };
            crate::apply::execute_action(app, Action::SetGroupScope { group: gid, scope })
        }
        SculptTarget::PolyLegato(gid) => {
            let legato = scale.denormalize(clamped).round() >= 1.0;
            let scope = match app.doc.project().graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly {
                    voices, glide_ms, ..
                }) => GroupScope::Poly {
                    voices: *voices,
                    legato,
                    glide_ms: *glide_ms,
                },
                _ => GroupScope::Poly {
                    voices: 8,
                    legato,
                    glide_ms: 0.0,
                },
            };
            crate::apply::execute_action(app, Action::SetGroupScope { group: gid, scope })
        }
        SculptTarget::PolyGlide(gid) => {
            let glide_ms = scale.denormalize(clamped).clamp(0.0, 2_000.0);
            let scope = match app.doc.project().graph.group(gid).map(|g| &g.scope) {
                Some(GroupScope::Poly { voices, legato, .. }) => GroupScope::Poly {
                    voices: *voices,
                    legato: *legato,
                    glide_ms,
                },
                _ => GroupScope::Poly {
                    voices: 8,
                    legato: false,
                    glide_ms,
                },
            };
            crate::apply::execute_action(app, Action::SetGroupScope { group: gid, scope })
        }
        SculptTarget::CurvePoint { node, index, field } => {
            let v = scale.denormalize(clamped);
            let new_idx = app.doc.commit(
                "Sculpt Curve Point",
                Some(CoalesceKey::CurvePoint(node)),
                |p, _| {
                    let Some(NodeBody::Curve(c)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not Curve");
                    };
                    let pt = c.points.get_mut(index).context("Curve point missing")?;
                    match field {
                        CurvePointSculptField::Value => {
                            pt.value = v;
                            Ok(index)
                        }
                        CurvePointSculptField::StepPos => {
                            pt.step_pos = v;
                            Ok(sort_curve_points_tracking_index(&mut c.points, index))
                        }
                        CurvePointSculptField::Shape => {
                            pt.shape = match v.round() as usize {
                                1 => SegmentShape::Linear,
                                2 => SegmentShape::Smooth,
                                3 => SegmentShape::Exp(DEFAULT_CURVE_EXP_K),
                                _ => SegmentShape::Hold,
                            };
                            Ok(index)
                        }
                    }
                },
            )?;
            if new_idx != index {
                app.lens.selected_breakpoint = new_idx;
                if let Some(rad) = app.modals.radial_mut() {
                    rad.update_curve_point_index(node, new_idx);
                }
            }
            Ok(app.empty_outcome())
        }
        SculptTarget::Slice {
            node,
            slice_index,
            field,
        } => {
            let v = scale.denormalize(clamped);
            let max_frames = app.doc.sample_buffer(node).map(|s| s.frames);
            let updated_slice_idx = app.doc.commit(
                "Sculpt Sampler Slice",
                Some(CoalesceKey::SamplerRegion(node)),
                |p, _| {
                    let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not Sampler");
                    };
                    let mut post_idx = slice_index;
                    match field {
                        SliceSculptField::Start => {
                            let fr = v.round().max(0.0) as usize;
                            if let Some(i) = slice_index {
                                if let Some(sl) = sm.slices.get_mut(i) {
                                    sl.frame = fr;
                                    normalize_slices(&mut sm.slices, max_frames);
                                    post_idx = sm.slices.iter().position(|s| s.frame == fr);
                                }
                            } else {
                                sm.sample_start = fr;
                            }
                        }
                        SliceSculptField::End => sm.sample_end = v.round().max(1.0) as usize,
                        SliceSculptField::RootMidi => {
                            sm.root_midi = v.round().clamp(0.0, 127.0) as u8;
                        }
                        SliceSculptField::LoopXfade => sm.loop_xfade_ms = v.clamp(0.0, 100.0),
                        SliceSculptField::LoopMode => {
                            sm.loop_mode = SampleLoopMode::from_index(v.round().max(0.0) as usize);
                        }
                    }
                    Ok(post_idx)
                },
            )?;
            if let Some(new_idx) = updated_slice_idx {
                app.lens.selected_slice = new_idx;
            }
            Ok(app.empty_outcome())
        }
        SculptTarget::MasterLimiterCeiling(master_id) => {
            if let Some(lim_id) = crate::lens::collect_bus_inline_insert_ids(
                app.doc.project(),
                master_id,
                BusRole::Master,
            )
            .into_iter()
            .find(|&ins_id| {
                matches!(
                    app.doc.project().graph.node(ins_id).map(|n| &n.body),
                    Some(NodeBody::Limiter(_))
                )
            }) {
                return crate::apply::execute_action(
                    app,
                    Action::SetParam {
                        target: ParamTarget::node(lim_id, LimiterPatch::PARAM_CEILING),
                        value: ParamValueInput::Norm(clamped),
                    },
                );
            }
            app.doc.commit(
                "Insert Master Limiter",
                Some(CoalesceKey::Param(ParamTarget::node(
                    master_id,
                    BusSpec::PARAM_GAIN,
                ))),
                |p, _| {
                    let mut lim_body = NodeBody::Limiter(LimiterPatch::default());
                    let _ = lim_body.write_param_norm(LimiterPatch::PARAM_CEILING, clamped);
                    let lim_id = p.graph.insert_node("Master Limiter", lim_body)?;
                    let incoming: Vec<(WireId, (NodeId, OutPort), WirePayload, bool)> = p
                        .graph
                        .wires()
                        .iter()
                        .filter_map(|(&wid, w)| {
                            (w.to.0 == master_id
                                && matches!(w.to.1, InPort::AudioIn | InPort::MainIn))
                            .then_some((wid, w.from, w.payload, w.muted))
                        })
                        .collect();
                    for (wid, _, _, _) in &incoming {
                        let _ = p.graph.disconnect_wire(*wid);
                    }
                    for (_, from, payload, muted) in incoming {
                        let nw = p
                            .graph
                            .connect_wire(from, (lim_id, InPort::AudioIn), payload)?;
                        if muted {
                            if let Some(wm) = p.graph.wire_mut(nw) {
                                wm.muted = true;
                            }
                        }
                    }
                    p.graph.connect_wire(
                        (lim_id, OutPort::Out),
                        (master_id, InPort::AudioIn),
                        WirePayload::signal_default(),
                    )?;
                    Ok(())
                },
            )?;
            Ok(app.empty_outcome())
        }
        SculptTarget::SectionPartTranspose { section, part } => {
            let semi = scale.denormalize(clamped).round().clamp(
                f32::from(SECTION_TRANSPOSE_MIN),
                f32::from(SECTION_TRANSPOSE_MAX),
            ) as i8;
            let mut spec = effective_section_activation(app.doc.project(), section, part, None);
            spec.suppress = false;
            spec.transpose_semitones = semi;
            crate::apply::execute_action(
                app,
                Action::SetSectionActivation {
                    section,
                    target: part,
                    pass: None,
                    activation: Some(spec),
                },
            )
        }
        SculptTarget::SectionPartPhase { section, part } => {
            let ph = scale
                .denormalize(clamped)
                .round()
                .clamp(f32::from(SECTION_PHASE_MIN), f32::from(SECTION_PHASE_MAX))
                as i16;
            let mut spec = effective_section_activation(app.doc.project(), section, part, None);
            spec.suppress = false;
            spec.phase_offset_steps = ph;
            crate::apply::execute_action(
                app,
                Action::SetSectionActivation {
                    section,
                    target: part,
                    pass: None,
                    activation: Some(spec),
                },
            )
        }
    }
}

/// Sort `points` by ascending `step_pos` and return the post-sort index of `tracked_index`.
pub fn sort_curve_points_tracking_index(
    points: &mut Vec<CurvePoint>,
    tracked_index: usize,
) -> usize {
    let mut tagged: Vec<(bool, CurvePoint)> = points
        .drain(..)
        .enumerate()
        .map(|(i, cp)| (i == tracked_index, cp))
        .collect();
    tagged.sort_by(|a, b| a.1.step_pos.total_cmp(&b.1.step_pos));
    let post_idx = tagged
        .iter()
        .position(|(selected, _)| *selected)
        .unwrap_or(0);
    *points = tagged.into_iter().map(|(_, cp)| cp).collect();
    post_idx
}

/// Reset a [`SculptTarget`] via `Backspace`: clears optional `Section` overrides (`BPM`, `Swing`,
/// `Capo`, `Key`, `Scale`, `Meter`, `Loop`, `Pin`, `PhaseOffset`, `Transpose`) and per-hit
/// `NoteLock`s cleanly back to inherit/none, and delegates standard parameters to `Action::ResetParam`.
pub fn reset_sculpt_target(
    app: &mut App,
    target: SculptTarget,
    scale: ValueScale,
    default_norm: f32,
) -> Result<AppOutcome> {
    match target {
        SculptTarget::Param(pt) => {
            crate::apply::execute_action(app, Action::ResetParam { target: pt })
        }
        SculptTarget::SectionLoop(section) => {
            crate::apply::execute_action(app, Action::SetSectionLoop { section, passes: 0 })
        }
        SculptTarget::SectionKeyRoot(section) | SculptTarget::SectionScale(section) => {
            crate::apply::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: None,
                },
            )
        }
        SculptTarget::SectionMeter(section) => crate::apply::execute_action(
            app,
            Action::SetSectionMeter {
                section,
                time_signature: None,
            },
        ),
        SculptTarget::SectionPin {
            section,
            target: pin_target,
        } => crate::apply::execute_action(
            app,
            Action::SetSectionDelta {
                section,
                delta: SectionDelta::Pin {
                    target: pin_target,
                    norm: 0.0,
                },
                remove: true,
            },
        ),
        SculptTarget::SectionPartTranspose { section, part } => {
            let mut spec = effective_section_activation(app.doc.project(), section, part, None);
            spec.transpose_semitones = 0;
            let drop_override = spec == ActivationSpec::full()
                && section_inherits_active_part(app.doc.project(), section, part);
            crate::apply::execute_action(
                app,
                Action::SetSectionActivation {
                    section,
                    target: part,
                    pass: None,
                    activation: (!drop_override).then_some(spec),
                },
            )
        }
        SculptTarget::SectionPartPhase { section, part } => {
            let mut spec = effective_section_activation(app.doc.project(), section, part, None);
            spec.phase_offset_steps = 0;
            let drop_override = spec == ActivationSpec::full()
                && section_inherits_active_part(app.doc.project(), section, part);
            crate::apply::execute_action(
                app,
                Action::SetSectionActivation {
                    section,
                    target: part,
                    pass: None,
                    activation: (!drop_override).then_some(spec),
                },
            )
        }
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => crate::apply::execute_action(
            app,
            Action::SetNoteParamLock {
                node,
                step,
                pitch: Some(pitch),
                target: lock_target,
                norm: None,
            },
        ),
        other => write_sculpt_norm(app, other, scale, default_norm),
    }
}
