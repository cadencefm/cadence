//! Bind the selected performance, media and exact destination before host rendering.
use super::{ExportMode, ExportScopeKind};
use crate::generation::Generation;
use crate::{App, Outcome, PersistenceStamp};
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
                app.takes().generation() == *generation,
                "The selected take changed. Choose a take to export."
            );
        }
        ensure!(
            app.resolve_output_path(&self.requested)? == self.path,
            "Export destination changed. Choose it again."
        );
        Ok(&self.source)
    }
}

impl App {
    pub(crate) fn apply_export(&mut self, path: PathBuf, bars: Option<u32>) -> Result<Outcome> {
        let scope = if bars.is_some() {
            ExportScopeKind::CustomBars
        } else {
            ExportScopeKind::FullSong
        };
        let export = self.plan_export(
            path,
            ExportMode::MasterWav,
            scope,
            bars.unwrap_or_default(),
            self.effective_audio_sample_rate(0),
            WriteMode::Replace,
        )?;
        self.feedback
            .show(format!("Exporting {}...", export.path().display()));
        Ok(Outcome {
            export: Some(export),
            ..Outcome::default()
        })
    }

    pub(super) fn apply_export_dialog_result(
        &mut self,
        mode: ExportMode,
        chosen: super::ChosenFile<super::dialog::ExportFile>,
    ) -> Result<Outcome> {
        let path = chosen.into_path();
        let hub = self.overlays.file_hub().context("Export sheet closed")?;
        let export = self.plan_export(
            path,
            mode,
            hub.export_scope,
            hub.export_custom_bars,
            hub.export_sample_rate,
            WriteMode::Replace,
        )?;
        if let Some(hub) = self.overlays.file_hub_mut() {
            hub.set_export_dest(export.path().display().to_string());
        }
        Ok(Outcome {
            export: Some(export),
            ..Outcome::default()
        })
    }

    /// The editor and embedding hosts can suggest a name. Only an explicit
    /// export action or completed native chooser can replace an existing WAV.
    pub fn build_export_request(
        &self,
        requested: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        sample_rate: u32,
    ) -> Result<ExportRequest> {
        self.plan_export(
            requested,
            mode,
            scope,
            custom_bars,
            sample_rate,
            WriteMode::CreateNew,
        )
    }

    fn plan_export(
        &self,
        requested: PathBuf,
        mode: ExportMode,
        scope: ExportScopeKind,
        custom_bars: u32,
        sample_rate: u32,
        authority: WriteMode,
    ) -> Result<ExportRequest> {
        ensure!(
            scope.mode(mode) == mode,
            "Active Take exports a single stereo WAV"
        );
        let path = self.resolve_output_path(&requested)?;
        // A chosen file may be replaced. An unused name must still be
        // available when the writer publishes, even after a long render.
        let write_mode = if mode == ExportMode::MasterWav && self.io.exists(&path) {
            ensure!(
                authority == WriteMode::Replace && self.io.is_file(&path),
                "Choose an unused WAV name or use the file dialog to replace {}",
                path.display()
            );
            WriteMode::Replace
        } else {
            WriteMode::CreateNew
        };
        let document = self.durable_document();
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
                generation: self.takes().generation(),
                take: Arc::new(
                    self.current_take()
                        .context("No recorded take yet · play a performance first")?,
                ),
            },
            ExportScopeKind::FullSong => arrangement(full_song()),
            ExportScopeKind::LoopRegion => {
                arrangement(self.playing_loop().map_or_else(full_song, |(start, end)| {
                    (u64::from(start), u64::from(end.saturating_sub(start)))
                }))
            }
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
            grooves: self.assets().groove_generation(),
        })
    }
}
