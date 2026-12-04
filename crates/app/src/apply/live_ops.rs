//! Live transport, Section cue, `LiveValue` performance rides, MIDI Learn,
//! audio device reconfiguration, and unified `SculptTarget` normalized writer.

use super::leaf_ops::{resolve_param_spec, write_target_in_project};
use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand, ParamValueInput};
use crate::document::CoalesceKey;
use crate::radial::{CurvePointSculptField, NoteSculptField, SculptTarget, SliceSculptField};
use crate::score_walk::walk_score;
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::graph::{
    ChordVoicing, GroupScope, NodeBody, PitchSpec, ScaleSpec, SectionDelta, SegmentShape,
    ValueScale,
};
use cadence_core::runtime::{AudioInputRequest, AudioStreamRequest, TransportIntent};
use cadence_core::sampler::SampleLoopMode;

pub fn apply_live_and_transport(app: &mut App, action: Action) -> Result<AppOutcome> {
    let mut out = AppOutcome::default();
    match action {
        Action::CueSection { section, pass } => {
            if let Some(sid) = section {
                ensure!(
                    matches!(
                        app.doc.project().graph.node(sid).map(|n| &n.body),
                        Some(NodeBody::Section(_))
                    ),
                    "Cue target {sid} must be an existing Section"
                );
                app.transport.cued_section = Some((sid, pass));
                if !app.transport.playing {
                    let tl = walk_score(app.doc.project());
                    if let Some(sp) = tl.find_section_span(sid, pass) {
                        app.transport.step = sp.start_step;
                        app.nav.active_section = sid;
                        out.commands
                            .push(HostCommand::Transport(TransportIntent::Seek {
                                step: sp.start_step,
                            }));
                    }
                }
            } else {
                app.transport.cued_section = None;
            }
        }
        Action::SetVamp { enabled } => app.transport.vamp = enabled,
        Action::SetFollow { enabled } => app.transport.follow = enabled,
        Action::SetPlay { playing } => {
            app.transport.playing = playing;
            out.commands
                .push(HostCommand::Transport(TransportIntent::Play { playing }));
        }
        Action::SeekStep { step } => {
            app.transport.step = step;
            out.commands
                .push(HostCommand::Transport(TransportIntent::Seek { step }));
        }
        Action::ClearClips => {
            out.commands.push(HostCommand::ClearClips);
        }
        Action::AuditionNode { node } => {
            if let Some(nid) = node {
                let compile_ctx = cadence_core::eval::CompileContext::empty();
                cadence_core::eval::compile_audition_plan_in(app.doc.project(), nid, &compile_ctx)?;
                out.merge(app.start_audition(AuditionCommand::Node(nid)));
            } else {
                out.merge(app.stop_audition());
            }
        }
        Action::LiveValue { target, norm } => {
            resolve_param_spec(app.doc.project(), target)?;
            app.live_values.insert(target, norm.clamp(0.0, 1.0));
        }
        Action::ReleaseLiveValues => {
            app.live_values.clear();
        }
        Action::KeepLiveValues => {
            if !app.live_values.is_empty() {
                let held = std::mem::take(&mut app.live_values);
                app.doc.commit("Keep Live Values", None, |p, _| {
                    for (t, norm) in held {
                        write_target_in_project(p, t, norm)?;
                    }
                    Ok(())
                })?;
            }
        }
        Action::ArmMidiLearn { target } => {
            if let Some(t) = target {
                t.validate()?;
            }
            app.midi.arm_learn(target);
        }
        Action::BindMidi {
            source,
            mode,
            target,
        } => {
            source.validate()?;
            target.validate()?;
            let lbl = app.midi.target_label(app.doc.project(), target);
            app.midi.bind_labeled(source, mode, target, Some(lbl));
            app.config.midi_mappings = app.midi.bindings.clone();
            let _ = app.host_io.save_user_config(&app.config);
        }
        Action::UnbindMidi { id } => {
            if app.midi.unbind(id) {
                app.config.midi_mappings = app.midi.bindings.clone();
                let _ = app.host_io.save_user_config(&app.config);
            }
        }
        Action::ToggleAudioRecord { armed } => {
            let next = armed.unwrap_or(!app.transport.record_armed);
            app.transport.record_armed = next;
            out.commands.push(HostCommand::SetCaptureArmed(next));
        }
        Action::ConfigureAudioInput {
            stream,
            input,
            latency_trim_ms,
        } => {
            if let Some(st) = stream {
                app.config.audio_output_device = st.output_device.clone();
                app.config.audio_sample_rate = st.sample_rate;
                app.config.audio_buffer_size = st.buffer_frames;
                out.commands
                    .push(HostCommand::ReconfigureAudioStream(AudioStreamRequest {
                        output_device: st.output_device,
                        sample_rate: st.sample_rate,
                        buffer_frames: st.buffer_frames,
                    }));
            }
            if let Some(trim) = latency_trim_ms {
                app.config.audio_input_latency_ms = trim.clamp(-250.0, 250.0);
            }
            if let Some(inp) = input {
                app.config.audio_input_device = inp.input_device.clone();
                app.config.audio_input_mode = inp.mode;
                app.config.audio_input_monitor = inp.monitor;
                out.commands.push(HostCommand::ReconfigureAudioInput {
                    request: AudioInputRequest {
                        input_device: inp.input_device,
                        mode: inp.mode,
                        monitor: inp.monitor,
                    },
                    latency_trim_ms: app.config.audio_input_latency_ms,
                });
            }
            app.config.validate()?;
            let _ = app.host_io.save_user_config(&app.config);
        }
        _ => bail!("Unhandled live action"),
    }
    Ok(out)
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
        SculptTarget::Param(pt) => super::execute_action(
            app,
            Action::SetParam {
                target: pt,
                value: ParamValueInput::Norm(clamped),
            },
        ),
        SculptTarget::ProjectBpm => super::execute_action(
            app,
            Action::SetTempo {
                bpm: f64::from(scale.denormalize(clamped)),
            },
        ),
        SculptTarget::ProjectSwing => super::execute_action(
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
                    app.leaf.cursor_midi = m;
                }
            }
            Ok(app.empty_outcome())
        }
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => super::execute_action(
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
            let passes = if idx == 0 { 0 } else { (idx + 1).min(16) as u8 };
            super::execute_action(app, Action::SetSectionLoop { section, passes })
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
            super::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: Some(next),
                },
            )
        }
        SculptTarget::SectionScale(section) => {
            let idx = (scale.denormalize(clamped).round().max(0.0) as usize)
                .min(cadence_core::music::NAMED_SCALES.len().saturating_sub(1));
            let resolved = app
                .doc
                .project()
                .resolve_section(section)
                .map(|r| r.scale)
                .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
            let next = ScaleSpec {
                root_midi: resolved.root_midi,
                intervals: cadence_core::music::NAMED_SCALES[idx].intervals.to_vec(),
            };
            super::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: Some(next),
                },
            )
        }
        SculptTarget::SectionMeter(section) => {
            let idx = (scale.denormalize(clamped).round().max(0.0) as usize)
                .min(crate::radial::menus::METER_PRESETS.len().saturating_sub(1));
            let ts = crate::radial::menus::METER_PRESETS[idx];
            super::execute_action(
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
        } => super::execute_action(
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
            let voices = scale.denormalize(clamped).round().clamp(1.0, 16.0) as u8;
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
            super::execute_action(app, Action::SetGroupScope { group: gid, scope })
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
            super::execute_action(app, Action::SetGroupScope { group: gid, scope })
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
            super::execute_action(app, Action::SetGroupScope { group: gid, scope })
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
                            let mut tagged: Vec<(bool, cadence_core::graph::CurvePoint)> = c
                                .points
                                .drain(..)
                                .enumerate()
                                .map(|(i, cp)| (i == index, cp))
                                .collect();
                            tagged.sort_by(|a, b| a.1.step_pos.total_cmp(&b.1.step_pos));
                            let post_idx = tagged
                                .iter()
                                .position(|(selected, _)| *selected)
                                .unwrap_or(0);
                            c.points = tagged.into_iter().map(|(_, cp)| cp).collect();
                            Ok(post_idx)
                        }
                        CurvePointSculptField::Shape => {
                            pt.shape = match v.round() as usize {
                                1 => SegmentShape::Linear,
                                2 => SegmentShape::Smooth,
                                3 => SegmentShape::Exp(2.0),
                                _ => SegmentShape::Hold,
                            };
                            Ok(index)
                        }
                    }
                },
            )?;
            if new_idx != index {
                app.leaf.selected_point = new_idx;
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
            app.doc.commit(
                "Sculpt Sampler Slice",
                Some(CoalesceKey::SamplerRegion(node)),
                |p, _| {
                    let Some(NodeBody::Sampler(sm)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not Sampler");
                    };
                    match field {
                        SliceSculptField::Start => {
                            let fr = v.round().max(0.0) as usize;
                            if let Some(sl) = slice_index.and_then(|i| sm.slices.get_mut(i)) {
                                sl.frame = fr;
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
                    Ok(())
                },
            )?;
            Ok(app.empty_outcome())
        }
        SculptTarget::MasterLimiterCeiling(master_id) => {
            if let Some(lim_id) = crate::lens::collect_bus_inline_insert_ids(
                app.doc.project(),
                master_id,
                cadence_core::graph::BusRole::Master,
            )
            .into_iter()
            .find(|&ins_id| {
                matches!(
                    app.doc.project().graph.node(ins_id).map(|n| &n.body),
                    Some(NodeBody::Limiter(_))
                )
            }) {
                return super::execute_action(
                    app,
                    Action::SetParam {
                        target: cadence_core::graph::ParamTarget::node(
                            lim_id,
                            cadence_core::graph::ParamId(0),
                        ),
                        value: ParamValueInput::Norm(clamped),
                    },
                );
            }
            app.doc.commit(
                "Insert Master Limiter",
                Some(CoalesceKey::Param(cadence_core::graph::ParamTarget::node(
                    master_id,
                    cadence_core::graph::ParamId(0),
                ))),
                |p, _| {
                    let mut lim_body =
                        NodeBody::Limiter(cadence_core::mixer::LimiterPatch::default());
                    let _ = lim_body.write_param_norm(cadence_core::graph::ParamId(0), clamped);
                    let lim_id = p.graph.insert_node("Master Limiter", lim_body)?;
                    let incoming: Vec<(
                        cadence_core::graph::WireId,
                        (cadence_core::graph::NodeId, cadence_core::graph::OutPort),
                        cadence_core::graph::WirePayload,
                        bool,
                    )> = p
                        .graph
                        .wires()
                        .iter()
                        .filter_map(|(&wid, w)| {
                            (w.to.0 == master_id
                                && matches!(
                                    w.to.1,
                                    cadence_core::graph::InPort::AudioIn
                                        | cadence_core::graph::InPort::MainIn
                                ))
                            .then_some((wid, w.from, w.payload, w.muted))
                        })
                        .collect();
                    for (wid, _, _, _) in &incoming {
                        let _ = p.graph.disconnect_wire(*wid);
                    }
                    for (_, from, payload, muted) in incoming {
                        let nw = p.graph.connect_wire(
                            from,
                            (lim_id, cadence_core::graph::InPort::AudioIn),
                            payload,
                        )?;
                        if muted {
                            if let Some(wm) = p.graph.wire_mut(nw) {
                                wm.muted = true;
                            }
                        }
                    }
                    p.graph.connect_wire(
                        (lim_id, cadence_core::graph::OutPort::Out),
                        (master_id, cadence_core::graph::InPort::AudioIn),
                        cadence_core::graph::WirePayload::signal_default(),
                    )?;
                    Ok(())
                },
            )?;
            Ok(app.empty_outcome())
        }
        SculptTarget::SectionPartTranspose { section, part } => {
            let semi = scale.denormalize(clamped).round().clamp(-24.0, 24.0) as i8;
            super::execute_action(
                app,
                Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::transpose(part, semi),
                    remove: false,
                },
            )
        }
        SculptTarget::SectionPartPhase { section, part } => {
            let ph = scale.denormalize(clamped).round().clamp(-16.0, 16.0) as i16;
            super::execute_action(
                app,
                Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::phase_offset(part, ph),
                    remove: false,
                },
            )
        }
    }
}

/// Reset a [`SculptTarget`] via `Backspace`: clears optional `Section` overrides (`BPM`, `Swing`,
/// `Key`, `Scale`, `Meter`, `Loop`, `Pin`) and per-hit `NoteLock`s cleanly back to inherit/none,
/// and delegates standard parameters to `Action::ResetParam`.
pub fn reset_sculpt_target(
    app: &mut App,
    target: SculptTarget,
    scale: ValueScale,
    default_norm: f32,
) -> Result<AppOutcome> {
    match target {
        SculptTarget::Param(pt) => super::execute_action(app, Action::ResetParam { target: pt }),
        SculptTarget::SectionLoop(section) => {
            super::execute_action(app, Action::SetSectionLoop { section, passes: 0 })
        }
        SculptTarget::SectionKeyRoot(section) | SculptTarget::SectionScale(section) => {
            super::execute_action(
                app,
                Action::SetSectionKey {
                    section,
                    scale: None,
                },
            )
        }
        SculptTarget::SectionMeter(section) => super::execute_action(
            app,
            Action::SetSectionMeter {
                section,
                time_signature: None,
            },
        ),
        SculptTarget::SectionPin {
            section,
            target: pin_target,
        } => super::execute_action(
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
        SculptTarget::NoteLock {
            node,
            step,
            pitch,
            target: lock_target,
        } => super::execute_action(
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
