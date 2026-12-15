//! A frame laid out: what to paint and what can be pointed at.
//!
//! The layout engine, the one table of lengths, the theme, text and the painter for
//! each kind of leaf live here. A scene is made from a frame and a viewport and from
//! nothing else, so it needs no graphics device and cannot name a session or a
//! workspace. What a press or a drag means is for the lens that drew the shape to say.

mod button;
mod control;
pub mod display;
mod label;
pub mod layout;
mod leaf;
mod meter;
pub mod metrics;
mod paint;
mod score;
mod stripe;
pub mod text;
pub mod theme;

use cadence_view::frame::{Frame, Scrolled};
use cadence_view::hit::{HitMap, Rect};
pub use display::DisplayList;
use display::{Bloom, Layer, Quad};
use layout::arrange;
use metrics::{Length, Metrics};
use paint::{Hits, Studio};
use text::Family;
use theme::Theme;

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
    /// What each scroll found room for.
    pub scrolled: Vec<Scrolled>,
}

/// Lays a frame out in a viewport and paints it: the tiles on the base layer, then
/// each overlay over everything, dimming what is beneath where it dims.
pub fn compose(frame: &Frame, viewport: Viewport) -> Scene {
    let family = Family::default();
    let metrics = Metrics::new(frame.appearance.ui_scale, family);
    let theme = Theme::named(frame.appearance.theme);
    let studio = Studio {
        theme,
        metrics: &metrics,
        focused: frame.focused,
    };
    let screen = viewport.rect();
    let bloom = Bloom {
        reach: metrics.length(Length::Bloom),
    };
    let mut display = DisplayList::new(viewport, family, bloom);
    let mut hits = Hits::default();
    display.draw(Quad::solid(screen, theme.surface.recessed));
    let laid = arrange(&frame.root, screen, Layer::Base, &metrics);
    paint::paint(&laid.placed, &mut display, &mut hits, &studio);
    let mut scrolled: Vec<Scrolled> = laid.scrolled().collect();
    for overlay in &frame.overlays {
        if overlay.dims {
            let scrim = Quad::solid(screen, theme.surface.scrim);
            display.on(Layer::Overlay, |display| display.draw(scrim));
            hits.cover();
        }
        let laid = arrange(&overlay.root, screen, Layer::Overlay, &metrics);
        paint::paint(&laid.placed, &mut display, &mut hits, &studio);
        scrolled.extend(laid.scrolled());
    }
    Scene {
        display,
        hits: hits.into_map(),
        scrolled,
    }
}

/// What the painters' tests compose frames with.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::display::{Drawn, Shape, Text};
    use cadence_view::frame::{Appearance, ThemeName, TileId, UiScale};
    use cadence_view::layout::Node;

    pub const SCREEN: Viewport = Viewport {
        width: 800.0,
        height: 600.0,
    };

    /// A scale the design system allows.
    pub fn scale(figure: f32) -> UiScale {
        UiScale::new(figure).expect("a scale from 0.85 to 1.5")
    }

    /// A frame showing `root` alone, dark, at a scale.
    pub fn frame(root: Node, ui_scale: f32) -> Frame {
        Frame {
            appearance: Appearance {
                ui_scale: scale(ui_scale),
                theme: ThemeName::CadenceDark,
            },
            root,
            overlays: Vec::new(),
            focused: TileId::new(0),
        }
    }

    pub fn metrics(ui_scale: f32) -> Metrics {
        Metrics::new(scale(ui_scale), Family::default())
    }

    /// Every quad on a layer, with its clip.
    pub fn quads(scene: &Scene, layer: Layer) -> Vec<(Quad, Rect)> {
        let drawn = scene.display.layer(layer).iter();
        let quads = drawn.filter_map(|Drawn { shape, clip }| match shape {
            Shape::Quad(quad) => Some((*quad, *clip)),
            Shape::Stroke(_) | Shape::Text(_) => None,
        });
        quads.collect()
    }

    /// Every line of text on a layer.
    pub fn texts(scene: &Scene, layer: Layer) -> Vec<Text> {
        let drawn = scene.display.layer(layer).iter();
        let texts = drawn.filter_map(|drawn| match &drawn.shape {
            Shape::Text(text) => Some(text.clone()),
            Shape::Quad(_) | Shape::Stroke(_) => None,
        });
        texts.collect()
    }
}
