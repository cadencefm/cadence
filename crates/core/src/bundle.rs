//! Portable `.cadpkg` project bundle exporter and loader: packages a [`Project`] and
//! copies every referenced `NodeBody::Sampler` audio file across the graph into
//! `<bundle_dir>/samples/`, rewriting locators to `./samples/<filename>` and writing
//! all files atomically via [`crate::store`].

use crate::graph::{load_project, save_project, NodeBody, NodeId, Project};
use crate::sampler::{SampleLibrary, MAX_SAMPLE_FILE_BYTES};
use crate::store::{create_dir_all, read_bounded, write_atomic_bytes};
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const BUNDLE_EXTENSION: &str = "cadpkg";
pub const BUNDLE_PROJECT_FILE: &str = "project.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleReport {
    pub bundle_dir: PathBuf,
    pub project_path: PathBuf,
    pub samples_dir: PathBuf,
    pub samples_copied: usize,
    pub missing_samples: Vec<String>,
}

fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push('_');
        }
    }
    if out.is_empty() || out.starts_with('.') {
        format!("sample_{out}")
    } else {
        out
    }
}

fn unique_dest_name(source: &Path, used: &mut BTreeSet<String>) -> String {
    let raw_name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("sample.wav");
    let clean = sanitize_filename(raw_name);
    if used.insert(clean.clone()) {
        return clean;
    }
    let stem = Path::new(&clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sample");
    let ext = Path::new(&clean)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("wav");
    for n in 2..10_000 {
        let candidate = format!("{stem}_{n}.{ext}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    clean
}

fn resolve_sample_source(
    locator: &str,
    asset_base: &Path,
    library: &SampleLibrary,
    hint: Option<&PathBuf>,
) -> Option<PathBuf> {
    if let Some(p) = hint.filter(|p| p.is_file()) {
        return Some(p.clone());
    }
    if let Some(p) = library.resolve_path(locator).filter(|p| p.is_file()) {
        return Some(p);
    }
    let joined = asset_base.join(locator);
    if joined.is_file() {
        return Some(joined);
    }
    let direct = PathBuf::from(locator);
    if direct.is_file() {
        return Some(direct);
    }
    None
}

/// Relativize all `NodeBody::Sampler` assets into `<target_dir>/samples/` and atomically
/// write `<target_dir>/project.json`, returning both the rewritten [`Project`] and [`BundleReport`].
pub fn bundle_graph_project(
    project: &Project,
    asset_base: &Path,
    library: &SampleLibrary,
    resolved_samplers: &BTreeMap<NodeId, PathBuf>,
    target_dir: &Path,
) -> Result<(Project, BundleReport)> {
    create_dir_all(target_dir)
        .with_context(|| format!("Creating bundle directory {}", target_dir.display()))?;
    let samples_dir = target_dir.join("samples");
    let canonical_samples_dir = samples_dir.canonicalize().ok();

    let mut bundled = project.clone();

    // Pass 1: Resolve all sampler source files before touching disk so in-place files
    // already residing inside `<target_dir>/samples/` reserve their basenames first and
    // can never be overwritten by an earlier external sample with a colliding filename.
    let mut resolved_by_node: BTreeMap<NodeId, PathBuf> = BTreeMap::new();
    let mut missing_samples: Vec<String> = Vec::new();
    for (&nid, node) in bundled.graph.nodes() {
        let NodeBody::Sampler(smp) = &node.body else {
            continue;
        };
        let Some(locator) = smp.path.as_deref() else {
            continue;
        };
        match resolve_sample_source(locator, asset_base, library, resolved_samplers.get(&nid)) {
            Some(src) => {
                let canonical = src.canonicalize().unwrap_or(src);
                resolved_by_node.insert(nid, canonical);
            }
            None => missing_samples.push(locator.to_string()),
        }
    }

    let mut used_names: BTreeSet<String> = BTreeSet::new();
    let mut dest_by_canonical: BTreeMap<PathBuf, (String, bool)> = BTreeMap::new();

    // Reserve filenames for samples that are already inside `<target_dir>/samples/` with a safe name.
    if let Some(ref canon_dir) = canonical_samples_dir {
        for canonical in resolved_by_node.values() {
            if dest_by_canonical.contains_key(canonical) {
                continue;
            }
            if canonical.parent() == Some(canon_dir.as_path()) {
                if let Some(fname) = canonical.file_name().and_then(|s| s.to_str()) {
                    let clean = sanitize_filename(fname);
                    if clean == fname && used_names.insert(clean.clone()) {
                        dest_by_canonical.insert(canonical.clone(), (clean, true));
                    }
                }
            }
        }
    }

    // Also reserve any other existing files in `<target_dir>/samples/` that are not in-place sources
    // only if needed? No — unreferenced stale files may be replaced, whereas referenced in-place
    // files are protected above! Now assign unique names for all remaining resolved sources.
    for canonical in resolved_by_node.values() {
        if dest_by_canonical.contains_key(canonical) {
            continue;
        }
        let dest_name = unique_dest_name(canonical, &mut used_names);
        dest_by_canonical.insert(canonical.clone(), (dest_name, false));
    }

    // Pass 2: Copy external samples atomically via bounded reads + `store::write_atomic_bytes`.
    let mut samples_copied = 0usize;
    if !dest_by_canonical.is_empty() {
        create_dir_all(&samples_dir)
            .with_context(|| format!("Creating bundle samples dir {}", samples_dir.display()))?;
    }
    for (canonical, (dest_name, already_in_place)) in &dest_by_canonical {
        if !*already_in_place {
            let dest_path = samples_dir.join(dest_name);
            let payload = read_bounded(canonical, MAX_SAMPLE_FILE_BYTES)
                .with_context(|| format!("Reading sample {}", canonical.display()))?;
            write_atomic_bytes(&dest_path, MAX_SAMPLE_FILE_BYTES, &payload).with_context(|| {
                format!(
                    "Writing bundled sample {} to {}",
                    canonical.display(),
                    dest_path.display()
                )
            })?;
        }
        samples_copied += 1;
    }

    // Rewrite sampler locators on the cloned graph project.
    for (nid, canonical) in &resolved_by_node {
        if let Some((dest_name, _)) = dest_by_canonical.get(canonical) {
            if let Some(node) = bundled.graph.node_mut(*nid) {
                if let NodeBody::Sampler(smp) = &mut node.body {
                    smp.path = Some(format!("./samples/{dest_name}"));
                }
            }
        }
    }

    let project_path = target_dir.join(BUNDLE_PROJECT_FILE);
    save_project(&project_path, &bundled)?;

    Ok((
        bundled,
        BundleReport {
            bundle_dir: target_dir.to_path_buf(),
            project_path,
            samples_dir,
            samples_copied,
            missing_samples,
        },
    ))
}

/// Export a self-contained `.cadpkg` bundle directory (`project.json` + `samples/`).
pub fn export_bundle(
    project: &Project,
    asset_base: &Path,
    library: &SampleLibrary,
    target_dir: &Path,
) -> Result<BundleReport> {
    bundle_graph_project(project, asset_base, library, &BTreeMap::new(), target_dir)
        .map(|(_, report)| report)
}

/// Load a `.cadpkg` bundle directory (or its inner `project.json`), returning the validated
/// [`Project`] alongside its bundle root directory (for resolving `./samples/...` assets).
pub fn load_bundle(bundle_path: &Path) -> Result<(Project, PathBuf)> {
    let (bundle_dir, project_path) = if bundle_path.is_dir() {
        (
            bundle_path.to_path_buf(),
            bundle_path.join(BUNDLE_PROJECT_FILE),
        )
    } else if bundle_path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n == BUNDLE_PROJECT_FILE)
    {
        let dir = bundle_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        (dir, bundle_path.to_path_buf())
    } else {
        bail!(
            "Expected a .{} bundle directory or {}, got {}",
            BUNDLE_EXTENSION,
            BUNDLE_PROJECT_FILE,
            bundle_path.display()
        );
    };
    let project = load_project(&project_path)?;
    Ok((project, bundle_dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{EventRoute, GroupScope, InPort, OutPort, SplitSpec, WirePayload};
    use crate::rack::SamplerModule;

    fn insert_sampler(project: &mut Project, name: &str, path: &str) -> NodeId {
        let smp = SamplerModule {
            path: Some(path.to_string()),
            ..SamplerModule::default()
        };
        project
            .graph
            .insert_node(name, NodeBody::Sampler(smp))
            .unwrap()
    }

    fn sampler_path(project: &Project, id: NodeId) -> Option<&str> {
        match &project.graph.node(id)?.body {
            NodeBody::Sampler(s) => s.path.as_deref(),
            _ => None,
        }
    }

    #[test]
    fn export_and_load_bundle_roundtrips_samples_and_rewrites_paths() {
        let src_dir = tempfile::tempdir().unwrap();
        std::fs::write(src_dir.path().join("kick hit.wav"), b"RIFF0000WAVE").unwrap();

        let mut project = Project::new("Bundle Song");
        let kick_id = insert_sampler(&mut project, "Bundled Kick", "./kick hit.wav");

        let out_dir = tempfile::tempdir().unwrap();
        let bundle_dir = out_dir.path().join("song.cadpkg");
        let library = SampleLibrary::from_roots_only(&[], None);
        let report = export_bundle(&project, src_dir.path(), &library, &bundle_dir).unwrap();

        assert_eq!(report.samples_copied, 1);
        assert!(report.missing_samples.is_empty());
        assert!(bundle_dir.join("samples/kick_hit.wav").is_file());

        let raw = std::fs::read(&report.project_path).unwrap();
        assert!(raw.ends_with(b"\n") && !raw.ends_with(b"\n\n"));

        let (reloaded, resolved_dir) = load_bundle(&bundle_dir).unwrap();
        assert_eq!(resolved_dir, bundle_dir);
        assert_eq!(
            sampler_path(&reloaded, kick_id),
            Some("./samples/kick_hit.wav")
        );
    }

    #[test]
    fn bundle_supports_split_kit_hints_deduplication_and_partial_missing() {
        let src_dir = tempfile::tempdir().unwrap();
        let hat_wav = src_dir.path().join("hat.wav");
        std::fs::write(&hat_wav, b"RIFF_HAT_WAVE").unwrap();

        let hidden_dir = tempfile::tempdir().unwrap();
        let snare_hint = hidden_dir.path().join("snare_hint.wav");
        std::fs::write(&snare_hint, b"RIFF_SNARE_WAVE").unwrap();

        let mut project = Project::new("Kit Bundle");
        let split = project
            .graph
            .insert_node("Kit Split", NodeBody::Split(SplitSpec::default()))
            .unwrap();
        let ch = insert_sampler(&mut project, "CH", "./hat.wav");
        let oh = insert_sampler(&mut project, "OH", "./../".to_string().as_str());
        if let Some(NodeBody::Sampler(s)) = project.graph.node_mut(oh).map(|n| &mut n.body) {
            s.path = Some(hat_wav.to_string_lossy().into_owned());
        }
        let sd = insert_sampler(&mut project, "SD", "unresolvable_label.wav");
        let ghost = insert_sampler(&mut project, "Ghost", "./missing.wav");

        for (pad, midi, choke) in [
            (ch, 42, Some(1)),
            (oh, 46, Some(1)),
            (sd, 38, None),
            (ghost, 39, None),
        ] {
            project
                .graph
                .connect_wire(
                    (split, OutPort::Out),
                    (pad, InPort::Events),
                    WirePayload::Events(EventRoute::single_pad(midi).with_choke_group(choke)),
                )
                .unwrap();
        }
        let members = BTreeSet::from([split, ch, oh, sd, ghost]);
        project
            .graph
            .create_group("Kit", GroupScope::Visual, members)
            .unwrap();

        let mut hints = BTreeMap::new();
        hints.insert(sd, snare_hint);

        let out_dir = tempfile::tempdir().unwrap();
        let bundle_dir = out_dir.path().join("kit.cadpkg");
        let library = SampleLibrary::from_roots_only(&[], None);
        let (bundled, report) =
            bundle_graph_project(&project, src_dir.path(), &library, &hints, &bundle_dir).unwrap();

        assert_eq!(report.samples_copied, 2);
        assert_eq!(report.missing_samples, vec!["./missing.wav"]);
        assert_eq!(sampler_path(&bundled, ch), Some("./samples/hat.wav"));
        assert_eq!(sampler_path(&bundled, oh), Some("./samples/hat.wav"));
        assert_eq!(sampler_path(&bundled, sd), Some("./samples/snare_hint.wav"));
        assert_eq!(sampler_path(&bundled, ghost), Some("./missing.wav"));
    }

    #[test]
    fn in_place_rebundling_protects_existing_sample_from_external_name_collision() {
        let bundle_dir = tempfile::tempdir().unwrap();
        let samples_dir = bundle_dir.path().join("samples");
        std::fs::create_dir_all(&samples_dir).unwrap();
        std::fs::write(samples_dir.join("kick.wav"), b"IN_PLACE_KICK").unwrap();

        let ext_dir = tempfile::tempdir().unwrap();
        let ext_kick = ext_dir.path().join("kick.wav");
        std::fs::write(&ext_kick, b"EXTERNAL_KICK").unwrap();

        let mut project = Project::new("InPlace Collision");
        // External node has a LOWER NodeId than the in-place node!
        let ext_id = insert_sampler(&mut project, "Ext Kick", &ext_kick.to_string_lossy());
        let local_id = insert_sampler(&mut project, "Local Kick", "./samples/kick.wav");

        let library = SampleLibrary::from_roots_only(&[], None);
        let (bundled, report) = bundle_graph_project(
            &project,
            bundle_dir.path(),
            &library,
            &BTreeMap::new(),
            bundle_dir.path(),
        )
        .unwrap();

        assert_eq!(report.samples_copied, 2);
        assert_eq!(
            std::fs::read(samples_dir.join("kick.wav")).unwrap(),
            b"IN_PLACE_KICK",
            "existing in-place sample must never be clobbered by an external basename collision"
        );
        assert_eq!(
            std::fs::read(samples_dir.join("kick_2.wav")).unwrap(),
            b"EXTERNAL_KICK"
        );
        assert_eq!(sampler_path(&bundled, local_id), Some("./samples/kick.wav"));
        assert_eq!(sampler_path(&bundled, ext_id), Some("./samples/kick_2.wav"));
    }

    #[test]
    fn bundle_sanitizes_dotfiles_and_unsafe_characters() {
        let src_dir = tempfile::tempdir().unwrap();
        std::fs::write(src_dir.path().join(".secret hit!?.wav"), b"RIFF_DOT").unwrap();

        let mut project = Project::new("Dot Bundle");
        let id = insert_sampler(&mut project, "Dot", "./.secret hit!?.wav");

        let out_dir = tempfile::tempdir().unwrap();
        let bundle_dir = out_dir.path().join("dot.cadpkg");
        let library = SampleLibrary::from_roots_only(&[], None);
        let (bundled, _) = bundle_graph_project(
            &project,
            src_dir.path(),
            &library,
            &BTreeMap::new(),
            &bundle_dir,
        )
        .unwrap();

        let p = sampler_path(&bundled, id).unwrap();
        assert_eq!(p, "./samples/sample_.secret_hit.wav");
        assert!(!p.strip_prefix("./samples/").unwrap().starts_with('.'));
    }
}
