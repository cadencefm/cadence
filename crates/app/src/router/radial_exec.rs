//! Radial-chord session router and `RadialEffect` executor.

use super::commit_cluster_endpoint;
use crate::action::{Action, AppOutcome};
use crate::apply::{live_ops, wire_attached_node_in_graph};
use crate::authoring::plan_cord_plug;
use crate::cluster::{ClusterSolver, FocusPane};
use crate::midi::MidiTarget;
use crate::radial::{menus, read_sculpt_norm, PetalRole, RadialEffect, RadialStepOutcome};
use crate::score_walk::resolve_endpoint_audition_target;
use crate::App;
use cadence_core::graph::{
    ClusterEndpoint, GroupScope, InPort, NodeBody, NodeId, OutPort, ParamTarget, SectionDelta,
    ValueScale, WirePayload, MAX_MODULES_PER_ZONE,
};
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
            app.modals
                .open_radial(menus::build_flash_radial(app.doc.project(), &solved, true));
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
                app.nav.commit_node(new_id, app.doc.project());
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
                    app.nav.focus = ClusterEndpoint::Node(nid);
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
        RadialEffect::DeleteNode(nid) => app.run_or_banner(Action::DeleteNode { node: nid }),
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
