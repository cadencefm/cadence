//! Portable project bundle exporter: packages a `Project` + `LiveFlags` and copies
//! every referenced `SamplerModule` audio file across all Rack zones into
//! `<bundle_dir>/samples/`, rewriting all sample locators to portable `./samples/<filename>` paths.

use crate::project::write_document_json;
use anyhow::{bail, ensure, Context, Result};
use cadence_core::material::Project;
use cadence_core::mixer::LiveFlags;
use cadence_core::rack::{module_sample_key, ModuleSampleKey};
use cadence_core::sampler::{SampleLibrary, MAX_SAMPLE_FILE_BYTES};
use cadence_core::store::{
    self, BundleFolder, BundleReport, Destination, StagedFile, MAX_PROJECT_BYTES,
};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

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

/// The names of a bundle's samples. Two that differ only in letter case count as one, since many
/// disks can't hold both.
struct SampleNames<'a> {
    folder: &'a Path,
    /// Spelled as they are in the folder, by their lowercase form. `None` when two files differ only
    /// in case, since a copy of the folder may hold either of them.
    there: HashMap<String, Option<String>>,
    used: HashSet<String>,
}

impl<'a> SampleNames<'a> {
    fn of(folder: &'a Path) -> Result<Self> {
        let mut listing = Vec::new();
        if folder.exists() {
            let reading = || format!("Reading {}", folder.display());
            for entry in std::fs::read_dir(folder).with_context(reading)? {
                let name = entry.with_context(reading)?.file_name();
                listing.push(name.to_string_lossy().into_owned());
            }
        }
        Ok(Self::listed(folder, listing))
    }

    fn listed(folder: &'a Path, listing: Vec<String>) -> Self {
        let mut there = HashMap::new();
        for name in listing {
            let spelling = there.entry(name.to_ascii_lowercase());
            spelling
                .and_modify(|only| *only = None)
                .or_insert(Some(name));
        }
        Self {
            folder,
            there,
            used: HashSet::new(),
        }
    }

    fn reserve(&mut self, name: &str) -> bool {
        self.used.insert(name.to_ascii_lowercase())
    }

    /// Whether a sample already in the folder can stay as it is, under the name it has.
    fn keep(&mut self, name: &str) -> bool {
        let known = self.there.get(&name.to_ascii_lowercase());
        let only = known.is_some_and(|only| only.as_deref() == Some(name));
        only && sanitize_filename(name) == name && self.reserve(name)
    }

    /// The name the bundle gives `source`, which no other sample has, and a copy ready to go there.
    /// There is no copy when the folder already holds this sound. A file that can't be read counts
    /// as another sound.
    fn place(&mut self, source: &Path) -> Result<(String, Option<(Destination, StagedFile)>)> {
        let name = source.file_name().and_then(|name| name.to_str());
        let clean = sanitize_filename(name.unwrap_or("sample"));
        let numbered = |n| store::numbered(Path::new(&clean), n);
        let names = std::iter::once(PathBuf::from(&clean)).chain((2..10_000).map(numbered));
        for name in names.map(|name| name.to_string_lossy().into_owned()) {
            let (name, to) = match self.there.get(&name.to_ascii_lowercase()) {
                None => {
                    let path = self.folder.join(&name);
                    (name, Some(Destination::unused(path)))
                }
                Some(None) => continue,
                Some(Some(found)) => {
                    let path = self.folder.join(found);
                    if !same_contents(source, &path).unwrap_or(false) {
                        continue;
                    }
                    // A link would tie the bundle to a file kept elsewhere, so a copy takes its place.
                    let linked = path.is_symlink();
                    (found.clone(), linked.then(|| Destination::replacing(path)))
                }
            };
            if !self.reserve(&name) {
                continue;
            }
            let copy = to.map(|to| {
                let copy = StagedFile::copy_of(source, to.path()).with_context(|| {
                    let (source, to) = (source.display(), to.path().display());
                    format!("Copying sample {source} to {to}")
                })?;
                anyhow::Ok((to, copy))
            });
            return Ok((name, copy.transpose()?));
        }
        bail!(
            "Could not allocate a unique bundle sample filename for {}",
            source.display()
        )
    }
}

fn same_contents(a: &Path, b: &Path) -> Result<bool> {
    let open = |path: &Path| -> Result<_> {
        let file = std::fs::File::open(path)
            .with_context(|| format!("Reading sample {}", path.display()))?;
        Ok((file.metadata()?, BufReader::new(file)))
    };
    let ((a_meta, mut a), (b_meta, mut b)) = (open(a)?, open(b)?);
    if !b_meta.is_file() || a_meta.len() != b_meta.len() {
        return Ok(false);
    }
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let shared = left.len().min(right.len());
        if shared == 0 {
            return Ok(left.len() == right.len());
        }
        if left[..shared] != right[..shared] {
            return Ok(false);
        }
        a.consume(shared);
        b.consume(shared);
    }
}

fn verify_bundle_sample_file(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("Reading metadata for sample {}", path.display()))?;
    ensure!(
        meta.is_file(),
        "Sample source {} is not a regular file",
        path.display()
    );
    ensure!(
        meta.len() <= MAX_SAMPLE_FILE_BYTES,
        "Sample source {} exceeds maximum size ({} > {} bytes)",
        path.display(),
        meta.len(),
        MAX_SAMPLE_FILE_BYTES
    );
    Ok(())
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

/// Export a self-contained portable Cadence project directory (`project.json` + `samples/`).
/// `folder` says whether a song already bundled there may be replaced. Other files in it stay.
pub fn save_portable_bundle(
    project: &Project,
    flags: &LiveFlags,
    asset_base: &Path,
    library: &SampleLibrary,
    resolved_samplers: &HashMap<ModuleSampleKey, PathBuf>,
    folder: &Destination,
) -> Result<BundleReport> {
    let target_dir = folder.path();
    let BundleFolder {
        project: project_path,
        samples: samples_dir,
    } = BundleFolder::at(target_dir);
    for own in [&project_path, &samples_dir] {
        ensure!(
            !own.is_symlink(),
            "{} links to something kept elsewhere. Choose another folder for the bundle.",
            own.display()
        );
    }
    ensure!(
        folder.replaces() || !project_path.exists(),
        "{} already exists",
        project_path.display()
    );
    std::fs::create_dir_all(target_dir)
        .with_context(|| format!("Creating bundle directory {}", target_dir.display()))?;
    let existing_samples_dir = samples_dir.canonicalize().ok();

    let mut bundled = project.clone();
    let mut copied_by_canonical: HashMap<PathBuf, String> = HashMap::new();
    let mut names = SampleNames::of(&samples_dir)?;
    let mut missing_samples: Vec<String> = Vec::new();
    let mut samples_copied = 0usize;

    // Pass 1: resolve all sources and pre-reserve canonical files already inside `samples_dir`
    // so an earlier Voice Rack with a colliding basename cannot clobber a later in-place sample.
    let mut resolved_plan: Vec<Option<PathBuf>> = Vec::new();
    for rack in &bundled.racks {
        let Some(voice) = rack.voice_patch() else {
            continue;
        };
        let rack_id = rack.id;
        for (zone_id, _, mod_id, smp) in voice.sampler_modules() {
            let Some(locator) = smp.path.as_deref() else {
                continue;
            };
            let hint = resolved_samplers.get(&module_sample_key(rack_id, zone_id, mod_id));
            let resolved = resolve_sample_source(locator, asset_base, library, hint)
                .map(|src| src.canonicalize().unwrap_or(src));
            if let (Some(canonical), Some(existing_dir)) = (&resolved, &existing_samples_dir) {
                if canonical.parent() == Some(existing_dir.as_path()) {
                    if let Some(fname) = canonical.file_name().and_then(|s| s.to_str()) {
                        // A second spelling of a name another sample has gets a name of its own.
                        let known = copied_by_canonical.contains_key(canonical);
                        if known || names.keep(fname) {
                            verify_bundle_sample_file(canonical)?;
                            let rel = format!("./samples/{fname}");
                            if copied_by_canonical.insert(canonical.clone(), rel).is_none() {
                                samples_copied += 1;
                            }
                        }
                    }
                }
            }
            resolved_plan.push(resolved);
        }
    }

    // Pass 2: copy external (or unsanitized in-place) samples and rewrite paths. Nothing already in
    // the folder is replaced until every file is ready, so a source that can't be read or a full
    // disk leaves an older bundle whole.
    let mut ready = Vec::new();
    let mut plan_iter = resolved_plan.into_iter();
    for rack in &mut bundled.racks {
        let Some(voice) = rack.voice_patch_mut() else {
            continue;
        };
        for (_, _, smp) in voice.sampler_modules_mut() {
            let Some(locator) = smp.path.clone() else {
                continue;
            };
            let Some(canonical) = plan_iter.next().flatten() else {
                missing_samples.push(locator);
                continue;
            };
            if let Some(rel) = copied_by_canonical.get(&canonical) {
                smp.path = Some(rel.clone());
                continue;
            }
            verify_bundle_sample_file(&canonical)?;
            std::fs::create_dir_all(&samples_dir).with_context(|| {
                format!("Creating bundle samples dir {}", samples_dir.display())
            })?;
            let (name, copy) = names.place(&canonical)?;
            ready.extend(copy);
            let rel = format!("./samples/{name}");
            copied_by_canonical.insert(canonical, rel.clone());
            samples_copied += 1;
            smp.path = Some(rel);
        }
    }

    bundled.validate()?;
    let mut document = Vec::new();
    write_document_json(&mut document, &bundled, flags)?;
    let song = StagedFile::holding(&project_path, MAX_PROJECT_BYTES, &document)?;
    for (terms, sample) in ready {
        terms.publish(sample)?;
    }
    folder.publish(song)?;

    Ok(BundleReport {
        project_path,
        samples_dir,
        samples_copied,
        missing_samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two folders beside each other, one of recordings and one a bundle keeps its samples in.
    fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let [recordings, samples] = ["recordings/b", "samples"].map(|name| dir.path().join(name));
        for folder in [&recordings, &samples] {
            std::fs::create_dir_all(folder).unwrap();
        }
        (dir, recordings, samples)
    }

    #[test]
    fn a_sample_that_turns_up_during_the_copy_is_never_taken_for_ours() {
        let (_dir, recordings, samples) = folders();
        let ours = recordings.join("kick.wav");
        std::fs::write(&ours, b"ours").unwrap();
        let mut names = SampleNames::of(&samples).unwrap();
        // Another program saves one while a longer sample is copied.
        let theirs = samples.join("kick.wav");
        std::fs::write(&theirs, b"theirs").unwrap();

        let (to, copy) = names.place(&ours).unwrap().1.unwrap();
        assert!(to.publish(copy).is_err());
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
    }

    #[test]
    fn samples_stay_apart_on_a_disk_that_ignores_letter_case() {
        let (dir, recordings, samples) = folders();
        // A folder has the name of a sample, so no sample can have it.
        std::fs::create_dir(samples.join("Snare.wav")).unwrap();
        let mut names = SampleNames::of(&samples).unwrap();
        let mut place = |path: PathBuf| {
            std::fs::write(&path, path.as_os_str().as_encoded_bytes()).unwrap();
            names.place(&path).unwrap().0
        };
        assert_eq!(place(recordings.join("kick.wav")), "kick.wav");
        assert_eq!(place(dir.path().join("KICK.wav")), "KICK-2.wav");
        assert_eq!(place(recordings.join("snare.wav")), "snare-2.wav");
    }

    #[test]
    fn two_samples_that_differ_only_in_case_both_get_names_that_survive_a_copy() {
        let (_dir, recordings, samples) = folders();
        let listing = ["Kick.wav", "kick.wav", "hat.wav"].map(String::from);
        let mut names = SampleNames::listed(&samples, listing.into());
        assert!(names.keep("hat.wav"));
        assert!(!names.keep("Kick.wav") && !names.keep("kick.wav"));
        let kick = recordings.join("Kick.wav");
        std::fs::write(&kick, b"kick").unwrap();
        assert_eq!(names.place(&kick).unwrap().0, "Kick-2.wav");
        assert_eq!(names.place(&kick).unwrap().0, "Kick-3.wav");
    }

    #[cfg(unix)]
    #[test]
    fn a_sample_that_cannot_be_read_is_never_taken_for_ours() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, recordings, samples) = folders();
        let [ours, theirs] = [&recordings, &samples].map(|folder| folder.join("kick.wav"));
        for path in [&ours, &theirs] {
            std::fs::write(path, b"kick").unwrap();
        }
        std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut names = SampleNames::of(&samples).unwrap();
        assert_eq!(names.place(&ours).unwrap().0, "kick-2.wav");
    }
}
