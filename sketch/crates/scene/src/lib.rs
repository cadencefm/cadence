//! A frame laid out: what to paint and what can be pointed at. The layout
//! engine, theme, text and the painter for each kind of leaf live here. It
//! needs no GPU and cannot name the session or the workspace.

pub mod layout;

use cadence_view::frame::{Frame, Measured};
use cadence_view::hit::{ControlHit, Entry, HitMap, Rect, Target};
use cadence_view::layout::Content;

use layout::{arrange, Metrics, Placed};

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

#[derive(Default)]
pub struct DisplayList {
    shapes: usize,
}

pub struct Scene {
    pub display: DisplayList,
    pub hits: HitMap,
    pub measured: Measured,
}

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

/// Stands for the painters: each kind of leaf is drawn in the rectangle it
/// was given, and says what a pointer there would be touching.
fn paint(item: &Placed<'_>, scene: &mut Scene) {
    scene.display.shapes += 1;
    if let (Content::Control(view), Some(tile)) = (&item.node.content, item.tile) {
        scene.hits.push(Entry {
            shape: item.rect,
            target: Target::Control(
                tile,
                ControlHit {
                    param: view.param,
                    normalized: view.normalized,
                    travel_points: item.rect.h,
                },
            ),
        });
    }
}
