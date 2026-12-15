//! Each kind of leaf, in one place: how large what it shows is, whether a pointer can
//! touch it, and its painter.

use crate::metrics::Metrics;
use crate::paint::Pen;
use cadence_view::hit::Rect;
use cadence_view::layout::{Axis, Leaf};

/// A kind of leaf, to the layout and to the painter.
pub(crate) trait Shown {
    /// How large what it shows is along `axis`.
    fn content(&self, axis: Axis, metrics: &Metrics) -> f32;

    /// Whether it can be pointed at, and so is never given less than a pointer's
    /// target along its container's axis, nor pointed at over less each way.
    fn pointed(&self) -> bool;

    /// Draws it in `rect`, and says what a pointer there touches.
    fn paint(&self, pen: &mut Pen<'_>, rect: Rect);
}

/// What each kind of leaf is. A new kind is a variant of [`Leaf`] and an arm here.
pub(crate) fn shown(leaf: &Leaf) -> &dyn Shown {
    match leaf {
        Leaf::Blank => &Nothing,
        Leaf::Label(label) => label,
        Leaf::Stripe(hue) => hue,
        Leaf::Button(button) => button,
        Leaf::Control(view) => view,
        Leaf::Meter(meter) => meter,
        Leaf::Ruler(ruler) => ruler,
        Leaf::Timeline(timeline) => timeline,
        Leaf::Lane(lane) => lane,
    }
}

/// Room with nothing in it.
struct Nothing;

impl Shown for Nothing {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        false
    }

    fn paint(&self, _pen: &mut Pen<'_>, _rect: Rect) {}
}
