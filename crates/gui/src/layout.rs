//! HiDPI pixel layout for Cadence's Binary Split Tree (BSP) tiled workspace.
//!
//! Computes exact tile `Rect`s and mutual-edge `SplitGutterRect`s directly from
//! `FrameView::tile_tree`, plus pure auto-snap drop-zone classification (`drop_zone_for_point`)
//! shared by both pointer drag-drop and the translucent snap preview overlay.
use crate::chrome::{deck_frame_inset_y_scaled, DECK_FRAME_INSET_X};
use crate::display::Rect;
use crate::metrics::{effective_ui_scale, scaled_chrome_heights, LAYOUT_GAP, UI_SCALE_DEFAULT};
use crate::widgets::layout_stack::Dock;
use cadence_app::layout::{
    sanitize_ratio, DeckKind, DropZone, Layout, SplitAxis, SplitId, TileId, TileNode,
};
use cadence_app::view::FrameView;

const GAP: f32 = LAYOUT_GAP;
/// Extra hit padding on each side of a visible split gutter for forgiving pointer grabs.
const GUTTER_HIT_EXPAND_PX: f32 = 2.0;

/// Logical geometry for one interactive mutual-edge split divider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitGutterRect {
    pub split_id: SplitId,
    pub axis: SplitAxis,
    /// Full parent split rect used to map pointer coordinates cleanly into `[0.0, 1.0]`.
    pub split_bounds: Rect,
    /// Interactive grab hitbox centered on the gap between the two split children.
    pub hit_rect: Rect,
    /// Visual divider strip inside the gap between the two split children.
    pub visual_rect: Rect,
}

pub struct FrameLayoutRects {
    pub header: Rect,
    pub body: Rect,
    pub footer: Rect,
    pub decks: Vec<(usize, Rect)>,
    pub gutters: Vec<SplitGutterRect>,
}

/// Actual logical inner pane dimensions derived from the live BSP `Layout`,
/// used to keep keyboard paging (`mixer_page_size`) and vertical detail scroll
/// (`mixer_detail_rows`) aligned with rendered GPU deck geometry across resizes,
/// zoom toggles, and DPI changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportPaneMetrics {
    pub mixer_inner_w: f32,
    pub mixer_inner_h: f32,
    pub bank_lane_rows: usize,
    pub bank_material_rows: usize,
}

fn bank_rows_for_pane(rect: Rect, zoomed: bool, inset_y: f32, scale: f32) -> (usize, usize) {
    let inner_w = (rect.w - DECK_FRAME_INSET_X).max(0.0) / scale;
    let inner_h = (rect.h - inset_y).max(0.0) / scale;
    let sec_h = if inner_h >= 160.0 { 44.0 } else { 0.0 };
    let parts_cap = if zoomed {
        inner_h * 0.62 - sec_h
    } else {
        inner_h * 0.52 - sec_h
    }
    .max(0.0);
    let parts_body = (parts_cap - if zoomed { 22.0 } else { 18.0 }).max(0.0);
    let lane_row_h: f32 = if zoomed {
        56.0
    } else if inner_w >= 380.0 && parts_body >= 140.0 {
        36.0
    } else {
        26.0
    };
    let lane_rows = (parts_body / lane_row_h).floor().max(1.0) as usize;
    let mat_body = (inner_h - sec_h - parts_cap - 29.0).max(34.0);
    let mat_rows = (mat_body / 34.0).floor().max(1.0) as usize;
    (lane_rows, mat_rows)
}

fn solve_tree(
    node: &TileNode,
    area: Rect,
    tiles_out: &mut Vec<(TileId, Rect)>,
    gutters_out: &mut Vec<SplitGutterRect>,
) {
    match node {
        TileNode::Leaf(tile) => {
            tiles_out.push((tile.id, area));
        }
        TileNode::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } => {
            let r = sanitize_ratio(*ratio);
            match axis {
                SplitAxis::Horizontal => {
                    let usable = (area.w - GAP).max(0.0);
                    let w1 = (usable * r).round();
                    let w2 = (usable - w1).max(0.0);
                    let r1 = Rect::new(area.x, area.y, w1, area.h);
                    let r2 = Rect::new(area.x + w1 + GAP, area.y, w2, area.h);
                    let visual_rect = Rect::new(area.x + w1, area.y, GAP, area.h);
                    let hit_rect = Rect::new(
                        area.x + w1 - GUTTER_HIT_EXPAND_PX,
                        area.y,
                        GAP + GUTTER_HIT_EXPAND_PX * 2.0,
                        area.h,
                    );
                    gutters_out.push(SplitGutterRect {
                        split_id: *id,
                        axis: *axis,
                        split_bounds: area,
                        hit_rect,
                        visual_rect,
                    });
                    solve_tree(first, r1, tiles_out, gutters_out);
                    solve_tree(second, r2, tiles_out, gutters_out);
                }
                SplitAxis::Vertical => {
                    let usable = (area.h - GAP).max(0.0);
                    let h1 = (usable * r).round();
                    let h2 = (usable - h1).max(0.0);
                    let r1 = Rect::new(area.x, area.y, area.w, h1);
                    let r2 = Rect::new(area.x, area.y + h1 + GAP, area.w, h2);
                    let visual_rect = Rect::new(area.x, area.y + h1, area.w, GAP);
                    let hit_rect = Rect::new(
                        area.x,
                        area.y + h1 - GUTTER_HIT_EXPAND_PX,
                        area.w,
                        GAP + GUTTER_HIT_EXPAND_PX * 2.0,
                    );
                    gutters_out.push(SplitGutterRect {
                        split_id: *id,
                        axis: *axis,
                        split_bounds: area,
                        hit_rect,
                        visual_rect,
                    });
                    solve_tree(first, r1, tiles_out, gutters_out);
                    solve_tree(second, r2, tiles_out, gutters_out);
                }
            }
        }
    }
}

/// Look up the parent split's full logical bounding `Rect` for live gutter resize dragging.
pub fn split_bounds_in_viewport(
    frame: &FrameView,
    viewport: Rect,
    split_id: SplitId,
) -> Option<(SplitAxis, Rect)> {
    let layout = compute_layout(frame, viewport);
    layout
        .gutters
        .into_iter()
        .find(|g| g.split_id == split_id)
        .map(|g| (g.axis, g.split_bounds))
}

/// Classify a pointer position inside `tile_rect` into an auto-snap [`DropZone`]
/// (outer 28% edges snap `Left/Right/Top/Bottom`, inner center performs `Swap`).
pub fn drop_zone_for_point(tile_rect: Rect, x: f32, y: f32) -> DropZone {
    if tile_rect.w <= 1.0 || tile_rect.h <= 1.0 {
        return DropZone::Swap;
    }
    let rx = ((x - tile_rect.x) / tile_rect.w).clamp(0.0, 1.0);
    let ry = ((y - tile_rect.y) / tile_rect.h).clamp(0.0, 1.0);
    let edge = 0.28_f32;
    let dl = rx;
    let dr = 1.0 - rx;
    let dt = ry;
    let db = 1.0 - ry;
    let min_edge = dl.min(dr).min(dt).min(db);
    if min_edge > edge {
        DropZone::Swap
    } else if dl == min_edge {
        DropZone::Left
    } else if dr == min_edge {
        DropZone::Right
    } else if dt == min_edge {
        DropZone::Top
    } else {
        DropZone::Bottom
    }
}

/// Compute the translucent snap preview `Rect` inside `tile_rect` for a given [`DropZone`].
pub fn drop_zone_preview_rect(tile_rect: Rect, zone: DropZone) -> Rect {
    match zone {
        DropZone::Left => Rect::new(tile_rect.x, tile_rect.y, tile_rect.w * 0.5, tile_rect.h),
        DropZone::Right => Rect::new(
            tile_rect.x + tile_rect.w * 0.5,
            tile_rect.y,
            tile_rect.w * 0.5,
            tile_rect.h,
        ),
        DropZone::Top => Rect::new(tile_rect.x, tile_rect.y, tile_rect.w, tile_rect.h * 0.5),
        DropZone::Bottom => Rect::new(
            tile_rect.x,
            tile_rect.y + tile_rect.h * 0.5,
            tile_rect.w,
            tile_rect.h * 0.5,
        ),
        DropZone::Swap => tile_rect.inset(4.0, 4.0),
    }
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
    let (header_h, footer_h, _trail_h, _output_h) = scaled_chrome_heights(ui_scale, viewport.h);
    let mut root = Dock::new(viewport);
    let _header = root.top(header_h);
    let _footer = root.bottom(footer_h);
    let body = root.center().inset(GAP, GAP);

    let inset_y = deck_frame_inset_y_scaled(ui_scale);
    let scale = effective_ui_scale(viewport, ui_scale);
    if layout.zoomed() {
        let (bank_lane_rows, bank_material_rows) = bank_rows_for_pane(body, true, inset_y, scale);
        return ViewportPaneMetrics {
            mixer_inner_w: (body.w - DECK_FRAME_INSET_X).max(0.0) / scale,
            mixer_inner_h: (body.h - inset_y).max(0.0) / scale,
            bank_lane_rows,
            bank_material_rows,
        };
    }

    let mut tiles = Vec::new();
    let mut gutters = Vec::new();
    solve_tree(layout.root(), body, &mut tiles, &mut gutters);
    let mixer_rect = tiles
        .iter()
        .find(|&&(id, _)| layout.deck(id).is_some_and(|d| d.kind == DeckKind::Mixer))
        .map(|&(_, r)| r)
        .unwrap_or(body);
    let bank_rect = tiles
        .iter()
        .find(|&&(id, _)| layout.deck(id).is_some_and(|d| d.kind == DeckKind::Bank))
        .map(|&(_, r)| r)
        .unwrap_or(body);
    let (bank_lane_rows, bank_material_rows) = bank_rows_for_pane(bank_rect, false, inset_y, scale);

    ViewportPaneMetrics {
        mixer_inner_w: (mixer_rect.w - DECK_FRAME_INSET_X).max(0.0) / scale,
        mixer_inner_h: (mixer_rect.h - inset_y).max(0.0) / scale,
        bank_lane_rows,
        bank_material_rows,
    }
}

pub fn compute_layout(frame: &FrameView, viewport: Rect) -> FrameLayoutRects {
    let (header_h, footer_h, _trail_h, _output_h) =
        scaled_chrome_heights(frame.chrome.ui_scale, viewport.h);
    let mut root = Dock::new(viewport);
    let header = root.top(header_h);
    let footer = root.bottom(footer_h);
    let body = root.center().inset(GAP, GAP);

    if frame.zoomed {
        let decks = frame
            .decks
            .iter()
            .enumerate()
            .find(|(_, d)| d.id == frame.focused)
            .map(|(i, _)| vec![(i, body)])
            .unwrap_or_default();
        return FrameLayoutRects {
            header,
            body,
            footer,
            decks,
            gutters: Vec::new(),
        };
    }

    let mut raw_tiles = Vec::new();
    let mut gutters = Vec::new();
    solve_tree(&frame.tile_tree, body, &mut raw_tiles, &mut gutters);

    let mut decks = Vec::with_capacity(raw_tiles.len());
    for (tile_id, rect) in raw_tiles {
        if let Some(idx) = frame.decks.iter().position(|d| d.id == tile_id) {
            decks.push((idx, rect));
        }
    }

    FrameLayoutRects {
        header,
        body,
        footer,
        decks,
        gutters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::layout::{Deck, Target, WorkspacePreset};

    #[test]
    fn drop_zone_classification_matches_edges_and_center_swap() {
        let r = Rect::new(100.0, 100.0, 400.0, 300.0);
        assert_eq!(drop_zone_for_point(r, 120.0, 250.0), DropZone::Left);
        assert_eq!(drop_zone_for_point(r, 480.0, 250.0), DropZone::Right);
        assert_eq!(drop_zone_for_point(r, 300.0, 120.0), DropZone::Top);
        assert_eq!(drop_zone_for_point(r, 300.0, 385.0), DropZone::Bottom);
        assert_eq!(drop_zone_for_point(r, 300.0, 250.0), DropZone::Swap);
    }

    #[test]
    fn compute_pane_metrics_uses_actual_bsp_mixer_tile_dimensions() {
        let layout = Layout::from_preset(
            WorkspacePreset::Mix,
            Deck::new(DeckKind::Pattern, Target::Song),
            None,
        );
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let m = compute_pane_metrics(&layout, vp);
        assert!(m.mixer_inner_w > 1000.0);
        assert!(m.mixer_inner_h > 300.0 && m.mixer_inner_h < 600.0);
    }

    #[test]
    fn navigation_breadcrumbs_never_shift_workspace_tile_geometry() {
        let app = cadence_app::App::new_in_memory(
            cadence_core::material::Project::demo(),
            std::path::PathBuf::from("trail_reflow.json"),
        )
        .unwrap();
        let snap = cadence_core::runtime::AudioSnapshot::default();
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);

        let mut f_empty = app.frame_view(&snap, "");
        f_empty.chrome.trail.clear();
        f_empty.chrome.has_back_history = false;

        let mut f_deep = f_empty.clone();
        f_deep.chrome.trail = vec!["ARRANGE".into(), "PATTERN Motif".into(), "RACK Saw".into()];
        f_deep.chrome.has_back_history = true;

        let l_empty = compute_layout(&f_empty, vp);
        let l_deep = compute_layout(&f_deep, vp);
        assert_eq!(l_empty.body, l_deep.body);
        assert_eq!(l_empty.decks, l_deep.decks);
    }

    #[test]
    fn output_tile_defaults_compact_and_resizes_below_100px() {
        let mut app = cadence_app::App::new_in_memory(
            cadence_core::material::Project::demo(),
            std::path::PathBuf::from("output_resize.json"),
        )
        .unwrap();
        app.apply(cadence_app::Action::SetMonitor { visible: true })
            .unwrap();
        let snap = cadence_core::runtime::AudioSnapshot::default();
        let vp = Rect::new(0.0, 0.0, 1440.0, 900.0);

        let frame = app.frame_view(&snap, "");
        let rects = compute_layout(&frame, vp);
        let output_rect = rects
            .decks
            .iter()
            .find_map(|(i, r)| (frame.decks[*i].kind == DeckKind::Output).then_some(*r))
            .expect("Output tile rect");
        assert!(
            output_rect.h <= 120.0,
            "default Output tile height should be compact (<=120px), got {}",
            output_rect.h
        );

        // Resize the root split gutter right up to MAX_SPLIT_RATIO (0.92) -> compact ~66px strip.
        let root_split = rects.gutters[0].split_id;
        app.apply_pointer_op(cadence_app::PointerOp::ResizeSplit {
            split: root_split,
            ratio: 0.95,
        })
        .unwrap();
        let frame_min = app.frame_view(&snap, "");
        let rects_min = compute_layout(&frame_min, vp);
        let min_out = rects_min
            .decks
            .iter()
            .find_map(|(i, r)| (frame_min.decks[*i].kind == DeckKind::Output).then_some(*r))
            .expect("resized Output tile rect");
        assert!(
            min_out.h < 90.0 && min_out.h >= 55.0,
            "minimum Output strip height should shrink cleanly under 90px, got {}",
            min_out.h
        );
    }
}
