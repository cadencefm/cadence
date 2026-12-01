//! Floating Dual-Pane `Sheet` router, live `TaggedForm` hot-apply, `FilterList`
//! activation, and `:` command palette dispatch.

use crate::action::{
    Action, AppOutcome, AudioInputConfig, AudioStreamConfig, HostCommand, ParamValueInput,
};
use crate::authoring::infer_best_connection;
use crate::radial::SheetRequest;
use crate::sheet::{
    builders, catalogs, FilterItemPayload, FormControl, FormFieldId, SheetKind, SheetStepOutcome,
};
use crate::App;
use cadence_core::config::{ThemeId, TopBarMeterMode};
use cadence_core::graph::{
    out_port_signal, ClusterEndpoint, GroupScope, InPort, MacroSpec, NodeBody, NodeId, OutPort,
    ParamTarget, SignalKind, SubgraphPreset,
};
use cadence_core::midi_map::{MidiPadMode, MidiValueMode};
use cadence_core::music::NAMED_SCALES;
use cadence_core::runtime::{
    AudioInputMode, InputMonitorMode, STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};
use cadence_core::sampler::SamplePreview;

pub fn route_sheet(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    let Some(mut sheet) = app.sheet.take() else {
        return app.empty_outcome();
    };
    let kind = sheet.kind;
    match sheet.handle_key(key) {
        SheetStepOutcome::Consumed => {
            app.sheet = Some(sheet);
            app.empty_outcome()
        }
        SheetStepOutcome::Close => app.empty_outcome(),
        SheetStepOutcome::SwitchTab(tab) => {
            app.sheet = Some(match kind {
                SheetKind::Settings => builders::build_settings_sheet(
                    tab,
                    &app.config,
                    &app.midi,
                    app.host_io.as_ref(),
                ),
                SheetKind::Devices => {
                    builders::build_devices_sheet(tab, &app.config, &app.midi, app.host_io.as_ref())
                }
                SheetKind::Browser { target_sampler } => catalogs::build_browser_sheet(
                    tab,
                    target_sampler,
                    app.doc.project_path(),
                    &app.config,
                    app.host_io.as_ref(),
                ),
                _ => {
                    sheet.active_tab = tab;
                    sheet
                }
            });
            app.empty_outcome()
        }
        SheetStepOutcome::HotApplyForm { field, control } => {
            app.sheet = Some(sheet);
            apply_sheet_form_change(app, field, control)
        }
        SheetStepOutcome::AuditionSample(path) => {
            app.sheet = Some(sheet);
            if let Ok(sample) = app.host_io.load_sample_file(&path, None) {
                app.outcome_with_commands(vec![HostCommand::AuditionSample(SamplePreview::full(
                    sample,
                ))])
            } else {
                app.empty_outcome()
            }
        }
        SheetStepOutcome::ActivateItem(payload) => activate_sheet_payload(app, kind, payload),
        SheetStepOutcome::SubmitCommandText(cmd) => execute_colon_command(app, &cmd),
    }
}

fn apply_sheet_form_change(app: &mut App, field: FormFieldId, control: FormControl) -> AppOutcome {
    match field {
        FormFieldId::Theme
        | FormFieldId::ShowTopBarCpu
        | FormFieldId::TopBarMeter
        | FormFieldId::ShowKeyHints
        | FormFieldId::DefaultBpm
        | FormFieldId::DefaultRootMidi
        | FormFieldId::DefaultScale
        | FormFieldId::AutoRecordTakes => apply_ui_or_defaults_field(app, field, control),
        FormFieldId::OutputDevice
        | FormFieldId::SampleRate
        | FormFieldId::BufferSize
        | FormFieldId::InputDevice
        | FormFieldId::InputMode
        | FormFieldId::InputMonitor
        | FormFieldId::LatencyTrim
        | FormFieldId::TriggerTestTone => apply_audio_field(app, field, control),
        _ => apply_midi_or_macro_field(app, field, control),
    }
}

fn apply_ui_or_defaults_field(
    app: &mut App,
    field: FormFieldId,
    control: FormControl,
) -> AppOutcome {
    match (field, control) {
        (FormFieldId::Theme, FormControl::SegmentedChoice { selected, .. }) => {
            app.config.theme = match selected {
                1 => ThemeId::MidnightNeon,
                2 => ThemeId::StudioLight,
                _ => ThemeId::CadenceDark,
            };
        }
        (FormFieldId::ShowTopBarCpu, FormControl::Toggle(v)) => app.config.show_top_bar_cpu = v,
        (FormFieldId::TopBarMeter, FormControl::SegmentedChoice { selected, .. }) => {
            app.config.top_bar_meter = match selected {
                1 => TopBarMeterMode::Always,
                2 => TopBarMeterMode::Off,
                _ => TopBarMeterMode::Auto,
            };
        }
        (FormFieldId::ShowKeyHints, FormControl::Toggle(v)) => app.config.show_key_hints = v,
        (FormFieldId::DefaultBpm, FormControl::ContinuousBar { norm, scale, .. }) => {
            app.config.default_bpm = f64::from(scale.denormalize(norm));
        }
        (FormFieldId::DefaultRootMidi, FormControl::ContinuousBar { norm, scale, .. }) => {
            app.config.default_root_midi = scale.denormalize(norm).round().clamp(24.0, 84.0) as u8;
        }
        (FormFieldId::DefaultScale, FormControl::PopupList { selected, .. }) => {
            if let Some(sc) = NAMED_SCALES.get(selected) {
                app.config.default_scale = sc.id.to_string();
            }
        }
        (FormFieldId::AutoRecordTakes, FormControl::Toggle(v)) => app.config.auto_record_takes = v,
        _ => {}
    }
    let _ = app.host_io.save_user_config(&app.config);
    app.empty_outcome()
}

fn apply_audio_field(app: &mut App, field: FormFieldId, control: FormControl) -> AppOutcome {
    match (field, control) {
        (FormFieldId::OutputDevice, FormControl::PopupList { options, selected }) => {
            let dev = (selected > 0)
                .then(|| options.get(selected).cloned())
                .flatten();
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: Some(AudioStreamConfig {
                    output_device: dev,
                    sample_rate: app.config.audio_sample_rate,
                    buffer_frames: app.config.audio_buffer_size,
                }),
                input: None,
                latency_trim_ms: None,
            })
        }
        (FormFieldId::SampleRate, FormControl::SegmentedChoice { selected, .. }) => {
            let sr = (selected > 0)
                .then(|| STANDARD_SAMPLE_RATES.get(selected - 1).copied())
                .flatten();
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: Some(AudioStreamConfig {
                    output_device: app.config.audio_output_device.clone(),
                    sample_rate: sr,
                    buffer_frames: app.config.audio_buffer_size,
                }),
                input: None,
                latency_trim_ms: None,
            })
        }
        (FormFieldId::BufferSize, FormControl::SegmentedChoice { selected, .. }) => {
            let buf = (selected > 0)
                .then(|| STANDARD_BUFFER_SIZES.get(selected - 1).copied())
                .flatten();
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: Some(AudioStreamConfig {
                    output_device: app.config.audio_output_device.clone(),
                    sample_rate: app.config.audio_sample_rate,
                    buffer_frames: buf,
                }),
                input: None,
                latency_trim_ms: None,
            })
        }
        (FormFieldId::InputDevice, FormControl::PopupList { options, selected }) => {
            let dev = (selected > 0)
                .then(|| options.get(selected).cloned())
                .flatten();
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: None,
                input: Some(AudioInputConfig {
                    input_device: dev,
                    mode: app.config.audio_input_mode,
                    monitor: app.config.audio_input_monitor,
                }),
                latency_trim_ms: None,
            })
        }
        (FormFieldId::InputMode, FormControl::SegmentedChoice { selected, .. }) => {
            let mode = match selected {
                1 => AudioInputMode::MonoLeft,
                2 => AudioInputMode::MonoRight,
                _ => AudioInputMode::Stereo,
            };
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: None,
                input: Some(AudioInputConfig {
                    input_device: app.config.audio_input_device.clone(),
                    mode,
                    monitor: app.config.audio_input_monitor,
                }),
                latency_trim_ms: None,
            })
        }
        (FormFieldId::InputMonitor, FormControl::SegmentedChoice { selected, .. }) => {
            let monitor = match selected {
                1 => InputMonitorMode::Auto,
                2 => InputMonitorMode::On,
                _ => InputMonitorMode::Off,
            };
            app.run_or_banner(Action::ConfigureAudioInput {
                stream: None,
                input: Some(AudioInputConfig {
                    input_device: app.config.audio_input_device.clone(),
                    mode: app.config.audio_input_mode,
                    monitor,
                }),
                latency_trim_ms: None,
            })
        }
        (FormFieldId::LatencyTrim, FormControl::ContinuousBar { norm, scale, .. }) => app
            .run_or_banner(Action::ConfigureAudioInput {
                stream: None,
                input: None,
                latency_trim_ms: Some(scale.denormalize(norm)),
            }),
        (FormFieldId::TriggerTestTone, _) => {
            app.outcome_with_commands(vec![HostCommand::TriggerTestTone])
        }
        _ => app.empty_outcome(),
    }
}

fn apply_midi_or_macro_field(
    app: &mut App,
    field: FormFieldId,
    control: FormControl,
) -> AppOutcome {
    match (field, control) {
        (FormFieldId::MidiInPort, FormControl::TextPath { text }) => {
            app.config.midi_in_port = (!text.trim().is_empty()).then(|| text.trim().to_string());
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        (FormFieldId::MidiOutPort, FormControl::TextPath { text }) => {
            app.config.midi_out_port = (!text.trim().is_empty()).then(|| text.trim().to_string());
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        (FormFieldId::MidiProfile, FormControl::SegmentedChoice { options, selected }) => {
            if let Some(p) = options.get(selected) {
                app.config.midi_profile = p.clone();
                app.config.midi_profile_path = None;
                app.midi
                    .set_profile(cadence_core::midi_map::MidiProfile::by_id(p));
                let _ = app.host_io.save_user_config(&app.config);
            }
            app.empty_outcome()
        }
        (FormFieldId::MidiEncoderMode, FormControl::SegmentedChoice { selected, .. }) => {
            app.midi.encoder_mode = match selected {
                1 => MidiValueMode::RelativeSigned,
                2 => MidiValueMode::RelativeOffset64,
                _ => MidiValueMode::Absolute,
            };
            app.empty_outcome()
        }
        (FormFieldId::MidiPickup, FormControl::Toggle(v)) => {
            app.config.midi_pickup = v;
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        (FormFieldId::MidiPadMode, FormControl::SegmentedChoice { selected, .. }) => {
            app.config.midi_pad_mode = match selected {
                1 => MidiPadMode::Sections,
                2 => MidiPadMode::Mutes,
                _ => MidiPadMode::Notes,
            };
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        (FormFieldId::MacroValue(nid), FormControl::ContinuousBar { norm, .. }) => app
            .run_or_banner(Action::SetParam {
                target: ParamTarget::node(nid, MacroSpec::PARAM_VALUE),
                value: ParamValueInput::Norm(norm),
            }),
        (FormFieldId::CreateMacro, _) => {
            let out = app.run_or_banner(Action::CreateNode {
                name: "Macro".into(),
                body: NodeBody::Macro(MacroSpec::default()),
                group: None,
            });
            app.sheet = Some(catalogs::build_macros_sheet(app.doc.project()));
            out
        }
        _ => app.empty_outcome(),
    }
}

fn activate_sheet_payload(
    app: &mut App,
    kind: SheetKind,
    payload: FilterItemPayload,
) -> AppOutcome {
    match payload {
        FilterItemPayload::SamplePath { label, .. } => {
            let target_sampler = match kind {
                SheetKind::Browser {
                    target_sampler: Some(s),
                } => Some(s),
                _ => app.nav.focus.as_node().filter(|&nid| {
                    matches!(
                        app.doc.project().graph.node(nid).map(|n| &n.body),
                        Some(NodeBody::Sampler(_))
                    )
                }),
            };
            if let Some(nid) = target_sampler {
                app.run_or_banner(Action::LoadSample {
                    node: nid,
                    path: label,
                })
            } else {
                let mut out = app.run_or_banner(Action::CreateNode {
                    name: "Sampler".into(),
                    body: NodeBody::Sampler(cadence_core::rack::SamplerModule::default()),
                    group: None,
                });
                if let Some(nid) = out.created_node {
                    out.merge(app.run_or_banner(Action::LoadSample {
                        node: nid,
                        path: label,
                    }));
                    app.nav.commit_node(nid, app.doc.project());
                }
                out
            }
        }
        FilterItemPayload::SubgraphPreset(preset) => {
            let attach_to = infer_sheet_preset_attach_target(app, &preset);
            let out = app.run_or_banner(Action::InsertPreset { preset, attach_to });
            if let Some((dst_id, _)) = attach_to {
                if let Some(gid) = out
                    .created_group
                    .filter(|&gid| app.doc.project().graph.group(gid).is_some_and(|g| g.folded))
                {
                    app.nav.commit_node(dst_id, app.doc.project());
                    app.nav.focus = ClusterEndpoint::FoldedGroup(gid);
                } else if let Some(nid) = out.created_node {
                    app.nav.commit_node(nid, app.doc.project());
                }
            } else if let Some(nid) = out.created_node.filter(|_| {
                out.created_group.is_none_or(|gid| {
                    app.doc
                        .project()
                        .graph
                        .group(gid)
                        .is_some_and(|g| !g.folded)
                })
            }) {
                app.nav.commit_node(nid, app.doc.project());
            }
            out
        }
        FilterItemPayload::FileAction(act) | FilterItemPayload::CommandAction(act) => {
            app.run_or_banner(act)
        }
        FilterItemPayload::OpenSheet(sk) => {
            match sk {
                SheetKind::Settings => app.open_sheet_request(SheetRequest::Settings),
                SheetKind::Devices => app.open_sheet_request(SheetRequest::Devices),
                _ => {}
            }
            app.empty_outcome()
        }
        FilterItemPayload::CreateMacro => app.run_or_banner(Action::CreateNode {
            name: "Macro".into(),
            body: NodeBody::Macro(MacroSpec::default()),
            group: None,
        }),
        FilterItemPayload::HelpEntry { .. } => app.empty_outcome(),
    }
}

fn infer_sheet_preset_attach_target(
    app: &App,
    preset: &SubgraphPreset,
) -> Option<(NodeId, InPort)> {
    let project = app.doc.project();
    let has_audio_exit = preset.exit_port.is_some_and(|(nid, port)| {
        preset
            .graph
            .node(nid)
            .and_then(|n| out_port_signal(&n.body, port))
            == Some(SignalKind::Audio)
    });
    let has_kit_audio = preset.graph.groups().values().any(|g| {
        matches!(&g.scope, GroupScope::Kit { zones } if zones.iter().any(|z| {
            z.nodes.iter().any(|&nid| {
                preset
                    .graph
                    .node(nid)
                    .and_then(|n| out_port_signal(&n.body, OutPort::Out))
                    == Some(SignalKind::Audio)
            })
        }))
    });
    if has_audio_exit || has_kit_audio {
        let focused_bus = app.nav.focus.as_node().filter(|&nid| {
            matches!(
                project.graph.node(nid).map(|n| &n.body),
                Some(NodeBody::Bus(_))
            )
        });
        return focused_bus
            .or_else(|| project.graph.master_bus_id())
            .map(|bus_id| (bus_id, InPort::AudioIn));
    }

    app.nav
        .focus
        .as_node()
        .zip(preset.exit_port)
        .and_then(|(dst_id, (exit_nid, exit_port))| {
            let exit_body = &preset.graph.node(exit_nid)?.body;
            let dst_body = &project.graph.node(dst_id)?.body;
            let (_, in_port, _) = infer_best_connection(
                exit_body,
                (exit_nid, exit_port),
                dst_body,
                dst_id,
                app.nav.last_sculpted_param,
            )
            .ok()?;
            Some((dst_id, in_port))
        })
}

fn execute_colon_command(app: &mut App, raw: &str) -> AppOutcome {
    let trimmed = raw.trim().strip_prefix(':').unwrap_or(raw.trim());
    if let Ok(action) = serde_json::from_str::<Action>(trimmed) {
        return app.run_or_banner(action);
    }
    let mut parts = trimmed.split_whitespace();
    match parts.next().unwrap_or("") {
        "q" | "quit" => {
            let mut out = app.empty_outcome();
            out.quit = true;
            out.commands.push(HostCommand::Quit);
            out
        }
        "w" | "save" => app.run_or_banner(Action::Save {
            path: parts.next().map(std::path::PathBuf::from),
        }),
        "e" | "load" | "open" => match parts.next() {
            Some(p) => app.run_or_banner(Action::Load { path: p.into() }),
            None => app.empty_outcome(),
        },
        "export" => app.run_or_banner(Action::Export {
            path: parts.next().unwrap_or("render.wav").into(),
            bars: None,
            stems: false,
        }),
        "settings" => {
            app.open_sheet_request(SheetRequest::Settings);
            app.empty_outcome()
        }
        "devices" => {
            app.open_sheet_request(SheetRequest::Devices);
            app.empty_outcome()
        }
        "bpm" | "tempo" => match parts.next().and_then(|s| s.parse::<f64>().ok()) {
            Some(bpm) => app.run_or_banner(Action::SetTempo { bpm }),
            None => app.empty_outcome(),
        },
        _ => {
            app.status = Some(format!("Unknown command: {trimmed}"));
            app.empty_outcome()
        }
    }
}
