//! Surface view projectors: `JamHudView`, `RadialHaloView`, and Dual-Pane `SheetView` + `SheetPreviewView`.

use super::*;
use crate::action::Action;
use crate::host_io::TakeCatalogEntry;
use crate::param_ops::{format_sculpt_value_with_grooves, read_sculpt_norm};
use crate::radial::PetalRole;
use crate::score_walk::resolve_live_param_norm;
use crate::sheet::{
    catalogs, pluralize, FilterItemPayload, FormControl, SheetBody, SheetKind, SheetSession,
};
use crate::App;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::filter_patterns::is_filter_groove_bank_path;
use cadence_core::graph::{NodeBody, Project, ResolvedSection};

pub(super) fn build_jam_hud(
    app: &App,
    project: &Project,
    resolved: Option<&ResolvedSection>,
) -> Option<JamHudView> {
    if !app.jam.is_open() {
        return None;
    }
    let target = app
        .jam
        .resolve_target(project, app.nav.focus, app.nav.center_id);
    let target_node = target.and_then(|nid| project.graph.node(nid));
    let target_name = target_node.map_or_else(|| "No Synth Target".into(), |n| n.name.clone());
    let target_is_split = target_node.is_some_and(|n| matches!(n.body, NodeBody::Split(_)));
    let scale = resolved.map_or(&project.meta.scale, |r| &r.scale);
    let mut held_midi_notes: Vec<u8> = app
        .jam
        .held
        .values()
        .flat_map(|v| v.midi_notes.iter().copied())
        .collect();
    held_midi_notes.sort_unstable();
    held_midi_notes.dedup();

    let base_midi = ((i16::from(app.jam.octave) + 1) * 12).clamp(0, 115) as u8;
    const WHITE_SEMITONES: [u8; 8] = [0, 2, 4, 5, 7, 9, 11, 12];
    let white_key_labels = std::array::from_fn(|i| {
        cadence_core::music::note_name(base_midi.saturating_add(WHITE_SEMITONES[i]).min(127))
    });

    Some(JamHudView {
        target_node: target,
        target_name,
        target_is_split,
        octave: app.jam.octave,
        base_velocity: app.jam.base_velocity,
        accent_latch: app.jam.accent_latch,
        chord_latch: app.jam.chord_latch,
        scale_label: format!(
            "{} {}",
            cadence_core::music::note_name(scale.root_midi),
            scale.label()
        ),
        white_key_labels,
        held_midi_notes,
        record_armed: app.transport.record_armed,
    })
}

pub(super) fn build_radial(
    app: &App,
    project: &Project,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Option<RadialHaloView> {
    let rad = app.modals.radial()?;
    let petals = rad
        .petals
        .iter()
        .enumerate()
        .map(|(idx, p)| match &p.role {
            PetalRole::Action(_) => RadialPetalView {
                tag: p.tag.badge(),
                label: p.label.clone(),
                value_label: None,
                norm: None,
                effective_norm: None,
                default_norm: None,
                bipolar: false,
                is_sculpt: false,
                is_selected: idx == rad.selected,
            },
            PetalRole::Sculpt {
                target,
                scale,
                default_norm,
                ..
            } => {
                let norm = read_sculpt_norm(project, *target, *scale).unwrap_or(0.0);
                let eff = target
                    .as_param_target()
                    .and_then(|pt| resolve_live_param_norm(&project.graph, pt, eval_ctx))
                    .unwrap_or(norm);
                RadialPetalView {
                    tag: p.tag.badge(),
                    label: p.label.clone(),
                    value_label: Some(format_sculpt_value_with_grooves(
                        project,
                        *target,
                        *scale,
                        eff,
                        &app.filter_grooves,
                    )),
                    norm: Some(norm),
                    effective_norm: Some(eff),
                    default_norm: Some(*default_norm),
                    bipolar: scale.is_bipolar(),
                    is_sculpt: true,
                    is_selected: idx == rad.selected,
                }
            }
        })
        .collect();

    Some(RadialHaloView {
        title: rad.breadcrumb_title(),
        anchor: rad.anchor,
        petals,
        selected: rad.selected,
        value_input: rad.value_input.clone(),
    })
}

pub(super) fn build_sheet(
    app: &App,
    sheet: &SheetSession,
    telemetry: &AudioTelemetry,
) -> SheetView {
    let tabs = if sheet.show_tab_bar() {
        sheet
            .tabs
            .iter()
            .enumerate()
            .map(|(index, label)| SheetTabView {
                index,
                label: label.clone(),
                active: index == sheet.active_tab,
            })
            .collect()
    } else {
        Vec::new()
    };

    let body = match &sheet.body {
        SheetBody::TaggedForm {
            rows,
            focused,
            text_edit,
        } => {
            let row_views = rows
                .iter()
                .enumerate()
                .map(|(idx, r)| {
                    let is_focused = idx == *focused;
                    let control = match &r.control {
                        FormControl::Toggle(v) => FormControlView::Toggle(*v),
                        FormControl::SegmentedChoice { options, selected } => {
                            if r.field == crate::sheet::FormFieldId::Theme {
                                FormControlView::ThemeSwatches {
                                    themes: cadence_core::config::ThemeId::ALL.to_vec(),
                                    selected: *selected,
                                }
                            } else {
                                FormControlView::SegmentedChoice {
                                    options: options.clone(),
                                    selected: *selected,
                                }
                            }
                        }
                        FormControl::ContinuousBar {
                            norm,
                            scale,
                            default_norm,
                        } => FormControlView::ContinuousBar {
                            norm: *norm,
                            default_norm: *default_norm,
                            bipolar: scale.is_bipolar(),
                        },
                        FormControl::PopupList { options, selected } => {
                            FormControlView::PopupList {
                                options: options.clone(),
                                selected: *selected,
                            }
                        }
                        FormControl::TextPath { text } => FormControlView::TextPath {
                            text: if is_focused {
                                text_edit.clone().unwrap_or_else(|| text.clone())
                            } else {
                                text.clone()
                            },
                            editing: is_focused && text_edit.is_some(),
                        },
                        FormControl::Trigger { action_label } => FormControlView::Trigger {
                            action_label: action_label.clone(),
                        },
                    };
                    FormRowView {
                        tag: r.tag,
                        label: r.label.clone(),
                        value_label: r.value_label(),
                        control,
                        focused: is_focused,
                    }
                })
                .collect();
            SheetBodyView::TaggedForm {
                rows: row_views,
                focused_row: *focused,
                inline_edit: text_edit.clone(),
            }
        }
        SheetBody::FilterList {
            query,
            query_focused,
            scopes,
            active_scope,
            selected,
            ..
        } => {
            let filtered = sheet.filtered_items();
            let sel = (*selected).min(filtered.len().saturating_sub(1));
            let items = filtered
                .into_iter()
                .enumerate()
                .map(|(idx, it)| FilterItemView {
                    title: it.title.clone(),
                    subtitle: it.subtitle.clone(),
                    badge: it.badge.clone(),
                    selected: idx == sel,
                })
                .collect();
            SheetBodyView::FilterList {
                query: query.clone(),
                query_focused: *query_focused,
                scope_tabs: scopes.clone(),
                active_scope: *active_scope,
                items,
                selected: sel,
                auto_audition: sheet.auto_audition,
                show_audition_badge: matches!(sheet.kind, SheetKind::Browser { .. }),
            }
        }
    };

    SheetView {
        group_id: None,
        title: sheet.title.clone(),
        layout: sheet.layout(),
        live_preview: sheet.is_live_preview_active(app.preview.as_ref()),
        tabs,
        body,
        preview: build_sheet_preview(app, sheet, telemetry),
    }
}

fn build_sheet_preview(
    app: &App,
    sheet: &SheetSession,
    telemetry: &AudioTelemetry,
) -> SheetPreviewView {
    match (sheet.kind, sheet.active_tab) {
        (SheetKind::Settings, 1) | (SheetKind::Devices, 0) => {
            let sr = if telemetry.sample_rate > 0 {
                telemetry.sample_rate
            } else {
                app.config.audio_sample_rate.unwrap_or(48_000)
            };
            SheetPreviewView::AudioDiag(AudioDiagCard {
                out_peak: telemetry.master_peak,
                out_peak_norm: [
                    meter_level_to_norm(telemetry.master_peak[0]),
                    meter_level_to_norm(telemetry.master_peak[1]),
                ],
                out_peak_db: [
                    cadence_core::dsp::format_gain_db(telemetry.master_peak[0]),
                    cadence_core::dsp::format_gain_db(telemetry.master_peak[1]),
                ],
                out_hot: [
                    telemetry.master_peak[0] > 1.0,
                    telemetry.master_peak[1] > 1.0,
                ],
                out_clipped: telemetry.master_clipped,
                in_peak: telemetry.input.peak,
                in_peak_norm: [
                    meter_level_to_norm(telemetry.input.peak[0]),
                    meter_level_to_norm(telemetry.input.peak[1]),
                ],
                in_peak_db: [
                    cadence_core::dsp::format_gain_db(telemetry.input.peak[0]),
                    cadence_core::dsp::format_gain_db(telemetry.input.peak[1]),
                ],
                in_hot: [telemetry.input.peak[0] > 1.0, telemetry.input.peak[1] > 1.0],
                out_waveform: telemetry.master_waveform.clone(),
                in_waveform: telemetry.input_waveform.clone(),
                callback_ms: telemetry.health.buffer_latency_ms(sr),
                round_trip_ms: telemetry.input.round_trip_latency_ms(
                    telemetry.health,
                    sr,
                    app.config.audio_input_latency_ms,
                ),
                xruns: telemetry.health.xrun_count,
                status_label: telemetry.health.status.label().to_string(),
                input_status_label: telemetry.input.status.label().to_string(),
                format_label: telemetry.health.format_label().to_string(),
            })
        }
        (SheetKind::Settings, 2) | (SheetKind::Devices, _) => {
            SheetPreviewView::MidiMonitor(MidiMonitorCard {
                profile: app.midi.profile.id.clone(),
                in_port: app.config.midi_in_port.clone(),
                out_port: app.config.midi_out_port.clone(),
                encoder_mode: app.midi.encoder_mode.label().to_string(),
                pickup: app.config.midi_pickup,
                recent_events: app.midi.monitor_log.iter().cloned().collect(),
                bindings: app.midi.display_bindings(app.doc.project()),
            })
        }
        (SheetKind::Settings, _) => {
            let fmt_dirs = |dirs: &[String]| {
                if dirs.is_empty() {
                    "Defaults only".to_string()
                } else {
                    format!(
                        "{} ({})",
                        pluralize(dirs.len(), "dir", "dirs"),
                        dirs.join(", ")
                    )
                }
            };
            let root_note = cadence_core::music::note_name(app.config.default_root_midi);
            SheetPreviewView::ThemePreview(ThemePreviewCard {
                theme: app.config.theme,
                show_cpu: app.config.show_top_bar_cpu,
                top_bar_meter: app.config.top_bar_meter,
                top_bar_meter_label: app.config.top_bar_meter.label().to_string(),
                default_bpm: app.config.default_bpm,
                default_scale: format!(
                    "{root_note} ({}) {}",
                    app.config.default_root_midi, app.config.default_scale
                ),
                sample_dirs_label: fmt_dirs(&app.config.sample_dirs),
                preset_dirs_label: fmt_dirs(&app.config.preset_dirs),
            })
        }
        (SheetKind::SongProperties, _) => {
            let project = app.doc.project();
            let section_count = project
                .graph
                .nodes()
                .values()
                .filter(|n| matches!(n.body, NodeBody::Section(_)))
                .count();
            let macro_count = project
                .graph
                .nodes()
                .values()
                .filter(|n| matches!(n.body, NodeBody::Macro(_)))
                .count();
            let root_midi = project.meta.scale.root_midi;
            let root_name = cadence_core::music::note_name(root_midi);
            SheetPreviewView::HelpDoc(HelpDocCard {
                chord: "gP".into(),
                scope: "Song Properties".into(),
                summary: format!(
                    "{} · {:.1} BPM · {} · {root_name} ({root_midi}) {} · Swing {}% · End {} · {}, {}, {}",
                    project.meta.title,
                    project.meta.bpm,
                    project.meta.time_signature.label(),
                    project.meta.scale.label(),
                    (project.meta.swing * 100.0).round() as u32,
                    project.meta.end_rule.label(),
                    pluralize(section_count, "section", "sections"),
                    pluralize(project.graph.nodes().len(), "node", "nodes"),
                    pluralize(macro_count, "macro", "macros"),
                ),
            })
        }
        (SheetKind::Browser { .. }, _) => {
            let live_preview = sheet.is_live_preview_active(app.preview.as_ref());
            match sheet.selected_filter_item().map(|i| &i.payload) {
                Some(FilterItemPayload::SamplePath { label, path }) => {
                    if let Ok(sample) = app.host_io.load_sample_file(path, Some(label.clone())) {
                        let name = if live_preview {
                            format!("LIVE PREVIEW · {}", sample.name)
                        } else {
                            sample.name.clone()
                        };
                        SheetPreviewView::Waveform(SamplePreviewCard {
                            name,
                            peaks: sample.peaks.to_vec(),
                            sample_rate: sample.sample_rate,
                            channels: sample.channels,
                            frames: sample.frames,
                            root_midi: sample.meta.root_midi,
                            root_note_name: cadence_core::music::note_name(sample.meta.root_midi),
                            loop_mode: sample.meta.loop_mode,
                            slice_count: sample.meta.slices.len(),
                            auto_audition: sheet.auto_audition,
                        })
                    } else {
                        let name = if live_preview {
                            format!("LIVE PREVIEW · {label}")
                        } else {
                            label.clone()
                        };
                        SheetPreviewView::Waveform(SamplePreviewCard {
                            name,
                            peaks: Vec::new(),
                            sample_rate: 48_000,
                            channels: 2,
                            frames: 0,
                            root_midi: 60,
                            root_note_name: cadence_core::music::note_name(60),
                            loop_mode: SampleLoopMode::Off,
                            slice_count: 0,
                            auto_audition: sheet.auto_audition,
                        })
                    }
                }
                Some(FilterItemPayload::SubgraphPreset(preset)) => {
                    let mut pins = Vec::new();
                    for g in preset.graph.groups().values() {
                        for (tag, lbl, _, _) in &g.macro_pins {
                            pins.push((*tag, lbl.clone()));
                        }
                    }
                    let base_cat = preset.category.clone().unwrap_or_else(|| "Subgraph".into());
                    let category = if live_preview {
                        format!("LIVE PREVIEW · {base_cat}")
                    } else {
                        base_cat
                    };
                    SheetPreviewView::SubgraphCard(SubgraphPreviewCard {
                        name: preset.name.clone(),
                        category,
                        node_labels: preset
                            .graph
                            .nodes()
                            .values()
                            .map(|n| format!("{} ({})", n.name, n.body.kind_label()))
                            .collect(),
                        wire_count: preset.graph.wires().len(),
                        group_count: preset.graph.groups().len(),
                        macro_pins: pins,
                    })
                }
                Some(FilterItemPayload::FileAction(Action::LoadGrooveBank { path })) => {
                    SheetPreviewView::HelpDoc(HelpDocCard {
                        chord: "Enter".into(),
                        scope: path.display().to_string(),
                        summary:
                            "Filter Groove Bank (*-grooves.json) — Enter loads rhythmic filter envelope presets into the active session."
                                .into(),
                    })
                }
                _ => SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: "gs / eb".into(),
                    scope: if live_preview {
                        "LIVE PREVIEW · Browser".into()
                    } else {
                        "Browser".into()
                    },
                    summary: "Type / to filter samples, groove banks, or sub-graph presets; Tab switches tabs, [ ] switches roots.".into(),
                }),
            }
        }
        (SheetKind::TakeJournal, _) => match sheet.selected_filter_item().map(|i| &i.payload) {
            Some(FilterItemPayload::TakeEntry(entry)) => {
                SheetPreviewView::TakeJournal(build_take_journal_card(entry))
            }
            _ => SheetPreviewView::TakeJournal(TakeJournalCard {
                name: "No Takes Recorded".into(),
                title: "Session Take Journal".into(),
                path: "Enable Auto-Record Takes in g, Settings or pass --record-take".into(),
                event_count: 0,
                start_step: 0,
                end_step: 0,
                duration_steps: 0,
                bars: 0,
                bpm_label: format!("{:.1} BPM", app.doc.project().meta.bpm),
                size_label: "0 B".into(),
                event_highlights: Vec::new(),
                empty_state: true,
            }),
        },
        (SheetKind::FileHub, _) => build_file_hub_preview(app, sheet),
        (SheetKind::CommandPalette | SheetKind::Help, _) => {
            if let Some(FilterItemPayload::HelpEntry {
                chord,
                scope,
                summary,
            }) = sheet.selected_filter_item().map(|i| &i.payload)
            {
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: chord.clone(),
                    scope: scope.clone(),
                    summary: summary.clone(),
                })
            } else {
                let item = sheet.selected_filter_item();
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.map_or_else(|| ":".into(), |i| i.badge.clone()),
                    scope: sheet.title.clone(),
                    summary: item.map_or_else(
                        || "Type to filter actions and press Enter to execute.".into(),
                        |i| format!("{} — {}", i.title, i.subtitle),
                    ),
                })
            }
        }
    }
}

fn build_take_journal_card(entry: &TakeCatalogEntry) -> TakeJournalCard {
    let bpm = f32::from(entry.bpm_tenths as u16) / 10.0;
    TakeJournalCard {
        name: entry.name.clone(),
        title: entry.title.clone(),
        path: entry.path.to_string_lossy().into_owned(),
        event_count: entry.event_count,
        start_step: entry.start_step,
        end_step: entry.end_step,
        duration_steps: entry.duration_steps,
        bars: entry.bars,
        bpm_label: format!("{bpm:.1} BPM"),
        size_label: catalogs::format_byte_size(entry.file_bytes),
        event_highlights: entry.event_highlights.clone(),
        empty_state: false,
    }
}

fn build_file_hub_preview(app: &App, sheet: &SheetSession) -> SheetPreviewView {
    let io = app.host_io.as_ref();
    match sheet.selected_filter_item() {
        Some(item) => match &item.payload {
            FilterItemPayload::TakeEntry(entry) => {
                SheetPreviewView::TakeJournal(build_take_journal_card(entry))
            }
            FilterItemPayload::Directory(dir) => {
                let summary = match io.read_dir(dir) {
                    Ok(entries) => {
                        let mut folders = 0_usize;
                        let mut projects = 0_usize;
                        let mut external = 0_usize;
                        for entry in &entries {
                            if entry.file_name.starts_with('.') {
                                continue;
                            }
                            if entry.is_dir {
                                if catalogs::is_bundle_dir_path(&entry.path) {
                                    projects += 1;
                                } else {
                                    folders += 1;
                                }
                            } else if entry.is_file {
                                if catalogs::is_workspace_project_entry(entry) {
                                    projects += 1;
                                } else if catalogs::is_external_song_file(&entry.path)
                                    || is_filter_groove_bank_path(&entry.path)
                                {
                                    external += 1;
                                }
                            }
                        }
                        format!(
                            "{} · {} · {} — Enter opens folder, Backspace goes up, [F] System Dialog",
                            pluralize(folders, "folder", "folders"),
                            pluralize(projects, "project", "projects"),
                            pluralize(external, "importable bank/song", "importable banks/songs"),
                        )
                    }
                    Err(_) => {
                        "Directory metadata unavailable — press Enter to open or Backspace to ascend."
                            .into()
                    }
                };
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.badge.clone(),
                    scope: dir.display().to_string(),
                    summary,
                })
            }
            FilterItemPayload::FileAction(Action::Load { path }) => {
                let summary = if catalogs::is_bundle_dir_path(path) || io.is_dir(path) {
                    let proj_json = path.join(crate::host_io::BUNDLE_PROJECT_FILE);
                    let size = io
                        .file_len(&proj_json)
                        .map(catalogs::format_byte_size)
                        .unwrap_or_else(|_| "bundle".into());
                    let sample_count = io
                        .read_dir(&path.join("samples"))
                        .map(|list| list.iter().filter(|e| e.is_file).count())
                        .unwrap_or(0);
                    format!(
                        "Portable .cadpkg bundle · {size} · {} — Enter loads bundle",
                        pluralize(sample_count, "bundled sample", "bundled samples")
                    )
                } else {
                    let size = io
                        .file_len(path)
                        .map(catalogs::format_byte_size)
                        .unwrap_or_else(|_| "project file".into());
                    format!("Cadence project · {size} — Enter opens project")
                };
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.badge.clone(),
                    scope: path.display().to_string(),
                    summary,
                })
            }
            FilterItemPayload::FileAction(Action::ImportExternal { path }) => {
                let size = io
                    .file_len(path)
                    .map(catalogs::format_byte_size)
                    .unwrap_or_else(|_| "external file".into());
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.badge.clone(),
                    scope: path.display().to_string(),
                    summary: format!(
                        "External song file · {size} — Enter imports into a fresh project; [F] opens System Dialog"
                    ),
                })
            }
            FilterItemPayload::FileAction(Action::LoadGrooveBank { path }) => {
                let size = io
                    .file_len(path)
                    .map(catalogs::format_byte_size)
                    .unwrap_or_else(|_| "groove bank".into());
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.badge.clone(),
                    scope: path.display().to_string(),
                    summary: format!(
                        "Filter Groove Bank · {size} — Enter loads rhythmic filter envelope presets into session"
                    ),
                })
            }
            _ => {
                let project = app.doc.project();
                let dir_note = if sheet.browse_dir.as_os_str().is_empty() {
                    String::new()
                } else {
                    format!(" · Folder: {}", sheet.browse_dir.display())
                };
                SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: item.badge.clone(),
                    scope: sheet
                        .tabs
                        .get(sheet.active_tab)
                        .cloned()
                        .unwrap_or_else(|| sheet.title.clone()),
                    summary: format!(
                        "{} — {} (Active: {}, {}){dir_note}",
                        item.title,
                        item.subtitle,
                        project.meta.title,
                        pluralize(project.graph.nodes().len(), "node", "nodes"),
                    ),
                })
            }
        },
        None => SheetPreviewView::HelpDoc(HelpDocCard {
            chord: "go".into(),
            scope: if sheet.browse_dir.as_os_str().is_empty() {
                "File Hub".into()
            } else {
                sheet.browse_dir.display().to_string()
            },
            summary: "No matching files in this view — Tab switches tabs, Backspace ascends parent, [F] opens System Dialog.".into(),
        }),
    }
}
