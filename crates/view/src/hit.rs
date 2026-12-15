//! What is where.
//!
//! Whatever lays a frame out writes one entry for each shape that can be pointed at.
//! A lens reads them to learn what the pointer is over. An entry carries what the
//! shape is and the geometry needed to turn pointer travel into musical distance. It
//! carries no instruction.
//!
//! A point names what is drawn there, the topmost first. A shape smaller than a
//! pointer's target is pointed at over the target's room around it, its halo, so a
//! small thing is easy to point at: where a point lies in the halos of shapes drawn on
//! the topmost shape there, as an item is drawn on its lane, it names the nearest of
//! them; where no shape is drawn there, the nearest shape whose halo holds it. A halo
//! never takes a point from a shape drawn beside it rather than beneath it.

use crate::frame::TileId;
use crate::input::Point;
use crate::layout::{Axis, ScrollKey};
use crate::score::Window;
use cadence_id::{ItemId, LaneId};
use cadence_model::address::Address;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Whether a point lies in it: its near edges are in it and its far edges are not,
    /// so two rectangles side by side never both hold a point.
    pub fn contains(self, point: Point) -> bool {
        (self.x..self.x + self.w).contains(&point.x) && (self.y..self.y + self.h).contains(&point.y)
    }

    /// How far a point lies from it: nothing where it holds the point.
    pub fn distance(self, point: Point) -> f32 {
        let dx = (self.x - point.x).max(point.x - (self.x + self.w)).max(0.0);
        let dy = (self.y - point.y).max(point.y - (self.y + self.h)).max(0.0);
        dx.hypot(dy)
    }

    /// What both rectangles cover. Where they do not meet it has no width or no
    /// height, and so contains nothing.
    #[must_use]
    pub fn meet(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self {
            x,
            y,
            w: (right - x).max(0.0),
            h: (bottom - y).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Chrome(ChromeHit),
    /// Part of the Score, in the tile it was drawn in.
    Score(Option<TileId>, ScoreHit),
    /// A control, in whichever lens or overlay drew it.
    Control(Option<TileId>, ControlHit),
    /// A scroll, in whichever lens or overlay laid it out.
    Scroll(Option<TileId>, ScrollHit),
    /// A surface over what lies beneath, a sheet or a card: pointing at it reaches
    /// nothing beneath.
    Surface(Option<TileId>),
}

impl Target {
    /// The tile it was drawn in, where it was drawn in one.
    pub fn tile(&self) -> Option<TileId> {
        match *self {
            Self::Score(tile, _)
            | Self::Control(tile, _)
            | Self::Scroll(tile, _)
            | Self::Surface(tile) => tile,
            Self::Chrome(ChromeHit::TileHeader(tile)) => Some(tile),
            Self::Chrome(ChromeHit::Play) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeHit {
    Play,
    TileHeader(TileId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScoreHit {
    /// Where an item shows.
    Item { item: ItemId, axis: TimeAxis },
    /// A lane where nothing shows.
    Lane { lane: LaneId, axis: TimeAxis },
    /// The bar ruler above the lanes.
    Ruler(TimeAxis),
    /// The ground under the lanes, where no lane lies.
    Timeline(TimeAxis),
}

impl ScoreHit {
    /// How the timeline that was pointed at maps steps to points and back.
    pub fn axis(&self) -> TimeAxis {
        match *self {
            Self::Item { axis, .. }
            | Self::Lane { axis, .. }
            | Self::Ruler(axis)
            | Self::Timeline(axis) => axis,
        }
    }
}

/// How a timeline lies across the screen: one owner for turning song steps into
/// points and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeAxis {
    /// Where the timeline starts across the screen.
    pub left: f32,
    /// How wide it is.
    pub width: f32,
    /// The stretch of the song it shows.
    pub window: Window,
    /// How far a wheel turns, with command held, to show half or twice as many steps.
    pub zoom_travel: f32,
}

impl TimeAxis {
    /// How wide a step is.
    pub fn points_per_step(&self) -> f32 {
        (f64::from(self.width) / self.window.steps()) as f32
    }

    /// Where a song step, or a point within one, lies across the screen. A step
    /// outside the window lies outside the timeline.
    pub fn x(&self, step: f64) -> f32 {
        let from_left = (step - self.window.first()) * f64::from(self.width) / self.window.steps();
        self.left + from_left as f32
    }

    /// The song step a point across the screen lies over, with how far into it. A
    /// timeline with no width lies over its first step alone.
    pub fn step(&self, x: f32) -> f64 {
        self.window.first() + self.steps(x - self.left)
    }

    /// The whole step a point across the screen lies in: the last step that starts
    /// where [`TimeAxis::x`] draws it at or before the point, so a point where a step
    /// is drawn to start lies in that step. A point before the song lies in its first
    /// step.
    pub fn step_at(&self, x: f32) -> u32 {
        let near = self.step(x).floor().clamp(0.0, f64::from(u32::MAX));
        // The nearest whole step below a step that fits a `u32` fits one.
        let mut step = near as u32;
        if self.width <= 0.0 || !x.is_finite() {
            return step;
        }
        for _ in 0..2 {
            if step > 0 && self.x(f64::from(step)) > x {
                step -= 1;
            }
        }
        for _ in 0..2 {
            if step < u32::MAX && self.x(f64::from(step) + 1.0) <= x {
                step += 1;
            }
        }
        step
    }

    /// How many steps a distance across the screen covers: none on a timeline with no
    /// width.
    pub fn steps(&self, points: f32) -> f64 {
        if self.width > 0.0 {
            f64::from(points) * self.window.steps() / f64::from(self.width)
        } else {
            0.0
        }
    }

    /// The same timeline showing another stretch of the song.
    #[must_use]
    pub fn showing(self, window: Window) -> Self {
        Self { window, ..self }
    }
}

/// Part of a scroll: what it shows, where the wheel turns it, or its bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollHit {
    pub key: ScrollKey,
    /// The way its children follow one another.
    pub along: Axis,
    pub part: ScrollPart,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollPart {
    /// The room its children show in.
    Room {
        /// How long the first child shown is along the scroll, with the gap after it:
        /// how far a wheel turns to bring one more child in.
        child: f32,
    },
    /// The thumb, which shows how much of the scroll is shown and where.
    Thumb {
        /// How far the thumb travels from showing the first child first to showing
        /// the furthest first.
        travel: f32,
    },
    /// The track the thumb lies in, on one side of the thumb.
    Track(Toward),
}

/// Which way along a scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// Toward the first child.
    Start,
    /// Toward the last.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlHit {
    pub address: Address,
    pub normalized: f32,
    /// Pointer travel from one end of the control to the other.
    pub travel_points: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    /// What is drawn there.
    pub shape: Rect,
    /// Around the shape, where it is pointed at when nothing drawn is: the shape grown
    /// about its centre to a pointer's target, never past what bounds it.
    pub halo: Rect,
    pub target: Target,
}

#[derive(Default)]
pub struct HitMap {
    entries: Vec<Entry>,
}

impl HitMap {
    /// Adds a shape painted over every one added before it.
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    /// What a point names: the topmost shape drawn there, or where none is, the
    /// nearest shape whose halo holds it.
    pub fn at(&self, point: Point) -> Option<&Entry> {
        self.under(point).next()
    }

    /// Everything at a point, what it names first: the halos holding it of shapes
    /// drawn on the topmost shape there, then the shapes drawn there, the topmost
    /// first, then the other halos holding it. Halos come the nearest first, and of
    /// two as near the topmost.
    pub fn under(&self, point: Point) -> impl Iterator<Item = &Entry> {
        let topmost = || self.entries.iter().enumerate().rev();
        let drawn: Vec<(usize, &Entry)> = topmost()
            .filter(|(_, entry)| entry.shape.contains(point))
            .collect();
        let mut near: Vec<(usize, &Entry)> = topmost()
            .filter(|(_, entry)| !entry.shape.contains(point) && entry.halo.contains(point))
            .collect();
        near.sort_by(|(_, a), (_, b)| {
            let (a, b) = (a.shape.distance(point), b.shape.distance(point));
            a.total_cmp(&b)
        });
        let on = |(at, entry): &(usize, &Entry)| {
            drawn.first().is_none_or(|&(beneath, body)| {
                let over = body.shape.meet(entry.shape);
                *at > beneath && over.w > 0.0 && over.h > 0.0
            })
        };
        let (on, beside): (Vec<_>, Vec<_>) = near.into_iter().partition(on);
        let named = on.into_iter().chain(drawn).chain(beside);
        named.map(|(_, entry)| entry)
    }

    /// Every shape, in the order painted.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn point(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn a_rectangle_holds_its_near_edges_and_not_its_far_ones() {
        let left = rect(0.0, 0.0, 10.0, 10.0);
        let right = rect(10.0, 0.0, 10.0, 10.0);
        assert!(left.contains(point(0.0, 0.0)));
        assert!(!left.contains(point(10.0, 5.0)));
        assert!(!left.contains(point(5.0, 10.0)));
        assert!(right.contains(point(10.0, 5.0)));
        assert_eq!(left.distance(point(13.0, 14.0)), 5.0);
        assert_eq!(left.distance(point(5.0, 5.0)), 0.0);
    }

    fn axis(left: f32, width: f32, first: f64, steps: f64) -> TimeAxis {
        TimeAxis {
            left,
            width,
            window: Window::new(first, steps).expect("a window in the song"),
            zoom_travel: 120.0,
        }
    }

    #[test]
    fn a_timeline_maps_steps_to_points_and_back() {
        // Steps 16 to 80 across 800 points from 100: 12.5 points a step.
        let axis = axis(100.0, 800.0, 16.0, 64.0);
        assert_eq!(axis.points_per_step(), 12.5);
        assert_eq!(axis.x(24.0), 200.0);
        assert_eq!(axis.step(200.0), 24.0);
        assert_eq!(axis.step(206.25), 24.5);
        assert_eq!(axis.steps(25.0), 2.0);
        assert_eq!(axis.step_at(206.25), 24);
        assert_eq!(axis.step_at(212.49), 24);
        assert_eq!(axis.step_at(212.5), 25);
        assert_eq!(axis.step_at(0.0), 8);
        assert_eq!(axis.step_at(-1000.0), 0);
        let wide = axis.showing(Window::from_start(NonZeroU64::MIN));
        assert_eq!((wide.x(0.5), wide.step_at(899.9)), (500.0, 0));
        let flat = TimeAxis { width: 0.0, ..axis };
        assert_eq!(
            (flat.steps(10.0), flat.step(500.0), flat.step_at(0.0)),
            (0.0, 16.0, 16)
        );
        assert_eq!(axis.step_at(f32::NAN), 0);
        assert_eq!(ScoreHit::Ruler(axis).axis(), axis);
        assert_eq!(ScoreHit::Timeline(axis).axis(), axis);
    }

    #[test]
    fn the_step_at_the_point_a_step_is_drawn_from_is_that_step() {
        // An axis the size of a long song at a fine zoom, where adding up in floating
        // point puts a step's start a hair before it.
        let fine = axis(52.39, 800.0, 131_072.0, 800.0 / 0.0831);
        assert_eq!(fine.step_at(fine.x(131_893.0)), 131_893);

        // And a spread of axes and steps, drawn from a fixed sequence.
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = |most: f64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 1_000_000) as f64 / 1_000_000.0 * most
        };
        for _ in 0..20_000 {
            let left = next(2000.0) as f32;
            let width = 1.0 + next(3000.0) as f32;
            let first = next(f64::from(1u32 << 20)).floor();
            let points_per_step = 0.05 + next(100.0);
            let axis = axis(left, width, first, f64::from(width) / points_per_step);
            let step = first + next(axis.window.steps()).floor();
            assert_eq!(
                f64::from(axis.step_at(axis.x(step))),
                step,
                "{axis:?} at {step}"
            );
            if step > 0.0 {
                let before = axis.x(step).next_down();
                let got = axis.step_at(before);
                assert!(
                    axis.x(f64::from(got)) <= before,
                    "{axis:?} before {step}: got {got}"
                );
            }
        }
    }

    fn entry(shape: Rect, halo: Rect, number: u64) -> Entry {
        let lane = LaneId::new(number).expect("lanes are numbered from one");
        let axis = axis(0.0, 100.0, 0.0, 10.0);
        Entry {
            shape,
            halo,
            target: Target::Score(None, ScoreHit::Lane { lane, axis }),
        }
    }

    fn named(map: &HitMap, at: Point) -> Option<u64> {
        map.at(at).map(|entry| match entry.target {
            Target::Score(_, ScoreHit::Lane { lane, .. }) => lane.get(),
            _ => 0,
        })
    }

    #[test]
    fn a_point_names_what_is_drawn_there_before_a_halo_beside_it_and_a_halo_on_it_before_it() {
        // A lane, and on it a wide item and two narrow ones painted after it: a narrow
        // one's halo reaches over the wide one, which still keeps every point it
        // draws, and over the lane, which gives its points to what is drawn on it.
        let mut map = HitMap::default();
        let lane = rect(0.0, 0.0, 100.0, 20.0);
        map.push(entry(lane, lane, 9));
        let wide = rect(0.0, 0.0, 50.0, 20.0);
        map.push(entry(wide, wide, 1));
        map.push(entry(
            rect(50.0, 0.0, 4.0, 20.0),
            rect(42.0, 0.0, 20.0, 20.0),
            2,
        ));
        map.push(entry(
            rect(70.0, 0.0, 2.0, 20.0),
            rect(61.0, 0.0, 20.0, 20.0),
            3,
        ));
        assert_eq!(named(&map, point(48.0, 10.0)), Some(1));
        assert_eq!(named(&map, point(51.0, 10.0)), Some(2));
        // Over the lane alone, the nearest halo: 61.5 is 7.5 from 2 and 8.5 from 3.
        assert_eq!(named(&map, point(61.5, 10.0)), Some(2));
        assert_eq!(named(&map, point(62.5, 10.0)), Some(3));
        assert_eq!(named(&map, point(90.0, 10.0)), Some(9));
        let under: Vec<Option<u64>> = map
            .under(point(61.5, 10.0))
            .map(|entry| match entry.target {
                Target::Score(_, ScoreHit::Lane { lane, .. }) => Some(lane.get()),
                _ => None,
            })
            .collect();
        assert_eq!(under, [Some(2), Some(3), Some(9)]);

        // Where nothing is drawn, the nearest halo.
        let mut bare = HitMap::default();
        bare.push(entry(
            rect(50.0, 0.0, 4.0, 20.0),
            rect(42.0, 0.0, 20.0, 20.0),
            2,
        ));
        assert_eq!(named(&bare, point(45.0, 10.0)), Some(2));
        assert_eq!(named(&bare, point(41.0, 10.0)), None);

        // An overlaid narrow bar spanning several stacked lanes keeps its halo over
        // every lane it overlaps, while an adjacent bar keeps points drawn on it.
        let mut bar = HitMap::default();
        bar.push(entry(
            rect(0.0, 0.0, 100.0, 36.0),
            rect(0.0, 0.0, 100.0, 36.0),
            10,
        ));
        bar.push(entry(
            rect(0.0, 36.0, 100.0, 36.0),
            rect(0.0, 36.0, 100.0, 36.0),
            11,
        ));
        bar.push(entry(
            rect(94.0, 60.0, 4.0, 30.0),
            rect(86.0, 60.0, 14.0, 30.0),
            21,
        ));
        bar.push(entry(
            rect(94.0, 10.0, 4.0, 50.0),
            rect(86.0, 10.0, 14.0, 50.0),
            20,
        ));
        assert_eq!(named(&bar, point(92.0, 20.0)), Some(20));
        assert_eq!(named(&bar, point(92.0, 50.0)), Some(20));
        assert_eq!(named(&bar, point(95.0, 65.0)), Some(21));

        // A narrow shape painted beneath a larger overlapping surface never steals a
        // point from the surface above it through its halo.
        let mut covered = HitMap::default();
        covered.push(entry(
            rect(50.0, 0.0, 4.0, 20.0),
            rect(42.0, 0.0, 20.0, 20.0),
            2,
        ));
        covered.push(entry(lane, lane, 9));
        assert_eq!(named(&covered, point(48.0, 10.0)), Some(9));
    }
}
