//! What a scene paints: shapes in points, in painter's order, in three layers.
//!
//! A display list is plain data. It says where each shape is, what colour it is and
//! how much it glows, and nothing of what the shape means or of the device that draws
//! it: lengths are points at the size the frame asked for, and whoever draws the list
//! multiplies by the pixels its surface gives a point.

use crate::text::{Face, Family};
use crate::Viewport;
pub use cadence_view::hit::Rect;
pub use cadence_view::input::Point;

/// A colour: red, green, blue and how much of what is beneath it covers, each from
/// nothing to one. The three are sRGB as a theme writes them, not multiplied by the
/// coverage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// Covers nothing.
    pub const CLEAR: Self = Self::rgba(0, 0, 0, 0);

    /// An opaque colour from the bytes a palette writes.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, u8::MAX)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        const fn unit(byte: u8) -> f32 {
            byte as f32 / u8::MAX as f32
        }
        Self {
            r: unit(r),
            g: unit(g),
            b: unit(b),
            a: unit(a),
        }
    }

    /// The same colour covering `share` of what it did.
    #[must_use]
    pub fn faded(self, share: f32) -> Self {
        Self {
            a: self.a * share,
            ..self
        }
    }
}

/// How far up a shape is painted. Each layer is painted whole over the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    /// The tiles and what surrounds them. What glows here blooms.
    Base,
    /// What floats over the tiles: a badge, a callout, a dragged thing. It blooms
    /// too, over the base and never under its text.
    Float,
    /// Sheets, radials and dialogs, over whatever dims the rest. Nothing blooms here.
    Overlay,
}

impl Layer {
    pub const ALL: [Self; 3] = [Self::Base, Self::Float, Self::Overlay];

    const fn index(self) -> usize {
        match self {
            Self::Base => 0,
            Self::Float => 1,
            Self::Overlay => 2,
        }
    }
}

/// A rectangle with rounded corners, filled, and bordered and hatched where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub rect: Rect,
    pub fill: Fill,
    pub corners: Corners,
    pub border: Option<Border>,
    /// The lines it is hatched with, where it is hatched. The fill shows only along
    /// them; the border shows whole.
    pub hatch: Option<Hatch>,
    /// How much it blooms: its light, times this, is blurred and added over the layer,
    /// brightening the shape itself as well as spreading around it. Nothing for a crisp
    /// shape.
    pub glow: f32,
}

impl Quad {
    /// A square-cornered rectangle of one colour.
    pub const fn solid(rect: Rect, color: Color) -> Self {
        Self {
            rect,
            fill: Fill::Solid(color),
            corners: Corners::NONE,
            border: None,
            hatch: None,
            glow: 0.0,
        }
    }
}

/// What a quad is filled with: one colour, or one running into another from edge to
/// edge, the two mixed as light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Solid(Color),
    /// From the top edge's colour to the bottom edge's.
    Down {
        top: Color,
        bottom: Color,
    },
    /// From the left edge's colour to the right edge's.
    Across {
        left: Color,
        right: Color,
    },
}

/// The radius of each corner of a quad. A corner is held to half the quad's shorter
/// side where it is drawn, so half the shorter side all round makes a pill or a
/// circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    /// Square at every corner.
    pub const NONE: Self = Self::all(0.0);

    /// Every corner rounded by `radius`.
    pub const fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// The two top corners rounded by `radius`, the others square.
    pub const fn top(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            ..Self::NONE
        }
    }

    /// The two bottom corners rounded by `radius`, the others square.
    pub const fn bottom(radius: f32) -> Self {
        Self {
            bottom_right: radius,
            bottom_left: radius,
            ..Self::NONE
        }
    }

    /// The two left corners rounded by `radius`, the others square.
    pub const fn left(radius: f32) -> Self {
        Self {
            top_left: radius,
            bottom_left: radius,
            ..Self::NONE
        }
    }

    /// The two right corners rounded by `radius`, the others square.
    pub const fn right(radius: f32) -> Self {
        Self {
            top_right: radius,
            bottom_right: radius,
            ..Self::NONE
        }
    }
}

/// Parallel lines a quad is hatched with, rising from left to right, one through its
/// top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hatch {
    /// The distance between one line and the next, across them.
    pub spacing: f32,
    /// How wide each line is. Lines as wide as their spacing or wider fill it whole.
    pub width: f32,
}

/// A line drawn inside a quad's edge, over its fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub color: Color,
    pub width: f32,
}

/// A line through points: a curve, a waveform, a cable, an arc. It covers every
/// point within half its width of the line, so its ends and its turns are round,
/// and one point is a dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub points: Vec<Point>,
    pub width: f32,
    pub color: Color,
    /// What fills the room between the line and a floor beneath it, painted before
    /// the line.
    pub under: Option<Under>,
    /// How much it blooms, the room beneath it with it, as a quad's glow.
    pub glow: f32,
}

/// The fill beneath a stroke, down (or up) to a height. Each stretch of the line
/// fills the room beneath its own run across, so where the line turns back on itself
/// the room under both runs is filled twice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub floor: f32,
    pub color: Color,
}

/// One line of text. Whoever lays it out has measured it, so it is neither wrapped
/// nor aligned here: it starts at the left end of its baseline.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub at: Point,
    pub text: String,
    pub face: Face,
    /// The height of an em, in points.
    pub size: f32,
    pub color: Color,
    /// How far the baseline is turned from level, in radians, clockwise on screen.
    pub turn: f32,
    /// How much it blooms, as a quad's glow.
    pub glow: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Quad(Quad),
    Stroke(Stroke),
    Text(Text),
}

impl From<Quad> for Shape {
    fn from(quad: Quad) -> Self {
        Self::Quad(quad)
    }
}

impl From<Stroke> for Shape {
    fn from(stroke: Stroke) -> Self {
        Self::Stroke(stroke)
    }
}

impl From<Text> for Shape {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

/// A shape and the rectangle nothing of it is painted outside. The light a glowing
/// shape blooms with is not paint, and spreads past it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub shape: Shape,
    pub clip: Rect,
}

/// How the light of glowing shapes blooms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// How far the light spreads: the standard deviation, in points, of the Gaussian
    /// it is blurred with along each axis. A reach of nothing leaves it where it was
    /// given.
    pub reach: f32,
}

/// Everything to paint: each layer's shapes in the order they are painted.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    viewport: Viewport,
    family: Family,
    bloom: Bloom,
    layers: [Vec<Drawn>; 3],
    layer: Layer,
    clip: Rect,
}

impl DisplayList {
    /// An empty list for a viewport, its text set in `family` and its glowing shapes
    /// blooming as `bloom` says, painting on the base layer and clipped to the
    /// viewport alone.
    pub fn new(viewport: Viewport, family: Family, bloom: Bloom) -> Self {
        Self {
            viewport,
            family,
            bloom,
            layers: Default::default(),
            layer: Layer::Base,
            clip: viewport.rect(),
        }
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// The family every line of text in the list is set in, each in its own face.
    pub fn family(&self) -> Family {
        self.family
    }

    /// How the light of the list's glowing shapes blooms.
    pub fn bloom(&self) -> Bloom {
        self.bloom
    }

    /// Paints a shape over what its layer already holds.
    pub fn draw(&mut self, shape: impl Into<Shape>) {
        self.layers[self.layer.index()].push(Drawn {
            shape: shape.into(),
            clip: self.clip,
        });
    }

    /// Paints with nothing showing outside `rect`, nor outside what already clips.
    /// A clip ends where its painting does, so one cannot be left open.
    pub fn clipped(&mut self, rect: Rect, paint: impl FnOnce(&mut Self)) {
        let outer = self.clip;
        self.clip = outer.meet(rect);
        paint(self);
        self.clip = outer;
    }

    /// Paints on another layer, clipped as the painting around it is.
    pub fn on(&mut self, layer: Layer, paint: impl FnOnce(&mut Self)) {
        let outer = self.layer;
        self.layer = layer;
        paint(self);
        self.layer = outer;
    }

    /// A layer's shapes, first painted first.
    pub fn layer(&self, layer: Layer) -> &[Drawn] {
        &self.layers[layer.index()]
    }

    /// How many shapes there are in every layer.
    pub fn len(&self) -> usize {
        self.layers.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.iter().all(Vec::is_empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Viewport = Viewport {
        width: 400.0,
        height: 300.0,
    };
    const BLOOM: Bloom = Bloom { reach: 2.0 };

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn dot(x: f32) -> Quad {
        Quad::solid(rect(x, 0.0, 1.0, 1.0), Color::rgb(255, 255, 255))
    }

    #[test]
    fn a_shape_is_clipped_to_every_clip_around_it_and_a_clip_ends_with_its_painting() {
        let mut list = DisplayList::new(ROOM, Family::IntelOne, BLOOM);
        list.draw(dot(0.0));
        list.clipped(rect(100.0, 50.0, 200.0, 200.0), |list| {
            list.draw(dot(1.0));
            list.clipped(rect(50.0, 100.0, 100.0, 400.0), |list| list.draw(dot(2.0)));
            list.draw(dot(3.0));
        });
        list.draw(dot(4.0));

        let clips: Vec<Rect> = list.layer(Layer::Base).iter().map(|d| d.clip).collect();
        let whole = rect(0.0, 0.0, 400.0, 300.0);
        let outer = rect(100.0, 50.0, 200.0, 200.0);
        let inner = rect(100.0, 100.0, 50.0, 150.0);
        assert_eq!(clips, [whole, outer, inner, outer, whole]);
    }

    #[test]
    fn clips_that_do_not_meet_leave_no_room() {
        let mut list = DisplayList::new(ROOM, Family::IntelOne, BLOOM);
        list.clipped(rect(0.0, 0.0, 10.0, 10.0), |list| {
            list.clipped(rect(20.0, 20.0, 10.0, 10.0), |list| list.draw(dot(0.0)));
        });
        let clip = list.layer(Layer::Base)[0].clip;
        assert_eq!((clip.w, clip.h), (0.0, 0.0));
    }

    #[test]
    fn each_layer_keeps_the_order_it_was_painted_in_and_painting_returns_to_the_layer_around() {
        let mut list = DisplayList::new(ROOM, Family::IntelOne, BLOOM);
        assert!(list.is_empty());
        list.draw(dot(0.0));
        list.on(Layer::Overlay, |list| {
            list.draw(dot(1.0));
            list.on(Layer::Float, |list| list.draw(dot(2.0)));
            list.draw(dot(3.0));
        });
        list.draw(dot(4.0));

        let xs = |layer| -> Vec<f32> {
            list.layer(layer)
                .iter()
                .map(|drawn| match &drawn.shape {
                    Shape::Quad(quad) => quad.rect.x,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(xs(Layer::Base), [0.0, 4.0]);
        assert_eq!(xs(Layer::Float), [2.0]);
        assert_eq!(xs(Layer::Overlay), [1.0, 3.0]);
        assert_eq!(list.len(), 5);
    }

    #[test]
    fn a_list_is_set_in_the_family_and_blooms_as_it_was_made_with() {
        let bloom = Bloom { reach: 3.5 };
        let list = DisplayList::new(ROOM, Family::JetBrains, bloom);
        assert_eq!((list.family(), list.bloom()), (Family::JetBrains, bloom));
    }

    #[test]
    fn a_pair_of_rounded_corners_lies_along_the_side_it_names() {
        let r = 4.0;
        let at = |corners: Corners| {
            [
                corners.top_left,
                corners.top_right,
                corners.bottom_right,
                corners.bottom_left,
            ]
        };
        assert_eq!(at(Corners::all(r)), [r, r, r, r]);
        assert_eq!(at(Corners::top(r)), [r, r, 0.0, 0.0]);
        assert_eq!(at(Corners::right(r)), [0.0, r, r, 0.0]);
        assert_eq!(at(Corners::bottom(r)), [0.0, 0.0, r, r]);
        assert_eq!(at(Corners::left(r)), [r, 0.0, 0.0, r]);
        assert_eq!(at(Corners::NONE), [0.0; 4]);
    }

    #[test]
    fn a_colour_is_written_as_a_palette_writes_it_and_fades_by_a_share() {
        let amber = Color::rgb(255, 128, 0);
        assert_eq!((amber.r, amber.b, amber.a), (1.0, 0.0, 1.0));
        assert!((amber.g - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(amber.faded(0.25).a, 0.25);
        assert_eq!(amber.faded(0.5).faded(0.5).a, 0.25);
        assert_eq!(Color::CLEAR.a, 0.0);
    }
}
