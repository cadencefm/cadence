//! GPU Composition Graph, the Graph deck's second view: `SOURCES`, one `STAGE` column per
//! level of visible transforms, `LANES`, and `INSTRUMENTS`, linked by solid (main/placed/sound)
//! and dashed (side/control) patch cables with folded unnamed single-consumer inline chain pills
//! and bypassed stage styling.
//!
//! Layout, node cards, offscreen stubs and cable rendering come from the shared
//! [`crate::decks::cable_graph`] module.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::decks::cable_graph::{
    draw_cable_graph, draw_cable_legend, CableColumn, CableEdge, CableGraph, CableNode,
};
use crate::display::{DisplayList, Rect};
use crate::hit::{GraphHit, HitTarget};
use crate::theme::{Color, Theme};
use cadence_app::view::{
    CompositionDeckView, CompositionEdgeKind, CompositionNode, CompositionTarget, UiModeKind,
};

fn edge_color(kind: CompositionEdgeKind, color_index: usize, theme: &Theme) -> Color {
    match kind {
        CompositionEdgeKind::Main => {
            theme.blend(theme.track_color(color_index), theme.accent.focus, 0.35)
        }
        CompositionEdgeKind::Side => theme.accent.audition,
        CompositionEdgeKind::Control => theme.accent.modulation,
        CompositionEdgeKind::Placed => theme.accent.playhead,
        CompositionEdgeKind::Sound => theme.accent.routing,
    }
}

fn node_accent(node: &CompositionNode, theme: &Theme) -> Color {
    match node.target {
        CompositionTarget::Instrument(_) => theme.blend(
            theme.accent.routing,
            theme.track_color(node.color_index),
            0.5,
        ),
        CompositionTarget::Node(_) | CompositionTarget::Lane(_) => {
            theme.track_color(node.color_index)
        }
    }
}

#[cfg(test)]
pub(crate) fn draw_composition(
    dl: &mut DisplayList,
    area: Rect,
    view: &CompositionDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_composition_with_zoom(dl, area, view, 1.0, 1.0, focused, mode, theme);
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn draw_composition_with_zoom(
    dl: &mut DisplayList,
    area: Rect,
    view: &CompositionDeckView,
    zoom_h: f32,
    zoom_v: f32,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    draw_composition_with_zoom_and_scroll(
        dl, area, view, zoom_h, zoom_v, None, None, focused, mode, theme,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_composition_with_zoom_and_scroll(
    dl: &mut DisplayList,
    area: Rect,
    view: &CompositionDeckView,
    zoom_h: f32,
    zoom_v: f32,
    col_scroll: Option<usize>,
    row_scroll: Option<usize>,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let zh = if zoom_h.is_finite() {
        zoom_h.clamp(0.5, 2.5)
    } else {
        1.0
    };
    let zv = if zoom_v.is_finite() {
        zoom_v.clamp(0.5, 2.5)
    } else {
        1.0
    };
    let zoom_badge = if (zh - 1.0).abs() > 0.02 || (zv - 1.0).abs() > 0.02 {
        format!(
            "{} · H {:.0}% V {:.0}%",
            view.selected_summary,
            zh * 100.0,
            zv * 100.0
        )
    } else {
        view.selected_summary.clone()
    };
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: "COMPOSITION GRAPH",
            right_badge: Some(&zoom_badge),
            accent: theme.accent.focus,
            focused,
            mode,
        },
        theme,
    );
    crate::decks::graph::draw_graph_mode_pills(
        dl,
        area,
        "COMPOSITION GRAPH",
        cadence_app::GraphMode::Composition,
        &zoom_badge,
        theme,
    );
    if inner.w < 240.0 || inner.h < 120.0 {
        return;
    }
    dl.with_clip(inner, |dl| {
        let (legend_row, canvas) = inner.split_top(22.0);
        draw_cable_legend(
            dl,
            legend_row,
            &[
                ("MAIN INPUT", theme.accent.focus),
                ("SIDE (DASH)", theme.accent.audition),
                ("CTRL (DASH)", theme.accent.modulation),
                ("ON LANE", theme.accent.playhead),
                ("SOUND", theme.accent.routing),
                ("INLINE", theme.badges.inline_chain),
            ],
            None,
            theme,
        );

        let columns: Vec<CableColumn<'_>> = view
            .columns
            .iter()
            .enumerate()
            .map(|(col_idx, column)| {
                let nodes = column
                    .nodes
                    .iter()
                    .enumerate()
                    .map(|(row_idx, node)| {
                        let mut card = CableNode::new(
                            &node.name,
                            &node.badge,
                            node.detail.as_str(),
                            node_accent(node, theme),
                        );
                        card.activity = if node.sounding && !node.bypassed {
                            0.85
                        } else {
                            0.0
                        };
                        card.bypassed = node.bypassed;
                        card.dimmed = node.unused;
                        card.inline_pills = node.inline_pills.as_slice();
                        card.selected = node.selected;
                        card.in_path = node.in_path;
                        card.hit = Some(HitTarget::Graph(GraphHit::CompNode {
                            col: col_idx,
                            row: row_idx,
                        }));
                        card
                    })
                    .collect();
                CableColumn::new(&column.title, nodes)
            })
            .collect();

        let edges: Vec<CableEdge<'_>> = view
            .edges
            .iter()
            .map(|edge| {
                CableEdge::new(
                    edge.from_col,
                    edge.from_row,
                    edge.to_col,
                    edge.to_row,
                    edge_color(edge.kind, edge.color_index, theme),
                    edge.highlighted,
                )
                .with_dashed(matches!(
                    edge.kind,
                    CompositionEdgeKind::Side | CompositionEdgeKind::Control
                ))
            })
            .collect();

        let graph = CableGraph::new(&columns, &edges, Some(view.selected_col), view.selected_row)
            .with_canvas_hit(Some(HitTarget::Graph(GraphHit::Canvas)))
            .with_zoom(zh, zv)
            .with_scroll(col_scroll, row_scroll);
        draw_cable_graph(dl, canvas, &graph, theme);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{CompositionColumn, CompositionEdge};

    #[test]
    fn composition_graph_draws_inline_pills_bypassed_stages_and_dashed_wires() {
        let theme = Theme::cadence_dark();
        let view = CompositionDeckView {
            columns: vec![
                CompositionColumn {
                    title: "SOURCES".into(),
                    nodes: vec![
                        CompositionNode {
                            target: CompositionTarget::Node(1),
                            name: "Lift".into(),
                            badge: "VALUES".into(),
                            detail: "128 steps · Chorus harmony".into(),
                            inline_chain: Vec::new(),
                            inline_pills: Vec::new(),
                            color_index: 1,
                            sounding: true,
                            unused: false,
                            bypassed: false,
                            selected: true,
                            in_path: true,
                        },
                        CompositionNode {
                            target: CompositionTarget::Node(2),
                            name: "Lead motif".into(),
                            badge: "NOTES".into(),
                            detail: "16 steps".into(),
                            inline_chain: Vec::new(),
                            inline_pills: Vec::new(),
                            color_index: 0,
                            sounding: true,
                            unused: false,
                            bypassed: false,
                            selected: false,
                            in_path: false,
                        },
                    ],
                },
                CompositionColumn {
                    title: "STAGE 1".into(),
                    nodes: vec![CompositionNode {
                        target: CompositionTarget::Node(3),
                        name: "MutedShift".into(),
                        badge: "TRANSPOSE · BYP".into(),
                        detail: "-12 st · bypassed".into(),
                        inline_chain: Vec::new(),
                        inline_pills: Vec::new(),
                        color_index: 0,
                        sounding: false,
                        unused: false,
                        bypassed: true,
                        selected: false,
                        in_path: true,
                    }],
                },
                CompositionColumn {
                    title: "LANES".into(),
                    nodes: vec![CompositionNode {
                        target: CompositionTarget::Lane(4),
                        name: "Lead".into(),
                        badge: "LANE".into(),
                        detail: "1 placed · 1 launch".into(),
                        inline_chain: vec!["Transpose +5 st |> Control cutoff".into()],
                        inline_pills: vec![
                            cadence_app::view::InlineChainPill {
                                label: "Transpose +5 st".into(),
                                bypassed: false,
                            },
                            cadence_app::view::InlineChainPill {
                                label: "Control cutoff".into(),
                                bypassed: false,
                            },
                        ],
                        color_index: 0,
                        sounding: true,
                        unused: false,
                        bypassed: false,
                        selected: false,
                        in_path: true,
                    }],
                },
                CompositionColumn {
                    title: "INSTRUMENTS".into(),
                    nodes: vec![CompositionNode {
                        target: CompositionTarget::Instrument(5),
                        name: "Pulse Lead".into(),
                        badge: "RACK".into(),
                        detail: "1 lane".into(),
                        inline_chain: Vec::new(),
                        inline_pills: Vec::new(),
                        color_index: 0,
                        sounding: true,
                        unused: false,
                        bypassed: false,
                        selected: false,
                        in_path: true,
                    }],
                },
            ],
            edges: vec![
                CompositionEdge {
                    from_col: 0,
                    from_row: 0,
                    to_col: 2,
                    to_row: 0,
                    kind: CompositionEdgeKind::Control,
                    highlighted: true,
                    color_index: 1,
                },
                CompositionEdge {
                    from_col: 0,
                    from_row: 1,
                    to_col: 1,
                    to_row: 0,
                    kind: CompositionEdgeKind::Main,
                    highlighted: false,
                    color_index: 0,
                },
                CompositionEdge {
                    from_col: 1,
                    from_row: 0,
                    to_col: 2,
                    to_row: 0,
                    kind: CompositionEdgeKind::Placed,
                    highlighted: true,
                    color_index: 0,
                },
                CompositionEdge {
                    from_col: 2,
                    from_row: 0,
                    to_col: 3,
                    to_row: 0,
                    kind: CompositionEdgeKind::Sound,
                    highlighted: true,
                    color_index: 0,
                },
            ],
            selected_col: 0,
            selected_row: 0,
            selected_summary: "Lift · Values · 128 steps".into(),
        };
        let mut dl = DisplayList::new(1080.0, 480.0, 1.0);
        draw_composition(
            &mut dl,
            Rect::new(0.0, 0.0, 1080.0, 480.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        let texts: Vec<&str> = dl.base.texts.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("Lift")));
        assert!(texts.iter().any(|t| t.contains("MutedShift")));
        assert!(texts.iter().any(|t| t.contains("Transpose +5")));
        assert!(texts.iter().any(|t| t.contains("Pulse Lead")));
    }
}
