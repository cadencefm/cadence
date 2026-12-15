//! A level meter: a track, and the level filling it from the floor of its scale.
//!
//! Upright when it is taller than it is wide, lying along otherwise. Past the top of
//! its scale its far end shows the level is over.

use crate::display::{Corners, Fill, Quad};
use crate::leaf::Shown;
use crate::metrics::{Length, Metrics, Radius};
use crate::paint::Pen;
use cadence_view::hit::Rect;
use cadence_view::layout::{Axis, Extent};
use cadence_view::leaf::Meter;

impl Shown for Meter {
    fn content(&self, _axis: Axis, metrics: &Metrics) -> f32 {
        metrics.length(Extent::Meter)
    }

    fn pointed(&self) -> bool {
        false
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        let colours = pen.theme.meter;
        let radius = pen.length(Radius::Badge).min(rect.w.min(rect.h) / 2.0);
        pen.draw(Quad {
            corners: Corners::all(radius),
            ..Quad::solid(rect, colours.track)
        });
        let level = if self.level.is_finite() {
            self.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let upright = rect.h >= rect.w;
        let filled = if upright {
            let h = rect.h * level;
            Rect {
                y: rect.y + rect.h - h,
                h,
                ..rect
            }
        } else {
            Rect {
                w: rect.w * level,
                ..rect
            }
        };
        let scale = Quad {
            fill: if upright {
                Fill::Down {
                    top: colours.top,
                    bottom: colours.floor,
                }
            } else {
                Fill::Across {
                    left: colours.floor,
                    right: colours.top,
                }
            },
            corners: Corners::all(radius),
            ..Quad::solid(rect, colours.floor)
        };
        pen.clipped(filled, |pen| pen.draw(scale));
        if self.level > 1.0 {
            let cap = pen.length(Length::Over).min(rect.w.max(rect.h));
            let over = if upright {
                Rect { h: cap, ..rect }
            } else {
                Rect {
                    x: rect.x + rect.w - cap,
                    w: cap,
                    ..rect
                }
            };
            pen.draw(Quad {
                corners: Corners::all(radius),
                ..Quad::solid(over, colours.over)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::compose;
    use crate::display::{Fill, Layer};
    use crate::testing::{frame, quads, SCREEN};
    use crate::theme::Theme;
    use cadence_view::hit::Rect;
    use cadence_view::layout::{cell, column, grid, meter, row, Extent, Size, Space};

    fn painted(level: f32) -> Vec<(crate::display::Quad, Rect)> {
        let root = row(Space::None, vec![meter(level)]);
        let scene = compose(&frame(root, 1.0), SCREEN);
        quads(&scene, Layer::Base).into_iter().skip(1).collect()
    }

    #[test]
    fn an_upright_meter_fills_from_its_floor_as_far_as_its_level() {
        let quads = painted(0.25);
        let [(track, _), (scale, filled)] = quads.as_slice() else {
            panic!("{quads:?}");
        };
        let room = Rect {
            x: 0.0,
            y: 0.0,
            w: 8.0,
            h: 600.0,
        };
        assert_eq!(
            (track.rect, track.fill),
            (room, Fill::Solid(Theme::CADENCE_DARK.meter.track))
        );
        let level = Rect {
            y: 450.0,
            h: 150.0,
            ..room
        };
        assert_eq!(*filled, level);
        assert_eq!(
            scale.fill,
            Fill::Down {
                top: Theme::CADENCE_DARK.meter.top,
                bottom: Theme::CADENCE_DARK.meter.floor
            }
        );
    }

    #[test]
    fn a_level_past_the_top_shows_at_the_far_end_and_one_not_a_number_shows_nothing() {
        let over = painted(1.5);
        let cap = over.last().map(|(quad, _)| (quad.rect.y, quad.fill));
        assert_eq!(
            cap,
            Some((0.0, Fill::Solid(Theme::CADENCE_DARK.meter.over)))
        );
        let none = painted(f32::NAN);
        assert_eq!(none[1].1.h, 0.0);
        assert_eq!(none.len(), 2);
    }

    #[test]
    fn a_meter_at_its_top_is_not_over() {
        assert_eq!(painted(1.0).len(), 2);
    }

    #[test]
    fn a_meter_lying_along_fills_from_its_near_end_and_a_square_one_stands() {
        let lying = column(Space::None, vec![meter(0.25)]);
        let scene = compose(&frame(lying, 1.0), SCREEN);
        let drawn = quads(&scene, Layer::Base).into_iter().nth(2);
        let near = Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 8.0,
        };
        assert_eq!(
            drawn.map(|(quad, clip)| (quad.fill, clip)),
            Some((
                Fill::Across {
                    left: Theme::CADENCE_DARK.meter.floor,
                    right: Theme::CADENCE_DARK.meter.top,
                },
                near
            ))
        );

        let tracks = vec![Size::Fixed(Extent::Meter)];
        let square = grid(
            tracks.clone(),
            tracks,
            Space::None,
            vec![cell(0, 0, meter(0.25))],
        );
        let scene = compose(&frame(square, 1.0), SCREEN);
        let filled = quads(&scene, Layer::Base)
            .into_iter()
            .nth(2)
            .map(|(_, clip)| clip);
        let floor = Rect {
            x: 0.0,
            y: 6.0,
            w: 8.0,
            h: 2.0,
        };
        assert_eq!(filled, Some(floor));
    }
}
