//! Floating Earned-Split `Sheet` router, live `TaggedForm` hot-apply, `FilterList`
//! activation, 5-tab `FileHub` directory traversal, `Song Properties` live metadata
//! editing, non-destructive `PreviewSession`, and `Save & Continue [s]` dirty confirm.

use crate::action::{Action, AppOutcome, AudioInputConfig, AudioStreamConfig, AuditionCommand};
use crate::authoring::infer_best_connection;
use crate::commands;
use crate::modal::ConfirmAction;
use crate::sheet::{
    builders, catalogs, ActivePreviewKind, FilePromptKind, FilterItemPayload, FormControl,
    FormFieldId, SheetBody, SheetKind, SheetStepOutcome,
};
use crate::App;
use cadence_core::config::{
    FontFamily, ThemeId, TopBarMeterMode, UserConfig, MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_ROOT_MIDI,
};
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::graph::{ClusterEndpoint, InPort, NodeBody, NodeId, ScaleSpec, SubgraphPreset};
use cadence_core::midi_map::{MidiPadMode, MidiValueMode};
use cadence_core::music::{EndRule, TimeSignature, NAMED_SCALES};
use cadence_core::runtime::{
    AudioInputMode, InputMonitorMode, STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};
use cadence_core::sampler::SamplePreview;

const PERCENT_DIVISOR: f32 = 100.0;
const MAX_SONG_SWING: f32 = 0.5;

/// Open the Single-Pane `Song Properties (gP)` Sheet directly on `app`.
pub fn open_song_properties_sheet(app: &mut App) {
    let _ = app.rollback_preview_session();
    let sheet = builders::build_song_properties_sheet(app.doc.project());
    app.modals.open_sheet(sheet);
}

/// Open the 5-Tab Keyboard-Native `FileHub (go)` Sheet directly on `app`,
/// hydrated through `app.host_io` at `tab` (`0..=4`).
pub fn open_file_hub_sheet(app: &mut App, tab: usize) {
    let _ = app.rollback_preview_session();
    let sheet = catalogs::build_file_hub_sheet_with_io(
        tab,
        app.doc.project_path(),
        &app.config,
        None,
        app.host_io.as_ref(),
    );
    app.modals.open_sheet(sheet);
}

/// Execute the `Save & Continue [s]` action from a dirty-state [`crate::modal::ConfirmDialog`]:
///
/// - When the project already has a destination path, saves atomically via `Action::Save`
///   and proceeds with `action` only when the save succeeds.
/// - When the project is untitled (`project_path().is_none()`), preserves all unsaved work,
///   records `action` as `pending_confirm_action` so it runs automatically once the user saves,
///   and emits `FilePromptKind::SaveProjectAs`.
pub fn confirm_save_and_continue(app: &mut App, action: ConfirmAction) -> AppOutcome {
    let _ = app.modals.take_confirm();
    let Some(existing_path) = app.doc.project_path().map(std::path::Path::to_path_buf) else {
        app.pending_confirm_action = Some(action);
        app.status = Some("Choose a save path before continuing".into());
        return app.outcome_with_commands(vec![commands::file_prompt_command(
            FilePromptKind::SaveProjectAs,
        )]);
    };

    match app.apply(Action::Save {
        path: Some(existing_path),
    }) {
        Ok(mut save_out) => {
            save_out.merge(app.execute_confirm_action(action));
            save_out
        }
        Err(err) => {
            app.status = Some(format!("Save failed — action cancelled: {err:#}"));
            app.empty_outcome()
        }
    }
}

pub fn route_sheet(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    execute_sheet_step(app, |sheet| sheet.handle_key(key))
}

/// Execute an O(1) mutation/selection closure on the open [`crate::sheet::SheetSession`]
/// through the single authoritative [`SheetStepOutcome`] dispatcher.
pub fn execute_sheet_step(
    app: &mut App,
    step_fn: impl FnOnce(&mut crate::sheet::SheetSession) -> SheetStepOutcome,
) -> AppOutcome {
    let Some(mut sheet) = app.modals.take_sheet() else {
        return app.empty_outcome();
    };
    let kind = sheet.kind;
    let active_tab = sheet.active_tab;
    let browse_dir = sheet.browse_dir.clone();
    let prev_focused = match &sheet.body {
        SheetBody::TaggedForm { focused, .. } => *focused,
        _ => 0,
    };
    match step_fn(&mut sheet) {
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
                        session.restore_baseline(&mut app.doc, &mut app.nav, &mut app.starfield);
                    } else {
                        session.clear_active();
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
                SheetKind::Browser { target_sampler } => {
                    let mut next_browser = catalogs::build_browser_sheet(
                        tab,
                        target_sampler,
                        app.doc.project_path(),
                        &app.config,
                        app.host_io.as_ref(),
                    );
                    next_browser.auto_audition = sheet.auto_audition;
                    next_browser
                }
                SheetKind::FileHub => catalogs::build_file_hub_sheet_with_io(
                    tab,
                    app.doc.project_path(),
                    &app.config,
                    (!browse_dir.as_os_str().is_empty()).then_some(browse_dir.as_path()),
                    app.host_io.as_ref(),
                ),
                SheetKind::Help => catalogs::build_help_sheet_for_tab(tab),
                _ => {
                    sheet.active_tab = tab;
                    sheet
                }
            };
            app.modals.open_sheet(next);
            out
        }
        SheetStepOutcome::BrowseDir(next_dir) => {
            let next = catalogs::build_file_hub_sheet_with_io(
                active_tab,
                app.doc.project_path(),
                &app.config,
                Some(next_dir.as_path()),
                app.host_io.as_ref(),
            );
            app.modals.open_sheet(next);
            app.empty_outcome()
        }
        SheetStepOutcome::NativeFileDialog(prompt) => {
            app.outcome_with_commands(vec![commands::file_prompt_command(prompt)])
        }
        SheetStepOutcome::HotApplyForm { field, control } => {
            let outcome = apply_sheet_form_change(app, field, control);
            let rebuilt = match kind {
                SheetKind::Settings
                    if matches!(
                        field,
                        FormFieldId::SampleDirs
                            | FormFieldId::SampleDirItem(_)
                            | FormFieldId::PresetDirs
                            | FormFieldId::PresetDirItem(_)
                    ) =>
                {
                    let mut next = builders::build_settings_sheet(
                        active_tab,
                        &app.config,
                        &app.midi,
                        app.doc.project(),
                        app.host_io.as_ref(),
                    );
                    restore_form_focus(&mut next, prev_focused);
                    next
                }
                SheetKind::SongProperties => {
                    let mut next = builders::build_song_properties_sheet(app.doc.project());
                    restore_form_focus(&mut next, prev_focused);
                    next
                }
                _ => sheet,
            };
            app.modals.open_sheet(rebuilt);
            outcome
        }
        SheetStepOutcome::DeleteFormRow(field) => match field {
            FormFieldId::MidiBinding(id) => {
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
                restore_form_focus(&mut rebuilt, prev_focused);
                app.modals.open_sheet(rebuilt);
                out
            }
            FormFieldId::SampleDirItem(idx) => {
                if idx < app.config.sample_dirs.len() {
                    app.config.sample_dirs.remove(idx);
                    let _ = app.host_io.save_user_config(&app.config);
                }
                let mut rebuilt = builders::build_settings_sheet(
                    active_tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                );
                restore_form_focus(&mut rebuilt, prev_focused);
                app.modals.open_sheet(rebuilt);
                app.empty_outcome()
            }
            FormFieldId::PresetDirItem(idx) => {
                if idx < app.config.preset_dirs.len() {
                    app.config.preset_dirs.remove(idx);
                    let _ = app.host_io.save_user_config(&app.config);
                }
                let mut rebuilt = builders::build_settings_sheet(
                    active_tab,
                    &app.config,
                    &app.midi,
                    app.doc.project(),
                    app.host_io.as_ref(),
                );
                restore_form_focus(&mut rebuilt, prev_focused);
                app.modals.open_sheet(rebuilt);
                app.empty_outcome()
            }
            _ => {
                app.modals.open_sheet(sheet);
                app.empty_outcome()
            }
        },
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
                session.restore_baseline(&mut app.doc, &mut app.nav, &mut app.starfield);
                if app.audition.is_active() {
                    out.merge(app.stop_audition());
                }
            }
            out.merge(activate_sheet_payload(app, kind, active_tab, payload));
            out
        }
    }
}

fn restore_form_focus(sheet: &mut crate::sheet::SheetSession, prev_focused: usize) {
    if let SheetBody::TaggedForm { rows, focused, .. } = &mut sheet.body {
        *focused = prev_focused.min(rows.len().saturating_sub(1));
    }
}

fn stop_browser_preview(app: &mut App) -> AppOutcome {
    if let Some(session) = app.preview.as_mut() {
        if session.is_preset_preview_active() {
            session.restore_baseline(&mut app.doc, &mut app.nav, &mut app.starfield);
        } else {
            session.clear_active();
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
                    session.restore_baseline(&mut app.doc, &mut app.nav, &mut app.starfield);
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
                session.restore_baseline(&mut app.doc, &mut app.nav, &mut app.starfield);
            }
            let name = preset.name.clone();
            let attach_to = infer_sheet_preset_attach_target(app, &preset);
            let mut out = app.run_or_banner(Action::InsertPreset { preset, attach_to });
            let preview_node = out.created_node;
            let rev = app.doc.revision();
            if let Some(session) = app.preview.as_mut() {
                session
                    .set_active_doc_preview(ActivePreviewKind::Preset { name, preview_node }, rev);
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
        | FormFieldId::UiScale
        | FormFieldId::FontFamily
        | FormFieldId::ShowTopBarCpu
        | FormFieldId::TopBarMeter
        | FormFieldId::ShowKeyHints
        | FormFieldId::DefaultBpm
        | FormFieldId::DefaultRootMidi
        | FormFieldId::DefaultScale
        | FormFieldId::AutoRecordTakes
        | FormFieldId::SampleDirs
        | FormFieldId::SampleDirItem(_)
        | FormFieldId::PresetDirs
        | FormFieldId::PresetDirItem(_) => apply_ui_or_defaults_field(app, field, control),
        FormFieldId::SongTitle
        | FormFieldId::SongTempo
        | FormFieldId::SongTimeSignature
        | FormFieldId::SongKeyRoot
        | FormFieldId::SongScale
        | FormFieldId::SongSwing
        | FormFieldId::SongEndRule
        | FormFieldId::SongStartSection => apply_song_properties_field(app, field, control),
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
            app.config.theme = ThemeId::from_index(selected);
        }
        (FormFieldId::UiScale, FormControl::ContinuousBar { norm, scale, .. }) => {
            let pct = scale.denormalize(norm).round();
            app.config.ui_scale = UserConfig::clamp_ui_scale(pct / PERCENT_DIVISOR);
        }
        (FormFieldId::FontFamily, FormControl::SegmentedChoice { selected, .. }) => {
            app.config.font_family = FontFamily::from_index(selected);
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
            app.config.default_root_midi = scale.denormalize(norm).round().clamp(
                f32::from(MIN_DEFAULT_ROOT_MIDI),
                f32::from(MAX_DEFAULT_ROOT_MIDI),
            ) as u8;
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
        (FormFieldId::SampleDirItem(idx), FormControl::TextPath { text }) => {
            update_directory_item(&mut app.config.sample_dirs, idx, &text);
        }
        (FormFieldId::PresetDirs, FormControl::TextPath { text }) => {
            app.config.preset_dirs = parse_directory_list(&text);
        }
        (FormFieldId::PresetDirItem(idx), FormControl::TextPath { text }) => {
            update_directory_item(&mut app.config.preset_dirs, idx, &text);
        }
        _ => {}
    }
    let _ = app.host_io.save_user_config(&app.config);
    app.empty_outcome()
}

fn update_directory_item(dirs: &mut Vec<String>, idx: usize, text: &str) {
    if idx >= dirs.len() {
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        dirs.remove(idx);
    } else {
        dirs[idx] = trimmed.to_string();
    }
}

fn apply_song_properties_field(
    app: &mut App,
    field: FormFieldId,
    control: FormControl,
) -> AppOutcome {
    match (field, control) {
        (FormFieldId::SongTitle, FormControl::TextPath { text }) => {
            let trimmed = text.trim().to_string();
            app.run_or_banner(Action::SetTitle { title: trimmed })
        }
        (FormFieldId::SongTempo, FormControl::ContinuousBar { norm, scale, .. }) => app
            .run_or_banner(Action::SetTempo {
                bpm: f64::from(scale.denormalize(norm).round()),
            }),
        (FormFieldId::SongTimeSignature, FormControl::PopupList { options, selected }) => {
            let Some(raw) = options.get(selected) else {
                return app.empty_outcome();
            };
            match TimeSignature::parse(raw) {
                Ok(time_signature) => {
                    app.run_or_banner(Action::SetTimeSignature { time_signature })
                }
                Err(err) => {
                    app.status = Some(format!("{err:#}"));
                    app.empty_outcome()
                }
            }
        }
        (FormFieldId::SongKeyRoot, FormControl::ContinuousBar { norm, scale, .. }) => {
            let root_midi = scale.denormalize(norm).round().clamp(0.0, 127.0) as u8;
            let mut next_scale = app.doc.project().meta.scale.clone();
            next_scale.root_midi = root_midi;
            app.run_or_banner(Action::SetKey { scale: next_scale })
        }
        (FormFieldId::SongScale, FormControl::PopupList { selected, .. }) => {
            let Some(named) = NAMED_SCALES.get(selected) else {
                return app.empty_outcome();
            };
            let root = app.doc.project().meta.scale.root_midi;
            if let Some(scale) = ScaleSpec::from_named(root, named.id) {
                app.run_or_banner(Action::SetKey { scale })
            } else {
                app.empty_outcome()
            }
        }
        (FormFieldId::SongSwing, FormControl::ContinuousBar { norm, scale, .. }) => {
            let swing = (scale.denormalize(norm) / PERCENT_DIVISOR).clamp(0.0, MAX_SONG_SWING);
            app.run_or_banner(Action::SetSwing { swing })
        }
        (FormFieldId::SongEndRule, FormControl::SegmentedChoice { selected, .. }) => {
            let end_rule = match selected {
                1 => EndRule::Stop,
                2 => EndRule::Continue,
                _ => EndRule::Loop,
            };
            app.run_or_banner(Action::SetEndRule { end_rule })
        }
        (FormFieldId::SongStartSection, FormControl::PopupList { selected, .. }) => {
            let sections = builders::ordered_sections(app.doc.project());
            if let Some(&(section, _)) = sections.get(selected) {
                app.run_or_banner(Action::SetStartSection { section })
            } else {
                app.empty_outcome()
            }
        }
        _ => app.empty_outcome(),
    }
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
    active_tab: usize,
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
                            sm.apply_sample_defaults(label.clone(), sample);
                        }
                        let nid = p.graph.insert_node("Sampler", NodeBody::Sampler(sm))?;
                        if let Some(sample) = sample_opt {
                            samples.insert(nid, sample);
                        }
                        Ok(nid)
                    }) {
                    Ok(nid) => {
                        app.commit_center(nid);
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
                    app.commit_center(dst_id);
                    app.set_focus(ClusterEndpoint::FoldedGroup(gid));
                } else if let Some(nid) = out.created_node {
                    app.commit_center(nid);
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
                app.commit_center(nid);
            }
            out
        }
        FilterItemPayload::Directory(dir) => {
            let next = catalogs::build_file_hub_sheet_with_io(
                active_tab,
                app.doc.project_path(),
                &app.config,
                Some(dir.as_path()),
                app.host_io.as_ref(),
            );
            app.modals.open_sheet(next);
            app.empty_outcome()
        }
        FilterItemPayload::FileAction(act) => match act {
            Action::New { title } => app.request_destructive(ConfirmAction::NewProject { title }),
            Action::Load { path } if is_filter_groove_bank_path(&path) => {
                app.run_or_banner(Action::LoadGrooveBank { path })
            }
            Action::Load { path } => app.request_destructive(ConfirmAction::LoadProject { path }),
            Action::ImportExternal { path } if is_filter_groove_bank_path(&path) => {
                app.run_or_banner(Action::LoadGrooveBank { path })
            }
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
        FilterItemPayload::OpenTakeJournal => {
            let next =
                catalogs::build_take_journal_sheet(app.doc.project_path(), app.host_io.as_ref());
            app.modals.open_sheet(next);
            app.empty_outcome()
        }
        FilterItemPayload::OpenSongProperties => {
            open_song_properties_sheet(app);
            app.empty_outcome()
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
