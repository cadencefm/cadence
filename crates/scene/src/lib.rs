//! A frame laid out: what to paint and what can be pointed at.
//!
//! The layout engine, the one table of lengths, the theme, text and the painter for
//! each kind of leaf live here. A scene is made from a frame and a viewport and from
//! nothing else, so it needs no graphics device and cannot name a session or a
//! workspace. What a press or a drag means is for the lens that drew the shape to say.

pub mod layout;

use cadence_view::frame::{Frame, Measured};
use cadence_view::hit::{ControlHit, Entry, HitMap, Rect, Target};
use cadence_view::layout::Content;
use layout::{arrange, Metrics, Placed};

/// The room there is to draw in, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

/// Everything to paint, in painter's order.
#[derive(Default)]
pub struct DisplayList {
    shapes: usize,
}

impl DisplayList {
    pub fn len(&self) -> usize {
        self.shapes
    }

    pub fn is_empty(&self) -> bool {
        self.shapes == 0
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
    let metrics = Metrics {
        scale: frame.appearance.ui_scale,
    };
    let screen = Rect {
        x: 0.0,
        y: 0.0,
        w: viewport.width,
        h: viewport.height,
    };
    let mut placed = Vec::new();
    arrange(&frame.root, screen, None, &metrics, &mut placed);
    for overlay in &frame.overlays {
        arrange(overlay, screen, None, &metrics, &mut placed);
    }
    let mut scene = Scene {
        display: DisplayList::default(),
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
            scene.display.shapes += 1;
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
