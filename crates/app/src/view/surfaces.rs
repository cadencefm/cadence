//! Surface view projectors: docked `LeafDrawerView`, `JamHudView`, `RadialHaloView`,
//! and Dual-Pane `SheetView` + `SheetPreviewView`.

use super::*;
use crate::action::Action;
use crate::host_io::TakeCatalogEntry;
use crate::leaf::{LeafController, LeafMode};
use crate::radial::{read_sculpt_norm, PetalRole};
use crate::score_walk::resolve_live_param_norm;
use crate::sheet::{
    catalogs, pluralize, FilterItemPayload, FormControl, SheetBody, SheetKind, SheetSession,
};
use crate::App;
use cadence_core::eval::ControlEvalCtx;
use cadence_core::graph::{
    CurveDomain, InPort, MacroSpec, NodeBody, ParamTarget, PitchSpec, Project, ResolvedSection,
    UpdatePolicy, ValueScale, WirePayload,
};
use cadence_core::runtime::AudioInputStatus;

pub(super) fn build_drawer(
    app: &App,
    project: &Project,
    eval_ctx: &ControlEvalCtx<'_>,
    cur_step: u64,
    step_fraction: f32,
    telemetry: &AudioTelemetry,
) -> Option<LeafDrawerView> {
    let mode = app.leaf.active_mode(project, app.nav.center_id)?;
    let resolved_sec = project.resolve_section(app.nav.active_section).ok();
    let scale = resolved_sec
        .as_ref()
        .map(|r| r.scale.clone())
        .unwrap_or_else(|| project.meta.scale.clone());
    let time_sig = resolved_sec
        .as_ref()
        .map(|r| r.time_signature)
        .unwrap_or(project.meta.time_signature);

    match mode {
        LeafMode::PianoRoll(nid) => {
            let node = project.graph.node(nid)?;
            let mut notes = Vec::new();
            let (len, div) = match &node.body {
                NodeBody::Notes(ns) => {
                    for ev in &ns.events {
                        for &p in &ev.notes {
                            let midi_pitch = match p {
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
                                step: ev.step_index(),
                                micro: ev.micro_percent(),
                                midi_pitch,
                                pitch: p,
                                gate: ev.gate_steps(),
                                velocity: ev.velocity,
                                probability: ev.probability,
                                ratchet: ev.ratchet,
                                slide: ev.slide,
                            });
                        }
                    }
                    (ns.total_steps(time_sig), 4)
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
                    let eu_midi = match eff_eu.pitch {
                        PitchSpec::Midi(m) => m,
                        PitchSpec::Degree {
                            degree,
                            accidental,
                            octave,
                            ..
                        } => scale.degree_to_midi(i16::from(degree), accidental, octave),
                        PitchSpec::Trigger => 36,
                    };
                    for st in 0..u16::from(eff_eu.steps) {
                        if eff_eu.hit(i64::from(st)) {
                            notes.push(NoteCellView {
                                step: st,
                                micro: 0,
                                midi_pitch: eu_midi,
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
            let root_pitch_class = scale.root_midi % 12;
            let mut scale_pitch_classes = [false; 12];
            for &iv in &scale.intervals {
                let pc = ((i16::from(root_pitch_class) + i16::from(iv)).rem_euclid(12)) as usize;
                scale_pitch_classes[pc] = true;
            }
            let scale_label = format!(
                "{} {}",
                cadence_core::music::note_name(scale.root_midi),
                scale.label()
            );
            let ghost_steps =
                LeafController::ghost_reference_hits(project, app.nav.active_section, nid, len);
            let playhead_step = Some(((cur_step % u64::from(len.max(1))) as f32) + step_fraction);
            Some(LeafDrawerView::PianoRoll(PianoRollView {
                node_id: nid,
                title: node.name.clone(),
                length_steps: len,
                step_div: div,
                beats_per_bar: time_sig.numerator.max(1),
                cursor_step: app.leaf.cursor_step.min(len.saturating_sub(1)),
                cursor_midi: app.leaf.cursor_midi,
                cursor_note_name: cadence_core::music::note_name(app.leaf.cursor_midi),
                root_pitch_class,
                scale_pitch_classes,
                scale_label,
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
                            let mut st: Vec<u16> = ns
                                .events
                                .iter()
                                .map(cadence_core::graph::NoteSpan::step_index)
                                .collect();
                            st.sort_unstable();
                            st.dedup();
                            (ns.total_steps(time_sig), st)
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
                playhead_step: Some(cur_step as f32 + step_fraction),
                lanes,
            }))
        }
        LeafMode::Curve(nid) => {
            let node = project.graph.node(nid)?;
            let audition_active =
                telemetry.audition_active || app.transport.audition_node.is_some();
            if let NodeBody::Curve(c) = &node.body {
                let curve_samples =
                    LeafController::compute_curve_samples_with_ctx(project, nid, 96, eval_ctx);
                let sel_pt = app
                    .leaf
                    .selected_point
                    .min(c.points.len().saturating_sub(1));
                let points = c
                    .points
                    .iter()
                    .enumerate()
                    .map(|(idx, pt)| CurvePointView {
                        index: idx,
                        step_pos: pt.step_pos,
                        value: pt.value,
                        shape: pt.shape,
                        selected: idx == sel_pt,
                    })
                    .collect();
                let domain_label = match c.domain {
                    CurveDomain::Unipolar => "0.0 .. +1.0".to_string(),
                    CurveDomain::Bipolar => "-1.0 .. +1.0".to_string(),
                    CurveDomain::Degrees => "-12 .. +12 deg".to_string(),
                };
                Some(LeafDrawerView::Curve(CurveDrawerView {
                    node_id: nid,
                    title: node.name.clone(),
                    length_steps: c.length_steps,
                    domain_label,
                    curve_samples,
                    live_waveform: Vec::new(),
                    audition_active,
                    points,
                    selected_point: sel_pt,
                    dsp: None,
                }))
            } else {
                let (curve_samples, live_waveform, dsp) =
                    crate::leaf::dsp_eval::build_dsp_plot_view(
                        project,
                        nid,
                        app.leaf.selected_curve_param,
                        eval_ctx,
                        telemetry,
                        audition_active,
                    )?;
                Some(LeafDrawerView::Curve(CurveDrawerView {
                    node_id: nid,
                    title: node.name.clone(),
                    length_steps: 16,
                    domain_label: String::new(),
                    curve_samples,
                    live_waveform,
                    audition_active,
                    points: Vec::new(),
                    selected_point: 0,
                    dsp: Some(dsp),
                }))
            }
        }
        LeafMode::Waveform(nid) => {
            let node = project.graph.node(nid)?;
            let NodeBody::Sampler(sm) = &node.body else {
                return None;
            };
            let sample = app.doc.sample_buffer(nid).map(|a| a.as_ref());
            let win = app.leaf.compute_waveform_window(nid, sample);
            let (view_start, view_end, peaks, overview_peaks) =
                (win.view_start, win.view_end, win.peaks, win.overview_peaks);
            let total_frames = sample.map_or(sm.sample_end, |s| s.frames);
            let sample_rate = sample
                .map(|s| s.sample_rate.max(8_000))
                .unwrap_or_else(|| telemetry.sample_rate.max(44_100));
            let ruler_ticks = build_waveform_ruler_ticks(view_start, view_end, sample_rate);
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
            let input_active = telemetry.input.status == AudioInputStatus::Running
                || telemetry.input.peak[0].max(telemetry.input.peak[1]) > 1e-4
                || !telemetry.input_waveform.is_empty();
            let input_peak_norm = [
                meter_level_to_norm(telemetry.input.peak[0]),
                meter_level_to_norm(telemetry.input.peak[1]),
            ];
            Some(LeafDrawerView::Waveform(WaveformDrawerView {
                node_id: nid,
                title: node.name.clone(),
                sample_label: sm.path.clone(),
                sample_rate,
                total_frames,
                view_start,
                view_end,
                peaks,
                overview_peaks,
                ruler_ticks,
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
                input_active,
                record_armed: app.transport.record_armed,
                input_peak_norm,
                input_waveform: telemetry.input_waveform.clone(),
            }))
        }
        LeafMode::SplitStrip(split_id) => {
            let split_node = project.graph.node(split_id)?;
            let wire_ids = LeafController::ordered_split_zones(project, split_id);
            let sel = app
                .leaf
                .selected_split_zone
                .min(wire_ids.len().saturating_sub(1));
            let zones = wire_ids
                .into_iter()
                .enumerate()
                .filter_map(|(idx, wid)| {
                    let wire = project.graph.wire(wid)?;
                    let WirePayload::Events(route) = &wire.payload else {
                        return None;
                    };
                    let target_node = wire.to.0;
                    let (target_name, target_kind) = project
                        .graph
                        .node(target_node)
                        .map(|n| (n.name.clone(), n.body.kind_label().to_string()))
                        .unwrap_or_else(|| (format!("Node {target_node}"), "Target".into()));
                    let key_range_label = if route.low_midi == route.high_midi {
                        cadence_core::music::note_name(route.low_midi)
                    } else {
                        format!(
                            "{}..{}",
                            cadence_core::music::note_name(route.low_midi),
                            cadence_core::music::note_name(route.high_midi)
                        )
                    };
                    let vel_range_label = format!(
                        "{}..{}%",
                        (route.low_vel.clamp(0.0, 1.0) * 100.0).round() as u32,
                        (route.high_vel.clamp(0.0, 1.0) * 100.0).round() as u32
                    );
                    let transpose_label =
                        (route.transpose != 0).then(|| format!("{:+}st", route.transpose));
                    let w_act = telemetry.wire_activity.get(&wid).copied().unwrap_or(0.0);
                    let n_act = telemetry
                        .node_activity
                        .get(&target_node)
                        .copied()
                        .unwrap_or(0.0);
                    Some(SplitZoneView {
                        wire_id: wid,
                        target_node,
                        target_name,
                        target_kind,
                        low_midi: route.low_midi,
                        high_midi: route.high_midi,
                        key_range_label,
                        low_vel: route.low_vel.clamp(0.0, 1.0),
                        high_vel: route.high_vel.clamp(0.0, 1.0),
                        vel_range_label,
                        transpose: route.transpose,
                        transpose_label,
                        choke_group: route.choke_group,
                        muted: wire.muted,
                        activity: w_act.max(n_act).clamp(0.0, 1.0),
                        selected: idx == sel,
                    })
                })
                .collect();
            Some(LeafDrawerView::SplitStrip(SplitStripView {
                split_id,
                title: split_node.name.clone(),
                zones,
                selected_zone: sel,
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
                        input_peak_hold_norm: [
                            meter_level_to_norm(meter.input_peak_hold[0]),
                            meter_level_to_norm(meter.input_peak_hold[1]),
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
        LeafMode::MacroStrip => {
            let macro_ids = LeafController::ordered_macros(project);
            let sel = app
                .leaf
                .selected_macro
                .min(macro_ids.len().saturating_sub(1));
            let macros = macro_ids
                .into_iter()
                .enumerate()
                .filter_map(|(idx, mid)| {
                    let n = project.graph.node(mid)?;
                    let NodeBody::Macro(m) = &n.body else {
                        return None;
                    };
                    let base_norm = m.value.clamp(0.0, 1.0);
                    let effective_norm = resolve_live_param_norm(
                        &project.graph,
                        ParamTarget::node(mid, MacroSpec::PARAM_VALUE),
                        eval_ctx,
                    )
                    .unwrap_or(base_norm)
                    .clamp(0.0, 1.0);
                    let has_mod_in = project
                        .graph
                        .wires()
                        .values()
                        .any(|w| !w.muted && w.to.0 == mid);
                    let modulated = has_mod_in || (effective_norm - base_norm).abs() > 1e-3;
                    let value_label =
                        ValueScale::Percent { bipolar: m.bipolar }.format(effective_norm);

                    let mut target_summaries = Vec::new();
                    let mut target_count = 0_usize;
                    for w in project.graph.wires().values() {
                        if w.muted || w.from.0 != mid {
                            continue;
                        }
                        target_count += 1;
                        if target_summaries.len() < 3 {
                            if let Some(dst) = project.graph.node(w.to.0) {
                                let p_lbl = match w.to.1 {
                                    InPort::Param(pid) => {
                                        dst.body.param_spec(pid).map_or("Param", |sp| sp.name)
                                    }
                                    InPort::Cv => "CV",
                                    InPort::PwCv => "PW CV",
                                    InPort::PitchCv => "Pitch",
                                    _ => "In",
                                };
                                target_summaries.push(format!("{} · {p_lbl}", dst.name));
                            }
                        }
                    }

                    Some(MacroStripItemView {
                        node_id: mid,
                        name: n.name.clone(),
                        base_norm,
                        effective_norm,
                        default_norm: if m.bipolar { 0.5 } else { 0.0 },
                        bipolar: m.bipolar,
                        modulated,
                        value_label,
                        target_count,
                        target_summaries,
                        selected: idx == sel,
                    })
                })
                .collect();
            Some(LeafDrawerView::MacroStrip(MacroStripView {
                macros,
                selected_macro: sel,
            }))
        }
    }
}

fn build_waveform_ruler_ticks(
    view_start: usize,
    view_end: usize,
    sample_rate: u32,
) -> Vec<(f32, String)> {
    let span = view_end.saturating_sub(view_start);
    if span == 0 {
        return Vec::new();
    }
    let sr = f64::from(sample_rate.max(8_000));
    let total_sec = (span as f64) / sr;
    let tick_count = 5_usize;
    (0..tick_count)
        .map(|i| {
            let frac = i as f32 / (tick_count - 1) as f32;
            let frame = view_start + ((span as f32) * frac).round() as usize;
            let sec = (frame as f64) / sr;
            let label = if total_sec < 1.0 {
                format!("{:.0}ms", sec * 1000.0)
            } else {
                format!("{sec:.2}s")
            };
            (frac, label)
        })
        .collect()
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
                    value_label: Some(target.format_value(*scale, eff)),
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
                            FormControlView::SegmentedChoice {
                                options: options.clone(),
                                selected: *selected,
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
                _ => SheetPreviewView::HelpDoc(HelpDocCard {
                    chord: "gs / eb".into(),
                    scope: if live_preview {
                        "LIVE PREVIEW · Browser".into()
                    } else {
                        "Browser".into()
                    },
                    summary: "Type / to filter samples or sub-graph presets; Tab switches tabs, [ ] switches roots.".into(),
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
                                } else if catalogs::is_external_song_file(&entry.path) {
                                    external += 1;
                                }
                            }
                        }
                        format!(
                            "{} · {} · {} — Enter opens folder, Backspace goes up, [F] System Dialog",
                            pluralize(folders, "folder", "folders"),
                            pluralize(projects, "project", "projects"),
                            pluralize(external, "external song", "external songs"),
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
