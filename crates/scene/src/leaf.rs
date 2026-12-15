//! Each kind of leaf, in one place: how large what it shows is, and whether a pointer
//! can touch it.

use crate::metrics::Metrics;
use cadence_view::frame::ScoreCanvas;
use cadence_view::layout::{Axis, Extent, Leaf};
use cadence_view::leaf::{ControlView, Label, Meter};

/// What the layout asks of a leaf.
pub(crate) trait Shown {
    /// How large what it shows is along `axis`.
    fn content(&self, axis: Axis, metrics: &Metrics) -> f32;

    /// Whether it can be pointed at, and so is never laid out smaller than a pointer's
    /// target.
    fn pointed(&self) -> bool;
}

/// What each kind of leaf is. A new kind is a variant of [`Leaf`] and an arm here.
pub(crate) fn shown(leaf: &Leaf) -> &dyn Shown {
    match leaf {
        Leaf::Blank => &Nothing,
        Leaf::Label(label) => label,
        Leaf::Control(view) => view,
        Leaf::Meter(meter) => meter,
        Leaf::Score(canvas) => canvas,
    }
}

struct Nothing;

impl Shown for Nothing {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        false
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
}

impl Shown for ControlView {
    fn content(&self, _axis: Axis, metrics: &Metrics) -> f32 {
        metrics.length(Extent::Dial)
    }

    fn pointed(&self) -> bool {
        true
    }
}

impl Shown for Meter {
    fn content(&self, _axis: Axis, metrics: &Metrics) -> f32 {
        metrics.length(Extent::Meter)
    }

    fn pointed(&self) -> bool {
        false
    }
}

impl Shown for ScoreCanvas {
    fn content(&self, _axis: Axis, _metrics: &Metrics) -> f32 {
        0.0
    }

    fn pointed(&self) -> bool {
        true
    }
}
