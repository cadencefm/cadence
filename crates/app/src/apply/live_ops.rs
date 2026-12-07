//! Live transport, Section cue, `LiveValue` performance rides, MIDI Learn,
//! and audio device reconfiguration action handlers.

use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand};
use crate::param_ops::{resolve_param_spec, write_param_norm};
use crate::App;
use anyhow::{bail, ensure, Result};
use cadence_core::eval::{compile_audition_plan_in, CompileContext};
use cadence_core::graph::NodeBody;
use cadence_core::runtime::{
    AudioInputRequest, AudioStreamRequest, TransportIntent, MAX_AUDIO_LATENCY_TRIM_MS,
    MIN_AUDIO_LATENCY_TRIM_MS,
};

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
                    let tl = app.cached_timeline();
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
            app.status = Some("Cleared meter clip latches".into());
            out.commands.push(HostCommand::ClearClips);
        }
        Action::AuditionNode { node } => {
            if let Some(nid) = node {
                let compile_ctx = CompileContext::with_filter_grooves(&app.filter_grooves);
                compile_audition_plan_in(app.doc.project(), nid, &compile_ctx)?;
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
                        write_param_norm(p, t, norm)?;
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
                app.config.audio_input_latency_ms =
                    trim.clamp(MIN_AUDIO_LATENCY_TRIM_MS, MAX_AUDIO_LATENCY_TRIM_MS);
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
