//! Radial-chord session router and `RadialEffect` executor.

use super::commit_cluster_endpoint;
use crate::action::{Action, AppOutcome};
use crate::apply::wire_attached_node_in_graph;
use crate::authoring::plan_cord_plug;
use crate::commands::{self, UiCommand};
use crate::lens::{activate_orbit_part_action, section_inherits_active_part};
use crate::midi::MidiTarget;
use crate::param_ops::{reset_sculpt_target, write_sculpt_norm};
use crate::presets::{insert_starter_rig_into_project, starter_rig_label};
use crate::radial::{
    menus, read_sculpt_norm, topology_menus, PetalRole, RadialEffect, RadialStepOutcome,
    StarterRigKind,
};
use crate::starfield::{solve_starfield_with_timeline, STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::graph::{
    ActivationSpec, BusSpec, ClusterEndpoint, EventRoute, GroupScope, InPort, NodeBody, NodeId,
    OutPort, ParamTarget, ScoreEdge, SectionDelta, ValueScale, WirePayload, MAX_MODULES_PER_ZONE,
};
use cadence_core::rack::{SamplerModule, VcoModule};
use std::collections::BTreeSet;

pub fn route_radial(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    let Some(mut rad) = app.modals.take_radial() else {
        return app.empty_outcome();
    };
    let is_press = key.kind == crate::keys::KeyEventKind::Press;
    let anchor = rad.anchor;
    let outcome = rad.handle_key(key);
    sync_last_sculpted_param(app, &rad);
    match outcome {
        RadialStepOutcome::Consumed => {
            app.modals.open_radial(rad);
            app.empty_outcome()
        }
        RadialStepOutcome::Close => {
            app.lens.active_radial_target = None;
            if is_press {
                app.doc.break_coalesce();
            }
            app.empty_outcome()
        }
        RadialStepOutcome::PinToMoon(target) => {
            let pinned = app.starfield.toggle_pin_param(target);
            app.set_status_toast(
                if pinned {
                    "Pinned parameter to Corner Moon"
                } else {
                    "Unpinned parameter from Corner Moon"
                },
                DEFAULT_TOAST_TTL_SECS,
            );
            app.modals.open_radial(rad);
            app.empty_outcome()
        }
        RadialStepOutcome::ExpandFlashTwoHop => {
            let timeline = app.cached_timeline();
            let layout = solve_starfield_with_timeline(
                app.doc.project(),
                app.nav.active_section,
                &app.starfield,
                &timeline,
            );
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &layout,
                app.starfield.center_id,
                true,
            ));
            app.empty_outcome()
        }
        RadialStepOutcome::OpenParamBind(target) => {
            if is_press {
                app.doc.break_coalesce();
            }
            app.modals.open_radial(menus::build_param_bind_radial(
                app.doc.project(),
                target,
                app.authoring.cord_source,
                anchor,
            ));
            app.empty_outcome()
        }
        RadialStepOutcome::NudgeSculpt {
            target,
            scale,
            steps,
            coarse,
        } => {
            app.modals.open_radial(rad);
            let cur = read_sculpt_norm(app.doc.project(), target, scale).unwrap_or(0.0);
            let next = scale.nudge(cur, steps, coarse);
            match write_sculpt_norm(app, target, scale, next) {
                Ok(out) => out,
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            }
        }
        RadialStepOutcome::ResetSculpt {
            target,
            default_norm,
        } => {
            let scale = rad
                .active_petal()
                .and_then(|p| match p.role {
                    PetalRole::Sculpt { scale, .. } => Some(scale),
                    _ => None,
                })
                .unwrap_or(ValueScale::Bool);
            if is_press {
                app.doc.break_coalesce();
            }
            let out = match reset_sculpt_target(app, target, scale, default_norm) {
                Ok(out) => out,
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            };
            // Rebuild SectionPins / NoteLocks radials when Backspace clears a pin/lock so the cleared petal vanishes cleanly.
            match target {
                crate::radial::SculptTarget::SectionPin { section, .. } => {
                    if let Some(rebuilt) = menus::build_section_pins_radial(
                        app.doc.project(),
                        section,
                        app.nav.last_sculpted_param,
                        anchor,
                    ) {
                        app.modals.open_radial(rebuilt);
                    }
                }
                crate::radial::SculptTarget::NoteLock {
                    node, step, pitch, ..
                } => {
                    if let Some(rebuilt) = menus::build_note_locks_radial(
                        app.doc.project(),
                        node,
                        step,
                        pitch,
                        app.nav.last_sculpted_param,
                        anchor,
                    ) {
                        app.modals.open_radial(rebuilt);
                    }
                }
                _ => app.modals.open_radial(rad),
            }
            out
        }
        RadialStepOutcome::SubmitRenameNode { node, name } => {
            if is_press {
                app.doc.break_coalesce();
            }
            let trimmed = name.trim();
            if trimmed.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::RenameNode {
                    node,
                    name: trimmed.to_string(),
                })
            }
        }
        RadialStepOutcome::SubmitRenameGroup { group, name } => {
            if is_press {
                app.doc.break_coalesce();
            }
            let trimmed = name.trim();
            if trimmed.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::RenameGroup {
                    group,
                    name: trimmed.to_string(),
                })
            }
        }
        RadialStepOutcome::ParseSculpt {
            target,
            scale,
            text,
        } => {
            app.modals.open_radial(rad);
            if is_press {
                app.doc.break_coalesce();
            }
            match scale
                .parse(&text)
                .and_then(|norm| write_sculpt_norm(app, target, scale, norm))
            {
                Ok(out) => out,
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            }
        }
        RadialStepOutcome::ExecuteAction(RadialEffect::PushSubRing(sub)) => {
            let child = topology_menus::build_subring(app.doc.project(), sub, anchor);
            rad.push_subring(child);
            app.modals.open_radial(rad);
            app.empty_outcome()
        }
        RadialStepOutcome::ExecuteAction(effect) => {
            app.lens.active_radial_target = None;
            if is_press {
                app.doc.break_coalesce();
            }
            execute_radial_effect(app, effect, anchor)
        }
    }
}

fn sync_last_sculpted_param(app: &mut App, rad: &crate::radial::RadialSession) {
    if let Some(PetalRole::Sculpt {
        target: crate::radial::SculptTarget::Param(ParamTarget::Node { node, param }),
        ..
    }) = rad.active_petal().map(|p| &p.role)
    {
        app.nav.last_sculpted_param = Some((*node, *param));
    }
}

pub(crate) fn execute_radial_effect(
    app: &mut App,
    effect: RadialEffect,
    anchor: crate::view::RadialAnchor,
) -> AppOutcome {
    match effect {
        RadialEffect::CommitEndpoint(ep) => commit_cluster_endpoint(app, ep),
        RadialEffect::OpenSheet(req) => {
            app.open_sheet_request(req);
            app.empty_outcome()
        }
        RadialEffect::OpenConsoleStrip => {
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.dive_lens_to(master);
            }
            app.empty_outcome()
        }
        RadialEffect::OpenMacroStrip => {
            commands::execute_ui_command(app, UiCommand::OpenMacroStrip)
        }
        RadialEffect::OpenMacroLens(macro_id) => {
            app.dive_lens_to(macro_id);
            app.empty_outcome()
        }
        RadialEffect::ToggleMixFocus => {
            commands::execute_ui_command(app, UiCommand::ToggleMixFocus)
        }
        RadialEffect::ApplyTonnetzToSectionKey => super::apply_tonnetz_to_section_key(app),
        RadialEffect::ToggleJamHud => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        RadialEffect::BindMacro { target, macro_node } => {
            app.run_or_banner(Action::BindParamToMacro {
                target,
                macro_node,
                amount: 0.5,
            })
        }
        RadialEffect::AttachModulator { target, name, body } => {
            app.run_or_banner(Action::AttachModulator {
                target,
                name: name.to_string(),
                body,
                amount: 0.5,
            })
        }
        RadialEffect::PlugHeldCordToParam { target } => {
            let Some(src) = app.authoring.cord_source else {
                return app.empty_outcome();
            };
            let to = match target {
                ParamTarget::Node { node, param } => (node, InPort::Param(param)),
                ParamTarget::Wire { wire, param } => {
                    let Some(w) = app.doc.project().graph.wire(wire) else {
                        return app.empty_outcome();
                    };
                    (w.to.0, InPort::WireParam { wire, param })
                }
            };
            app.run_or_banner(Action::ConnectWire {
                from: src,
                to,
                payload: WirePayload::signal_default(),
            })
        }
        RadialEffect::ArmMidiLearn { target } => app.run_or_banner(Action::ArmMidiLearn {
            target: Some(MidiTarget::param(target)),
        }),
        RadialEffect::PinToGroupMacro { group, node, param }
        | RadialEffect::GroupPinActiveParam { group, node, param } => {
            let lbl = app
                .doc
                .project()
                .graph
                .node(node)
                .and_then(|n| {
                    n.body
                        .param_spec(param)
                        .map(|s| format!("{} {}", n.name, s.name))
                })
                .unwrap_or_else(|| "Macro".into());
            app.run_or_banner(Action::PinGroupMacro {
                group,
                preferred_tag: None,
                label: lbl,
                node,
                param,
            })
        }
        RadialEffect::SpliceWire { wire, name, body } => {
            let out = app.run_or_banner(Action::SpliceNode {
                wire,
                name: name.to_string(),
                body,
            });
            if let Some(new_id) = out.created_node {
                app.commit_center(new_id);
                if let Some(rad) =
                    menus::build_node_sculpt_radial(app.doc.project(), new_id, anchor, None)
                {
                    app.modals.open_radial(rad);
                }
            }
            out
        }
        RadialEffect::AttachNode {
            hub,
            dir,
            name,
            body,
        } => {
            let active_sec = app.nav.active_section;
            let resolved_name = match &body {
                NodeBody::Section(sec) if sec.base_section == Some(hub) => app
                    .doc
                    .project()
                    .graph
                    .node(hub)
                    .map_or_else(|| name.to_string(), |n| format!("{} Δ", n.name)),
                _ => name.to_string(),
            };
            match app.doc.commit("Attach Node", None, |p, _| {
                let nid = p.graph.insert_node(resolved_name, body)?;
                wire_attached_node_in_graph(p, hub, nid, dir, active_sec)?;
                Ok(nid)
            }) {
                Ok(nid) => {
                    app.set_focus(ClusterEndpoint::Node(nid));
                    let mut out = app.empty_outcome();
                    out.created_node = Some(nid);
                    out
                }
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            }
        }
        RadialEffect::ConnectHubSource { source, hub } => match plan_cord_plug(
            app.doc.project(),
            (source, OutPort::Out),
            ClusterEndpoint::Node(hub),
            app.nav.last_sculpted_param,
        ) {
            Ok(actions) => app.run_or_banner(Action::Transaction { actions }),
            Err(e) => {
                app.status = Some(format!("{e:#}"));
                app.empty_outcome()
            }
        },
        RadialEffect::ConnectHubTarget { hub, target } => match plan_cord_plug(
            app.doc.project(),
            (hub, OutPort::Out),
            ClusterEndpoint::Node(target),
            app.nav.last_sculpted_param,
        ) {
            Ok(actions) => app.run_or_banner(Action::Transaction { actions }),
            Err(e) => {
                app.status = Some(format!("{e:#}"));
                app.empty_outcome()
            }
        },
        RadialEffect::DisconnectWire(wid) => {
            app.run_or_banner(Action::DisconnectWire { wire: wid })
        }
        RadialEffect::DissolveNode(nid) => app.delete_or_dissolve_node(nid, true),
        RadialEffect::DeleteNode(nid) => app.delete_or_dissolve_node(nid, false),
        RadialEffect::PushSubRing(sub) => {
            let child = topology_menus::build_subring(app.doc.project(), sub, anchor);
            app.modals.open_radial(child);
            app.empty_outcome()
        }
        RadialEffect::SpawnStarterRig { hub, rig } => spawn_starter_rig(app, hub, rig),
        RadialEffect::SetScoreTransition { wire, transition } => {
            match app.doc.commit("Set Score Transition", None, |p, _| {
                let w = p
                    .graph
                    .wire_mut(wire)
                    .ok_or_else(|| anyhow::anyhow!("Wire {wire} not found"))?;
                let existing_pickup = match w.payload {
                    WirePayload::Score(e) => e.pickup_steps,
                    _ => 0,
                };
                w.payload = WirePayload::Score(ScoreEdge {
                    transition,
                    pickup_steps: existing_pickup,
                });
                Ok(())
            }) {
                Ok(()) => {
                    app.set_status_toast(
                        format!("Score Jump set: {transition:?}"),
                        DEFAULT_TOAST_TTL_SECS,
                    );
                    let mut out = app.empty_outcome();
                    out.non_param_mutation = true;
                    out
                }
                Err(e) => {
                    app.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
                    app.empty_outcome()
                }
            }
        }
        RadialEffect::ToggleArrangementRibbon => {
            let shown = app.starfield.toggle_ribbon();
            app.set_status_toast(
                if shown {
                    "Arrangement Ribbon: Shown"
                } else {
                    "Arrangement Ribbon: Hidden"
                },
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::StarfieldZoomFit => {
            // `g 0` pops Lens -> Map cleanly BEFORE fitting the Starfield camera.
            app.pop_all_lenses_to_map();
            let timeline = app.cached_timeline();
            let layout = solve_starfield_with_timeline(
                app.doc.project(),
                app.nav.active_section,
                &app.starfield,
                &timeline,
            );
            app.starfield
                .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
            app.set_status_toast(
                format!("Starfield Fit ({:.2}×)", app.starfield.cam_zoom),
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::StarfieldZoomOneToOne => {
            // `g 1` pops Lens -> Map cleanly BEFORE resetting zoom to 1.00× and centering on focus.
            app.pop_all_lenses_to_map();
            let layout = crate::starfield::solve_starfield(
                app.project(),
                app.nav.active_section,
                &app.starfield,
            );
            app.starfield.zoom_one_to_one(&layout);
            app.set_status_toast("Starfield Zoom: 1.00×", DEFAULT_TOAST_TTL_SECS);
            app.empty_outcome()
        }
        RadialEffect::ToggleSamplerZeroSnap => {
            let on = app.lens.toggle_zero_snap();
            app.set_status_toast(
                if on {
                    "Zero-Crossing Snap: ON"
                } else {
                    "Zero-Crossing Snap: OFF"
                },
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::PinParamToMoon(target) => {
            let pinned = app.starfield.toggle_pin_param(target);
            app.set_status_toast(
                if pinned {
                    "Pinned parameter to Corner Moon"
                } else {
                    "Unpinned parameter from Corner Moon"
                },
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::OpenNodeLens(nid) => {
            app.dive_lens_to(nid);
            app.empty_outcome()
        }
        RadialEffect::BeginRenameNode(nid) => {
            if let Some(rad) = menus::build_rename_node_radial(app.doc.project(), nid, anchor) {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::BeginRenameGroup(gid) => {
            if let Some(rad) = menus::build_rename_group_radial(app.doc.project(), gid, anchor) {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::OpenSectionBasePicker(section) => {
            if let Some(rad) =
                menus::build_section_base_picker_radial(app.doc.project(), section, anchor)
            {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::SetSectionBase {
            section,
            base_section,
        } => app.run_or_banner(Action::SetSectionBase {
            section,
            base_section,
        }),
        RadialEffect::ToggleSectionFlag { section, flag } => {
            let cur = match app.doc.project().graph.node(section).map(|n| &n.body) {
                Some(NodeBody::Section(s)) => (s.is_segno, s.is_coda, s.is_fine),
                _ => return app.empty_outcome(),
            };
            let (is_segno, is_coda, is_fine, label, now_on) = match flag {
                crate::radial::SectionFlagKind::Segno => {
                    (Some(!cur.0), None, None, "§ Segno", !cur.0)
                }
                crate::radial::SectionFlagKind::Coda => {
                    (None, Some(!cur.1), None, "⊕ Coda", !cur.1)
                }
                crate::radial::SectionFlagKind::Fine => {
                    (None, None, Some(!cur.2), "◆ Fine", !cur.2)
                }
            };
            let out = app.run_or_banner(Action::SetSectionFlags {
                section,
                is_segno,
                is_coda,
                is_fine,
            });
            app.set_status_toast(
                format!("{label}: {}", if now_on { "ON" } else { "OFF" }),
                DEFAULT_TOAST_TTL_SECS,
            );
            out
        }
        RadialEffect::OpenSectionPins(section) => {
            if let Some(rad) = menus::build_section_pins_radial(
                app.doc.project(),
                section,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::AddSectionPin { section, target } => {
            let cur = app.read_param_norm(target).unwrap_or(0.5);
            let out = app.run_or_banner(Action::SetSectionDelta {
                section,
                delta: SectionDelta::Pin { target, norm: cur },
                remove: false,
            });
            if let Some(rad) = menus::build_section_pins_radial(
                app.doc.project(),
                section,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::ClearSectionPin { section, target } => {
            let out = app.run_or_banner(Action::SetSectionDelta {
                section,
                delta: SectionDelta::Pin { target, norm: 0.0 },
                remove: true,
            });
            if let Some(rad) = menus::build_section_pins_radial(
                app.doc.project(),
                section,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::OpenSectionMutes(section) => {
            if let Some(rad) = menus::build_section_mutes_radial(app.doc.project(), section, anchor)
            {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::CycleSectionMuteOverride { section, node } => {
            let current = app
                .doc
                .project()
                .graph
                .node(section)
                .and_then(|n| match &n.body {
                    NodeBody::Section(sec) => sec.deltas.iter().rev().find_map(|d| match *d {
                        SectionDelta::MuteOverride { node: n, muted } if n == node => Some(muted),
                        _ => None,
                    }),
                    _ => None,
                });
            let action = match current {
                None => Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::mute_override(node, true),
                    remove: false,
                },
                Some(true) => Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::mute_override(node, false),
                    remove: false,
                },
                Some(false) => Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::mute_override(node, false),
                    remove: true,
                },
            };
            let out = app.run_or_banner(action);
            if let Some(rad) = menus::build_section_mutes_radial(app.doc.project(), section, anchor)
            {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::ClearSectionMutes(section) => {
            let to_clear: Vec<NodeId> = app
                .doc
                .project()
                .graph
                .node(section)
                .map(|n| match &n.body {
                    NodeBody::Section(sec) => sec
                        .deltas
                        .iter()
                        .filter_map(|d| match *d {
                            SectionDelta::MuteOverride { node, .. } => Some(node),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                })
                .unwrap_or_default();
            let actions = to_clear
                .into_iter()
                .map(|node| Action::SetSectionDelta {
                    section,
                    delta: SectionDelta::mute_override(node, false),
                    remove: true,
                })
                .collect();
            let out = app.run_or_banner(Action::Transaction { actions });
            if let Some(rad) = menus::build_section_mutes_radial(app.doc.project(), section, anchor)
            {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::OpenNoteLocks { node, step, pitch } => {
            if let Some(rad) = menus::build_note_locks_radial(
                app.doc.project(),
                node,
                step,
                pitch,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            app.empty_outcome()
        }
        RadialEffect::AddNoteLock {
            node,
            step,
            pitch,
            target,
        } => {
            let cur = app.read_param_norm(target).unwrap_or(0.5);
            let out = app.run_or_banner(Action::SetNoteParamLock {
                node,
                step,
                pitch: Some(pitch),
                target,
                norm: Some(cur),
            });
            if let Some(rad) = menus::build_note_locks_radial(
                app.doc.project(),
                node,
                step,
                pitch,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::ClearNoteLocks { node, step, pitch } => {
            let targets: Vec<ParamTarget> = app
                .doc
                .project()
                .graph
                .node(node)
                .and_then(|n| match &n.body {
                    NodeBody::Notes(ns) => ns
                        .events
                        .iter()
                        .find(|ev| ev.step_index() == step && ev.primary_pitch() == pitch)
                        .or_else(|| ns.events.iter().find(|ev| ev.step_index() == step))
                        .map(|ev| ev.locks.iter().map(|&(t, _)| t).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            let actions = targets
                .into_iter()
                .map(|target| Action::SetNoteParamLock {
                    node,
                    step,
                    pitch: Some(pitch),
                    target,
                    norm: None,
                })
                .collect();
            let out = app.run_or_banner(Action::Transaction { actions });
            if let Some(rad) = menus::build_note_locks_radial(
                app.doc.project(),
                node,
                step,
                pitch,
                app.nav.last_sculpted_param,
                anchor,
            ) {
                app.modals.open_radial(rad);
            }
            out
        }
        RadialEffect::GroupToggleFold(gid) => app.toggle_group_fold_and_step_out(gid),
        RadialEffect::GroupWrap { scope, label } => {
            let members = collect_group_wrap_members(app, &scope);
            app.run_or_banner(Action::WrapGroup {
                name: label.to_string(),
                scope,
                members,
            })
        }
        RadialEffect::GroupToggleNeighborMember { group, member } => {
            let Some(g) = app.doc.project().graph.group(group) else {
                return app.empty_outcome();
            };
            let mut members = g.members.clone();
            if !members.remove(&member) {
                members.insert(member);
            }
            app.run_or_banner(Action::SetGroupMembers { group, members })
        }
        RadialEffect::GroupUnwrap(gid) => app.run_or_banner(Action::UnwrapGroup { group: gid }),
        RadialEffect::CueSection { section, pass } => {
            app.run_or_banner(Action::CueSection { section, pass })
        }
        RadialEffect::TransportTogglePlay => app.run_or_banner(Action::SetPlay {
            playing: !app.transport.playing,
        }),
        RadialEffect::TransportToggleVamp => app.run_or_banner(Action::SetVamp {
            enabled: !app.transport.vamp,
        }),
        RadialEffect::TransportToggleFollow => app.run_or_banner(Action::SetFollow {
            enabled: !app.transport.follow,
        }),
        RadialEffect::TransportToggleAudition => app.toggle_focused_audition(),
        RadialEffect::TransportToggleRecord => {
            app.run_or_banner(Action::ToggleAudioRecord { armed: None })
        }
        RadialEffect::ToggleNodeMute(node) => {
            let muted = app.doc.project().graph.node(node).is_some_and(|n| n.muted);
            app.run_or_banner(Action::SetNodeMute {
                node,
                muted: !muted,
            })
        }
        RadialEffect::ToggleNodeSolo(node) => {
            let solo = app.doc.project().graph.node(node).is_some_and(|n| n.solo);
            app.run_or_banner(Action::SetNodeSolo { node, solo: !solo })
        }
        RadialEffect::ToggleWireMute(wire) => {
            let Some(w) = app.doc.project().graph.wire(wire).copied() else {
                return app.empty_outcome();
            };
            app.run_or_banner(Action::UpdateWire {
                wire,
                payload: w.payload,
                muted: Some(!w.muted),
            })
        }
        RadialEffect::ToggleSendPrePost { bus, wire } => {
            execute_toggle_send_pre_post(app, bus, wire)
        }
        RadialEffect::CreateBusAuxSend { bus, return_bus } => {
            execute_create_bus_aux_send(app, bus, return_bus)
        }
        RadialEffect::ClearAudioClips => app.run_or_banner(Action::ClearClips),
        RadialEffect::AuditionSpecificNode(node) => {
            let next = if app.transport.audition_node == Some(node) {
                None
            } else {
                Some(node)
            };
            app.run_or_banner(Action::AuditionNode { node: next })
        }
        RadialEffect::SampleProcessOp { node, op } => app.run_or_banner(Action::ProcessSample {
            node,
            operation: op,
        }),
        RadialEffect::PhraseApplyVoicing { node, tick, op } => {
            let scale = app
                .doc
                .project()
                .resolve_section(app.nav.active_section)
                .map(|r| r.scale)
                .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
            let Some(NodeBody::Notes(ns)) = app.doc.project().graph.node(node).map(|n| &n.body)
            else {
                return app.empty_outcome();
            };
            let Some(act) = crate::lens::apply_phrase_voicing_op(
                ns,
                node,
                tick,
                app.lens.phrase_cursor_midi,
                app.lens.phrase_grid_ticks,
                &scale,
                op,
            ) else {
                return app.empty_outcome();
            };
            app.run_or_banner(act)
        }
        RadialEffect::PhraseSplitTuplet {
            node,
            tick,
            divisor,
        } => {
            let scale = app
                .doc
                .project()
                .resolve_section(app.nav.active_section)
                .map(|r| r.scale)
                .unwrap_or_else(|_| app.doc.project().meta.scale.clone());
            let time_sig = app
                .doc
                .project()
                .resolve_section(app.nav.active_section)
                .map_or(app.doc.project().meta.time_signature, |r| r.time_signature);
            let Some(NodeBody::Notes(ns)) =
                app.doc.project().graph.node(node).map(|n| n.body.clone())
            else {
                return app.empty_outcome();
            };
            let total_ticks = ns.total_ticks(time_sig);
            app.lens.phrase_cursor_tick = tick;
            match crate::lens::apply_phrase_tuplet_split(
                &mut app.lens,
                &ns,
                node,
                &scale,
                total_ticks,
                divisor,
            ) {
                crate::lens::LensKeyOutcome::DispatchAction(act) => app.run_or_banner(act),
                crate::lens::LensKeyOutcome::StatusToast(msg) => {
                    app.set_status_toast(msg, DEFAULT_TOAST_TTL_SECS);
                    app.empty_outcome()
                }
                _ => app.empty_outcome(),
            }
        }
        RadialEffect::PhraseTieMerge { node, tick } => {
            let time_sig = app
                .doc
                .project()
                .resolve_section(app.nav.active_section)
                .map_or(app.doc.project().meta.time_signature, |r| r.time_signature);
            let Some(NodeBody::Notes(ns)) =
                app.doc.project().graph.node(node).map(|n| n.body.clone())
            else {
                return app.empty_outcome();
            };
            let total_ticks = ns.total_ticks(time_sig);
            app.lens.phrase_cursor_tick = tick;
            match crate::lens::apply_phrase_tie_merge(&mut app.lens, &ns, node, total_ticks) {
                crate::lens::LensKeyOutcome::DispatchAction(act) => app.run_or_banner(act),
                crate::lens::LensKeyOutcome::StatusToast(msg) => {
                    app.set_status_toast(msg, DEFAULT_TOAST_TTL_SECS);
                    app.empty_outcome()
                }
                _ => app.empty_outcome(),
            }
        }
        RadialEffect::PhraseClearNote { node, tick } => {
            let Some(NodeBody::Notes(ns)) = app.doc.project().graph.node(node).map(|n| &n.body)
            else {
                return app.empty_outcome();
            };
            if let Some(idx) = crate::lens::find_focused_span_index(ns, tick) {
                let mut events = ns.events.clone();
                events.remove(idx);
                app.run_or_banner(Action::SetNotesEvents {
                    node,
                    events,
                    coalesce_step: None,
                })
            } else {
                app.empty_outcome()
            }
        }
        RadialEffect::OrbitActivatePart { section, part } => {
            execute_orbit_activate_part(app, section, part)
        }
        RadialEffect::OrbitSwapPart {
            section,
            old_part,
            new_part,
        } => {
            let mut out = execute_orbit_remove_part(app, section, old_part);
            out.merge(execute_orbit_activate_part(app, section, new_part));
            out
        }
        RadialEffect::OrbitRemovePart { section, part } => {
            execute_orbit_remove_part(app, section, part)
        }
        RadialEffect::OrbitSpawnPart {
            section,
            name,
            body,
        } => execute_orbit_spawn_part(app, section, name, body),
        RadialEffect::SplitAddZoneTarget { split, target } => {
            execute_split_add_zone_target(app, split, target)
        }
        RadialEffect::SplitSpawnPadZone { split, is_sampler } => {
            execute_split_spawn_pad_zone(app, split, is_sampler)
        }
        RadialEffect::TonnetzFlip(op) => super::execute_tonnetz_flip(app, op),
        RadialEffect::ClearMoonPins => {
            app.starfield.pinned_params.clear();
            app.set_status_toast(
                "Cleared user-pinned Corner Moon parameters",
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::ForkFilterGroove { filter_node } => {
            app.run_or_banner(Action::ForkFilterGroove { filter_node })
        }
        RadialEffect::FreezeNode(node) => app.run_or_banner(Action::FreezeNode { node }),
    }
}

pub(crate) fn collect_group_wrap_members(app: &App, scope: &GroupScope) -> BTreeSet<NodeId> {
    let seed = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
    let mut members = BTreeSet::new();
    let is_voice_scope = matches!(scope, GroupScope::Poly { .. });
    if !is_voice_scope {
        members.insert(app.nav.center_id);
        members.insert(seed);
        return members;
    }

    let allowed = |nid: NodeId| -> bool {
        app.doc.project().graph.node(nid).is_some_and(|n| {
            n.group.is_none()
                && matches!(
                    n.body,
                    NodeBody::Vco(_)
                        | NodeBody::Sampler(_)
                        | NodeBody::Noise(_)
                        | NodeBody::Env(_)
                        | NodeBody::Lfo(_)
                        | NodeBody::Filter(_)
                        | NodeBody::Drive(_)
                        | NodeBody::LoFi(_)
                        | NodeBody::Resonator(_)
                        | NodeBody::Vca(_)
                )
        })
    };
    if !allowed(seed) {
        members.insert(seed);
        return members;
    }
    let mut queue = vec![seed];
    members.insert(seed);
    while let Some(cur) = queue.pop() {
        for w in app.doc.project().graph.wires().values() {
            let nb = if w.from.0 == cur {
                Some(w.to.0)
            } else if w.to.0 == cur {
                Some(w.from.0)
            } else {
                None
            };
            if let Some(nb) = nb {
                if members.len() < MAX_MODULES_PER_ZONE && allowed(nb) && members.insert(nb) {
                    queue.push(nb);
                }
            }
        }
    }
    members
}

fn spawn_starter_rig(app: &mut App, hub: NodeId, rig: StarterRigKind) -> AppOutcome {
    let section_id = if app
        .doc
        .project()
        .graph
        .node(hub)
        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
    {
        hub
    } else {
        app.nav.active_section
    };

    let res = app.doc.commit("Spawn Starter Rig", None, |p, _| {
        insert_starter_rig_into_project(p, section_id, rig)
    });

    match res {
        Ok(primary_node) => {
            app.commit_center(primary_node);
            let label = starter_rig_label(rig);
            app.set_status_toast(
                format!("Spawned starter rig: {label}"),
                DEFAULT_TOAST_TTL_SECS,
            );
            let mut out = app.empty_outcome();
            out.created_node = Some(primary_node);
            out.non_param_mutation = true;
            out
        }
        Err(e) => {
            app.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
            app.empty_outcome()
        }
    }
}

fn execute_toggle_send_pre_post(
    app: &mut App,
    _bus_id: NodeId,
    wire_id: cadence_core::graph::WireId,
) -> AppOutcome {
    let Some(w) = app.doc.project().graph.wire(wire_id).copied() else {
        return app.empty_outcome();
    };
    let now_pre = !w.pre_fader;
    let out = app.run_or_banner(Action::SetWirePreFader {
        wire: wire_id,
        pre_fader: now_pre,
    });
    app.set_status_toast(
        if now_pre {
            "Aux Send: Pre-Fader"
        } else {
            "Aux Send: Post-Fader"
        },
        DEFAULT_TOAST_TTL_SECS,
    );
    out
}

fn execute_create_bus_aux_send(
    app: &mut App,
    bus_id: NodeId,
    return_bus: Option<NodeId>,
) -> AppOutcome {
    if let Some(ret_id) = return_bus {
        return app.run_or_banner(Action::ConnectWire {
            from: (bus_id, OutPort::Out),
            to: (ret_id, InPort::AudioIn),
            payload: WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.35,
                range: None,
                curve: cadence_core::graph::WireCurve::Linear,
            },
        });
    }
    let res = app.doc.commit("Create Aux Return Send", None, |p, _| {
        let master = p
            .graph
            .master_bus_id()
            .ok_or_else(|| anyhow::anyhow!("Project has no Master Bus"))?;
        let ret = p.graph.insert_node(
            "Aux Return",
            NodeBody::Bus(BusSpec {
                gain: 0.45,
                ..BusSpec::aux_return()
            }),
        )?;
        let rev = p.graph.insert_node(
            "Aux Reverb",
            NodeBody::Reverb(cadence_core::mixer::ReverbPatch::default()),
        )?;
        p.graph.connect_wire(
            (ret, OutPort::Out),
            (rev, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        p.graph.connect_wire(
            (rev, OutPort::Out),
            (master, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        let wid = p.graph.connect_wire(
            (bus_id, OutPort::Out),
            (ret, InPort::AudioIn),
            WirePayload::Signal {
                mode: cadence_core::graph::CombineMode::Add,
                amount: 0.35,
                range: None,
                curve: cadence_core::graph::WireCurve::Linear,
            },
        )?;
        Ok((ret, wid))
    });
    match res {
        Ok((ret, wid)) => {
            let mut out = app.empty_outcome();
            out.created_node = Some(ret);
            out.created_wire = Some(wid);
            out.non_param_mutation = true;
            app.set_status_toast("Created Aux Return + Reverb Send", DEFAULT_TOAST_TTL_SECS);
            out
        }
        Err(e) => {
            app.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
            app.empty_outcome()
        }
    }
}

fn execute_orbit_activate_part(app: &mut App, section: NodeId, part: NodeId) -> AppOutcome {
    let action = activate_orbit_part_action(app.doc.project(), section, part);
    app.run_or_banner(action)
}

fn execute_orbit_remove_part(app: &mut App, section: NodeId, part: NodeId) -> AppOutcome {
    if section_inherits_active_part(app.doc.project(), section, part) {
        return app.run_or_banner(Action::SetSectionActivation {
            section,
            target: part,
            pass: None,
            activation: Some(ActivationSpec::suppressed()),
        });
    }
    if let Some(wid) = app
        .doc
        .project()
        .graph
        .find_activation_wire(section, part, None)
    {
        return app.run_or_banner(Action::DisconnectWire { wire: wid });
    }
    app.run_or_banner(Action::SetSectionActivation {
        section,
        target: part,
        pass: None,
        activation: Some(ActivationSpec::suppressed()),
    })
}

fn execute_orbit_spawn_part(
    app: &mut App,
    section: NodeId,
    name: &'static str,
    body: NodeBody,
) -> AppOutcome {
    let res = app.doc.commit("Spawn Section Part", None, |p, _| {
        let pid = p.graph.insert_node(name, body)?;
        p.graph.connect_wire(
            (section, OutPort::Activate),
            (pid, InPort::ScoreActivate),
            WirePayload::activate_default(),
        )?;
        Ok(pid)
    });
    match res {
        Ok(pid) => {
            let mut out = app.empty_outcome();
            out.created_node = Some(pid);
            out.non_param_mutation = true;
            app.set_status_toast(
                format!("Spawned & activated {name}"),
                DEFAULT_TOAST_TTL_SECS,
            );
            out
        }
        Err(e) => {
            app.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
            app.empty_outcome()
        }
    }
}

fn next_available_split_pad_midi(project: &cadence_core::graph::Project, split: NodeId) -> u8 {
    let mut used = BTreeSet::new();
    for w in project.graph.wires().values() {
        if w.from.0 == split {
            if let WirePayload::Events(r) = &w.payload {
                for m in r.low_midi..=r.high_midi {
                    used.insert(m);
                }
            }
        }
    }
    (36u8..=84).find(|m| !used.contains(m)).unwrap_or(36)
}

fn execute_split_add_zone_target(app: &mut App, split: NodeId, target: NodeId) -> AppOutcome {
    let midi = next_available_split_pad_midi(app.doc.project(), split);
    app.run_or_banner(Action::ConnectWire {
        from: (split, OutPort::Out),
        to: (target, InPort::Events),
        payload: WirePayload::Events(EventRoute::single_pad(midi)),
    })
}

fn execute_split_spawn_pad_zone(app: &mut App, split: NodeId, is_sampler: bool) -> AppOutcome {
    let midi = next_available_split_pad_midi(app.doc.project(), split);
    let res = app.doc.commit("Spawn Split Pad Zone", None, |p, _| {
        let sink = p
            .graph
            .nodes()
            .values()
            .find_map(|n| match &n.body {
                NodeBody::Bus(b) if b.role == cadence_core::graph::BusRole::Group => Some(n.id),
                _ => None,
            })
            .or_else(|| p.graph.master_bus_id())
            .ok_or_else(|| anyhow::anyhow!("No audio destination bus found"))?;
        let pad_id = if is_sampler {
            p.graph
                .insert_node("Pad Sampler", NodeBody::Sampler(SamplerModule::default()))?
        } else {
            p.graph
                .insert_node("Pad Synth", NodeBody::Vco(VcoModule::default()))?
        };
        let wid = p.graph.connect_wire(
            (split, OutPort::Out),
            (pad_id, InPort::Events),
            WirePayload::Events(EventRoute::single_pad(midi).with_root_override(Some(midi))),
        )?;
        p.graph.connect_wire(
            (pad_id, OutPort::Out),
            (sink, InPort::AudioIn),
            WirePayload::signal_default(),
        )?;
        Ok((pad_id, wid))
    });
    match res {
        Ok((pad_id, wid)) => {
            let mut out = app.empty_outcome();
            out.created_node = Some(pad_id);
            out.created_wire = Some(wid);
            out.non_param_mutation = true;
            app.set_status_toast(
                format!(
                    "Added {} zone ({})",
                    if is_sampler { "Sampler" } else { "Synth" },
                    cadence_core::music::note_name(midi)
                ),
                DEFAULT_TOAST_TTL_SECS,
            );
            out
        }
        Err(e) => {
            app.set_status_toast(format!("{e:#}"), DEFAULT_TOAST_TTL_SECS);
            app.empty_outcome()
        }
    }
}
