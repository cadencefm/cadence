//! Project document lifecycle, sample reloading, export, and revision-checked execution.
use crate::saving::Consent;
use crate::*;

impl App {
    pub(crate) fn apply_inspect_assets(&self) -> Outcome {
        Outcome {
            inspection: Some(InspectionReport::Assets(self.inspect_assets())),
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_reload_samples(&mut self) -> Outcome {
        self.assets_mut().invalidate_samples();
        self.sync_loaded_samples();
        self.set_status(format!(
            "Reloaded samples · {} unavailable",
            self.assets().issues().len()
        ));
        Outcome {
            samples_changed: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_reload_presets(&mut self) -> Outcome {
        self.reload_presets_with_status();
        Outcome {
            changed: true,
            ..Outcome::default()
        }
    }

    pub(crate) fn apply_configure_audio_input(
        &mut self,
        device: Option<Option<String>>,
        mode: Option<cadence_core::runtime::AudioInputMode>,
        latency_ms: Option<f32>,
        monitor: Option<cadence_core::runtime::InputMonitorMode>,
    ) -> Result<Outcome> {
        use crate::preferences::InputEdit;
        self.configure_audio_input(
            [
                device.map(InputEdit::Device),
                mode.map(InputEdit::Mode),
                latency_ms.map(InputEdit::Latency),
                monitor.map(InputEdit::Monitor),
            ]
            .into_iter()
            .flatten(),
        )
    }

    pub(crate) fn apply_export(
        &mut self,
        to: &Destination,
        bars: Option<u32>,
        format: WavFormat,
    ) -> Result<Outcome> {
        let scope = if bars.is_some() {
            ExportScopeKind::CustomBars
        } else {
            ExportScopeKind::FullSong
        };
        let export = self.plan_export(
            to.path().into(),
            ExportMode::MasterWav,
            scope,
            bars.unwrap_or_default(),
            format,
            self.effective_audio_sample_rate(0),
        )?;
        self.save(export, Consent::from_script(to))
    }

    /// Apply an [`Action`] after verifying an optional expected document revision.
    pub fn apply_checked(
        &mut self,
        expected_revision: Option<u64>,
        action: Action,
    ) -> Result<Outcome> {
        if let Some(revision) = expected_revision {
            ensure!(
                revision == self.doc().revision(),
                "Revision conflict: expected {revision}, current {}",
                self.doc().revision()
            );
        }
        self.apply(action)
    }
}
