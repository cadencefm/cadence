//! A bounded drawing of the same source intervals used for automation.
//! Horizontal coordinates are relative to the start of the requested page.
use super::{Id, Leaf, NodeBody, Project, ValueClock, ValueMode};
use anyhow::{ensure, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum ValueTrace {
    /// Consecutive vertices at one time give both sides of a jump.
    Path(Vec<(f64, f32)>),
    /// A complete repeating contour is too dense to display as a line.
    Range { low: f32, high: f32 },
    /// Further detail requires a narrower view.
    DetailLimit,
}

impl Leaf<'_> {
    /// First source knot strictly ahead in the direction of travel.
    fn next_knot(self) -> f64 {
        let clock = self.clock;
        let time = clock.time();
        let backwards = clock.affine.descending();
        let knot = match self.body {
            NodeBody::Values { period, points, .. } if points.len() > 1 => {
                let period = f64::from(*period);
                let phase = time.rem_euclid(period);
                let base = (time - phase).round();
                if backwards {
                    let i = points.partition_point(|p| f64::from(p.step) < phase);
                    if i == 0 {
                        base - period + f64::from(points[points.len() - 1].step)
                    } else {
                        base + f64::from(points[i - 1].step)
                    }
                } else {
                    let i = points.partition_point(|p| f64::from(p.step) <= phase);
                    if i == points.len() {
                        base + period + f64::from(points[0].step)
                    } else {
                        base + f64::from(points[i].step)
                    }
                }
            }
            NodeBody::SeededValues { .. } if backwards => time.ceil() - 1.,
            NodeBody::SeededValues { .. } => time.floor() + 1.,
            _ => return clock.until,
        };
        clock.affine.crossing(knot).min(clock.until)
    }

    fn limit(self, end: f64, held: f32) -> Result<f32> {
        if matches!(
            self.body,
            NodeBody::Values {
                mode: ValueMode::Ramp,
                ..
            }
        ) {
            Self {
                clock: ValueClock {
                    pos: end,
                    ..self.clock
                },
                ..self
            }
            .value()
        } else {
            Ok(held)
        }
    }

    fn dense_trace(self, end: f64) -> ValueTrace {
        if self.clock.until >= end {
            if let NodeBody::Values { period, points, .. } = self.body {
                let span = (self.clock.affine.at(end) - self.clock.time()).abs();
                if span >= f64::from(*period) {
                    let (low, high) = points
                        .iter()
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                            (lo.min(p.value), hi.max(p.value))
                        });
                    return ValueTrace::Range { low, high };
                }
            }
        }
        ValueTrace::DetailLimit
    }
}

impl Project {
    /// Trace a definition without sampling a fixed grid. The caller sets the
    /// maximum number of linear or held intervals to visit while drawing.
    pub fn value_trace(
        &self,
        id: Id,
        start: usize,
        length: usize,
        budget: usize,
        ctx: super::EvalContext<'_>,
    ) -> Result<ValueTrace> {
        ensure!(length > 0 && budget > 0, "A curve needs a visible interval");
        let start = start as f64;
        let end = start + length as f64;
        let read = |at| {
            self.value_span_depth(
                id,
                ValueClock::point(at),
                self.reading(ctx.song_step, ctx.live_values),
                ctx.override_scope,
                0,
                &mut |_, _| {},
            )
        };
        let first = read(start)?;
        if let NodeBody::Values { period, points, .. } = first.body {
            let cycles =
                (first.clock.affine.at(end) - first.clock.time()).abs() / f64::from(*period);
            if points.len() > 1
                && first.clock.until >= end
                && cycles.floor() * points.len() as f64 > budget as f64
            {
                return Ok(first.dense_trace(end));
            }
        }
        let mut leaf = first;
        let mut value = leaf.value()?;
        let mut vertices = vec![(0., value)];
        for _ in 0..budget {
            let next = leaf.next_knot().min(end);
            if next <= leaf.clock.pos {
                break;
            }
            let left = leaf.limit(next, value)?;
            vertices.push((next - start, left));
            if next >= leaf.clock.until {
                leaf = read(next)?;
            } else {
                leaf.clock.pos = next;
            }
            value = leaf.value()?;
            if left != value {
                vertices.push((next - start, value));
            }
            if next == end {
                return Ok(ValueTrace::Path(vertices));
            }
        }
        Ok(first.dense_trace(end))
    }
}
