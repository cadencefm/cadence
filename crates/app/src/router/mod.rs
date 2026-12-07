//! Hierarchical Scoped Event Router / Responder Stack:
//! `Confirm -> RadialValueEntry -> SheetTextCapture -> GlobalEmergency -> Radial -> Sheet -> AttachSector -> JamHud -> CornerMoon -> ActiveLens -> GlobalLeader -> StarfieldMap`
//! backed by the single declarative [`crate::commands`] registry.
//!
//! Overlays (`Confirm`, `Radial`, `Sheet`, `AttachSector`, non-passthrough `ActiveLens`) act as
//! hard input barriers so keystrokes never leak into background scopes and `Escape` always
//! unwinds exactly one active layer cleanly.

pub mod lens_jam_exec;
pub mod radial_exec;
pub mod sheet_exec;

use crate::action::{Action, AppOutcome, HostCommand};
use crate::commands;
use crate::keys::{
    normalize_shifted_key, DecodedKey, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use crate::modal::ActiveOverlay;
use crate::nav::primary_group_member;
use crate::param_ops::nudge_param_action;
use crate::pointer_ops::ProvenanceAction;
use crate::radial::{topology_menus, SheetRequest};
use crate::starfield::ribbon_moons::{
    resolve_bl_moon_targets, resolve_br_moon_targets, resolve_downstream_voice_chain,
    MoonParamTarget,
};
use crate::starfield::{
    apply_tonnetz_flip_to_state, solve_starfield_with_timeline, MoonCorner, WorkspaceMode,
};
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::graph::{
    effective_cluster_node, ClusterEndpoint, GroupId, NodeBody, NodeId, ParamTarget, ScaleSpec,
};
use cadence_core::music::{NeoRiemannianOp, TriadQuality};

/// Ordered responder layers evaluated strictly top-down during keyboard dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputScope {
    Confirm,
    RadialValueEntry,
    SheetTextCapture,
    GlobalEmergency,
    Radial,
    Sheet,
    AttachSector,
    JamHud,
    Provenance,
    CornerMoon,
    ActiveLens,
    GlobalLeader,
    StarfieldMap,
}

/// Authoritative top-down responder stack order.
const RESPONDER_STACK: &[InputScope] = &[
    InputScope::Confirm,
    InputScope::RadialValueEntry,
    InputScope::SheetTextCapture,
    InputScope::GlobalEmergency,
    InputScope::Radial,
    InputScope::Sheet,
    InputScope::AttachSector,
    InputScope::JamHud,
    InputScope::Provenance,
    InputScope::CornerMoon,
    InputScope::ActiveLens,
    InputScope::GlobalLeader,
    InputScope::StarfieldMap,
];

enum ScopeDecision {
    /// Handled or blocked by an overlay barrier; stop propagation immediately.
    Handled(Box<AppOutcome>),
    /// Scope inactive or explicitly passed event down to the next responder.
    Pass,
}

impl ScopeDecision {
    #[inline]
    fn handled(out: AppOutcome) -> Self {
        Self::Handled(Box::new(out))
    }
}

/// Topmost active interactive scope currently owning keyboard focus.
pub fn active_input_scope(app: &App) -> InputScope {
    match app.modals.active() {
        Some(ActiveOverlay::Confirm(_)) => return InputScope::Confirm,
        Some(ActiveOverlay::Radial(r)) if r.is_value_entry_open() => {
            return InputScope::RadialValueEntry;
        }
        Some(ActiveOverlay::Sheet(s)) if s.blocks_space_transport() => {
            return InputScope::SheetTextCapture;
        }
        Some(ActiveOverlay::Radial(_)) => return InputScope::Radial,
        Some(ActiveOverlay::Sheet(_)) => return InputScope::Sheet,
        None => {}
    }
    if app.nav.pending_attach {
        return InputScope::AttachSector;
    }
    if app.jam.is_open() {
        return InputScope::JamHud;
    }
    if app.starfield.provenance.is_some() {
        return InputScope::Provenance;
    }
    if app.starfield.focused_moon.is_some() {
        return InputScope::CornerMoon;
    }
    if app.starfield.mode == WorkspaceMode::Lens {
        return InputScope::ActiveLens;
    }
    InputScope::StarfieldMap
}

pub fn dispatch_decoded_key(app: &mut App, decoded: DecodedKey) -> AppOutcome {
    let raw = decoded.event;
    if raw.kind == KeyEventKind::Release {
        return if app.jam.is_open() {
            lens_jam_exec::route_jam(app, raw, decoded.sustain)
        } else {
            app.empty_outcome()
        };
    }

    let key = normalize_shifted_key(raw);
    for &scope in RESPONDER_STACK {
        if let ScopeDecision::Handled(out) = dispatch_scope(app, scope, key, decoded.sustain) {
            return *out;
        }
    }
    app.empty_outcome()
}

fn dispatch_scope(app: &mut App, scope: InputScope, key: KeyEvent, sustain: bool) -> ScopeDecision {
    match scope {
        InputScope::Confirm => match app.modals.active() {
            Some(ActiveOverlay::Confirm(_)) => ScopeDecision::handled(route_confirm(app, key)),
            _ => ScopeDecision::Pass,
        },
        InputScope::RadialValueEntry => match app.modals.active() {
            Some(ActiveOverlay::Radial(r)) if r.is_value_entry_open() => {
                ScopeDecision::handled(radial_exec::route_radial(app, key))
            }
            _ => ScopeDecision::Pass,
        },
        InputScope::SheetTextCapture => match app.modals.active() {
            Some(ActiveOverlay::Sheet(s)) if s.blocks_space_transport() => {
                ScopeDecision::handled(sheet_exec::route_sheet(app, key))
            }
            _ => ScopeDecision::Pass,
        },
        InputScope::GlobalEmergency => {
            if key.is_ctrl_shift_j() {
                let cmds = app.jam.toggle();
                return ScopeDecision::handled(app.outcome_with_commands(cmds));
            }
            if key.is_ctrl_shift_p() {
                app.open_sheet_request(SheetRequest::CommandPalette);
                return ScopeDecision::handled(app.empty_outcome());
            }
            if key.is_space() && !app.modals.blocks_space_transport() {
                let out = if app.audition.is_active() {
                    app.stop_audition()
                } else {
                    let next = !app.transport.playing;
                    app.run_or_banner(Action::SetPlay { playing: next })
                };
                return ScopeDecision::handled(out);
            }
            ScopeDecision::Pass
        }
        InputScope::Radial => match app.modals.active() {
            Some(ActiveOverlay::Radial(_)) => {
                ScopeDecision::handled(radial_exec::route_radial(app, key))
            }
            _ => ScopeDecision::Pass,
        },
        InputScope::Sheet => match app.modals.active() {
            Some(ActiveOverlay::Sheet(_)) => {
                ScopeDecision::handled(sheet_exec::route_sheet(app, key))
            }
            _ => ScopeDecision::Pass,
        },
        InputScope::AttachSector => {
            if !app.nav.pending_attach {
                return ScopeDecision::Pass;
            }
            app.nav.pending_attach = false;
            if let Some(dir) = key.compass_roam() {
                let timeline = app.cached_timeline();
                let layout = solve_starfield_with_timeline(
                    app.doc.project(),
                    app.nav.active_section,
                    &app.starfield,
                    &timeline,
                );
                let center_ep =
                    effective_cluster_node(&app.doc.project().graph, app.nav.center_id, None);
                let anchor = layout
                    .node_for(center_ep)
                    .map_or(crate::view::RadialAnchor::Cluster([0.0, 0.0]), |n| {
                        crate::view::RadialAnchor::Cluster(n.projected_rect().port_anchor(dir))
                    });
                if let Some(rad) = topology_menus::build_attach_sector_radial(
                    app.doc.project(),
                    app.nav.center_id,
                    dir,
                    anchor,
                ) {
                    app.modals.open_radial(rad);
                }
            }
            ScopeDecision::handled(app.empty_outcome())
        }
        InputScope::JamHud => {
            if !app.jam.is_open() {
                return ScopeDecision::Pass;
            }
            let out = lens_jam_exec::route_jam(app, key, sustain);
            if !out.commands.is_empty()
                || !app.jam.is_open()
                || !matches!(key.plain_char(), Some('t' | 'u' | 'U' | ':' | '?'))
            {
                return ScopeDecision::handled(out);
            }
            ScopeDecision::Pass
        }
        InputScope::Provenance => {
            if app.starfield.provenance.is_none() {
                return ScopeDecision::Pass;
            }
            ScopeDecision::handled(route_provenance(app, key))
        }
        InputScope::CornerMoon => {
            if let Some(corner) = commands::alt_moon_shortcut(key) {
                app.starfield.focus_moon(corner);
                return ScopeDecision::handled(app.empty_outcome());
            }
            if let Some(corner) = app.starfield.focused_moon {
                if let Some(out) = route_focused_corner_moon(app, corner, key) {
                    return ScopeDecision::handled(out);
                }
            }
            ScopeDecision::Pass
        }
        InputScope::ActiveLens => {
            if app.starfield.mode != WorkspaceMode::Lens {
                return ScopeDecision::Pass;
            }
            if let Some(out) = lens_jam_exec::route_lens(app, key) {
                return ScopeDecision::handled(out);
            }
            // Only explicit passthrough keys reach Corner Moons (`Tab`/`BackTab`) or Global Leaders;
            // background Map pan/zoom/roam keys are strictly firewalled.
            if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
                app.starfield.cycle_moon(key.code == KeyCode::BackTab);
                return ScopeDecision::handled(app.empty_outcome());
            }
            if let Some(intent) = commands::lookup_global_leader(key) {
                return ScopeDecision::handled(commands::execute_command_intent(app, intent));
            }
            ScopeDecision::handled(app.empty_outcome())
        }
        InputScope::GlobalLeader => match commands::lookup_global_leader(key) {
            Some(intent) => ScopeDecision::handled(commands::execute_command_intent(app, intent)),
            None => ScopeDecision::Pass,
        },
        InputScope::StarfieldMap => match commands::lookup_cluster_command(key) {
            Some(intent) => ScopeDecision::handled(commands::execute_command_intent(app, intent)),
            None => ScopeDecision::Pass,
        },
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
    if key.plain_char() == Some('e') {
        let rad = crate::radial::lens_menus::build_corner_moon_radial(
            app.doc.project(),
            app.nav.active_section,
            &app.starfield,
            corner,
            crate::view::RadialAnchor::Drawer,
        );
        app.lens.active_radial_target = Some(crate::lens::LensHandle::CornerMoon(corner));
        app.modals.open_radial(rad);
        return Some(app.empty_outcome());
    }

    match corner {
        MoonCorner::TopRight => {
            if key.plain_char() == Some('a') {
                return Some(apply_tonnetz_to_section_key(app));
            }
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
                    let item = items[cur_idx];
                    Some(nudge_moon_param(app, item.target, 1, coarse))
                }
                KeyCode::Char('j' | 'J') | KeyCode::Down => {
                    let coarse = key.modifiers.contains(KeyModifiers::SHIFT)
                        || matches!(key.code, KeyCode::Char('J'));
                    let item = items[cur_idx];
                    Some(nudge_moon_param(app, item.target, -1, coarse))
                }
                KeyCode::Enter => {
                    let item = items[cur_idx];
                    app.dive_lens_to(item.node_id);
                    Some(app.empty_outcome())
                }
                _ => None,
            }
        }
    }
}

fn route_provenance(app: &mut App, key: KeyEvent) -> AppOutcome {
    match key.code {
        KeyCode::Esc | KeyCode::Char('C') => app.pointer_provenance_action(ProvenanceAction::Close),
        KeyCode::Char('a') => app.pointer_provenance_action(ProvenanceAction::AuditionRootA),
        KeyCode::Char('b') => app.pointer_provenance_action(ProvenanceAction::AuditionOutputB),
        KeyCode::Char(' ') => {
            let next = if app.starfield.provenance.is_some_and(|p| p.compare_root_a) {
                ProvenanceAction::AuditionOutputB
            } else {
                ProvenanceAction::AuditionRootA
            };
            app.pointer_provenance_action(next)
        }
        KeyCode::Char('k') => app.pointer_provenance_action(ProvenanceAction::KeepHereFreeze),
        KeyCode::Char('s') => app.pointer_provenance_action(ProvenanceAction::KeepSharedRoot),
        KeyCode::Enter => app.pointer_provenance_action(ProvenanceAction::OpenFullLens),
        _ => app.empty_outcome(),
    }
}

fn resolve_tonnetz_audition_voice(app: &App) -> Option<NodeId> {
    let project = app.doc.project();
    let is_melodic_voice = |nid: NodeId| {
        project
            .graph
            .node(nid)
            .is_some_and(|n| matches!(n.body, NodeBody::Vco(_) | NodeBody::Resonator(_)))
    };
    let is_any_voice = |nid: NodeId| {
        project.graph.node(nid).is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Vco(_) | NodeBody::Resonator(_) | NodeBody::Sampler(_)
            )
        })
    };
    if let Some(nid) = app.starfield.focus_id.as_node() {
        if is_melodic_voice(nid) {
            return Some(nid);
        }
        if let Some(v) = resolve_downstream_voice_chain(project, nid).voice_node {
            if is_melodic_voice(v) {
                return Some(v);
            }
        }
    }
    if is_melodic_voice(app.starfield.center_id) {
        return Some(app.starfield.center_id);
    }
    if let Some(v) = resolve_downstream_voice_chain(project, app.starfield.center_id).voice_node {
        if is_melodic_voice(v) {
            return Some(v);
        }
    }
    project
        .graph
        .nodes()
        .values()
        .find(|n| is_melodic_voice(n.id))
        .or_else(|| project.graph.nodes().values().find(|n| is_any_voice(n.id)))
        .map(|n| n.id)
}

pub(crate) fn execute_tonnetz_flip(app: &mut App, op: NeoRiemannianOp) -> AppOutcome {
    let flipped = apply_tonnetz_flip_to_state(&mut app.starfield, op);
    let label = app.starfield.tonnetz_triad.label();
    let op_code = match op {
        NeoRiemannianOp::Parallel => "P",
        NeoRiemannianOp::Leittonwechsel => "L",
        NeoRiemannianOp::Relative => "R",
    };
    let mut commands = Vec::new();
    if let Some((_, ref notes)) = flipped {
        if let Some(voice_id) = resolve_tonnetz_audition_voice(app) {
            for &midi_note in notes {
                commands.push(HostCommand::LiveNotePreview {
                    target: voice_id,
                    midi_note,
                    velocity: 0.72,
                });
            }
        }
        app.set_status_toast(
            format!("Tonnetz {op_code} -> {label} ({notes:?})"),
            DEFAULT_TOAST_TTL_SECS,
        );
    } else {
        app.set_status_toast(
            format!("Tonnetz {op_code} -> {label}"),
            DEFAULT_TOAST_TTL_SECS,
        );
    }
    app.outcome_with_commands(commands)
}

pub(crate) fn apply_tonnetz_to_section_key(app: &mut App) -> AppOutcome {
    let triad = app.starfield.tonnetz_triad;
    let root_midi = 60u8.saturating_add(triad.root_pc % 12);
    let scale_name = match triad.quality {
        TriadQuality::Major => "major",
        TriadQuality::Minor => "minor",
    };
    let Some(scale) = ScaleSpec::from_named(root_midi, scale_name) else {
        return app.empty_outcome();
    };
    let label = triad.label();
    let out = app.run_or_banner(Action::SetSectionKey {
        section: app.nav.active_section,
        scale: Some(scale),
    });
    app.set_status_toast(
        format!("Applied {label} to active Section key"),
        DEFAULT_TOAST_TTL_SECS,
    );
    out
}

fn collect_moon_param_targets(app: &App, corner: MoonCorner) -> Vec<MoonParamTarget> {
    let project = app.doc.project();
    match corner {
        MoonCorner::BottomLeft => resolve_bl_moon_targets(project, &app.starfield),
        MoonCorner::BottomRight => resolve_br_moon_targets(project, &app.starfield),
        MoonCorner::TopRight => Vec::new(),
    }
}

fn nudge_moon_param(app: &mut App, target: ParamTarget, steps: i32, coarse: bool) -> AppOutcome {
    match nudge_param_action(app.doc.project(), target, steps, coarse) {
        Some(action) => app.run_or_banner(action),
        None => app.empty_outcome(),
    }
}

fn route_confirm(app: &mut App, key: KeyEvent) -> AppOutcome {
    let Some(dialog) = app.modals.confirm().cloned() else {
        return app.empty_outcome();
    };
    match key.code {
        KeyCode::Enter | KeyCode::Char('y' | 'Y') => {
            let _ = app.modals.take_confirm();
            app.execute_confirm_action(dialog.action)
        }
        KeyCode::Char('s' | 'S') if dialog.save_and_continue_label.is_some() => {
            sheet_exec::confirm_save_and_continue(app, dialog.action)
        }
        KeyCode::Esc | KeyCode::Char('n' | 'N') => app.confirm_cancel(),
        _ => app.empty_outcome(),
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
                if let Some(primary) = primary_group_member(&app.doc.project().graph, gid) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modal::ConfirmAction;
    use crate::MemoryHostIo;
    use cadence_core::graph::demo::canonical_open_graph_project;
    use std::sync::Arc;

    #[test]
    fn responder_stack_enforces_hard_barriers_and_single_layer_escape_unwind() {
        let mut app = App::from_project(
            canonical_open_graph_project(),
            Arc::new(MemoryHostIo::default()),
        );
        assert_eq!(active_input_scope(&app), InputScope::StarfieldMap);

        // Dive Lens -> focus Corner Moon -> open Moon Radial -> trigger Confirm dialog.
        assert!(app.dive_active_lens());
        assert_eq!(active_input_scope(&app), InputScope::ActiveLens);

        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
        assert_eq!(active_input_scope(&app), InputScope::CornerMoon);

        app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE));
        assert_eq!(active_input_scope(&app), InputScope::Radial);

        // Dirty document so Confirm dialog opens on top of open Sheet and captures Space.
        app.apply(Action::SetTempo { bpm: 128.0 }).unwrap();
        app.open_sheet_request(SheetRequest::Help);
        assert_eq!(active_input_scope(&app), InputScope::Sheet);

        let _ = app.request_destructive(ConfirmAction::Quit);
        assert_eq!(active_input_scope(&app), InputScope::Confirm);
        app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(
            !app.transport().playing,
            "Confirm barrier must swallow Space"
        );

        // Escape unwinds strictly one scope at a time: Confirm -> Sheet -> CornerMoon -> ActiveLens.
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(active_input_scope(&app), InputScope::Sheet);

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(active_input_scope(&app), InputScope::CornerMoon);

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(active_input_scope(&app), InputScope::ActiveLens);
    }
}
