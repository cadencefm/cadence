//! A line of text, and how every painter sets one.

use crate::display::{Color, Text};
use crate::leaf::Shown;
use crate::metrics::Metrics;
use crate::paint::Pen;
use crate::theme::Theme;
use cadence_view::hit::Rect;
use cadence_view::input::Point;
use cadence_view::layout::{Align, Axis, TextSize};
use cadence_view::leaf::{Ink, Label};

/// How a line of text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Set {
    pub size: TextSize,
    pub color: Color,
    pub strong: bool,
    pub align: Align,
}

impl Set {
    /// Body text in `color`, from the start of its room.
    pub fn of(size: TextSize, color: Color) -> Self {
        Self {
            size,
            color,
            strong: false,
            align: Align::Start,
        }
    }

    pub fn strong(self) -> Self {
        Self {
            strong: true,
            ..self
        }
    }

    pub fn align(self, align: Align) -> Self {
        Self { align, ..self }
    }
}

/// Sets `text` on one line in `rect`: centred down it, aligned across it, and cut
/// short with an ellipsis where it does not fit. Where the line is set is the left end
/// of its baseline, as the display list draws it.
pub(crate) fn set(pen: &mut Pen<'_>, text: &str, rect: Rect, set: Set) {
    let font = pen.metrics.font(set.strong);
    let size = pen.length(set.size);
    let fitted = font.fitted(text, size, rect.w);
    if fitted.is_empty() {
        return;
    }
    let width = font.width(&fitted, size);
    let x = match set.align {
        Align::Start => rect.x,
        Align::Centre => rect.x + (rect.w - width) / 2.0,
        Align::End => rect.x + rect.w - width,
    };
    let top = rect.y + (rect.h - font.line(size)) / 2.0;
    let text = Text {
        at: Point {
            x,
            y: top + font.baseline(size),
        },
        text: fitted.into_owned(),
        face: font.face(),
        size,
        color: set.color,
        turn: 0.0,
        glow: 0.0,
    };
    pen.draw(text);
}

/// The colour an ink is in a theme.
pub(crate) fn ink(theme: &Theme, ink: Ink) -> Color {
    match ink {
        Ink::Primary => theme.ink.primary,
        Ink::Secondary => theme.ink.secondary,
        Ink::Muted => theme.ink.muted,
    }
}

impl Shown for Label {
    fn content(&self, axis: Axis, metrics: &Metrics) -> f32 {
        let font = metrics.font(self.strong);
        let size = metrics.length(self.size);
        match axis {
            Axis::Across => font.width(&self.text, size),
            Axis::Down => font.line(size),
        }
    }

    fn pointed(&self) -> bool {
        false
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        let color = ink(pen.theme, self.ink);
        let mut how = Set::of(self.size, color).align(self.align);
        how.strong = self.strong;
        set(pen, &self.text, rect, how);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{Bloom, DisplayList, Layer, Shape};
    use crate::metrics::Length;
    use crate::paint::{Hits, Studio};
    use crate::text::Family;
    use crate::Viewport;
    use cadence_view::frame::TileId;
    use cadence_view::layout::text;

    fn painted(label: Label, room: Rect) -> Text {
        let metrics = crate::testing::metrics(1.0);
        let studio = Studio {
            theme: &Theme::CADENCE_DARK,
            metrics: &metrics,
            focused: TileId::new(0),
        };
        let node = text(label);
        let viewport = Viewport {
            width: 400.0,
            height: 100.0,
        };
        let laid = crate::layout::arrange(&node, room, Layer::Base, &metrics);
        let bloom = Bloom {
            reach: metrics.length(Length::Bloom),
        };
        let mut display = DisplayList::new(viewport, Family::default(), bloom);
        crate::paint::paint(&laid.placed, &mut display, &mut Hits::default(), &studio);
        match &display.layer(Layer::Base)[0].shape {
            Shape::Text(text) => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_line_is_set_on_its_baseline_centred_down_its_room() {
        let metrics = crate::testing::metrics(1.0);
        let font = metrics.font(false);
        let size = metrics.length(TextSize::Body);
        let room = Rect {
            x: 10.0,
            y: 20.0,
            w: 200.0,
            h: 40.0,
        };
        let text = painted(Label::new("Bass"), room);
        let top = 20.0 + (40.0 - font.line(size)) / 2.0;
        assert_eq!(
            text.at,
            Point {
                x: 10.0,
                y: top + font.baseline(size)
            }
        );
        assert_eq!(
            (text.size, text.color),
            (size, Theme::CADENCE_DARK.ink.primary)
        );
    }

    #[test]
    fn a_line_ends_at_the_end_of_its_room_when_aligned_there() {
        let metrics = crate::testing::metrics(1.0);
        let size = metrics.length(TextSize::Caption);
        let width = metrics.font(true).width("120", size);
        let room = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 20.0,
        };
        let label = Label::new("120")
            .size(TextSize::Caption)
            .strong()
            .align(Align::End);
        let text = painted(label, room);
        assert!((text.at.x - (100.0 - width)).abs() < 1e-4);
    }

    #[test]
    fn a_line_that_just_fits_is_whole_and_one_a_point_too_wide_is_cut() {
        let metrics = crate::testing::metrics(1.0);
        let size = metrics.length(TextSize::Body);
        let width = metrics.font(false).width("Bassline", size);
        let room = |w: f32| Rect {
            x: 0.0,
            y: 0.0,
            w,
            h: 20.0,
        };
        assert_eq!(
            painted(Label::new("Bassline"), room(width)).text,
            "Bassline"
        );
        let cut = painted(Label::new("Bassline"), room(width - 1.0)).text;
        assert!(
            cut.ends_with('\u{2026}') && cut.len() < "Bassline".len() + 3,
            "{cut}"
        );
    }

    #[test]
    fn a_line_too_long_for_its_room_is_cut_short_with_an_ellipsis() {
        let metrics = crate::testing::metrics(1.0);
        let size = metrics.length(TextSize::Body);
        let cell = metrics.font(false).width("0", size);
        let room = Rect {
            x: 0.0,
            y: 0.0,
            w: cell * 5.5,
            h: 20.0,
        };
        let text = painted(Label::new("Bassline"), room);
        assert_eq!(text.text, "Bass\u{2026}");
    }
}
