//! HiDPI pixel layout for Cadence's deck workspace.
//!
//! Mirrors `App::layout()` cleanly:
//! - Top transport header bar
//! - Main column: pinned wide decks stacked above the working deck (with breadcrumb trail)
//! - Right tall dock: Bank / Mixer pinned decks
//! - Bottom wide strip inside main column: Output oscilloscope deck
//! - Bottom status/command/hints footer bar
use crate::chrome::{deck_frame_inset_y_scaled, DECK_FRAME_INSET_X};
use crate::display::Rect;
use cadence_app::layout::{DeckKind, Layout, Shape, Spot};
use cadence_app::view::{DeckView, FrameView, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN};

const GAP: f32 = 6.0;
const HEADER_H: f32 = 54.0;
const FOOTER_H: f32 = 56.0;
const TRAIL_H: f32 = 22.0;
const OUTPUT_H: f32 = 104.0;
const DOCK_MIN_W: f32 = 760.0;

#[inline]
fn sanitize_ui_scale(ui_scale: f32) -> f32 {
    if ui_scale.is_finite() {
        ui_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
    } else {
        UI_SCALE_DEFAULT
    }
}

/// Scale top/bottom chrome, breadcrumb trail, and pinned Output deck heights cleanly
/// with `ui_scale` while keeping `ui_scale == 1.0` geometry pixel-exact.
fn scaled_chrome_heights(ui_scale: f32, viewport_h: f32) -> (f32, f32, f32, f32) {
    let s = sanitize_ui_scale(ui_scale);
    if (s - 1.0).abs() < 1e-4 {
        return (HEADER_H, FOOTER_H, TRAIL_H, OUTPUT_H);
    }
    let vh = if viewport_h.is_finite() {
        viewport_h.max(0.0)
    } else {
        0.0
    };
    let header_h = (HEADER_H * s).round().min((vh * 0.18).max(HEADER_H));
    let footer_h = (FOOTER_H * s).round().min((vh * 0.18).max(FOOTER_H));
    let trail_h = (TRAIL_H * s).round().min((vh * 0.08).max(TRAIL_H));
    let output_h = (OUTPUT_H * s).round().min((vh * 0.26).max(OUTPUT_H));
    (header_h, footer_h, trail_h, output_h)
}

pub struct FrameLayoutRects {
    pub header: Rect,
    pub body: Rect,
    pub footer: Rect,
    pub trail: Option<Rect>,
    pub decks: Vec<(usize, Rect)>,
}

/// Actual logical inner pane dimensions derived from the live deck `Layout`,
/// used to keep keyboard paging (`mixer_page_size`) and vertical detail scroll
/// (`mixer_detail_rows`) aligned with rendered GPU deck geometry across resizes,
/// zoom toggles, and DPI changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportPaneMetrics {
    pub mixer_inner_w: f32,
    pub mixer_inner_h: f32,
}

fn dock_width_for_kinds(body_w: f32, tall_kinds: impl IntoIterator<Item = DeckKind>) -> f32 {
    if body_w < DOCK_MIN_W {
        return 0.0;
    }
    let mut width = 0.0_f32;
    for kind in tall_kinds {
        let w = match kind {
            DeckKind::Mixer => (body_w * 0.36).clamp(320.0, 540.0),
            _ => (body_w * 0.24).clamp(240.0, 320.0),
        };
        width = width.max(w);
    }
    width.min(body_w * 0.48)
}

/// Compute actual logical inner width and height of the Mixer pane from `Layout` at default scale (`1.0`).
pub fn compute_pane_metrics(layout: &Layout, viewport: Rect) -> ViewportPaneMetrics {
    compute_pane_metrics_scaled(layout, viewport, UI_SCALE_DEFAULT)
}

/// Compute actual logical inner width and height of the Mixer pane from `Layout` and `ui_scale`.
pub fn compute_pane_metrics_scaled(
    layout: &Layout,
    viewport: Rect,
    ui_scale: f32,
) -> ViewportPaneMetrics {
    let (header_h, footer_h, trail_h, output_h) = scaled_chrome_heights(ui_scale, viewport.h);
    let (_, rest) = viewport.split_top(header_h);
    let (body_outer, _) = rest.split_bottom(footer_h);
    let body = body_outer.inset(GAP, GAP);

    let inset_y = deck_frame_inset_y_scaled(ui_scale);
    if layout.zoomed() {
        return ViewportPaneMetrics {
            mixer_inner_w: (body.w - DECK_FRAME_INSET_X).max(0.0),
            mixer_inner_h: (body.h - inset_y).max(0.0),
        };
    }

    let tall_kinds: Vec<DeckKind> = layout
        .pinned()
        .iter()
        .filter(|d| d.kind.shape() == Shape::Tall)
        .map(|d| d.kind)
        .collect();
    let dock_w = dock_width_for_kinds(body.w, tall_kinds.iter().copied());
    let main_w = if dock_w > 0.0 {
        (body.w - dock_w - GAP).max(0.0)
    } else {
        body.w
    };
    let mixer_docked = dock_w > 0.0 && tall_kinds.contains(&DeckKind::Mixer);
    let mixer_outer_w = if mixer_docked { dock_w } else { main_w };

    let mixer_outer_h = if mixer_docked {
        let count = tall_kinds.len().max(1) as f32;
        ((body.h - GAP * (count - 1.0).max(0.0)) / count).max(0.0)
    } else {
        let mut main_h = body.h;
        let has_output = layout.pinned().iter().any(|d| d.kind == DeckKind::Output);
        if has_output && main_w >= 460.0 && main_h >= 260.0 {
            main_h = (main_h - output_h - GAP).max(0.0);
        }
        let stacked_count = layout
            .pinned()
            .iter()
            .filter(|d| d.kind.shape() != Shape::Tall && d.kind != DeckKind::Output)
            .count();
        if stacked_count > 0 {
            let stack_est = (main_h * 0.44).max(120.0).min(main_h * 0.52);
            (main_h - stack_est - trail_h - GAP).max(0.0)
        } else {
            (main_h - trail_h - 2.0).max(0.0)
        }
    };

    ViewportPaneMetrics {
        mixer_inner_w: (mixer_outer_w - DECK_FRAME_INSET_X).max(0.0),
        mixer_inner_h: (mixer_outer_h - inset_y).max(0.0),
    }
}

pub fn compute_layout(frame: &FrameView, viewport: Rect) -> FrameLayoutRects {
    let (header_h, footer_h, trail_h, output_h) =
        scaled_chrome_heights(frame.chrome.ui_scale, viewport.h);
    let (header, rest) = viewport.split_top(header_h);
    let (body_outer, footer) = rest.split_bottom(footer_h);
    let body = body_outer.inset(GAP, GAP);

    if frame.zoomed {
        let decks = frame
            .decks
            .iter()
            .enumerate()
            .find(|(_, d)| d.spot == frame.focused)
            .map(|(i, _)| vec![(i, body)])
            .unwrap_or_default();
        return FrameLayoutRects {
            header,
            body,
            footer,
            trail: None,
            decks,
        };
    }

    let tall: Vec<usize> = frame
        .decks
        .iter()
        .enumerate()
        .filter(|(_, d)| d.pinned && d.shape == Shape::Tall)
        .map(|(i, _)| i)
        .collect();
    let dock_w = dock_width_for_kinds(body.w, tall.iter().map(|&i| frame.decks[i].kind));
    let docking = dock_w > 0.0;

    let (mut main, dock_rect) = if dock_w > 0.0 {
        let (l, r) = body.split_right(dock_w);
        (Rect::new(l.x, l.y, (l.w - GAP).max(0.0), l.h), Some(r))
    } else {
        (body, None)
    };

    let mut decks = Vec::new();

    // Bottom Output deck inside the main column.
    if let Some((idx, _)) = frame
        .decks
        .iter()
        .enumerate()
        .find(|(_, d)| d.pinned && d.kind == DeckKind::Output)
    {
        if main.w >= 460.0 && main.h >= 260.0 {
            let (top, out_rect) = main.split_bottom(output_h);
            main = Rect::new(top.x, top.y, top.w, (top.h - GAP).max(0.0));
            decks.push((idx, out_rect));
        }
    }

    // Docked right tall decks.
    if let Some(dock) = dock_rect {
        let count = tall.len() as f32;
        let total_gaps = GAP * (count - 1.0).max(0.0);
        let share = ((dock.h - total_gaps) / count.max(1.0)).max(0.0);
        let mut y = dock.y;
        for (n, &idx) in tall.iter().enumerate() {
            let h = if n + 1 == tall.len() {
                (dock.bottom() - y).max(0.0)
            } else {
                share
            };
            decks.push((idx, Rect::new(dock.x, y, dock.w, h)));
            y += h + GAP;
        }
    }

    // Stacked pinned wide decks + optional working deck in main column.
    let stacked: Vec<usize> = frame
        .decks
        .iter()
        .enumerate()
        .filter(|(_, d)| d.pinned && d.shape != Shape::Tall && d.kind != DeckKind::Output)
        .map(|(i, _)| i)
        .collect();

    let working_idx = frame
        .decks
        .iter()
        .enumerate()
        .find(|(_, d)| !d.pinned && d.spot == Spot::Working)
        .map(|(i, _)| i)
        .or_else(|| {
            if !docking {
                tall.iter()
                    .copied()
                    .find(|&i| frame.decks[i].spot == frame.focused)
            } else {
                None
            }
        });

    let mut trail = None;
    if let Some(w_idx) = working_idx {
        let mut y = main.y;
        if !stacked.is_empty() {
            let max_stack = if stacked.len() >= 3 {
                (main.h * 0.64).max(180.0)
            } else if stacked.len() == 2 {
                (main.h * 0.56).max(150.0)
            } else {
                (main.h * 0.46).max(120.0)
            };
            let equal_share = max_stack / stacked.len() as f32;
            let per_deck: Vec<f32> = stacked
                .iter()
                .map(|&i| match &frame.decks[i].view {
                    DeckView::Arrange(a) if a.evaluated.is_none() => {
                        let lane_rows = a.lanes.len() as f32
                            + a.lanes.iter().filter(|l| l.override_info.is_some()).count() as f32;
                        (58.0 + lane_rows * 26.0).clamp(112.0_f32.min(max_stack), max_stack)
                    }
                    DeckView::Macros(_) => equal_share.clamp(84.0_f32.min(max_stack), 132.0),
                    DeckView::Effect(_) | DeckView::Sample(_) => {
                        equal_share.clamp(124.0_f32.min(max_stack), 212.0)
                    }
                    DeckView::Instrument(_) => equal_share.clamp(142.0_f32.min(max_stack), 232.0),
                    _ => equal_share,
                })
                .collect();
            let total_wanted: f32 = per_deck.iter().sum::<f32>() + GAP * (stacked.len() as f32);
            let scale = if total_wanted > max_stack {
                max_stack / total_wanted
            } else {
                1.0
            };
            for (&idx, &wanted) in stacked.iter().zip(&per_deck) {
                let h = (wanted * scale).max(64.0);
                decks.push((idx, Rect::new(main.x, y, main.w, h)));
                y += h + GAP;
            }
        }
        let remaining = (main.bottom() - y).max(0.0);
        if remaining > trail_h + 40.0 {
            trail = Some(Rect::new(main.x, y, main.w, trail_h));
            y += trail_h + 2.0;
            decks.push((
                w_idx,
                Rect::new(main.x, y, main.w, (main.bottom() - y).max(0.0)),
            ));
        } else {
            decks.push((w_idx, Rect::new(main.x, y, main.w, remaining)));
        }
    } else if !stacked.is_empty() {
        let count = stacked.len() as f32;
        let total_gaps = GAP * (count - 1.0).max(0.0);
        let share = ((main.h - total_gaps) / count.max(1.0)).max(0.0);
        let mut y = main.y;
        for (n, &idx) in stacked.iter().enumerate() {
            let h = if n + 1 == stacked.len() {
                (main.bottom() - y).max(0.0)
            } else {
                share
            };
            decks.push((idx, Rect::new(main.x, y, main.w, h)));
            y += h + GAP;
        }
    }

    FrameLayoutRects {
        header,
        body,
        footer,
        trail,
        decks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decks::mixer::{mixer_bank_capacity, mixer_detail_visible_rows};
    use cadence_app::layout::Deck;

    #[test]
    fn pane_metrics_reflect_docked_and_zoomed_mixer_widths() {
        let viewport = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let mut layout = Layout::new(
            vec![
                Deck::song(DeckKind::Arrange),
                Deck::song(DeckKind::Mixer),
                Deck::song(DeckKind::Output),
            ],
            None,
        );

        let docked = compute_pane_metrics(&layout, viewport);
        // Body is 1440 - 12 = 1428; docked Mixer is 36% = 514.08 -> inner 499.08 -> 3 bank + pinned Master + rails for 14ch.
        let docked_slots = mixer_bank_capacity(docked.mixer_inner_w, 14, true);
        assert_eq!(docked_slots, 3);
        assert!(mixer_detail_visible_rows(docked.mixer_inner_h) >= 4);

        layout.toggle_zoom();
        let zoomed = compute_pane_metrics(&layout, viewport);
        // Zoomed Mixer gets full body width 1428 - 15 = 1413 -> fits all 13 bank + pinned Master!
        let zoomed_slots = mixer_bank_capacity(zoomed.mixer_inner_w, 14, true);
        assert_eq!(zoomed_slots, 13);
        assert!(zoomed.mixer_inner_w > docked.mixer_inner_w);
        assert!(mixer_detail_visible_rows(zoomed.mixer_inner_h) >= 5);
    }

    #[test]
    fn chrome_heights_scale_monotonically_with_ui_scale_and_preserve_default_geometry() {
        let (h_def, f_def, t_def, o_def) = scaled_chrome_heights(1.0, 900.0);
        assert_eq!((h_def, f_def, t_def, o_def), (54.0, 56.0, 22.0, 104.0));

        let (h_lo, f_lo, t_lo, o_lo) = scaled_chrome_heights(UI_SCALE_MIN, 900.0);
        let (h_hi, f_hi, t_hi, o_hi) = scaled_chrome_heights(UI_SCALE_MAX, 900.0);
        assert!(h_lo < h_def && h_def < h_hi);
        assert!(f_lo < f_def && f_def < f_hi);
        assert!(t_lo < t_def && t_def < t_hi);
        assert!(o_lo < o_def && o_def < o_hi);

        // Non-finite scale falls back cleanly to default geometry.
        assert_eq!(
            scaled_chrome_heights(f32::NAN, 900.0),
            (HEADER_H, FOOTER_H, TRAIL_H, OUTPUT_H)
        );
    }
}
