//! A single performance segment can lend its evaluated notes to a new mix.
//! Keep the reading with its exact inputs. Moving the transport or changing
//! the music needs no invalidation calls from editors or device code.

use super::{Audition, LiveSegment, PerformanceState, Project, ScoreWindow, LIVE_RING_STEPS};
use crate::params::{AddressClass, ParamRef};
use crate::score::Notes;
use std::sync::Arc;

/// A requested span. Only the performance compiler has an earlier reading.
pub(crate) struct Window<'a> {
    base: u64,
    steps: u64,
    previous: Option<&'a WindowNotes>,
}

impl<'a> Window<'a> {
    pub(crate) fn new(base: u64, steps: u64) -> Self {
        Self {
            base,
            steps,
            previous: None,
        }
    }

    pub(super) fn for_performance(base: u64, previous: Option<&'a WindowNotes>) -> Self {
        Self {
            base,
            steps: LIVE_RING_STEPS,
            previous,
        }
    }

    pub(crate) fn bounds(&self) -> anyhow::Result<(u64, u64, u64)> {
        let max = crate::material::MAX_SONG_STEPS as u64;
        anyhow::ensure!(
            (1..=max).contains(&self.steps),
            "Live window must be 1..={max} steps"
        );
        let end = self
            .base
            .checked_add(self.steps)
            .ok_or_else(|| anyhow::anyhow!("Live transport window exceeds step range"))?;
        Ok((self.base, self.steps, end))
    }

    /// A change of clock, launch, lane eligibility or score control changes
    /// what plays. A change to the mix alone leaves those decisions intact.
    pub(crate) fn notes_for(
        &self,
        statics: &Project,
        segments: &[LiveSegment<'_>],
    ) -> Option<Arc<Notes>> {
        let old = self.previous?;
        let [current] = segments else { return None };
        let PerformanceState {
            project,
            flags,
            active,
            timeline,
            live_values,
        } = &old.source;
        if self.base != old.base
            || current.audition.is_some()
            || current.song != statics
            || current.timeline != *timeline
            || current.active != active
            || !current.flags.same_lanes(flags)
            || !project.sound_patch_compatible(statics)
            || !note_controls(project, live_values).eq(note_controls(statics, current.live_values))
        {
            return None;
        }
        Some(Arc::clone(&old.notes))
    }
}

fn note_controls<'a>(
    project: &'a Project,
    values: &'a [(ParamRef, f32)],
) -> impl Iterator<Item = &'a (ParamRef, f32)> {
    values
        .iter()
        .filter(|(address, _)| project.address_class(*address) != AddressClass::Sound)
}

/// One bounded entry. Pending transitions and auditions are always compiled
/// in full and never retained. The project and notes are shared, not copied.
#[derive(Debug)]
pub(super) struct WindowNotes {
    source: PerformanceState,
    base: u64,
    notes: Arc<Notes>,
}

impl WindowNotes {
    pub(super) fn remember(
        statics: &Project,
        audition: Option<Audition>,
        mut segments: Vec<(u64, PerformanceState)>,
        base: u64,
        audio: &ScoreWindow,
    ) -> Option<Arc<Self>> {
        if audition.is_some() || segments.len() != 1 {
            return None;
        }
        let (_, source) = segments.pop()?;
        (source.project.as_ref() == statics).then(|| {
            Arc::new(Self {
                source,
                base,
                notes: Arc::clone(&audio.notes),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{Change, Performance};
    use crate::macros::{MacroBinding, MacroControl};
    use crate::mixer::{LiveFlags, OutParam, RackRef};
    use crate::params::VoiceSlotParam;
    use crate::timeline::Segment;

    // Compare the entire audible score, including locks, automation, tempo
    // and event origins, with an independent evaluation of the same inputs.
    fn checked(perf: &mut Performance, song: &Project, flags: &LiveFlags) -> ScoreWindow {
        let mut fresh = perf.clone();
        fresh.notes = None;
        let expected = fresh.compile(song, flags, None).unwrap();
        let actual = perf.compile(song, flags, None).unwrap();
        assert_eq!(actual, expected);
        actual
    }

    #[test]
    fn strip_moves_rides_and_rack_mutes_share_the_performance_notes() {
        let mut song = Project::demo();
        let mut flags = LiveFlags::default();
        let mut perf = Performance::new(&song);
        let first = checked(&mut perf, &song, &flags);
        assert!(!first.events().is_empty());
        song.master.out.gain = 0.31;
        song.racks[0].out.pan = -0.5;
        perf.update_heard_project(&song, &flags);
        let mixed = checked(&mut perf, &song, &flags);
        assert_ne!(first.master, mixed.master);
        assert!(Arc::ptr_eq(&first.notes, &mixed.notes));
        let rack = RackRef::Rack(song.racks[0].id);
        let target = ParamRef::Out {
            rack,
            param: OutParam::Pan,
        };
        for value in [Some(0.75), None] {
            perf.set_live_value(target, value, "Pan".into());
            let updated = checked(&mut perf, &song, &flags);
            assert!(Arc::ptr_eq(&first.notes, &updated.notes));
            assert_eq!(updated == mixed, value.is_none());
        }
        flags.set_rack_muted(rack, true).unwrap();
        perf.apply_rack_flags(&flags);
        let muted = checked(&mut perf, &song, &flags);
        assert!(Arc::ptr_eq(&first.notes, &muted.notes));
        assert_ne!(muted, mixed);
        flags.set_lane_muted(song.lanes[0].id, true);
        perf.update_heard_project(&song, &flags);
        let fewer = checked(&mut perf, &song, &flags);
        assert!(fewer.events().len() < first.events().len());
    }

    #[test]
    fn score_controls_invalidate_notes_on_write_ride_and_release() {
        let mut song = Project::demo();
        let flags = LiveFlags::default();
        let transpose = ParamRef::Lane {
            lane: song.lanes[0].id,
            slot: VoiceSlotParam::Transpose,
        };
        let mut control = MacroControl::new(0, "Shift");
        control
            .bindings
            .push(MacroBinding::new(transpose, 0.0, 1.0));
        song.macros.push(control);
        let mut perf = Performance::new(&song);
        let initial = checked(&mut perf, &song, &flags);
        song.macros[0].value = f32::EPSILON;
        perf.update_heard_project(&song, &flags);
        let moved = checked(&mut perf, &song, &flags);
        assert!(!Arc::ptr_eq(&initial.notes, &moved.notes));
        for target in [ParamRef::Macro { index: 0 }, transpose] {
            perf.set_live_value(target, Some(0.6), "Transpose".into());
            let raised = checked(&mut perf, &song, &flags);
            assert_ne!(raised.events(), moved.events());
            perf.set_live_value(target, None, "Release".into());
            assert_eq!(checked(&mut perf, &song, &flags), moved);
        }
    }

    #[test]
    fn launches_jumps_ring_motion_and_auditions_follow_their_own_clocks() {
        let song = Project::demo();
        let flags = LiveFlags::default();
        let mut perf = Performance::new(&song);
        let lane = &song.lanes[0];
        let initial = checked(&mut perf, &song, &flags);
        perf.enqueue(
            16,
            Change::Launch {
                lane: lane.id,
                entry: lane.launch[0],
            },
            "Launch".into(),
        );
        checked(&mut perf, &song, &flags);
        assert!(perf.notes.is_none());
        perf.next_step = 16;
        perf.land_due();
        checked(&mut perf, &song, &flags);
        perf.set_segment(Segment::new(16, 4, None, song.end));
        checked(&mut perf, &song, &flags);
        perf.next_step = 35;
        let advanced = checked(&mut perf, &song, &flags);
        assert_ne!(initial.live_window, advanced.live_window);
        perf.audition = Some(Audition {
            node: lane.launch[0].node,
            rack: lane.rack,
            anchor: 35,
            length: 5,
            solo: true,
        });
        checked(&mut perf, &song, &flags);
        assert!(perf.notes.is_none());
        perf.audition = None;
        assert_eq!(checked(&mut perf, &song, &flags), advanced);
    }
}
