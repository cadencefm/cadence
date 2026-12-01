//! Workspace and adaptive Leaf Drawer GPU canvases.

pub mod cluster;
pub mod console_strip;
pub mod curve;
pub mod piano_roll;
pub mod ribbon;
pub mod waveform;

use crate::display::{DisplayList, Rect};
use crate::theme::Theme;
use cadence_app::view::LeafDrawerView;

/// Preferred docked height for each [`LeafDrawerView`] variant inside `avail_body_h`.
pub fn preferred_drawer_height(drawer: &LeafDrawerView, avail_body_h: f32) -> f32 {
    let ideal: f32 = match drawer {
        LeafDrawerView::ConsoleStrip(_) => 218.0,
        LeafDrawerView::EnsembleStave(_) => 252.0,
        LeafDrawerView::Curve(_) => 296.0,
        LeafDrawerView::Waveform(_) => 296.0,
        LeafDrawerView::PianoRoll(_) => 340.0,
    };
    ideal.clamp(
        160.0_f32.min(avail_body_h * 0.45),
        (avail_body_h * 0.48).max(160.0),
    )
}

/// Render the active [`LeafDrawerView`] and return the screen-space `[x, y]` focal anchor
/// for `e` Sculpt radials opened from inside the drawer.
pub fn draw_leaf_drawer(
    dl: &mut DisplayList,
    rect: Rect,
    drawer: &LeafDrawerView,
    has_focus: bool,
    theme: &Theme,
) -> [f32; 2] {
    match drawer {
        LeafDrawerView::PianoRoll(pr) => {
            piano_roll::draw_piano_roll_drawer(dl, rect, pr, has_focus, theme)
        }
        LeafDrawerView::EnsembleStave(es) => {
            piano_roll::draw_ensemble_stave_drawer(dl, rect, es, has_focus, theme)
        }
        LeafDrawerView::Curve(cv) => curve::draw_curve_drawer(dl, rect, cv, has_focus, theme),
        LeafDrawerView::Waveform(wv) => {
            waveform::draw_waveform_drawer(dl, rect, wv, has_focus, theme)
        }
        LeafDrawerView::ConsoleStrip(cs) => {
            console_strip::draw_console_strip_drawer(dl, rect, cs, has_focus, theme)
        }
    }
}
