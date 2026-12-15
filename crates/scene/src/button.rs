//! A pill pressed to act at once, lit while what it does is happening.

use crate::display::{Border, Corners, Quad};
use crate::label::{set, Set};
use crate::leaf::Shown;
use crate::metrics::{Metrics, Stroke};
use crate::paint::Pen;
use cadence_view::hit::{Rect, Target};
use cadence_view::layout::{Align, Axis, Extent, Space};
use cadence_view::leaf::Button;

impl Shown for Button {
    fn content(&self, axis: Axis, metrics: &Metrics) -> f32 {
        match axis {
            Axis::Across => {
                let size = metrics.length(self.size);
                let text = metrics.font(true).width(&self.text, size);
                text + 2.0 * metrics.length(Space::Md)
            }
            Axis::Down => metrics.length(Extent::Row),
        }
    }

    fn pointed(&self) -> bool {
        true
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        let theme = pen.theme;
        let height = pen.length(Extent::Row).min(rect.h);
        let pill = Rect {
            y: rect.y + (rect.h - height) / 2.0,
            h: height,
            ..rect
        };
        let (fill, ink, border) = if self.on {
            (theme.accent.focus, theme.ink.inverted, None)
        } else {
            let border = Border {
                color: theme.border.hairline,
                width: pen.length(Stroke::Hairline),
            };
            (theme.surface.control, theme.ink.primary, Some(border))
        };
        pen.draw(Quad {
            corners: Corners::all(pill.h / 2.0),
            border,
            ..Quad::solid(pill, fill)
        });
        let how = Set::of(self.size, ink).strong().align(Align::Centre);
        set(pen, &self.text, pill, how);
        let press = self.press;
        pen.hit(pill, |_| Target::Chrome(press));
    }
}

#[cfg(test)]
mod tests {
    use crate::compose;
    use crate::display::{Fill, Layer};
    use crate::testing::{frame, quads, SCREEN};
    use crate::theme::Theme;
    use cadence_view::hit::Rect;
    use cadence_view::hit::{ChromeHit, Target};
    use cadence_view::input::Point;
    use cadence_view::layout::{button, place, row, Align, Space, TextSize};
    use cadence_view::leaf::Button;

    fn play(on: bool) -> Button {
        Button {
            text: "Play".to_owned(),
            size: TextSize::Body,
            press: ChromeHit::Play,
            on,
        }
    }

    #[test]
    fn a_button_is_a_pill_that_presses_what_it_names_and_is_lit_while_on() {
        for (on, fill) in [
            (false, Theme::CADENCE_DARK.surface.control),
            (true, Theme::CADENCE_DARK.accent.focus),
        ] {
            let root = place(Align::Centre, Align::Centre, button(play(on)));
            let scene = compose(&frame(root, 1.0), SCREEN);
            let pill = quads(&scene, Layer::Base)[1].0;
            let pill_round = pill.corners.top_left * 2.0;
            assert_eq!((pill_round, pill.fill), (pill.rect.h, Fill::Solid(fill)));
            let target = scene
                .hits
                .at(Point { x: 400.0, y: 300.0 })
                .map(|entry| entry.target);
            assert_eq!(target, Some(Target::Chrome(ChromeHit::Play)));
        }
    }

    #[test]
    fn a_button_is_a_row_high_down_the_middle_of_a_taller_room_and_lit_without_a_rim() {
        for on in [false, true] {
            let root = row(Space::None, vec![button(play(on))]);
            let scene = compose(&frame(root, 1.0), SCREEN);
            let pill = quads(&scene, Layer::Base)[1].0;
            assert_eq!((pill.rect.y, pill.rect.h), (290.0, 20.0));
            assert_eq!(pill.border.is_none(), on);
            let pressed = scene
                .hits
                .at(Point { x: 10.0, y: 300.0 })
                .map(|entry| entry.shape);
            assert_eq!(
                pressed.map(|shape: Rect| (shape.y, shape.h)),
                Some((290.0, 20.0))
            );
        }
    }
}
