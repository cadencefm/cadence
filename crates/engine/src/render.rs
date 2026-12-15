//! A stretch of a score as sound, without a device.

use crate::player::Player;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Score;

/// What rendering a stretch came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// How many frames the stretch lasted.
    pub frames: u64,
    /// How many notes were not played because too many were waiting for their frame
    /// at once.
    pub lost: u32,
}

/// Renders the transport steps of a score from `from` until `until` at a sample
/// rate, and hands the sound to `heard` a run of frames at a time, in order.
///
/// The frames are exactly those the stretch lasts. A score that stops by itself
/// sooner ends the stretch there. Nothing is heard of what would ring on after the
/// last frame. What the mixing gives out late, to keep everything in time with an
/// effect that looks ahead, is given here on time.
pub fn render(
    score: Score,
    samples: SampleBank,
    sample_rate: f64,
    (from, until): (u64, u64),
    mut heard: impl FnMut(&[[f32; 2]]),
) -> Rendered {
    let mut player = Player::new(score, samples, sample_rate);
    // The first frames the mixing gives are of the time before the stretch.
    let mut early = player.latency();
    let mut hear = |run: &[[f32; 2]]| {
        let skipped = early.min(run.len());
        early -= skipped;
        if let Some(run) = run.get(skipped..).filter(|run| !run.is_empty()) {
            heard(run);
        }
    };
    let mut frames = 0_u64;
    player.play(from, Some(until));
    while let Some(run) = player.render_run() {
        frames += run.len() as u64;
        hear(run);
    }
    // And its last frames come after the transport has stopped.
    let mut late = player.latency();
    let mut block = [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES];
    while late > 0 {
        let run = &mut block[..late.min(AUDIO_SUB_BLOCK_FRAMES)];
        player.render(run);
        late -= run.len();
        hear(run);
    }
    Rendered {
        frames,
        lost: player.lost(),
    }
}

#[cfg(test)]
mod tests {
    use super::{render, Rendered};
    use crate::voices::fixture::{
        first_heard, kit, rack, short_zone, step_frames, write, BPM, KIT, LEAD, RATE,
    };
    use cadence_dsp::dynamics::{limiter_lookahead_frames, LimiterPatch};
    use cadence_id::id;
    use cadence_music::time::EndRule;
    use cadence_playback::samples::SampleBank;
    use cadence_playback::score::{Builder, Score, Span, Tempo};
    use cadence_playback::sound::Sound;
    use cadence_sound::instrument::Instrument;
    use cadence_sound::mixer::{
        EffectDevice, EffectKind, LiveFlags, Mixer, MixerName, Rack, Strip, StripRef,
    };
    use std::sync::Arc;

    fn name(name: &str) -> MixerName {
        MixerName::new(name).expect("a short name")
    }

    /// A song of four steps, ending as `end` says, with a note of the lead at its
    /// third step. With `ahead`, the lead's strip has a limiter, which looks ahead.
    fn song_with_a_note(end: EndRule, ahead: bool) -> Score {
        let limiter = EffectKind::Limiter(LimiterPatch::default());
        let limiter = EffectDevice::new(id!(EffectId(1)), name("Limiter"), false, limiter);
        let chain = limiter.into_iter().filter(|_| ahead).collect();
        let strip = Strip::new(name("Lead"), chain, Vec::new(), Vec::new(), 1.0, 0.0);
        let instrument = Some(Instrument::of(short_zone()));
        let lead = Rack::new(
            LEAD,
            strip.unwrap(),
            instrument,
            StripRef::Master,
            Vec::new(),
        );
        let racks = vec![lead.unwrap(), rack(KIT, "Kit", kit())];
        let mixer = Mixer::new(Strip::master(), racks, Vec::new()).unwrap();
        let sound = Sound::new(mixer, LiveFlags::default(), Arc::from([]), 4, Err);
        let sound = sound.expect("nothing followed");
        let tempo = Tempo::steady(BPM);
        let mut score = Builder::new(Span::Song { end }, 4, tempo, sound, []).unwrap();
        write(&mut score, 2, LEAD, 0.0, &[60]);
        score.finish().unwrap()
    }

    fn rendered(score: Score, stretch: (u64, u64)) -> (Rendered, Vec<[f32; 2]>) {
        let mut heard = Vec::new();
        let hear = |run: &[[f32; 2]]| heard.extend_from_slice(run);
        let rendered = render(score, SampleBank::default(), RATE, stretch, hear);
        (rendered, heard)
    }

    fn steps(steps: f64) -> usize {
        (steps * step_frames()).round() as usize
    }

    #[test]
    fn a_stretch_is_exactly_the_frames_of_its_steps() {
        let (rendered, heard) = rendered(song_with_a_note(EndRule::Loop, false), (1, 7));

        assert_eq!(rendered.frames, heard.len() as u64);
        assert!(
            heard.len().abs_diff(steps(6.0)) <= 1,
            "{} frames",
            heard.len()
        );
        assert_eq!(rendered.lost, 0);
        // The note of the third step, and again the next time round.
        let first = first_heard(&heard).unwrap();
        assert!(first.abs_diff(steps(1.0)) < 4, "first heard at {first}");
        let again = first_heard(&heard[steps(4.5)..]).unwrap();
        assert!(again.abs_diff(steps(0.5)) < 4, "heard again at {again}");
    }

    #[test]
    fn a_score_that_stops_by_itself_ends_the_stretch() {
        let (rendered, heard) = rendered(song_with_a_note(EndRule::Stop, false), (0, 12));

        assert_eq!(rendered.frames, heard.len() as u64);
        assert!(
            heard.len().abs_diff(steps(4.0)) <= 1,
            "{} frames",
            heard.len()
        );
    }

    #[test]
    fn what_an_effect_that_looks_ahead_gives_late_is_heard_on_time() {
        // Later than the note is told from the place it is looked for at.
        assert!(limiter_lookahead_frames(RATE) > 8);
        let (plain, heard) = rendered(song_with_a_note(EndRule::Loop, false), (0, 4));
        let (ahead, late) = rendered(song_with_a_note(EndRule::Loop, true), (0, 4));

        assert_eq!(plain, ahead);
        assert_eq!(heard.len(), late.len());
        let (plain, ahead) = (first_heard(&heard).unwrap(), first_heard(&late).unwrap());
        assert!(plain.abs_diff(ahead) < 4, "{plain} against {ahead}");
    }
}
