//! A chooser audition decodes only the layers triggered by its preview note.
//! It borrows the browser's bounded decoder and never installs project media.
use super::AssetCatalogs;
use crate::preview::PreviewAuditionTarget;
use crate::{state::OverlayStamp, HostIo, RackPatch};
use anyhow::{Context, Result};
use cadence_core::rack::ModuleSampleKey;
use cadence_core::runtime::SampleBank;
use std::{path::PathBuf, sync::Arc};

pub(crate) struct PresetNote {
    pub target: PreviewAuditionTarget,
    pub label: String,
    pub patch: RackPatch,
    pub midi: u8,
    pub velocity: f32,
}

struct Source {
    keys: Vec<ModuleSampleKey>,
    path: PathBuf,
    label: String,
}

pub(super) struct PendingPreset {
    owner: OverlayStamp,
    note: PresetNote,
    sources: Vec<Source>,
    samples: SampleBank,
    bytes: usize,
}

impl AssetCatalogs {
    pub(crate) fn pending_preset(&self) -> Option<&PreviewAuditionTarget> {
        self.preset.as_ref().map(|job| &job.note.target)
    }

    pub(crate) fn begin_preset(
        &mut self,
        owner: OverlayStamp,
        note: PresetNote,
        io: &dyn HostIo,
    ) -> Result<()> {
        self.cancel_sample_selection();
        let mut sources: Vec<Source> = Vec::new();
        for (key, zone, locator) in note.patch.preview_samples(note.midi, note.velocity) {
            let label = locator.with_context(|| {
                format!("{} · {} has no sample assigned", note.label, zone.name)
            })?;
            let path = self
                .resolve_sample_path(io, label)
                .with_context(|| format!("{} · sample not found: {label}", note.label))?;
            let path = io.canonicalize(&path)?;
            if let Some(source) = sources.iter_mut().find(|source| source.path == path) {
                source.keys.push(key);
                continue;
            }
            sources.push(Source {
                keys: vec![key],
                path,
                label: label.to_owned(),
            });
        }
        self.preset = Some(PendingPreset {
            owner,
            note,
            samples: Vec::with_capacity(sources.len()),
            bytes: 0,
            sources,
        });
        Ok(())
    }

    pub(crate) fn poll_preset(
        &mut self,
        owner: Option<OverlayStamp>,
        io: &Arc<dyn HostIo>,
    ) -> Result<Option<(PresetNote, SampleBank)>> {
        let Some(mut job) = self.preset.take() else {
            return Ok(None);
        };
        if Some(&job.owner) != owner.as_ref() {
            self.cancel_sample_selection();
            return Ok(None);
        }
        self.poll_sample(io);
        while let Some(source) = job.sources.last() {
            if self.sample_preview_path() != Some(&source.path) {
                self.request_decode(io, source.path.clone(), source.label.clone(), false)?;
            }
            if let Some(error) = self.sample_decode_error() {
                anyhow::bail!("{} · {}: {error}", job.note.label, source.label);
            }
            let Some(sample) = self.prepared_sample() else {
                self.preset = Some(job);
                return Ok(None);
            };
            job.bytes = job
                .bytes
                .saturating_add(cadence_core::sampler::sample_cache_bytes(sample));
            anyhow::ensure!(
                job.bytes <= cadence_core::sampler::MAX_CACHE_BYTES,
                "{} exceeds the decoded sample budget for a preset preview",
                job.note.label
            );
            job.samples
                .extend(source.keys.iter().map(|&key| (key, Arc::clone(sample))));
            job.sources.pop();
        }
        self.cancel_sample_selection();
        Ok(Some((job.note, job.samples)))
    }
}
