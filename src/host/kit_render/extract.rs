//! Source pad extraction, boundary-port inference, and isolated pad stem rendering
//! for `--render-kit`.

use anyhow::{bail, ensure, Context, Result};
use cadence_core::assets::load_graph_samples;
use cadence_core::eval::{compile_audition_score, compile_execution_plan};
use cadence_core::graph::{
    load_preset, load_project, InPort, NodeBody, NodeId, OutPort, ParamId, Project, ProjectGraph,
    SubgraphPreset, WirePayload,
};
use cadence_core::rack::{drum_midi, MAX_ZONES};
use cadence_core::sampler::SampleLibrary;
use cadence_engine::audio::{render_graph_project_f32, render_schedule_f32};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// Sample-accurate onset threshold for leading silence detection.
pub(super) const ONSET_THRESHOLD: f32 = 1e-6;

pub(super) enum SourceDocument {
    Preset(SubgraphPreset),
    Project(Project),
}

#[derive(Clone, Debug)]
pub(super) struct SourcePad {
    pub name: String,
    pub midi: u8,
    pub choke_group: Option<u8>,
    pub preset: SubgraphPreset,
    pub pins: Vec<(String, NodeId, ParamId)>,
    pub project_nodes: Option<BTreeSet<NodeId>>,
}

pub(super) fn slugify_voice(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !out.ends_with('-')
            && !out.is_empty()
        {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "voice".into()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn truncate_printable(raw: &str, max_chars: usize, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn load_source_document(path: &Path) -> Result<SourceDocument> {
    match load_preset(path) {
        Ok(preset) => Ok(SourceDocument::Preset(preset)),
        Err(preset_err) => match load_project(path) {
            Ok(project) => Ok(SourceDocument::Project(project)),
            Err(_) => Err(preset_err)
                .with_context(|| format!("Loading source kit preset {}", path.display())),
        },
    }
}

fn is_modular_voice_body(body: &NodeBody) -> bool {
    matches!(
        body,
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
}

fn is_audio_leaf_body(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Vca(_)
            | NodeBody::Sampler(_)
            | NodeBody::Vco(_)
            | NodeBody::Noise(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
            | NodeBody::Resonator(_)
    )
}

type PadBoundaryPorts = (Option<(NodeId, InPort)>, Option<(NodeId, OutPort)>);

fn infer_pad_ports(graph: &ProjectGraph) -> PadBoundaryPorts {
    let mut entry = None;
    for (&nid, node) in graph.nodes() {
        match &node.body {
            NodeBody::Sampler(_) => {
                entry = Some((nid, InPort::Events));
                break;
            }
            NodeBody::Vco(_) if entry.is_none() => {
                entry = Some((nid, InPort::Events));
            }
            NodeBody::Resonator(_) if entry.is_none() => {
                entry = Some((nid, InPort::Events));
            }
            NodeBody::Env(_) if entry.is_none() => {
                entry = Some((nid, InPort::Events));
            }
            NodeBody::Noise(_) if entry.is_none() => {
                entry = Some((nid, InPort::Events));
            }
            _ => {}
        }
    }

    let node_ids: BTreeSet<NodeId> = graph.nodes().keys().copied().collect();
    let terminal_vca = graph.nodes().iter().find_map(|(&nid, n)| {
        (matches!(n.body, NodeBody::Vca(_))
            && !graph
                .wires()
                .values()
                .any(|w| w.from == (nid, OutPort::Out) && node_ids.contains(&w.to.0)))
        .then_some(nid)
    });
    let exit_nid = terminal_vca.or_else(|| {
        graph.nodes().iter().find_map(|(&nid, n)| {
            (is_audio_leaf_body(&n.body)
                && !graph
                    .wires()
                    .values()
                    .any(|w| w.from == (nid, OutPort::Out) && node_ids.contains(&w.to.0)))
            .then_some(nid)
        })
    });
    (entry, exit_nid.map(|nid| (nid, OutPort::Out)))
}

fn finalize_pad_preset(mut preset: SubgraphPreset) -> Result<SubgraphPreset> {
    let gids: Vec<_> = preset.graph.groups().keys().copied().collect();
    for gid in gids {
        let _ = preset.graph.unwrap_group(gid);
    }
    let (entry, exit) = infer_pad_ports(&preset.graph);
    preset.entry_port = entry;
    preset.exit_port = exit;
    preset.validate()?;
    Ok(preset)
}

fn collect_pad_component(graph: &ProjectGraph, seed: NodeId) -> BTreeSet<NodeId> {
    let mut comp = BTreeSet::new();
    let Some(seed_node) = graph.node(seed) else {
        return comp;
    };
    if !is_modular_voice_body(&seed_node.body) {
        return comp;
    }
    let mut queue = VecDeque::from([seed]);
    comp.insert(seed);
    while let Some(cur) = queue.pop_front() {
        for w in graph.wires().values() {
            if w.muted
                || !matches!(
                    w.to.1,
                    InPort::AudioIn
                        | InPort::PitchCv
                        | InPort::TrigIn
                        | InPort::FmIn
                        | InPort::PwCv
                        | InPort::Cv
                )
            {
                continue;
            }
            if w.from.0 == cur
                && graph
                    .node(w.to.0)
                    .is_some_and(|n| is_modular_voice_body(&n.body))
                && comp.insert(w.to.0)
            {
                queue.push_back(w.to.0);
            } else if w.to.0 == cur
                && graph
                    .node(w.from.0)
                    .is_some_and(|n| is_modular_voice_body(&n.body))
                && comp.insert(w.from.0)
            {
                queue.push_back(w.from.0);
            }
        }
    }
    comp
}

fn extract_pads_from_splits(graph: &ProjectGraph, from_project: bool) -> Result<Vec<SourcePad>> {
    let mut pads = Vec::new();
    let mut used_notes = Vec::new();
    let mut seen_components: Vec<BTreeSet<NodeId>> = Vec::new();

    for (&split_id, split_node) in graph.nodes() {
        if !matches!(split_node.body, NodeBody::Split(_)) {
            continue;
        }
        let mut out_wires: Vec<_> = graph
            .wires()
            .values()
            .filter(|w| !w.muted && w.from == (split_id, OutPort::Out))
            .copied()
            .collect();
        out_wires.sort_by_key(|w| match w.payload {
            WirePayload::Events(r) => (r.low_midi, r.high_midi, w.id.get()),
            _ => (127, 127, w.id.get()),
        });

        for w in out_wires {
            if pads.len() >= MAX_ZONES {
                break;
            }
            let WirePayload::Events(route) = w.payload else {
                continue;
            };
            let comp = collect_pad_component(graph, w.to.0);
            if comp.is_empty() || seen_components.contains(&comp) {
                continue;
            }
            seen_components.push(comp.clone());

            let pad_name = graph
                .node(w.to.0)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| format!("Pad {}", pads.len() + 1));
            let raw_preset = SubgraphPreset::extract(
                graph,
                truncate_printable(&pad_name, 80, "Drum"),
                Some("Drum".into()),
                &comp,
            )?;
            let pad_preset = finalize_pad_preset(raw_preset)?;
            let midi = route.root_override.unwrap_or(route.low_midi).min(127);
            let (_, inferred_choke) = drum_midi::infer_mapping(&pad_name, &used_notes);
            used_notes.push(midi);
            let pins = graph
                .groups()
                .values()
                .flat_map(|g| g.macro_pins.iter())
                .filter(|(_, _, nid, _)| comp.contains(nid))
                .map(|(_, label, nid, pid)| (label.clone(), *nid, *pid))
                .collect();
            pads.push(SourcePad {
                name: truncate_printable(&pad_name, 32, "Pad"),
                midi,
                choke_group: route.choke_group.or(inferred_choke),
                preset: pad_preset,
                pins,
                project_nodes: from_project.then_some(comp),
            });
        }
    }
    Ok(pads)
}

pub(super) fn extract_source_pads(
    doc: &SourceDocument,
    sample_rate: u32,
) -> Result<(String, Vec<SourcePad>)> {
    match doc {
        SourceDocument::Preset(preset) => {
            preset.validate()?;
            let split_pads = extract_pads_from_splits(&preset.graph, false)?;
            if !split_pads.is_empty() {
                return Ok((preset.name.clone(), split_pads));
            }
            let all_nodes: BTreeSet<NodeId> = preset.graph.nodes().keys().copied().collect();
            let raw = SubgraphPreset::extract(
                &preset.graph,
                truncate_printable(&preset.name, 80, "Drum"),
                Some("Drum".into()),
                &all_nodes,
            )?;
            let pad_preset = finalize_pad_preset(raw)?;
            let (midi, choke_group) = drum_midi::infer_mapping(&preset.name, &[]);
            let pins = preset
                .graph
                .groups()
                .values()
                .flat_map(|g| g.macro_pins.iter())
                .map(|(_, label, nid, pid)| (label.clone(), *nid, *pid))
                .collect();
            Ok((
                preset.name.clone(),
                vec![SourcePad {
                    name: truncate_printable(&preset.name, 32, "Pad"),
                    midi,
                    choke_group,
                    preset: pad_preset,
                    pins,
                    project_nodes: None,
                }],
            ))
        }
        SourceDocument::Project(project) => {
            project.validate()?;
            let split_pads = extract_pads_from_splits(&project.graph, true)?;
            if !split_pads.is_empty() {
                return Ok((project.meta.title.clone(), split_pads));
            }

            let plan = compile_execution_plan(project, sample_rate)?;
            let mut pads = Vec::new();
            let mut used_notes = Vec::new();
            for vg in &plan.voice_groups {
                if pads.len() >= MAX_ZONES {
                    break;
                }
                let members: BTreeSet<NodeId> = vg
                    .zone_members
                    .iter()
                    .flat_map(|(_, m)| m.iter().copied())
                    .collect();
                if members.is_empty()
                    || members
                        .iter()
                        .all(|&nid| project.graph.node(nid).is_none_or(|n| n.muted))
                {
                    continue;
                }
                let name = vg
                    .group_id
                    .and_then(|gid| project.graph.group(gid))
                    .map(|g| g.name.clone())
                    .or_else(|| {
                        members
                            .first()
                            .and_then(|&nid| project.graph.node(nid))
                            .map(|n| n.name.clone())
                    })
                    .unwrap_or_else(|| format!("Pad {}", pads.len() + 1));
                let pins = vg
                    .group_id
                    .and_then(|gid| project.graph.group(gid))
                    .map(|g| {
                        g.macro_pins
                            .iter()
                            .filter(|(_, _, nid, _)| members.contains(nid))
                            .map(|(_, label, nid, pid)| (label.clone(), *nid, *pid))
                            .collect()
                    })
                    .unwrap_or_default();
                let (midi, choke_group) = drum_midi::infer_mapping(&name, &used_notes);
                used_notes.push(midi);
                let raw = SubgraphPreset::extract(
                    &project.graph,
                    truncate_printable(&name, 80, "Drum"),
                    Some("Drum".into()),
                    &members,
                )?;
                let pad_preset = finalize_pad_preset(raw)?;
                pads.push(SourcePad {
                    name: truncate_printable(&name, 32, "Pad"),
                    midi,
                    choke_group,
                    preset: pad_preset,
                    pins,
                    project_nodes: Some(members),
                });
            }
            ensure!(
                !pads.is_empty(),
                "Source project '{}' has no active Split pads or voice groups to export",
                project.meta.title
            );
            Ok((project.meta.title.clone(), pads))
        }
    }
}

pub(super) fn render_pad_stem(
    doc: &SourceDocument,
    pad: &SourcePad,
    source_path: &Path,
    extra_sample_dirs: &[PathBuf],
    sample_roots_only: bool,
    sample_rate: u32,
) -> Result<Vec<[f32; 2]>> {
    let mut library = if sample_roots_only {
        SampleLibrary::from_roots(extra_sample_dirs, Some(source_path))
    } else {
        SampleLibrary::discover(extra_sample_dirs, Some(source_path))
    };

    // When the source is a full `Project` without a `Split` router and has arranged events
    // driving this voice's nodes, render the soloed project directly; otherwise synthesize
    // an isolated audition trigger via `compile_audition_score` + `render_schedule_f32`.
    if let (SourceDocument::Project(src_proj), Some(proj_nodes)) = (doc, &pad.project_nodes) {
        if src_proj
            .graph
            .nodes()
            .values()
            .all(|n| !matches!(n.body, NodeBody::Split(_)))
        {
            let mut solo_proj = src_proj.clone();
            let all_ids: Vec<NodeId> = solo_proj.graph.nodes().keys().copied().collect();
            for nid in all_ids {
                if let Some(node) = solo_proj.graph.node_mut(nid) {
                    node.solo = proj_nodes.contains(&nid);
                    if proj_nodes.contains(&nid) {
                        node.muted = false;
                    }
                }
            }
            let solo_plan = compile_execution_plan(&solo_proj, sample_rate)?;
            if !solo_plan.score.events.is_empty() {
                let loaded = load_graph_samples(&solo_proj, &mut library);
                if let Some(first) = loaded.issues.first() {
                    bail!(
                        "Source project '{}' has unavailable sample '{}': {}",
                        source_path.display(),
                        first.instrument_name,
                        first.message
                    );
                }
                let (report, frames) =
                    render_graph_project_f32(&solo_proj, loaded.bank, sample_rate)?;
                ensure!(
                    report.channels.iter().all(|c| !c.clipped),
                    "Voice '{}' clipped during render (reduce gain in source project)",
                    pad.name
                );
                if frames
                    .iter()
                    .any(|f| f[0].abs().max(f[1].abs()) > ONSET_THRESHOLD)
                {
                    return Ok(frames);
                }
            }
        }
    }

    let mut pad_proj = Project::new(&pad.name);
    if let SourceDocument::Project(src_proj) = doc {
        pad_proj.meta.bpm = src_proj.meta.bpm;
        pad_proj.meta.time_signature = src_proj.meta.time_signature;
    }
    let master_id = pad_proj
        .graph
        .master_bus_id()
        .context("Pad render project missing Master bus")?;
    let ins = pad_proj.graph.insert_preset(&pad.preset)?;
    for &nid in ins.node_map.values() {
        if let Some(NodeBody::Sampler(smp)) = pad_proj.graph.node_mut(nid).map(|n| &mut n.body) {
            smp.root_midi = pad.midi;
        }
    }
    let (exit_nid, exit_port) = ins
        .exit_port
        .or_else(|| {
            pad_proj
                .graph
                .nodes()
                .keys()
                .next()
                .map(|&n| (n, OutPort::Out))
        })
        .with_context(|| format!("Pad '{}' has no audio output node", pad.name))?;
    pad_proj.graph.connect_wire(
        (exit_nid, exit_port),
        (master_id, InPort::AudioIn),
        WirePayload::signal_default(),
    )?;

    let loaded = load_graph_samples(&pad_proj, &mut library);
    if let Some(first) = loaded.issues.first() {
        bail!(
            "Source '{}' has unavailable sample on '{}': {}",
            source_path.display(),
            first.instrument_name,
            first.message
        );
    }

    let score = compile_audition_score(&pad_proj, exit_nid)?;
    let total_steps = (score.step_ranges.len() as u64).max(1);
    let (report, frames) =
        render_schedule_f32(&[(0, &score)], 0, total_steps, loaded.bank, sample_rate)?;
    ensure!(
        report.channels.iter().all(|c| !c.clipped),
        "Voice '{}' clipped during render (reduce gain in source preset)",
        pad.name
    );
    Ok(frames)
}
