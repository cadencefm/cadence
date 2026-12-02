//! Modal keyboard priority router (`Confirm` -> `Sheet` -> `Radial` -> `Attach` ->
//! `Jam HUD` -> `Leaf Drawer` -> `Cluster`) backed by the single declarative
//! [`crate::commands`] registry.

pub mod leaf_jam_exec;
pub mod radial_exec;
pub mod sheet_exec;

use crate::action::{Action, AppOutcome};
use crate::cluster::{ClusterSolver, FocusPane};
use crate::commands;
use crate::keys::{normalize_shifted_key, DecodedKey, KeyCode, KeyEventKind};
use crate::modal::ActiveOverlay;
use crate::radial::{topology_menus, SheetRequest};
use crate::App;
use cadence_core::graph::{ClusterEndpoint, GroupId};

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

    if key.is_ctrl_shift_p() {
        app.open_sheet_request(SheetRequest::CommandPalette);
        return app.empty_outcome();
    }

    if key.is_space() && !app.modals.blocks_space_transport() {
        if app.audition.is_active() {
            return app.stop_audition();
        }
        let next = !app.transport.playing;
        return app.run_or_banner(Action::SetPlay { playing: next });
    }

    match app.modals.active() {
        Some(ActiveOverlay::Confirm(_)) => return route_confirm(app, key),
        Some(ActiveOverlay::Sheet(_)) => return sheet_exec::route_sheet(app, key),
        Some(ActiveOverlay::Radial(_)) => return radial_exec::route_radial(app, key),
        None => {}
    }

    if app.nav.pending_attach {
        app.nav.pending_attach = false;
        if let Some(dir) = key.compass_roam() {
            let solved =
                ClusterSolver::solve(app.doc.project(), app.nav.center_id, app.nav.active_section);
            if let Some(rad) = topology_menus::build_attach_sector_radial(
                app.doc.project(),
                app.nav.center_id,
                dir,
                crate::view::RadialAnchor::Cluster(solved.hub.rect.port_anchor(dir)),
            ) {
                app.modals.open_radial(rad);
            }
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

    if let Some(intent) = commands::lookup_cluster_command(key) {
        return commands::execute_command_intent(app, intent);
    }
    app.empty_outcome()
}

fn route_confirm(app: &mut App, key: crate::keys::KeyEvent) -> AppOutcome {
    let Some(dialog) = app.modals.take_confirm() else {
        return app.empty_outcome();
    };
    match key.code {
        KeyCode::Enter | KeyCode::Char('y' | 'Y') => app.execute_confirm_action(dialog.action),
        KeyCode::Esc | KeyCode::Char('n' | 'N') => app.empty_outcome(),
        _ => {
            app.modals.open_confirm(dialog);
            app.empty_outcome()
        }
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
