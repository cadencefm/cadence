//! Ownership and publication of files produced by the kit renderer.
use super::{Mode, Recipe};
use anyhow::{bail, ensure, Context, Result};
use cadence_core::{presets::MAX_PRESET_BYTES, sampler::MAX_SAMPLE_FILE_BYTES, store};
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Catalog(BTreeMap<PathBuf, Vec<u8>>);

fn limit(path: &Path) -> u64 {
    if path.extension().is_some_and(|ext| ext == "wav") {
        MAX_SAMPLE_FILE_BYTES
    } else {
        MAX_PRESET_BYTES
    }
}

/// A symlink anywhere below the chosen tree could redirect a read or replacement
/// into a different project. The recipe supplies only relative path components.
pub(super) fn location(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for part in relative.components() {
        ensure!(
            matches!(part, std::path::Component::Normal(_)),
            "Invalid factory path {}",
            relative.display()
        );
        path.push(part);
        ensure!(
            !path.is_symlink(),
            "Refusing symbolic link {}",
            path.display()
        );
    }
    Ok(path)
}

impl Catalog {
    pub(super) fn collect(&mut self, root: &Path, file: &Path) -> Result<()> {
        let name = file.strip_prefix(root)?;
        let bytes = store::read_bounded(file, limit(file))?;
        ensure!(
            self.0.insert(name.to_owned(), bytes).is_none(),
            "Duplicate output {}",
            name.display()
        );
        Ok(())
    }

    pub(super) fn verify_repeat(&self, second: &Self) -> Result<()> {
        for (path, bytes) in &self.0 {
            ensure!(
                second.0.get(path) == Some(bytes),
                "Non-repeatable output {}",
                path.display()
            );
        }
        ensure!(
            self.0.len() == second.0.len(),
            "Output count changed on repeat"
        );
        Ok(())
    }

    fn unexpected(&self, root: &Path, recipe: Recipe) -> Result<Vec<PathBuf>> {
        let mut extra = Vec::new();
        let prefix = format!("{}-", recipe.slug);
        for dir in [
            recipe.samples(),
            "presets/drums".into(),
            "presets/kits".into(),
        ] {
            let full = location(root, &dir)?;
            if !full.try_exists()? {
                continue;
            }
            for entry in fs::read_dir(full)? {
                let file = dir.join(entry?.file_name());
                if self.0.contains_key(&file) {
                    continue;
                }
                let extension = file.extension().unwrap_or_default();
                let owned = if dir.starts_with("presets") {
                    // A second spelling can shadow a generated patch in the browser.
                    let id = cadence_core::presets::preset_id_from_path(&file);
                    extension.eq_ignore_ascii_case("json")
                        && (id == recipe.slug || id.starts_with(&prefix))
                } else {
                    extension.eq_ignore_ascii_case("wav")
                };
                if owned {
                    extra.push(file);
                }
            }
        }
        Ok(extra)
    }

    pub(super) fn finish(root: &Path, kits: &[(Recipe, Self)], mode: Mode) -> Result<()> {
        let mut files = std::collections::BTreeSet::new();
        let mut changes = Vec::new();
        let mut has_extra = false;
        for (recipe, kit) in kits {
            let mut extra = kit.unexpected(root, *recipe)?;
            extra.sort();
            for path in &extra {
                eprintln!("extra   {}", path.display());
            }
            has_extra |= !extra.is_empty();
            let before = changes.len();
            for (name, bytes) in &kit.0 {
                ensure!(
                    files.insert(name),
                    "Multiple kit recipes own {}",
                    name.display()
                );
                let path = location(root, name)?;
                let old = if path.try_exists()? {
                    ensure!(path.is_file(), "Expected a file at {}", path.display());
                    let old = store::read_bounded(&path, limit(name))?;
                    if old == *bytes {
                        continue;
                    }
                    if matches!(mode, Mode::Check) && is_rounding_only(name, bytes, &old) {
                        println!("rounding {}", name.display());
                        continue;
                    }
                    eprintln!("changed {}", name.display());
                    Some(old)
                } else {
                    eprintln!("missing {}", name.display());
                    None
                };
                changes.push(Change { path, bytes, old });
            }
            if changes.len() != before || !extra.is_empty() {
                eprintln!("Source: {}", recipe.source().display());
                if matches!(mode, Mode::Check) {
                    let root_arg = if root == Path::new(env!("CARGO_MANIFEST_DIR")) {
                        String::new()
                    } else {
                        format!(
                            " --root '{}'",
                            root.to_string_lossy().replace('\'', "'\\''")
                        )
                    };
                    eprintln!("Rebuild: cargo run --locked --profile release-fast --no-default-features --example factory -- rebuild --kit {}{root_arg}", recipe.slug);
                }
            }
        }
        ensure!(
            !has_extra,
            "Review unexpected files before rebuilding. No files were removed."
        );
        match mode {
            Mode::Check => ensure!(
                changes.is_empty(),
                "{} factory files need rebuilding",
                changes.len()
            ),
            Mode::Rebuild => publish(&changes)?,
        }
        println!(
            "Verified {} factory files for {} kits",
            files.len(),
            kits.len()
        );
        Ok(())
    }
}

struct Change<'a> {
    path: PathBuf,
    bytes: &'a [u8],
    old: Option<Vec<u8>>,
}

/// Preflight the entire set before writing. Each replacement is atomic, and
/// a failed publication restores files already replaced by this invocation.
fn publish(changes: &[Change<'_>]) -> Result<()> {
    for (i, change) in changes.iter().enumerate() {
        if let Err(error) =
            store::write_atomic_bytes(&change.path, limit(&change.path), change.bytes)
        {
            let mut failed = Vec::new();
            for written in changes[..i].iter().rev() {
                let result = match &written.old {
                    Some(bytes) => {
                        store::write_atomic_bytes(&written.path, limit(&written.path), bytes)
                    }
                    None => fs::remove_file(&written.path).map_err(anyhow::Error::from),
                };
                if let Err(e) = result {
                    failed.push(format!("{}: {e:#}", written.path.display()));
                }
            }
            if !failed.is_empty() {
                bail!(
                    "Publication failed: {error:#}. Failed to restore {}",
                    failed.join(", ")
                );
            }
            return Err(error).context("Publishing generated kit files");
        }
    }
    Ok(())
}

/// A different host may round a floating-point sample across a PCM16 boundary.
/// Require identical RIFF framing and metadata, with at most one code of error.
/// Two bakes on the same build must always be byte-identical.
fn is_rounding_only(name: &Path, expected: &[u8], actual: &[u8]) -> bool {
    if name.extension().is_none_or(|ext| ext != "wav") || expected.len() != actual.len() {
        return false;
    }
    let Ok(wav) = hound::WavReader::new(Cursor::new(expected)) else {
        return false;
    };
    if wav.spec().bits_per_sample != 16 || wav.spec().sample_format != hound::SampleFormat::Int {
        return false;
    }
    let length = wav.len() as usize * 2;
    let start = wav.into_inner().position() as usize;
    let end = start + length;
    if end > expected.len()
        || expected[..start] != actual[..start]
        || expected[end..] != actual[end..]
    {
        return false;
    }
    let (reference, _) = expected[start..end].as_chunks::<2>();
    let (observed, _) = actual[start..end].as_chunks::<2>();
    reference
        .iter()
        .zip(observed)
        .all(|(&a, &b)| i16::from_le_bytes(a).abs_diff(i16::from_le_bytes(b)) <= 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::{KITS, SAMPLE_RATE};
    use cadence_core::sampler::{encode_wav_with_metadata_bytes, SampleMetadata};
    use cadence_core::wav::WavFormat;

    #[test]
    fn only_checkout_pcm_can_differ_by_a_quantization_step() {
        let path = Path::new("voice.wav");
        let wave = |pcm: i16, root_midi| {
            let meta = SampleMetadata {
                has_root: true,
                root_midi,
                ..Default::default()
            };
            encode_wav_with_metadata_bytes(
                &[f32::from(pcm) / f32::from(i16::MAX)],
                None,
                SAMPLE_RATE,
                WavFormat::Pcm16 { dither: false },
                &meta,
            )
            .unwrap()
        };
        let a = wave(-1, 36);
        let b = wave(0, 36);
        assert!(is_rounding_only(path, &a, &b));
        assert!(!is_rounding_only(path, &a, &wave(1, 36)));
        assert!(!is_rounding_only(path, &a, &wave(-1, 37)));
        assert!(!is_rounding_only(Path::new("preset.json"), &a, &b));
        let bake = |bytes| Catalog(BTreeMap::from([(path.to_owned(), bytes)]));
        assert!(bake(a).verify_repeat(&bake(b)).is_err());
    }

    #[test]
    fn alternate_file_names_cannot_shadow_generated_kit_ids() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("presets/kits");
        fs::create_dir_all(&dir).unwrap();
        let recipe = KITS[0];
        let alternate = format!("{}.preset.json", recipe.slug.replace('-', "_"));
        fs::write(dir.join(&alternate), b"{}").unwrap();
        assert_eq!(
            Catalog::default().unexpected(root.path(), recipe).unwrap(),
            [Path::new("presets/kits").join(alternate)]
        );
    }

    #[test]
    fn rebuild_never_deletes_extra_outputs_or_touches_other_presets() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let recipe = KITS[0];
        let name = recipe.samples().join("01-bd.wav");
        let target = root.join(&name);
        let extra = root.join(recipe.samples()).join("custom.wav");
        let handmade = root.join("presets/drums/custom.json");
        let kit = || Catalog(BTreeMap::from([(name.clone(), vec![42])]));
        store::write_atomic_bytes(&handmade, MAX_PRESET_BYTES, b"personal").unwrap();
        assert!(Catalog::finish(root, &[(recipe, kit())], Mode::Check).is_err());
        assert!(!target.exists());
        Catalog::finish(root, &[(recipe, kit())], Mode::Rebuild).unwrap();
        fs::write(&target, [7]).unwrap();
        fs::write(&extra, [12]).unwrap();
        assert!(Catalog::finish(root, &[(recipe, kit())], Mode::Rebuild).is_err());
        for (file, expected) in [(target, &[7][..]), (extra, &[12]), (handmade, b"personal")] {
            assert_eq!(
                store::read_bounded(&file, MAX_PRESET_BYTES).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn publication_failure_restores_replaced_files_and_removes_new_ones() {
        let temp = tempfile::tempdir().unwrap();
        let old = temp.path().join("old.json");
        let new = temp.path().join("new.json");
        let blocked = temp.path().join("blocked.json");
        fs::write(&old, b"old").unwrap();
        fs::create_dir(&blocked).unwrap();
        let changes = [
            Change {
                path: old.clone(),
                bytes: b"updated",
                old: Some(b"old".to_vec()),
            },
            Change {
                path: new.clone(),
                bytes: b"added",
                old: None,
            },
            Change {
                path: blocked,
                bytes: b"blocked",
                old: None,
            },
        ];
        assert!(publish(&changes).is_err());
        assert_eq!(store::read_bounded(&old, MAX_PRESET_BYTES).unwrap(), b"old");
        assert!(!new.exists());
    }

    #[cfg(unix)]
    #[test]
    fn generated_directories_cannot_be_redirected_through_a_symlink() {
        let temp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(temp.path(), temp.path().join("presets")).unwrap();
        assert!(location(temp.path(), Path::new("presets/kits")).is_err());
    }
}
