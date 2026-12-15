//! The live windows of a song as the golden tables have them: the arrangement as live
//! playback hears it from transport step 0, with nothing launched over it, compiled
//! over sixty-four bars from step 0 and from step 1,024. And the windows of a take
//! played again, with two bars after its end.

use cadence_eval::played::Played;
use cadence_eval::song::Uncompiled;
use cadence_eval::window::{Origin, Passage, Run, Window};
use cadence_model::project::Project;
use cadence_playback::timeline::Segment;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::mixer::LiveFlags;
use scores_now::old_take::Take;
use std::fmt::Write as _;
use std::num::NonZeroUsize;

const BARS: usize = 64;
const FROM: [u64; 2] = [0, 1024];
/// The most steps one window of a take holds.
const MOST: NonZeroUsize = NonZeroUsize::new(1024).unwrap();
/// What a take is played with after its end unless told otherwise.
const TAIL_BARS: u64 = 2;

/// Where each note of a window came from: the transport step, the rack, the lane, the
/// item, the node, the step of the node it was read at, and whether it is one of the
/// item's own notes. Nothing is 0.
fn origins(out: &mut String, name: &str, window: &Window<'_>) -> Result<(), Uncompiled> {
    let mut origins = Vec::new();
    window.sounded(|origin: Origin, played: Played| {
        let lane = origin.lane.map_or(0, |lane| lane.get());
        let item = origin.item.map_or(0, |item| item.get());
        let from = (origin.rack.get(), lane, item);
        let read = (origin.node.get(), played.node_step, played.exception);
        origins.push((origin.step, from, read));
        Ok::<(), Uncompiled>(())
    })?;
    origins.sort_unstable();
    for (step, (rack, lane, item), (node, time, own)) in origins {
        writeln!(
            out,
            "{name}\torigin\t{step}\t{rack}\t{lane}\t{item}\t{node}\t{time}\t{own}"
        )
        .unwrap();
    }
    Ok(())
}

pub fn windows(
    out: &mut String,
    project: &Project,
    flags: &LiveFlags,
    grooves: &GrooveBank,
) -> Result<(), Uncompiled> {
    let song = project.parts();
    let now = Passage {
        song,
        flags,
        launched: &[],
        timeline: Some(Segment::new(0, 0, None, song.song.end)),
        held: &[],
    };
    for from in FROM {
        let window = Window {
            from,
            steps: BARS * song.song.time_signature.steps_per_bar(),
            now,
            later: &[],
            audition: None,
            grooves,
        };
        let name = format!("live@{from}");
        let compiled = window.compile()?;
        crate::score(out, &name, &compiled);
        origins(out, &name, &window)?;
    }
    Ok(())
}

/// A take played again: one window for each score playback takes up, named by the
/// transport step it is taken up at.
pub fn take(out: &mut String, take: &Take, grooves: &GrooveBank) -> Result<(), Uncompiled> {
    let passages = take.states.iter().map(|state| {
        let passage = Passage {
            song: state.project.parts(),
            flags: &state.flags,
            launched: &state.launched,
            timeline: state.timeline,
            held: &state.held,
        };
        (state.at, passage)
    });
    let passages: Vec<_> = passages.collect();
    // The bars after the end are of the meter the take ends in.
    let (_, last) = passages[passages.len() - 1];
    let ends_at = take.end.saturating_sub(1).max(take.start);
    let length = last.song.steps().max(1);
    let timeline = last.timeline;
    let timeline = timeline.unwrap_or(Segment::new(0, 0, None, last.song.song.end));
    let song_step = timeline.song_step(ends_at, length);
    let meter = last.song.scope_at(song_step.unwrap_or(ends_at % length));
    let bar = meter.time_signature().steps_per_bar() as u64;
    let run = Run {
        from: take.start,
        steps: take.end.saturating_sub(take.start) + TAIL_BARS * bar,
        now: passages[0].1,
        later: &passages[1..],
        grooves,
    };
    for window in run.windows(MOST) {
        let name = format!("take@{}", window.from);
        let compiled = window.compile()?;
        crate::score(out, &name, &compiled);
        origins(out, &name, &window)?;
    }
    Ok(())
}
