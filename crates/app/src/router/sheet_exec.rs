//! Floating Dual-Pane `Sheet` router, live `TaggedForm` hot-apply, `FilterList`
//! activation, non-destructive `PreviewSession`, and non-Ex Action Palette dispatch.

use crate::action::{Action, AppOutcome, AudioInputConfig, AudioStreamConfig, AuditionCommand};
use crate::authoring::infer_best_connection;
use crate::commands;
use crate::modal::ConfirmAction;
use crate::sheet::{
    builders, catalogs, ActivePreviewKind, FilterItemPayload, FormControl, FormFieldId, SheetBody,
    SheetKind, SheetStepOutcome,
};
use crate::App;
use cadence_core::config::{ThemeId, TopBarMeterMode};
use cadence_core::graph::{ClusterEndpoint, InPort, NodeBody, NodeId, SubgraphPreset};
use cadence_core::midi_map::{MidiPadMode, MidiValueMode};
use cadence_core::music::NAMED_SCALES;
use cadence_core::runtime::{
    AudioInputMode, InputMonitorMode, STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};
use cadence_core::sampler::SamplePreview;

pub fn route_sheet(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    let Some(mut sheet) = app.modals.take_sheet() else {
        return app.empty_outcome();
    };
    let kind = sheet.kind;
    let active_tab = sheet.active_tab;
    let prev_focused = match &sheet.body {
        SheetBody::TaggedForm { focused, .. } => *focused,
        _ => 0,
    };
    match sheet.handle_key(key) {
        SheetStepOutcome::Consumed => {
            app.modals.open_sheet(sheet);
            app.empty_outcome()
        }
        SheetStepOutcome::Close => app.rollback_preview_session(),
        SheetStepOutcome::SwitchTab(tab) => {
            let mut out = app.empty_outcome();
            if matches!(kind, SheetKind::Browser { .. }) {
                if let Some(session) = app.preview.as_mut() {
                    if session.is_preset_preview_active() {
                        session.restore_baseline(&mut app.doc, &mut app.nav);
                    }
                }
                if app.audition.is_active() {
                    out.merge(app.stop_audition());
                }
            }
            let next = match kind {
                SheetKind::Settings => builders::build_settings_sheet(
                    tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                ),
                SheetKind::Devices => builders::build_devices_sheet(
                    tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                ),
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
            };
            app.modals.open_sheet(next);
            out
        }
        SheetStepOutcome::HotApplyForm { field, control } => {
            app.modals.open_sheet(sheet);
            apply_sheet_form_change(app, field, control)
        }
        SheetStepOutcome::DeleteFormRow(FormFieldId::MidiBinding(id)) => {
            let out = app.run_or_banner(Action::UnbindMidi { id });
            let mut rebuilt = match kind {
                SheetKind::Settings => builders::build_settings_sheet(
                    active_tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                ),
                SheetKind::Devices => builders::build_devices_sheet(
                    active_tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                ),
                _ => sheet,
            };
            if let SheetBody::TaggedForm { rows, focused, .. } = &mut rebuilt.body {
                *focused = prev_focused.min(rows.len().saturating_sub(1));
            }
            app.modals.open_sheet(rebuilt);
            out
        }
        SheetStepOutcome::DeleteFormRow(_) => {
            app.modals.open_sheet(sheet);
            app.empty_outcome()
        }
        SheetStepOutcome::PreviewItem(payload) => {
            app.modals.open_sheet(sheet);
            apply_browser_preview(app, payload)
        }
        SheetStepOutcome::StopPreview => {
            app.modals.open_sheet(sheet);
            stop_browser_preview(app)
        }
        SheetStepOutcome::ActivateItem(payload) => {
            let mut out = app.empty_outcome();
            if let Some(mut session) = app.preview.take() {
                session.restore_baseline(&mut app.doc, &mut app.nav);
                if app.audition.is_active() {
                    out.merge(app.stop_audition());
                }
            }
            out.merge(activate_sheet_payload(app, kind, payload));
            out
        }
    }
}

fn stop_browser_preview(app: &mut App) -> AppOutcome {
    if let Some(session) = app.preview.as_mut() {
        if session.is_preset_preview_active() {
            session.restore_baseline(&mut app.doc, &mut app.nav);
        }
    }
    if app.audition.is_active() {
        app.stop_audition()
    } else {
        app.empty_outcome()
    }
}

fn apply_browser_preview(app: &mut App, payload: FilterItemPayload) -> AppOutcome {
    match payload {
        FilterItemPayload::SamplePath { label, path } => {
            if let Some(session) = app.preview.as_mut() {
                if session.is_preset_preview_active() {
                    session.restore_baseline(&mut app.doc, &mut app.nav);
                }
                session.set_active(ActivePreviewKind::Sample {
                    label: label.clone(),
                    path: path.clone(),
                });
            }
            if let Ok(sample) = app.host_io.load_sample_file(&path, Some(label)) {
                app.start_audition(AuditionCommand::Sample(SamplePreview::full(sample)))
            } else {
                app.empty_outcome()
            }
        }
        FilterItemPayload::SubgraphPreset(preset) => {
            if let Some(session) = app.preview.as_mut() {
                session.restore_baseline(&mut app.doc, &mut app.nav);
            }
            let name = preset.name.clone();
            let attach_to = infer_sheet_preset_attach_target(app, &preset);
            let mut out = app.run_or_banner(Action::InsertPreset { preset, attach_to });
            let preview_node = out.created_node;
            if let Some(session) = app.preview.as_mut() {
                session.set_active(ActivePreviewKind::Preset { name, preview_node });
            }
            if let Some(nid) = preview_node {
                out.merge(app.start_audition(AuditionCommand::Node(nid)));
            }
            out
        }
        _ => app.empty_outcome(),
    }
}

fn parse_directory_list(raw: &str) -> Vec<String> {
    raw.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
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
        | FormFieldId::AutoRecordTakes
        | FormFieldId::SampleDirs
        | FormFieldId::PresetDirs => apply_ui_or_defaults_field(app, field, control),
        FormFieldId::OutputDevice
        | FormFieldId::SampleRate
        | FormFieldId::BufferSize
        | FormFieldId::InputDevice
        | FormFieldId::InputMode
        | FormFieldId::InputMonitor
        | FormFieldId::LatencyTrim
        | FormFieldId::TriggerTestTone => apply_audio_field(app, field, control),
        _ => apply_midi_field(app, field, control),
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
        (FormFieldId::SampleDirs, FormControl::TextPath { text }) => {
            app.config.sample_dirs = parse_directory_list(&text);
        }
        (FormFieldId::PresetDirs, FormControl::TextPath { text }) => {
            app.config.preset_dirs = parse_directory_list(&text);
        }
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
        (FormFieldId::TriggerTestTone, _) => app.start_audition(AuditionCommand::TestTone),
        _ => app.empty_outcome(),
    }
}

fn apply_midi_field(app: &mut App, field: FormFieldId, control: FormControl) -> AppOutcome {
    match (field, control) {
        (FormFieldId::MidiInPort, FormControl::PopupList { options, selected }) => {
            app.config.midi_in_port = (selected > 0)
                .then(|| options.get(selected).cloned())
                .flatten();
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        (FormFieldId::MidiOutPort, FormControl::PopupList { options, selected }) => {
            app.config.midi_out_port = (selected > 0)
                .then(|| options.get(selected).cloned())
                .flatten();
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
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
                let sample_opt = app.load_sample_via_host(&label).ok();
                match app
                    .doc
                    .commit("Create Sampler & Load Sample", None, |p, samples| {
                        let mut sm = cadence_core::rack::SamplerModule {
                            path: Some(label.clone()),
                            ..cadence_core::rack::SamplerModule::default()
                        };
                        if let Some(sample) = &sample_opt {
                            sm.sample_start = 0;
                            sm.sample_end = sample.frames;
                            sm.root_midi = sample.meta.root_midi;
                            sm.loop_mode = sample.meta.loop_mode;
                            sm.loop_start = sample.meta.loop_start;
                            sm.loop_end = sample.meta.loop_end;
                            sm.slices = sample.meta.slices.clone();
                        }
                        let nid = p.graph.insert_node("Sampler", NodeBody::Sampler(sm))?;
                        if let Some(sample) = sample_opt {
                            samples.insert(nid, sample);
                        }
                        Ok(nid)
                    }) {
                    Ok(nid) => {
                        app.nav.commit_node(nid, app.doc.project());
                        let mut out = app.empty_outcome();
                        out.created_node = Some(nid);
                        out.samples_changed = true;
                        out.non_param_mutation = true;
                        out
                    }
                    Err(err) => {
                        app.status = Some(format!("{err:#}"));
                        app.empty_outcome()
                    }
                }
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
        FilterItemPayload::FileAction(act) => match act {
            Action::New { title } => app.request_destructive(ConfirmAction::NewProject { title }),
            Action::Load { path } => app.request_destructive(ConfirmAction::LoadProject { path }),
            Action::ImportExternal { path } => {
                app.request_destructive(ConfirmAction::ImportExternal { path })
            }
            other => app.run_or_banner(other),
        },
        FilterItemPayload::FilePrompt(prompt) => {
            app.outcome_with_commands(vec![commands::file_prompt_command(prompt)])
        }
        FilterItemPayload::TakeEntry(entry) => {
            app.request_destructive(ConfirmAction::LoadTake { path: entry.path })
        }
        FilterItemPayload::Command(intent) => commands::execute_command_intent(app, intent),
        FilterItemPayload::HelpEntry { .. } => app.empty_outcome(),
    }
}

fn infer_sheet_preset_attach_target(
    app: &App,
    preset: &SubgraphPreset,
) -> Option<(NodeId, InPort)> {
    let project = app.doc.project();
    let has_audio_exit = !preset.terminal_audio_outputs().is_empty();
    if has_audio_exit {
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
