//! A control: the rotary dial every lens shows a parameter with.
//!
//! A track sweeps 270 degrees, from half past seven round to half past four. The value
//! arc runs along it from the bottom of the scale, or from twelve o'clock where the
//! parameter is centred, to a dot on the rim where the control stands. Its value is
//! written in the middle, on the dial's cap. The whole room the control is given can
//! be pointed at.

use crate::display::{Color, Corners, Quad, Stroke as Line};
use crate::label::{set, Set};
use crate::leaf::Shown;
use crate::metrics::{Length, Metrics, Stroke};
use crate::paint::Pen;
use cadence_view::hit::{ControlHit, Rect, Target};
use cadence_view::input::Point;
use cadence_view::layout::{Align, Axis, Extent, TextSize};
use cadence_view::leaf::ControlView;
use std::f32::consts::PI;

/// Where the track starts, clockwise from twelve o'clock: half past seven.
const FLOOR: f32 = -0.75 * PI;
/// How far round the track sweeps: 270 degrees.
const SWEEP: f32 = 1.5 * PI;

/// A dial's geometry in the room it is given.
struct Dial {
    centre: Point,
    /// The radius the track is drawn along.
    ring: f32,
}

impl Dial {
    /// The angle, clockwise from twelve o'clock, of a place along the dial.
    fn angle(normalized: f32) -> f32 {
        FLOOR + SWEEP * normalized
    }

    /// The point on the ring at an angle.
    fn at(&self, angle: f32) -> Point {
        Point {
            x: self.centre.x + self.ring * angle.sin(),
            y: self.centre.y - self.ring * angle.cos(),
        }
    }

    /// The ring from one angle to another, in pieces no longer than `chord`.
    fn arc(&self, from: f32, to: f32, chord: f32) -> Vec<Point> {
        let length = (to - from).abs() * self.ring;
        let pieces = (length / chord).ceil().max(1.0) as usize;
        let at = |piece: usize| from + (to - from) * piece as f32 / pieces as f32;
        (0..=pieces).map(|piece| self.at(at(piece))).collect()
    }
}

impl Shown for ControlView {
    fn content(&self, _axis: Axis, metrics: &Metrics) -> f32 {
        metrics.length(Extent::Dial)
    }

    fn pointed(&self) -> bool {
        true
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        let theme = pen.theme;
        let thickness = pen.length(Length::DialArc);
        let outer = pen.length(Length::DialRing).min(rect.w.min(rect.h) / 2.0);
        let dial = Dial {
            centre: Point {
                x: rect.x + rect.w / 2.0,
                y: rect.y + rect.h / 2.0,
            },
            ring: (outer - thickness / 2.0).max(0.0),
        };
        let chord = pen.length(Length::Chord);
        let normalized = if self.normalized.is_finite() {
            self.normalized.clamp(0.0, 1.0)
        } else {
            0.0
        };

        // The cap, inside the track.
        let cap = (outer - thickness).max(0.0);
        let cap_rect = Rect {
            x: dial.centre.x - cap,
            y: dial.centre.y - cap,
            w: 2.0 * cap,
            h: 2.0 * cap,
        };
        pen.draw(Quad {
            corners: Corners::all(cap),
            ..Quad::solid(cap_rect, theme.surface.control)
        });

        let line = |points: Vec<Point>, color: Color, glow: f32| Line {
            points,
            width: thickness,
            color,
            under: None,
            glow,
        };
        let track = dial.arc(Dial::angle(0.0), Dial::angle(1.0), chord);
        pen.draw(line(track, theme.border.hairline, 0.0));

        let from = Dial::angle(if self.bipolar { 0.5 } else { 0.0 });
        let to = Dial::angle(normalized);
        let glow = if self.held { theme.glow.focus } else { 0.0 };
        if (to - from).abs() * dial.ring >= pen.length(Stroke::Hairline) {
            let value = dial.arc(from, to, chord);
            pen.draw(line(value, theme.accent.focus, glow));
        }

        let dot = pen.length(Length::Dot);
        let rim = dial.at(to);
        let dot_rect = Rect {
            x: rim.x - dot,
            y: rim.y - dot,
            w: 2.0 * dot,
            h: 2.0 * dot,
        };
        pen.draw(Quad {
            corners: Corners::all(dot),
            glow,
            ..Quad::solid(dot_rect, theme.ink.primary)
        });

        let how = Set::of(TextSize::Micro, theme.ink.secondary).align(Align::Centre);
        set(pen, &self.text, cap_rect, how);

        let hit = ControlHit {
            address: self.address,
            normalized: self.normalized,
            travel_points: pen.length(Length::DialTravel),
        };
        pen.hit(rect, |tile| Target::Control(tile, hit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4
    }

    #[test]
    fn the_track_runs_from_half_past_seven_round_through_twelve_to_half_past_four() {
        let dial = Dial {
            centre: Point { x: 0.0, y: 0.0 },
            ring: 10.0,
        };
        let half = 10.0 * std::f32::consts::FRAC_1_SQRT_2;
        let floor = dial.at(Dial::angle(0.0));
        let top = dial.at(Dial::angle(0.5));
        let end = dial.at(Dial::angle(1.0));
        assert!(near(floor, Point { x: -half, y: half }), "{floor:?}");
        assert!(near(top, Point { x: 0.0, y: -10.0 }), "{top:?}");
        assert!(near(end, Point { x: half, y: half }), "{end:?}");
    }

    #[test]
    fn an_arc_is_drawn_in_pieces_no_longer_than_a_chord() {
        let dial = Dial {
            centre: Point { x: 0.0, y: 0.0 },
            ring: 10.0,
        };
        let points = dial.arc(Dial::angle(0.0), Dial::angle(1.0), 2.0);
        let pieces = points.windows(2).map(|pair| {
            let (dx, dy) = (pair[1].x - pair[0].x, pair[1].y - pair[0].y);
            (dx * dx + dy * dy).sqrt()
        });
        assert_eq!(points.len(), 25);
        assert!(pieces.into_iter().all(|piece| piece <= 2.0));
    }
}

#[cfg(test)]
mod painted {
    use crate::compose;
    use crate::display::Layer;
    use crate::metrics::Length;
    use crate::testing::{frame, metrics, texts, SCREEN};
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_view::hit::{ControlHit, Rect, Target};
    use cadence_view::input::Point;
    use cadence_view::layout::{control, place, Align};
    use cadence_view::leaf::ControlView;

    const TEMPO: Address = Address::Song(ConductorParam::Tempo);

    fn dial(normalized: f32) -> ControlView {
        ControlView {
            address: TEMPO,
            normalized,
            text: "120".to_owned(),
            bipolar: false,
            held: false,
        }
    }

    #[test]
    fn a_dial_is_pointed_at_over_its_room_and_turned_over_the_tables_travel() {
        let root = place(Align::Centre, Align::Centre, control(dial(0.25)));
        let scene = compose(&frame(root, 1.5), SCREEN);
        let entry = scene.hits.at(Point { x: 400.0, y: 300.0 }).copied();
        let hit = ControlHit {
            address: TEMPO,
            normalized: 0.25,
            travel_points: 240.0,
        };
        assert_eq!(metrics(1.5).length(Length::DialTravel), 240.0);
        let shape = Rect {
            x: 373.0,
            y: 273.0,
            w: 54.0,
            h: 54.0,
        };
        assert_eq!(entry.map(|entry| entry.shape), Some(shape));
        assert_eq!(
            entry.map(|entry| entry.target),
            Some(Target::Control(None, hit))
        );
    }

    #[test]
    fn a_dials_value_is_written_across_the_middle_of_its_cap() {
        let root = place(Align::Centre, Align::Centre, control(dial(0.5)));
        let scene = compose(&frame(root, 1.0), SCREEN);
        let texts = texts(&scene, Layer::Base);
        let [value] = texts.as_slice() else {
            panic!("{texts:?}");
        };
        let size = metrics(1.0).length(cadence_view::layout::TextSize::Micro);
        let width = metrics(1.0).font(false).width("120", size);
        assert_eq!(value.text, "120");
        assert!((value.at.x + width / 2.0 - 400.0).abs() < 1e-3);
    }
}
