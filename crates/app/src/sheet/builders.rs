//! Declarative `TaggedForm` `SheetSession` builders for App Settings (`g,`) and Devices (`gd`).

use super::{FormControl, FormFieldId, FormRow, SheetBody, SheetKind, SheetSession};
use crate::host_io::HostIo;
use crate::midi::MidiState;
use cadence_core::config::{
    ThemeId, TopBarMeterMode, UserConfig, MAX_DEFAULT_BPM, MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_BPM,
    MIN_DEFAULT_ROOT_MIDI,
};
use cadence_core::graph::{Project, SafeTag, SafeTagAllocator, ValueScale};
use cadence_core::midi_map::{MidiPadMode, MidiValueMode};
use cadence_core::music::NAMED_SCALES;
use cadence_core::runtime::{
    AudioInputMode, InputMonitorMode, MAX_AUDIO_LATENCY_TRIM_MS, MIN_AUDIO_LATENCY_TRIM_MS,
    STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};

/// Build `g -> ,` App Settings Sheet (`[1] Theme & UI`, `[2] Audio I/O`, `[3] MIDI`, `[4] Defaults`).
pub fn build_settings_sheet(
    tab: usize,
    config: &UserConfig,
    midi: &MidiState,
    project: &Project,
    io: &dyn HostIo,
) -> SheetSession {
    let tabs = vec![
        "Theme & UI".into(),
        "Audio I/O".into(),
        "MIDI".into(),
        "Defaults".into(),
    ];
    let active_tab = tab.min(tabs.len() - 1);
    let rows = match active_tab {
        0 => build_theme_ui_rows(config),
        1 => build_audio_io_rows(config, io),
        2 => build_midi_rows(config, midi, project, io),
        _ => build_defaults_rows(config),
    };
    SheetSession {
        kind: SheetKind::Settings,
        title: "SETTINGS (g,)".into(),
        tabs,
        active_tab,
        body: SheetBody::TaggedForm {
            rows,
            focused: 0,
            text_edit: None,
        },
        auto_audition: false,
    }
}

/// Build `g -> d` Audio & MIDI Devices Sheet (`[1] Audio I/O`, `[2] MIDI & Sync`).
pub fn build_devices_sheet(
    tab: usize,
    config: &UserConfig,
    midi: &MidiState,
    project: &Project,
    io: &dyn HostIo,
) -> SheetSession {
    let tabs = vec!["Audio I/O".into(), "MIDI & Sync".into()];
    let active_tab = tab.min(1);
    let rows = if active_tab == 0 {
        build_audio_io_rows(config, io)
    } else {
        build_midi_rows(config, midi, project, io)
    };
    SheetSession {
        kind: SheetKind::Devices,
        title: "DEVICES (gd)".into(),
        tabs,
        active_tab,
        body: SheetBody::TaggedForm {
            rows,
            focused: 0,
            text_edit: None,
        },
        auto_audition: false,
    }
}

fn build_theme_ui_rows(config: &UserConfig) -> Vec<FormRow> {
    let theme_idx = match config.theme {
        ThemeId::CadenceDark => 0,
        ThemeId::MidnightNeon => 1,
        ThemeId::StudioLight => 2,
    };
    let meter_idx = match config.top_bar_meter {
        TopBarMeterMode::Auto => 0,
        TopBarMeterMode::Always => 1,
        TopBarMeterMode::Off => 2,
    };
    vec![
        FormRow {
            tag: SafeTag::T,
            field: FormFieldId::Theme,
            label: "Theme".into(),
            control: FormControl::SegmentedChoice {
                options: vec![
                    "Cadence Dark".into(),
                    "Midnight Neon".into(),
                    "Studio Light".into(),
                ],
                selected: theme_idx,
            },
        },
        FormRow {
            tag: SafeTag::C,
            field: FormFieldId::ShowTopBarCpu,
            label: "Top Bar CPU Badge".into(),
            control: FormControl::Toggle(config.show_top_bar_cpu),
        },
        FormRow {
            tag: SafeTag::M,
            field: FormFieldId::TopBarMeter,
            label: "Top Bar Master Meter".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Auto".into(), "Always".into(), "Off".into()],
                selected: meter_idx,
            },
        },
        FormRow {
            tag: SafeTag::I,
            field: FormFieldId::ShowKeyHints,
            label: "Footer Key Hints".into(),
            control: FormControl::Toggle(config.show_key_hints),
        },
    ]
}

fn format_sample_rate_pill(sr: u32) -> String {
    if sr.is_multiple_of(1_000) {
        format!("{}k", sr / 1_000)
    } else {
        format!("{:.1}k", sr as f32 / 1_000.0)
    }
}

fn build_audio_io_rows(config: &UserConfig, io: &dyn HostIo) -> Vec<FormRow> {
    let inv = io.audio_inventory();
    let mut out_opts = vec!["System Default".to_string()];
    out_opts.extend(inv.outputs.iter().map(|d| d.name.clone()));
    if let Some(saved) = config
        .audio_output_device
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !out_opts.iter().any(|o| o == saved) {
            out_opts.push(saved.to_string());
        }
    }
    let out_sel = config
        .audio_output_device
        .as_ref()
        .and_then(|n| out_opts.iter().position(|o| o == n))
        .unwrap_or(0);

    let mut sr_opts = vec!["Auto".to_string()];
    sr_opts.extend(
        STANDARD_SAMPLE_RATES
            .iter()
            .copied()
            .map(format_sample_rate_pill),
    );
    let sr_sel = config
        .audio_sample_rate
        .and_then(|sr| {
            STANDARD_SAMPLE_RATES
                .iter()
                .position(|&x| x == sr)
                .map(|i| i + 1)
        })
        .unwrap_or(0);

    let mut buf_opts = vec!["Auto".to_string()];
    buf_opts.extend(STANDARD_BUFFER_SIZES.iter().map(|b| b.to_string()));
    let buf_sel = config
        .audio_buffer_size
        .and_then(|b| {
            STANDARD_BUFFER_SIZES
                .iter()
                .position(|&x| x == b)
                .map(|i| i + 1)
        })
        .unwrap_or(0);

    let mut in_opts = vec!["Inactive".to_string()];
    in_opts.extend(inv.inputs.iter().map(|d| d.name.clone()));
    if let Some(saved) = config
        .audio_input_device
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !in_opts.iter().any(|o| o == saved) {
            in_opts.push(saved.to_string());
        }
    }
    let in_sel = config
        .audio_input_device
        .as_ref()
        .and_then(|n| in_opts.iter().position(|o| o == n))
        .unwrap_or(0);

    let mode_sel = match config.audio_input_mode {
        AudioInputMode::Stereo => 0,
        AudioInputMode::MonoLeft => 1,
        AudioInputMode::MonoRight => 2,
    };
    let mon_sel = match config.audio_input_monitor {
        InputMonitorMode::Off => 0,
        InputMonitorMode::Auto => 1,
        InputMonitorMode::On => 2,
    };
    let trim_scale = ValueScale::Linear {
        min: MIN_AUDIO_LATENCY_TRIM_MS,
        max: MAX_AUDIO_LATENCY_TRIM_MS,
        step: 0.5,
        unit: "ms",
    };

    vec![
        FormRow {
            tag: SafeTag::O,
            field: FormFieldId::OutputDevice,
            label: "Output Device".into(),
            control: FormControl::PopupList {
                options: out_opts,
                selected: out_sel,
            },
        },
        FormRow {
            tag: SafeTag::S,
            field: FormFieldId::SampleRate,
            label: "Sample Rate".into(),
            control: FormControl::SegmentedChoice {
                options: sr_opts,
                selected: sr_sel,
            },
        },
        FormRow {
            tag: SafeTag::B,
            field: FormFieldId::BufferSize,
            label: "Buffer Size".into(),
            control: FormControl::SegmentedChoice {
                options: buf_opts,
                selected: buf_sel,
            },
        },
        FormRow {
            tag: SafeTag::I,
            field: FormFieldId::InputDevice,
            label: "Input Device".into(),
            control: FormControl::PopupList {
                options: in_opts,
                selected: in_sel,
            },
        },
        FormRow {
            tag: SafeTag::C,
            field: FormFieldId::InputMode,
            label: "Input Channels".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Stereo".into(), "Mono Left".into(), "Mono Right".into()],
                selected: mode_sel,
            },
        },
        FormRow {
            tag: SafeTag::M,
            field: FormFieldId::InputMonitor,
            label: "Input Monitor".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Off".into(), "Auto (Armed)".into(), "On".into()],
                selected: mon_sel,
            },
        },
        FormRow {
            tag: SafeTag::N,
            field: FormFieldId::LatencyTrim,
            label: "Latency Trim".into(),
            control: FormControl::ContinuousBar {
                norm: trim_scale.normalize(config.audio_input_latency_ms),
                scale: trim_scale,
                default_norm: 0.5,
            },
        },
        FormRow {
            tag: SafeTag::T,
            field: FormFieldId::TriggerTestTone,
            label: "Test Tone".into(),
            control: FormControl::Trigger {
                action_label: "Trigger -12 dBFS Test Tone".into(),
            },
        },
    ]
}

fn build_midi_rows(
    config: &UserConfig,
    midi: &MidiState,
    project: &Project,
    io: &dyn HostIo,
) -> Vec<FormRow> {
    let mut midi_in_opts = vec!["Auto / Any".to_string()];
    midi_in_opts.extend(io.midi_input_ports());
    if let Some(saved) = config
        .midi_in_port
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !midi_in_opts.iter().any(|o| o == saved) {
            midi_in_opts.push(saved.to_string());
        }
    }
    let midi_in_sel = config
        .midi_in_port
        .as_deref()
        .map(str::trim)
        .and_then(|s| midi_in_opts.iter().position(|o| o == s))
        .unwrap_or(0);

    let mut midi_out_opts = vec!["Auto / Any".to_string()];
    midi_out_opts.extend(io.midi_output_ports());
    if let Some(saved) = config
        .midi_out_port
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !midi_out_opts.iter().any(|o| o == saved) {
            midi_out_opts.push(saved.to_string());
        }
    }
    let midi_out_sel = config
        .midi_out_port
        .as_deref()
        .map(str::trim)
        .and_then(|s| midi_out_opts.iter().position(|o| o == s))
        .unwrap_or(0);

    let profiles = ["generic", "standard_cc", "minilab3_daw"];
    let prof_sel = profiles
        .iter()
        .position(|&p| p == config.midi_profile)
        .unwrap_or(0);
    let enc_sel = match midi.encoder_mode {
        MidiValueMode::RelativeSigned => 1,
        MidiValueMode::RelativeOffset64 => 2,
        _ => 0,
    };
    let pad_sel = match config.midi_pad_mode {
        MidiPadMode::Notes => 0,
        MidiPadMode::Sections => 1,
        MidiPadMode::Mutes => 2,
    };
    let mut rows = vec![
        FormRow {
            tag: SafeTag::I,
            field: FormFieldId::MidiInPort,
            label: "MIDI Input Port".into(),
            control: FormControl::PopupList {
                options: midi_in_opts,
                selected: midi_in_sel,
            },
        },
        FormRow {
            tag: SafeTag::O,
            field: FormFieldId::MidiOutPort,
            label: "MIDI Output Port".into(),
            control: FormControl::PopupList {
                options: midi_out_opts,
                selected: midi_out_sel,
            },
        },
        FormRow {
            tag: SafeTag::P,
            field: FormFieldId::MidiProfile,
            label: "Controller Profile".into(),
            control: FormControl::SegmentedChoice {
                options: profiles.iter().map(|&s| s.to_string()).collect(),
                selected: prof_sel,
            },
        },
        FormRow {
            tag: SafeTag::E,
            field: FormFieldId::MidiEncoderMode,
            label: "Encoder Mode".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Abs".into(), "Rel±".into(), "Rel64".into()],
                selected: enc_sel,
            },
        },
        FormRow {
            tag: SafeTag::U,
            field: FormFieldId::MidiPickup,
            label: "Soft Pickup Takeover".into(),
            control: FormControl::Toggle(config.midi_pickup),
        },
        FormRow {
            tag: SafeTag::M,
            field: FormFieldId::MidiPadMode,
            label: "Pad Mode".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Notes".into(), "Sections".into(), "Mutes".into()],
                selected: pad_sel,
            },
        },
    ];

    // Append selectable learned MIDI binding rows so `d`/`x`/`Backspace` unbinds cleanly.
    let mut alloc = SafeTagAllocator::new();
    for reserved in [
        SafeTag::I,
        SafeTag::O,
        SafeTag::P,
        SafeTag::E,
        SafeTag::U,
        SafeTag::M,
        SafeTag::D,
        SafeTag::X,
    ] {
        alloc.reserve(reserved);
    }
    for binding in &midi.bindings {
        let Some(tag) = alloc.allocate(&binding.label) else {
            break;
        };
        let src_lbl = binding.source.display_label();
        let dst_lbl = midi.target_label(project, binding.target);
        rows.push(FormRow {
            tag,
            field: FormFieldId::MidiBinding(binding.id),
            label: src_lbl,
            control: FormControl::Trigger {
                action_label: format!("{dst_lbl}  [d/x unbind]"),
            },
        });
    }
    rows
}

fn build_defaults_rows(config: &UserConfig) -> Vec<FormRow> {
    let bpm_scale = ValueScale::Linear {
        min: MIN_DEFAULT_BPM as f32,
        max: MAX_DEFAULT_BPM as f32,
        step: 1.0,
        unit: "BPM",
    };
    let root_scale = ValueScale::Linear {
        min: f32::from(MIN_DEFAULT_ROOT_MIDI),
        max: f32::from(MAX_DEFAULT_ROOT_MIDI),
        step: 1.0,
        unit: "",
    };
    let scale_opts: Vec<String> = NAMED_SCALES.iter().map(|s| s.label.to_string()).collect();
    let scale_sel = NAMED_SCALES
        .iter()
        .position(|s| s.id == config.default_scale)
        .unwrap_or(1);

    vec![
        FormRow {
            tag: SafeTag::B,
            field: FormFieldId::DefaultBpm,
            label: "Default BPM".into(),
            control: FormControl::ContinuousBar {
                norm: bpm_scale.normalize(config.default_bpm as f32),
                scale: bpm_scale,
                default_norm: bpm_scale.normalize(124.0),
            },
        },
        FormRow {
            tag: SafeTag::R,
            field: FormFieldId::DefaultRootMidi,
            label: "Default Root MIDI".into(),
            control: FormControl::ContinuousBar {
                norm: root_scale.normalize(f32::from(config.default_root_midi)),
                scale: root_scale,
                default_norm: root_scale.normalize(62.0),
            },
        },
        FormRow {
            tag: SafeTag::S,
            field: FormFieldId::DefaultScale,
            label: "Default Scale".into(),
            control: FormControl::PopupList {
                options: scale_opts,
                selected: scale_sel,
            },
        },
        FormRow {
            tag: SafeTag::A,
            field: FormFieldId::AutoRecordTakes,
            label: "Auto-Record Takes".into(),
            control: FormControl::Toggle(config.auto_record_takes),
        },
        FormRow {
            tag: SafeTag::D,
            field: FormFieldId::SampleDirs,
            label: "Sample Directories".into(),
            control: FormControl::TextPath {
                text: config.sample_dirs.join(", "),
            },
        },
        FormRow {
            tag: SafeTag::P,
            field: FormFieldId::PresetDirs,
            label: "Preset Directories".into(),
            control: FormControl::TextPath {
                text: config.preset_dirs.join(", "),
            },
        },
    ]
}
