//! Strict 7-stage modal keyboard priority router:
//! `Confirm / InlineText -> Radial -> Sheet -> Active Lens -> Corner Moons (Alt+1..4 / Tab) -> Global Leaders -> Map`
//! backed by the single declarative [`crate::commands`] registry.

pub mod leaf_jam_exec;
pub mod radial_exec;
pub mod sheet_exec;

use crate::action::{Action, AppOutcome, ParamValueInput};
use crate::apply::leaf_ops;
use crate::cluster::{ClusterSolver, FocusPane};
use crate::commands::{self, CommandIntent, UiCommand};
use crate::keys::{
    normalize_shifted_key, DecodedKey, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use crate::modal::ActiveOverlay;
use crate::radial::{read_sculpt_norm, topology_menus, SculptTarget, SheetRequest};
use crate::starfield::{
    apply_tonnetz_flip_to_state, resolve_downstream_voice_chain, MoonCorner, WorkspaceMode,
};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::graph::{
    BusRole, ClusterEndpoint, GroupId, MacroSpec, NodeBody, NodeId, ParamId, ParamTarget,
};
use cadence_core::music::NeoRiemannianOp;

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

    // Stage 1: Confirm & InlineText capture EVERY key (including Space and global chords).
    match app.modals.active() {
        Some(ActiveOverlay::Confirm(_)) => return route_confirm(app, key),
        Some(ActiveOverlay::Radial(r)) if r.is_value_entry_open() => {
            return radial_exec::route_radial(app, key);
        }
        Some(ActiveOverlay::Sheet(s)) if s.blocks_space_transport() => {
            return sheet_exec::route_sheet(app, key);
        }
        _ => {}
    }

    // Global emergency & transport chords outside Confirm/InlineText.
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

    // Stage 2 & 3: Active Radial -> Active Sheet.
    match app.modals.active() {
        Some(ActiveOverlay::Radial(_)) => return radial_exec::route_radial(app, key),
        Some(ActiveOverlay::Sheet(_)) => return sheet_exec::route_sheet(app, key),
        Some(ActiveOverlay::Confirm(_)) => return route_confirm(app, key),
        None => {}
    }

    // Pending `a` Attach sector chord in Map mode.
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

    // Interactive Jam Keyboard HUD (`;`).
    if app.jam.is_open() {
        let out = leaf_jam_exec::route_jam(app, key, decoded.sustain);
        if !out.commands.is_empty() || !app.jam.is_open() {
            return out;
        }
        if !matches!(key.plain_char(), Some('t' | 'u' | 'U' | ':' | '?')) {
            return out;
        }
    }

    // Explicit `Alt+1..4` focuses Corner Moons from either Lens or Map; while a Moon is explicitly
    // focused it handles Moon navigation/Tonnetz/sculpt until `Esc` returns focus.
    if let Some(corner) = alt_moon_shortcut(key) {
        app.starfield.focus_moon(corner);
        return app.empty_outcome();
    }
    if let Some(corner) = app.starfield.focused_moon {
        if let Some(out) = route_focused_corner_moon(app, corner, key) {
            return out;
        }
    }

    // Stage 4: Active Option A Graphic Lens (strict input firewall against background Map).
    if app.starfield.mode == WorkspaceMode::Lens {
        if let Some(out) = leaf_jam_exec::route_lens(app, key) {
            return out;
        }
        // Only explicit passthrough keys reach Corner Moons (`Tab`/`BackTab`) or Global Leaders;
        // background Map pan/zoom/roam keys are strictly firewalled.
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            app.starfield.cycle_moon(key.code == KeyCode::BackTab);
            return app.empty_outcome();
        }
        if let Some(intent) = lookup_global_leader(key) {
            return commands::execute_command_intent(app, intent);
        }
        return app.empty_outcome();
    }

    // Legacy Leaf Drawer bridge (only active when explicitly opened via `o` / `g b` / `g m`).
    if app.leaf.is_open() && app.nav.focus_pane == FocusPane::Drawer {
        if let Some(out) = leaf_jam_exec::route_leaf(app, key) {
            return out;
        }
    }

    // Stage 6: Global Leaders (take precedence cleanly over Map bindings).
    if let Some(intent) = lookup_global_leader(key) {
        return commands::execute_command_intent(app, intent);
    }

    // Stage 7: Stationary Starfield Map mode.
    if let Some(intent) = commands::lookup_cluster_command(key) {
        return commands::execute_command_intent(app, intent);
    }
    app.empty_outcome()
}

fn alt_moon_shortcut(key: KeyEvent) -> Option<MoonCorner> {
    if !key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    match key.code {
        KeyCode::Char('1') => Some(MoonCorner::TopLeft),
        KeyCode::Char('2') => Some(MoonCorner::TopRight),
        KeyCode::Char('3') => Some(MoonCorner::BottomLeft),
        KeyCode::Char('4') => Some(MoonCorner::BottomRight),
        _ => None,
    }
}

fn lookup_global_leader(key: KeyEvent) -> Option<CommandIntent> {
    match key.plain_char() {
        Some('g') => Some(CommandIntent::Ui(UiCommand::OpenGoRadial)),
        Some('f') => Some(CommandIntent::Ui(UiCommand::OpenFlashRadial)),
        Some('z') => Some(CommandIntent::Ui(UiCommand::OpenGroupRadial)),
        Some('t') => Some(CommandIntent::Ui(UiCommand::OpenTransportRadial)),
        Some('c') => Some(CommandIntent::Ui(UiCommand::OpenCueRadial)),
        Some(';') => Some(CommandIntent::Ui(UiCommand::ToggleJamHud)),
        Some(':') => Some(CommandIntent::Ui(UiCommand::OpenSheet(
            SheetRequest::CommandPalette,
        ))),
        Some('?') => Some(CommandIntent::Ui(UiCommand::OpenSheet(SheetRequest::Help))),
        Some('u') => Some(CommandIntent::Action(Action::Undo)),
        Some('U') => Some(CommandIntent::Action(Action::Redo)),
        Some('C') => Some(CommandIntent::Ui(UiCommand::ClearClips)),
        _ => None,
    }
}

fn route_focused_corner_moon(
    app: &mut App,
    corner: MoonCorner,
    key: KeyEvent,
) -> Option<AppOutcome> {
    // Allow global leaders (except `c` / `P`/`L`/`R`) cleanly when needed, and always let `Esc` unfocus.
    if key.code == KeyCode::Esc {
        app.starfield.clear_moon_focus();
        return Some(app.empty_outcome());
    }
    if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
        app.starfield.cycle_moon(key.code == KeyCode::BackTab);
        return Some(app.empty_outcome());
    }

    match corner {
        MoonCorner::TopRight => {
            // Direct `P` / `L` / `R` Neo-Riemannian flips via `cadence_core::music::transform_midi_triad`!
            let direct_op = match key.plain_char() {
                Some('P' | 'p') => Some(NeoRiemannianOp::Parallel),
                Some('L') => Some(NeoRiemannianOp::Leittonwechsel),
                Some('R' | 'r') => Some(NeoRiemannianOp::Relative),
                _ => None,
            };
            if let Some(op) = direct_op {
                return Some(execute_tonnetz_flip(app, op));
            }
            let idx = &mut app.starfield.moon_item_index[corner.index()];
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    *idx = (*idx + 2) % 3;
                    Some(app.empty_outcome())
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    *idx = (*idx + 1) % 3;
                    Some(app.empty_outcome())
                }
                KeyCode::Enter => {
                    let op = match *idx % 3 {
                        0 => NeoRiemannianOp::Parallel,
                        1 => NeoRiemannianOp::Leittonwechsel,
                        _ => NeoRiemannianOp::Relative,
                    };
                    Some(execute_tonnetz_flip(app, op))
                }
                _ => None,
            }
        }
        MoonCorner::TopLeft => {
            let idx = &mut app.starfield.moon_item_index[corner.index()];
            let count = 3usize;
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    *idx = (*idx + count - 1) % count;
                    Some(app.empty_outcome())
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    *idx = (*idx + 1) % count;
                    Some(app.empty_outcome())
                }
                KeyCode::Enter => match *idx % count {
                    0 => Some(app.run_or_banner(Action::SetPlay {
                        playing: !app.transport.playing,
                    })),
                    1 => {
                        if let Some(master) = app.doc.project().graph.master_bus_id() {
                            app.starfield.clear_moon_focus();
                            app.commit_center(master);
                            app.dive_active_lens();
                        }
                        Some(app.empty_outcome())
                    }
                    _ => Some(app.run_or_banner(Action::SetVamp {
                        enabled: !app.transport.vamp,
                    })),
                },
                KeyCode::Char('k' | 'K') | KeyCode::Up => {
                    let coarse = key.modifiers.contains(KeyModifiers::SHIFT)
                        || matches!(key.code, KeyCode::Char('K'));
                    if *idx % count == 1 {
                        if let Some(master) = app.doc.project().graph.master_bus_id() {
                            return Some(nudge_moon_param(
                                app,
                                ParamTarget::node(master, ParamId(0)),
                                1,
                                coarse,
                            ));
                        }
                    }
                    Some(app.empty_outcome())
                }
                KeyCode::Char('j' | 'J') | KeyCode::Down => {
                    let coarse = key.modifiers.contains(KeyModifiers::SHIFT)
                        || matches!(key.code, KeyCode::Char('J'));
                    if *idx % count == 1 {
                        if let Some(master) = app.doc.project().graph.master_bus_id() {
                            return Some(nudge_moon_param(
                                app,
                                ParamTarget::node(master, ParamId(0)),
                                -1,
                                coarse,
                            ));
                        }
                    }
                    Some(app.empty_outcome())
                }
                _ => None,
            }
        }
        MoonCorner::BottomLeft | MoonCorner::BottomRight => {
            let items = collect_moon_param_targets(app, corner);
            if items.is_empty() {
                return Some(app.empty_outcome());
            }
            let len = items.len();
            let slot = corner.index();
            let cur_idx = app.starfield.moon_item_index[slot] % len;
            match key.code {
                KeyCode::Char('h') | KeyCode::Left => {
                    app.starfield.moon_item_index[slot] = (cur_idx + len - 1) % len;
                    Some(app.empty_outcome())
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    app.starfield.moon_item_index[slot] = (cur_idx + 1) % len;
                    Some(app.empty_outcome())
                }
                KeyCode::Char('k' | 'K') | KeyCode::Up => {
                    let coarse = key.modifiers.contains(KeyModifiers::SHIFT)
                        || matches!(key.code, KeyCode::Char('K'));
                    let (target, _) = items[cur_idx];
                    Some(nudge_moon_param(app, target, 1, coarse))
                }
                KeyCode::Char('j' | 'J') | KeyCode::Down => {
                    let coarse = key.modifiers.contains(KeyModifiers::SHIFT)
                        || matches!(key.code, KeyCode::Char('J'));
                    let (target, _) = items[cur_idx];
                    Some(nudge_moon_param(app, target, -1, coarse))
                }
                KeyCode::Enter => {
                    let (_, node_id) = items[cur_idx];
                    app.starfield.clear_moon_focus();
                    app.commit_center(node_id);
                    app.dive_active_lens();
                    Some(app.empty_outcome())
                }
                _ => None,
            }
        }
    }
}

fn execute_tonnetz_flip(app: &mut App, op: NeoRiemannianOp) -> AppOutcome {
    let notes = apply_tonnetz_flip_to_state(&mut app.starfield, op);
    let label = app.starfield.tonnetz_triad.label();
    let op_code = match op {
        NeoRiemannianOp::Parallel => "P",
        NeoRiemannianOp::Leittonwechsel => "L",
        NeoRiemannianOp::Relative => "R",
    };
    app.set_status_toast(
        format!("Tonnetz {op_code} -> {label} ({notes:?})"),
        DEFAULT_TOAST_TTL_SECS,
    );
    app.empty_outcome()
}

fn collect_moon_param_targets(app: &App, corner: MoonCorner) -> Vec<(ParamTarget, NodeId)> {
    let project = app.doc.project();
    let mut out = Vec::new();
    match corner {
        MoonCorner::BottomLeft => {
            let auto_follow_source = app
                .starfield
                .active_lens()
                .filter(|f| f.lens_kind.enables_downstream_auto_follow())
                .map(|f| f.node_id)
                .or_else(|| {
                    let nid = app.starfield.focus_id.as_node()?;
                    let body = &project.graph.node(nid)?.body;
                    matches!(body, NodeBody::Notes(_) | NodeBody::Sampler(_)).then_some(nid)
                });
            if let Some(src) = auto_follow_source {
                let chain = resolve_downstream_voice_chain(project, src);
                for nid in chain.surfaced_nodes() {
                    if let Some(n) = project.graph.node(nid) {
                        let preferred = match &n.body {
                            NodeBody::Filter(_) => ParamId(1),
                            NodeBody::Env(_) => ParamId(4),
                            NodeBody::Bus(b)
                                if b.role == BusRole::Group || b.role == BusRole::Master =>
                            {
                                ParamId(0)
                            }
                            _ => ParamId(0),
                        };
                        let pid = n
                            .body
                            .param_spec(preferred)
                            .map(|s| s.id)
                            .or_else(|| n.body.param_specs().first().map(|s| s.id));
                        if let Some(pid) = pid {
                            out.push((ParamTarget::node(nid, pid), nid));
                        }
                    }
                }
            }
            for &pin in &app.starfield.pinned_params {
                if !out.iter().any(|(t, _)| *t == pin) {
                    if let Some(nid) = target_owner_node(project, pin) {
                        out.push((pin, nid));
                    }
                }
            }
        }
        MoonCorner::BottomRight => {
            for (&mid, node) in project.graph.nodes() {
                if matches!(node.body, NodeBody::Macro(_)) {
                    out.push((ParamTarget::node(mid, MacroSpec::PARAM_VALUE), mid));
                }
            }
            for &pin in &app.starfield.pinned_params {
                if !out.iter().any(|(t, _)| *t == pin) {
                    if let Some(nid) = target_owner_node(project, pin) {
                        out.push((pin, nid));
                    }
                }
            }
        }
        MoonCorner::TopLeft | MoonCorner::TopRight => {}
    }
    out
}

fn target_owner_node(
    project: &cadence_core::graph::Project,
    target: ParamTarget,
) -> Option<NodeId> {
    match target {
        ParamTarget::Node { node, .. } => project.graph.node(node).map(|_| node),
        ParamTarget::Wire { wire, .. } => project.graph.wire(wire).map(|w| w.to.0),
    }
}

fn nudge_moon_param(app: &mut App, target: ParamTarget, steps: i32, coarse: bool) -> AppOutcome {
    if let Ok(spec) = leaf_ops::resolve_param_spec(app.doc.project(), target) {
        let cur = read_sculpt_norm(app.doc.project(), SculptTarget::Param(target), spec.scale)
            .unwrap_or(spec.default_norm);
        let next = spec.scale.nudge(cur, steps, coarse);
        return app.run_or_banner(Action::SetParam {
            target,
            value: ParamValueInput::Norm(next),
        });
    }
    app.empty_outcome()
}

fn route_confirm(app: &mut App, key: KeyEvent) -> AppOutcome {
    let Some(dialog) = app.modals.take_confirm() else {
        return app.empty_outcome();
    };
    match key.code {
        KeyCode::Enter | KeyCode::Char('y' | 'Y') => app.execute_confirm_action(dialog.action),
        KeyCode::Char('s' | 'S') if dialog.save_and_continue_label.is_some() => {
            sheet_exec::confirm_save_and_continue(app, dialog.action)
        }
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
            app.commit_center(nid);
            app.empty_outcome()
        }
        ClusterEndpoint::FoldedGroup(gid) => {
            let is_folded = app.doc.project().graph.group(gid).is_some_and(|g| g.folded);
            if is_folded {
                let out = app.run_or_banner(Action::ToggleGroupFold { group: gid });
                if let Some(primary) =
                    ClusterSolver::primary_group_member(&app.doc.project().graph, gid)
                {
                    app.commit_center(primary);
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
        app.commit_center(outside);
        app.set_focus(ClusterEndpoint::FoldedGroup(gid));
    }
}
