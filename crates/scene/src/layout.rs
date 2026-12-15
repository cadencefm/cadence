//! The layout engine.
//!
//! One function, [`arrange`], turns a tree of nodes into rectangles, reading lengths
//! from the one table ([`crate::metrics`]). Tiles, a strip's rows, a lane gutter and an
//! overlay's sheet are all laid out by it, and no other code decides where anything
//! goes.
//!
//! Room is shared along an axis by one rule: what is fixed, hugs or takes a named
//! share is given that, held within the node's bounds; what is left goes to the nodes
//! that fill, by weight. A filling node its share would take outside its bounds is
//! held at the bound and the rest shared again among the others, as a browser
//! resolves the flexible lengths of a row: in each round, if the bounds hold back more
//! than they add, only those held to their least are fixed, and otherwise only those
//! held to their most. When even the least of that does not fit, nodes leave in their
//! shedding order. Across the axis a node is given all the room there is.
//!
//! A leaf that can be pointed at is never smaller than a pointer's target either way,
//! in any container: a row or a column gives it at least the target along, and where
//! any room is smaller than the target either way, the leaf leaves if it may be shed
//! and otherwise lies over the target, centred on its room. What lies past its room
//! is still drawn, and is pointed at only within the room.
//!
//! Padding is held to half the room it pads, so what a node holds never lies outside
//! it.
//!
//! Each node lies in the room its container gave it, met with the rooms of every
//! container around it: nothing is pointed at outside them. Painting is clipped only
//! where a node says so: a tile clips what it holds to inside its rim, and a scroll to
//! the room it shows its children in. Nothing else is clipped, since each clip costs
//! the renderer a batch, and so nothing leaves its tile.

use crate::display::Layer;
use crate::leaf::shown;
use crate::metrics::{Length, Metrics, Stroke};
use cadence_view::frame::{Scrolled, TileId};
use cadence_view::hit::Rect;
use cadence_view::layout::{
    Align, Axis, Content, Dock, Edge, Extent, Grid, Lift, Node, Place, Scroll, Size, Space, Stack,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// Lengths closer than this are one length: what adding lengths up in floating point
/// can get wrong.
const SAME: f32 = 1e-3;

/// A node and where it was put.
pub struct Placed<'a> {
    /// Where it lies: the room it was given, or for a leaf that can be pointed at, at
    /// least a pointer's target either way.
    pub rect: Rect,
    /// That room less its padding: where what it holds lies, and where a tile's rim
    /// is drawn.
    pub inner: Rect,
    /// Nothing of it shows outside this.
    pub clip: Rect,
    /// The room it was given, met with the room of every container around it: nothing
    /// of it is pointed at outside this.
    pub bound: Rect,
    /// The tile it lies in, where it lies in one.
    pub tile: Option<TileId>,
    pub layer: Layer,
    pub node: &'a Node,
    /// For a scroll, what it found room for and where its bar lies.
    pub scrolling: Option<Scrolling>,
}

/// A scroll laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolling {
    pub report: Scrolled,
    /// How long the first child shown is along the scroll, with the gap after it.
    pub child: f32,
    /// Its thumb and the track the thumb lies in, where it holds more than it shows.
    pub bar: Option<Bar>,
}

/// A scroll's bar, along the far side of what it shows: the thumb lies in its track
/// as what is shown lies among all the scroll holds, and is never shorter than the
/// table's least.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub track: Rect,
    pub thumb: Rect,
    /// How far the thumb travels along the track from showing the first child first
    /// to showing the furthest first.
    pub travel: f32,
}

/// A tree laid out: every node in painter's order, a container before what it holds.
pub struct Laid<'a> {
    pub placed: Vec<Placed<'a>>,
}

impl Laid<'_> {
    /// What each scroll found room for, in painter's order.
    pub fn scrolled(&self) -> impl Iterator<Item = Scrolled> + '_ {
        let scrolling = self.placed.iter().filter_map(|placed| placed.scrolling);
        scrolling.map(|scrolling| scrolling.report)
    }
}

/// Gives `node` the rectangle `within`, on `layer`, and places everything inside it.
pub fn arrange<'a>(node: &'a Node, within: Rect, layer: Layer, metrics: &Metrics) -> Laid<'a> {
    let mut arranger = Arranger {
        metrics,
        laid: Laid { placed: Vec::new() },
        measured: RefCell::default(),
        #[cfg(test)]
        measures: std::cell::Cell::new(0),
    };
    let around = Around {
        tile: None,
        clip: within,
        bound: within,
        layer,
    };
    arranger.place(node, within, around);
    arranger.laid
}

/// Where the parts of a tile lie in the room it is given: its rim along the edge,
/// wide enough for the focus to light it, and inside the rim its header above its
/// body.
pub(crate) struct TileParts {
    /// Inside the rim.
    pub inside: Rect,
    pub header: Rect,
    pub body: Rect,
}

impl TileParts {
    pub fn of(rect: Rect, metrics: &Metrics) -> Self {
        let rim = metrics.length(Stroke::Focus);
        let inside = inset(rect, rim, rim);
        let header = metrics.length(Extent::TileHeader).min(inside.h);
        Self {
            inside,
            header: with_span(inside, Axis::Down, inside.y, header),
            body: with_span(inside, Axis::Down, inside.y + header, inside.h - header),
        }
    }
}

/// What a node inherits from what holds it.
#[derive(Clone, Copy)]
struct Around {
    tile: Option<TileId>,
    clip: Rect,
    /// The rooms of every container around it, met.
    bound: Rect,
    layer: Layer,
}

/// The layer a node is painted on: its own lift, never lower than what holds it.
fn lifted(layer: Layer, lift: Lift) -> Layer {
    match (layer, lift) {
        (Layer::Base, Lift::Float) => Layer::Float,
        (layer, Lift::Base | Lift::Float) => layer,
    }
}

/// `rect` with `across` taken off its left and right and `down` off its top and
/// bottom, each held to half of the rectangle, so what is left lies inside it.
fn inset(rect: Rect, across: f32, down: f32) -> Rect {
    let across = across.clamp(0.0, rect.w.max(0.0) / 2.0);
    let down = down.clamp(0.0, rect.h.max(0.0) / 2.0);
    Rect {
        x: rect.x + across,
        y: rect.y + down,
        w: (rect.w - 2.0 * across).max(0.0),
        h: (rect.h - 2.0 * down).max(0.0),
    }
}

/// `rect` grown about its centre to at least `least` either way.
pub(crate) fn at_least(rect: Rect, least: f32) -> Rect {
    let grown = |start: f32, length: f32| {
        let more = (least - length).max(0.0);
        (start - more / 2.0, length + more)
    };
    let (x, w) = grown(rect.x, rect.w);
    let (y, h) = grown(rect.y, rect.h);
    Rect { x, y, w, h }
}

/// The axis across `axis`.
fn other(axis: Axis) -> Axis {
    match axis {
        Axis::Across => Axis::Down,
        Axis::Down => Axis::Across,
    }
}

/// A rectangle's start and length along an axis.
fn span(rect: Rect, axis: Axis) -> (f32, f32) {
    match axis {
        Axis::Across => (rect.x, rect.w),
        Axis::Down => (rect.y, rect.h),
    }
}

/// `rect` with its start and length along `axis` replaced.
fn with_span(rect: Rect, axis: Axis, start: f32, length: f32) -> Rect {
    match axis {
        Axis::Across => Rect {
            x: start,
            w: length,
            ..rect
        },
        Axis::Down => Rect {
            y: start,
            h: length,
            ..rect
        },
    }
}

/// What a node asks of its container along one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ask {
    /// What it takes before anything spare is shared: for a node that fills, its least.
    length: f32,
    /// Its weight, where it fills.
    weight: Option<u8>,
    least: f32,
    most: f32,
}

/// Shares `room` along an axis among nodes that ask for it, `gap` apart: each is given
/// what it asks, and what is left goes to those that fill, by weight. In each round
/// the open fills take their shares held within their bounds; where the bounds add
/// more than they hold back, those held to their least keep it, where they hold back
/// more, those held to their most keep it, and where neither, every one keeps what it
/// was held to. The rest share again what those leave.
fn share_out(asks: &[Ask], room: f32, gap: f32) -> Vec<f32> {
    let mut lengths: Vec<f32> = asks.iter().map(|ask| ask.length).collect();
    let gaps = gap * asks.len().saturating_sub(1) as f32;
    let fixed: f32 = asks
        .iter()
        .filter(|ask| ask.weight.is_none())
        .map(|ask| ask.length)
        .sum();
    let weight = |at: usize| asks[at].weight.map_or(0, u32::from);
    let mut open: Vec<usize> = (0..asks.len())
        .filter(|&at| asks[at].weight.is_some())
        .collect();
    let mut kept = 0.0;
    while !open.is_empty() {
        let free = (room - gaps - fixed - kept).max(0.0);
        let weights: u32 = open.iter().map(|&at| weight(at)).sum();
        let held: Vec<(usize, f32, f32)> = open
            .iter()
            .map(|&at| {
                let share = match weights {
                    0 => 0.0,
                    weights => free * weight(at) as f32 / weights as f32,
                };
                let length = share.clamp(asks[at].least, asks[at].most);
                (at, length, length - share)
            })
            .collect();
        let added: f32 = held.iter().map(|&(_, _, by)| by).sum();
        let keeps = |by: f32| {
            if added > SAME {
                by > 0.0
            } else if added < -SAME {
                by < 0.0
            } else {
                true
            }
        };
        for &(at, length, by) in &held {
            if keeps(by) {
                lengths[at] = length;
                kept += length;
            }
        }
        open.retain(|&at| !held.iter().any(|&(held, _, by)| held == at && keeps(by)));
    }
    lengths
}

struct Arranger<'m, 'a> {
    metrics: &'m Metrics,
    laid: Laid<'a>,
    /// How large what each node holds is, by node and axis, once measured.
    measured: RefCell<HashMap<(*const Node, bool), f32>>,
    #[cfg(test)]
    measures: std::cell::Cell<usize>,
}

impl<'a> Arranger<'_, 'a> {
    fn place(&mut self, node: &'a Node, room: Rect, around: Around) {
        let least = self.target(node);
        let small = room.w + SAME < least || room.h + SAME < least;
        if small && node.shed.is_some() {
            return;
        }
        let rect = at_least(room, least);
        let layer = lifted(around.layer, node.lift);
        let (across, down) = (node.pad.across, node.pad.down);
        let inner = inset(rect, self.metrics.length(across), self.metrics.length(down));
        let bound = around.bound.meet(room);
        let at = self.laid.placed.len();
        self.laid.placed.push(Placed {
            rect,
            inner,
            clip: around.clip,
            bound,
            tile: around.tile,
            layer,
            node,
            scrolling: None,
        });
        let around = Around {
            layer,
            bound,
            ..around
        };
        match &node.content {
            Content::Row(stack) => self.along(Axis::Across, stack, inner, around),
            Content::Column(stack) => self.along(Axis::Down, stack, inner, around),
            Content::Dock(dock) => self.dock(dock, inner, around),
            Content::Grid(grid) => self.grid(grid, inner, around),
            Content::Scroll(scroll) => {
                let scrolling = self.scroll(scroll, inner, around);
                self.laid.placed[at].scrolling = Some(scrolling);
            }
            Content::Layers(children) => {
                for child in children {
                    self.place(child, inner, around);
                }
            }
            Content::Place(place) => self.align(place, inner, around),
            Content::Tile(tile) => {
                let parts = TileParts::of(inner, self.metrics);
                let around = Around {
                    tile: Some(tile.id),
                    clip: around.clip.meet(parts.inside),
                    ..around
                };
                self.place(&tile.header, parts.header, around);
                self.place(&tile.body, parts.body, around);
            }
            Content::Leaf(_) => {}
        }
    }

    fn along(&mut self, axis: Axis, stack: &'a Stack, inner: Rect, around: Around) {
        let (start, room) = span(inner, axis);
        let gap = self.metrics.length(stack.gap);

        // What has not the least it needs across leaves if it may; when what cannot
        // flex does not fit along, nodes leave in shedding order.
        let (_, across) = span(inner, other(axis));
        let fits = |node: &&Node| node.shed.is_none() || self.target(node) <= across + SAME;
        let mut kept: Vec<&Node> = stack.children.iter().filter(fits).collect();
        loop {
            let asks: Vec<Ask> = kept.iter().map(|node| self.ask(node, axis, room)).collect();
            let gaps = gap * kept.len().saturating_sub(1) as f32;
            let needed: f32 = asks.iter().map(|ask| ask.length).sum::<f32>() + gaps;
            let first = kept
                .iter()
                .enumerate()
                .filter_map(|(at, node)| node.shed.map(|order| (order, at)))
                .min();
            match first {
                Some((_, at)) if needed > room => {
                    kept.remove(at);
                }
                _ => {
                    let lengths = share_out(&asks, room, gap);
                    let mut cursor = start;
                    for (node, length) in kept.into_iter().zip(lengths) {
                        self.place(node, with_span(inner, axis, cursor, length), around);
                        cursor += length + gap;
                    }
                    return;
                }
            }
        }
    }

    fn dock(&mut self, dock: &'a Dock, inner: Rect, around: Around) {
        let mut left = inner;
        for docked in &dock.edges {
            let axis = edge_axis(docked.edge);
            let (start, room) = span(left, axis);
            let length = self.wanted(&docked.node, axis, room).min(room);
            let (at, rest) = match docked.edge {
                Edge::Top | Edge::Left => (start, start + length),
                Edge::Bottom | Edge::Right => (start + room - length, start),
            };
            self.place(&docked.node, with_span(left, axis, at, length), around);
            left = with_span(left, axis, rest, room - length);
        }
        self.place(&dock.centre, left, around);
    }

    fn grid(&mut self, grid: &'a Grid, inner: Rect, around: Around) {
        let columns = self.tracks(grid, Axis::Across, span(inner, Axis::Across));
        let rows = self.tracks(grid, Axis::Down, span(inner, Axis::Down));
        for cell in &grid.cells {
            let across = covered(&columns, cell.column, cell.columns);
            let down = covered(&rows, cell.row, cell.rows);
            if let (Some((x, w)), Some((y, h))) = (across, down) {
                self.place(&cell.node, Rect { x, y, w, h }, around);
            }
        }
    }

    /// Where each track of a grid starts along `axis`, from `start` in `room`, and how
    /// long it is.
    fn tracks(&self, grid: &Grid, axis: Axis, (start, room): (f32, f32)) -> Vec<(f32, f32)> {
        let gap = self.metrics.length(grid.gap);
        let sizes = match axis {
            Axis::Across => &grid.columns,
            Axis::Down => &grid.rows,
        };
        let asks: Vec<Ask> = sizes
            .iter()
            .enumerate()
            .map(|(at, &size)| {
                let alone = grid.cells.iter().filter(|cell| {
                    let (track, tracks) = match axis {
                        Axis::Across => (cell.column, cell.columns),
                        Axis::Down => (cell.row, cell.rows),
                    };
                    usize::from(track) == at && tracks == 1
                });
                let content = alone
                    .map(|cell| self.content(&cell.node, axis))
                    .fold(0.0, f32::max);
                self.sized(size, content, room)
            })
            .collect();
        let mut cursor = start;
        let lengths = share_out(&asks, room, gap);
        lengths
            .into_iter()
            .map(|length| {
                let track = (cursor, length);
                cursor += length + gap;
                track
            })
            .collect()
    }

    fn scroll(&mut self, scroll: &'a Scroll, inner: Rect, around: Around) -> Scrolling {
        let axis = scroll.along;
        let (start, room) = span(inner, axis);
        let gap = self.metrics.length(scroll.stack.gap);
        let children = &scroll.stack.children;
        let lengths: Vec<f32> = children
            .iter()
            .map(|node| self.ask(node, axis, room).length)
            .collect();

        // The first child from which the rest fill the room: no earlier start leaves
        // room empty at the end.
        let mut filled = 0.0;
        let mut last_page = children.len();
        for (at, &length) in lengths.iter().enumerate().rev() {
            let next = if at + 1 == lengths.len() {
                length
            } else {
                filled + gap + length
            };
            if next > room + SAME && at + 1 < lengths.len() {
                break;
            }
            filled = next;
            last_page = at;
        }
        let total = children.len();
        let furthest = last_page.min(total.saturating_sub(1));
        let first = usize::try_from(scroll.first)
            .unwrap_or(usize::MAX)
            .min(furthest);

        let around = Around {
            clip: around.clip.meet(inner),
            ..around
        };
        let end = start + room;
        let mut cursor = start;
        let mut whole = 0;
        let mut cut = false;
        for (node, &length) in children.iter().zip(&lengths).skip(first) {
            if cursor >= end {
                break;
            }
            self.place(node, with_span(inner, axis, cursor, length), around);
            cut |= cursor + length > end + SAME;
            whole += u32::from(!cut);
            cursor += length + gap;
        }
        let count = |children: usize| u32::try_from(children).unwrap_or(u32::MAX);
        let report = Scrolled {
            tile: around.tile,
            key: scroll.key,
            first: count(first),
            whole,
            total: count(total),
            furthest: count(furthest),
        };
        let child = lengths.get(first).map_or(0.0, |length| length + gap);
        let holds_more = report.furthest > 0;
        Scrolling {
            report,
            child,
            bar: holds_more.then(|| self.bar(axis, inner, &report)),
        }
    }

    /// Where a scroll's bar lies in the room its children show in.
    fn bar(&self, axis: Axis, inner: Rect, report: &Scrolled) -> Bar {
        let breadth = self.metrics.length(Length::Thumb);
        let inset = self.metrics.length(Space::Xs);
        let (start, room) = span(inner, axis);
        let (side, across) = span(inner, other(axis));
        let length = (room - 2.0 * inset).max(0.0);
        let track = with_span(inner, axis, start + inset, length);
        let track = with_span(track, other(axis), side + across - inset - breadth, breadth);
        let shown = report.whole as f32 / report.total.max(1) as f32;
        let least = self.metrics.length(Length::ThumbLeast);
        let thumb_length = (length * shown).max(least).min(length);
        let travel = length - thumb_length;
        let along = match report.furthest {
            0 => 0.0,
            furthest => travel * report.first as f32 / furthest as f32,
        };
        let thumb = with_span(track, axis, start + inset + along, thumb_length);
        Bar {
            track,
            thumb,
            travel,
        }
    }

    fn align(&mut self, place: &'a Place, inner: Rect, around: Around) {
        let child = &place.child;
        let lie = |axis: Axis, align: Align, arranger: &Self| {
            let (start, room) = span(inner, axis);
            let length = arranger.content(child, axis).min(room);
            let at = match align {
                Align::Start => start,
                Align::Centre => start + (room - length) / 2.0,
                Align::End => start + room - length,
            };
            (at, length)
        };
        let (x, w) = lie(Axis::Across, place.across, self);
        let (y, h) = lie(Axis::Down, place.down, self);
        self.place(child, Rect { x, y, w, h }, around);
    }

    /// What a node asks along `axis` of a container with `room` there.
    fn ask(&self, node: &Node, axis: Axis, room: f32) -> Ask {
        let least = node
            .bounds
            .least
            .map_or(0.0, |least| self.metrics.length(least))
            .max(self.target(node));
        let most = node
            .bounds
            .most
            .map_or(f32::INFINITY, |most| self.metrics.length(most))
            .max(least);
        let content = match node.size {
            Size::Hug => self.content(node, axis),
            Size::Fixed(_) | Size::Share(_) | Size::Fill(_) => 0.0,
        };
        let asked = self.sized(node.size, content, room);
        Ask {
            length: asked.length.clamp(least, most),
            weight: asked.weight,
            least,
            most,
        }
    }

    /// What a size asks for, given what the content needs and the room there is.
    fn sized(&self, size: Size, content: f32, room: f32) -> Ask {
        let length = match size {
            Size::Fixed(extent) => self.metrics.length(extent),
            Size::Hug => content,
            Size::Share(share) => self.metrics.share(share) * room,
            Size::Fill(_) => 0.0,
        };
        let weight = match size {
            Size::Fill(weight) => Some(weight),
            Size::Fixed(_) | Size::Hug | Size::Share(_) => None,
        };
        Ask {
            length,
            weight,
            least: 0.0,
            most: f32::INFINITY,
        }
    }

    /// What a node takes along its container's axis, `axis`, where nothing is spare
    /// for it to fill: what it asks, or for a node that fills, what it holds.
    fn wanted(&self, node: &Node, axis: Axis, room: f32) -> f32 {
        let ask = self.ask(node, axis, room);
        match ask.weight {
            Some(_) => self.content(node, axis).clamp(ask.least, ask.most),
            None => ask.length,
        }
    }

    /// The least a node is either way: a pointer's target for a leaf that can be
    /// pointed at, and nothing for anything else.
    fn target(&self, node: &Node) -> f32 {
        match &node.content {
            Content::Leaf(leaf) if shown(leaf).pointed() => self.metrics.length(Length::Target),
            _ => 0.0,
        }
    }

    /// How large what a node holds is along `axis`, its padding included, whatever its
    /// size asks for. Each node is measured once each way.
    fn content(&self, node: &Node, axis: Axis) -> f32 {
        let key = (std::ptr::from_ref(node), axis == Axis::Across);
        if let Some(&known) = self.measured.borrow().get(&key) {
            return known;
        }
        let measured = self.measure(node, axis);
        self.measured.borrow_mut().insert(key, measured);
        measured
    }

    fn measure(&self, node: &Node, axis: Axis) -> f32 {
        #[cfg(test)]
        self.measures.set(self.measures.get() + 1);
        let pad = match axis {
            Axis::Across => 2.0 * self.metrics.length(node.pad.across),
            Axis::Down => 2.0 * self.metrics.length(node.pad.down),
        };
        let inside = match &node.content {
            Content::Row(stack) => self.stacked(stack, Axis::Across, axis),
            Content::Column(stack) => self.stacked(stack, Axis::Down, axis),
            Content::Scroll(scroll) => self.stacked(&scroll.stack, scroll.along, axis),
            Content::Dock(dock) => {
                // Edges along `axis` add up; those beside them and the centre lie side
                // by side.
                let mut along = 0.0;
                let mut beside = self.content(&dock.centre, axis);
                for docked in &dock.edges {
                    if edge_axis(docked.edge) == axis {
                        along += self.wanted(&docked.node, axis, 0.0);
                    } else {
                        beside = beside.max(self.content(&docked.node, axis));
                    }
                }
                along + beside
            }
            Content::Grid(grid) => {
                let tracks = self.tracks(grid, axis, (0.0, 0.0));
                let lengths: f32 = tracks.iter().map(|&(_, length)| length).sum();
                let gaps = tracks.len().saturating_sub(1) as f32;
                lengths + self.metrics.length(grid.gap) * gaps
            }
            Content::Layers(children) => self.largest(children, axis),
            Content::Place(place) => self.content(&place.child, axis),
            Content::Tile(tile) => {
                let rims = 2.0 * self.metrics.length(Stroke::Focus);
                let inside = match axis {
                    Axis::Down => {
                        let header = self.metrics.length(Extent::TileHeader);
                        header + self.content(&tile.body, axis)
                    }
                    Axis::Across => {
                        let header = self.content(&tile.header, axis);
                        header.max(self.content(&tile.body, axis))
                    }
                };
                inside + rims
            }
            Content::Leaf(leaf) => shown(leaf).content(axis, self.metrics),
        };
        inside + pad
    }

    /// How large a stack along `along` is along `axis`.
    fn stacked(&self, stack: &Stack, along: Axis, axis: Axis) -> f32 {
        if along == axis {
            let children = stack.children.iter();
            let lengths: f32 = children.map(|node| self.wanted(node, axis, 0.0)).sum();
            let gaps = stack.children.len().saturating_sub(1) as f32;
            lengths + self.metrics.length(stack.gap) * gaps
        } else {
            self.largest(&stack.children, axis)
        }
    }

    /// The largest of what `nodes` hold along `axis`.
    fn largest(&self, nodes: &[Node], axis: Axis) -> f32 {
        let lengths = nodes.iter().map(|node| self.content(node, axis));
        lengths.fold(0.0, f32::max)
    }
}

/// The axis an edge of a dock lies across.
fn edge_axis(edge: Edge) -> Axis {
    match edge {
        Edge::Top | Edge::Bottom => Axis::Down,
        Edge::Left | Edge::Right => Axis::Across,
    }
}

/// Where the tracks from `first`, `count` of them, start, and how far they reach.
fn covered(tracks: &[(f32, f32)], first: u16, count: u16) -> Option<(f32, f32)> {
    let first = usize::from(first);
    let last = (first + usize::from(count.max(1))).min(tracks.len());
    let (start, _) = *tracks.get(first)?;
    let (end_start, end_length) = tracks[last - 1];
    Some((start, end_start + end_length - start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::address::Address;
    use cadence_model::arrangement::context::ConductorParam;
    use cadence_view::layout::{
        blank, cell, column, control, dock, docked, grid, label, layers, meter, place, row, ruler,
        scroll, tile, timeline, ScrollKey, Share, Space, TextSize,
    };
    use cadence_view::leaf::ControlView;

    const LANES: ScrollKey = ScrollKey(0);

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// A leaf known by its name, as large as the table's `extent` along its
    /// container's axis.
    fn named(name: &str, extent: Extent) -> Node {
        label(name).fixed(extent)
    }

    fn dial() -> Node {
        control(ControlView {
            address: Address::Song(ConductorParam::Tempo),
            normalized: 0.5,
            text: String::new(),
            bipolar: false,
            held: false,
        })
    }

    fn laid(node: &Node, within: Rect, scale: f32) -> (Vec<(String, Placed<'_>)>, Vec<Scrolled>) {
        let metrics = crate::testing::metrics(scale);
        let laid = arrange(node, within, Layer::Base, &metrics);
        let scrolled = laid.scrolled().collect();
        let named = laid
            .placed
            .into_iter()
            .filter_map(|placed| match &placed.node.content {
                Content::Leaf(cadence_view::layout::Leaf::Label(label)) => {
                    Some((label.text.clone(), placed))
                }
                Content::Leaf(cadence_view::layout::Leaf::Control(_)) => {
                    Some(("dial".to_owned(), placed))
                }
                Content::Leaf(cadence_view::layout::Leaf::Meter(_)) => {
                    Some(("meter".to_owned(), placed))
                }
                Content::Leaf(cadence_view::layout::Leaf::Timeline(_)) => {
                    Some(("timeline".to_owned(), placed))
                }
                Content::Leaf(cadence_view::layout::Leaf::Ruler(_)) => {
                    Some(("ruler".to_owned(), placed))
                }
                _ => None,
            });
        (named.collect(), scrolled)
    }

    /// Where each named leaf was put.
    fn rects(node: &Node, within: Rect, scale: f32) -> Vec<(String, Rect)> {
        let (named, _) = laid(node, within, scale);
        named
            .into_iter()
            .map(|(name, placed)| (name, placed.rect))
            .collect()
    }

    fn heights(node: &Node, height: f32, scale: f32) -> Vec<(String, f32)> {
        let within = rect(0.0, 0.0, 64.0, height);
        let rects = rects(node, within, scale).into_iter();
        rects.map(|(name, rect)| (name, rect.h)).collect()
    }

    fn strip() -> Node {
        let parts = vec![
            named("name", Extent::Row).shed(1),
            dial().fill(1),
            meter(0.0).shed(0),
        ];
        column(Space::Xs, parts)
    }

    fn are(figures: &[(&str, f32)]) -> Vec<(String, f32)> {
        let figures = figures.iter();
        figures
            .map(|&(name, figure)| (name.to_owned(), figure))
            .collect()
    }

    #[test]
    fn a_filling_node_takes_what_fixed_and_hugging_nodes_leave() {
        let expected = are(&[("name", 20.0), ("dial", 68.0), ("meter", 8.0)]);
        assert_eq!(heights(&strip(), 100.0, 1.0), expected);
    }

    #[test]
    fn nodes_leave_in_shedding_order_when_room_runs_out() {
        assert_eq!(
            heights(&strip(), 50.0, 1.0),
            are(&[("name", 20.0), ("dial", 28.0)])
        );
        assert_eq!(heights(&strip(), 30.0, 1.0), are(&[("dial", 30.0)]));
    }

    #[test]
    fn what_can_be_pointed_at_is_never_laid_out_smaller_than_a_pointers_target() {
        assert_eq!(heights(&strip(), 10.0, 1.0), are(&[("dial", 20.0)]));
        assert_eq!(heights(&strip(), 10.0, 1.5), are(&[("dial", 30.0)]));
    }

    #[test]
    fn every_length_follows_the_ui_scale() {
        let expected = are(&[("name", 30.0), ("dial", 102.0), ("meter", 12.0)]);
        assert_eq!(heights(&strip(), 150.0, 1.5), expected);
    }

    #[test]
    fn a_line_of_text_hugs_what_its_font_measures() {
        let metrics = crate::testing::metrics(1.0);
        let size = metrics.length(cadence_view::layout::TextSize::Body);
        let font = metrics.font(false);
        let across = row(Space::None, vec![label("Bass"), blank()]);
        let down = column(Space::None, vec![label("Bass"), blank()]);
        let within = rect(0.0, 0.0, 300.0, 100.0);
        assert_eq!(rects(&across, within, 1.0)[0].1.w, font.width("Bass", size));
        assert_eq!(rects(&down, within, 1.0)[0].1.h, font.line(size));
    }

    #[test]
    fn a_filling_node_is_held_within_its_bounds_and_the_others_share_what_it_cannot_take() {
        let within = rect(0.0, 0.0, 1000.0, 40.0);
        let capped = row(
            Space::None,
            vec![
                named("a", Extent::Row).fill(1).at_most(Extent::RailMost),
                named("b", Extent::Row).fill(1),
            ],
        );
        let widths: Vec<f32> = rects(&capped, within, 1.0)
            .iter()
            .map(|(_, r)| r.w)
            .collect();
        assert_eq!(widths, [192.0, 808.0]);

        let within = rect(0.0, 0.0, 200.0, 40.0);
        let floored = row(
            Space::None,
            vec![
                named("a", Extent::Row).fill(1).at_least(Extent::RailLeast),
                named("b", Extent::Row).fill(3),
            ],
        );
        let widths: Vec<f32> = rects(&floored, within, 1.0)
            .iter()
            .map(|(_, r)| r.w)
            .collect();
        assert_eq!(widths, [124.0, 76.0]);
    }

    #[test]
    fn a_share_is_its_part_of_the_room_held_within_its_bounds() {
        let gutter = || {
            let rail = named("rail", Extent::Row).share(Share::Rail);
            let rail = rail.within(Extent::RailLeast, Extent::RailMost);
            row(
                Space::None,
                vec![rail, named("canvas", Extent::Row).fill(1)],
            )
        };
        for (room, rail, canvas) in [
            (1000.0, 180.0, 820.0),
            (2000.0, 192.0, 1808.0),
            (500.0, 124.0, 376.0),
        ] {
            let within = rect(0.0, 0.0, room, 40.0);
            let widths: Vec<f32> = rects(&gutter(), within, 1.0)
                .iter()
                .map(|(_, r)| r.w)
                .collect();
            assert_eq!(widths, [rail, canvas], "in {room}");
        }
    }

    #[test]
    fn padding_leaves_room_inside_a_node_on_every_side_or_only_across() {
        let padded = column(Space::None, vec![named("a", Extent::Row)]).padded(Space::Md);
        let within = rect(10.0, 20.0, 100.0, 100.0);
        assert_eq!(
            rects(&padded, within, 1.0),
            [("a".to_owned(), rect(18.0, 28.0, 84.0, 20.0))]
        );
        let across = row(Space::None, vec![named("a", Extent::Row)]).padded_across(Space::Lg);
        assert_eq!(
            rects(&across, within, 1.0),
            [("a".to_owned(), rect(22.0, 20.0, 20.0, 100.0))]
        );
    }

    #[test]
    fn a_dock_gives_each_edge_its_room_in_turn_and_the_centre_the_rest() {
        let screen = dock(
            vec![
                docked(Edge::Top, named("upper", Extent::HeaderRow)),
                docked(Edge::Top, named("lower", Extent::HeaderRow)),
                docked(Edge::Bottom, named("footer", Extent::FooterRow)),
                docked(Edge::Left, named("gutter", Extent::Strip)),
            ],
            named("centre", Extent::Row),
        );
        let within = rect(0.0, 0.0, 800.0, 600.0);
        assert_eq!(
            rects(&screen, within, 1.0),
            [
                ("upper".to_owned(), rect(0.0, 0.0, 800.0, 27.0)),
                ("lower".to_owned(), rect(0.0, 27.0, 800.0, 27.0)),
                ("footer".to_owned(), rect(0.0, 576.0, 800.0, 24.0)),
                ("gutter".to_owned(), rect(0.0, 54.0, 64.0, 522.0)),
                ("centre".to_owned(), rect(64.0, 54.0, 736.0, 522.0)),
            ]
        );
    }

    #[test]
    fn a_grid_sizes_its_tracks_as_a_stack_does_and_a_cell_covers_the_tracks_it_spans() {
        let columns = vec![Size::Fixed(Extent::Strip), Size::Fill(1), Size::Hug];
        let rows = vec![Size::Fixed(Extent::Row), Size::Fill(1)];
        let cells = vec![
            cell(0, 0, named("a", Extent::Row)),
            cell(1, 0, named("b", Extent::Row)),
            cell(2, 0, dial()),
            cell(0, 1, named("wide", Extent::Row)).spanning(3, 1),
        ];
        let laid_out = grid(columns, rows, Space::Sm, cells);
        let within = rect(0.0, 0.0, 300.0, 100.0);
        assert_eq!(
            rects(&laid_out, within, 1.0),
            [
                ("a".to_owned(), rect(0.0, 0.0, 64.0, 20.0)),
                ("b".to_owned(), rect(68.0, 0.0, 192.0, 20.0)),
                ("dial".to_owned(), rect(264.0, 0.0, 36.0, 20.0)),
                ("wide".to_owned(), rect(0.0, 24.0, 300.0, 76.0)),
            ]
        );
    }

    #[test]
    fn a_hugging_track_hugs_the_cells_in_it_alone_and_a_cell_spanning_it_takes_what_is_left() {
        let hugging = vec![Size::Hug, Size::Hug];
        let rows = vec![Size::Fixed(Extent::Row), Size::Fixed(Extent::Row)];
        let cells = vec![
            cell(0, 0, label("ab")),
            cell(1, 0, label("cd")),
            cell(0, 1, label("a much longer line")).spanning(2, 1),
        ];
        let laid_out = grid(hugging, rows, Space::Sm, cells);
        let metrics = crate::testing::metrics(1.0);
        let pair = metrics
            .font(false)
            .width("ab", metrics.length(TextSize::Body));
        let gap = metrics.length(Space::Sm);
        let widths: Vec<(String, f32, f32)> = rects(&laid_out, rect(0.0, 0.0, 400.0, 100.0), 1.0)
            .into_iter()
            .map(|(name, rect)| (name, rect.x, rect.w))
            .collect();
        assert_eq!(
            widths,
            [
                ("ab".to_owned(), 0.0, pair),
                ("cd".to_owned(), pair + gap, pair),
                ("a much longer line".to_owned(), 0.0, 2.0 * pair + gap),
            ]
        );
    }

    #[test]
    fn a_docked_edge_is_never_longer_than_the_room_it_is_docked_in() {
        let screen = dock(
            vec![docked(Edge::Top, named("tall", Extent::Strip))],
            named("centre", Extent::Row),
        );
        assert_eq!(
            rects(&screen, rect(0.0, 0.0, 100.0, 40.0), 1.0),
            [
                ("tall".to_owned(), rect(0.0, 0.0, 100.0, 40.0)),
                ("centre".to_owned(), rect(0.0, 40.0, 100.0, 0.0)),
            ]
        );
    }

    fn lanes(count: usize, first: u32) -> Node {
        let lane = |at: usize| named(&format!("lane {at}"), Extent::Lane);
        scroll(
            LANES,
            Axis::Down,
            first,
            Space::None,
            (0..count).map(lane).collect(),
        )
    }

    #[test]
    fn a_scroll_shows_its_children_from_the_first_as_far_as_there_is_room_and_says_so() {
        let within = rect(0.0, 0.0, 100.0, 100.0);
        let ten = lanes(10, 2);
        let (named, scrolled) = laid(&ten, within, 1.0);
        let shown: Vec<(String, f32, Rect)> = named
            .into_iter()
            .map(|(name, placed)| (name, placed.rect.y, placed.clip))
            .collect();
        assert_eq!(
            shown,
            [
                ("lane 2".to_owned(), 0.0, within),
                ("lane 3".to_owned(), 36.0, within),
                ("lane 4".to_owned(), 72.0, within),
            ]
        );
        let report = Scrolled {
            tile: None,
            key: LANES,
            first: 2,
            whole: 2,
            total: 10,
            furthest: 8,
        };
        assert_eq!(scrolled, [report]);
    }

    #[test]
    fn a_scroll_never_leaves_room_empty_that_earlier_children_could_fill() {
        let within = rect(0.0, 0.0, 100.0, 100.0);
        for asked in [8, 9, 50] {
            let ten = lanes(10, asked);
            let (named, scrolled) = laid(&ten, within, 1.0);
            let names: Vec<String> = named.into_iter().map(|(name, _)| name).collect();
            assert_eq!(names, ["lane 8", "lane 9"], "asked for {asked}");
            assert_eq!((scrolled[0].first, scrolled[0].whole), (8, 2));
        }
        let two = lanes(2, 1);
        let (named, scrolled) = laid(&two, within, 1.0);
        assert_eq!(named.len(), 2);
        assert_eq!(scrolled[0].first, 0);
    }

    #[test]
    fn a_scroll_draws_its_bar_only_when_it_can_move_holds_the_thumb_least_and_tracks_first() {
        let metrics = crate::testing::metrics(1.0);
        let scroll_bar = |node: &Node, within: Rect| {
            arrange(node, within, Layer::Base, &metrics)
                .placed
                .into_iter()
                .find_map(|placed| placed.scrolling)
                .expect("a scroll")
        };

        // A single lane taller than the room still cannot scroll (furthest == 0), so no
        // dead scrollbar is laid out.
        let one = lanes(1, 0);
        let tight = scroll_bar(&one, rect(0.0, 0.0, 200.0, 20.0));
        assert_eq!(
            (
                tight.report.whole,
                tight.report.total,
                tight.report.furthest
            ),
            (0, 1, 0)
        );
        assert_eq!(tight.bar, None);

        // With many children, the thumb never shrinks below ThumbLeast and travels from
        // the track's start at first = 0 through the midpoint to its end at furthest.
        let within = rect(0.0, 0.0, 200.0, 100.0);
        let least = metrics.length(Length::ThumbLeast);
        let at_start = scroll_bar(&lanes(100, 0), within);
        let furthest = at_start.report.furthest;
        assert!(furthest > 0);
        let start_bar = at_start.bar.expect("scrollbar at start");
        assert_eq!(start_bar.thumb.h, least);
        assert_eq!(start_bar.thumb.y, start_bar.track.y);

        let mid_first = furthest / 2;
        let mid_bar = scroll_bar(&lanes(100, mid_first), within)
            .bar
            .expect("scrollbar in middle");
        let expected_mid =
            start_bar.track.y + start_bar.travel * mid_first as f32 / furthest as f32;
        assert!((mid_bar.thumb.y - expected_mid).abs() < 1e-4);

        let end_bar = scroll_bar(&lanes(100, furthest), within)
            .bar
            .expect("scrollbar at end");
        assert!(
            ((end_bar.thumb.y + end_bar.thumb.h) - (end_bar.track.y + end_bar.track.h)).abs()
                < 1e-4
        );
    }

    #[test]
    fn layers_lie_in_one_place_and_a_floating_node_is_painted_over_the_tiles() {
        let stacked = layers(vec![
            named("under", Extent::Row),
            column(Space::None, vec![named("over", Extent::Row)]).floating(),
            named("after", Extent::Row),
        ]);
        let within = rect(0.0, 0.0, 100.0, 50.0);
        let (named, _) = laid(&stacked, within, 1.0);
        let found: Vec<(String, Layer)> = named
            .iter()
            .map(|(name, placed)| (name.clone(), placed.layer))
            .collect();
        assert_eq!(
            found,
            [
                ("under".to_owned(), Layer::Base),
                ("over".to_owned(), Layer::Float),
                ("after".to_owned(), Layer::Base),
            ]
        );
        assert_eq!(named[0].1.rect, within);
        assert_eq!(named[2].1.rect, within);
    }

    #[test]
    fn nothing_is_painted_lower_than_what_holds_it() {
        let metrics = crate::testing::metrics(1.0);
        let sheet = column(Space::None, vec![named("a", Extent::Row).floating()]);
        let within = rect(0.0, 0.0, 100.0, 50.0);
        let laid = arrange(&sheet, within, Layer::Overlay, &metrics);
        assert!(laid
            .placed
            .iter()
            .all(|placed| placed.layer == Layer::Overlay));
    }

    #[test]
    fn a_placed_node_is_as_large_as_what_it_holds_and_lies_where_it_is_aligned() {
        let within = rect(0.0, 0.0, 100.0, 100.0);
        let corner = place(Align::Centre, Align::End, dial());
        assert_eq!(
            rects(&corner, within, 1.0),
            [("dial".to_owned(), rect(32.0, 64.0, 36.0, 36.0))]
        );

        let metrics = crate::testing::metrics(1.0);
        let size = metrics.length(cadence_view::layout::TextSize::Body);
        let (width, line) = (
            metrics.font(false).width("Tempo", size),
            metrics.font(false).line(size),
        );
        let sheet = column(Space::None, vec![label("Tempo"), label("Key")]).padded(Space::Md);
        let within = rect(0.0, 0.0, 400.0, 300.0);
        let (named, _) = laid(&sheet, within, 1.0);
        assert_eq!(named[0].1.rect.w, 384.0);
        let centred = place(Align::Centre, Align::Centre, sheet);
        let (named, _) = laid(&centred, within, 1.0);
        let tempo = named[0].1.rect;
        let (w, h) = (width + 16.0, 2.0 * line + 16.0);
        assert_eq!(
            tempo,
            rect(
                (400.0 - w) / 2.0 + 8.0,
                (300.0 - h) / 2.0 + 8.0,
                width,
                line
            )
        );
    }

    #[test]
    fn a_tile_puts_its_header_above_its_body_inside_its_rim_and_holds_both_there() {
        let id = TileId::new(3);
        let shown = tile(id, named("header", Extent::Row), named("body", Extent::Row));
        let within = rect(6.0, 60.0, 400.0, 300.0);
        let (named, _) = laid(&shown, within, 1.0);
        let found: Vec<(String, Rect, Option<TileId>, Rect)> = named
            .into_iter()
            .map(|(name, placed)| (name, placed.rect, placed.tile, placed.clip))
            .collect();
        let inside = rect(7.5, 61.5, 397.0, 297.0);
        let header = rect(7.5, 61.5, 397.0, 26.0);
        let body = rect(7.5, 87.5, 397.0, 271.0);
        assert_eq!(
            found,
            [
                ("header".to_owned(), header, Some(id), inside),
                ("body".to_owned(), body, Some(id), inside),
            ]
        );
    }

    fn time() -> cadence_view::score::Time {
        cadence_view::score::Time {
            window: cadence_view::score::Window::from_start(std::num::NonZeroU64::MIN),
            bars: Vec::new(),
            end: 0,
            playhead: None,
        }
    }

    #[test]
    fn fills_held_by_their_bounds_are_resolved_in_rounds_as_a_browser_resolves_a_row() {
        // Shared evenly, `a` would be held to its most and `b` to its least. The least
        // adds more than the most holds back, so only `b` keeps its bound, and `a`
        // takes what is left: nothing.
        let held = row(
            Space::None,
            vec![
                label("a").fill(1).at_most(Extent::Meter),
                label("b").fill(1).at_least(Extent::RailLeast),
            ],
        );
        assert_eq!(
            rects(&held, rect(0.0, 0.0, 124.0, 20.0), 1.0),
            [
                ("a".to_owned(), rect(0.0, 0.0, 0.0, 20.0)),
                ("b".to_owned(), rect(0.0, 0.0, 124.0, 20.0)),
            ]
        );

        // Both are held to their most, a crisp three points, 6.8 points apart at 0.85.
        let thin = column(
            Space::Md,
            vec![
                label("t").fill(1).at_most(Extent::Stripe),
                label("r").fill(3).at_most(Extent::Stripe),
            ],
        );
        let room = rect(0.0, 0.0, 100.0, 25.24);
        let laid: Vec<(String, f32, f32)> = rects(&thin, room, 0.85)
            .into_iter()
            .map(|(name, rect)| (name, rect.y, rect.h))
            .collect();
        assert_eq!(
            laid,
            [("t".to_owned(), 0.0, 3.0), ("r".to_owned(), 9.8, 3.0)]
        );

        // A leaf pointed at is held to no less than the target, 17 points at 0.85, so
        // the most it is given is never less than that.
        let pointed = column(
            Space::Md,
            vec![
                timeline(cadence_view::score::Timeline(time()))
                    .fill(1)
                    .at_most(Extent::Stripe),
                ruler(cadence_view::score::Ruler(time()))
                    .fill(3)
                    .at_most(Extent::Stripe),
            ],
        );
        let laid: Vec<(String, f32, f32)> = rects(&pointed, room, 0.85)
            .into_iter()
            .map(|(name, rect)| (name, rect.y, rect.h))
            .collect();
        assert_eq!(
            laid,
            [
                ("timeline".to_owned(), 0.0, 17.0),
                ("ruler".to_owned(), 23.8, 17.0)
            ]
        );
    }

    #[test]
    fn padding_is_held_to_half_the_room_it_pads() {
        let padded = column(Space::None, vec![label("in").fill(1)]).padded(Space::Lg);
        assert_eq!(
            rects(&padded, rect(0.0, 0.0, 10.0, 16.0), 1.0),
            [("in".to_owned(), rect(5.0, 8.0, 0.0, 0.0))]
        );
    }

    /// Where the dial lies, and where it can be pointed at.
    fn dial_in(node: &Node, within: Rect) -> Option<(Rect, Rect)> {
        let (named, _) = laid(node, within, 1.0);
        let mut dials = named.into_iter().filter(|(name, _)| name == "dial");
        dials.next().map(|(_, placed)| (placed.rect, placed.bound))
    }

    #[test]
    fn a_leaf_pointed_at_is_never_smaller_than_the_target_either_way_in_any_container() {
        let within = rect(0.0, 0.0, 400.0, 12.0);

        // In a row twelve points high, the dial lies over twenty, centred, and is
        // pointed at only within the row.
        let in_row = row(Space::None, vec![dial()]);
        let room = rect(0.0, 0.0, 36.0, 12.0);
        assert_eq!(
            dial_in(&in_row, within),
            Some((rect(0.0, -4.0, 36.0, 20.0), room))
        );

        // Where it may be shed, it leaves instead.
        let shed = row(Space::None, vec![label("name").hug(), dial().shed(0)]);
        assert_eq!(dial_in(&shed, within), None);

        // A column, a dock, a grid and a placed node hold it to the target the same way.
        let narrow = rect(0.0, 0.0, 10.0, 100.0);
        let in_column = column(Space::None, vec![dial()]);
        assert_eq!(
            dial_in(&in_column, narrow),
            Some((rect(-5.0, 0.0, 20.0, 36.0), rect(0.0, 0.0, 10.0, 36.0)))
        );
        let low = rect(0.0, 0.0, 400.0, 10.0);
        let in_dock = dock(vec![docked(Edge::Top, dial())], blank());
        assert_eq!(
            dial_in(&in_dock, low),
            Some((rect(0.0, -5.0, 400.0, 20.0), rect(0.0, 0.0, 400.0, 10.0)))
        );
        let tracks = vec![Size::Fixed(Extent::Meter)];
        let in_grid = grid(
            tracks.clone(),
            tracks,
            Space::None,
            vec![cell(0, 0, dial())],
        );
        let square = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(
            dial_in(&in_grid, square),
            Some((rect(-6.0, -6.0, 20.0, 20.0), rect(0.0, 0.0, 8.0, 8.0)))
        );
        let in_place = place(Align::Start, Align::Start, dial());
        assert_eq!(
            dial_in(&in_place, rect(0.0, 0.0, 10.0, 10.0)),
            Some((rect(-5.0, -5.0, 20.0, 20.0), rect(0.0, 0.0, 10.0, 10.0)))
        );

        // Where a pointed leaf may be shed, any container smaller than the target drops it.
        let shed_dock = dock(vec![docked(Edge::Top, dial().shed(0))], blank());
        assert_eq!(dial_in(&shed_dock, low), None);
        let shed_grid = grid(
            vec![Size::Fixed(Extent::Meter)],
            vec![Size::Fixed(Extent::Meter)],
            Space::None,
            vec![cell(0, 0, dial().shed(0))],
        );
        assert_eq!(dial_in(&shed_grid, square), None);
        let shed_place = place(Align::Start, Align::Start, dial().shed(0));
        assert_eq!(dial_in(&shed_place, rect(0.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn a_node_is_pointed_at_only_within_every_room_around_it_and_painted_where_a_tile_clips() {
        // A dial too large for its column runs into the label beside it, but is pointed
        // at only within the column, inside the tile.
        let id = TileId::new(1);
        let body = row(
            Space::None,
            vec![
                column(Space::None, vec![dial()]).fixed(Extent::Meter),
                label("beside").fill(1),
            ],
        );
        let tiled = tile(id, blank(), body);
        let within = rect(0.0, 0.0, 400.0, 300.0);
        let parts = TileParts::of(within, &crate::testing::metrics(1.0));
        let (named, _) = laid(&tiled, within, 1.0);
        let found = |name: &str| {
            let placed = named.iter().find(|(named, _)| named == name);
            placed.map(|(_, placed)| (placed.rect, placed.bound, placed.clip))
        };
        let column = Rect {
            w: 8.0,
            h: 36.0,
            ..parts.body
        };
        let dial = Rect {
            x: column.x - 6.0,
            w: 20.0,
            ..column
        };
        assert_eq!(found("dial"), Some((dial, column, parts.inside)));
        let beside = Rect {
            x: column.x + 8.0,
            w: parts.body.w - 8.0,
            ..parts.body
        };
        assert_eq!(found("beside"), Some((beside, beside, parts.inside)));
    }

    #[test]
    fn nested_hugging_nodes_are_measured_once_each_way_at_any_depth() {
        let metrics = crate::testing::metrics(1.0);
        let pad = metrics.length(Space::Xs);
        let leaf = metrics
            .font(false)
            .width("x", metrics.length(TextSize::Body));
        for depth in [8usize, 16, 32, 64] {
            let mut tree = label("x").hug();
            for _ in 0..depth {
                tree = row(Space::None, vec![tree]).hug().padded_across(Space::Xs);
            }
            let within = rect(0.0, 0.0, 2000.0, 100.0);
            let mut arranger = Arranger {
                metrics: &metrics,
                laid: Laid { placed: Vec::new() },
                measured: RefCell::default(),
                measures: std::cell::Cell::new(0),
            };
            let around = Around {
                tile: None,
                clip: within,
                bound: within,
                layer: Layer::Base,
            };
            arranger.place(&tree, within, around);
            let expected_width = leaf + 2.0 * pad * depth as f32;
            let outer = arranger.laid.placed[0].rect;
            assert_eq!(outer, within);
            let inner = arranger.laid.placed[1].rect;
            assert!(
                (inner.w - (expected_width - 2.0 * pad)).abs() < 1e-3,
                "depth {depth}: {inner:?} vs {expected_width}"
            );
            // Each nested hugging child plus the leaf is measured once along the
            // row axis (strictly linear in depth, never quadratic).
            assert_eq!(arranger.measures.get(), depth, "depth {depth}");
        }
    }
}
