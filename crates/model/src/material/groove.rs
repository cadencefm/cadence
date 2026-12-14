//! A filter groove written out as material, for a filter to follow in the groove's
//! place and for a hand to change.

use super::kind::ValueUnit;
use super::node::Body;
use super::transform::Transform;
use cadence_music::curve::{Point, ValueMode};
use cadence_sound::filter_grooves::{FilterGroove, StepsPerBar, MAX_STEP_LEVEL};

/// What a groove is written out as.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// A curve of shares with a point at every step of the groove: a rest is nothing
    /// and the hardest trigger is all. It ramps where the groove is smooth and is held
    /// where it is not.
    pub curve: Body,
    /// The stage to read the curve through so that it keeps the groove's time. A curve
    /// has a point a step, sixteen to the bar; a groove of eight or thirty-two steps to
    /// the bar runs at half or twice that. Nothing at sixteen.
    pub rate: Option<Transform>,
}

/// The material that reads as `groove` does.
pub fn written(groove: &FilterGroove) -> Written {
    let share = |level: u8| f32::from(level) / f32::from(MAX_STEP_LEVEL);
    let points = groove.steps().iter().zip(0..);
    let points = points.map(|(&level, step)| Point {
        step,
        value: share(level),
    });
    let rate = match groove.steps_per_bar() {
        StepsPerBar::Eight => Some(Transform::TimeScale { num: 1, den: 2 }),
        StepsPerBar::Sixteen => None,
        StepsPerBar::ThirtyTwo => Some(Transform::TimeScale { num: 2, den: 1 }),
    };
    Written {
        curve: Body::Values {
            unit: ValueUnit::Normalized,
            period: groove.steps().len() as u32,
            mode: if groove.is_smooth() {
                ValueMode::Ramp
            } else {
                ValueMode::Hold
            },
            points: points.collect(),
        },
        rate,
    }
}

#[cfg(test)]
mod tests {
    use super::super::kind::Kind;
    use super::super::node::Node;
    use super::super::nodes::Nodes;
    use super::*;
    use cadence_id::{id, NodeId};
    use cadence_notation::name;
    use cadence_sound::filter_grooves::{GrooveSlot, MAX_GROOVE_STEPS};

    const CURVE: NodeId = id!(NodeId(1));
    const STAGE: NodeId = id!(NodeId(2));

    fn groove(steps_per_bar: u8, smooth: bool, steps: Vec<u8>) -> FilterGroove {
        let slot = GrooveSlot::new(3).unwrap();
        let per_bar = StepsPerBar::new(steps_per_bar).unwrap();
        FilterGroove::new(slot, name!("Pump"), name!("Test"), per_bar, smooth, steps).unwrap()
    }

    /// How long the groove's material takes to come round, read through its stage.
    fn period(written: Written) -> u64 {
        let curve = Node::new(CURVE, None, written.curve).unwrap();
        let stage = written.rate.map(|transform| Body::Apply {
            transform,
            bypassed: false,
            main: CURVE,
            sides: Vec::new(),
        });
        let read = if stage.is_some() { STAGE } else { CURVE };
        let stage = stage.map(|body| Node::new(STAGE, None, body).unwrap());
        let nodes = Nodes::new([curve].into_iter().chain(stage).collect()).unwrap();
        let resolved = nodes.resolve(read).unwrap();
        assert_eq!(resolved.kind, Kind::Values(ValueUnit::Normalized));
        resolved.period
    }

    #[test]
    fn a_groove_is_written_as_a_share_at_every_step() {
        let snappy = written(&groove(16, false, vec![127, 0, 64]));
        let points = [(0, 1.0), (1, 0.0), (2, 64.0 / 127.0)];
        let points = points.map(|(step, value)| Point { step, value });
        let curve = Body::Values {
            unit: ValueUnit::Normalized,
            period: 3,
            mode: ValueMode::Hold,
            points: points.to_vec(),
        };
        assert_eq!(snappy.curve, curve);
        assert_eq!(snappy.rate, None);

        let smooth = written(&groove(16, true, vec![127, 0, 64]));
        assert!(matches!(
            smooth.curve,
            Body::Values {
                mode: ValueMode::Ramp,
                ..
            }
        ));
    }

    #[test]
    fn a_groove_keeps_its_time_whatever_its_steps_to_the_bar() {
        let four = vec![127, 0, 0, 0];
        assert_eq!(period(written(&groove(16, false, four.clone()))), 4);
        assert_eq!(period(written(&groove(8, false, four.clone()))), 8);
        assert_eq!(period(written(&groove(32, false, four))), 2);
        // The longest and loudest groove is still a node.
        let full = vec![MAX_STEP_LEVEL; MAX_GROOVE_STEPS];
        assert_eq!(period(written(&groove(16, true, full))), 64);
    }
}
