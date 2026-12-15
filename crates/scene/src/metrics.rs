//! The one table of lengths.
//!
//! Every length the screen is drawn with has a name here and one figure, at the size
//! the design system was drawn at. [`Metrics::length`] is the one place the frame's UI
//! scale is applied: a length is scaled with everything else, or it is a crisp line
//! that stays as it is at every scale. A lens names lengths through
//! [`cadence_view::layout`]; the names only a painter uses are the rest of [`Length`].

use crate::text::{Faces, Family, Font};
pub use cadence_view::frame::UiScale;
use cadence_view::layout::{Extent, Share, Space, TextSize};

/// A corner's radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radius {
    /// A tile.
    Panel,
    /// A card inside a tile, and a sheet.
    Card,
    /// A square keycap or a small badge.
    Badge,
    /// An item on a lane.
    Clip,
}

/// The width of a line that stays crisp at every scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// A border, a separator, a grid line.
    Hairline,
    /// The rim of what has focus or is selected.
    Focus,
    /// An accent bar along an edge, and the playhead.
    Accent,
}

/// Every length there is, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    Space(Space),
    Extent(Extent),
    Text(TextSize),
    Radius(Radius),
    Stroke(Stroke),
    /// The least a shape that can be pointed at is across, whatever it shows.
    Target,
    /// The radius of a dial's ring.
    DialRing,
    /// How thick a dial's ring is drawn.
    DialArc,
    /// The radius of the dot that marks where a dial stands.
    Dot,
    /// How far a pointer travels to turn a dial from one end to the other.
    DialTravel,
    /// The longest straight piece a curve is drawn with.
    Chord,
    /// The closest two lines of a timeline's grid are drawn.
    GridLeast,
    /// How far a beat's tick reaches up a ruler.
    Tick,
    /// How much of a meter's far end lights when its level is over the top.
    Over,
    /// The distance between the lines a hatched shape is drawn with.
    Hatch,
    /// The width of each line a hatched shape is drawn with.
    HatchLine,
    /// How far the light of a glowing shape spreads: the standard deviation of its
    /// blur.
    Bloom,
    /// How thick a scroll's thumb and its track are.
    Thumb,
    /// The shortest a scroll's thumb is, however little of the scroll it stands for.
    ThumbLeast,
    /// How far a wheel turns, with command held, to show half or twice as much of a
    /// timeline. A wheel's travel is the system's, so it is the same at every scale.
    ZoomTravel,
}

impl From<Space> for Length {
    fn from(space: Space) -> Self {
        Self::Space(space)
    }
}

impl From<Extent> for Length {
    fn from(extent: Extent) -> Self {
        Self::Extent(extent)
    }
}

impl From<TextSize> for Length {
    fn from(size: TextSize) -> Self {
        Self::Text(size)
    }
}

impl From<Radius> for Length {
    fn from(radius: Radius) -> Self {
        Self::Radius(radius)
    }
}

impl From<Stroke> for Length {
    fn from(stroke: Stroke) -> Self {
        Self::Stroke(stroke)
    }
}

/// A figure of the table, in points at a UI scale of one.
enum Figure {
    /// Drawn larger and smaller with the UI scale.
    Scaled(f32),
    /// The same at every scale, so it stays a sharp line.
    Crisp(f32),
}

/// The table itself.
const fn figure(length: Length) -> Figure {
    use Figure::{Crisp, Scaled};
    match length {
        Length::Space(space) => Scaled(match space {
            Space::None => 0.0,
            Space::Xs => 2.0,
            Space::Sm => 4.0,
            Space::Md => 8.0,
            Space::Lg => 12.0,
            Space::Tile => 6.0,
        }),
        Length::Extent(extent) => match extent {
            Extent::Row => Scaled(20.0),
            Extent::HeaderRow => Scaled(27.0),
            Extent::FooterRow => Scaled(24.0),
            Extent::TileHeader => Scaled(26.0),
            Extent::Ruler => Scaled(22.0),
            Extent::Lane => Scaled(36.0),
            Extent::RailLeast => Scaled(124.0),
            Extent::RailMost => Scaled(192.0),
            Extent::Stripe => Crisp(3.0),
            Extent::Dial => Scaled(36.0),
            Extent::Meter => Scaled(8.0),
            Extent::Strip => Scaled(64.0),
        },
        Length::Text(size) => Scaled(match size {
            TextSize::Title => 14.5,
            TextSize::Body => 12.5,
            TextSize::Small => 11.0,
            TextSize::Caption => 10.25,
            TextSize::Micro => 9.5,
            TextSize::Nano => 8.25,
        }),
        Length::Radius(radius) => Scaled(match radius {
            Radius::Panel | Radius::Card => 6.0,
            Radius::Badge => 3.0,
            Radius::Clip => 4.0,
        }),
        Length::Stroke(stroke) => Crisp(match stroke {
            Stroke::Hairline => 1.0,
            Stroke::Focus => 1.5,
            Stroke::Accent => 2.0,
        }),
        Length::Target => Scaled(20.0),
        Length::DialRing => Scaled(15.0),
        Length::DialArc => Scaled(3.0),
        Length::Dot => Scaled(2.0),
        Length::DialTravel => Scaled(160.0),
        Length::Chord => Crisp(2.0),
        Length::GridLeast => Scaled(6.0),
        Length::Tick => Scaled(6.0),
        Length::Over => Scaled(4.0),
        Length::Hatch => Scaled(6.0),
        Length::HatchLine => Crisp(1.0),
        Length::Bloom => Scaled(2.3),
        Length::Thumb => Scaled(4.0),
        Length::ThumbLeast => Scaled(24.0),
        Length::ZoomTravel => Crisp(120.0),
    }
}

/// The part of its container's room a share names.
const fn part(share: Share) -> f32 {
    match share {
        Share::Rail => 0.18,
    }
}

/// The design system's lengths at one UI scale, and the faces text is measured in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    scale: f32,
    faces: &'static Faces,
}

impl Metrics {
    /// The table at `scale`, with text set in `family`.
    pub fn new(scale: UiScale, family: Family) -> Self {
        Self {
            scale: scale.get(),
            faces: Faces::of(family),
        }
    }

    /// A length in points.
    pub fn length(&self, length: impl Into<Length>) -> f32 {
        match figure(length.into()) {
            Figure::Scaled(points) => points * self.scale,
            Figure::Crisp(points) => points,
        }
    }

    /// The part of its container's room a share names, from nothing to one.
    pub fn share(&self, share: Share) -> f32 {
        part(share)
    }

    /// The face a text is set in: the bold one where it is strong.
    pub fn font(&self, strong: bool) -> &Font {
        self.faces.font(strong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scale: f32) -> Metrics {
        crate::testing::metrics(scale)
    }

    #[test]
    fn a_length_is_its_figure_times_the_ui_scale() {
        assert_eq!(at(1.0).length(Space::Md), 8.0);
        assert_eq!(at(1.5).length(Space::Md), 12.0);
        assert_eq!(at(1.5).length(Extent::HeaderRow), 40.5);
        assert_eq!(at(0.85).length(TextSize::Body), 12.5 * 0.85);
        assert_eq!(at(1.5).length(Radius::Panel), 9.0);
        assert_eq!(at(1.5).length(Length::Target), 30.0);
    }

    #[test]
    fn tiles_lie_the_design_systems_gap_apart() {
        assert_eq!(at(1.0).length(Space::Tile), 6.0);
    }

    #[test]
    fn a_crisp_line_is_the_same_at_every_scale() {
        for scale in [0.85, 1.0, 1.5] {
            assert_eq!(at(scale).length(Stroke::Hairline), 1.0);
            assert_eq!(at(scale).length(Stroke::Accent), 2.0);
            assert_eq!(at(scale).length(Extent::Stripe), 3.0);
        }
    }

    #[test]
    fn the_header_is_two_rows_of_fifty_four_points_in_all() {
        assert_eq!(2.0 * at(1.0).length(Extent::HeaderRow), 54.0);
    }

    #[test]
    fn a_share_is_the_same_part_at_every_scale() {
        assert_eq!(at(1.0).share(Share::Rail), at(1.5).share(Share::Rail));
    }

    #[test]
    fn the_text_ramp_falls_from_title_to_nano() {
        let metrics = at(1.0);
        let ramp = [
            TextSize::Title,
            TextSize::Body,
            TextSize::Small,
            TextSize::Caption,
            TextSize::Micro,
            TextSize::Nano,
        ]
        .map(|size| metrics.length(size));
        assert!(ramp.windows(2).all(|pair| pair[0] > pair[1]), "{ramp:?}");
    }
}
