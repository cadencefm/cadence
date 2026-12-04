//! Workspace, Starfield, Floating Arrangement Ribbon, Corner Moons, Option A Lenses,
//! and adaptive Leaf Drawer GPU canvases.

pub mod arrangement_ribbon;
pub mod cluster;
pub mod console_strip;
pub mod corner_moons;
pub mod curve;
pub mod dsp_plots;
pub mod lenses;
pub mod macro_strip;
pub mod piano_roll;
pub mod ribbon;
pub mod split_strip;
pub mod starfield;
pub mod waveform;

use crate::display::{DisplayList, Rect};
use crate::theme::Theme;
use cadence_app::view::LeafDrawerView;

/// Preferred docked height for each [`LeafDrawerView`] variant inside `avail_body_h`.
pub fn preferred_drawer_height(drawer: &LeafDrawerView, avail_body_h: f32) -> f32 {
    let ideal: f32 = match drawer {
        LeafDrawerView::MacroStrip(_) => 216.0,
        LeafDrawerView::SplitStrip(_) => 222.0,
        LeafDrawerView::ConsoleStrip(_) => 232.0,
        LeafDrawerView::EnsembleStave(es) => {
            (72.0 + es.lanes.len().max(1) as f32 * 38.0).clamp(164.0, 340.0)
        }
        LeafDrawerView::Curve(cv) => {
            if cv.dsp.is_some() {
                308.0
            } else {
                292.0
            }
        }
        LeafDrawerView::Waveform(wv) => {
            if wv.record_armed || wv.input_active {
                326.0
            } else {
                302.0
            }
        }
        LeafDrawerView::PianoRoll(_) => 352.0,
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
        LeafDrawerView::SplitStrip(ss) => {
            split_strip::draw_split_strip_drawer(dl, rect, ss, has_focus, theme)
        }
        LeafDrawerView::ConsoleStrip(cs) => {
            console_strip::draw_console_strip_drawer(dl, rect, cs, has_focus, theme)
        }
        LeafDrawerView::MacroStrip(ms) => {
            macro_strip::draw_macro_strip_drawer(dl, rect, ms, has_focus, theme)
        }
    }
}
