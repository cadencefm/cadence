//! Project a transport observation into the relevant musical clock.
use cadence_core::material::{Edit, Project};
use cadence_core::playback::PlaybackClock;

impl crate::Playback {
    pub fn playback_clock(&self, observed_step: u64) -> PlaybackClock {
        if let Some(aud) = self.performance().audition.filter(|a| a.solo) {
            return PlaybackClock::Audition {
                node: aud.node,
                step: observed_step.saturating_sub(aud.anchor) as f64,
                length: aud.length,
            };
        }
        match self.song_position_opt(observed_step) {
            Some(song_step) => PlaybackClock::Song {
                step: song_step as f64,
            },
            None => PlaybackClock::PastEnd,
        }
    }
}

/// Sound and mixer parameter edits remain playable while following. Material,
/// timing, and source association edits return the viewport to its editing page.
pub(crate) fn material_changed(before: &Project, after: &Project) -> bool {
    before.nodes != after.nodes
        || before.bars != after.bars
        || before.time_signature != after.time_signature
        || before.root_midi != after.root_midi
        || before.scale != after.scale
        || before.harmony != after.harmony
        || before.feel != after.feel
        || before.lanes.len() != after.lanes.len()
        || before.lanes.iter().zip(&after.lanes).any(|(a, b)| {
            a.id != b.id || a.rack != b.rack || a.voice != b.voice || a.placements != b.placements
        })
        || before.sections != after.sections
        || before.instances != after.instances
}

pub(crate) fn points_edited(edits: &[Edit]) -> bool {
    edits.iter().any(|edit| {
        matches!(
            edit,
            Edit::SetNote { .. }
                | Edit::SetRhythm { .. }
                | Edit::SetValue { .. }
                | Edit::SetException { .. }
                | Edit::SetVariationStep { .. }
                | Edit::SetNodeBypass { .. }
                | Edit::ResizeNode { .. }
        )
    })
}
