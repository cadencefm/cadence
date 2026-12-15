//! How a view is arranged, said without numbers.
//!
//! A widget's view function returns a tree of [`Node`]s. Whatever lays the frame out
//! gives every node a rectangle. Nothing here accepts a length, so a lens cannot write
//! one: sizes are names from the design system, and room is shared by rule.

use crate::frame::{ControlView, ScoreCanvas, TileId};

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

/// How much room a node takes along its container's axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Fixed(Extent),
    /// As much as its content needs.
    Hug,
    /// A share of what the others leave, by weight.
    Fill(u8),
}

/// How a node stands out from its surroundings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Selected,
}

pub struct Node {
    pub size: Size,
    /// When room runs out, nodes leave in ascending order. One with no order stays.
    pub shed: Option<u8>,
    pub tone: Tone,
    pub content: Content,
}

pub enum Content {
    Row(Stack),
    Column(Stack),
    /// One tile of the workspace. Splits are rows and columns of these.
    Tile(TileId, Box<Node>),
    Label(String),
    Control(ControlView),
    Meter {
        level: f32,
    },
    /// Drawing that maps musical coordinates itself.
    Score(ScoreCanvas),
}

pub struct Stack {
    pub gap: Space,
    pub pad: Space,
    pub children: Vec<Node>,
}

fn node(size: Size, content: Content) -> Node {
    Node {
        size,
        shed: None,
        tone: Tone::Plain,
        content,
    }
}

pub fn row(gap: Space, children: Vec<Node>) -> Node {
    let pad = Space::None;
    node(Size::Fill(1), Content::Row(Stack { gap, pad, children }))
}

pub fn column(gap: Space, children: Vec<Node>) -> Node {
    let pad = Space::None;
    node(Size::Fill(1), Content::Column(Stack { gap, pad, children }))
}

pub fn tile(id: TileId, child: Node) -> Node {
    node(Size::Fill(1), Content::Tile(id, Box::new(child)))
}

pub fn label(text: impl Into<String>) -> Node {
    node(Size::Hug, Content::Label(text.into()))
}

pub fn control(view: ControlView) -> Node {
    node(Size::Fixed(Extent::Dial), Content::Control(view))
}

pub fn meter(level: f32) -> Node {
    node(Size::Fixed(Extent::Meter), Content::Meter { level })
}

pub fn score(canvas: ScoreCanvas) -> Node {
    node(Size::Fill(1), Content::Score(canvas))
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

    /// Sets the room a row or a column leaves around its children.
    pub fn padded(mut self, pad: Space) -> Self {
        if let Content::Row(stack) | Content::Column(stack) = &mut self.content {
            stack.pad = pad;
        }
        self
    }
}
