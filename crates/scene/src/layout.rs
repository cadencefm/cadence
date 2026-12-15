//! The layout engine.
//!
//! One function turns a tree of nodes into rectangles, and one table turns the design
//! system's names into lengths. No other code decides where anything goes.

use cadence_view::frame::TileId;
use cadence_view::hit::Rect;
use cadence_view::layout::{Content, Extent, Node, Size, Space, Stack};

/// The design system's lengths at one UI scale.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub scale: f32,
}

impl Metrics {
    pub fn space(&self, space: Space) -> f32 {
        self.scale
            * match space {
                Space::None => 0.0,
                Space::Xs => 2.0,
                Space::Sm => 4.0,
                Space::Md => 8.0,
                Space::Lg => 12.0,
            }
    }

    pub fn extent(&self, extent: Extent) -> f32 {
        self.scale
            * match extent {
                Extent::Row => 20.0,
                Extent::Dial => 36.0,
                Extent::Meter => 8.0,
                Extent::Strip => 64.0,
            }
    }

    fn text(&self, characters: usize) -> f32 {
        self.scale * 7.0 * characters as f32
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Across,
    Down,
}

/// A node and the rectangle it was given.
pub struct Placed<'a> {
    pub rect: Rect,
    pub tile: Option<TileId>,
    pub node: &'a Node,
}

/// Give `node` the rectangle `within` and place everything inside it.
/// Nodes come back in painter's order: a container before its children.
pub fn arrange<'a>(
    node: &'a Node,
    within: Rect,
    tile: Option<TileId>,
    metrics: &Metrics,
    placed: &mut Vec<Placed<'a>>,
) {
    placed.push(Placed {
        rect: within,
        tile,
        node,
    });
    match &node.content {
        Content::Row(stack) => along(Axis::Across, stack, within, tile, metrics, placed),
        Content::Column(stack) => along(Axis::Down, stack, within, tile, metrics, placed),
        Content::Tile(id, child) => arrange(child, within, Some(*id), metrics, placed),
        Content::Label(_) | Content::Control(_) | Content::Meter { .. } | Content::Score(_) => {}
    }
}

fn along<'a>(
    axis: Axis,
    stack: &'a Stack,
    within: Rect,
    tile: Option<TileId>,
    metrics: &Metrics,
    placed: &mut Vec<Placed<'a>>,
) {
    let pad = metrics.space(stack.pad);
    let gap = metrics.space(stack.gap);
    let inner = Rect {
        x: within.x + pad,
        y: within.y + pad,
        w: within.w - 2.0 * pad,
        h: within.h - 2.0 * pad,
    };
    let (start, room) = match axis {
        Axis::Across => (inner.x, inner.w),
        Axis::Down => (inner.y, inner.h),
    };

    // When what cannot flex does not fit, nodes leave in shedding order.
    let mut kept: Vec<&Node> = stack.children.iter().collect();
    while needed(&kept, axis, gap, metrics) > room {
        let first = kept
            .iter()
            .enumerate()
            .filter_map(|(at, node)| node.shed.map(|order| (order, at)))
            .min();
        match first {
            Some((_, at)) => {
                kept.remove(at);
            }
            None => break,
        }
    }

    let spare = (room - needed(&kept, axis, gap, metrics)).max(0.0);
    let weights: u32 = kept
        .iter()
        .map(|node| match node.size {
            Size::Fill(weight) => u32::from(weight),
            Size::Fixed(_) | Size::Hug => 0,
        })
        .sum();
    let mut cursor = start;
    for node in kept {
        let length = match node.size {
            Size::Fill(weight) if weights > 0 => spare * f32::from(weight) / weights as f32,
            _ => wanted(node, axis, metrics),
        };
        let rect = match axis {
            Axis::Across => Rect {
                x: cursor,
                w: length,
                ..inner
            },
            Axis::Down => Rect {
                y: cursor,
                h: length,
                ..inner
            },
        };
        arrange(node, rect, tile, metrics, placed);
        cursor += length + gap;
    }
}

fn needed(kept: &[&Node], axis: Axis, gap: f32, metrics: &Metrics) -> f32 {
    let gaps = gap * kept.len().saturating_sub(1) as f32;
    let nodes: f32 = kept.iter().map(|node| wanted(node, axis, metrics)).sum();
    nodes + gaps
}

/// What a node asks of its container along the container's axis. A node
/// that fills asks for nothing and takes what is spare.
fn wanted(node: &Node, axis: Axis, metrics: &Metrics) -> f32 {
    match node.size {
        Size::Fixed(extent) => metrics.extent(extent),
        Size::Fill(_) => 0.0,
        Size::Hug => content(node, axis, metrics),
    }
}

/// How large a node's content is along `axis`, whatever it asks for.
fn content(node: &Node, axis: Axis, metrics: &Metrics) -> f32 {
    match &node.content {
        Content::Row(stack) => stacked(Axis::Across, axis, stack, metrics),
        Content::Column(stack) => stacked(Axis::Down, axis, stack, metrics),
        Content::Tile(_, child) => content(child, axis, metrics),
        Content::Label(text) => match axis {
            Axis::Across => metrics.text(text.chars().count()),
            Axis::Down => metrics.extent(Extent::Row),
        },
        Content::Control(_) => metrics.extent(Extent::Dial),
        Content::Meter { .. } => metrics.extent(Extent::Meter),
        Content::Score(_) => 0.0,
    }
}

/// A stack's content: the sum of its children along its own axis, and the
/// largest of them across it.
fn stacked(own: Axis, asked: Axis, stack: &Stack, metrics: &Metrics) -> f32 {
    let pad = 2.0 * metrics.space(stack.pad);
    if own == asked {
        let gaps = metrics.space(stack.gap) * stack.children.len().saturating_sub(1) as f32;
        let children: f32 = stack
            .children
            .iter()
            .map(|child| wanted(child, asked, metrics))
            .sum();
        children + gaps + pad
    } else {
        let largest = stack
            .children
            .iter()
            .map(|child| content(child, asked, metrics))
            .fold(0.0, f32::max);
        largest + pad
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_view::frame::ControlView;
    use cadence_view::layout::{column, control, label, meter};

    fn strip() -> Node {
        let gain = ControlView {
            address: Address::Song(ConductorParam::Tempo),
            normalized: 0.5,
            held: false,
        };
        column(
            Space::Xs,
            vec![
                label("Bass").shed(1),
                control(gain).fill(1),
                meter(0.0).shed(0),
            ],
        )
    }

    fn heights(node: &Node, height: f32, scale: f32) -> Vec<(&'static str, f32)> {
        let within = Rect {
            x: 0.0,
            y: 0.0,
            w: 64.0,
            h: height,
        };
        let mut placed = Vec::new();
        arrange(node, within, None, &Metrics { scale }, &mut placed);
        placed
            .iter()
            .filter_map(|item| match item.node.content {
                Content::Label(_) => Some(("label", item.rect.h)),
                Content::Control(_) => Some(("control", item.rect.h)),
                Content::Meter { .. } => Some(("meter", item.rect.h)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_filling_node_takes_what_fixed_and_hugging_nodes_leave() {
        assert_eq!(
            heights(&strip(), 100.0, 1.0),
            [("label", 20.0), ("control", 68.0), ("meter", 8.0)]
        );
    }

    #[test]
    fn nodes_leave_in_shedding_order_when_room_runs_out() {
        assert_eq!(
            heights(&strip(), 30.0, 1.0),
            [("label", 20.0), ("control", 8.0)]
        );
        assert_eq!(heights(&strip(), 10.0, 1.0), [("control", 10.0)]);
    }

    #[test]
    fn every_length_follows_the_ui_scale() {
        assert_eq!(
            heights(&strip(), 150.0, 1.5),
            [("label", 30.0), ("control", 102.0), ("meter", 12.0)]
        );
    }
}
