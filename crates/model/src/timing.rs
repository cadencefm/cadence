//! When a change made while the song plays is heard.

use crate::material::nodes::Mistyped;
use crate::project::Project;
use cadence_id::NodeId;

/// The most bars a launch waits for.
pub const MAX_BOUNDARY_BARS: u32 = 64;

/// The most steps after a boundary a change may come and still land on it.
pub const MAX_LATE_TOLERANCE: u32 = 4;

/// Where a change lands on the playing clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Now,
    Beat,
    Bar,
    /// The next bar that is a multiple of `count`.
    Bars {
        count: u32,
    },
    /// The next step where this node comes round.
    Cycle {
        node: NodeId,
    },
}

/// When an edit to the song is heard while it plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditTiming {
    /// On the next step.
    #[default]
    Now,
    /// Where a launch would land.
    Launch,
}

/// A song's timing for what is done to it by hand while it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveTiming {
    pub launch: Boundary,
    pub edits: EditTiming,
    /// A change made within this many steps after a boundary lands on it.
    pub late_tolerance_steps: u32,
}

impl Default for LiveTiming {
    fn default() -> Self {
        Self {
            launch: Boundary::Bar,
            edits: EditTiming::Now,
            late_tolerance_steps: 1,
        }
    }
}

impl Project {
    /// The step a change waiting for `boundary` is heard from, when `next` is the next
    /// step to play: the first such boundary at or after `next`, or the one just passed
    /// when that is no more than the song's late tolerance behind. A press just after
    /// a boundary usually meant that boundary, so the step may be before `next`.
    pub fn lands(&self, boundary: Boundary, next: u64) -> Result<u64, Mistyped> {
        let (previous, upcoming) = match boundary {
            Boundary::Now => return Ok(next),
            Boundary::Beat => self.parts().bar_map().prev_and_next_beat(next),
            Boundary::Bar => self.parts().bar_map().prev_and_next_bar_group(next, 1),
            Boundary::Bars { count } => self.parts().bar_map().prev_and_next_bar_group(next, count),
            Boundary::Cycle { node } => {
                let period = self.nodes().resolve(node)?.period;
                let previous = next.saturating_sub(1) / period * period;
                (previous, next.div_ceil(period).saturating_mul(period))
            }
        };
        let tolerated = u64::from(self.song().timing.late_tolerance_steps);
        if upcoming > next && next - previous <= tolerated {
            Ok(previous)
        } else {
            Ok(upcoming)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::node::{Body, Node};
    use crate::material::nodes;
    use crate::song;
    use cadence_id::id;
    use cadence_notation::name;

    const MOTIF: NodeId = id!(NodeId(1));

    /// A song in four-four with a named rhythm five steps long.
    fn song() -> Project {
        let steps = vec![true, false, false, true, false];
        let motif = Node::new(MOTIF, Some(name!("Motif")), Body::Rhythm { steps }).unwrap();
        let project = Project::titled(name!("Timing"));
        project.edited([nodes::Edit::Add(motif).into()]).unwrap()
    }

    fn tolerating(project: &Project, steps: u32) -> Project {
        let timing = LiveTiming {
            late_tolerance_steps: steps,
            ..project.song().timing
        };
        project.edited([song::Edit::Timing(timing).into()]).unwrap()
    }

    #[test]
    fn a_change_lands_on_the_next_boundary_or_on_one_just_passed() {
        let project = song();
        assert_eq!(project.song().timing.late_tolerance_steps, 1);
        assert_eq!(project.lands(Boundary::Now, 5), Ok(5));

        // On a boundary it lands there; one step late it lands on the one passed; two
        // steps late it waits for the next.
        assert_eq!(project.lands(Boundary::Beat, 0), Ok(0));
        assert_eq!(project.lands(Boundary::Beat, 4), Ok(4));
        assert_eq!(project.lands(Boundary::Beat, 5), Ok(4));
        assert_eq!(project.lands(Boundary::Beat, 6), Ok(8));
        assert_eq!(project.lands(Boundary::Bar, 16), Ok(16));
        assert_eq!(project.lands(Boundary::Bar, 17), Ok(16));
        assert_eq!(project.lands(Boundary::Bar, 18), Ok(32));
        let two_bars = Boundary::Bars { count: 2 };
        assert_eq!(project.lands(two_bars, 17), Ok(32));
        assert_eq!(project.lands(two_bars, 33), Ok(32));

        let strict = tolerating(&project, 0);
        assert_eq!(strict.lands(Boundary::Beat, 5), Ok(8));
        let loose = tolerating(&project, 4);
        assert_eq!(loose.lands(Boundary::Beat, 7), Ok(4));
        assert_eq!(loose.lands(Boundary::Beat, 8), Ok(8));
        assert_eq!(loose.lands(Boundary::Bar, 20), Ok(16));
        assert_eq!(loose.lands(Boundary::Bar, 21), Ok(32));
    }

    #[test]
    fn a_change_waiting_for_a_node_lands_where_the_node_comes_round() {
        let project = song();
        let cycle = Boundary::Cycle { node: MOTIF };
        assert_eq!(project.lands(cycle, 0), Ok(0));
        assert_eq!(project.lands(cycle, 10), Ok(10));
        assert_eq!(project.lands(cycle, 11), Ok(10));
        assert_eq!(project.lands(cycle, 12), Ok(15));

        // A node seven steps long last comes round one step before the last a number
        // holds. A change waiting there lands on it, and one waiting past it lands at
        // the end, there being no next time.
        let seven = id!(NodeId(2));
        let steps = vec![true; 7];
        let long = Node::new(seven, Some(name!("Seven")), Body::Rhythm { steps }).unwrap();
        let project = project.edited([nodes::Edit::Add(long).into()]).unwrap();
        let strict = tolerating(&project, 0);
        let cycle = Boundary::Cycle { node: seven };
        assert_eq!((u64::MAX - 1) % 7, 0);
        assert_eq!(strict.lands(cycle, u64::MAX - 1), Ok(u64::MAX - 1));
        assert_eq!(strict.lands(cycle, u64::MAX), Ok(u64::MAX));
        assert_eq!(strict.lands(cycle, u64::MAX - 3), Ok(u64::MAX - 1));

        let gone = id!(NodeId(9));
        let missing = Boundary::Cycle { node: gone };
        assert_eq!(project.lands(missing, 3), Err(Mistyped::Missing(gone)));
    }
}
