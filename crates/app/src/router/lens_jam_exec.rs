//! Full-Stage Graphic Lens and Jam HUD routing + live capture graph auto-wiring.

use crate::action::{Action, AppOutcome};
use crate::jam::{build_captured_note_span, JamCaptureOp};
use crate::keys::KeyEvent;
use crate::lens::{handle_lens_key, LensKeyOutcome};
use crate::param_ops::nudge_param_action;
use crate::radial::{element_menus, menus, topology_menus};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::graph::{can_connect, InPort, NodeBody, NodeId, NotesSpec, OutPort, WirePayload};

/// Route a key event through the active Full-Stage Graphic Lens.
/// Returns `None` strictly for Global Leaders / Corner Moon shortcuts (`PassthroughGlobal`);
/// every other key is firewalled cleanly inside the Lens and NEVER bleeds to the background Map.
pub fn route_lens(app: &mut App, key: KeyEvent) -> Option<AppOutcome> {
    let frame = app.starfield.active_lens()?;
    let node_id = frame.node_id;
    let active_section = app.nav.active_section;
    let sample_frames = app.doc.sample_buffer(node_id).map(|s| s.frames);
    let outcome = handle_lens_key(
        &mut app.lens,
        key,
        app.doc.project(),
        active_section,
        node_id,
        sample_frames,
    );
    apply_lens_key_outcome(app, outcome)
}

/// Authoritative SPOT executing any [`LensKeyOutcome`] returned by keyboard or pointer lens actions.
pub(crate) fn apply_lens_key_outcome(app: &mut App, outcome: LensKeyOutcome) -> Option<AppOutcome> {
    match outcome {
        LensKeyOutcome::PassthroughGlobal => None,
        LensKeyOutcome::Consumed => Some(app.empty_outcome()),
        LensKeyOutcome::PopLens => {
            app.pop_lens();
            Some(app.empty_outcome())
        }
        LensKeyOutcome::DiveLens(target_id) => {
            app.dive_lens_to(target_id);
            Some(app.empty_outcome())
        }
        LensKeyOutcome::SwitchOrbitSection { delta } => {
            let tl = app.cached_timeline();
            let mut sections: Vec<NodeId> = Vec::new();
            for sp in &tl.spans {
                if !sections.contains(&sp.section_id) {
                    sections.push(sp.section_id);
                }
            }
            for (&nid, node) in app.doc.project().graph.nodes() {
                if matches!(node.body, NodeBody::Section(_)) && !sections.contains(&nid) {
                    sections.push(nid);
                }
            }
            if sections.len() > 1 {
                let cur_id = app
                    .starfield
                    .active_lens()
                    .map_or(app.nav.active_section, |f| f.node_id);
                let cur_idx = sections.iter().position(|&id| id == cur_id).unwrap_or(0) as isize;
                let next_idx =
                    (cur_idx + isize::from(delta)).rem_euclid(sections.len() as isize) as usize;
                let next_sec = sections[next_idx];
                app.nav.active_section = next_sec;
                if let Some(top) = app.starfield.lens_stack.last_mut() {
                    top.node_id = next_sec;
                }
                app.starfield.promote_center(next_sec);
                app.lens.orbit_selected_part = 0;
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::FocusCornerMoon(corner) => {
            app.starfield.focus_moon(corner);
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenNodeSculpt {
            node: nid,
            radial_target,
        } => {
            if let Some(rad) = menus::build_node_sculpt_radial(
                app.doc.project(),
                nid,
                crate::view::RadialAnchor::Drawer,
                app.nav.last_sculpted_param,
            ) {
                app.lens.active_radial_target = radial_target;
                app.modals.open_radial(rad);
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenMasterMixRadial {
            master_id,
            radial_target,
        } => {
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(crate::radial::lens_menus::build_master_mix_radial(
                    app.doc.project(),
                    master_id,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenBusMixRadial {
            bus_id,
            allow_dive,
            radial_target,
        } => {
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(crate::radial::lens_menus::build_bus_mix_radial(
                    app.doc.project(),
                    bus_id,
                    allow_dive,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenBusFeederRadial {
            wire_id,
            source_node,
            radial_target,
        } => {
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(crate::radial::lens_menus::build_bus_feeder_radial(
                    app.doc.project(),
                    wire_id,
                    source_node,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenInlineInsertRadial {
            insert_id,
            radial_target,
        } => {
            if let Some(rad) = crate::radial::lens_menus::build_inline_insert_radial(
                app.doc.project(),
                insert_id,
                crate::view::RadialAnchor::Drawer,
            ) {
                app.lens.active_radial_target = Some(radial_target);
                app.modals.open_radial(rad);
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenAuxSendRadial {
            bus_id,
            wire_id,
            target_node,
            radial_target,
        } => {
            let is_pre = app
                .doc
                .project()
                .graph
                .wire(wire_id)
                .is_some_and(|w| w.pre_fader);
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(crate::radial::lens_menus::build_aux_send_radial(
                    app.doc.project(),
                    bus_id,
                    wire_id,
                    target_node,
                    is_pre,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenNoteSculpt {
            node,
            tick,
            step,
            pitch,
            radial_target,
        } => {
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(element_menus::build_note_sculpt_radial_at_tick(
                    node,
                    tick,
                    step,
                    pitch,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenCurvePointSculpt {
            node,
            index,
            radial_target,
        } => {
            if let Some(rad) = element_menus::build_curve_point_radial(
                app.doc.project(),
                node,
                index,
                crate::view::RadialAnchor::Drawer,
            ) {
                app.lens.active_radial_target = Some(radial_target);
                app.modals.open_radial(rad);
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenSliceSculpt {
            node,
            slice_index,
            total_frames,
            radial_target,
        } => {
            if let Some(rad) = element_menus::build_slice_radial(
                app.doc.project(),
                node,
                slice_index,
                total_frames,
                crate::view::RadialAnchor::Drawer,
            ) {
                app.lens.active_radial_target = Some(radial_target);
                app.modals.open_radial(rad);
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenWireSculpt {
            wire: wid,
            radial_target,
        } => {
            if let Some(mut rad) =
                topology_menus::build_wire_sculpt_radial(app.doc.project(), wid, [0.0, 0.0])
            {
                rad.anchor = crate::view::RadialAnchor::Drawer;
                app.lens.active_radial_target = Some(radial_target);
                app.modals.open_radial(rad);
            }
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenOrbitPartRadial {
            section_id,
            part_id,
            radial_target,
        } => {
            app.lens.active_radial_target = Some(radial_target);
            app.modals
                .open_radial(crate::radial::lens_menus::build_orbit_ring_radial(
                    app.doc.project(),
                    section_id,
                    part_id,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenOrbitActivateRadial { section_id } => {
            app.lens.active_radial_target = Some(crate::lens::LensHandle::OrbitStandby(0));
            app.modals
                .open_radial(crate::radial::lens_menus::build_orbit_activate_radial(
                    app.doc.project(),
                    section_id,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::OpenSplitAddZoneRadial { split_id } => {
            app.lens.active_radial_target =
                Some(crate::lens::LensHandle::PadZone(app.lens.selected_zone));
            app.modals
                .open_radial(crate::radial::lens_menus::build_split_add_zone_radial(
                    app.doc.project(),
                    split_id,
                    crate::view::RadialAnchor::Drawer,
                ));
            Some(app.empty_outcome())
        }
        LensKeyOutcome::DispatchAction(action) => Some(app.run_or_banner(action)),
        LensKeyOutcome::NudgeParam {
            target,
            steps,
            coarse,
        } => match nudge_param_action(app.doc.project(), target, steps, coarse) {
            Some(action) => Some(app.run_or_banner(action)),
            None => Some(app.empty_outcome()),
        },
        LensKeyOutcome::StatusToast(msg) => {
            app.set_status_toast(msg, DEFAULT_TOAST_TTL_SECS);
            Some(app.empty_outcome())
        }
    }
}

pub fn route_jam(app: &mut App, key: KeyEvent, sustain: bool) -> AppOutcome {
    let scale = app
        .doc
        .project()
        .resolve_section(app.nav.active_section)
        .map(|r| r.scale)
        .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
    let res = app.jam.handle_key(
        key,
        sustain,
        app.doc.project(),
        app.nav.focus,
        app.nav.center_id,
        &scale,
        app.transport.step,
        app.transport.step_fraction,
        app.transport.record_armed,
    );
    let mut out = app.outcome_with_commands(res.commands);
    if let Some(cap) = res.capture {
        apply_jam_capture(app, cap, &mut out);
    }
    out
}

pub fn route_midi_note(
    app: &mut App,
    channel: u8,
    note: u8,
    velocity_opt: Option<f32>,
) -> AppOutcome {
    let res = app.jam.handle_midi_note(
        channel,
        note,
        velocity_opt,
        app.doc.project(),
        app.nav.focus,
        app.nav.center_id,
        app.transport.step,
        app.transport.step_fraction,
        app.transport.record_armed,
    );
    let mut out = app.outcome_with_commands(res.commands);
    if let Some(cap) = res.capture {
        apply_jam_capture(app, cap, &mut out);
    }
    out
}

fn apply_jam_capture(app: &mut App, cap: JamCaptureOp, out: &mut AppOutcome) {
    match cap {
        JamCaptureOp::RecordOnset {
            target_synth,
            step_offset,
            micro,
            pitch,
            velocity,
            key_id,
        } => {
            let Some(nid) = ensure_jam_notes_node(app, target_synth) else {
                return;
            };
            let ts = app.doc.project().meta.time_signature;
            let len = match app.doc.project().graph.node(nid).map(|n| &n.body) {
                Some(NodeBody::Notes(ns)) => u64::from(ns.total_steps(ts).max(1)),
                _ => 16,
            };
            let step = (step_offset % len) as u16;
            let span = build_captured_note_span(step, micro, pitch, velocity);
            let sub = app.run_or_banner(Action::SetNote {
                node: nid,
                note: span,
            });
            app.jam.attach_recorded_node(key_id, nid, step);
            out.merge(sub);
        }
        JamCaptureOp::FinalizeGate {
            notes_node,
            step,
            pitch,
            gate,
        } => {
            if let Some(NodeBody::Notes(ns)) =
                app.doc.project().graph.node(notes_node).map(|n| &n.body)
            {
                if let Some(mut existing) = ns
                    .events
                    .iter()
                    .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
                    .cloned()
                {
                    existing.set_gate_steps(gate);
                    out.merge(app.run_or_banner(Action::SetNote {
                        node: notes_node,
                        note: existing,
                    }));
                }
            }
            app.doc.break_coalesce();
        }
    }
}

fn ensure_jam_notes_node(app: &mut App, target_synth: NodeId) -> Option<NodeId> {
    if matches!(
        app.doc
            .project()
            .graph
            .node(app.nav.center_id)
            .map(|n| &n.body),
        Some(NodeBody::Notes(_))
    ) {
        return Some(app.nav.center_id);
    }
    if let Some(found) = app.doc.project().graph.wires().values().find_map(|w| {
        (w.to.0 == target_synth
            && matches!(
                app.doc.project().graph.node(w.from.0).map(|n| &n.body),
                Some(NodeBody::Notes(_))
            ))
        .then_some(w.from.0)
    }) {
        return Some(found);
    }

    let active_sec = app.nav.active_section;
    let group_id = app
        .doc
        .project()
        .graph
        .node(target_synth)
        .and_then(|n| n.group);
    app.doc
        .commit("Spawn Captured Notes", None, |p, _| {
            let nid = p
                .graph
                .insert_node("Live Capture", NodeBody::Notes(NotesSpec::default()))?;
            if p.graph
                .node(active_sec)
                .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
            {
                let _ = p.graph.connect_wire(
                    (active_sec, OutPort::Activate),
                    (nid, InPort::ScoreActivate),
                    WirePayload::activate_default(),
                );
            }
            let targets: Vec<NodeId> = match group_id.and_then(|g| p.graph.group(g)) {
                Some(g) => g.members.iter().copied().collect(),
                None => vec![target_synth],
            };
            let notes_body = NodeBody::Notes(NotesSpec::default());
            for dst in targets {
                if let Some(dn) = p.graph.node(dst).cloned() {
                    for port in [InPort::PitchCv, InPort::TrigIn] {
                        if can_connect(&notes_body, OutPort::Out, &dn.body, port) {
                            let _ = p.graph.connect_wire(
                                (nid, OutPort::Out),
                                (dst, port),
                                WirePayload::signal_default(),
                            );
                        }
                    }
                }
            }
            Ok(nid)
        })
        .ok()
}
