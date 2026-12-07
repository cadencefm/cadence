//! Domain-decomposed [`Action`] execution (`session`, `meta`, `topology`, and `content_ops`).

pub mod content_ops;
pub mod live_ops;

use crate::action::{Action, AppOutcome, HostCommand, StateReport};
use crate::authoring::{extract_subgraph_from_ref, infer_best_connection};
use crate::document::CoalesceKey;
use crate::App;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::filter_patterns::{FilterGrooveCatalog, MAX_FILTER_GROOVES_BYTES};
use cadence_core::graph::{
    serialize_project_json, InPort, NodeBody, OutPort, Project, ProjectMeta, ScaleSpec,
    WirePayload, MAX_PROJECT_BYTES,
};
use cadence_core::runtime::TransportIntent;

pub fn execute_action(app: &mut App, action: Action) -> Result<AppOutcome> {
    let before_rev = app.doc.revision();
    let mut out = match action {
        Action::GetState { .. }
        | Action::Transaction { .. }
        | Action::Undo
        | Action::Redo
        | Action::New { .. }
        | Action::Save { .. }
        | Action::SaveBundle { .. }
        | Action::Load { .. }
        | Action::Export { .. }
        | Action::ImportExternal { .. }
        | Action::LoadGrooveBank { .. }
        | Action::ReloadGrooveBank => apply_session(app, action)?,

        Action::SetTitle { .. }
        | Action::SetTempo { .. }
        | Action::SetTimeSignature { .. }
        | Action::SetKey { .. }
        | Action::SetSwing { .. }
        | Action::SetEndRule { .. }
        | Action::SetStartSection { .. } => apply_meta(app, action)?,

        Action::CreateNode { .. }
        | Action::RenameNode { .. }
        | Action::DeleteNode { .. }
        | Action::DissolveNode { .. }
        | Action::SpliceNode { .. }
        | Action::CloneSubgraph { .. }
        | Action::InsertPreset { .. }
        | Action::SetNodeMute { .. }
        | Action::SetNodeSolo { .. }
        | Action::ConnectWire { .. }
        | Action::UpdateWire { .. }
        | Action::DisconnectWire { .. }
        | Action::WrapGroup { .. }
        | Action::UnwrapGroup { .. }
        | Action::RenameGroup { .. }
        | Action::SetGroupScope { .. }
        | Action::SetGroupMembers { .. }
        | Action::ToggleGroupFold { .. }
        | Action::PinGroupMacro { .. } => apply_topology(app, action)?,

        other => content_ops::apply_content_or_live(app, other)?,
    };

    // Fast path: single-parameter mutations never alter graph topology, so skip
    // full-graph `nav`/`starfield`/`authoring`/`midi` pruning scans when `mutated_param` is set.
    if out.mutated_param.is_none() {
        app.sanitize_nav();
        app.authoring.sanitize(app.doc.project());
        if app.midi.prune_deleted_targets(app.doc.project()) {
            app.config.midi_mappings = app.midi.bindings.clone();
            let _ = app.host_io.save_user_config(&app.config);
        }
        if app.doc.revision() != before_rev {
            out.non_param_mutation = true;
        }
    }
    out.revision = app.doc.revision();
    out.dirty = app.doc.dirty();
    Ok(out)
}

fn apply_session(app: &mut App, action: Action) -> Result<AppOutcome> {
    let mut out = AppOutcome::default();
    match action {
        Action::GetState { compact } => {
            let p = app.doc.project();
            let resolved = p.resolve_section(app.nav.active_section).ok();
            out.state = Some(StateReport {
                revision: app.doc.revision(),
                dirty: app.doc.dirty(),
                mode: app.mode_name().to_string(),
                title: p.meta.title.clone(),
                bpm: p.meta.bpm,
                active_bpm: resolved.as_ref().map_or(p.meta.bpm, |r| r.bpm),
                time_signature: p.meta.time_signature,
                active_time_signature: resolved
                    .as_ref()
                    .map_or(p.meta.time_signature, |r| r.time_signature),
                playing: app.transport.playing,
                step: app.transport.step,
                center_node: app.nav.center_id,
                active_section: app.nav.active_section,
                nodes: p.graph.nodes().len(),
                wires: p.graph.wires().len(),
                groups: p.graph.groups().len(),
                project: (!compact).then(|| p.clone()),
            });
        }
        Action::Transaction { actions } => {
            let snapshot = app.doc.clone();
            for step in actions {
                match execute_action(app, step) {
                    Ok(sub) => out.merge(sub),
                    Err(err) => {
                        app.doc = snapshot;
                        return Err(err);
                    }
                }
            }
            app.doc.break_coalesce();
        }
        Action::Undo => {
            let lbl = app.doc.undo()?;
            app.status = Some(format!("Undo: {lbl}"));
            out.samples_changed = true;
        }
        Action::Redo => {
            let lbl = app.doc.redo()?;
            app.status = Some(format!("Redo: {lbl}"));
            out.samples_changed = true;
        }
        Action::New { title } => {
            let mut proj = Project::new(title.unwrap_or_else(|| "Untitled".into()));
            let scale =
                ScaleSpec::from_named(app.config.default_root_midi, &app.config.default_scale)
                    .unwrap_or_default();
            proj.meta = ProjectMeta {
                title: proj.meta.title,
                bpm: app.config.default_bpm,
                scale,
                ..proj.meta
            };
            let start = proj.start_section;
            app.doc.replace_clean(proj, None, true)?;
            app.reset_transient_for_new_project(start);
            out.samples_changed = true;
            out.commands
                .push(HostCommand::Transport(TransportIntent::Reset { step: 0 }));
        }
        Action::Save { path } => {
            let dst = path
                .or_else(|| app.doc.project_path().map(std::path::Path::to_path_buf))
                .context("Save requires a destination path when project has not been saved yet")?;
            let bytes = serialize_project_json(app.doc.project())?;
            app.host_io.write_atomic(&dst, MAX_PROJECT_BYTES, &bytes)?;
            app.doc.mark_saved(Some(dst.clone()));
            app.config.record_recent_project_canonical(dst.clone());
            app.status = Some(format!("Saved {}", dst.display()));
            if let Some(pending) = app.pending_confirm_action.take() {
                out.merge(app.execute_confirm_action(pending));
            }
        }
        Action::SaveBundle { dir } => {
            let asset_base = app
                .doc
                .project_path()
                .and_then(std::path::Path::parent)
                .map(std::path::Path::to_path_buf)
                .or_else(|| app.host_io.current_dir().ok())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let lib = app
                .host_io
                .discover_samples(&[], app.doc.project_path(), &app.config);
            let resolved_samplers: std::collections::BTreeMap<_, _> = app
                .doc
                .sample_buffers()
                .iter()
                .map(|(&nid, s)| (nid, s.resolved_path.clone()))
                .collect();
            let (bundled, report) = app.host_io.bundle_project(
                app.doc.project(),
                &asset_base,
                &lib,
                &resolved_samplers,
                &dir,
            )?;
            app.doc
                .mark_bundled_saved(bundled, report.project_path.clone())?;
            app.config
                .record_recent_project_canonical(report.bundle_dir.clone());
            app.status = Some(format!(
                "Saved bundle {} ({})",
                report.bundle_dir.display(),
                crate::sheet::pluralize(report.samples_copied, "sample", "samples")
            ));
            if let Some(pending) = app.pending_confirm_action.take() {
                out.merge(app.execute_confirm_action(pending));
            }
        }
        Action::Load { path } => {
            let (proj, resolved_project_path) = app.host_io.load_project_or_bundle(&path)?;
            app.replace_project_clean(proj, Some(resolved_project_path), true)?;
            app.config.record_recent_project_canonical(path);
            out.samples_changed = true;
            out.commands
                .push(HostCommand::Transport(TransportIntent::Reset { step: 0 }));
        }
        Action::Export { path, bars, stems } => {
            out.commands
                .push(HostCommand::ExportWav { path, bars, stems });
        }
        Action::ImportExternal { path } => {
            let (proj, import_status) =
                app.host_io
                    .import_external_with_context(&path, &[], &app.config)?;
            app.replace_project_clean(proj, None, false)?;
            app.config.record_recent_project_canonical(path.clone());
            app.status = import_status.or_else(|| Some(format!("Imported {}", path.display())));
            out.samples_changed = true;
            out.commands
                .push(HostCommand::Transport(TransportIntent::Reset { step: 0 }));
        }
        Action::LoadGrooveBank { path } => {
            let bytes = app
                .host_io
                .read_bounded(&path, MAX_FILTER_GROOVES_BYTES)
                .with_context(|| format!("Failed to read groove bank {}", path.display()))?;
            let catalog = FilterGrooveCatalog::parse_bytes(&bytes)
                .with_context(|| format!("Invalid groove bank {}", path.display()))?
                .with_source_path(path.clone());
            let count = catalog.len();
            app.filter_grooves = catalog;
            app.doc.bump_revision();
            app.status = Some(format!(
                "Loaded groove bank {} ({})",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
                crate::sheet::pluralize(count, "groove", "grooves")
            ));
        }
        Action::ReloadGrooveBank => {
            app.reload_filter_grooves();
            let count = app.filter_grooves.len();
            app.doc.bump_revision();
            app.status = Some(format!(
                "Reloaded groove bank ({})",
                crate::sheet::pluralize(count, "groove", "grooves")
            ));
        }
        _ => unreachable!(),
    }
    Ok(out)
}

fn apply_meta(app: &mut App, action: Action) -> Result<AppOutcome> {
    match action {
        Action::SetTitle { title } => {
            app.doc.commit("Set Title", None, |p, _| {
                p.meta.title = title;
                Ok(())
            })?;
        }
        Action::SetTempo { bpm } => {
            app.doc
                .commit("Set Tempo", Some(CoalesceKey::ProjectBpm), |p, _| {
                    p.meta.bpm = bpm;
                    Ok(())
                })?;
        }
        Action::SetTimeSignature { time_signature } => {
            app.doc.commit("Set Time Signature", None, |p, _| {
                p.meta.time_signature = time_signature;
                Ok(())
            })?;
        }
        Action::SetKey { scale } => {
            app.doc.commit("Set Key", None, |p, _| {
                p.meta.scale = scale;
                Ok(())
            })?;
        }
        Action::SetSwing { swing } => {
            app.doc
                .commit("Set Swing", Some(CoalesceKey::ProjectSwing), |p, _| {
                    p.meta.swing = swing;
                    Ok(())
                })?;
        }
        Action::SetEndRule { end_rule } => {
            app.doc.commit("Set End Rule", None, |p, _| {
                p.meta.end_rule = end_rule;
                Ok(())
            })?;
        }
        Action::SetStartSection { section } => {
            app.doc.commit("Set Start Section", None, |p, _| {
                p.start_section = section;
                Ok(())
            })?;
        }
        _ => unreachable!(),
    }
    Ok(AppOutcome::default())
}

fn apply_topology(app: &mut App, action: Action) -> Result<AppOutcome> {
    let mut out = AppOutcome::default();
    match action {
        Action::CreateNode { name, body, group } => {
            let is_sampler = matches!(&body, NodeBody::Sampler(_));
            let preloaded_sample = match &body {
                NodeBody::Sampler(sm) => sm
                    .path
                    .as_deref()
                    .and_then(|path| app.load_sample_via_host(path).ok()),
                _ => None,
            };
            let nid = app.doc.commit("Create Node", None, |p, samples| {
                let id = p.graph.insert_node(name, body)?;
                if let Some(gid) = group {
                    let g = p.graph.group_mut(gid).context("Target group missing")?;
                    g.members.insert(id);
                    if let Some(n) = p.graph.node_mut(id) {
                        n.group = Some(gid);
                    }
                }
                if let Some(buf) = preloaded_sample {
                    samples.insert(id, buf);
                }
                Ok(id)
            })?;
            out.created_node = Some(nid);
            out.samples_changed = is_sampler;
        }
        Action::RenameNode { node, name } => {
            app.doc.commit("Rename Node", None, |p, _| {
                let n = p.graph.node_mut(node).context("Node does not exist")?;
                n.name = name;
                Ok(())
            })?;
        }
        Action::DeleteNode { node } => {
            let is_sampler = matches!(
                app.doc.project().graph.node(node).map(|n| &n.body),
                Some(NodeBody::Sampler(_))
            );
            app.doc.commit("Delete Node", None, |p, _| {
                p.remove_node(node)?;
                Ok(())
            })?;
            out.samples_changed = is_sampler;
        }
        Action::DissolveNode { node } => {
            let is_sampler = matches!(
                app.doc.project().graph.node(node).map(|n| &n.body),
                Some(NodeBody::Sampler(_))
            );
            let healed = app
                .doc
                .commit("Dissolve Node", None, |p, _| p.dissolve_node(node))?;
            out.created_wire = healed.first().copied();
            out.samples_changed = is_sampler;
        }
        Action::SpliceNode { wire, name, body } => {
            let is_sampler = matches!(&body, NodeBody::Sampler(_));
            let preloaded_sample = match &body {
                NodeBody::Sampler(sm) => sm
                    .path
                    .as_deref()
                    .and_then(|path| app.load_sample_via_host(path).ok()),
                _ => None,
            };
            let (nid, _, w2) = app.doc.commit("Splice Node", None, |p, samples| {
                let res = p.splice_node(wire, name, body)?;
                if let Some(buf) = preloaded_sample {
                    samples.insert(res.0, buf);
                }
                Ok(res)
            })?;
            out.created_node = Some(nid);
            out.created_wire = Some(w2);
            out.samples_changed = is_sampler;
        }
        Action::CloneSubgraph { source, attach_to } => {
            let preset = extract_subgraph_from_ref(&app.doc.project().graph, &source)?;
            let mut inherited_samples = std::collections::BTreeMap::new();
            for &old_nid in preset.graph.nodes().keys() {
                if let Some(buf) = app.doc.sample_buffer(old_nid) {
                    inherited_samples.insert(old_nid, std::sync::Arc::clone(buf));
                }
            }
            out = insert_preset_into_app(app, preset, attach_to, inherited_samples)?;
        }
        Action::InsertPreset { preset, attach_to } => {
            out =
                insert_preset_into_app(app, preset, attach_to, std::collections::BTreeMap::new())?;
        }
        Action::SetNodeMute { node, muted } => {
            app.doc.commit("Mute Node", None, |p, _| {
                let n = p.graph.node_mut(node).context("Node does not exist")?;
                n.muted = muted;
                Ok(())
            })?;
        }
        Action::SetNodeSolo { node, solo } => {
            app.doc.commit("Solo Node", None, |p, _| {
                let n = p.graph.node_mut(node).context("Node does not exist")?;
                n.solo = solo;
                Ok(())
            })?;
        }
        Action::ConnectWire { from, to, payload } => {
            let wid = app.doc.commit("Connect Wire", None, |p, _| {
                p.graph.connect_wire(from, to, payload)
            })?;
            out.created_wire = Some(wid);
        }
        Action::UpdateWire {
            wire,
            payload,
            muted,
        } => {
            app.doc.commit("Update Wire", None, |p, _| {
                let w = p.graph.wire_mut(wire).context("Wire does not exist")?;
                w.payload = payload;
                if let Some(m) = muted {
                    w.muted = m;
                }
                Ok(())
            })?;
        }
        Action::DisconnectWire { wire } => {
            app.doc.commit("Disconnect Wire", None, |p, _| {
                ensure!(
                    p.graph.disconnect_wire(wire).is_some(),
                    "Wire {wire} does not exist"
                );
                Ok(())
            })?;
        }
        Action::WrapGroup {
            name,
            scope,
            members,
        } => {
            let gid = app.doc.commit("Wrap Group", None, |p, _| {
                p.graph.create_group(name, scope, members)
            })?;
            out.created_group = Some(gid);
        }
        Action::UnwrapGroup { group } => {
            app.doc.commit("Unwrap Group", None, |p, _| {
                ensure!(
                    p.graph.unwrap_group(group).is_some(),
                    "Group {group} does not exist"
                );
                Ok(())
            })?;
        }
        Action::RenameGroup { group, name } => {
            app.doc.commit("Rename Group", None, |p, _| {
                let g = p.graph.group_mut(group).context("Group does not exist")?;
                g.name = name;
                Ok(())
            })?;
        }
        Action::SetGroupScope { group, scope } => {
            app.doc.commit("Set Group Scope", None, |p, _| {
                scope.validate()?;
                let g = p.graph.group_mut(group).context("Group does not exist")?;
                scope.validate_members(&g.members)?;
                g.scope = scope;
                Ok(())
            })?;
        }
        Action::SetGroupMembers { group, members } => {
            app.doc.commit("Update Group Members", None, |p, _| {
                let old = p
                    .graph
                    .group(group)
                    .context("Group does not exist")?
                    .members
                    .clone();
                for nid in old.difference(&members) {
                    if let Some(n) = p.graph.node_mut(*nid) {
                        if n.group == Some(group) {
                            n.group = None;
                        }
                    }
                }
                for &nid in &members {
                    let prev_gid = p
                        .graph
                        .node(nid)
                        .context("Member node does not exist")?
                        .group;
                    if let Some(pg) = prev_gid.filter(|&g| g != group) {
                        if let Some(prev) = p.graph.group_mut(pg) {
                            prev.members.remove(&nid);
                            prev.macro_pins.retain(|&(_, _, m, _)| m != nid);
                        }
                    }
                    if let Some(n) = p.graph.node_mut(nid) {
                        n.group = Some(group);
                    }
                }
                if let Some(g) = p.graph.group_mut(group) {
                    g.members = members.clone();
                    g.macro_pins.retain(|&(_, _, m, _)| members.contains(&m));
                }
                Ok(())
            })?;
        }
        Action::ToggleGroupFold { group } => {
            app.doc.commit("Toggle Group Fold", None, |p, _| {
                let g = p.graph.group_mut(group).context("Group does not exist")?;
                g.folded = !g.folded;
                Ok(())
            })?;
        }
        Action::PinGroupMacro {
            group,
            preferred_tag,
            label,
            node,
            param,
        } => {
            app.doc.commit("Pin Group Macro", None, |p, _| {
                p.graph
                    .pin_group_macro(group, preferred_tag, label, node, param)?;
                Ok(())
            })?;
        }
        _ => bail!("Unhandled topology action"),
    }
    Ok(out)
}

/// Connect a newly created node to `hub_id` according to its attached compass sector.
pub fn wire_attached_node_in_graph(
    p: &mut Project,
    hub_id: NodeId,
    new_id: NodeId,
    dir: crate::keys::CompassDir,
    active_section: NodeId,
) -> Result<()> {
    use crate::keys::CompassDir;
    let hub_body = p.graph.node(hub_id).context("Missing hub")?.body.clone();
    let new_body = p
        .graph
        .node(new_id)
        .context("Missing new node")?
        .body
        .clone();

    match dir {
        CompassDir::West | CompassDir::South | CompassDir::North => {
            // Special case: outgoing Score transition in South on a Section hub.
            if dir == CompassDir::South
                && matches!(hub_body, NodeBody::Section(_))
                && matches!(new_body, NodeBody::Section(_))
            {
                let (from, port, payload) = infer_best_connection(
                    &hub_body,
                    (hub_id, OutPort::Out),
                    &new_body,
                    new_id,
                    None,
                )?;
                p.graph.connect_wire(from, (new_id, port), payload)?;
            } else {
                let (from, port, payload) = infer_best_connection(
                    &new_body,
                    (new_id, OutPort::Out),
                    &hub_body,
                    hub_id,
                    None,
                )?;
                p.graph.connect_wire(from, (hub_id, port), payload)?;
            }
        }
        CompassDir::East => {
            let (from, port, payload) =
                infer_best_connection(&hub_body, (hub_id, OutPort::Out), &new_body, new_id, None)?;
            p.graph.connect_wire(from, (new_id, port), payload)?;
        }
    }

    // Auto-activate root generators (`Notes`, `Euclidean`, `Curve`, `Lfo`, `Env`) in `active_section`.
    if matches!(
        new_body,
        NodeBody::Notes(_)
            | NodeBody::Euclidean(_)
            | NodeBody::Curve(_)
            | NodeBody::Lfo(_)
            | NodeBody::Env(_)
    ) && p
        .graph
        .node(active_section)
        .is_some_and(|n| matches!(n.body, NodeBody::Section(_)))
        && !p.graph.wires().values().any(|w| {
            w.from == (active_section, OutPort::Activate) && w.to == (new_id, InPort::ScoreActivate)
        })
    {
        let _ = p.graph.connect_wire(
            (active_section, OutPort::Activate),
            (new_id, InPort::ScoreActivate),
            WirePayload::activate_default(),
        );
    }
    Ok(())
}

use cadence_core::graph::{NodeId, SubgraphPreset};
use cadence_core::sampler::SampleData;

fn insert_preset_into_app(
    app: &mut App,
    preset: SubgraphPreset,
    attach_to: Option<(NodeId, InPort)>,
    mut preset_samples: std::collections::BTreeMap<NodeId, std::sync::Arc<SampleData>>,
) -> Result<AppOutcome> {
    for (&old_nid, node) in preset.graph.nodes() {
        if preset_samples.contains_key(&old_nid) {
            continue;
        }
        if let NodeBody::Sampler(sm) = &node.body {
            if let Some(path) = sm.path.as_deref() {
                if let Ok(buf) = app.load_sample_via_host(path) {
                    preset_samples.insert(old_nid, buf);
                }
            }
        }
    }
    let (first_node, first_group, wired) =
        app.doc.commit("Insert Subgraph", None, |p, samples| {
            let ins = p.graph.insert_preset(&preset)?;
            for (&old_nid, &new_nid) in &ins.node_map {
                if let Some(buf) = preset_samples.get(&old_nid) {
                    samples.insert(new_nid, std::sync::Arc::clone(buf));
                }
            }
            let mut attached_wire = None;
            if let Some((target_nid, target_port)) = attach_to {
                let exit_sources: Vec<(NodeId, OutPort)> = if let Some(src) = ins.exit_port {
                    vec![src]
                } else if target_port == InPort::AudioIn {
                    preset
                        .terminal_audio_outputs()
                        .into_iter()
                        .filter_map(|(old_nid, port)| {
                            ins.node_map.get(&old_nid).copied().map(|nid| (nid, port))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                for src in exit_sources {
                    let wid = p.graph.connect_wire(
                        src,
                        (target_nid, target_port),
                        WirePayload::signal_default(),
                    )?;
                    if attached_wire.is_none() {
                        attached_wire = Some(wid);
                    }
                }
            }
            let primary = ins.node_map.values().next().copied();
            let primary_group = ins.group_map.values().next().copied();
            Ok((primary, primary_group, attached_wire))
        })?;
    let has_samplers = preset
        .graph
        .nodes()
        .values()
        .any(|n| matches!(n.body, NodeBody::Sampler(_)));
    Ok(AppOutcome {
        created_node: first_node,
        created_group: first_group,
        created_wire: wired,
        samples_changed: has_samplers,
        ..AppOutcome::default()
    })
}
