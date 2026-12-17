//! Immutable, flat automation in musical time. A run chooses a contour and
//! its clock. A contour stores each breakpoint once, independent of speed.
use crate::macros::MacroBinding;
use crate::material::ValuePoint;
use crate::params::ValueMode;
use std::sync::Arc;

/// Preserve the original song coordinate when reducing a repeating range.
/// Project a candidate crossing back to that coordinate before deciding
/// which side owns the sample. This avoids a fixed epsilon in musical time.
#[derive(Clone, Copy)]
pub(crate) struct Position {
    song: f64,
    local: f64,
}
impl Position {
    fn new(song: f64) -> Self {
        Self { song, local: song }
    }
    fn reached(self, boundary: f64) -> bool {
        self.local >= boundary || self.on(boundary)
    }
    fn on(self, boundary: f64) -> bool {
        self.local == boundary
            || (self.local != self.song && self.song + (boundary - self.local) == self.song)
    }
}

// With at most MAX_DEPTH - 1 transformations, products of factors up to
// sixteen fit into 124 bits. Keep the factors separate until the final read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Clock {
    num: i128,
    den: i128,
    offset: f64,
}

impl Clock {
    pub(crate) const UNIT: Self = Self {
        num: 1,
        den: 1,
        offset: 0.,
    };

    #[inline]
    pub(crate) fn at(self, t: f64) -> f64 {
        self.read(Position::new(t))
    }
    fn read(self, pos: Position) -> f64 {
        let value = (pos.local * self.num as f64 + self.offset) / self.den as f64;
        // A rational edge can round into the previous cell when mapped
        // back to source time. Only the exact crossing owns the boundary.
        let knot = value.round();
        let shift = pos.song - pos.local;
        let crossing =
            (knot * self.den as f64 - self.offset + shift * self.num as f64) / self.num as f64;
        if pos.song == crossing {
            knot
        } else {
            value
        }
    }

    pub(crate) fn entry(self, pos: f64) -> f64 {
        self.enter(Position::new(pos))
    }
    fn enter(self, pos: Position) -> f64 {
        let t = self.read(pos);
        if self.descending() && t.fract() == 0. {
            t - 1.
        } else {
            t
        }
    }

    pub(crate) fn descending(self) -> bool {
        self.num < 0
    }

    pub(crate) fn shift(mut self, steps: f64) -> Self {
        self.offset += steps * self.den as f64;
        self
    }

    pub(crate) fn reverse(mut self, origin: f64) -> Self {
        self.num = -self.num;
        self.offset = origin * self.den as f64 - self.offset;
        self
    }

    pub(crate) fn scale(self, n: u16, d: u16) -> Option<Self> {
        let n = i128::from(n.max(1));
        let d = i128::from(d.max(1));
        let mut num = self.num.checked_mul(n)?;
        let mut den = self.den.checked_mul(d)?;
        let (mut a, mut b) = (num.abs(), den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        num /= a;
        den /= a;
        Some(Self {
            num,
            den,
            offset: self.offset * n as f64 / a as f64,
        })
    }

    pub(crate) fn period(self, steps: u64) -> Period {
        Period {
            ticks: steps as f64 * self.den as f64,
            rate: self.num.unsigned_abs() as f64,
        }
    }

    pub(crate) fn crossing(self, boundary: f64) -> f64 {
        (boundary * self.den as f64 - self.offset) / self.num as f64
    }
}

/// A point owns the interval up to the next point, including across wrap.
#[derive(Debug, PartialEq)]
pub(crate) struct Contour {
    period: u32,
    mode: ValueMode,
    points: Box<[ValuePoint]>,
}

impl Contour {
    pub(crate) fn new(period: u32, mode: ValueMode, points: Box<[ValuePoint]>) -> Self {
        Self {
            period,
            mode,
            points,
        }
    }

    fn sample(&self, clock: Clock, pos: Position) -> f32 {
        let at = if self.mode == ValueMode::Hold {
            clock.enter(pos)
        } else {
            clock.read(pos)
        };
        sample_sorted(self.period, self.mode, &self.points, at).unwrap_or(0.)
    }
}

fn prior_point(points: &[ValuePoint], phase: f64) -> usize {
    points
        .partition_point(|p| f64::from(p.step) <= phase)
        .checked_sub(1)
        .unwrap_or_else(|| points.len().saturating_sub(1))
}

pub(crate) fn sample_sorted(
    period: u32,
    mode: ValueMode,
    points: &[ValuePoint],
    at: f64,
) -> Option<f32> {
    if period == 0 || !at.is_finite() {
        return None;
    }
    let phase = at.rem_euclid(f64::from(period));
    interpolate(period, mode, points, prior_point(points, phase), phase)
}

/// The authoring evaluator also accepts unordered input. The prepared reader
/// can binary-search validated points. Both use the same cyclic interpolation.
pub(crate) fn interpolate(
    period: u32,
    mode: ValueMode,
    points: &[ValuePoint],
    prior: usize,
    at: f64,
) -> Option<f32> {
    Some(Segment::new(period, mode, points, prior)?.at(at))
}

/// A single authored segment, including one crossing the cycle seam.
/// Point and block reads use identical arithmetic at every sample.
struct Segment {
    period: f64,
    start: f64,
    span: f64,
    from: f32,
    to: f32,
}
impl Segment {
    fn new(period: u32, mode: ValueMode, points: &[ValuePoint], prior: usize) -> Option<Self> {
        let a = points.get(prior)?;
        let next = (prior + 1) % points.len();
        let b = points.get(next)?;
        let span =
            i64::from(b.step) - i64::from(a.step) + if next == 0 { i64::from(period) } else { 0 };
        Some(Self {
            period: f64::from(period),
            start: f64::from(a.step),
            span: span.max(1) as f64,
            from: a.value,
            to: if mode == ValueMode::Ramp {
                b.value
            } else {
                a.value
            },
        })
    }
    #[inline]
    fn at(&self, phase: f64) -> f32 {
        if self.from == self.to {
            return self.from;
        }
        let dt = phase - self.start;
        let elapsed = if dt < 0. {
            dt.rem_euclid(self.period)
        } else {
            dt
        };
        self.from + (self.to - self.from) * (elapsed / self.span).clamp(0., 1.) as f32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Motion(Shape);

#[derive(Clone, Debug)]
enum Shape {
    Fixed(f32),
    Curve {
        contour: Arc<Contour>,
        clock: Clock,
        binding: Option<MacroBinding>,
    },
}

impl PartialEq for Shape {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Fixed(a), Self::Fixed(b)) => a == b,
            (
                Self::Curve {
                    contour: a,
                    clock: x,
                    binding: p,
                },
                Self::Curve {
                    contour: b,
                    clock: y,
                    binding: q,
                },
            ) => x == y && p == q && (Arc::ptr_eq(a, b) || a == b),
            _ => false,
        }
    }
}

impl Motion {
    pub(crate) fn fixed(value: f32) -> Self {
        Self(Shape::Fixed(value))
    }
    pub(crate) fn curve(
        contour: Arc<Contour>,
        clock: Clock,
        binding: Option<MacroBinding>,
    ) -> Self {
        Self(Shape::Curve {
            contour,
            clock,
            binding,
        })
    }
    pub(crate) fn sample(&self, pos: Position) -> f32 {
        match &self.0 {
            Shape::Fixed(value) => *value,
            Shape::Curve {
                contour,
                clock,
                binding,
            } => {
                let v = contour.sample(*clock, pos);
                binding.map_or(v, |b| b.evaluate(v))
            }
        }
    }
    pub(crate) fn written_at(&self, pos: Position) -> Option<f32> {
        match self.0 {
            Shape::Fixed(_) => None,
            Shape::Curve { .. } => Some(self.sample(pos)),
        }
    }

    pub(crate) fn is_normalized(&self) -> bool {
        match &self.0 {
            Shape::Fixed(v) => (0.0..=1.0).contains(v),
            // Curves and their bindings are prepared from validated sources.
            Shape::Curve { .. } => true,
        }
    }
}

/// Repeating a structural selection reuses its prepared runs. Both sides
/// of the ratio are retained so a fractional cycle does not accumulate drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Period {
    ticks: f64,
    rate: f64,
}
impl Period {
    // Multiply absolute positions before subtracting the origin. At a
    // fractional crossing the reverse operation can land one ulp early.
    fn tick(self, t: f64) -> f64 {
        let x = t * self.rate;
        let n = x.round();
        if n / self.rate == t {
            n
        } else {
            x
        }
    }
    pub(crate) fn turn(self, start: f64) -> f64 {
        (self.tick(start) + self.ticks) / self.rate
    }
    fn wrap(self, start: f64, t: f64) -> f64 {
        if t < self.turn(start) {
            return t;
        }
        let base = self.tick(start);
        let tick = base + (self.tick(t) - base).rem_euclid(self.ticks);
        (tick / self.rate).max(start)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Repeat {
    start: f64,
    end: f64,
    period: Period,
}

#[derive(Clone, Debug, PartialEq)]
struct Run<T> {
    end: f64,
    value: T,
}

pub(crate) fn tail_position(steps: usize) -> f64 {
    (steps as f64).next_down().max(0.)
}

#[derive(Clone, Debug, PartialEq)]
enum Origin {
    Moving(f64),
    Held(f64),
}

/// A continuous stretch of song time owned by one revision. Even a ring
/// slot near zero can refer to a late song step. Keep the original clock
/// for both branch crossings and contour reads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block<T> {
    end_slot: usize,
    origin: Origin,
    runs: Vec<Run<T>>,
    // A nested cycle may repeat many times before its containing section
    // ends. Each level contains disjoint intervals in chronological order.
    folds: Vec<Vec<Repeat>>,
}

impl<T> Block<T> {
    pub(crate) fn new(end_slot: usize, offset: f64) -> Self {
        Self {
            end_slot,
            origin: Origin::Moving(offset),
            runs: Vec::new(),
            folds: Vec::new(),
        }
    }
    pub(crate) fn held(end_slot: usize, position: f64, value: T) -> Self {
        Self {
            end_slot,
            origin: Origin::Held(position),
            runs: vec![Run {
                end: f64::INFINITY,
                value,
            }],
            folds: Vec::new(),
        }
    }
    pub(crate) fn repeat(&mut self, depth: usize, start: f64, end: f64, period: Period) {
        if self.folds.len() == depth {
            self.folds.push(Vec::new());
        }
        self.folds[depth].push(Repeat { start, end, period });
    }
    pub(crate) fn push(&mut self, end: f64, value: T)
    where
        T: PartialEq,
    {
        if let Some(last) = self.runs.last_mut().filter(|r| r.value == value) {
            last.end = end;
        } else {
            self.runs.push(Run { end, value });
        }
    }
    fn at(&self, t: f64) -> Option<(&T, Position)> {
        let mut pos = Position::new(t);
        for level in &self.folds {
            let i = level.partition_point(|r| pos.reached(r.end));
            let Some(r) = level.get(i).filter(|r| pos.reached(r.start)) else {
                break;
            };
            pos.local = r.period.wrap(r.start, pos.local);
        }
        let i = self.runs.partition_point(|r| pos.reached(r.end));
        self.runs.get(i).map(|r| (&r.value, pos))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Timeline<T> {
    length: usize,
    blocks: Vec<Block<T>>,
}

impl<T> Timeline<T> {
    pub(crate) fn new(length: usize) -> Self {
        Self {
            length,
            blocks: Vec::new(),
        }
    }
    pub(crate) fn constant(length: usize, value: T) -> Self
    where
        T: PartialEq,
    {
        let mut block = Block::new(length, 0.);
        block.push(length as f64, value);
        Self {
            length,
            blocks: vec![block],
        }
    }
    pub(crate) fn push(&mut self, block: Block<T>) {
        self.blocks.push(block)
    }
    pub(crate) fn len(&self) -> usize {
        self.length
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.blocks
            .iter()
            .flat_map(|b| b.runs.iter().map(|r| &r.value))
    }
    #[inline]
    pub(crate) fn at(&self, pos: f64) -> Option<(&T, Position)> {
        let pos = if pos.is_finite() { pos } else { 0. };
        let length = self.length as f64;
        let base = if (0.0..length).contains(&pos) {
            0.
        } else {
            (pos / length).floor() * length
        };
        let slot = (pos - base) as usize;
        let index = self.blocks.partition_point(|b| b.end_slot <= slot);
        let block = self.blocks.get(index)?;
        block.at(match block.origin {
            Origin::Moving(offset) => pos + (offset - base),
            Origin::Held(at) => at,
        })
    }
}

impl Timeline<Motion> {
    // For a single untransformed contour, all positions inside a step
    // share the same two authored knots. Compute each phase independently.
    pub(crate) fn fill_step(&self, positions: &[f64], out: &mut [f32]) -> Option<()> {
        let [block] = self.blocks.as_slice() else {
            return None;
        };
        let [run] = block.runs.as_slice() else {
            return None;
        };
        let Origin::Moving(origin) = block.origin else {
            return None;
        };
        let Shape::Curve {
            contour,
            clock,
            binding,
        } = &run.value.0
        else {
            return None;
        };
        if *clock != Clock::UNIT || !block.folds.is_empty() || out.len() != positions.len() {
            return None;
        }
        let first = *positions.first()?;
        let step = first.floor();
        if first < 0. || !positions.iter().all(|&p| p >= step && p < step + 1.) {
            return None;
        }
        let slot = step.rem_euclid(self.length as f64);
        // Advancing into a later song range can round a position across
        // an edge. Keep the scalar reader's exact order of operations there.
        if origin > step - slot {
            return None;
        }
        let phase = (slot + origin).rem_euclid(f64::from(contour.period));
        let prior = prior_point(&contour.points, phase);
        let piece = Segment::new(contour.period, contour.mode, &contour.points, prior)?;
        let map = |v| binding.map_or(v, |b| b.evaluate(v));
        if piece.from == piece.to {
            out.fill(map(piece.from));
        } else {
            let offset = step - phase;
            for (v, t) in out.iter_mut().zip(positions) {
                *v = map(piece.at(t - offset));
            }
        }
        Some(())
    }

    pub(crate) fn sample(&self, pos: f64) -> f32 {
        self.at(pos).map_or(0., |(motion, t)| motion.sample(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::{MixerParamTarget, RackRef};

    #[test]
    fn a_render_block_reads_the_same_authored_points_as_individual_frames() {
        let inverted = MacroBinding::new(
            MixerParamTarget::Send {
                rack: RackRef::Rack(1),
                target: 2,
            }
            .into(),
            0.8,
            0.1,
        );
        for mode in [ValueMode::Hold, ValueMode::Ramp] {
            let contour = Arc::new(Contour::new(
                7,
                mode,
                Box::new([
                    ValuePoint {
                        step: 1,
                        value: 0.25,
                    },
                    ValuePoint {
                        step: 3,
                        value: 0.8,
                    },
                    ValuePoint {
                        step: 6,
                        value: 0.1,
                    },
                ]),
            ));
            for binding in [None, Some(inverted)] {
                let lane = Timeline::constant(
                    16,
                    Motion::curve(Arc::clone(&contour), Clock::UNIT, binding),
                );
                for step in 0..48 {
                    let positions: [f64; 64] =
                        std::array::from_fn(|i| f64::from(step) + i as f64 / 64.);
                    let mut values = [0.; 64];
                    lane.fill_step(&positions, &mut values).unwrap();
                    for (t, value) in positions.into_iter().zip(values) {
                        assert_eq!(value, lane.sample(t));
                    }
                }
                let mut output = [-1.; 2];
                assert!(lane.fill_step(&[2.99, 3.], &mut output).is_none());
                assert_eq!(output, [-1.; 2]);
                let mut live = Timeline::new(16);
                let mut block = Block::new(16, 16.);
                block.push(
                    32.,
                    Motion::curve(Arc::clone(&contour), Clock::UNIT, binding),
                );
                live.push(block);
                // A local position just below one maps to song position 17,
                // exactly on a breakpoint.
                let edge = 1_f64.next_down();
                assert_eq!(live.sample(edge), live.sample(1.));
                assert!(live.fill_step(&[0.9, edge], &mut output).is_none());
                let positions = [16. + 1. / 3., 16. + 2. / 3.];
                live.fill_step(&positions, &mut output).unwrap();
                assert_eq!(output, positions.map(|t| live.sample(t)));
            }
        }
    }
}
