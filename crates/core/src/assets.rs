//! Sample preparation and performance-readiness diagnostics.
//!
//! Structural project validity is independent of whether its external assets
//! can be loaded. Keep the score intact while reporting every unavailable part.

use crate::rack::module_sample_key;
use crate::runtime::{lookup_sample_in_bank, sort_sample_bank, SampleBank};
use crate::sampler::{load_sample_file, SampleData, SampleLibrary};
use crate::score::ScoreWindow;
use anyhow::{bail, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SampleIssue {
    pub instrument_id: u64,
    pub instrument_name: String,
    pub path: Option<String>,
    pub message: String,
}

#[derive(Debug)]
pub struct SampleLoadReport {
    pub bank: SampleBank,
    pub issues: Vec<SampleIssue>,
}

impl SampleLoadReport {
    pub fn ensure_ready(&self) -> Result<()> {
        ensure_samples_ready(&self.issues)
    }
}

fn issue_label(inst_name: &str, zone_count: usize, zone_name: &str) -> String {
    if zone_count <= 1 {
        inst_name.to_string()
    } else {
        format!("{inst_name} [{zone_name}]")
    }
}

/// Defend public DSP/export APIs against incomplete caller-provided banks.
pub fn ensure_sample_bank_ready(score: &ScoreWindow, bank: &SampleBank) -> Result<()> {
    let sorted = bank.is_sorted_by_key(|(id, _)| *id);
    let mut issues = Vec::new();
    for inst in &score.instruments {
        if !score.required_instrument_ids.contains(&inst.id) {
            continue;
        }
        let zone_count = inst.rack.zones.len();
        for (zone_id, zone, mod_id, smp) in inst.rack.sampler_modules() {
            let key = module_sample_key(inst.id, zone_id, mod_id);
            let path = smp.path.clone();
            let found = if sorted {
                lookup_sample_in_bank(bank, key).map(|(_, s)| s)
            } else {
                bank.iter().find(|(id, _)| *id == key).map(|(_, s)| s)
            };
            let message = if path.is_none() {
                if zone_count <= 1 {
                    Some("No sample assigned; load a sample before rendering")
                } else {
                    Some("Zone sample is unassigned; load a sample before rendering")
                }
            } else if !found.is_some_and(|sample| sample.frames > 0) {
                Some("Required sample has no prepared audio buffer; load or relink it before rendering")
            } else {
                None
            };
            if let Some(message) = message {
                issues.push(SampleIssue {
                    instrument_id: inst.id,
                    instrument_name: issue_label(&inst.name, zone_count, &zone.name),
                    path,
                    message: message.to_string(),
                });
            }
        }
    }
    ensure_samples_ready(&issues)
}

/// Canonical [`SampleBank`] key for a standalone `NodeBody::Sampler` node (`zone = 1, module = 1`).
#[inline]
pub fn standalone_sampler_key(nid: crate::graph::NodeId) -> u64 {
    module_sample_key(nid.get() & 0x3FFF_FFFF, 1, 1)
}

fn load_standalone_samplers_into(
    project: &crate::graph::Project,
    by_path: &std::collections::BTreeMap<&str, &Arc<SampleData>>,
    library: &mut SampleLibrary,
    bank: &mut SampleBank,
    is_file: &impl Fn(&Path) -> bool,
    canonicalize: &impl Fn(&Path) -> Result<PathBuf>,
    load_file: &impl Fn(&Path, Option<String>) -> Result<Arc<SampleData>>,
) {
    for (&nid, node) in project.graph.nodes() {
        let crate::graph::NodeBody::Sampler(smp) = &node.body else {
            continue;
        };
        let key = standalone_sampler_key(nid);
        if bank.iter().any(|&(k, _)| k == key) {
            continue;
        }
        if let Some(path) = smp.path.as_deref() {
            if let Some(&mem_sample) = by_path.get(path) {
                bank.push((key, Arc::clone(mem_sample)));
            } else if let Ok(sample) = library.load_with(path, is_file, canonicalize, load_file) {
                bank.push((key, sample));
            }
        }
    }
}

/// Prepare a sorted [`SampleBank`] and readiness [`SampleIssue`]s for an already-compiled
/// [`ScoreWindow`] of `project`, prioritizing `in_memory` `NodeId` sample buffers (such as
/// unsaved destructive sample edits) over disk loads via `library`.
#[allow(clippy::too_many_arguments)]
pub fn prepare_score_samples_with(
    project: &crate::graph::Project,
    score: &ScoreWindow,
    voice_groups: Option<&[crate::eval::CompiledVoiceGroup]>,
    in_memory: &std::collections::BTreeMap<crate::graph::NodeId, Arc<SampleData>>,
    library: &mut SampleLibrary,
    is_file: impl Fn(&Path) -> bool,
    canonicalize: impl Fn(&Path) -> Result<PathBuf>,
    load_file: impl Fn(&Path, Option<String>) -> Result<Arc<SampleData>>,
) -> SampleLoadReport {
    let mut by_path: std::collections::BTreeMap<&str, &Arc<SampleData>> =
        std::collections::BTreeMap::new();
    for (&nid, sample) in in_memory {
        if let Some(crate::graph::NodeBody::Sampler(sm)) = project.graph.node(nid).map(|n| &n.body)
        {
            if let Some(p) = sm.path.as_deref() {
                by_path.insert(p, sample);
            }
        }
    }

    let mut report = SampleLoadReport {
        bank: Vec::new(),
        issues: Vec::new(),
    };
    if let Some(vgs) = voice_groups {
        for vg in vgs {
            for (&nid, &(zid, mid)) in &vg.node_to_module {
                if let Some(buf) = in_memory.get(&nid) {
                    report
                        .bank
                        .push((module_sample_key(vg.inst_id, zid, mid), Arc::clone(buf)));
                }
            }
        }
    }
    for (&nid, buf) in in_memory {
        report
            .bank
            .push((standalone_sampler_key(nid), Arc::clone(buf)));
    }

    for inst in &score.instruments {
        let zone_count = inst.rack.zones.len();
        for (zone_id, zone, mod_id, smp) in inst.rack.sampler_modules() {
            let key = module_sample_key(inst.id, zone_id, mod_id);
            if report.bank.iter().any(|&(k, _)| k == key) {
                continue;
            }
            let path = smp.path.as_deref();
            let message = match path {
                Some(p) if by_path.contains_key(p) => {
                    report.bank.push((key, Arc::clone(by_path[p])));
                    continue;
                }
                Some(p) => match library.load_with(p, &is_file, &canonicalize, &load_file) {
                    Ok(sample) => {
                        report.bank.push((key, sample));
                        continue;
                    }
                    Err(error) => format!("{error:#}"),
                },
                None => {
                    if zone_count <= 1 {
                        "No sample assigned; load a sample before rendering".to_string()
                    } else {
                        format!("Zone {} has no sample assigned", zone.name)
                    }
                }
            };
            report.issues.push(SampleIssue {
                instrument_id: inst.id,
                instrument_name: issue_label(&inst.name, zone_count, &zone.name),
                path: path.map(str::to_string),
                message,
            });
        }
    }

    load_standalone_samplers_into(
        project,
        &by_path,
        library,
        &mut report.bank,
        &is_file,
        &canonicalize,
        &load_file,
    );
    sort_sample_bank(&mut report.bank);
    report
}

/// Prepare all sampler assets referenced anywhere in a [`crate::graph::Project`]
/// (covering both compiled voice/rig instruments and standalone `Sampler` nodes for audition).
pub fn load_graph_samples(
    project: &crate::graph::Project,
    library: &mut SampleLibrary,
) -> SampleLoadReport {
    load_graph_samples_with(
        project,
        library,
        |p| p.is_file(),
        |p| Ok(p.canonicalize()?),
        |p, lbl| load_sample_file(p, lbl),
    )
}

/// Host-I/O-injectable variant of [`load_graph_samples`].
pub fn load_graph_samples_with(
    project: &crate::graph::Project,
    library: &mut SampleLibrary,
    is_file: impl Fn(&Path) -> bool,
    canonicalize: impl Fn(&Path) -> Result<PathBuf>,
    load_file: impl Fn(&Path, Option<String>) -> Result<Arc<SampleData>>,
) -> SampleLoadReport {
    let empty_mem = std::collections::BTreeMap::new();
    match crate::eval::compile_execution_plan(project, crate::dsp::DEFAULT_SAMPLE_RATE_HZ) {
        Ok(plan) => prepare_score_samples_with(
            project,
            &plan.score,
            Some(&plan.voice_groups),
            &empty_mem,
            library,
            is_file,
            canonicalize,
            load_file,
        ),
        Err(_) => {
            let mut report = SampleLoadReport {
                bank: Vec::new(),
                issues: Vec::new(),
            };
            let empty_by_path = std::collections::BTreeMap::new();
            load_standalone_samplers_into(
                project,
                &empty_by_path,
                library,
                &mut report.bank,
                &is_file,
                &canonicalize,
                &load_file,
            );
            sort_sample_bank(&mut report.bank);
            report
        }
    }
}

/// Reject an unready resource set with every part/path diagnostic intact.
pub fn ensure_samples_ready(issues: &[SampleIssue]) -> Result<()> {
    if issues.is_empty() {
        return Ok(());
    }
    let details = issues
        .iter()
        .map(|issue| {
            format!(
                "{} (instrument {}, {}): {}",
                issue.instrument_name,
                issue.instrument_id,
                issue.path.as_deref().unwrap_or("unassigned"),
                issue.message,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    bail!("Project is not ready for audio rendering:\n{details}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::compile_graph_project;
    use crate::graph::{InPort, NodeBody, OutPort, Project, WirePayload};
    use crate::rack::{SamplerModule, VcoModule};
    use std::fs;

    #[test]
    fn reports_all_missing_invalid_and_unassigned_assets_without_changing_the_score() {
        let folder = tempfile::tempdir().unwrap();
        let invalid = folder.path().join("broken.wav");
        fs::write(&invalid, b"not an audio file").unwrap();

        let mut project = Project::new("Sampler Issues");
        let master = project
            .graph
            .nodes()
            .iter()
            .find_map(|(&id, n)| matches!(n.body, NodeBody::Bus(_)).then_some(id))
            .unwrap();
        for (idx, path) in [
            (1, Some("./missing.wav")),
            (2, Some("./broken.wav")),
            (3, None),
        ] {
            let smp = project
                .graph
                .insert_node(
                    format!("Sampler {idx}"),
                    NodeBody::Sampler(SamplerModule {
                        path: path.map(str::to_string),
                        ..SamplerModule::default()
                    }),
                )
                .unwrap();
            project
                .graph
                .connect_wire(
                    (smp, OutPort::Out),
                    (master, InPort::AudioIn),
                    WirePayload::signal_default(),
                )
                .unwrap();
        }
        let before = project.clone();
        let mut library = SampleLibrary::from_roots(&[], Some(&folder.path().join("project.json")));
        let report = load_graph_samples(&project, &mut library);
        assert!(report.bank.is_empty());
        assert_eq!(report.issues.len(), 3);
        assert!(report.issues[0].message.contains("not found"));
        assert!(report.issues[1]
            .path
            .as_ref()
            .unwrap()
            .contains("broken.wav"));
        assert!(report.issues[2].path.is_none());
        let error = report.ensure_ready().unwrap_err().to_string();
        assert!(
            error.contains("missing.wav")
                && error.contains("broken.wav")
                && error.contains("unassigned")
        );
        assert_eq!(project, before);
    }

    #[test]
    fn successful_sample_preparation_and_synth_only_projects_are_ready() {
        let mut project = Project::new("Synth Only");
        let master = project
            .graph
            .nodes()
            .iter()
            .find_map(|(&id, n)| matches!(n.body, NodeBody::Bus(_)).then_some(id))
            .unwrap();
        let vco = project
            .graph
            .insert_node("Lead VCO", NodeBody::Vco(VcoModule::default()))
            .unwrap();
        project
            .graph
            .connect_wire(
                (vco, OutPort::Out),
                (master, InPort::AudioIn),
                WirePayload::signal_default(),
            )
            .unwrap();

        let score = compile_graph_project(&project).unwrap();
        let mut library = SampleLibrary::from_roots_only(&[], None);
        let report = load_graph_samples(&project, &mut library);
        assert!(report.issues.is_empty());
        assert!(report.ensure_ready().is_ok());
        assert!(ensure_sample_bank_ready(&score, &report.bank).is_ok());
    }
}
