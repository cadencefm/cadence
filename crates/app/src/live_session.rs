//! Encapsulated live performance, transport, staging, unified audition, and take session controller.

mod changes;
pub(crate) use changes::{LiveUpdate, SectionRequest, StagedLanding};
mod staging;
pub(crate) use staging::Review;
pub use staging::{MixFlag, Staging, SwitchIntent};
mod clock;
mod song;
pub(crate) use song::{PreparedPlayback, Ride, SuspendedPlayback};
mod takes;
pub(crate) use takes::{PendingTake, TakeStamp};
pub use takes::{TakeEventMarker, TakeGesture, TakeSession};
#[cfg(test)]
mod tests;

use crate::preview::{PreviewAuditionState, PreviewAuditionTarget};
use crate::{ExportSummary, Transport};
use cadence_core::filter_patterns::{CompiledFilterPattern, FilterEnvPreset};
use cadence_core::follow::FollowState;
use cadence_core::live::Performance;
use cadence_core::material::Audition;
use cadence_core::runtime::AudioSnapshot;
use cadence_core::score::ScoreWindow;
use std::sync::Arc;

/// Mutually exclusive active audition mode across timeline Score audition and off-timeline
/// voice/sample preview audition.
#[derive(Clone, Debug)]
pub(crate) enum AuditionMode<'a> {
    Idle,
    Score(Audition),
    Preview(&'a PreviewAuditionState),
}

#[inline]
fn audition_gen_reached(observed: u32, expected: u32) -> bool {
    observed.wrapping_sub(expected) < (u32::MAX / 2)
}

/// Private state machine tracking off-timeline voice/sample preview audition generations
/// alongside timeline score audition mutual exclusion.
#[derive(Default)]
struct AuditionController {
    fallback_voice: std::sync::OnceLock<cadence_core::rack::RackPatch>,
    preview: Option<PreviewAuditionState>,
    last_generation: u32,
}

impl AuditionController {
    fn mode(&self, score_audition: Option<Audition>) -> AuditionMode<'_> {
        if let Some(aud) = score_audition {
            AuditionMode::Score(aud)
        } else if let Some(preview) = self.preview.as_ref() {
            AuditionMode::Preview(preview)
        } else {
            AuditionMode::Idle
        }
    }

    fn preview(&self) -> Option<&PreviewAuditionState> {
        self.preview.as_ref()
    }

    fn begin_preview(&mut self, target: PreviewAuditionTarget, badge_label: String) {
        self.preview = Some(PreviewAuditionState {
            target,
            badge_label,
            expected_generation: None,
            observed_by_engine: false,
            start_snapshot_generation: self.last_generation,
        });
    }

    fn take_preview(&mut self) -> Option<PreviewAuditionState> {
        self.preview.take()
    }

    fn clear_preview(&mut self) {
        self.preview = None;
    }

    fn note_generation(&mut self, generation: u32) {
        if let Some(preview) = &mut self.preview {
            preview.expected_generation = Some(generation);
        }
    }

    /// Report completion only for the preview that reached the audio engine.
    fn observe_snapshot(&mut self, snapshot: &AudioSnapshot) -> bool {
        self.last_generation = snapshot.audition_generation;
        let Some(preview) = self.preview.as_mut() else {
            return false;
        };
        let expected_reached = match preview.expected_generation {
            Some(expected) => audition_gen_reached(snapshot.audition_generation, expected),
            None => snapshot.audition_generation != preview.start_snapshot_generation,
        };
        if snapshot.audition_active {
            if preview.expected_generation.is_none() || expected_reached {
                preview.observed_by_engine = true;
            }
            return false;
        }
        let finished = match preview.expected_generation {
            Some(_) => expected_reached,
            None => preview.observed_by_engine || expected_reached,
        };
        if finished {
            self.preview = None;
        }
        finished
    }
}

/// Root live performance sub-controller owned by [`crate::App`].
///
/// Exclusively owns transport timing, live overrides/pending launches, the compiled audio
/// `ScoreWindow`, the staging buffer, unified score/preview audition state, follow state,
/// and the armed take session.
pub(crate) struct LiveSession {
    perf: Performance,
    transport: Transport,
    follow: FollowState,
    takes: TakeSession,
    audio_score: ScoreWindow,
    filter_grooves: Vec<FilterEnvPreset>,
    staging: staging::Staging,
    audition: AuditionController,
    from_here: bool,
    last_export: Option<ExportSummary>,
}

impl LiveSession {
    /// Preview, offline bounce and live compilation use one default instrument.
    pub(crate) fn preview_patch(&self) -> cadence_core::rack::RackPatch {
        self.audition
            .fallback_voice
            .get_or_init(cadence_core::rack::RackPatch::default_synth)
            .clone()
    }

    pub(crate) fn new(
        perf: Performance,
        audio_score: ScoreWindow,
        filter_grooves: Vec<FilterEnvPreset>,
        take_armed: bool,
    ) -> Self {
        Self {
            perf,
            transport: Transport::default(),
            follow: FollowState::default(),
            takes: TakeSession::new(take_armed),
            audio_score,
            filter_grooves,
            staging: staging::Staging::default(),
            audition: AuditionController::default(),
            from_here: false,
            last_export: None,
        }
    }

    pub(crate) fn is_from_here_armed(&self) -> bool {
        self.from_here
    }

    pub(crate) fn set_from_here(&mut self, active: bool) {
        self.from_here = active;
    }

    pub(crate) fn last_export(&self) -> Option<&ExportSummary> {
        self.last_export.as_ref()
    }

    pub(crate) fn record_export(&mut self, summary: ExportSummary) -> String {
        let status = summary.to_string();
        self.last_export = Some(summary);
        status
    }

    /// Lifetimes of staging, pending forks and export telemetry end together
    /// when the session adopts a different project.
    pub(crate) fn reset_document_context(&mut self, prepared: PreparedPlayback) {
        self.publish_recovery(prepared);
        self.follow.clear_anchors();
        self.from_here = false;
        self.last_export = None;
        self.transport = Transport::default();
    }

    pub(crate) fn publish_recovery(&mut self, prepared: PreparedPlayback) {
        self.publish(prepared);
        self.staging.discard();
        self.end_growth();
    }

    #[inline]
    pub(crate) fn audio_score(&self) -> &ScoreWindow {
        &self.audio_score
    }

    pub(crate) fn refresh_audio(&mut self, doc: &crate::Document) -> anyhow::Result<()> {
        self.audio_score = self.compile_window(doc, doc.project())?;
        Ok(())
    }

    fn compile_window(
        &mut self,
        doc: &crate::Document,
        song: &crate::Project,
    ) -> anyhow::Result<ScoreWindow> {
        let patch = self.preview_patch();
        self.perf
            .compile_with_grooves(song, doc.flags(), Some(patch), doc.filter_grooves_bank())
    }

    #[inline]
    pub(crate) fn set_filter_grooves(
        &mut self,
        bank: Arc<[CompiledFilterPattern]>,
        presets: Vec<FilterEnvPreset>,
    ) {
        self.audio_score.mixer.filter_grooves = bank;
        self.filter_grooves = presets;
    }

    #[inline]
    pub(crate) fn set_filter_grooves_presets(&mut self, presets: Vec<FilterEnvPreset>) {
        self.filter_grooves = presets;
    }

    #[inline]
    pub(crate) fn audition_mode(&self) -> AuditionMode<'_> {
        self.audition.mode(self.perf.audition)
    }

    #[inline]
    pub(crate) fn has_any_audition(&self) -> bool {
        !matches!(self.audition_mode(), AuditionMode::Idle)
    }

    #[inline]
    pub(crate) fn preview_audition(&self) -> Option<&PreviewAuditionState> {
        self.audition.preview()
    }

    #[inline]
    pub(crate) fn begin_preview_audition(
        &mut self,
        target: PreviewAuditionTarget,
        badge_label: String,
    ) {
        self.audition.begin_preview(target, badge_label);
    }

    #[inline]
    pub(crate) fn clear_preview_audition(&mut self) {
        self.audition.clear_preview();
    }

    #[inline]
    pub(crate) fn take_preview_audition(&mut self) -> Option<PreviewAuditionState> {
        self.audition.take_preview()
    }

    #[inline]
    pub(crate) fn note_audition_generation(&mut self, generation: u32) {
        self.audition.note_generation(generation);
    }

    #[inline]
    pub(crate) fn observe_audition_snapshot(&mut self, snapshot: &AudioSnapshot) -> bool {
        self.audition.observe_snapshot(snapshot)
    }

    pub(crate) fn audition_badge(&self) -> Option<String> {
        match self.audition_mode() {
            AuditionMode::Idle => None,
            AuditionMode::Score(aud) => Some(if aud.solo {
                "AUDITION · SOLO".into()
            } else {
                "AUDITION · LIVE".into()
            }),
            AuditionMode::Preview(preview) => Some(preview.badge_label.clone()),
        }
    }
}

#[cfg(test)]
mod document_context_tests {
    use crate::{App, ExportSummary, Project};

    #[test]
    fn export_feedback_and_pending_from_here_end_at_a_document_boundary() {
        let mut app = App::new_in_memory(Project::demo(), "first.json".into()).unwrap();
        app.record_export(ExportSummary {
            target: "first.wav".into(),
            files_written: 1,
            duration_sec: 12.0,
            peak_left_db: -2.0,
            peak_right_db: -3.0,
            rms_db: -12.0,
            clips: 0,
            sample_rate: 48000,
        });
        assert!(app.status().contains("first.wav"));
        assert_eq!(app.playback().last_export().unwrap().files_written, 1);
        app.live(crate::LiveOp::ArmFromHere).unwrap();
        app.session(crate::SessionOp::New {
            title: Some("Second".into()),
        })
        .unwrap();
        assert!(!app.playback().is_from_here_armed());
        assert!(app.playback().last_export().is_none());
        app.author(crate::HistoryStep::Undo).unwrap();
        assert!(app.playback().last_export().is_none());
    }
}
