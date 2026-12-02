//! Surface view projectors: docked `LeafDrawerView`, `JamHudView`, `RadialHaloView`,
//! and Dual-Pane `SheetView` + `SheetPreviewView`.

use super::*;
use crate::leaf::{LeafController, LeafMode};
use crate::radial::{read_sculpt_norm, PetalRole};
use crate::score_walk::resolve_live_param_norm;
use crate::sheet::{FilterItemPayload, FormControl, SheetBody, SheetKind, SheetSession};
use crate::App;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{
    NodeBody, ParamTarget, PitchSpec, Project, ResolvedSection, UpdatePolicy, ValueScale,
};

pub(super) fn build_drawer(
    app: &App,
    project: &Project,
    eval_ctx: &ControlEvalCtx<'_>,
    cur_step: u64,
    step_fraction: f32,
    telemetry: &AudioTelemetry,
) -> Option<LeafDrawerView> {
    let mode = app.leaf.active_mode(project, app.nav.center_id)?;
    let scale = project
        .resolve_section(app.nav.active_section)
        .map(|r| r.scale)
        .unwrap_or_else(|_| project.meta.scale.clone());

    match mode {
        LeafMode::PianoRoll(nid) => {
            let node = project.graph.node(nid)?;
            let mut notes = Vec::new();
            let (len, div) = match &node.body {
                NodeBody::Notes(ns) => {
                    for ev in &ns.events {
                        let midi_pitch = match ev.pitch {
                            PitchSpec::Midi(m) => m,
                            PitchSpec::Degree {
                                degree,
                                accidental,
                                octave,
                                ..
                            } => scale.degree_to_midi(i16::from(degree), accidental, octave),
                            PitchSpec::Trigger => 36,
                        };
                        notes.push(NoteCellView {
                            step: ev.step,
                            micro: ev.micro,
                            midi_pitch,
                            pitch: ev.pitch,
                            gate: ev.gate,
                            velocity: ev.velocity,
                            probability: ev.probability,
                            ratchet: ev.ratchet,
                            slide: ev.slide,
                        });
                    }
                    (ns.length_steps, ns.step_div)
                }
                NodeBody::Euclidean(eu) => {
                    let mut eff_body = NodeBody::Euclidean(*eu);
                    for spec in eff_body.param_specs() {
                        if spec.policy != UpdatePolicy::Structural {
                            if let Some(eff) = resolve_live_param_norm(
                                &project.graph,
                                ParamTarget::node(nid, spec.id),
                                eval_ctx,
                            ) {
                                let _ = eff_body.write_param_norm(spec.id, eff);
                            }
                        }
                    }
                    let NodeBody::Euclidean(eff_eu) = eff_body else {
                        unreachable!()
                    };
                    for st in 0..u16::from(eff_eu.steps) {
                        if eff_eu.hit(i64::from(st)) {
                            notes.push(NoteCellView {
                                step: st,
                                micro: 0,
                                midi_pitch: 36,
                                pitch: eff_eu.pitch,
                                gate: eff_eu.gate,
                                velocity: eff_eu.velocity,
                                probability: 1.0,
                                ratchet: 1,
                                slide: false,
                            });
                        }
                    }
                    (u16::from(eff_eu.steps), 4)
                }
                _ => (16, 4),
            };
            let ghost_steps =
                LeafController::ghost_reference_hits(project, app.nav.active_section, nid, len);
            let playhead_step = Some(((cur_step % u64::from(len.max(1))) as f32) + step_fraction);
            Some(LeafDrawerView::PianoRoll(PianoRollView {
                node_id: nid,
                title: node.name.clone(),
                length_steps: len,
                step_div: div,
                cursor_step: app.leaf.cursor_step.min(len.saturating_sub(1)),
                cursor_midi: app.leaf.cursor_midi,
                cursor_note_name: cadence_core::music::note_name(app.leaf.cursor_midi),
                pitch_labels: shared_midi_note_labels(),
                notes,
                ghost_steps,
                playhead_step,
            }))
        }
        LeafMode::EnsembleStave(sec_id) => {
            let sec_name = project
                .graph
                .node(sec_id)
                .map_or_else(|| "Section".into(), |n| n.name.clone());
            let gens = LeafController::section_stave_generators(project, sec_id);
            let sel_lane = app.leaf.cursor_lane.min(gens.len().saturating_sub(1));
            let lanes = gens
                .into_iter()
                .enumerate()
                .filter_map(|(idx, gid)| {
                    let gn = project.graph.node(gid)?;
                    let (len, active_steps) = match &gn.body {
                        NodeBody::Notes(ns) => {
                            let mut st: Vec<u16> = ns.events.iter().map(|e| e.step).collect();
                            st.sort_unstable();
                            st.dedup();
                            (ns.length_steps, st)
                        }
                        NodeBody::Euclidean(eu) => (
                            u16::from(eu.steps),
                            (0..u16::from(eu.steps))
                                .filter(|&s| eu.hit(i64::from(s)))
                                .collect(),
                        ),
                        _ => return None,
                    };
                    Some(StaveLaneView {
                        node_id: gid,
                        name: gn.name.clone(),
                        length_steps: len,
                        active_steps,
                        selected: idx == sel_lane,
                    })
                })
                .collect();
            Some(LeafDrawerView::EnsembleStave(EnsembleStaveView {
                section_id: sec_id,
                section_name: sec_name,
                cursor_step: app.leaf.cursor_step,
                cursor_lane: sel_lane,
                lanes,
            }))
        }
        LeafMode::Curve(nid) => {
            let node = project.graph.node(nid)?;
            let curve_samples =
                LeafController::compute_curve_samples_with_ctx(project, nid, 64, eval_ctx);
            let points = match &node.body {
                NodeBody::Curve(c) => c
                    .points
                    .iter()
                    .enumerate()
                    .map(|(idx, pt)| CurvePointView {
                        index: idx,
                        step_pos: pt.step_pos,
                        value: pt.value,
                        shape: pt.shape,
                        selected: idx
                            == app
                                .leaf
                                .selected_point
                                .min(c.points.len().saturating_sub(1)),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let is_audio_node =
                crate::cluster::body_domain(&node.body) == cadence_core::graph::SignalKind::Audio;
            let live_waveform = if is_audio_node
                && (telemetry.audition_active
                    || app.transport.audition_node.is_some()
                    || telemetry.playing)
            {
                telemetry.master_waveform.clone()
            } else {
                Vec::new()
            };
            Some(LeafDrawerView::Curve(CurveDrawerView {
                node_id: nid,
                title: node.name.clone(),
                curve_samples,
                live_waveform,
                audition_active: telemetry.audition_active || app.transport.audition_node.is_some(),
                points,
                selected_point: app.leaf.selected_point,
            }))
        }
        LeafMode::Waveform(nid) => {
            let node = project.graph.node(nid)?;
            let NodeBody::Sampler(sm) = &node.body else {
                return None;
            };
            let sample = app.doc.sample_buffer(nid).map(|a| a.as_ref());
            let (view_start, view_end, peaks) = app.leaf.compute_waveform_window(sample);
            let total_frames = sample.map_or(sm.sample_end, |s| s.frames);
            let sel_slice = app
                .leaf
                .selected_slice
                .min(sm.slices.len().saturating_sub(1));
            let slices = sm
                .slices
                .iter()
                .enumerate()
                .map(|(idx, sl)| SliceMarkerView {
                    index: idx,
                    frame: sl.frame,
                    label: sl.label.clone(),
                    selected: idx == sel_slice,
                })
                .collect();
            Some(LeafDrawerView::Waveform(WaveformDrawerView {
                node_id: nid,
                title: node.name.clone(),
                sample_label: sm.path.clone(),
                total_frames,
                view_start,
                view_end,
                peaks,
                sample_start: sm.sample_start,
                sample_end: if sm.sample_end > 0 {
                    sm.sample_end
                } else {
                    total_frames
                },
                loop_mode: sm.loop_mode,
                loop_start: sm.loop_start,
                loop_end: sm.loop_end,
                root_midi: sm.root_midi,
                root_note_name: cadence_core::music::note_name(sm.root_midi),
                slices,
                playheads: telemetry
                    .sampler_playheads
                    .get(&nid)
                    .cloned()
                    .unwrap_or_default(),
            }))
        }
        LeafMode::ConsoleStrip => {
            let buses = LeafController::ordered_buses(project);
            let sel = app.leaf.selected_bus.min(buses.len().saturating_sub(1));
            let strips = buses
                .into_iter()
                .enumerate()
                .filter_map(|(idx, bid)| {
                    let n = project.graph.node(bid)?;
                    let NodeBody::Bus(b) = &n.body else {
                        return None;
                    };
                    let resolve_bus_param = |pid: ParamId, fallback: f32| {
                        resolve_live_param_norm(
                            &project.graph,
                            ParamTarget::node(bid, pid),
                            eval_ctx,
                        )
                        .or_else(|| n.body.read_param_norm(pid))
                        .unwrap_or(fallback)
                    };
                    let gain_norm = resolve_bus_param(ParamId(0), 0.75);
                    let pan_norm = resolve_bus_param(ParamId(1), 0.5);
                    let width_norm = resolve_bus_param(ParamId(2), 0.5);
                    let meter = telemetry.bus_meters.get(&bid).copied().unwrap_or_default();
                    let (gr_db, gr_hold_db) = project
                        .graph
                        .wires()
                        .values()
                        .filter(|w| !w.muted && w.to.0 == bid)
                        .filter_map(|w| telemetry.dynamics_meters.get(&w.from.0).copied())
                        .chain(telemetry.dynamics_meters.get(&bid).copied())
                        .fold((0.0_f32, 0.0_f32), |(g, h), dm| {
                            (g.max(dm.gain_reduction_db), h.max(dm.gr_hold_db))
                        });
                    Some(BusStripView {
                        node_id: bid,
                        name: n.name.clone(),
                        role: b.role,
                        gain_norm,
                        gain_label: ValueScale::DbFader.format(gain_norm),
                        pan_norm,
                        width_norm,
                        muted: n.muted,
                        solo: n.solo,
                        selected: idx == sel,
                        input_peak: meter.input_peak,
                        input_peak_norm: [
                            meter_level_to_norm(meter.input_peak[0]),
                            meter_level_to_norm(meter.input_peak[1]),
                        ],
                        output_peak: meter.output_peak,
                        output_peak_norm: [
                            meter_level_to_norm(meter.output_peak[0]),
                            meter_level_to_norm(meter.output_peak[1]),
                        ],
                        peak_hold: meter.output_peak_hold,
                        peak_hold_norm: [
                            meter_level_to_norm(meter.output_peak_hold[0]),
                            meter_level_to_norm(meter.output_peak_hold[1]),
                        ],
                        hot: meter.hot
                            || meter.output_peak[0] > 1.0
                            || meter.output_peak[1] > 1.0
                            || meter.output_peak_hold[0] > 1.0
                            || meter.output_peak_hold[1] > 1.0,
                        clipped: meter.clipped,
                        gr_db,
                        gr_hold_db,
                    })
                })
                .collect();
            Some(LeafDrawerView::ConsoleStrip(ConsoleStripView {
                strips,
                selected_bus: sel,
            }))
        }
    }
}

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
    let target_name = target
        .and_then(|nid| project.graph.node(nid))
        .map_or_else(|| "No Synth Target".into(), |n| n.name.clone());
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
                is_sculpt: false,
                is_selected: idx == rad.selected,
            },
            PetalRole::Sculpt { target, scale, .. } => {
                let norm = read_sculpt_norm(project, *target, *scale).unwrap_or(0.0);
                let eff = target
                    .as_param_target()
                    .and_then(|pt| resolve_live_param_norm(&project.graph, pt, eval_ctx))
                    .unwrap_or(norm);
                RadialPetalView {
                    tag: p.tag.badge(),
                    label: p.label.clone(),
                    value_label: Some(scale.format(eff)),
                    norm: Some(norm),
                    effective_norm: Some(eff),
                    is_sculpt: true,
                    is_selected: idx == rad.selected,
                }
            }
        })
        .collect();

    Some(RadialHaloView {
        title: rad.title.clone(),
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
    let tabs = sheet
        .tabs
        .iter()
        .enumerate()
        .map(|(index, label)| SheetTabView {
            index,
            label: label.clone(),
            active: index == sheet.active_tab,
        })
        .collect();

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
                            FormControlView::SegmentedChoice {
                                options: options.clone(),
                                selected: *selected,
                            }
                        }
                        FormControl::ContinuousBar {
                            norm, default_norm, ..
                        } => FormControlView::ContinuousBar {
                            norm: *norm,
                            default_norm: *default_norm,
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
            }
        }
    };

    SheetView {
        group_id: None,
        title: sheet.title.clone(),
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
        (SheetKind::Settings | SheetKind::Macros, _) => {
            SheetPreviewView::ThemePreview(ThemePreviewCard {
                theme: app.config.theme,
                show_cpu: app.config.show_top_bar_cpu,
                top_bar_meter: app.config.top_bar_meter,
                top_bar_meter_label: app.config.top_bar_meter.label().to_string(),
                default_bpm: app.config.default_bpm,
                default_scale: app.config.default_scale.clone(),
            })
        }
        (SheetKind::Browser { .. }, _) => match sheet.selected_filter_item().map(|i| &i.payload) {
            Some(FilterItemPayload::SamplePath { label, path }) => {
                if let Ok(sample) = app.host_io.load_sample_file(path, Some(label.clone())) {
                    SheetPreviewView::Waveform(SamplePreviewCard {
                        name: sample.name.clone(),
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
                    SheetPreviewView::Waveform(SamplePreviewCard {
                        name: label.clone(),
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
                SheetPreviewView::SubgraphCard(SubgraphPreviewCard {
                    name: preset.name.clone(),
                    category: preset.category.clone().unwrap_or_else(|| "Subgraph".into()),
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
            _ => SheetPreviewView::HelpDoc(HelpDocCard {
                chord: "gs / eb".into(),
                scope: "Browser".into(),
                summary: "Type to filter samples or sub-graph presets; Tab switches roots.".into(),
            }),
        },
        (SheetKind::FileHub | SheetKind::CommandPalette | SheetKind::Help, _) => {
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
