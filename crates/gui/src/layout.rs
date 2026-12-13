//! HiDPI pixel layout for Cadence's Binary Split Tree (BSP) tiled workspace.
//!
//! Computes exact tile `Rect`s and mutual-edge `SplitGutterRect`s directly from
//! `FrameView::tile_tree`, plus pure auto-snap drop-zone classification (`drop_zone_for_point`)
//! shared by both pointer drag-drop and the translucent snap preview overlay.
use crate::chrome::{deck_frame_inset_y_scaled, DECK_FRAME_INSET_X};
use crate::display::Rect;
use crate::metrics::{effective_ui_scale, scaled_chrome_heights, LAYOUT_GAP};
use crate::widgets::layout_stack::Dock;
use cadence_app::layout::{sanitize_ratio, DropZone, Layout, SplitAxis, SplitId, TileId, TileNode};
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

/// Project only displayed tiles. A maximized lens must never replace its
/// hidden siblings' dimensions with those of the whole window.
fn visible_tiles(
    tree: &TileNode,
    maximized: Option<TileId>,
    body: Rect,
    gutters: &mut Vec<SplitGutterRect>,
) -> Vec<(TileId, Rect)> {
    if let Some(id) = maximized {
        return vec![(id, body)];
    }
    let mut tiles = Vec::new();
    solve_tree(tree, body, &mut tiles, gutters);
    tiles
}

fn pane_metrics(
    layout: &Layout,
    viewport: Rect,
    ui_scale: f32,
) -> impl Iterator<Item = (TileId, f32, f32)> {
    let (_, body, _) = split_chrome(viewport, ui_scale);
    let inset_y = deck_frame_inset_y_scaled(ui_scale);
    let scale = effective_ui_scale(viewport, ui_scale);
    let maximized = layout.zoomed().then_some(layout.focus());
    visible_tiles(layout.root(), maximized, body, &mut Vec::new())
        .into_iter()
        .map(move |(id, rect)| {
            let width = (rect.w - DECK_FRAME_INSET_X).max(0.0) / scale;
            let height = (rect.h - inset_y).max(0.0) / scale;
            (id, width, height)
        })
}

/// Native redraws and control-socket pointer frames use the same tile geometry.
pub fn apply_pane_metrics(app: &mut cadence_app::App, viewport: Rect) {
    use cadence_app::view::{PaneCapacity, PaneContent};
    let inspection = crate::overlays::inspection_viewport(app, viewport);
    let measured = pane_metrics(app.layout(), viewport, app.config().ui_scale)
        .filter_map(|(tile, w, h)| {
            let capacity = match app.pane_content(tile)? {
                PaneContent::Mixer { zoom, strips } => {
                    PaneCapacity::Mixer(crate::decks::mixer::mixer_capacity(w, h, zoom, strips))
                }
                PaneContent::Macros { zoom, bindings } => {
                    crate::decks::macros::macro_capacity(w, h, zoom, bindings)
                }
                PaneContent::Bank {
                    context,
                    sections,
                    jam,
                } => PaneCapacity::Bank(crate::decks::bank::bank_capacity(
                    w,
                    h,
                    context,
                    &sections,
                    jam,
                    app.layout().zoomed(),
                    app.config().font_family,
                )),
            };
            Some((tile, capacity))
        })
        .collect::<Vec<_>>();
    app.observe_panes(inspection, measured);
}

/// Use identical workspace bounds when measuring visible rows and painting tiles.
fn split_chrome(viewport: Rect, ui_scale: f32) -> (Rect, Rect, Rect) {
    let (header_h, footer_h) = scaled_chrome_heights(ui_scale, viewport.h);
    let mut root = Dock::new(viewport);
    let header = root.top(header_h);
    let footer = root.bottom(footer_h);
    (header, root.center().inset(GAP, GAP), footer)
}

pub fn compute_layout(frame: &FrameView, viewport: Rect) -> FrameLayoutRects {
    let (header, body, footer) = split_chrome(viewport, frame.chrome.ui_scale);

    let mut gutters = Vec::new();
    let maximized = frame.zoomed.then_some(frame.focused);
    let raw_tiles = visible_tiles(&frame.tile_tree, maximized, body, &mut gutters);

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
    use cadence_app::layout::DeckKind;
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
        let mixer = layout.find_kind(DeckKind::Mixer).unwrap();
        let (_, width, height) = pane_metrics(&layout, vp, crate::metrics::UI_SCALE_DEFAULT)
            .find(|&(tile, _, _)| tile == mixer)
            .unwrap();
        assert!(width > 1000.0);
        assert!(height > 300.0 && height < 600.0);
    }

    #[test]
    fn mixer_metrics_match_each_visible_split_and_preserve_hidden_tiles() {
        use cadence_app::pointer::WorkspaceOp;
        let mut app = cadence_app::App::new_in_memory(
            cadence_core::material::Project::demo(),
            "mixer-panes.json".into(),
        )
        .unwrap();
        app.apply(WorkspaceOp::ApplyWorkspacePreset(WorkspacePreset::Mix))
            .unwrap();
        let first = app.layout().focus();
        app.apply(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Mixer),
        })
        .unwrap();
        let second = app.layout().focus();
        let viewport = Rect::new(0.0, 0.0, 1440.0, 900.0);
        let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        let split = compute_layout(&frame, viewport)
            .gutters
            .into_iter()
            .find(|g| g.axis == SplitAxis::Horizontal)
            .unwrap()
            .split_id;
        app.apply(WorkspaceOp::ResizeSplit { split, ratio: 0.1 })
            .unwrap();
        apply_pane_metrics(&mut app, viewport);
        let wide_rows = app.editor().workspace().mixer().detail_rows();
        assert!(app.editor().workspace().mixer().page_size() > 1);
        app.apply(WorkspaceOp::FocusTile(first)).unwrap();
        assert_eq!(app.editor().workspace().mixer().page_size(), 1);
        assert_eq!(app.editor().workspace().mixer().detail_rows(), wide_rows);
        app.apply(WorkspaceOp::ToggleTileZoom(second)).unwrap();
        apply_pane_metrics(&mut app, viewport);
        assert!(app.editor().workspace().mixer().detail_rows() > wide_rows);
        app.apply(WorkspaceOp::ToggleTileZoom(second)).unwrap();
        app.apply(WorkspaceOp::FocusTile(first)).unwrap();
        assert_eq!(app.editor().workspace().mixer().page_size(), 1);
        assert_eq!(app.editor().workspace().mixer().detail_rows(), wide_rows);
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

        let mut f_deep = f_empty.clone();
        f_deep.chrome.trail = vec![
            "SCORE".into(),
            "MATERIAL RACK Motif".into(),
            "SOUND RACK Saw".into(),
        ];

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
        app.apply(cadence_app::pointer::WorkspaceOp::ResizeSplit {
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
