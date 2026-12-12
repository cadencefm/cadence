//! GPU Live Relationship / Patchbay Signal Graph deck:
//! 5 signal-flow columns (`SOURCES` → `DERIVED` → `LANES` → `INSTRUMENTS` → `MIXER / FX`)
//! linked by smooth cubic-Bezier GPU patch cables with upstream + downstream path illumination
//! and Reason/ReWire back-panel offscreen cable routing + scroll indicators.
//!
//! All multi-column layout, node card rendering, offscreen scroll stubs, and cubic-Bezier
//! cable rendering are delegated to the shared [`crate::decks::cable_graph`] SPOT module.
use crate::chrome::{
    deck_frame_header_rect_scaled, draw_deck_frame, DeckFrameSpec, DeckHeaderGeometry,
};
use crate::decks::cable_graph::{
    draw_cable_graph, draw_cable_legend, CableColumn, CableEdge, CableGraph, CableNode,
    CableRouting,
};
use crate::display::{trim_label, DisplayList, Rect, TextAlign};
use crate::hit::{GraphHit, HitTarget};
use crate::theme::{Color, Theme};
use crate::widgets::HStack;
use cadence_app::layout::GraphViewport;
use cadence_app::view::{GraphDeckView, GraphEdgeKind, GraphNode, GraphTarget, UiModeKind};
use cadence_app::GraphMode;

/// Graph mode controls take priority over selection and zoom details.
pub(super) struct GraphHeader<'a> {
    pub active: GraphMode,
    pub summary: &'a str,
    pub viewport: GraphViewport,
}

impl GraphHeader<'_> {
    /// Preserve the zoom readout when only part of a long selection fits.
    fn badge(&self, capacity: usize) -> Option<String> {
        let horizontal = self.viewport.horizontal;
        let vertical = self.viewport.vertical;
        if (horizontal - 1.0).abs() > 0.02 || (vertical - 1.0).abs() > 0.02 {
            let zoom = format!("H {:.0}% V {:.0}%", horizontal * 100., vertical * 100.);
            let zoom_len = zoom.chars().count();
            if zoom_len <= capacity {
                let remaining = capacity.saturating_sub(zoom_len + 3);
                return Some(if remaining >= 4 && !self.summary.is_empty() {
                    format!("{} · {zoom}", trim_label(self.summary, remaining))
                } else {
                    zoom
                });
            }
        }
        (capacity >= 4 && !self.summary.is_empty()).then(|| trim_label(self.summary, capacity))
    }

    pub(super) fn draw(
        self,
        dl: &mut DisplayList,
        area: Rect,
        focused: bool,
        mode: UiModeKind,
        theme: &Theme,
    ) -> Rect {
        let hdr = deck_frame_header_rect_scaled(area, theme.ui_scale());
        const COMPOSITION_TITLE: &str = "COMPOSITION GRAPH";
        let (title, accent) = match self.active {
            GraphMode::Signal => ("SIGNAL GRAPH", theme.accent.routing),
            GraphMode::Composition => (COMPOSITION_TITLE, theme.accent.focus),
        };
        let mut spec = DeckFrameSpec {
            title,
            accent,
            focused,
            mode,
            right_badge: None,
        };
        let font = theme.font.caption;
        let cell = theme.char_width(font);
        let gap = theme.space.xs;
        let full = ["Signal", "Composition"];
        let compact = ["Sig", "Comp"];
        // Reserve the longer mode title in both modes, so switching the
        // graph never moves the controls under the pointer.
        let variants = [
            (title, COMPOSITION_TITLE, full),
            ("GRAPH", "GRAPH", full),
            ("GRAPH", "GRAPH", compact),
            ("", "", compact),
            ("", "", ["S", "C"]),
        ];
        let layout = variants
            .into_iter()
            .find_map(|(heading, measured_title, labels)| {
                let geometry =
                    DeckHeaderGeometry::measure(hdr, measured_title, None, dl.tile_zoomed, theme);
                let widths = labels.map(|text| {
                    (text.chars().count() as f32 * cell + theme.space.md).max(theme.space.pill_h)
                });
                let needed = widths.iter().sum::<f32>() + gap;
                (needed <= geometry.actions.w && !geometry.actions.is_empty()).then(|| {
                    let capacity = geometry.badge_capacity_after(needed, theme);
                    (
                        heading,
                        labels,
                        widths,
                        geometry.actions.split_left(needed).0,
                        capacity,
                    )
                })
            });
        let Some((heading, labels, widths, actions, capacity)) = layout else {
            return draw_deck_frame(dl, area, &spec, theme);
        };
        spec.title = heading;
        let badge = self.badge(capacity);
        spec.right_badge = badge.as_deref();
        let inner = draw_deck_frame(dl, area, &spec, theme);
        let mut row = HStack::new(actions, gap);
        for ((mode, accent), (label, width)) in [
            (GraphMode::Signal, theme.accent.routing),
            (GraphMode::Composition, theme.accent.focus),
        ]
        .into_iter()
        .zip(labels.into_iter().zip(widths))
        {
            let rect = row.take_full(width);
            let (bg, border, fg) = if self.active == mode {
                theme.pill_colors(accent, true)
            } else {
                (
                    theme.surface.recessed,
                    theme.border.hairline,
                    theme.text.secondary,
                )
            };
            dl.panel(
                rect,
                bg,
                border,
                theme.radii.badge,
                theme.stroke.hairline,
                theme.glow.none,
            );
            dl.text(rect, label, font, true, fg, TextAlign::Center);
            dl.push_hit_rect(rect, HitTarget::Graph(GraphHit::ModeToggle(mode)));
        }
        inner
    }
}

fn edge_base_color(kind: GraphEdgeKind, color_index: usize, theme: &Theme) -> Color {
    match kind {
        GraphEdgeKind::Pattern => {
            theme.blend(theme.track_color(color_index), theme.accent.focus, 0.35)
        }
        GraphEdgeKind::Signal => theme.accent.routing,
        GraphEdgeKind::Routing => theme.accent.playhead,
        GraphEdgeKind::Modulation => theme.accent.modulation,
        GraphEdgeKind::Macro => {
            theme.blend(theme.track_color(color_index), theme.accent.audition, 0.45)
        }
        GraphEdgeKind::Sidechain => theme.accent.warning_key,
    }
}

fn node_accent(node: &GraphNode, theme: &Theme) -> Color {
    if node.is_effect {
        theme.blend(theme.accent.modulation, theme.accent.routing, 0.45)
    } else if node.is_master {
        theme.accent.playhead
    } else {
        theme.track_color(node.color_index)
    }
}

pub(crate) fn draw_graph(
    dl: &mut DisplayList,
    area: Rect,
    view: &GraphDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let viewport = view.viewport;
    let (zh, zv) = (viewport.horizontal, viewport.vertical);
    let inner = GraphHeader {
        active: GraphMode::Signal,
        summary: &view.selected_summary,
        viewport,
    }
    .draw(dl, area, focused, mode, theme);
    if inner.w < 240.0 || inner.h < 120.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        let (legend_row, canvas) = inner.split_top(theme.scale_px(22.0));
        draw_cable_legend(
            dl,
            legend_row,
            &[
                ("NODE", theme.accent.focus),
                ("SIGNAL", theme.accent.routing),
                ("MOD", theme.accent.modulation),
                ("MACRO", theme.accent.audition),
                ("DUCK", theme.accent.warning_key),
                ("BUS", theme.accent.playhead),
            ],
            (!view.selected_cables.is_empty()).then_some(view.selected_cables.as_str()),
            theme,
        );

        let columns: Vec<CableColumn<'_>> = view
            .columns
            .iter()
            .enumerate()
            .map(|(col_idx, col)| {
                let nodes = col
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(row_idx, node)| {
                        let activity = match node.target {
                            GraphTarget::Rack(_) => node.meter_norm,
                            GraphTarget::Node(_)
                            | GraphTarget::Lane(_)
                            | GraphTarget::Macro(_)
                            | GraphTarget::Effect(_) => node.activity.clamp(0.0, 1.0),
                        };
                        let mut cn = CableNode::new(
                            &node.name,
                            &node.badge,
                            &node.detail,
                            node_accent(node, theme),
                        );
                        cn.activity = activity;
                        cn.hot = node.hot || node.activity > 1.0;
                        cn.clipped = node.clipped;
                        cn.bypassed = node.is_bypassed;
                        cn.selected = node.selected;
                        cn.in_path = node.in_path;
                        cn.indented = node.is_effect;
                        cn.hit = Some(HitTarget::Graph(GraphHit::SignalNode {
                            col: col_idx,
                            row: row_idx,
                        }));
                        cn
                    })
                    .collect();
                CableColumn::new(col.title, nodes)
            })
            .collect();

        let edges: Vec<CableEdge<'_>> = view
            .edges
            .iter()
            .enumerate()
            .map(|(edge_idx, edge)| {
                let routing = if edge.kind == GraphEdgeKind::Signal {
                    CableRouting::InsertSpine
                } else {
                    CableRouting::Bezier
                };
                CableEdge::new(
                    edge.from_col,
                    edge.from_row,
                    edge.to_col,
                    edge.to_row,
                    edge_base_color(edge.kind, edge.color_index, theme),
                    edge.highlighted,
                )
                .with_routing(routing)
                .with_hit(Some(HitTarget::Graph(GraphHit::SignalCable(edge_idx))))
            })
            .collect();

        let cable_graph =
            CableGraph::new(&columns, &edges, Some(view.selected_col), view.selected_row)
                .with_canvas_hit(Some(HitTarget::Graph(GraphHit::Canvas)))
                .with_zoom(zh, zv)
                .with_scroll(viewport.column, viewport.row);
        draw_cable_graph(dl, canvas, &cable_graph, theme);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{GraphColumn, GraphEdge, GraphNode};

    fn dummy_node(col: usize, row: usize, selected: bool, in_path: bool) -> GraphNode {
        GraphNode {
            col,
            row,
            target: if col == 2 {
                GraphTarget::Lane((col * 100 + row + 1) as u64)
            } else {
                GraphTarget::Node((col * 100 + row + 1) as u64)
            },
            name: format!("Node {col}:{row}"),
            badge: if col == 2 {
                "LANE".into()
            } else {
                "NOTES".into()
            },
            detail: "16 steps".into(),
            color_index: row,
            activity: 0.0,
            meter_norm: 0.0,
            hot: false,
            clipped: false,
            selected,
            in_path,
            is_master: false,
            is_effect: false,
            is_bypassed: false,
        }
    }

    #[test]
    fn offscreen_scroll_indicators_and_backpanel_cables_are_emitted() {
        // Column 0 has 18 nodes (overflows a 400px tall deck), centered around row 9 so
        // nodes exist BOTH above and below the visible slice; column 1 has 2 visible nodes
        // patched from offscreen-above (row 0) and offscreen-below (row 17) in column 0!
        let col0_nodes: Vec<_> = (0..18)
            .map(|r| dummy_node(0, r, r == 9, r == 0 || r == 9 || r == 17))
            .collect();
        let col1_nodes = vec![dummy_node(1, 0, false, true), dummy_node(1, 1, false, true)];
        let view = GraphDeckView {
            viewport: Default::default(),
            columns: vec![
                GraphColumn {
                    title: "SOURCES",
                    nodes: col0_nodes,
                },
                GraphColumn {
                    title: "DERIVED",
                    nodes: col1_nodes,
                },
                GraphColumn {
                    title: "LANES",
                    nodes: vec![],
                },
                GraphColumn {
                    title: "INSTRUMENTS",
                    nodes: vec![],
                },
                GraphColumn {
                    title: "MIXER / FX",
                    nodes: vec![],
                },
            ],
            edges: vec![
                // Highlighted offscreen-above source -> visible derived node 0
                GraphEdge {
                    from_col: 0,
                    from_row: 0,
                    to_col: 1,
                    to_row: 0,
                    kind: GraphEdgeKind::Pattern,
                    highlighted: true,
                    color_index: 0,
                },
                // Dim offscreen-below source -> visible derived node 1
                GraphEdge {
                    from_col: 0,
                    from_row: 17,
                    to_col: 1,
                    to_row: 1,
                    kind: GraphEdgeKind::Modulation,
                    highlighted: false,
                    color_index: 3,
                },
                // Highlighted offscreen-below source -> visible derived node 0
                GraphEdge {
                    from_col: 0,
                    from_row: 17,
                    to_col: 1,
                    to_row: 0,
                    kind: GraphEdgeKind::Signal,
                    highlighted: true,
                    color_index: 2,
                },
            ],
            selected_col: 0,
            selected_row: 9,
            selected_summary: "Node 0:9 [PAT]".into(),
            selected_cables: "0 IN · 0 OUT".into(),
        };

        let mut dl = DisplayList::new(1000.0, 400.0, 1.0);
        let theme = Theme::cadence_dark();
        draw_graph(
            &mut dl,
            Rect::new(0.0, 0.0, 1000.0, 400.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );

        // Both offscreen cables must emit curve geometry (not be dropped!).
        assert!(
            dl.base.curve_vertices.len() > 100,
            "expected offscreen cubic-Bezier cables to emit curve vertices, got {}",
            dl.base.curve_vertices.len()
        );
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with('▲') && t.contains("above")),
            "missing top scroll indicator in {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with('▼') && t.contains("below")),
            "missing bottom scroll indicator in {texts:?}"
        );
    }

    #[test]
    fn non_overflowing_columns_emit_zero_scroll_indicators() {
        let view = GraphDeckView {
            viewport: Default::default(),
            columns: vec![
                GraphColumn {
                    title: "SOURCES",
                    nodes: vec![dummy_node(0, 0, true, true)],
                },
                GraphColumn {
                    title: "LANES",
                    nodes: vec![GraphNode {
                        target: GraphTarget::Lane(2),
                        badge: "LANE".into(),
                        ..dummy_node(1, 0, false, true)
                    }],
                },
            ],
            edges: vec![GraphEdge {
                from_col: 0,
                from_row: 0,
                to_col: 1,
                to_row: 0,
                kind: GraphEdgeKind::Pattern,
                highlighted: true,
                color_index: 0,
            }],
            selected_col: 0,
            selected_row: 0,
            selected_summary: "Node 0:0".into(),
            selected_cables: "0 IN · 1 OUT".into(),
        };
        let mut dl = DisplayList::new(1000.0, 500.0, 1.0);
        let theme = Theme::cadence_dark();
        draw_graph(
            &mut dl,
            Rect::new(0.0, 0.0, 1000.0, 500.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("above") || t.contains("below")),
            "unexpected scroll indicator on fitting columns: {texts:?}"
        );
        assert!(!dl.base.curve_vertices.is_empty());
    }

    #[test]
    fn audio_node_shimmer_bars_use_db_norm_and_hot_clip_theme_tokens() {
        use cadence_core::mixer::RackRef;

        let make_ch =
            |row: usize, peak: f32, hot: bool, clipped: bool, is_master: bool| GraphNode {
                col: 0,
                row,
                target: GraphTarget::Rack(if is_master {
                    RackRef::Master
                } else {
                    RackRef::Rack(row as u64 + 1)
                }),
                name: format!("Ch{row}"),
                badge: "AUDIO".into(),
                detail: "+0.0 dB".into(),
                color_index: row,
                activity: peak,
                meter_norm: cadence_core::dsp::lin_to_meter_norm(peak),
                hot,
                clipped,
                selected: false,
                in_path: true,
                is_master,
                is_effect: false,
                is_bypassed: false,
            };
        let view = GraphDeckView {
            viewport: Default::default(),
            columns: vec![GraphColumn {
                title: "MIXER / FX",
                nodes: vec![
                    make_ch(0, 0.5, false, false, false),
                    make_ch(1, 1.4, true, false, false),
                    make_ch(2, 1.8, true, true, true),
                ],
            }],
            edges: vec![],
            selected_col: 0,
            selected_row: 0,
            selected_summary: "Ch0".into(),
            selected_cables: String::new(),
        };
        let mut dl = DisplayList::new(400.0, 400.0, 1.0);
        let theme = Theme::cadence_dark();
        draw_graph(
            &mut dl,
            Rect::new(0.0, 0.0, 400.0, 400.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        let hot_rgba = theme.meter.hot.to_linear();
        let clip_rgba = theme.meter.clip.to_linear();
        let play_rgba = theme.accent.playhead.to_linear();
        let eq_rgba = |a: [f32; 4], b: [f32; 4]| {
            (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4 && (a[2] - b[2]).abs() < 1e-4
        };
        let shimmer_quads: Vec<_> = dl
            .base
            .quads
            .iter()
            .filter(|q| (q.rect[3] - 2.0).abs() < 0.01)
            .collect();
        assert_eq!(shimmer_quads.len(), 3, "expected 3 node meter shimmer bars");
        assert!(eq_rgba(shimmer_quads[0].color_top, play_rgba));
        assert!(eq_rgba(shimmer_quads[1].color_top, hot_rgba));
        assert!(eq_rgba(shimmer_quads[2].color_top, clip_rgba));
        // Float headroom: +3 dB (1.4) bar is wider than -6 dB (0.5) bar,
        // and +5.1 dB (1.8) bar is wider still!
        assert!(shimmer_quads[1].rect[2] > shimmer_quads[0].rect[2]);
        assert!(shimmer_quads[2].rect[2] > shimmer_quads[1].rect[2]);
    }
}
