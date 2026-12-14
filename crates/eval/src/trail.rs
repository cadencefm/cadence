//! The readings a walk makes, noted as it makes them.
//!
//! Every reading of every node goes through `Walk::read`, so what was read to give a
//! result is whatever that function was asked for while the result was made: each node,
//! when on its own clock, by which other reading, and what it yielded. Nothing here
//! works out again which input a stage reads or at what time.
//!
//! A reading asked for by no other is one made from outside the graph: the node a lane
//! plays, or a curve that moves the harmony or a setting of the song. A reading a stage
//! asks for is one of its inputs, or a curve that moves one of its settings.

use crate::notes::Sounding;
use crate::stream::Hit;
use crate::walk::{Unread, Walk};
use cadence_id::NodeId;

/// What a reading of a node yielded.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen<'a> {
    Notes(Vec<Sounding<'a>>),
    Hits(Vec<Hit>),
    Value(f32),
    /// Nothing but the time: the node was read for where its clock is.
    Clock,
}

/// One reading of a node.
#[derive(Clone, Debug, PartialEq)]
pub struct Read<'a> {
    /// The node asked for, as the graph is written.
    pub asked: NodeId,
    /// The node read: the one asked for, or what stands in for it where it was read.
    pub node: NodeId,
    /// The reading that asked for this one, by its place in the trail.
    pub by: Option<usize>,
    /// When on the node's own clock, in steps: a whole step for notes and for a
    /// rhythm, a point of time for a curve.
    pub when: f64,
    pub yielded: Result<Seen<'a>, Unread>,
    /// Whether it was taken from what the walk had read before, so that nothing under
    /// it was read again.
    pub recalled: bool,
}

/// The readings made so far, and which of them are still being made.
#[derive(Debug, Default)]
pub(crate) struct Trail<'a> {
    reads: Vec<Read<'a>>,
    open: Vec<usize>,
}

impl<'a> Trail<'a> {
    /// Notes a reading as it starts, and gives its place.
    pub(crate) fn begin(&mut self, asked: NodeId, node: NodeId, when: f64) -> usize {
        let place = self.reads.len();
        self.reads.push(Read {
            asked,
            node,
            by: self.open.last().copied(),
            when,
            // Until it ends, a reading has yielded nothing that can be shown.
            yielded: Err(Unread::Kind(node)),
            recalled: false,
        });
        self.open.push(place);
        place
    }

    /// Notes what the reading at `place` came to.
    pub(crate) fn end(&mut self, place: usize, yielded: Result<Seen<'a>, Unread>, recalled: bool) {
        self.open.retain(|open| *open != place);
        if let Some(read) = self.reads.get_mut(place) {
            read.yielded = yielded;
            read.recalled = recalled;
        }
    }
}

impl<'a> Walk<'a> {
    /// Does some reading with every reading of a node noted, and gives the readings in
    /// the order they were asked for. Nothing read before is recalled in it, so every
    /// node the result came from is in the trail.
    pub fn traced<R>(&mut self, read: impl FnOnce(&mut Self) -> R) -> (R, Vec<Read<'a>>) {
        self.forget();
        let outer = self.trail.replace(Trail::default());
        let result = read(self);
        let trail = std::mem::replace(&mut self.trail, outer);
        (result, trail.map(|trail| trail.reads).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{at, curve, degree, n, notes, rhythm, song, stage};
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::transform::{ControlName, Transform};
    use cadence_music::curve::ValueMode;
    use cadence_sound::filter_grooves::GrooveBank;

    /// Each reading as the node read, who asked, and when.
    fn asked(trail: &[Read<'_>]) -> Vec<(u64, Option<u64>, f64)> {
        let reads = trail.iter().map(|read| {
            let by = read.by.map(|by| trail[by].node.get());
            (read.node.get(), by, read.when)
        });
        reads.collect()
    }

    #[test]
    fn a_trail_holds_each_node_read_when_and_for_which_other() {
        // Notes shifted a step, then let through by a rhythm.
        let nodes = [
            (1, notes(2, &[(0, degree(1)), (1, degree(2))])),
            (2, stage(Transform::Shift { steps: 1 }, 1, &[])),
            (3, rhythm("x.")),
            (4, stage(Transform::Mask, 2, &[3])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let (read, trail) = walk.traced(|walk| walk.notes(n(4), 2, &seat));
        assert_eq!(read.unwrap().len(), 1);
        // The mask reads its rhythm and then its notes, both at its own step; the shift
        // reads the written notes a step earlier.
        let expected = [
            (4, None, 2.0),
            (3, Some(4), 2.0),
            (2, Some(4), 2.0),
            (1, Some(2), 1.0),
        ];
        assert_eq!(asked(&trail), expected);
        assert_eq!(trail[1].yielded, Ok(Seen::Hits(vec![Hit::ON_THE_STEP])));
        let Ok(Seen::Notes(written)) = &trail[3].yielded else {
            panic!("written notes yield notes");
        };
        assert_eq!(written[0].sounded().lead().pitch.get(), 62);
    }

    #[test]
    fn a_curve_is_noted_at_each_time_a_note_reads_it() {
        // Two notes in a step each hold a control where the curve is when they start.
        let ramp = curve(
            ValueUnit::Normalized,
            ValueMode::Ramp,
            2,
            &[(0, 0.0), (1, 1.0)],
        );
        let target = ControlName::new("cutoff").unwrap();
        let nodes = [
            (1, notes(1, &[(0, degree(1)), (0, at(degree(3), 0.5))])),
            (2, ramp),
            (3, stage(Transform::Control { target }, 1, &[2])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let (_, trail) = walk.traced(|walk| walk.notes(n(3), 0, &seat));
        let curve: Vec<_> = trail.iter().filter(|read| read.node == n(2)).collect();
        let read: Vec<_> = curve
            .iter()
            .map(|read| (read.when, &read.yielded))
            .collect();
        let expected = [(0.0, &Ok(Seen::Value(0.0))), (0.5, &Ok(Seen::Value(0.5)))];
        assert_eq!(read, expected);
    }

    #[test]
    fn a_node_read_twice_at_one_step_is_noted_twice_and_read_once() {
        // Notes stacked on themselves.
        let nodes = [
            (1, notes(1, &[(0, degree(1))])),
            (2, stage(Transform::Stack, 1, &[1])),
        ];
        let project = song(nodes);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        // What was read before the trail began is read again in it.
        walk.notes(n(2), 0, &seat).unwrap();
        let (_, trail) = walk.traced(|walk| walk.notes(n(2), 0, &seat));
        let recalled = trail.iter().map(|read| (read.node.get(), read.recalled));
        let recalled: Vec<_> = recalled.collect();
        assert_eq!(recalled, [(2, false), (1, false), (1, true)]);
        // A reading outside a trail is not noted.
        walk.notes(n(2), 0, &seat).unwrap();
        assert!(walk.trail.is_none());
    }

    #[test]
    fn a_reading_that_fails_is_noted_with_why() {
        // A curve asked for notes.
        let flat = curve(ValueUnit::Normalized, ValueMode::Hold, 1, &[(0, 0.5)]);
        let project = song([(1, flat)]);
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let (read, trail) = walk.traced(|walk| walk.notes(n(1), 0, &seat));
        assert_eq!(read, Err(Unread::Kind(n(1))));
        assert_eq!(trail[0].yielded, Err(Unread::Kind(n(1))));
    }
}
