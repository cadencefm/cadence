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
        if self.bipolar {
            centre_tick(pen, &dial, outer, rect);
        }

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
            normalized,
            travel_points: pen.length(Length::DialTravel),
        };
        let shown = Rect {
            x: dial.centre.x - outer,
            y: dial.centre.y - outer,
            w: 2.0 * outer,
            h: 2.0 * outer,
        };
        pen.hit(shown, |tile| Target::Control(tile, hit));
    }
}

/// The detent at the centre of a bipolar dial: a tick at twelve o'clock, outside the
/// ring, as long as the ring is thick where the dial's room leaves that much.
fn centre_tick(pen: &mut Pen<'_>, dial: &Dial, outer: f32, rect: Rect) {
    let reach = (rect.w.min(rect.h) / 2.0 - outer).min(pen.length(Length::DialArc));
    if reach <= 0.0 {
        return;
    }
    let rim = Point {
        x: dial.centre.x,
        y: dial.centre.y - outer,
    };
    let tick = Line {
        points: vec![
            rim,
            Point {
                y: rim.y - reach,
                ..rim
            },
        ],
        width: pen.length(Stroke::Hairline),
        color: pen.theme.ink.muted,
        under: None,
        glow: 0.0,
    };
    pen.draw(tick);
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
    use crate::display::{Layer, Shape, Stroke};
    use crate::metrics::Length;
    use crate::testing::{frame, metrics, texts, SCREEN};
    use crate::theme::Theme;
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
    fn a_dial_is_pointed_at_where_its_ring_shows_and_turned_over_the_tables_travel() {
        let root = place(Align::Centre, Align::Centre, control(dial(1.4)));
        let scene = compose(&frame(root, 1.5), SCREEN);
        let entry = scene.hits.at(Point { x: 400.0, y: 300.0 }).copied();
        let hit = ControlHit {
            address: TEMPO,
            normalized: 1.0,
            travel_points: 240.0,
        };
        assert_eq!(metrics(1.5).length(Length::DialTravel), 240.0);
        // The ring's radius is 15 points at 1, 22.5 at 1.5.
        let shape = Rect {
            x: 377.5,
            y: 277.5,
            w: 45.0,
            h: 45.0,
        };
        assert_eq!(entry.map(|entry| entry.shape), Some(shape));
        assert_eq!(
            entry.map(|entry| entry.target),
            Some(Target::Control(None, hit))
        );
    }

    /// The lines a dial is drawn with: its track, any tick, and its value.
    fn lines(view: ControlView) -> Vec<Stroke> {
        let root = place(Align::Centre, Align::Centre, control(view));
        let scene = compose(&frame(root, 1.0), SCREEN);
        let drawn = scene.display.layer(Layer::Base).iter();
        let lines = drawn.filter_map(|drawn| match &drawn.shape {
            Shape::Stroke(stroke) => Some(stroke.clone()),
            Shape::Quad(_) | Shape::Text(_) => None,
        });
        lines.collect()
    }

    fn near(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
    }

    #[test]
    fn a_bipolar_dial_reads_from_twelve_o_clock_where_a_tick_marks_its_centre() {
        let theme = Theme::CADENCE_DARK;
        // At 1, the cell is 36 points and the ring 15 round, drawn 3 thick.
        let top = Point {
            x: 400.0,
            y: 300.0 - 13.5,
        };
        let bipolar = lines(ControlView {
            bipolar: true,
            ..dial(0.8)
        });
        let [_, tick, value] = bipolar.as_slice() else {
            panic!("{bipolar:?}");
        };
        let rim = Point { x: 400.0, y: 285.0 };
        assert_eq!(tick.points, [rim, Point { y: 282.0, ..rim }]);
        assert_eq!(tick.color, theme.ink.muted);
        assert!(near(value.points[0], top), "{:?}", value.points[0]);
        let plain = lines(dial(0.8));
        let [_, value] = plain.as_slice() else {
            panic!("{plain:?}");
        };
        assert!(!near(value.points[0], top));
    }

    #[test]
    fn a_dial_shows_no_more_than_its_whole_range_and_glows_while_it_is_held() {
        let past = lines(dial(1.4));
        let whole = lines(dial(1.0));
        assert_eq!(
            past.last().map(|line| &line.points),
            whole.last().map(|line| &line.points)
        );
        assert_eq!(past.last().map(|line| line.glow), Some(0.0));
        let held = lines(ControlView {
            held: true,
            ..dial(0.5)
        });
        let glow = Theme::CADENCE_DARK.glow.focus;
        assert_eq!(held.last().map(|line| line.glow), Some(glow));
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
