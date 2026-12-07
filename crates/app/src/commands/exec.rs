//! Execution spine for [`CommandIntent`] and pure-UI [`UiCommand`] mutations.

use super::{file_prompt_command, CommandIntent, UiCommand};
use crate::action::{Action, AppOutcome, AuditionCommand, HostCommand};
use crate::authoring::{infer_best_connection, plan_cord_plug};
use crate::midi::MidiTarget;
use crate::modal::ConfirmAction;
use crate::radial::{global_menus, menus, topology_menus};
use crate::router::{commit_cluster_endpoint, radial_exec};
use crate::starfield::{
    solve_starfield_with_timeline, MoonCorner, StarfieldLayout, WorkspaceMode,
    STARFIELD_VIEWPORT_H, STARFIELD_VIEWPORT_W,
};
use crate::view::RadialAnchor;
use crate::{App, DEFAULT_TOAST_TTL_SECS};
use cadence_core::config::{ThemeId, TopBarMeterMode, MAX_DEFAULT_BPM, MIN_DEFAULT_BPM};
use cadence_core::graph::{
    effective_cluster_node, ClusterEndpoint, GroupId, GroupScope, NodeBody, NodeId, ParamTarget,
    Project, WireId,
};

/// Execute either a domain [`Action`] or pure-UI [`UiCommand`] through the single spine.
pub fn execute_command_intent(app: &mut App, intent: CommandIntent) -> AppOutcome {
    match intent {
        CommandIntent::Action(action) => app.run_or_banner(action),
        CommandIntent::Ui(cmd) => execute_ui_command(app, cmd),
    }
}

fn solve_current_starfield(app: &App) -> StarfieldLayout {
    let timeline = app.cached_timeline();
    solve_starfield_with_timeline(
        app.doc.project(),
        app.nav.active_section,
        &app.starfield,
        &timeline,
    )
}

fn starfield_endpoint_anchor(
    layout: &StarfieldLayout,
    ep: ClusterEndpoint,
    fallback: ClusterEndpoint,
) -> crate::view::RadialAnchor {
    layout
        .node_for(ep)
        .or_else(|| layout.node_for(fallback))
        .map_or(crate::view::RadialAnchor::Cluster([0.0, 0.0]), |n| {
            crate::view::RadialAnchor::Cluster(n.projected_rect().center())
        })
}

fn wire_between_endpoints(
    project: &Project,
    layout: &StarfieldLayout,
    center_ep: ClusterEndpoint,
    focus_ep: ClusterEndpoint,
) -> Option<(WireId, [f32; 2])> {
    if center_ep == focus_ep {
        return None;
    }
    if let Some(sw) = layout.wires.iter().find(|w| {
        (w.from == center_ep && w.to == focus_ep) || (w.to == center_ep && w.from == focus_ep)
    }) {
        return Some((sw.wire_id, sw.midpoint));
    }
    for (&wid, w) in project.graph.wires() {
        let center_ctx = center_ep.as_node();
        let from_ep = effective_cluster_node(&project.graph, w.from.0, center_ctx);
        let to_ep = effective_cluster_node(&project.graph, w.to.0, center_ctx);
        if (from_ep == center_ep && to_ep == focus_ep)
            || (to_ep == center_ep && from_ep == focus_ep)
        {
            return Some((wid, [0.0, 0.0]));
        }
    }
    None
}

#[inline]
fn center_endpoint(app: &App) -> ClusterEndpoint {
    let cid = app.nav.center_id;
    effective_cluster_node(&app.doc.project().graph, cid, Some(cid))
}

/// Execute a pure-UI [`UiCommand`] against [`App`].
pub fn execute_ui_command(app: &mut App, cmd: UiCommand) -> AppOutcome {
    match cmd {
        UiCommand::RoamCluster(dir) => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            if let Some(next) = layout.roam_direction(app.starfield.focus_id, dir) {
                app.set_focus(next);
            }
            app.empty_outcome()
        }
        UiCommand::CommitSector(dir) => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            let cid = app.starfield.center_id;
            let center_ep = effective_cluster_node(&app.doc.project().graph, cid, Some(cid));
            let target_ep = if app.starfield.focus_id != center_ep
                && layout.roam_direction(center_ep, dir) == Some(app.starfield.focus_id)
            {
                Some(app.starfield.focus_id)
            } else {
                layout
                    .roam_direction(app.starfield.focus_id, dir)
                    .or_else(|| layout.roam_direction(center_ep, dir))
            };
            match target_ep {
                Some(ep) => commit_cluster_endpoint(app, ep),
                None => app.empty_outcome(),
            }
        }
        UiCommand::CommitOrDiveLens => {
            app.clear_status_toast();
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                return commit_cluster_endpoint(app, app.starfield.focus_id);
            }
            app.dive_active_lens();
            app.empty_outcome()
        }
        UiCommand::PromoteAndDiveLens => {
            app.clear_status_toast();
            let mut out = app.empty_outcome();
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                out.merge(commit_cluster_endpoint(app, app.starfield.focus_id));
            }
            app.dive_active_lens();
            out
        }
        UiCommand::CycleSibling(delta) => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            if let Some(next) = layout.cycle_sibling(
                ClusterEndpoint::Node(app.starfield.center_id),
                app.starfield.focus_id,
                delta,
            ) {
                app.set_focus(next);
            }
            app.empty_outcome()
        }
        UiCommand::SnapFocusToCenter => {
            app.clear_status_toast();
            if app.starfield.provenance.take().is_some() {
                return app.stop_audition();
            }
            if app.starfield.mix_focus {
                app.starfield.mix_focus = false;
                let layout = solve_current_starfield(app);
                app.starfield.zoom_one_to_one(&layout);
                return app.empty_outcome();
            }
            if app.starfield.focus_id != ClusterEndpoint::Node(app.starfield.center_id) {
                app.starfield.snap_focus_to_center();
                app.nav.focus = ClusterEndpoint::Node(app.nav.center_id);
            } else if app.authoring.cord_source.is_some() {
                app.authoring.cord_source = None;
            }
            app.empty_outcome()
        }
        UiCommand::ZoomFit => {
            app.clear_status_toast();
            app.starfield.mix_focus = false;
            let layout = solve_current_starfield(app);
            app.starfield
                .zoom_fit(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
            app.empty_outcome()
        }
        UiCommand::ZoomOneToOne => {
            app.clear_status_toast();
            app.starfield.mix_focus = false;
            let layout = solve_current_starfield(app);
            app.starfield.zoom_one_to_one(&layout);
            app.empty_outcome()
        }
        UiCommand::ZoomStep(delta) => {
            app.clear_status_toast();
            app.starfield.step_zoom(delta);
            app.empty_outcome()
        }
        UiCommand::CenterCamera => {
            app.clear_status_toast();
            let layout = solve_current_starfield(app);
            app.starfield
                .center_camera_on(&layout, ClusterEndpoint::Node(app.starfield.center_id));
            app.empty_outcome()
        }
        UiCommand::ToggleArrangementRibbon => {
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
        UiCommand::ToggleMixFocus => {
            app.clear_status_toast();
            app.starfield.mix_focus = !app.starfield.mix_focus;
            if app.starfield.mix_focus {
                app.pop_all_lenses_to_map();
                let layout = solve_current_starfield(app);
                app.starfield
                    .zoom_fit_mix(&layout, STARFIELD_VIEWPORT_W, STARFIELD_VIEWPORT_H);
                app.set_status_toast(
                    "Mix Focus: Voice Groups → Mix & Returns → Master (Esc to exit)",
                    DEFAULT_TOAST_TTL_SECS,
                );
            } else {
                let layout = solve_current_starfield(app);
                app.starfield.zoom_one_to_one(&layout);
                app.set_status_toast("Mix Focus: Off", DEFAULT_TOAST_TTL_SECS);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleInlineProvenance => {
            app.clear_status_toast();
            if app.starfield.provenance.take().is_some() {
                return app.stop_audition();
            }
            let target = resolve_provenance_target(app);
            if let Some(node_id) = target {
                app.starfield.provenance = Some(crate::starfield::ProvenanceState {
                    node_id,
                    compare_root_a: false,
                });
            } else {
                app.set_status_toast(
                    "Catch ⇧C: focus an Event, Transform, or Voice chain node",
                    DEFAULT_TOAST_TTL_SECS,
                );
            }
            app.empty_outcome()
        }
        UiCommand::FocusMoon(corner) => {
            app.starfield.focus_moon(corner);
            app.empty_outcome()
        }
        UiCommand::CycleMoon(reverse) => {
            app.starfield.cycle_moon(reverse);
            app.empty_outcome()
        }
        UiCommand::PopHistory => {
            app.clear_status_toast();
            app.nav.pop_history(app.doc.project());
            app.starfield.promote_center(app.nav.center_id);
            app.starfield.focus_id = app.nav.focus;
            app.empty_outcome()
        }
        UiCommand::ToggleLensOrPeek => {
            if app.starfield.mode == WorkspaceMode::Lens {
                app.pop_lens();
            } else if let ClusterEndpoint::FoldedGroup(gid) = app.starfield.focus_id {
                let peeking = app.toggle_peek_folded_group(gid);
                app.set_status_toast(
                    if peeking {
                        "Peeking inside folded group (browse-only)"
                    } else {
                        "Closed folded group peek"
                    },
                    DEFAULT_TOAST_TTL_SECS,
                );
            } else {
                app.dive_active_lens();
            }
            app.empty_outcome()
        }
        UiCommand::OpenConsoleStrip => {
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.dive_lens_to(master);
            }
            app.empty_outcome()
        }
        UiCommand::OpenMacroStrip => {
            if let Some(rad) = crate::radial::global_menus::build_macro_performance_radial(
                app.doc.project(),
                RadialAnchor::Cluster([0.0, 0.0]),
            ) {
                app.modals.open_radial(rad);
            } else {
                app.starfield.focus_moon(MoonCorner::BottomRight);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleJamHud => {
            let cmds = app.jam.toggle();
            app.outcome_with_commands(cmds)
        }
        UiCommand::OpenFlashRadial => {
            let layout = solve_current_starfield(app);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &layout,
                app.starfield.center_id,
                false,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenFlashTwoHop => {
            let layout = solve_current_starfield(app);
            app.modals.open_radial(menus::build_starfield_flash_radial(
                app.doc.project(),
                &layout,
                app.starfield.center_id,
                true,
            ));
            app.empty_outcome()
        }
        UiCommand::JumpToMaster => {
            app.clear_status_toast();
            if let Some(master) = app.doc.project().graph.master_bus_id() {
                app.commit_center(master);
            }
            app.empty_outcome()
        }
        UiCommand::JumpToStartSection => {
            app.clear_status_toast();
            let start = app.doc.project().start_section;
            app.commit_center(start);
            app.empty_outcome()
        }
        UiCommand::JumpNextSection => jump_relative_section(app, 1),
        UiCommand::JumpPrevSection => jump_relative_section(app, -1),
        UiCommand::OpenSculptRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            let rad = match app.nav.focus {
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
            if let Some(r) = rad {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::OpenNodeOpsRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            let target_node = app
                .starfield
                .focus_id
                .as_node()
                .unwrap_or(app.starfield.center_id);
            let focused_wire =
                wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
                    .map(|(wid, _)| wid);
            if let Some(r) =
                menus::build_node_ops_radial(app.doc.project(), target_node, focused_wire, anchor)
            {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::OpenWireRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            if app.nav.focus != center_ep {
                if let Some((wid, mid)) =
                    wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
                {
                    if let Some(r) =
                        topology_menus::build_wire_sculpt_radial(app.doc.project(), wid, mid)
                    {
                        app.modals.open_radial(r);
                    }
                }
            } else {
                app.modals
                    .open_radial(topology_menus::build_hub_wire_picker_radial(
                        app.doc.project(),
                        app.nav.center_id,
                        anchor,
                    ));
            }
            app.empty_outcome()
        }
        UiCommand::OpenSpliceRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            if app.nav.focus == center_ep {
                if let Some(picker) = topology_menus::build_hub_splice_picker_radial(
                    app.doc.project(),
                    app.nav.center_id,
                    anchor,
                ) {
                    app.set_status_toast(
                        "Pick a wire to splice (or focus a neighbor with h/j/k/l first)",
                        DEFAULT_TOAST_TTL_SECS,
                    );
                    app.modals.open_radial(picker);
                } else {
                    app.set_status_toast(
                        "No connected wires on Hero to splice — attach or connect a node first (a / w)",
                        DEFAULT_TOAST_TTL_SECS,
                    );
                }
                return app.empty_outcome();
            }
            if let Some((wid, mid)) =
                wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus)
            {
                if let Some(r) = topology_menus::build_splice_radial(app.doc.project(), wid, mid) {
                    app.modals.open_radial(r);
                }
            } else {
                app.set_status_toast(
                    "No direct wire between active Hero and focused node to splice",
                    DEFAULT_TOAST_TTL_SECS,
                );
            }
            app.empty_outcome()
        }
        UiCommand::ArmAttachSector => {
            app.nav.pending_attach = true;
            app.empty_outcome()
        }
        UiCommand::OpenGroupRadial => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            app.modals.open_radial(global_menus::build_group_radial(
                app.doc.project(),
                app.nav.center_id,
                app.nav.focus,
                app.nav.last_sculpted_param,
                anchor,
            ));
            app.empty_outcome()
        }
        UiCommand::GroupToggleFold => {
            let Some(gid) = active_group_for_focus(app) else {
                app.status = Some("Focus a Group or group member to fold/unfold".into());
                return app.empty_outcome();
            };
            app.toggle_group_fold_and_step_out(gid)
        }
        UiCommand::GroupWrapPoly => {
            let scope = GroupScope::poly_default();
            let members = radial_exec::collect_group_wrap_members(app, &scope);
            app.run_or_banner(Action::WrapGroup {
                name: "Poly Synth".into(),
                scope,
                members,
            })
        }
        UiCommand::GroupWrapVisual => {
            let scope = GroupScope::Visual;
            let members = radial_exec::collect_group_wrap_members(app, &scope);
            app.run_or_banner(Action::WrapGroup {
                name: "Subgraph".into(),
                scope,
                members,
            })
        }
        UiCommand::GroupUnwrap => {
            let Some(gid) = active_group_for_focus(app) else {
                app.status = Some("Focus a Group or group member to unwrap".into());
                return app.empty_outcome();
            };
            app.run_or_banner(Action::UnwrapGroup { group: gid })
        }
        UiCommand::ForkFocusedFilterGroove => {
            let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
            app.run_or_banner(Action::ForkFilterGroove { filter_node: nid })
        }
        UiCommand::FreezeFocusedNode => {
            let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
            app.run_or_banner(Action::FreezeNode { node: nid })
        }
        UiCommand::OpenGoRadial => {
            app.modals.open_radial(global_menus::build_go_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Drawer,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenCueRadial => {
            app.modals.open_radial(global_menus::build_cue_radial(
                app.doc.project(),
                crate::view::RadialAnchor::Drawer,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenTransportRadial => {
            app.modals.open_radial(global_menus::build_transport_radial(
                &app.transport,
                crate::view::RadialAnchor::Drawer,
            ));
            app.empty_outcome()
        }
        UiCommand::OpenSheet(req) => {
            app.open_sheet_request(req);
            app.empty_outcome()
        }
        UiCommand::YankCord => {
            if let Err(e) = app.authoring.yank_cord(app.doc.project(), app.nav.focus) {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        UiCommand::PlugCord => {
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
        UiCommand::ClearHeldCord => {
            app.authoring.cord_source = None;
            app.empty_outcome()
        }
        UiCommand::YankBlueprint => {
            if let Err(e) = app
                .authoring
                .yank_blueprint(app.doc.project(), app.nav.focus)
            {
                app.status = Some(format!("{e:#}"));
            }
            app.empty_outcome()
        }
        UiCommand::PasteBlueprint => paste_yanked_blueprint(app),
        UiCommand::UnplugFocusedWire => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            match wire_between_endpoints(app.doc.project(), &layout, center_ep, app.nav.focus) {
                Some((wid, _)) => app.run_or_banner(Action::DisconnectWire { wire: wid }),
                None => app.empty_outcome(),
            }
        }
        UiCommand::DissolveFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            app.delete_or_dissolve_node(nid, true)
        }
        UiCommand::DeleteFocusedNode => {
            let ClusterEndpoint::Node(nid) = app.nav.focus else {
                return app.empty_outcome();
            };
            app.delete_or_dissolve_node(nid, false)
        }
        UiCommand::RenameFocusedNode => {
            let layout = solve_current_starfield(app);
            let center_ep = center_endpoint(app);
            let anchor = starfield_endpoint_anchor(&layout, app.nav.focus, center_ep);
            let rad = match app.nav.focus {
                ClusterEndpoint::Node(nid) => {
                    menus::build_rename_node_radial(app.doc.project(), nid, anchor)
                }
                ClusterEndpoint::FoldedGroup(gid) => {
                    menus::build_rename_group_radial(app.doc.project(), gid, anchor)
                }
            };
            if let Some(r) = rad {
                app.modals.open_radial(r);
            }
            app.empty_outcome()
        }
        UiCommand::ToggleFocusedMute => toggle_endpoint_flag(app, app.nav.focus, true),
        UiCommand::ToggleFocusedSolo => toggle_endpoint_flag(app, app.nav.focus, false),
        UiCommand::ClearAllSolos => {
            let actions: Vec<Action> = app
                .doc
                .project()
                .graph
                .nodes()
                .iter()
                .filter_map(|(&nid, n)| {
                    n.solo.then_some(Action::SetNodeSolo {
                        node: nid,
                        solo: false,
                    })
                })
                .collect();
            if actions.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::Transaction { actions })
            }
        }
        UiCommand::UnmuteAllNodes => {
            let actions: Vec<Action> = app
                .doc
                .project()
                .graph
                .nodes()
                .iter()
                .filter_map(|(&nid, n)| {
                    n.muted.then_some(Action::SetNodeMute {
                        node: nid,
                        muted: false,
                    })
                })
                .collect();
            if actions.is_empty() {
                app.empty_outcome()
            } else {
                app.run_or_banner(Action::Transaction { actions })
            }
        }
        UiCommand::TogglePlay => app.run_or_banner(Action::SetPlay {
            playing: !app.transport.playing,
        }),
        UiCommand::ToggleVamp => app.run_or_banner(Action::SetVamp {
            enabled: !app.transport.vamp,
        }),
        UiCommand::ToggleFollow => app.run_or_banner(Action::SetFollow {
            enabled: !app.transport.follow,
        }),
        UiCommand::ToggleAudition => app.toggle_focused_audition(),
        UiCommand::StopAudition => app.stop_audition(),
        UiCommand::NudgeBpm(delta) => {
            let next = (app.doc.project().meta.bpm + f64::from(delta))
                .clamp(MIN_DEFAULT_BPM, MAX_DEFAULT_BPM);
            app.run_or_banner(Action::SetTempo { bpm: next })
        }
        UiCommand::NudgeSwing(delta_pct) => {
            let next = (app.doc.project().meta.swing + f32::from(delta_pct) * 0.01).clamp(0.0, 0.5);
            app.run_or_banner(Action::SetSwing { swing: next })
        }
        UiCommand::AudioPanic => {
            let mut cmds = app.jam.release_all();
            if app.audition.is_active() {
                let stop_out = app.stop_audition();
                cmds.extend(stop_out.commands);
            }
            cmds.push(HostCommand::AllNotesOff);
            app.status = Some("Audio Panic: All Notes Off".into());
            app.outcome_with_commands(cmds)
        }
        UiCommand::CycleTheme => {
            app.config.theme = match app.config.theme {
                ThemeId::CadenceDark => ThemeId::MidnightNeon,
                ThemeId::MidnightNeon => ThemeId::StudioLight,
                ThemeId::StudioLight => ThemeId::CadenceDark,
            };
            let _ = app.host_io.save_user_config(&app.config);
            app.status = Some(format!("Theme: {}", app.config.theme.label()));
            app.empty_outcome()
        }
        UiCommand::ToggleKeyHints => {
            app.config.show_key_hints = !app.config.show_key_hints;
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::ToggleTopBarCpu => {
            app.config.show_top_bar_cpu = !app.config.show_top_bar_cpu;
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::CycleTopBarMeter => {
            app.config.top_bar_meter = match app.config.top_bar_meter {
                TopBarMeterMode::Auto => TopBarMeterMode::Always,
                TopBarMeterMode::Always => TopBarMeterMode::Off,
                TopBarMeterMode::Off => TopBarMeterMode::Auto,
            };
            let _ = app.host_io.save_user_config(&app.config);
            app.empty_outcome()
        }
        UiCommand::JamOctaveDelta(delta) => {
            let oct = app.jam.step_octave(delta);
            app.status = Some(format!("Jam Octave: C{oct}"));
            app.empty_outcome()
        }
        UiCommand::JamVelocityDelta(delta_pct) => {
            let pct = (app.jam.step_velocity(f32::from(delta_pct) * 0.01) * 100.0).round() as u32;
            app.status = Some(format!("Jam Velocity: {pct}%"));
            app.empty_outcome()
        }
        UiCommand::JamToggleAccent => {
            app.jam.accent_latch = !app.jam.accent_latch;
            app.status = Some(if app.jam.accent_latch {
                "Jam Accent Latch: ON".into()
            } else {
                "Jam Accent Latch: OFF".into()
            });
            app.empty_outcome()
        }
        UiCommand::JamCycleChord => {
            app.jam.cycle_chord_latch();
            app.status = Some(format!("Jam Chord Latch: {:?}", app.jam.chord_latch));
            app.empty_outcome()
        }
        UiCommand::JamCycleTarget => {
            let target =
                app.jam
                    .cycle_target(app.doc.project(), app.nav.focus, app.nav.center_id, false);
            if let Some(name) = target
                .and_then(|nid| app.doc.project().graph.node(nid))
                .map(|n| n.name.clone())
            {
                app.status = Some(format!("Jam Target: {name}"));
            }
            app.empty_outcome()
        }
        UiCommand::ArmMidiLearnFocused => {
            let target = app
                .nav
                .last_sculpted_param
                .map(|(nid, pid)| ParamTarget::node(nid, pid))
                .or_else(|| {
                    let nid = app.nav.focus.as_node().unwrap_or(app.nav.center_id);
                    app.doc
                        .project()
                        .graph
                        .node(nid)?
                        .body
                        .param_specs()
                        .iter()
                        .find(|s| s.is_modulatable())
                        .map(|s| ParamTarget::node(nid, s.id))
                });
            if let Some(pt) = target {
                app.run_or_banner(Action::ArmMidiLearn {
                    target: Some(MidiTarget::param(pt)),
                })
            } else {
                app.status = Some("No modulatable parameter on focused node for MIDI Learn".into());
                app.empty_outcome()
            }
        }
        UiCommand::TriggerTestTone => app.start_audition(AuditionCommand::TestTone),
        UiCommand::ToggleAutoRecordTakes => {
            app.config.auto_record_takes = !app.config.auto_record_takes;
            let _ = app.host_io.save_user_config(&app.config);
            app.status = Some(if app.config.auto_record_takes {
                "Auto-Record Takes: ON".into()
            } else {
                "Auto-Record Takes: OFF".into()
            });
            app.empty_outcome()
        }
        UiCommand::FilePrompt(kind) => app.outcome_with_commands(vec![file_prompt_command(kind)]),
        UiCommand::RequestNewProject => {
            app.request_destructive(ConfirmAction::NewProject { title: None })
        }
        UiCommand::RequestQuit => app.request_destructive(ConfirmAction::Quit),
    }
}

fn active_group_for_focus(app: &App) -> Option<GroupId> {
    match app.nav.focus {
        ClusterEndpoint::FoldedGroup(gid) => Some(gid),
        ClusterEndpoint::Node(nid) => app
            .doc
            .project()
            .graph
            .node(nid)
            .and_then(|n| n.group)
            .or_else(|| {
                app.doc
                    .project()
                    .graph
                    .node(app.nav.center_id)
                    .and_then(|n| n.group)
            }),
    }
}

fn jump_relative_section(app: &mut App, delta: isize) -> AppOutcome {
    let sections: Vec<NodeId> = app
        .doc
        .project()
        .graph
        .nodes()
        .iter()
        .filter_map(|(&nid, n)| matches!(n.body, NodeBody::Section(_)).then_some(nid))
        .collect();
    if sections.is_empty() {
        return app.empty_outcome();
    }
    let cur_idx = sections
        .iter()
        .position(|&s| s == app.nav.active_section)
        .unwrap_or(0) as isize;
    let next = sections[(cur_idx + delta).rem_euclid(sections.len() as isize) as usize];
    app.commit_center(next);
    app.empty_outcome()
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

/// Resolve the best event-producing node (`Transform` / `Variation` / `Notes` / `Euclidean`)
/// for Inline Event Provenance (`Catch ⇧C`) from the active Orbit part, focused node, or upstream feeder.
fn resolve_provenance_target(app: &App) -> Option<NodeId> {
    let project = app.doc.project();
    let is_event_node = |nid: NodeId| {
        project.graph.node(nid).is_some_and(|n| {
            matches!(
                n.body,
                NodeBody::Transform(_)
                    | NodeBody::Variation(_)
                    | NodeBody::Notes(_)
                    | NodeBody::Euclidean(_)
            )
        })
    };
    // 1. Inside ConductorOrbit: inspect the selected Orbit part!
    if let Some(frame) = app.starfield.active_lens() {
        if frame.lens_kind == crate::lens::LensKind::ConductorOrbit {
            let parts = crate::lens::resolve_section_orbit_parts(project, frame.node_id);
            if let Some(&part_id) = parts
                .orbit_part_ids
                .get(
                    app.lens
                        .orbit_selected_part
                        .min(parts.orbit_part_ids.len().saturating_sub(1)),
                )
                .filter(|&&pid| is_event_node(pid))
            {
                return Some(part_id);
            }
        }
        if is_event_node(frame.node_id) {
            return Some(frame.node_id);
        }
    }
    // 2. Focused or center node directly if it produces events.
    if let Some(nid) = app.starfield.focus_id.as_node() {
        if is_event_node(nid) {
            return Some(nid);
        }
        // Walk 1-hop upstream event wire feeding a voice/split node.
        if let Some(up) = project
            .graph
            .wires()
            .values()
            .find(|w| !w.muted && w.to.0 == nid && is_event_node(w.from.0))
            .map(|w| w.from.0)
        {
            return Some(up);
        }
    }
    if is_event_node(app.starfield.center_id) {
        return Some(app.starfield.center_id);
    }
    // 3. Fallback: first Transform/Variation in the project, else first Notes/Euclidean.
    project
        .graph
        .nodes()
        .values()
        .find(|n| matches!(n.body, NodeBody::Transform(_) | NodeBody::Variation(_)))
        .or_else(|| {
            project
                .graph
                .nodes()
                .values()
                .find(|n| matches!(n.body, NodeBody::Notes(_) | NodeBody::Euclidean(_)))
        })
        .map(|n| n.id)
}
