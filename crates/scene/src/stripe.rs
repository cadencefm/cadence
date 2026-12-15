//! A band of a lane's colour, telling one lane from another.

use crate::display::Quad;
use crate::leaf::Shown;
use crate::metrics::Metrics;
use crate::paint::Pen;
use cadence_view::hit::Rect;
use cadence_view::layout::{Axis, Extent};
use cadence_view::leaf::Hue;

impl Shown for Hue {
    fn content(&self, _axis: Axis, metrics: &Metrics) -> f32 {
        metrics.length(Extent::Stripe)
    }

    fn pointed(&self) -> bool {
        false
    }

    fn paint(&self, pen: &mut Pen<'_>, rect: Rect) {
        pen.draw(Quad::solid(rect, pen.theme.lane(self.0)));
    }
}
