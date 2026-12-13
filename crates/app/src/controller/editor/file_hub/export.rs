//! Bind the selected performance, media and exact destination before host rendering.
use super::{ExportMode, ExportScopeKind};
use crate::generation::Generation;
use crate::{App, DurableDocument, PersistenceStamp, Playback};
use anyhow::{ensure, Context, Result};
use cadence_core::domain::BarCount;
use cadence_core::store::WriteMode;
use cadence_core::take::Take;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum ExportSource {
    Arrangement {
        mode: ExportMode,
        start_step: u64,
        steps: u64,
    },
    /// A rolling take can continue after the musician requests an export.
    ActiveTake { take: Arc<Take>, generation: u64 },
}

#[derive(Clone, Debug)]
pub struct ExportRequest {
    requested: PathBuf,
    path: PathBuf,
    write_mode: WriteMode,
    sample_rate: u32,
    source: ExportSource,
    stamp: PersistenceStamp,
    grooves: Generation,
}

impl ExportRequest {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write_mode(&self) -> WriteMode {
        self.write_mode
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Resolve immediately before rendering. A new document, bank, media
    /// binding or take cannot stand in for the original export subject.
    pub fn source(&self, app: &App) -> Result<&ExportSource> {
        ensure!(
            app.durable_document().stamp() == self.stamp
                && app.assets().groove_generation() == self.grooves,
            "Export source changed. Select the passage again."
        );
        if let ExportSource::ActiveTake { generation, .. } = &self.source {
            ensure!(
                app.playback().takes().generation() == *generation,
                "The selected take changed. Choose a take to export."
            );
        }
        ensure!(
            app.durable_document()
                .resolve_output_path(&self.requested)?
                == self.path,
            "Export destination changed. Choose it again."
        );
        Ok(&self.source)
    }
}

/// Only the calling surface establishes the authority to replace an existing file.
pub(in crate::controller) enum Destination {
    Suggested(PathBuf),
    Explicit(PathBuf),
    Chosen(super::ChosenFile<super::dialog::ExportFile>),
}

pub(in crate::controller) struct Export {
    destination: Destination,
    mode: ExportMode,
    scope: ExportScopeKind,
    custom_bars: u32,
    sample_rate: u32,
}

impl Export {
    pub(in crate::controller) fn explicit(
        path: PathBuf,
        bars: Option<u32>,
        sample_rate: u32,
    ) -> Self {
        Self {
            destination: Destination::Explicit(path),
            mode: ExportMode::MasterWav,
            scope: if bars.is_some() {
                ExportScopeKind::CustomBars
            } else {
                ExportScopeKind::FullSong
            },
            custom_bars: bars.unwrap_or_default(),
            sample_rate,
        }
    }

    pub(in crate::controller) fn from_hub(
        hub: &super::FileHubState,
        mode: ExportMode,
        destination: Destination,
    ) -> Self {
        Self {
            destination,
            mode,
            scope: hub.export_scope,
            custom_bars: hub.export_custom_bars,
            sample_rate: hub.export_sample_rate,
        }
    }

    pub(in crate::controller) fn suggested(
        requested: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        sample_rate: u32,
    ) -> Self {
        Self {
            destination: Destination::Suggested(requested),
            mode,
            scope,
            custom_bars,
            sample_rate,
        }
    }

    pub(in crate::controller) fn prepare(
        self,
        document: &DurableDocument<'_>,
        playback: &Playback,
    ) -> Result<ExportRequest> {
        let Self {
            destination,
            mode,
            scope,
            custom_bars,
            sample_rate,
        } = self;
        ensure!(
            scope.mode(mode) == mode,
            "Active Take exports a single stereo WAV"
        );
        let (requested, authority) = match destination {
            Destination::Explicit(path) => (path, WriteMode::Replace),
            Destination::Chosen(file) => (file.into_path(), WriteMode::Replace),
            Destination::Suggested(path) => (path, WriteMode::CreateNew),
        };
        let (path, write_mode) =
            document.render_target(&requested, mode == ExportMode::MasterWav, authority)?;
        let full_song = || (0, document.project().arrangement_steps() as u64);
        let arrangement = |(start_step, steps): (u64, u64)| {
            let bar = document
                .project()
                .time_signature_at(start_step)
                .steps_per_bar() as u64;
            ExportSource::Arrangement {
                mode,
                start_step,
                steps: steps.max(bar),
            }
        };
        let source = match scope {
            ExportScopeKind::ActiveTake => ExportSource::ActiveTake {
                generation: playback.takes().generation(),
                take: Arc::new(
                    playback
                        .current_take()
                        .context("No recorded take yet · play a performance first")?,
                ),
            },
            ExportScopeKind::FullSong => arrangement(full_song()),
            ExportScopeKind::LoopRegion => arrangement(
                playback
                    .playing_loop()
                    .map_or_else(full_song, |(start, end)| {
                        (u64::from(start), u64::from(end.saturating_sub(start)))
                    }),
            ),
            ExportScopeKind::CustomBars => {
                let bars = BarCount::new(custom_bars as usize)?;
                arrangement((0, document.project().bar_map().bar_start(bars.get())))
            }
        };
        if matches!(source, ExportSource::Arrangement { .. }) {
            document.ensure_samples_ready()?;
        }
        Ok(ExportRequest {
            requested,
            path,
            write_mode,
            sample_rate,
            source,
            stamp: document.stamp(),
            grooves: document.groove_generation(),
        })
    }
}
