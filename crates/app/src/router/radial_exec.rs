//! Radial-chord session router and `RadialEffect` executor.

use super::commit_cluster_endpoint;
use crate::action::{Action, AppOutcome};
use crate::apply::{live_ops, wire_attached_node_in_graph};
use crate::authoring::plan_cord_plug;
use crate::cluster::{ClusterSolver, FocusPane};
use crate::midi::MidiTarget;
use crate::radial::{
    menus, read_sculpt_norm, topology_menus, PetalRole, RadialEffect, RadialStepOutcome,
    StarterRigKind,
};
use crate::score_walk::resolve_endpoint_audition_target;
use crate::starfield::{solve_starfield, STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::graph::{
    BusSpec, ClusterEndpoint, EventRoute, GroupScope, InPort, NodeBody, NodeId, NoteSpan,
    NotesSpec, OutPort, ParamTarget, PitchSpec, ScoreEdge, SectionDelta, SplitSpec, ValueScale,
    WirePayload, MAX_MODULES_PER_ZONE,
};
use cadence_core::rack::{EnvModule, FilterModule, SamplerModule, VcaModule, VcoModule};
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
            if is_press {
                app.doc.break_coalesce();
            }
            app.empty_outcome()
        }
        RadialStepOutcome::ExpandFlashTwoHop => {
            let solved =
                ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &solved,
                &layout,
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
            match live_ops::write_sculpt_norm(app, target, scale, next) {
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
            let out = match live_ops::reset_sculpt_target(app, target, scale, default_norm) {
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
                .and_then(|norm| live_ops::write_sculpt_norm(app, target, scale, norm))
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

fn execute_radial_effect(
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
            app.leaf.open_console_strip();
            app.nav.focus_pane = FocusPane::Drawer;
            app.empty_outcome()
        }
        RadialEffect::OpenMacroStrip => {
            app.leaf.open_macro_strip();
            app.nav.focus_pane = FocusPane::Drawer;
            app.empty_outcome()
        }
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
            match app.doc.commit("Attach Node", None, |p, _| {
                let nid = p.graph.insert_node(name, body)?;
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
        RadialEffect::DissolveNode(nid) => {
            let solved =
                ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
            let fallback = solved
                .west
                .first()
                .or_else(|| solved.east.first())
                .and_then(|c| c.endpoint.as_node());
            let out = app.run_or_banner(Action::DissolveNode { node: nid });
            if let Some(next_center) = fallback.filter(|_| nid == app.nav.center_id) {
                app.commit_center(next_center);
            }
            app.sanitize_nav();
            out
        }
        RadialEffect::DeleteNode(nid) => {
            let solved =
                ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
            let fallback = solved
                .west
                .first()
                .or_else(|| solved.east.first())
                .and_then(|c| c.endpoint.as_node());
            let out = app.run_or_banner(Action::DeleteNode { node: nid });
            if let Some(next_center) = fallback.filter(|_| nid == app.nav.center_id) {
                app.commit_center(next_center);
            }
            app.sanitize_nav();
            out
        }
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
            if let Some(restored) = app.starfield.pop_all_to_map() {
                app.nav.center_id = restored.center_id;
                app.nav.focus = restored.focus_id;
            }
            let layout = solve_starfield(app.doc.project(), app.nav.active_section, &app.starfield);
            app.starfield
                .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
            app.set_status_toast(
                format!("Starfield Fit ({:.2}×)", app.starfield.cam_zoom),
                DEFAULT_TOAST_TTL_SECS,
            );
            app.empty_outcome()
        }
        RadialEffect::StarfieldZoomOneToOne => {
            // `g 1` pops Lens -> Map cleanly BEFORE resetting zoom to 1.00×.
            if let Some(restored) = app.starfield.pop_all_to_map() {
                app.nav.center_id = restored.center_id;
                app.nav.focus = restored.focus_id;
            }
            app.starfield.zoom_one_to_one();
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
            app.commit_center(nid);
            app.dive_active_lens();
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
        RadialEffect::GroupToggleFold(gid) => {
            let was_folded = app.doc.project().graph.group(gid).is_some_and(|g| g.folded);
            let out = app.run_or_banner(Action::ToggleGroupFold { group: gid });
            if !was_folded
                && app
                    .doc
                    .project()
                    .graph
                    .node(app.nav.center_id)
                    .and_then(|n| n.group)
                    == Some(gid)
            {
                super::step_outside_folded_group(app, gid);
            }
            out
        }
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
        RadialEffect::TransportToggleAudition => {
            let next = if app.transport.audition_node.is_some() {
                None
            } else {
                resolve_endpoint_audition_target(app.doc.project(), app.nav.focus)
                    .or(Some(app.nav.center_id))
            };
            app.run_or_banner(Action::AuditionNode { node: next })
        }
        RadialEffect::TransportToggleRecord => {
            app.run_or_banner(Action::ToggleAudioRecord { armed: None })
        }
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

const STARTER_DRUM_KICK_MIDI: u8 = 36;
const STARTER_DRUM_SNARE_MIDI: u8 = 38;
const STARTER_DRUM_HAT_MIDI: u8 = 42;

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
        let master = p
            .graph
            .master_bus_id()
            .ok_or_else(|| anyhow::anyhow!("Master bus missing"))?;
        match rig {
            StarterRigKind::SynthVoice => {
                let notes = p.graph.insert_node(
                    "Synth Notes",
                    NodeBody::Notes(NotesSpec {
                        length_bars: 1,
                        events: vec![
                            NoteSpan::at_step(0, PitchSpec::Midi(48)),
                            NoteSpan::at_step(4, PitchSpec::Midi(55)),
                            NoteSpan::at_step(8, PitchSpec::Midi(51)),
                            NoteSpan::at_step(12, PitchSpec::Midi(53)),
                        ],
                    }),
                )?;
                let vco = p
                    .graph
                    .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))?;
                let flt = p
                    .graph
                    .insert_node("Lead Filter", NodeBody::Filter(FilterModule::default()))?;
                let env = p
                    .graph
                    .insert_node("Amp Env", NodeBody::Env(EnvModule::default()))?;
                let vca = p
                    .graph
                    .insert_node("Lead VCA", NodeBody::Vca(VcaModule::default()))?;

                p.graph.connect_wire(
                    (section_id, OutPort::Activate),
                    (notes, InPort::ScoreActivate),
                    WirePayload::Activate,
                )?;
                p.graph.connect_wire(
                    (notes, OutPort::Out),
                    (vco, InPort::Events),
                    WirePayload::events_default(),
                )?;
                p.graph.connect_wire(
                    (notes, OutPort::Out),
                    (env, InPort::Events),
                    WirePayload::events_default(),
                )?;
                p.graph.connect_wire(
                    (vco, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                p.graph.connect_wire(
                    (flt, OutPort::Out),
                    (vca, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                p.graph.connect_wire(
                    (env, OutPort::Out),
                    (vca, InPort::Cv),
                    WirePayload::signal_default(),
                )?;
                p.graph.connect_wire(
                    (vca, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                Ok(notes)
            }
            StarterRigKind::SamplerVoice => {
                let notes = p.graph.insert_node(
                    "Sampler Notes",
                    NodeBody::Notes(NotesSpec {
                        length_bars: 1,
                        events: vec![
                            NoteSpan::at_step(0, PitchSpec::Midi(60)),
                            NoteSpan::at_step(8, PitchSpec::Midi(60)),
                        ],
                    }),
                )?;
                let sampler = p
                    .graph
                    .insert_node("Sampler", NodeBody::Sampler(SamplerModule::default()))?;
                let flt = p
                    .graph
                    .insert_node("Sampler Filter", NodeBody::Filter(FilterModule::default()))?;
                p.graph.connect_wire(
                    (section_id, OutPort::Activate),
                    (notes, InPort::ScoreActivate),
                    WirePayload::Activate,
                )?;
                p.graph.connect_wire(
                    (notes, OutPort::Out),
                    (sampler, InPort::Events),
                    WirePayload::events_default(),
                )?;
                p.graph.connect_wire(
                    (sampler, OutPort::Out),
                    (flt, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                p.graph.connect_wire(
                    (flt, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                Ok(sampler)
            }
            StarterRigKind::DrumKit => {
                let notes = p.graph.insert_node(
                    "Drum Pattern",
                    NodeBody::Notes(NotesSpec {
                        length_bars: 1,
                        events: vec![
                            NoteSpan::at_step(0, PitchSpec::Midi(STARTER_DRUM_KICK_MIDI)),
                            NoteSpan::at_step(4, PitchSpec::Midi(STARTER_DRUM_SNARE_MIDI)),
                            NoteSpan::at_step(8, PitchSpec::Midi(STARTER_DRUM_KICK_MIDI)),
                            NoteSpan::at_step(12, PitchSpec::Midi(STARTER_DRUM_SNARE_MIDI)),
                            NoteSpan::at_step(2, PitchSpec::Midi(STARTER_DRUM_HAT_MIDI)),
                            NoteSpan::at_step(6, PitchSpec::Midi(STARTER_DRUM_HAT_MIDI)),
                            NoteSpan::at_step(10, PitchSpec::Midi(STARTER_DRUM_HAT_MIDI)),
                            NoteSpan::at_step(14, PitchSpec::Midi(STARTER_DRUM_HAT_MIDI)),
                        ],
                    }),
                )?;
                let split = p
                    .graph
                    .insert_node("Drum Kit", NodeBody::Split(SplitSpec::default()))?;
                let kick = p
                    .graph
                    .insert_node("Kick", NodeBody::Sampler(SamplerModule::default()))?;
                let snare = p
                    .graph
                    .insert_node("Snare", NodeBody::Sampler(SamplerModule::default()))?;
                let hat = p
                    .graph
                    .insert_node("Hat", NodeBody::Sampler(SamplerModule::default()))?;
                let bus = p
                    .graph
                    .insert_node("Drums Bus", NodeBody::Bus(BusSpec::group()))?;

                p.graph.connect_wire(
                    (section_id, OutPort::Activate),
                    (notes, InPort::ScoreActivate),
                    WirePayload::Activate,
                )?;
                p.graph.connect_wire(
                    (notes, OutPort::Out),
                    (split, InPort::Events),
                    WirePayload::events_default(),
                )?;
                for (dst, midi) in [
                    (kick, STARTER_DRUM_KICK_MIDI),
                    (snare, STARTER_DRUM_SNARE_MIDI),
                    (hat, STARTER_DRUM_HAT_MIDI),
                ] {
                    p.graph.connect_wire(
                        (split, OutPort::Out),
                        (dst, InPort::Events),
                        WirePayload::Events(EventRoute {
                            low_midi: midi,
                            high_midi: midi,
                            ..EventRoute::default()
                        }),
                    )?;
                    p.graph.connect_wire(
                        (dst, OutPort::Out),
                        (bus, InPort::AudioIn),
                        WirePayload::signal_default(),
                    )?;
                }
                p.graph.connect_wire(
                    (bus, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )?;
                Ok(split)
            }
        }
    });

    match res {
        Ok(primary_node) => {
            app.commit_center(primary_node);
            let label = match rig {
                StarterRigKind::SynthVoice => "Synth Voice",
                StarterRigKind::SamplerVoice => "Sampler Voice",
                StarterRigKind::DrumKit => "Drum Kit",
            };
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
