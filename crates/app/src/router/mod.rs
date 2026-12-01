//! Modal keyboard priority router (`Space` -> `Sheet` -> `Radial` -> `Attach` ->
//! `Jam HUD` -> `Leaf Drawer` -> `Cluster`) decomposed across `radial_exec`,
//! `sheet_exec`, and `leaf_jam_exec`.

pub mod leaf_jam_exec;
pub mod radial_exec;
pub mod sheet_exec;

use crate::action::{Action, AppOutcome};
use crate::authoring::{infer_best_connection, plan_cord_plug};
use crate::cluster::{ClusterSolver, FocusPane};
use crate::keys::{normalize_shifted_key, DecodedKey, KeyCode, KeyEventKind};
use crate::radial::{global_menus, menus, topology_menus, SheetRequest};
use crate::App;
use cadence_core::graph::{ClusterEndpoint, GroupId, NodeId};

pub fn dispatch_decoded_key(app: &mut App, decoded: DecodedKey) -> AppOutcome {
    let raw = decoded.event;
    if raw.kind == KeyEventKind::Release {
        return if app.jam.is_open() {
            leaf_jam_exec::route_jam(app, raw, decoded.sustain)
        } else {
            app.empty_outcome()
        };
    }

    let key = normalize_shifted_key(raw);

    if key.is_ctrl_shift_j() {
        let cmds = app.jam.toggle();
        return app.outcome_with_commands(cmds);
    }

    if key.is_space() {
        let text_blocked = app.radial.as_ref().is_some_and(|r| r.is_value_entry_open())
            || app
                .sheet
                .as_ref()
                .is_some_and(|s| s.blocks_space_transport());
        if !text_blocked {
            let next = !app.transport.playing;
            return app.run_or_banner(Action::SetPlay { playing: next });
        }
    }

    if app.sheet.is_some() {
        return sheet_exec::route_sheet(app, key);
    }

    if app.radial.is_some() {
        return radial_exec::route_radial(app, key);
    }

    if app.nav.pending_attach {
        app.nav.pending_attach = false;
        if let Some(dir) = key.compass_roam() {
            let solved =
                ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
            app.radial = topology_menus::build_attach_sector_radial(
                app.doc.project(),
                app.nav.center_id,
                dir,
                crate::view::RadialAnchor::Cluster(solved.hub.rect.port_anchor(dir)),
            );
        }
        return app.empty_outcome();
    }

    if app.jam.is_open() {
        let out = leaf_jam_exec::route_jam(app, key, decoded.sustain);
        if !out.commands.is_empty() || !app.jam.is_open() {
            return out;
        }
        if !matches!(key.plain_char(), Some('t' | 'u' | 'U' | ':' | '?')) {
            return out;
        }
    }

    if app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer {
        if let Some(out) = leaf_jam_exec::route_leaf(app, key) {
            return out;
        }
    }

    route_cluster(app, key)
}

fn route_cluster(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    let solved = ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);

    if let Some(dir) = key.compass_roam() {
        app.nav.roam(dir, &solved);
        return app.empty_outcome();
    }

    if let Some(dir) = key.compass_commit() {
        let target_ep = match solved.locate(app.nav.focus) {
            Some((Some(cur_dir), _)) if cur_dir == dir => Some(app.nav.focus),
            _ => solved.sector_cards(dir).first().map(|c| c.endpoint),
        };
        return match target_ep {
            Some(ep) => commit_cluster_endpoint(app, ep),
            None => app.empty_outcome(),
        };
    }

    match key.code {
        KeyCode::Enter => {
            if app.nav.focus != solved.hub.endpoint {
                return commit_cluster_endpoint(app, app.nav.focus);
            }
            toggle_hub_drawer(app);
            return app.empty_outcome();
        }
        KeyCode::Backspace => {
            app.nav.pop_history(app.doc.project());
            return app.empty_outcome();
        }
        KeyCode::Tab => {
            if app.leaf.is_open() {
                app.nav.focus_pane = FocusPane::Drawer;
            }
            return app.empty_outcome();
        }
        _ => {}
    }

    let Some(ch) = key.plain_char() else {
        return app.empty_outcome();
    };
    let anchor = crate::view::RadialAnchor::Cluster(
        solved
            .all_cards()
            .into_iter()
            .find(|c| c.endpoint == app.nav.focus)
            .map_or_else(|| solved.hub.rect.center(), |c| c.rect.center()),
    );

    match ch {
        ';' => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        'o' => {
            toggle_hub_drawer(app);
            app.empty_outcome()
        }
        'f' => {
            app.radial = Some(menus::build_flash_radial(app.doc.project(), &solved, false));
            app.empty_outcome()
        }
        'e' => {
            app.radial = match app.nav.focus {
                ClusterEndpoint::Node(nid) => menus::build_node_sculpt_radial(
                    app.doc.project(),
                    nid,
                    anchor,
                    app.nav.last_sculpted_param,
                ),
                ClusterEndpoint::FoldedGroup(gid) => {
                    menus::build_folded_group_sculpt_radial(app.doc.project(), gid, anchor)
                }
            };
            app.empty_outcome()
        }
        'w' => {
            if app.nav.focus != solved.hub.endpoint {
                if let Some(sw) = solved.wire_for_neighbor(app.nav.focus) {
                    app.radial = topology_menus::build_wire_sculpt_radial(
                        app.doc.project(),
                        sw.primary_wire,
                        sw.midpoint,
                    );
                }
            } else {
                app.radial = Some(topology_menus::build_hub_wire_picker_radial(
                    app.doc.project(),
                    app.nav.center_id,
                    anchor,
                ));
            }
            app.empty_outcome()
        }
        'i' => {
            let target_wire = if app.nav.focus != solved.hub.endpoint {
                solved.wire_for_neighbor(app.nav.focus)
            } else {
                solved.wires.first()
            };
            if let Some(sw) = target_wire {
                app.radial = topology_menus::build_splice_radial(
                    app.doc.project(),
                    sw.primary_wire,
                    sw.midpoint,
                );
            }
            app.empty_outcome()
        }
        'a' => {
            app.nav.pending_attach = true;
            app.empty_outcome()
        }
        'z' => {
            app.radial = Some(global_menus::build_group_radial(
                app.doc.project(),
                app.nav.center_id,
                app.nav.focus,
                app.nav.last_sculpted_param,
                anchor,
            ));
            app.empty_outcome()
        }
        'g' => {
            app.radial = Some(global_menus::build_go_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        'c' => {
            app.radial = Some(global_menus::build_cue_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        't' => {
            app.radial = Some(global_menus::build_transport_radial(
                crate::view::RadialAnchor::Cluster(solved.hub.rect.center()),
            ));
            app.empty_outcome()
        }
        'm' => toggle_endpoint_flag(app, app.nav.focus, true),
        's' => toggle_endpoint_flag(app, app.nav.focus, false),
        'y' => {
            if let Err(e) = app.authoring.yank_cord(app.doc.project(), app.nav.focus) {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        'p' => {
            let Some(src) = app.authoring.cord_source else {
                return app.empty_outcome();
            };
            match plan_cord_plug(
                app.doc.project(),
                src,
                app.nav.focus,
                app.nav.last_sculpted_param,
            ) {
                Ok(actions) => app.run_or_banner(Action::Transaction { actions }),
                Err(e) => {
                    app.status = Some(format!("{e:#}"));
                    app.empty_outcome()
                }
            }
        }
        'Y' => {
            if let Err(e) = app
                .authoring
                .yank_blueprint(app.doc.project(), app.nav.focus)
            {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        'P' => paste_yanked_blueprint(app),
        'x' => match solved.wire_for_neighbor(app.nav.focus) {
            Some(sw) => app.run_or_banner(Action::DisconnectWire {
                wire: sw.primary_wire,
            }),
            None => app.empty_outcome(),
        },
        'X' => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            let fallback = solved
                .west
                .first()
                .or_else(|| solved.east.first())
                .and_then(|c| c.endpoint.as_node());
            let out = app.run_or_banner(Action::DissolveNode { node: nid });
            if let Some(next_center) = fallback.filter(|_| nid == app.nav.center_id) {
                app.nav.commit_node(next_center, app.doc.project());
            }
            out
        }
        'u' => app.run_or_banner(Action::Undo),
        'U' => app.run_or_banner(Action::Redo),
        ':' => {
            app.open_sheet_request(SheetRequest::CommandPalette);
            app.empty_outcome()
        }
        '?' => {
            app.open_sheet_request(SheetRequest::Help);
            app.empty_outcome()
        }
        _ => app.empty_outcome(),
    }
}

fn toggle_hub_drawer(app: &mut App) {
    if app.leaf.is_open() {
        app.leaf.close();
        app.nav.focus_pane = FocusPane::Cluster;
    } else {
        app.leaf.open_for_hub();
        app.nav.focus_pane = FocusPane::Drawer;
    }
}

pub(crate) fn commit_cluster_endpoint(app: &mut App, endpoint: ClusterEndpoint) -> AppOutcome {
    match endpoint {
        ClusterEndpoint::Node(nid) => {
            app.nav.commit_node(nid, app.doc.project());
            app.empty_outcome()
        }
        ClusterEndpoint::FoldedGroup(gid) => {
            let is_folded = app.doc.project().graph.group(gid).is_some_and(|g| g.folded);
            if is_folded {
                let out = app.run_or_banner(Action::ToggleGroupFold { group: gid });
                if let Some(primary) =
                    ClusterSolver::primary_group_member(&app.doc.project().graph, gid)
                {
                    app.nav.commit_node(primary, app.doc.project());
                }
                out
            } else {
                let out = app.run_or_banner(Action::ToggleGroupFold { group: gid });
                step_outside_folded_group(app, gid);
                out
            }
        }
    }
}

pub(crate) fn step_outside_folded_group(app: &mut App, gid: GroupId) {
    let ext = app
        .doc
        .project()
        .graph
        .wires()
        .values()
        .find_map(|w| {
            let f_in = app.doc.project().graph.node(w.from.0)?.group == Some(gid);
            let t_in = app.doc.project().graph.node(w.to.0)?.group == Some(gid);
            if f_in && !t_in {
                Some(w.to.0)
            } else if t_in && !f_in {
                Some(w.from.0)
            } else {
                None
            }
        })
        .or_else(|| app.doc.project().graph.master_bus_id());
    if let Some(outside) = ext {
        app.nav.commit_node(outside, app.doc.project());
        app.nav.focus = ClusterEndpoint::FoldedGroup(gid);
    }
}

fn toggle_endpoint_flag(app: &mut App, endpoint: ClusterEndpoint, is_mute: bool) -> AppOutcome {
    match endpoint {
        ClusterEndpoint::Node(nid) => {
            let Some(node) = app.doc.project().graph.node(nid) else {
                return app.empty_outcome();
            };
            if is_mute {
                app.run_or_banner(Action::SetNodeMute {
                    node: nid,
                    muted: !node.muted,
                })
            } else {
                app.run_or_banner(Action::SetNodeSolo {
                    node: nid,
                    solo: !node.solo,
                })
            }
        }
        ClusterEndpoint::FoldedGroup(gid) => {
            let Some(group) = app.doc.project().graph.group(gid) else {
                return app.empty_outcome();
            };
            let members: Vec<NodeId> = group.members.iter().copied().collect();
            let next_val = !members.iter().all(|&m| {
                app.doc
                    .project()
                    .graph
                    .node(m)
                    .is_some_and(|n| if is_mute { n.muted } else { n.solo })
            });
            let actions = members
                .into_iter()
                .map(|m| {
                    if is_mute {
                        Action::SetNodeMute {
                            node: m,
                            muted: next_val,
                        }
                    } else {
                        Action::SetNodeSolo {
                            node: m,
                            solo: next_val,
                        }
                    }
                })
                .collect();
            app.run_or_banner(Action::Transaction { actions })
        }
    }
}

fn paste_yanked_blueprint(app: &mut App) -> AppOutcome {
    let Some(preset) = app.authoring.blueprint.clone() else {
        return app.empty_outcome();
    };
    let attach_to = app.nav.focus.as_node().zip(preset.exit_port).and_then(
        |(dst_id, (exit_nid, exit_port))| {
            let exit_body = &preset.graph.node(exit_nid)?.body;
            let dst_body = &app.doc.project().graph.node(dst_id)?.body;
            let (_, in_port, _) = infer_best_connection(
                exit_body,
                (exit_nid, exit_port),
                dst_body,
                dst_id,
                app.nav.last_sculpted_param,
            )
            .ok()?;
            Some((dst_id, in_port))
        },
    );
    app.run_or_banner(Action::InsertPreset { preset, attach_to })
}
