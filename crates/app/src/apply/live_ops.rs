//! Live transport, Section cue, `LiveValue` performance rides, MIDI Learn,
//! audio device reconfiguration, and unified `SculptTarget` normalized writer.

use super::leaf_ops::{resolve_param_spec, write_target_in_project};
use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand, ParamValueInput};
use crate::document::CoalesceKey;
use crate::radial::{CurvePointSculptField, NoteSculptField, SculptTarget, SliceSculptField};
use crate::score_walk::walk_score;
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::graph::{ChordVoicing, NodeBody, PitchSpec, SegmentShape, ValueScale};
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
        Action::AuditionNode { node } => {
            if let Some(nid) = node {
                cadence_core::eval::compile_audition_plan(app.doc.project(), nid)?;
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
            let new_pitch = app.doc.commit(
                "Sculpt Note",
                Some(CoalesceKey::Note { node, step }),
                |p, _| {
                    let Some(NodeBody::Notes(ns)) = p.graph.node_mut(node).map(|n| &mut n.body)
                    else {
                        bail!("Node {node} is not Notes");
                    };
                    let idx = ns
                        .events
                        .iter()
                        .position(|ev| ev.step == step && ev.pitch == pitch)
                        .or_else(|| ns.events.iter().position(|ev| ev.step == step))
                        .context("Target note does not exist")?;
                    let span = &mut ns.events[idx];
                    match field {
                        NoteSculptField::Velocity => span.velocity = v.clamp(0.0, 1.0),
                        NoteSculptField::Gate => span.gate = v,
                        NoteSculptField::Probability => span.probability = v.clamp(0.0, 1.0),
                        NoteSculptField::Ratchet => span.ratchet = v.round().clamp(1.0, 8.0) as u8,
                        NoteSculptField::Micro => span.micro = v.round().clamp(-45.0, 45.0) as i8,
                        NoteSculptField::Slide => span.slide = v >= 0.5,
                        NoteSculptField::Octave => {
                            let oct = v.round().clamp(-5.0, 5.0) as i8;
                            span.pitch = match span.pitch {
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
                        }
                        NoteSculptField::ChordVoicing => {
                            let chord = ChordVoicing::ALL
                                [(v.round().max(0.0) as usize).min(ChordVoicing::ALL.len() - 1)];
                            span.pitch = match span.pitch {
                                PitchSpec::Degree {
                                    degree,
                                    accidental,
                                    octave,
                                    ..
                                } => PitchSpec::Degree {
                                    degree,
                                    accidental,
                                    octave,
                                    chord,
                                },
                                _ => PitchSpec::Degree {
                                    degree: 1,
                                    accidental: 0,
                                    octave: 0,
                                    chord,
                                },
                            };
                        }
                    }
                    Ok(span.pitch)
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
    }
}
