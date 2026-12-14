//! The live windows of a song as the golden tables have them: the arrangement as live
//! playback hears it from transport step 0, with nothing launched over it, compiled
//! over sixty-four bars from step 0 and from step 1,024.

use cadence_eval::played::Played;
use cadence_eval::song::Uncompiled;
use cadence_eval::window::{Origin, Passage, Window};
use cadence_model::project::Project;
use cadence_playback::timeline::Segment;
use cadence_sound::filter_grooves::GrooveBank;
use cadence_sound::mixer::LiveFlags;
use std::fmt::Write as _;

const BARS: usize = 64;
const FROM: [u64; 2] = [0, 1024];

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
