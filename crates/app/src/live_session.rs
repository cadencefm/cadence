//! Encapsulated live performance, transport, staging, unified audition, and take session controller.

use crate::preview::{PreviewAuditionState, PreviewAuditionTarget};
use crate::state::TakeSession;
use crate::Transport;
use cadence_core::filter_patterns::CompiledFilterPattern;
use cadence_core::follow::FollowState;
use cadence_core::live::{Performance, StagedChange};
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

    fn begin_preview(
        &mut self,
        target: PreviewAuditionTarget,
        badge_label: String,
        status_banner: String,
    ) {
        self.preview = Some(PreviewAuditionState {
            target,
            badge_label,
            status_banner,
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

    /// Reconcile preview state with an incoming [`AudioSnapshot`], returning the status banner
    /// of a completed preview if the engine has finished playing it.
    fn observe_snapshot(&mut self, snapshot: &AudioSnapshot) -> Option<String> {
        self.last_generation = snapshot.audition_generation;
        let preview = self.preview.as_mut()?;
        let expected_reached = match preview.expected_generation {
            Some(expected) => audition_gen_reached(snapshot.audition_generation, expected),
            None => snapshot.audition_generation != preview.start_snapshot_generation,
        };
        if snapshot.audition_active {
            if preview.expected_generation.is_none() || expected_reached {
                preview.observed_by_engine = true;
            }
            return None;
        }
        let finished = match preview.expected_generation {
            Some(_) => expected_reached,
            None => preview.observed_by_engine || expected_reached,
        };
        if finished {
            let banner = preview.status_banner.clone();
            self.preview = None;
            return Some(banner);
        }
        None
    }
}

/// Root live performance sub-controller owned by [`crate::App`].
///
/// Exclusively owns transport timing, live overrides/pending launches, the compiled audio
/// `ScoreWindow`, the staging buffer, unified score/preview audition state, follow state,
/// and the armed take session.
pub(crate) struct LiveSession {
    pub(crate) perf: Performance,
    pub(crate) transport: Transport,
    pub(crate) follow: FollowState,
    pub(crate) takes: TakeSession,
    audio_score: ScoreWindow,
    staging: Option<Vec<StagedChange>>,
    audition: AuditionController,
}

impl LiveSession {
    pub(crate) fn new(perf: Performance, audio_score: ScoreWindow, take_armed: bool) -> Self {
        Self {
            perf,
            transport: Transport::default(),
            follow: FollowState::default(),
            takes: TakeSession::new(take_armed),
            audio_score,
            staging: None,
            audition: AuditionController::default(),
        }
    }

    #[inline]
    pub(crate) fn audio_score(&self) -> &ScoreWindow {
        &self.audio_score
    }

    #[inline]
    pub(crate) fn set_audio_score(&mut self, score: ScoreWindow) {
        self.audio_score = score;
    }

    #[inline]
    pub(crate) fn set_filter_grooves(&mut self, bank: Arc<[CompiledFilterPattern]>) {
        self.audio_score.mixer.filter_grooves = bank;
    }

    #[inline]
    pub(crate) fn is_staging(&self) -> bool {
        self.staging.is_some()
    }

    #[inline]
    pub(crate) fn staging(&self) -> Option<&[StagedChange]> {
        self.staging.as_deref()
    }

    #[inline]
    pub(crate) fn staging_mut(&mut self) -> Option<&mut Vec<StagedChange>> {
        self.staging.as_mut()
    }

    #[inline]
    pub(crate) fn start_staging(&mut self) {
        self.staging = Some(Vec::new());
    }

    #[inline]
    pub(crate) fn clear_staging(&mut self) {
        self.staging = None;
    }

    #[inline]
    pub(crate) fn take_staging(&mut self) -> Option<Vec<StagedChange>> {
        self.staging.take()
    }

    #[inline]
    pub(crate) fn audition_mode(&self) -> AuditionMode<'_> {
        self.audition.mode(self.perf.audition)
    }

    #[inline]
    pub(crate) fn has_any_audition(&self) -> bool {
        !matches!(self.audition_mode(), AuditionMode::Idle)
    }

    /// Install a timeline Score audition and clear any off-timeline preview audition
    /// so the two audition modes remain mutually exclusive.
    #[inline]
    pub(crate) fn set_score_audition(&mut self, audition: Audition) {
        self.audition.clear_preview();
        self.perf.audition = Some(audition);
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
        status_banner: String,
    ) {
        self.audition
            .begin_preview(target, badge_label, status_banner);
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
    pub(crate) fn observe_audition_snapshot(&mut self, snapshot: &AudioSnapshot) -> Option<String> {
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
