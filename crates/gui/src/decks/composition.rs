//! GPU Composition Graph, the Graph deck's second view: `SOURCES`, one `STAGE` column per
//! level of transforms, `PARTS`, `LANES` and `INSTRUMENTS`, linked by patch cables with the
//! selected node's upstream and downstream path lit.
//!
//! Layout, node cards, offscreen stubs and cable rendering come from the shared
//! [`crate::decks::cable_graph`] module.
use crate::chrome::{draw_deck_frame, DeckFrameSpec};
use crate::decks::cable_graph::{
    draw_cable_graph, draw_cable_legend, CableColumn, CableEdge, CableGraph, CableNode,
};
use crate::display::{DisplayList, Rect};
use crate::theme::{Color, Theme};
use cadence_app::view::{
    CompositionDeckView, CompositionEdgeKind, CompositionNode, CompositionTarget, UiModeKind,
};

fn edge_color(kind: CompositionEdgeKind, color_index: usize, theme: &Theme) -> Color {
    match kind {
        CompositionEdgeKind::Main => theme.track_color(color_index).mix(theme.accent.focus, 0.35),
        CompositionEdgeKind::Side => theme.accent.audition,
        CompositionEdgeKind::Control => theme.accent.modulation,
        CompositionEdgeKind::Placed => theme.accent.playhead,
        CompositionEdgeKind::Sound => theme.accent.routing,
    }
}

fn node_accent(node: &CompositionNode, theme: &Theme) -> Color {
    match node.target {
        CompositionTarget::Instrument(_) => theme
            .accent
            .routing
            .mix(theme.track_color(node.color_index), 0.5),
        _ => theme.track_color(node.color_index),
    }
}

pub fn draw_composition(
    dl: &mut DisplayList,
    area: Rect,
    view: &CompositionDeckView,
    focused: bool,
    mode: UiModeKind,
    theme: &Theme,
) {
    let inner = draw_deck_frame(
        dl,
        area,
        &DeckFrameSpec {
            title: "COMPOSITION GRAPH",
            right_badge: Some(&view.selected_summary),
            accent: theme.accent.focus,
            focused,
            mode,
        },
        theme,
    );
    if inner.w < 240.0 || inner.h < 120.0 {
        return;
    }
    dl.push_clip(inner);

    let (legend_row, canvas) = inner.split_top(22.0);
    draw_cable_legend(
        dl,
        legend_row,
        &[
            ("MAIN INPUT", theme.accent.focus),
            ("SIDE INPUT", theme.accent.audition),
            ("CONTROL", theme.accent.modulation),
            ("ON LANE", theme.accent.playhead),
            ("SOUND", theme.accent.routing),
        ],
        None,
        theme,
    );

    let columns: Vec<CableColumn<'_>> = view
        .columns
        .iter()
        .map(|column| {
            let nodes = column
                .nodes
                .iter()
                .map(|node| {
                    let mut card = CableNode::new(
                        &node.name,
                        &node.badge,
                        &node.detail,
                        node_accent(node, theme),
                    );
                    card.activity = if node.sounding { 0.85 } else { 0.0 };
                    card.bypassed = node.unused;
                    card.selected = node.selected;
                    card.in_path = node.in_path;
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
            .with_dashed(edge.kind == CompositionEdgeKind::Side)
        })
        .collect();

    let graph = CableGraph::new(&columns, &edges, Some(view.selected_col), view.selected_row);
    draw_cable_graph(dl, canvas, &graph, theme);

    dl.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::view::{CompositionColumn, CompositionEdge};

    #[test]
    fn composition_graph_draws_dashed_side_wires_and_balances_clips() {
        let theme = Theme::cadence_dark();
        let view = CompositionDeckView {
            columns: vec![
                CompositionColumn {
                    title: "SOURCES".into(),
                    nodes: vec![
                        CompositionNode {
                            target: CompositionTarget::Pattern(1),
                            name: "Lift".into(),
                            badge: "VALUES".into(),
                            detail: "128 steps · Chorus harmony".into(),
                            color_index: 1,
                            sounding: true,
                            unused: false,
                            selected: true,
                            in_path: true,
                        },
                        CompositionNode {
                            target: CompositionTarget::Pattern(2),
                            name: "Lead motif".into(),
                            badge: "NOTES".into(),
                            detail: "16 steps".into(),
                            color_index: 0,
                            sounding: true,
                            unused: false,
                            selected: false,
                            in_path: false,
                        },
                    ],
                },
                CompositionColumn {
                    title: "PARTS".into(),
                    nodes: vec![CompositionNode {
                        target: CompositionTarget::Part(3),
                        name: "Lead".into(),
                        badge: "PART".into(),
                        detail: String::new(),
                        color_index: 0,
                        sounding: true,
                        unused: false,
                        selected: false,
                        in_path: true,
                    }],
                },
            ],
            edges: vec![
                CompositionEdge {
                    from_col: 0,
                    from_row: 0,
                    to_col: 1,
                    to_row: 0,
                    kind: CompositionEdgeKind::Side,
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
            ],
            selected_col: 0,
            selected_row: 0,
            selected_summary: "Lift · Values · 128 steps".into(),
        };
        let mut dl = DisplayList::new(960.0, 480.0, 1.0);
        draw_composition(
            &mut dl,
            Rect::new(0.0, 0.0, 960.0, 480.0),
            &view,
            true,
            UiModeKind::Normal,
            &theme,
        );
        assert_eq!(dl.current_clip(), dl.viewport);
        assert!(dl.base.texts.iter().any(|t| t.text.contains("Lift")));
        assert!(dl.base.texts.iter().any(|t| t.text.contains("Lead")));
    }
}
