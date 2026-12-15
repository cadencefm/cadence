//! A frame laid out: what to paint and what can be pointed at.
//!
//! The layout engine, the one table of lengths, the theme, text and the painter for
//! each kind of leaf live here. A scene is made from a frame and a viewport and from
//! nothing else, so it needs no graphics device and cannot name a session or a
//! workspace. What a press or a drag means is for the lens that drew the shape to say.

pub mod display;
pub mod layout;
pub mod metrics;
pub mod text;
pub mod theme;

use cadence_view::frame::{Frame, Measured};
use cadence_view::hit::{ControlHit, Entry, HitMap, Rect, Target};
use cadence_view::layout::Content;
pub use display::DisplayList;
use display::{Color, Quad};
use layout::{arrange, Placed};
use metrics::Metrics;
use text::Family;

/// The room there is to draw in, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    /// The whole of it as a rectangle, from its top left corner.
    pub const fn rect(self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.height,
        }
    }
}

/// One drawn frame as pixels: rows from the top, four bytes to a pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Scene {
    pub display: DisplayList,
    pub hits: HitMap,
    pub measured: Measured,
}

/// Lays a frame out in a viewport.
pub fn compose(frame: &Frame, viewport: Viewport) -> Scene {
    let metrics = Metrics::new(frame.appearance.ui_scale, Family::default());
    let screen = viewport.rect();
    let mut placed = Vec::new();
    arrange(&frame.root, screen, None, &metrics, &mut placed);
    for overlay in &frame.overlays {
        arrange(overlay, screen, None, &metrics, &mut placed);
    }
    let mut scene = Scene {
        display: DisplayList::new(viewport),
        hits: HitMap::default(),
        measured: Measured::default(),
    };
    for item in &placed {
        paint(item, &mut scene);
    }
    scene
}

/// Draws one node in the rectangle it was given, and says what a pointer there would
/// be touching.
fn paint(item: &Placed<'_>, scene: &mut Scene) {
    match (&item.node.content, item.tile) {
        (Content::Control(view), Some(tile)) => {
            // The control's own painter is not built: a control is the room it was
            // given, so that what is pointed at is what is seen.
            scene
                .display
                .draw(Quad::solid(item.rect, Color::rgb(128, 128, 128)));
            let hit = ControlHit {
                address: view.address,
                normalized: view.normalized,
                travel_points: item.rect.h,
            };
            scene.hits.push(Entry {
                shape: item.rect,
                target: Target::Control(tile, hit),
            });
        }
        (Content::Control(_), None) => todo!("a control drawn outside any tile"),
        (Content::Row(_) | Content::Column(_) | Content::Tile(..), _) => {}
        (Content::Label(_), _) => todo!("the label painter and text"),
        (Content::Meter { .. }, _) => todo!("the meter painter"),
        (Content::Score(_), _) => todo!("the score painter and its hits"),
    }
}
