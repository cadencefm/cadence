//! How a view is arranged, said without numbers.
//!
//! A widget's view function returns a tree of [`Node`]s. Whatever lays the frame out
//! gives every node a rectangle. Nothing here accepts a length, so a lens cannot write
//! one: sizes are names from the design system, and room is shared by rule.
//!
//! Containers arrange: a row or a column shares its room along one axis, a dock puts
//! nodes along the edges of a centre, a grid lays cells in tracks, a scroll shows what
//! has room from a child onward, layers lie in one place one over another, a place
//! puts a node smaller than its room somewhere in it, and a tile is one of the
//! workspace's tiles under its header. Everything else is a [`Leaf`]: something shown.

use crate::frame::TileId;
use crate::leaf::{Button, ControlView, Hue, Label, Meter};
use crate::score::{LaneView, Ruler, Timeline};

/// A distance from the design system's spacing scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    None,
    Xs,
    Sm,
    Md,
    Lg,
    /// Between one tile and the next, and around them all.
    Tile,
}

/// A named length from the design system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    /// A line of controls or of text.
    Row,
    /// Each of the studio header's two rows.
    HeaderRow,
    /// The studio footer.
    FooterRow,
    /// The bar across the top of a tile.
    TileHeader,
    /// A timeline's bar ruler.
    Ruler,
    /// A lane of the Score.
    Lane,
    /// The narrowest a rail beside a canvas is.
    RailLeast,
    /// The widest a rail beside a canvas is.
    RailMost,
    /// A stripe of colour along an edge, which stays crisp at every scale.
    Stripe,
    Dial,
    Meter,
    /// A mixer strip.
    Strip,
}

/// A size of text, from the design system's ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSize {
    Title,
    Body,
    Small,
    Caption,
    Micro,
    Nano,
}

/// A named part of the room a node's container has along its axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    /// A rail beside a canvas: the Score's lane gutter.
    Rail,
}

/// How much room a node takes along the axis of the row, column, scroll or dock edge
/// that arranges it. Across that axis it is given all the room there is. In a grid it
/// is given its cell, and in layers the whole room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Fixed(Extent),
    /// As much as its content needs.
    Hug,
    /// A named part of the room its container has.
    Share(Share),
    /// A share of what the others leave, by weight.
    Fill(u8),
}

/// The least and the most room a node is given along its container's axis, whatever
/// its size asks for. A node is given at least its least while there is room for it,
/// and what one that fills cannot take goes to the others that fill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub least: Option<Extent>,
    pub most: Option<Extent>,
}

/// The room a node leaves inside its edges around what it holds: as much at each end
/// across, and as much at each end down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pad {
    pub across: Space,
    pub down: Space,
}

impl Pad {
    pub const NONE: Self = Self {
        across: Space::None,
        down: Space::None,
    };
}

/// How a node stands out from its surroundings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Selected,
    /// On the raised surface of a bar or a header.
    Raised,
    /// A sheet floating over everything.
    Glass,
}

/// Which of the screen's layers a node is painted on. A node is never painted lower
/// than what holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lift {
    /// With the tiles.
    Base,
    /// Over every tile: a badge, a callout, a dragged thing.
    Float,
}

/// One of the two directions a container arranges along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Across,
    Down,
}

/// Where something smaller than its room lies in it along one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Centre,
    End,
}

pub struct Node {
    pub size: Size,
    pub bounds: Bounds,
    pub pad: Pad,
    /// When room runs out, nodes leave in ascending order. One with no order stays.
    pub shed: Option<u8>,
    pub tone: Tone,
    pub lift: Lift,
    pub content: Content,
}

pub enum Content {
    Row(Stack),
    Column(Stack),
    Dock(Dock),
    Grid(Grid),
    Scroll(Scroll),
    /// Children lying in one place, each painted over those before it.
    Layers(Vec<Node>),
    Place(Place),
    Tile(Tile),
    Leaf(Leaf),
}

/// Something shown. Each kind has one painter, whichever lens shows it.
pub enum Leaf {
    /// Room and nothing in it.
    Blank,
    Label(Label),
    /// A band of a lane's colour.
    Stripe(Hue),
    Button(Button),
    Control(ControlView),
    Meter(Meter),
    Ruler(Ruler),
    Timeline(Timeline),
    Lane(LaneView),
}

/// Children one after another along an axis.
pub struct Stack {
    pub gap: Space,
    pub children: Vec<Node>,
}

/// An edge of a dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// A node along one edge of what a dock has left.
pub struct Docked {
    pub edge: Edge,
    pub node: Node,
}

/// Nodes along the edges of a centre. Each docked node in turn takes the room its size
/// asks for at its edge of what the ones before it left, and spans that across; the
/// centre takes the rest.
pub struct Dock {
    pub edges: Vec<Docked>,
    pub centre: Box<Node>,
}

/// One node of a grid, lying over one or more tracks each way.
pub struct Cell {
    pub column: u16,
    pub row: u16,
    pub columns: u16,
    pub rows: u16,
    pub node: Node,
}

/// Columns and rows of cells. Each track is sized as a child of a row or a column is,
/// a track that hugs being as large as the largest cell that lies in it alone. Cells
/// may lie over one another, and are painted in order.
pub struct Grid {
    pub columns: Vec<Size>,
    pub rows: Vec<Size>,
    pub gap: Space,
    pub cells: Vec<Cell>,
}

/// Tells one scroll of a lens from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScrollKey(pub u16);

/// Children along an axis, shown from one of them onward as far as there is room. Each
/// child takes the room its size asks for: there is nothing spare to fill. A scroll
/// never leaves room empty at its end that children before `first` could have filled,
/// and says what it found room for ([`crate::frame::Scrolled`]).
pub struct Scroll {
    pub key: ScrollKey,
    pub along: Axis,
    /// The child shown first.
    pub first: u32,
    pub stack: Stack,
}

/// A node in a room that may be larger than it, as large each way as what it holds,
/// and lying where it is aligned.
pub struct Place {
    pub across: Align,
    pub down: Align,
    pub child: Box<Node>,
}

/// One tile of the workspace: its header, and its body under it.
pub struct Tile {
    pub id: TileId,
    pub header: Box<Node>,
    pub body: Box<Node>,
}

fn node(size: Size, content: Content) -> Node {
    Node {
        size,
        bounds: Bounds::default(),
        pad: Pad::NONE,
        shed: None,
        tone: Tone::Plain,
        lift: Lift::Base,
        content,
    }
}

fn stack(gap: Space, children: Vec<Node>) -> Stack {
    Stack { gap, children }
}

pub fn row(gap: Space, children: Vec<Node>) -> Node {
    node(Size::Fill(1), Content::Row(stack(gap, children)))
}

pub fn column(gap: Space, children: Vec<Node>) -> Node {
    node(Size::Fill(1), Content::Column(stack(gap, children)))
}

pub fn dock(edges: Vec<Docked>, centre: Node) -> Node {
    let centre = Box::new(centre);
    node(Size::Fill(1), Content::Dock(Dock { edges, centre }))
}

/// A node docked at an edge.
pub fn docked(edge: Edge, node: Node) -> Docked {
    Docked { edge, node }
}

pub fn grid(columns: Vec<Size>, rows: Vec<Size>, gap: Space, cells: Vec<Cell>) -> Node {
    let grid = Grid {
        columns,
        rows,
        gap,
        cells,
    };
    node(Size::Fill(1), Content::Grid(grid))
}

/// A cell lying in one column and one row.
pub fn cell(column: u16, row: u16, node: Node) -> Cell {
    Cell {
        column,
        row,
        columns: 1,
        rows: 1,
        node,
    }
}

impl Cell {
    /// Has the cell lie over so many columns and rows from its own.
    pub fn spanning(mut self, columns: u16, rows: u16) -> Self {
        self.columns = columns;
        self.rows = rows;
        self
    }
}

pub fn scroll(key: ScrollKey, along: Axis, first: u32, gap: Space, children: Vec<Node>) -> Node {
    let scroll = Scroll {
        key,
        along,
        first,
        stack: stack(gap, children),
    };
    node(Size::Fill(1), Content::Scroll(scroll))
}

pub fn layers(children: Vec<Node>) -> Node {
    node(Size::Fill(1), Content::Layers(children))
}

pub fn place(across: Align, down: Align, child: Node) -> Node {
    let child = Box::new(child);
    node(
        Size::Fill(1),
        Content::Place(Place {
            across,
            down,
            child,
        }),
    )
}

pub fn tile(id: TileId, header: Node, body: Node) -> Node {
    let (header, body) = (Box::new(header), Box::new(body));
    node(Size::Fill(1), Content::Tile(Tile { id, header, body }))
}

/// Room with nothing in it.
pub fn blank() -> Node {
    node(Size::Fill(1), Content::Leaf(Leaf::Blank))
}

/// A line of body text.
pub fn label(text: impl Into<String>) -> Node {
    self::text(Label::new(text))
}

/// A line of text set as `label` says.
pub fn text(label: Label) -> Node {
    node(Size::Hug, Content::Leaf(Leaf::Label(label)))
}

pub fn control(view: ControlView) -> Node {
    node(
        Size::Fixed(Extent::Dial),
        Content::Leaf(Leaf::Control(view)),
    )
}

pub fn meter(level: f32) -> Node {
    let meter = Meter { level };
    node(
        Size::Fixed(Extent::Meter),
        Content::Leaf(Leaf::Meter(meter)),
    )
}

pub fn stripe(hue: Hue) -> Node {
    node(
        Size::Fixed(Extent::Stripe),
        Content::Leaf(Leaf::Stripe(hue)),
    )
}

pub fn button(button: Button) -> Node {
    node(Size::Hug, Content::Leaf(Leaf::Button(button)))
}

pub fn ruler(ruler: Ruler) -> Node {
    node(Size::Fill(1), Content::Leaf(Leaf::Ruler(ruler)))
}

pub fn timeline(timeline: Timeline) -> Node {
    node(Size::Fill(1), Content::Leaf(Leaf::Timeline(timeline)))
}

pub fn lane(view: LaneView) -> Node {
    node(Size::Fill(1), Content::Leaf(Leaf::Lane(view)))
}

impl Node {
    pub fn hug(mut self) -> Self {
        self.size = Size::Hug;
        self
    }

    pub fn fill(mut self, weight: u8) -> Self {
        self.size = Size::Fill(weight);
        self
    }

    pub fn fixed(mut self, extent: Extent) -> Self {
        self.size = Size::Fixed(extent);
        self
    }

    pub fn share(mut self, share: Share) -> Self {
        self.size = Size::Share(share);
        self
    }

    /// Holds the room the node is given between `least` and `most`.
    pub fn within(mut self, least: Extent, most: Extent) -> Self {
        self.bounds = Bounds {
            least: Some(least),
            most: Some(most),
        };
        self
    }

    pub fn at_least(mut self, least: Extent) -> Self {
        self.bounds.least = Some(least);
        self
    }

    pub fn at_most(mut self, most: Extent) -> Self {
        self.bounds.most = Some(most);
        self
    }

    pub fn shed(mut self, order: u8) -> Self {
        self.shed = Some(order);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.tone = if selected {
            Tone::Selected
        } else {
            Tone::Plain
        };
        self
    }

    pub fn raised(mut self) -> Self {
        self.tone = Tone::Raised;
        self
    }

    pub fn glass(mut self) -> Self {
        self.tone = Tone::Glass;
        self
    }

    /// Paints the node over every tile.
    pub fn floating(mut self) -> Self {
        self.lift = Lift::Float;
        self
    }

    /// Sets the room the node leaves inside every edge around what it holds.
    pub fn padded(mut self, pad: Space) -> Self {
        self.pad = Pad {
            across: pad,
            down: pad,
        };
        self
    }

    /// Sets the room the node leaves inside its left and right edges.
    pub fn padded_across(mut self, pad: Space) -> Self {
        self.pad.across = pad;
        self
    }

    /// Sets the room the node leaves inside its top and bottom edges.
    pub fn padded_down(mut self, pad: Space) -> Self {
        self.pad.down = pad;
        self
    }
}
