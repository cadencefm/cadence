//! Declarative `TaggedForm` `SheetSession` builders for App Settings (`g,`),
//! Song Properties (`gP`), and Devices (`gd`).

use super::{FormControl, FormFieldId, FormRow, SheetBody, SheetKind, SheetSession};
use crate::host_io::HostIo;
use crate::midi::MidiState;
use cadence_core::config::{
    FontFamily, ThemeId, TopBarMeterMode, UserConfig, MAX_DEFAULT_BPM, MAX_DEFAULT_ROOT_MIDI,
    MIN_DEFAULT_BPM, MIN_DEFAULT_ROOT_MIDI, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN,
    UI_SCALE_STEP,
};
use cadence_core::graph::{NodeBody, NodeId, Project, SafeTag, SafeTagAllocator, ValueScale};
use cadence_core::midi_map::{MidiPadMode, MidiValueMode};
use cadence_core::music::{EndRule, TimeSignature, NAMED_SCALES};
use cadence_core::runtime::{
    AudioInputMode, InputMonitorMode, MAX_AUDIO_LATENCY_TRIM_MS, MIN_AUDIO_LATENCY_TRIM_MS,
    STANDARD_BUFFER_SIZES, STANDARD_SAMPLE_RATES,
};
use std::path::PathBuf;

const DEFAULT_SONG_BPM: f32 = 120.0;
const DEFAULT_CONFIG_BPM: f32 = 124.0;
const DEFAULT_ROOT_MIDI_NOTE: f32 = 62.0;
const MAX_SONG_SWING_PERCENT: f32 = 50.0;
const PERCENT_SCALE: f32 = 100.0;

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
        browse_dir: PathBuf::new(),
    }
}

/// Build `g -> P` Single-Pane Song Properties Sheet for project metadata & conductor defaults.
pub fn build_song_properties_sheet(project: &Project) -> SheetSession {
    let bpm_scale = ValueScale::Linear {
        min: MIN_DEFAULT_BPM as f32,
        max: MAX_DEFAULT_BPM as f32,
        step: 1.0,
        unit: "BPM",
    };

    let mut ts_opts: Vec<String> = TimeSignature::PRESETS.iter().map(|ts| ts.label()).collect();
    let cur_ts_label = project.meta.time_signature.label();
    let ts_sel = if let Some(pos) = ts_opts.iter().position(|lbl| lbl == &cur_ts_label) {
        pos
    } else {
        ts_opts.push(cur_ts_label);
        ts_opts.len() - 1
    };

    let min_root = project.meta.scale.root_midi.min(MIN_DEFAULT_ROOT_MIDI);
    let max_root = project.meta.scale.root_midi.max(MAX_DEFAULT_ROOT_MIDI);
    let root_scale = ValueScale::Linear {
        min: f32::from(min_root),
        max: f32::from(max_root),
        step: 1.0,
        unit: "",
    };

    let scale_opts: Vec<String> = NAMED_SCALES.iter().map(|s| s.label.to_string()).collect();
    let cur_scale_id = project.meta.scale.id();
    let scale_sel = NAMED_SCALES
        .iter()
        .position(|s| s.id == cur_scale_id)
        .unwrap_or(1);

    let swing_scale = ValueScale::Linear {
        min: 0.0,
        max: MAX_SONG_SWING_PERCENT,
        step: 1.0,
        unit: "%",
    };

    let end_rule_sel = match project.meta.end_rule {
        EndRule::Loop => 0,
        EndRule::Stop => 1,
        EndRule::Continue => 2,
    };

    let sections = ordered_sections(project);
    let section_opts: Vec<String> = sections.iter().map(|(_, name)| name.clone()).collect();
    let section_sel = sections
        .iter()
        .position(|(id, _)| *id == project.start_section)
        .unwrap_or(0);

    let rows = vec![
        FormRow {
            tag: SafeTag::T,
            field: FormFieldId::SongTitle,
            label: "Title".into(),
            control: FormControl::TextPath {
                text: project.meta.title.clone(),
            },
        },
        FormRow {
            tag: SafeTag::B,
            field: FormFieldId::SongTempo,
            label: "Tempo (BPM)".into(),
            control: FormControl::ContinuousBar {
                norm: bpm_scale.normalize(project.meta.bpm as f32),
                scale: bpm_scale,
                default_norm: bpm_scale.normalize(DEFAULT_SONG_BPM),
            },
        },
        FormRow {
            tag: SafeTag::M,
            field: FormFieldId::SongTimeSignature,
            label: "Time Signature".into(),
            control: FormControl::PopupList {
                options: ts_opts,
                selected: ts_sel,
            },
        },
        FormRow {
            tag: SafeTag::R,
            field: FormFieldId::SongKeyRoot,
            label: "Key Root".into(),
            control: FormControl::ContinuousBar {
                norm: root_scale.normalize(f32::from(project.meta.scale.root_midi)),
                scale: root_scale,
                default_norm: root_scale.normalize(DEFAULT_ROOT_MIDI_NOTE),
            },
        },
        FormRow {
            tag: SafeTag::S,
            field: FormFieldId::SongScale,
            label: "Scale".into(),
            control: FormControl::PopupList {
                options: scale_opts,
                selected: scale_sel,
            },
        },
        FormRow {
            tag: SafeTag::W,
            field: FormFieldId::SongSwing,
            label: "Swing".into(),
            control: FormControl::ContinuousBar {
                norm: swing_scale.normalize(project.meta.swing * PERCENT_SCALE),
                scale: swing_scale,
                default_norm: 0.0,
            },
        },
        FormRow {
            tag: SafeTag::E,
            field: FormFieldId::SongEndRule,
            label: "End Rule".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Loop".into(), "Stop".into(), "Continue".into()],
                selected: end_rule_sel,
            },
        },
        FormRow {
            tag: SafeTag::N,
            field: FormFieldId::SongStartSection,
            label: "Start Section".into(),
            control: FormControl::PopupList {
                options: section_opts,
                selected: section_sel,
            },
        },
    ];

    SheetSession {
        kind: SheetKind::SongProperties,
        title: "SONG PROPERTIES (gP)".into(),
        tabs: Vec::new(),
        active_tab: 0,
        body: SheetBody::TaggedForm {
            rows,
            focused: 0,
            text_edit: None,
        },
        auto_audition: false,
        browse_dir: PathBuf::new(),
    }
}

/// Deterministic `NodeId`-ordered list of `NodeBody::Section` entries shared between
/// `build_song_properties_sheet` and `router::sheet_exec`.
pub(crate) fn ordered_sections(project: &Project) -> Vec<(NodeId, String)> {
    project
        .graph
        .nodes()
        .iter()
        .filter(|&(_, node)| matches!(node.body, NodeBody::Section(_)))
        .map(|(&nid, node)| (nid, node.name.clone()))
        .collect()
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
        browse_dir: PathBuf::new(),
    }
}

fn build_theme_ui_rows(config: &UserConfig) -> Vec<FormRow> {
    let theme_opts: Vec<String> = ThemeId::ALL.iter().map(|t| t.label().to_string()).collect();
    let theme_idx = config.theme.to_index();

    let ui_scale_pct = ValueScale::Linear {
        min: UI_SCALE_MIN * PERCENT_SCALE,
        max: UI_SCALE_MAX * PERCENT_SCALE,
        step: UI_SCALE_STEP * PERCENT_SCALE,
        unit: "%",
    };

    let font_opts: Vec<String> = FontFamily::ALL
        .iter()
        .map(|f| f.label().to_string())
        .collect();
    let font_idx = config.font_family.to_index();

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
                options: theme_opts,
                selected: theme_idx,
            },
        },
        FormRow {
            tag: SafeTag::S,
            field: FormFieldId::UiScale,
            label: "UI Scale".into(),
            control: FormControl::ContinuousBar {
                norm: ui_scale_pct.normalize(config.clamped_ui_scale() * PERCENT_SCALE),
                scale: ui_scale_pct,
                default_norm: ui_scale_pct.normalize(UI_SCALE_DEFAULT * PERCENT_SCALE),
            },
        },
        FormRow {
            tag: SafeTag::F,
            field: FormFieldId::FontFamily,
            label: "Font".into(),
            control: FormControl::SegmentedChoice {
                options: font_opts,
                selected: font_idx,
            },
        },
        FormRow {
            tag: SafeTag::C,
            field: FormFieldId::ShowTopBarCpu,
            label: "Top Bar CPU".into(),
            control: FormControl::Toggle(config.show_top_bar_cpu),
        },
        FormRow {
            tag: SafeTag::M,
            field: FormFieldId::TopBarMeter,
            label: "Top Bar Meter".into(),
            control: FormControl::SegmentedChoice {
                options: vec!["Auto".into(), "Always".into(), "Off".into()],
                selected: meter_idx,
            },
        },
        FormRow {
            tag: SafeTag::I,
            field: FormFieldId::ShowKeyHints,
            label: "Key Hints".into(),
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

    let mut rows = vec![
        FormRow {
            tag: SafeTag::B,
            field: FormFieldId::DefaultBpm,
            label: "Default BPM".into(),
            control: FormControl::ContinuousBar {
                norm: bpm_scale.normalize(config.default_bpm as f32),
                scale: bpm_scale,
                default_norm: bpm_scale.normalize(DEFAULT_CONFIG_BPM),
            },
        },
        FormRow {
            tag: SafeTag::R,
            field: FormFieldId::DefaultRootMidi,
            label: "Default Root MIDI".into(),
            control: FormControl::ContinuousBar {
                norm: root_scale.normalize(f32::from(config.default_root_midi)),
                scale: root_scale,
                default_norm: root_scale.normalize(DEFAULT_ROOT_MIDI_NOTE),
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
            label: "Sample Dirs".into(),
            control: FormControl::TextPath {
                text: config.sample_dirs.join(", "),
            },
        },
    ];

    let mut alloc = SafeTagAllocator::new();
    for reserved in [
        SafeTag::B,
        SafeTag::R,
        SafeTag::S,
        SafeTag::A,
        SafeTag::D,
        SafeTag::P,
        SafeTag::X,
    ] {
        alloc.reserve(reserved);
    }

    for (idx, dir) in config.sample_dirs.iter().enumerate() {
        let Some(tag) = alloc.allocate(dir) else {
            break;
        };
        rows.push(FormRow {
            tag,
            field: FormFieldId::SampleDirItem(idx),
            label: format!("  Sample Dir {}", idx + 1),
            control: FormControl::TextPath { text: dir.clone() },
        });
    }

    rows.push(FormRow {
        tag: SafeTag::P,
        field: FormFieldId::PresetDirs,
        label: "Preset Dirs".into(),
        control: FormControl::TextPath {
            text: config.preset_dirs.join(", "),
        },
    });

    for (idx, dir) in config.preset_dirs.iter().enumerate() {
        let Some(tag) = alloc.allocate(dir) else {
            break;
        };
        rows.push(FormRow {
            tag,
            field: FormFieldId::PresetDirItem(idx),
            label: format!("  Preset Dir {}", idx + 1),
            control: FormControl::TextPath { text: dir.clone() },
        });
    }

    rows
}
