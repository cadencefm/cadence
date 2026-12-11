//! Binary Split Tree (BSP) tiled workspace layout.
//!
//! Pure data with zero knowledge of the session or pixel dimensions, so all tiling
//! operations (`split`, `close`, `resize`, `dock`/`swap`, `pin`/`follow`, `presets`,
//! and spatial directional focus) are verified independently of rendering.
use crate::state::RackUiState;
use cadence_core::material::Id;
use cadence_core::mixer::RackRef;

/// Minimum allowed fraction for either child of a split node.
pub const MIN_SPLIT_RATIO: f32 = 0.08;
/// Maximum allowed fraction for either child of a split node.
pub const MAX_SPLIT_RATIO: f32 = 0.92;
/// Maximum number of tiles allowed simultaneously in one workspace.
pub const MAX_TILES: usize = 12;

/// Stable identifier for one tiled lens leaf inside [`Layout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileId(pub u32);

/// Stable identifier for one internal split divider inside [`Layout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SplitId(pub u32);

/// Orientation of an internal split node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitAxis {
    /// Side-by-side (`first` left, `second` right).
    Horizontal,
    /// Stacked (`first` top, `second` bottom).
    Vertical,
}

/// Target edge or swap zone when dragging one tile header onto another tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropZone {
    Left,
    Right,
    Top,
    Bottom,
    Swap,
}

impl DropZone {
    /// Label displayed inside the translucent auto-snap preview overlay.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "SNAP LEFT",
            Self::Right => "SNAP RIGHT",
            Self::Top => "SNAP TOP",
            Self::Bottom => "SNAP BOTTOM",
            Self::Swap => "SWAP TILES",
        }
    }
}

/// Curated one-click tiled workspace presets surfaced in the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkspacePreset {
    Compose,
    SoundDesign,
    Mix,
    SongMap,
}

impl WorkspacePreset {
    pub const ALL: [Self; 4] = [Self::Compose, Self::SoundDesign, Self::Mix, Self::SongMap];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compose => "Compose",
            Self::SoundDesign => "Sound Design",
            Self::Mix => "Mix",
            Self::SongMap => "Song Map",
        }
    }

    pub const fn index(self) -> u8 {
        match self {
            Self::Compose => 1,
            Self::SoundDesign => 2,
            Self::Mix => 3,
            Self::SongMap => 4,
        }
    }

    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            1 => Some(Self::Compose),
            2 => Some(Self::SoundDesign),
            3 => Some(Self::Mix),
            4 => Some(Self::SongMap),
            _ => None,
        }
    }
}

/// Unit-normalized `[0.0..=1.0]` tile bounds used for spatial directional focus navigation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl NormalizedRect {
    pub const UNIT: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    #[inline]
    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }

    #[inline]
    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// What a tiled lens shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeckKind {
    Arrange,
    Bank,
    Pattern,
    Orbit,
    Sample,
    Mixer,
    Output,
    Take,
    Graph,
    Midi,
    Macros,
    Rack,
    Effect,
}

impl DeckKind {
    /// Primary lens kinds offered when switching a tile's lens directly from its header.
    pub const TILE_SWITCH_KINDS: [Self; 10] = [
        Self::Arrange,
        Self::Pattern,
        Self::Orbit,
        Self::Rack,
        Self::Mixer,
        Self::Graph,
        Self::Bank,
        Self::Sample,
        Self::Macros,
        Self::Output,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Arrange => "SCORE",
            Self::Bank => "BANK",
            Self::Pattern => "MATERIAL RACK",
            Self::Orbit => "ORBIT",
            Self::Sample => "SAMPLE",
            Self::Mixer => "MIXER",
            Self::Output => "OUTPUT",
            Self::Take => "TAKE",
            Self::Graph => "GRAPH",
            Self::Midi => "DEVICES",
            Self::Macros => "MACROS",
            Self::Rack => "SOUND RACK",
            Self::Effect => "EFFECT",
        }
    }

    /// Compact title-case lens label for tile header pills and menus.
    pub const fn lens_name(self) -> &'static str {
        match self {
            Self::Arrange => "Score",
            Self::Bank => "Bank",
            Self::Pattern => "Material Rack",
            Self::Orbit => "Orbit",
            Self::Sample => "Sample",
            Self::Mixer => "Mixer",
            Self::Output => "Output",
            Self::Take => "Take",
            Self::Graph => "Song Graph",
            Self::Midi => "Devices",
            Self::Macros => "Macros",
            Self::Rack => "Sound Rack",
            Self::Effect => "Effect",
        }
    }

    /// Decks that show one object of the project.
    pub const fn is_object(self) -> bool {
        matches!(self, Self::Rack | Self::Effect | Self::Orbit)
    }

    /// Decks that take focus. Output only observes.
    pub const fn focusable(self) -> bool {
        !matches!(self, Self::Output)
    }

    /// Next primary lens kind when cycling directly from a tile header badge.
    pub fn next_switch_kind(self) -> Self {
        let idx = Self::TILE_SWITCH_KINDS
            .iter()
            .position(|&k| k == self)
            .map_or(0, |i| (i + 1) % Self::TILE_SWITCH_KINDS.len());
        Self::TILE_SWITCH_KINDS[idx]
    }
}

/// The object a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Song,
    Node(Id),
    Orbit(Option<Id>),
    Sample { rack: Id, zone: u16, module: u16 },
    Rack(RackRef),
    Effect(Id),
}

/// Active view tab inside a Material Rack tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaterialRackTab {
    #[default]
    Panel,
    Patchbay,
}

impl MaterialRackTab {
    pub const ALL: [Self; 2] = [Self::Panel, Self::Patchbay];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Panel => "Panel",
            Self::Patchbay => "Patchbay",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Panel => Self::Patchbay,
            Self::Patchbay => Self::Panel,
        }
    }
}

/// Explicit authorship scope inside a Material Rack Lens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaterialEditScope {
    /// Edit the shared `Node` definition directly.
    #[default]
    SharedSource,
    /// Edit the `Section`'s shared sheet item / node.
    SharedSection(Id),
    /// Edit strictly for one `SectionInstance` visit (propagating to all branches inside that visit).
    ThisVisit(Id),
    /// Edit placement-local step exceptions (`Placement.exceptions`).
    PlacementLocal(Id),
}

impl MaterialEditScope {
    pub(crate) fn ensure_stage_editable(self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.local_placement().is_none(),
            "Local edits affect steps only. Choose Source, Section or Visit to change a stage."
        );
        Ok(())
    }

    pub fn local_placement(self) -> Option<Id> {
        match self {
            Self::PlacementLocal(id) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn authored_stage_id(self, project: &cadence_core::material::Project, id: Id) -> Id {
        // A visit inherits the section's replacements. New overrides are keyed by
        // the original authored stage, even when the editor shows an inherited copy.
        let (visit, section) = match self {
            Self::ThisVisit(iid) => {
                let visit = project.instance(iid);
                (visit, visit.and_then(|i| project.section(i.section)))
            }
            Self::SharedSection(sid) => (None, project.section(sid)),
            Self::SharedSource | Self::PlacementLocal(_) => return id,
        };
        let bindings = visit
            .into_iter()
            .flat_map(|i| &i.node_overrides)
            .chain(section.into_iter().flat_map(|s| &s.node_overrides));
        let mut current = id;
        for _ in 0..cadence_core::material::MAX_DEPTH {
            let Some(&(source, _)) = bindings.clone().find(|&&(source, replacement)| {
                replacement == current
                    && project
                        .resolve_node_override(self.override_scope(), source)
                        .0
                        == id
            }) else {
                break;
            };
            current = source;
        }
        current
    }

    pub(crate) fn override_edit(
        self,
        target: Id,
        replacement: Option<Id>,
    ) -> anyhow::Result<cadence_core::material::Edit> {
        use cadence_core::material::Edit;
        match self {
            Self::ThisVisit(instance) => Ok(Edit::SetInstanceNodeOverride {
                instance,
                target,
                replacement,
            }),
            Self::SharedSection(section) => Ok(Edit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            }),
            _ => anyhow::bail!("Choose a visit or section to override material"),
        }
    }

    pub fn override_scope(self) -> Option<cadence_core::material::NodeOverrideScope> {
        use cadence_core::material::NodeOverrideScope;
        match self {
            Self::ThisVisit(id) => Some(NodeOverrideScope::Instance(id)),
            Self::SharedSection(id) => Some(NodeOverrideScope::Section(id)),
            Self::SharedSource | Self::PlacementLocal(_) => None,
        }
    }
}

/// A placement may recur on any number of section visits. Its identity and
/// song clock travel together when a lens follows or pins it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialOccurrence {
    pub visit: Option<Id>,
    pub lane: Id,
    pub placement: Id,
    pub song_step: u32,
}

/// Self-contained per-tile Material Rack state (owned directly by [`DeckState`] on each tile).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialRackState {
    pub tab: MaterialRackTab,
    /// Output node anchoring the upstream composition graph gathered into this Material Rack.
    /// When `None`, defaults to the tile's `Target::Node(id)`.
    pub output_node: Option<Id>,
    pub occurrence: Option<MaterialOccurrence>,
    /// Explicit authorship scope for edits made inside this Material Rack.
    pub edit_scope: MaterialEditScope,
    /// Whether the collapsible `Trace step` provenance ribbon is open.
    pub trace_open: bool,
    /// Lens-level pinned live `Placement Out` monitor strip at the bottom (default `true`).
    pub pin_output_monitor: bool,
    /// Up to 2 additional user-pinned intermediate stages monitored live in this Lens.
    pub pinned_stages: [Option<Id>; 2],
    /// Horizontal scroll offset for the top stage chip strip.
    pub strip_scroll: usize,
    /// Material Patchbay horizontal/vertical zoom and scroll.
    pub patchbay_zoom: f32,
    pub patchbay_v_zoom: f32,
    pub patchbay_col_scroll: Option<usize>,
    pub patchbay_row_scroll: Option<usize>,
}

impl Default for MaterialRackState {
    fn default() -> Self {
        Self {
            tab: MaterialRackTab::Panel,
            output_node: None,
            occurrence: None,
            edit_scope: MaterialEditScope::SharedSource,
            trace_open: false,
            pin_output_monitor: true,
            pinned_stages: [None, None],
            strip_scroll: 0,
            patchbay_zoom: 1.0,
            patchbay_v_zoom: 1.0,
            patchbay_col_scroll: None,
            patchbay_row_scroll: None,
        }
    }
}

impl MaterialRackState {
    /// Reset target-bound context when an unpinned Follow tile switches to another node,
    /// preserving the user's tab, trace toggle, and output monitor preferences.
    pub fn reset_for_retarget(&mut self) {
        self.output_node = None;
        self.occurrence = None;
        self.edit_scope = MaterialEditScope::SharedSource;
        self.pinned_stages = [None, None];
        self.strip_scroll = 0;
        self.patchbay_col_scroll = None;
        self.patchbay_row_scroll = None;
    }

    pub fn is_stage_pinned(&self, node_id: Id) -> bool {
        self.pinned_stages.contains(&Some(node_id))
    }

    pub fn toggle_stage_pin(&mut self, node_id: Id) -> bool {
        for slot in &mut self.pinned_stages {
            if *slot == Some(node_id) {
                *slot = None;
                return false;
            }
        }
        for slot in &mut self.pinned_stages {
            if slot.is_none() {
                *slot = Some(node_id);
                return true;
            }
        }
        // Replace oldest slot cleanly when 2 intermediate stages are already pinned.
        self.pinned_stages[0] = self.pinned_stages[1];
        self.pinned_stages[1] = Some(node_id);
        true
    }
}

/// Active entity shown in the Score Lens's inline contextual bottom bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScoreInlineFocus {
    #[default]
    Auto,
    Placement(Id),
    Section(Id),
    Lane(Id),
}

/// Self-contained per-tile Score Lens state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScoreLensState {
    /// Overlay the focused sibling Material Rack transform's input vs. output directly on Score.
    pub compare_transform: bool,
    /// Explicit inline contextual bottom-bar target (`Auto` follows active placement/section/lane).
    pub inline_focus: ScoreInlineFocus,
}

/// Self-contained per-tile Lens state owned directly by each [`Tile`].
///
/// Focusing another tile changes only `Layout::focus` — zero stashing or loading into global fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeckState {
    pub cursor: usize,
    pub source_cursor: usize,
    pub control_cursor: usize,
    /// Material Rack tiles: per-tile horizontal zoom (`f32::to_bits`, `0` = `1.0`).
    pub pattern_zoom_bits: u32,
    /// Material Rack tiles: per-tile vertical pitch-lane zoom (`f32::to_bits`, `0` = `1.0`).
    pub pattern_v_zoom_bits: u32,
    /// Material Rack tiles: per-tile vertical pitch scroll offset.
    pub pattern_pitch_scroll: isize,
    /// Material Rack tiles: per-tile horizontal step scroll offset.
    pub pattern_step_scroll: usize,
    /// Sound Rack tiles: self-contained tab, panel slot, zone cursor, and 2D Patchbay state.
    pub rack: RackUiState,
    /// Material Rack tiles: self-contained tab, stage chain anchor, edit scope, trace, and live monitors.
    pub material: MaterialRackState,
    /// Score tiles: Compare transform overlay and inline contextual bar focus.
    pub score: ScoreLensState,
}

impl DeckState {
    /// Reset target-bound cursors on Follow retarget while keeping user tab/monitor preferences.
    pub fn reset_for_retarget(&mut self) {
        self.cursor = 0;
        self.source_cursor = 0;
        self.control_cursor = 0;
        self.pattern_pitch_scroll = 0;
        self.pattern_step_scroll = 0;
        self.material.reset_for_retarget();
        self.rack.panel_slot = 0;
        self.rack.strip_scroll = 0;
        self.rack.zone_cursor = 0;
        self.rack.patchbay_cable_id = None;
        self.rack.patchbay_col_scroll = None;
        self.rack.patchbay_row_scroll = None;
    }
    #[inline]
    pub fn pattern_zoom(&self) -> f32 {
        if self.pattern_zoom_bits == 0 {
            1.0
        } else {
            let z = f32::from_bits(self.pattern_zoom_bits);
            if z.is_finite() && z > 0.0 {
                z
            } else {
                1.0
            }
        }
    }

    #[inline]
    pub fn pattern_v_zoom(&self) -> f32 {
        if self.pattern_v_zoom_bits == 0 {
            1.0
        } else {
            let z = f32::from_bits(self.pattern_v_zoom_bits);
            if z.is_finite() && z > 0.0 {
                z
            } else {
                1.0
            }
        }
    }

    #[inline]
    pub fn set_pattern_zoom(&mut self, zoom: f32) {
        self.pattern_zoom_bits = if zoom.is_finite() && zoom > 0.0 {
            zoom.to_bits()
        } else {
            0
        };
    }

    #[inline]
    pub fn set_pattern_v_zoom(&mut self, zoom: f32) {
        self.pattern_v_zoom_bits = if zoom.is_finite() && zoom > 0.0 {
            zoom.to_bits()
        } else {
            0
        };
    }
}

/// Semantic content payload displayed inside a [`Tile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deck {
    pub kind: DeckKind,
    pub target: Target,
    pub state: DeckState,
}

impl Deck {
    pub(crate) fn bind_placement(&mut self, at: MaterialOccurrence, output: Id, cursor: usize) {
        let target = Target::Node(output);
        if self.target != target {
            self.target = target;
            self.state.reset_for_retarget();
        }
        let material = &mut self.state.material;
        if material
            .occurrence
            .is_some_and(|old| (old.visit, old.placement) != (at.visit, at.placement))
        {
            material.edit_scope = MaterialEditScope::SharedSource;
        }
        material.occurrence = Some(at);
        material.output_node = Some(output);
        self.state.cursor = cursor;
    }

    pub fn new(kind: DeckKind, target: Target) -> Self {
        Self {
            kind,
            target,
            state: DeckState::default(),
        }
    }

    pub fn song(kind: DeckKind) -> Self {
        Self::new(kind, Target::Song)
    }

    pub fn shows(&self, kind: DeckKind, target: Target) -> bool {
        self.kind == kind && self.target == target
    }
}

/// One tiled lens leaf inside the workspace Binary Split Tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub id: TileId,
    pub deck: Deck,
    /// `false` = `Follow` (syncs with selection); `true` = `Pinned` (locked to `deck.target`).
    pub pinned: bool,
    /// Arrange tiles: whether the attached Section Form rail is expanded.
    pub show_form: bool,
}

impl Tile {
    pub fn new(id: TileId, deck: Deck, pinned: bool) -> Self {
        Self {
            id,
            deck,
            pinned,
            show_form: true,
        }
    }
}

/// Recursive Binary Split Tree node representing the tiled workspace.
#[derive(Clone, Debug, PartialEq)]
pub enum TileNode {
    Leaf(Box<Tile>),
    Split {
        id: SplitId,
        axis: SplitAxis,
        ratio: f32,
        first: Box<TileNode>,
        second: Box<TileNode>,
    },
}

impl TileNode {
    fn collect_tiles<'a>(&'a self, out: &mut Vec<&'a Tile>) {
        match self {
            Self::Leaf(t) => out.push(t),
            Self::Split { first, second, .. } => {
                first.collect_tiles(out);
                second.collect_tiles(out);
            }
        }
    }

    fn collect_ids(&self, out: &mut Vec<TileId>) {
        match self {
            Self::Leaf(t) => out.push(t.id),
            Self::Split { first, second, .. } => {
                first.collect_ids(out);
                second.collect_ids(out);
            }
        }
    }

    fn count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.count() + second.count(),
        }
    }

    fn tile(&self, id: TileId) -> Option<&Tile> {
        match self {
            Self::Leaf(t) => (t.id == id).then_some(t.as_ref()),
            Self::Split { first, second, .. } => first.tile(id).or_else(|| second.tile(id)),
        }
    }

    fn tile_mut(&mut self, id: TileId) -> Option<&mut Tile> {
        match self {
            Self::Leaf(t) => (t.id == id).then_some(t.as_mut()),
            Self::Split { first, second, .. } => first.tile_mut(id).or_else(|| second.tile_mut(id)),
        }
    }

    fn visit_leaves_mut(&mut self, f: &mut impl FnMut(&mut Tile)) {
        match self {
            Self::Leaf(t) => f(t),
            Self::Split { first, second, .. } => {
                first.visit_leaves_mut(f);
                second.visit_leaves_mut(f);
            }
        }
    }

    fn resize_split(&mut self, split_id: SplitId, ratio: f32) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split {
                id,
                ratio: r,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    *r = sanitize_ratio(ratio);
                    return true;
                }
                first.resize_split(split_id, ratio) || second.resize_split(split_id, ratio)
            }
        }
    }

    fn split_leaf(
        &mut self,
        target: TileId,
        split_id: SplitId,
        axis: SplitAxis,
        ratio: f32,
        new_tile: Tile,
        insert_first: bool,
    ) -> bool {
        match self {
            Self::Leaf(existing) if existing.id == target => {
                let old = **existing;
                let (first, second) = if insert_first {
                    (
                        Box::new(Self::Leaf(Box::new(new_tile))),
                        Box::new(Self::Leaf(Box::new(old))),
                    )
                } else {
                    (
                        Box::new(Self::Leaf(Box::new(old))),
                        Box::new(Self::Leaf(Box::new(new_tile))),
                    )
                };
                *self = Self::Split {
                    id: split_id,
                    axis,
                    ratio: sanitize_ratio(ratio),
                    first,
                    second,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, split_id, axis, ratio, new_tile, insert_first)
                    || second.split_leaf(target, split_id, axis, ratio, new_tile, insert_first)
            }
        }
    }

    /// Remove leaf `target`, lifting its sibling into the parent slot.
    /// Returns `(removed_tile, replacement_node)` — `replacement_node` is `None` only if `self` itself was `target`.
    fn remove_leaf(self, target: TileId) -> (Option<Tile>, Option<Self>) {
        match self {
            Self::Leaf(t) => {
                if t.id == target {
                    (Some(*t), None)
                } else {
                    (None, Some(Self::Leaf(t)))
                }
            }
            Self::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                let (removed_first, next_first) = first.remove_leaf(target);
                if removed_first.is_some() {
                    return match next_first {
                        Some(f) => (
                            removed_first,
                            Some(Self::Split {
                                id,
                                axis,
                                ratio,
                                first: Box::new(f),
                                second,
                            }),
                        ),
                        None => (removed_first, Some(*second)),
                    };
                }
                let first = next_first.expect("unmodified first branch must exist");
                let (removed_second, next_second) = second.remove_leaf(target);
                if removed_second.is_some() {
                    return match next_second {
                        Some(s) => (
                            removed_second,
                            Some(Self::Split {
                                id,
                                axis,
                                ratio,
                                first: Box::new(first),
                                second: Box::new(s),
                            }),
                        ),
                        None => (removed_second, Some(first)),
                    };
                }
                let second = next_second.expect("unmodified second branch must exist");
                (
                    None,
                    Some(Self::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(first),
                        second: Box::new(second),
                    }),
                )
            }
        }
    }

    fn retain_leaves(self, keep: &impl Fn(&Deck) -> bool) -> Option<Self> {
        match self {
            Self::Leaf(t) => keep(&t.deck).then_some(Self::Leaf(t)),
            Self::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                let f = first.retain_leaves(keep);
                let s = second.retain_leaves(keep);
                match (f, s) {
                    (Some(f), Some(s)) => Some(Self::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(f),
                        second: Box::new(s),
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }

    /// Compute normalized `[0.0..=1.0]` geometry for every leaf tile.
    pub fn collect_rects(&self, bounds: NormalizedRect, out: &mut Vec<(TileId, NormalizedRect)>) {
        match self {
            Self::Leaf(t) => out.push((t.id, bounds)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
                ..
            } => {
                let r = sanitize_ratio(*ratio);
                match axis {
                    SplitAxis::Horizontal => {
                        let w1 = bounds.w * r;
                        first.collect_rects(
                            NormalizedRect {
                                x: bounds.x,
                                y: bounds.y,
                                w: w1,
                                h: bounds.h,
                            },
                            out,
                        );
                        second.collect_rects(
                            NormalizedRect {
                                x: bounds.x + w1,
                                y: bounds.y,
                                w: bounds.w - w1,
                                h: bounds.h,
                            },
                            out,
                        );
                    }
                    SplitAxis::Vertical => {
                        let h1 = bounds.h * r;
                        first.collect_rects(
                            NormalizedRect {
                                x: bounds.x,
                                y: bounds.y,
                                w: bounds.w,
                                h: h1,
                            },
                            out,
                        );
                        second.collect_rects(
                            NormalizedRect {
                                x: bounds.x,
                                y: bounds.y + h1,
                                w: bounds.w,
                                h: bounds.h - h1,
                            },
                            out,
                        );
                    }
                }
            }
        }
    }
}

#[inline]
pub fn sanitize_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        0.5
    }
}

/// A direction for moving focus between tiles spatially.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// Complete BSP tiled workspace layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: TileNode,
    focus: TileId,
    zoomed: bool,
    active_preset: Option<WorkspacePreset>,
    next_tile_id: u32,
    next_split_id: u32,
}

impl Layout {
    /// Construct a single-tile workspace.
    pub fn single(deck: Deck) -> Self {
        let id = TileId(1);
        Self {
            root: TileNode::Leaf(Box::new(Tile::new(id, deck, false))),
            focus: id,
            zoomed: false,
            active_preset: None,
            next_tile_id: 2,
            next_split_id: 1,
        }
    }

    /// Build one of the 4 curated tiled workspace presets.
    pub fn from_preset(preset: WorkspacePreset, pattern: Deck, instrument: Option<Deck>) -> Self {
        let mut next_tile = 1u32;
        let mut next_split = 1u32;
        let mut mk_tile = |deck: Deck, pinned: bool, show_form: bool| {
            let id = TileId(next_tile);
            next_tile += 1;
            Tile {
                id,
                deck,
                pinned,
                show_form,
            }
        };
        let mut mk_split = |axis: SplitAxis, ratio: f32, first: TileNode, second: TileNode| {
            let id = SplitId(next_split);
            next_split += 1;
            TileNode::Split {
                id,
                axis,
                ratio: sanitize_ratio(ratio),
                first: Box::new(first),
                second: Box::new(second),
            }
        };

        let (root, focus) = match preset {
            WorkspacePreset::Compose => {
                let score = mk_tile(Deck::song(DeckKind::Arrange), true, true);
                let focus = score.id;
                let material = mk_tile(pattern, false, true);
                (
                    mk_split(
                        SplitAxis::Vertical,
                        0.46,
                        TileNode::Leaf(Box::new(score)),
                        TileNode::Leaf(Box::new(material)),
                    ),
                    focus,
                )
            }
            WorkspacePreset::SoundDesign => {
                let material = mk_tile(pattern, false, true);
                let sound = mk_tile(
                    instrument.unwrap_or_else(|| Deck::song(DeckKind::Bank)),
                    false,
                    true,
                );
                let focus = sound.id;
                (
                    mk_split(
                        SplitAxis::Horizontal,
                        0.46,
                        TileNode::Leaf(Box::new(material)),
                        TileNode::Leaf(Box::new(sound)),
                    ),
                    focus,
                )
            }
            WorkspacePreset::Mix => {
                let arrange = mk_tile(Deck::song(DeckKind::Arrange), true, true);
                let mixer = mk_tile(Deck::song(DeckKind::Mixer), false, true);
                let focus_id = mixer.id;
                let root = mk_split(
                    SplitAxis::Vertical,
                    0.38,
                    TileNode::Leaf(Box::new(arrange)),
                    TileNode::Leaf(Box::new(mixer)),
                );
                (root, focus_id)
            }
            WorkspacePreset::SongMap => {
                let graph = mk_tile(Deck::song(DeckKind::Graph), false, true);
                let pat = mk_tile(pattern, false, true);
                let score = mk_tile(Deck::song(DeckKind::Arrange), true, true);
                let focus_id = graph.id;
                let right = mk_split(
                    SplitAxis::Vertical,
                    0.52,
                    TileNode::Leaf(Box::new(score)),
                    TileNode::Leaf(Box::new(pat)),
                );
                let root = mk_split(
                    SplitAxis::Horizontal,
                    0.56,
                    TileNode::Leaf(Box::new(graph)),
                    right,
                );
                (root, focus_id)
            }
        };

        Self {
            root,
            focus,
            zoomed: false,
            active_preset: Some(preset),
            next_tile_id: next_tile,
            next_split_id: next_split,
        }
    }

    fn alloc_tile_id(&mut self) -> TileId {
        let id = TileId(self.next_tile_id);
        self.next_tile_id = self.next_tile_id.wrapping_add(1).max(1);
        id
    }

    fn alloc_split_id(&mut self) -> SplitId {
        let id = SplitId(self.next_split_id);
        self.next_split_id = self.next_split_id.wrapping_add(1).max(1);
        id
    }

    pub fn root(&self) -> &TileNode {
        &self.root
    }

    pub fn active_preset(&self) -> Option<WorkspacePreset> {
        self.active_preset
    }

    pub fn focus(&self) -> TileId {
        self.focus
    }

    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    pub fn tile_count(&self) -> usize {
        self.root.count()
    }

    pub fn tiles(&self) -> Vec<&Tile> {
        let mut out = Vec::new();
        self.root.collect_tiles(&mut out);
        out
    }

    pub fn visible(&self) -> Vec<TileId> {
        let mut out = Vec::new();
        self.root.collect_ids(&mut out);
        out
    }

    pub fn focusable(&self) -> Vec<TileId> {
        self.visible()
            .into_iter()
            .filter(|&id| self.tile(id).is_some_and(|t| t.deck.kind.focusable()))
            .collect()
    }

    fn first_focusable(&self) -> TileId {
        self.focusable()
            .first()
            .copied()
            .or_else(|| self.visible().first().copied())
            .unwrap_or(self.focus)
    }

    pub fn tile(&self, id: TileId) -> Option<&Tile> {
        self.root.tile(id)
    }

    pub fn tile_mut(&mut self, id: TileId) -> Option<&mut Tile> {
        self.root.tile_mut(id)
    }

    pub fn deck(&self, id: TileId) -> Option<&Deck> {
        self.tile(id).map(|t| &t.deck)
    }

    pub fn deck_mut(&mut self, id: TileId) -> Option<&mut Deck> {
        self.tile_mut(id).map(|t| &mut t.deck)
    }

    pub fn focused(&self) -> Option<&Deck> {
        self.deck(self.focus)
    }

    pub fn focused_mut(&mut self) -> Option<&mut Deck> {
        self.deck_mut(self.focus)
    }

    pub fn focused_tile(&self) -> Option<&Tile> {
        self.tile(self.focus)
    }

    pub fn is_pinned(&self, id: TileId) -> bool {
        self.tile(id).is_some_and(|t| t.pinned)
    }

    pub fn find(&self, kind: DeckKind, target: Target) -> Option<TileId> {
        self.tiles()
            .into_iter()
            .find(|t| t.deck.shows(kind, target))
            .map(|t| t.id)
    }

    pub fn find_kind(&self, kind: DeckKind) -> Option<TileId> {
        self.tiles()
            .into_iter()
            .find(|t| t.deck.kind == kind)
            .map(|t| t.id)
    }

    /// Authoritative active tile for `kind`: focused tile if it has `kind`, else first unpinned
    /// tile of `kind`, else first tile of `kind`.
    pub fn active_tile_id_for_kind(&self, kind: DeckKind) -> Option<TileId> {
        if self.focused().is_some_and(|d| d.kind == kind) {
            return Some(self.focus);
        }
        let tiles = self.tiles();
        tiles
            .iter()
            .find(|t| !t.pinned && t.deck.kind == kind)
            .or_else(|| tiles.iter().find(|t| t.deck.kind == kind))
            .map(|t| t.id)
    }

    /// Authoritative active object/rack tile (focused object tile, else first unpinned, else first).
    pub fn active_object_tile_id(&self) -> Option<TileId> {
        if self.focused().is_some_and(|d| d.kind.is_object()) {
            return Some(self.focus);
        }
        let tiles = self.tiles();
        tiles
            .iter()
            .find(|t| !t.pinned && t.deck.kind.is_object())
            .or_else(|| tiles.iter().find(|t| t.deck.kind.is_object()))
            .map(|t| t.id)
    }

    pub fn set_focus(&mut self, id: TileId) -> bool {
        let Some(tile) = self.tile(id) else {
            return false;
        };
        if !tile.deck.kind.focusable() {
            return false;
        }
        if self.zoomed && id != self.focus {
            self.zoomed = false;
        }
        self.focus = id;
        true
    }

    /// Split `tile_id` along `axis` and place `new_deck` in the second child.
    pub fn split_tile(
        &mut self,
        tile_id: TileId,
        axis: SplitAxis,
        new_deck: Deck,
    ) -> Option<TileId> {
        if self.tile_count() >= MAX_TILES {
            return None;
        }
        let _ = self.tile(tile_id)?;
        let new_id = self.alloc_tile_id();
        let split_id = self.alloc_split_id();
        let new_tile = Tile::new(new_id, new_deck, false);
        if !self
            .root
            .split_leaf(tile_id, split_id, axis, 0.5, new_tile, false)
        {
            return None;
        }
        self.zoomed = false;
        self.active_preset = None;
        if new_deck.kind.focusable() {
            self.focus = new_id;
        }
        Some(new_id)
    }

    /// Close `tile_id`, lifting its sibling into the parent split. Refuses to close the last tile.
    pub fn close_tile(&mut self, tile_id: TileId) -> Option<Deck> {
        if self.tile_count() <= 1 || self.tile(tile_id).is_none() {
            return None;
        }
        let placeholder = TileNode::Leaf(Box::new(Tile::new(
            TileId(0),
            Deck::song(DeckKind::Arrange),
            true,
        )));
        let root = std::mem::replace(&mut self.root, placeholder);
        let (removed, next_root) = root.remove_leaf(tile_id);
        let Some(next_root) = next_root else {
            if let Some(tile) = removed {
                self.root = TileNode::Leaf(Box::new(tile));
            }
            return None;
        };
        self.root = next_root;
        let removed = removed?;
        self.zoomed = false;
        self.active_preset = None;
        if self.focus == tile_id || self.tile(self.focus).is_none() {
            self.focus = self.first_focusable();
        }
        Some(removed.deck)
    }

    /// Close the currently focused tile.
    pub fn close_focused(&mut self) -> Option<Deck> {
        self.close_tile(self.focus)
    }

    /// Close the first tile matching `kind` (if more than one tile is open).
    pub fn close_kind(&mut self, kind: DeckKind) -> Option<Deck> {
        let id = self.find_kind(kind)?;
        let saved_preset = (kind == DeckKind::Output)
            .then_some(self.active_preset)
            .flatten();
        let closed = self.close_tile(id);
        if let Some(p) = saved_preset {
            self.active_preset = Some(p);
        }
        closed
    }

    /// Resize a mutual-edge split divider cleanly inside `[MIN_SPLIT_RATIO, MAX_SPLIT_RATIO]`.
    pub fn resize_split(&mut self, split_id: SplitId, ratio: f32) -> bool {
        let changed = self.root.resize_split(split_id, ratio);
        if changed {
            self.active_preset = None;
        }
        changed
    }

    /// Dock `src` onto `dst`'s edge (`Left`/`Right`/`Top`/`Bottom`) or `Swap` them in place.
    pub fn dock_tile(&mut self, src: TileId, dst: TileId, zone: DropZone) -> bool {
        if src == dst || self.tile(src).is_none() || self.tile(dst).is_none() {
            return false;
        }
        if zone == DropZone::Swap {
            let Some(a) = self.tile(src).copied() else {
                return false;
            };
            let Some(b) = self.tile(dst).copied() else {
                return false;
            };
            if let Some(t) = self.tile_mut(src) {
                t.deck = b.deck;
                t.pinned = b.pinned;
                t.show_form = b.show_form;
            }
            if let Some(t) = self.tile_mut(dst) {
                t.deck = a.deck;
                t.pinned = a.pinned;
                t.show_form = a.show_form;
            }
            if self.focus == src {
                self.focus = dst;
            } else if self.focus == dst {
                self.focus = src;
            }
            self.zoomed = false;
            self.active_preset = None;
            return true;
        }

        let placeholder = TileNode::Leaf(Box::new(Tile::new(
            TileId(0),
            Deck::song(DeckKind::Arrange),
            true,
        )));
        let root = std::mem::replace(&mut self.root, placeholder);
        let (removed, next_root) = root.remove_leaf(src);
        let (src_tile, mut next_root) = match (removed, next_root) {
            (Some(src_tile), Some(next_root)) => (src_tile, next_root),
            (_, Some(nr)) => {
                self.root = nr;
                return false;
            }
            (Some(tile), None) => {
                self.root = TileNode::Leaf(Box::new(tile));
                return false;
            }
            (None, None) => return false,
        };
        let split_id = self.alloc_split_id();
        let (axis, insert_first) = match zone {
            DropZone::Left => (SplitAxis::Horizontal, true),
            DropZone::Right => (SplitAxis::Horizontal, false),
            DropZone::Top => (SplitAxis::Vertical, true),
            DropZone::Bottom => (SplitAxis::Vertical, false),
            DropZone::Swap => unreachable!(),
        };
        if !next_root.split_leaf(dst, split_id, axis, 0.5, src_tile, insert_first) {
            self.root = next_root;
            return false;
        }
        self.root = next_root;
        self.zoomed = false;
        self.active_preset = None;
        if src_tile.deck.kind.focusable() {
            self.focus = src_tile.id;
        }
        true
    }

    /// Swap the `--empty` placeholder `Bank` tile in `SoundDesign` to `Rack` once the
    /// user creates their first Lane/Rack, preserving `active_preset`.
    pub fn promote_bank_placeholder_to_rack(&mut self, rack_ref: RackRef) -> bool {
        if !matches!(self.active_preset, Some(WorkspacePreset::SoundDesign)) {
            return false;
        }
        if self.find_kind(DeckKind::Rack).is_some() {
            return false;
        }
        let Some(bank_tile) = self.visible().into_iter().find(|&id| {
            self.deck(id).is_some_and(|d| d.kind == DeckKind::Bank) && !self.is_pinned(id)
        }) else {
            return false;
        };
        if let Some(tile) = self.tile_mut(bank_tile) {
            tile.deck = Deck::new(DeckKind::Rack, Target::Rack(rack_ref));
            return true;
        }
        false
    }

    /// Switch a tile's lens kind and target in place.
    pub fn set_tile_kind(&mut self, tile_id: TileId, kind: DeckKind, target: Target) -> bool {
        let Some(tile) = self.tile_mut(tile_id) else {
            return false;
        };
        tile.deck = Deck::new(kind, target);
        if kind == DeckKind::Arrange {
            tile.show_form = true;
        }
        self.active_preset = None;
        if kind.focusable() {
            self.focus = tile_id;
        } else if self.focus == tile_id {
            self.focus = self.first_focusable();
        }
        true
    }

    /// Toggle `Follow` (`false`) ↔ `Pinned` (`true`) on `tile_id`.
    ///
    /// When pinning, snapshots `live_target` (when provided) so a tile always locks onto
    /// the exact target currently displayed rather than resurrecting a stale prior target.
    pub fn toggle_pin(&mut self, tile_id: TileId, live_target: Option<Target>) -> Option<bool> {
        let tile = self.tile_mut(tile_id)?;
        tile.pinned = !tile.pinned;
        if tile.pinned {
            if let Some(target) = live_target {
                tile.deck.target = target;
            }
        }
        Some(tile.pinned)
    }

    /// Toggle the Section Form rail on an Arrange tile.
    pub fn toggle_tile_form(&mut self, tile_id: TileId) -> Option<bool> {
        let tile = self.tile_mut(tile_id)?;
        tile.show_form = !tile.show_form;
        Some(tile.show_form)
    }

    /// Ensure `deck` is visible as a pinned tile without disturbing focus (used by Output toggle).
    pub fn pin_deck(&mut self, deck: Deck) -> TileId {
        if let Some(id) = self.find(deck.kind, deck.target) {
            if let Some(t) = self.tile_mut(id) {
                t.pinned = true;
            }
            return id;
        }
        if let Some(id) = self.find_kind(deck.kind) {
            if let Some(t) = self.tile_mut(id) {
                t.deck = deck;
                t.pinned = true;
            }
            return id;
        }
        let prev_focus = self.focus;
        let axis = if deck.kind == DeckKind::Output {
            SplitAxis::Vertical
        } else {
            SplitAxis::Horizontal
        };
        let ratio = if deck.kind == DeckKind::Output {
            0.87
        } else {
            0.72
        };
        let new_id = self.alloc_tile_id();
        let split_id = self.alloc_split_id();
        let new_tile = Tile::new(new_id, deck, true);
        let placeholder = TileNode::Leaf(Box::new(Tile::new(
            TileId(0),
            Deck::song(DeckKind::Arrange),
            true,
        )));
        let old_root = std::mem::replace(&mut self.root, placeholder);
        self.root = TileNode::Split {
            id: split_id,
            axis,
            ratio,
            first: Box::new(old_root),
            second: Box::new(TileNode::Leaf(Box::new(new_tile))),
        };
        if deck.kind != DeckKind::Output {
            self.active_preset = None;
        }
        if self.tile(prev_focus).is_some() {
            self.focus = prev_focus;
        }
        new_id
    }

    /// Show a deck and focus it.
    ///
    /// Priority:
    /// 1. Existing tile already showing `(kind, target)` -> focus it.
    /// 2. Existing unpinned (`Follow`) tile with the same `kind` -> retarget & focus it.
    /// 3. Best unpinned non-`Arrange` tile -> replace its deck & focus it.
    /// 4. Otherwise split the focused tile cleanly and focus the new tile.
    ///
    /// Returns `true` when an existing slot was replaced or newly split (for breadcrumb trail).
    pub fn show(&mut self, deck: Deck) -> bool {
        self.zoomed = false;
        if let Some(id) = self.find(deck.kind, deck.target) {
            self.set_focus(id);
            return false;
        }
        if let Some(id) = self
            .tiles()
            .into_iter()
            .find(|t| !t.pinned && t.deck.kind == deck.kind)
            .map(|t| t.id)
        {
            if let Some(t) = self.tile_mut(id) {
                if t.deck.target != deck.target {
                    t.deck.target = deck.target;
                    t.deck.state.reset_for_retarget();
                }
            }
            self.set_focus(id);
            return false;
        }
        // Prefer replacing the currently focused unpinned non-Arrange tile, else the last unpinned non-Arrange tile.
        let replace_id = self
            .focused_tile()
            .filter(|t| !t.pinned && t.deck.kind != DeckKind::Arrange)
            .map(|t| t.id)
            .or_else(|| {
                self.tiles()
                    .into_iter()
                    .rev()
                    .find(|t| !t.pinned && t.deck.kind != DeckKind::Arrange)
                    .map(|t| t.id)
            })
            .or_else(|| {
                self.tiles()
                    .into_iter()
                    .rev()
                    .find(|t| !t.pinned)
                    .map(|t| t.id)
            });

        if let Some(id) = replace_id {
            if let Some(t) = self.tile_mut(id) {
                t.deck = deck;
            }
            self.active_preset = None;
            self.set_focus(id);
            return true;
        }

        // Every tile is pinned: split the focused tile cleanly.
        let axis = if self.focused().is_some_and(|d| d.kind == DeckKind::Arrange) {
            SplitAxis::Vertical
        } else {
            SplitAxis::Horizontal
        };
        if let Some(id) = self.split_tile(self.focus, axis, deck) {
            self.set_focus(id);
            return true;
        }
        false
    }

    /// Rebind scoped stages after a document transaction or a history step.
    /// The rack remains on the same musical occurrence even when a private
    /// replacement is collected and later restored by redo.
    pub(crate) fn rebind_materials(
        &mut self,
        before: &cadence_core::material::Project,
        after: &cadence_core::material::Project,
    ) {
        self.root.visit_leaves_mut(&mut |tile| {
            let deck = &mut tile.deck;
            let (DeckKind::Pattern, Target::Node(current)) = (deck.kind, deck.target) else {
                return;
            };
            let scope = deck.state.material.edit_scope;
            let Some(owner) = scope.override_scope() else {
                return;
            };
            let authored = scope.authored_stage_id(before, current);
            let (effective, _) = after.resolve_node_override(Some(owner), authored);
            if after.node(effective).is_some() {
                deck.target = Target::Node(effective);
            }
        });
    }

    pub(crate) fn following_materials_mut(&mut self, mut visit: impl FnMut(&mut Deck)) {
        self.root.visit_leaves_mut(&mut |tile| {
            if !tile.pinned && tile.deck.kind == DeckKind::Pattern {
                visit(&mut tile.deck);
            }
        });
    }

    /// Update the target of every unpinned (`Follow`) tile other than the currently focused tile.
    pub fn retarget_unpinned(&mut self, mut resolve: impl FnMut(&Tile) -> Option<Target>) {
        let focus = self.focus;
        self.root.visit_leaves_mut(&mut |tile| {
            if tile.pinned || tile.id == focus {
                return;
            }
            if let Some(next_target) = resolve(tile) {
                if tile.deck.target != next_target {
                    tile.deck.target = next_target;
                    tile.deck.state.reset_for_retarget();
                }
            }
        });
    }

    /// Close every tile except the currently focused one.
    pub fn only(&mut self) {
        let Some(tile) = self.focused_tile().copied() else {
            return;
        };
        self.root = TileNode::Leaf(Box::new(tile));
        self.focus = tile.id;
        self.zoomed = false;
        self.active_preset = None;
    }

    pub fn toggle_zoom(&mut self) -> bool {
        if self.focused().is_some() {
            self.zoomed = !self.zoomed;
        }
        self.zoomed
    }

    pub fn set_zoom(&mut self, zoomed: bool) {
        self.zoomed = zoomed && self.focused().is_some();
    }

    /// Cycle focus forward or backward through focusable tiles in tree order.
    pub fn cycle(&mut self, forward: bool) -> TileId {
        let visible = self.focusable();
        if visible.is_empty() {
            return self.focus;
        }
        let at = visible.iter().position(|&id| id == self.focus).unwrap_or(0);
        let next = if forward {
            (at + 1) % visible.len()
        } else {
            (at + visible.len() - 1) % visible.len()
        };
        self.set_focus(visible[next]);
        self.focus
    }

    /// Move focus spatially across the normalized BSP tile geometry.
    pub fn move_focus(&mut self, direction: Direction) -> bool {
        let mut rects = Vec::new();
        self.root.collect_rects(NormalizedRect::UNIT, &mut rects);
        let Some(&(_, cur)) = rects.iter().find(|&&(id, _)| id == self.focus) else {
            return false;
        };
        let eps = 0.002;
        let mut best: Option<(TileId, f32)> = None;
        for &(id, r) in &rects {
            if id == self.focus || !self.tile(id).is_some_and(|t| t.deck.kind.focusable()) {
                continue;
            }
            let (primary_dist, ortho_overlap, ortho_dist) = match direction {
                Direction::Left => {
                    if r.right() > cur.x + eps {
                        continue;
                    }
                    let ov = cur.bottom().min(r.bottom()) - cur.y.max(r.y);
                    (cur.x - r.right(), ov, (r.cy() - cur.cy()).abs())
                }
                Direction::Right => {
                    if r.x < cur.right() - eps {
                        continue;
                    }
                    let ov = cur.bottom().min(r.bottom()) - cur.y.max(r.y);
                    (r.x - cur.right(), ov, (r.cy() - cur.cy()).abs())
                }
                Direction::Up => {
                    if r.bottom() > cur.y + eps {
                        continue;
                    }
                    let ov = cur.right().min(r.right()) - cur.x.max(r.x);
                    (cur.y - r.bottom(), ov, (r.cx() - cur.cx()).abs())
                }
                Direction::Down => {
                    if r.y < cur.bottom() - eps {
                        continue;
                    }
                    let ov = cur.right().min(r.right()) - cur.x.max(r.x);
                    (r.y - cur.bottom(), ov, (r.cx() - cur.cx()).abs())
                }
            };
            // Strongly prefer tiles that share an orthogonal edge overlap.
            let overlap_penalty = if ortho_overlap > eps { 0.0 } else { 2.0 };
            let score = overlap_penalty + primary_dist.max(0.0) * 3.0 + ortho_dist;
            if best.is_none_or(|(_, b)| score < b) {
                best = Some((id, score));
            }
        }
        let Some((target, _)) = best else {
            return false;
        };
        self.set_focus(target)
    }

    /// Drop tiles whose underlying project objects were deleted, keeping at least Arrange.
    pub fn retain(&mut self, keep: impl Fn(&Deck) -> bool) {
        let placeholder = TileNode::Leaf(Box::new(Tile::new(
            TileId(0),
            Deck::song(DeckKind::Arrange),
            true,
        )));
        let root = std::mem::replace(&mut self.root, placeholder);
        match root.retain_leaves(&keep) {
            Some(next) => self.root = next,
            None => {
                let id = self.alloc_tile_id();
                self.root = TileNode::Leaf(Box::new(Tile::new(
                    id,
                    Deck::song(DeckKind::Arrange),
                    false,
                )));
                self.focus = id;
                self.zoomed = false;
                self.active_preset = None;
                return;
            }
        }
        if self.tile(self.focus).is_none() {
            self.focus = self.first_focusable();
            self.zoomed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compose_layout() -> Layout {
        Layout::from_preset(
            WorkspacePreset::Compose,
            Deck::new(DeckKind::Pattern, Target::Node(10)),
            Some(Deck::new(DeckKind::Rack, Target::Rack(RackRef::Rack(20)))),
        )
    }

    fn layout_with_sound_rack() -> Layout {
        let mut layout = compose_layout();
        let score = layout.focus();
        let pat = layout.find_kind(DeckKind::Pattern).unwrap();
        layout
            .split_tile(
                pat,
                SplitAxis::Horizontal,
                Deck::new(DeckKind::Rack, Target::Rack(RackRef::Rack(20))),
            )
            .unwrap();
        layout.set_focus(score);
        layout
    }

    #[test]
    fn compose_opens_the_score_above_the_material_rack() {
        let layout = compose_layout();
        assert_eq!(layout.tile_count(), 2);
        assert_eq!(layout.active_preset(), Some(WorkspacePreset::Compose));
        let kinds: Vec<DeckKind> = layout.tiles().iter().map(|t| t.deck.kind).collect();
        assert_eq!(kinds, vec![DeckKind::Arrange, DeckKind::Pattern]);
        assert_eq!(layout.focused().map(|d| d.kind), Some(DeckKind::Arrange));
        assert!(layout.is_pinned(layout.focus()));
    }

    #[test]
    fn splitting_pattern_tile_spawns_independent_sibling_lens() {
        let mut layout = compose_layout();
        let pat_id = layout.find_kind(DeckKind::Pattern).unwrap();

        let child_id = layout
            .split_tile(
                pat_id,
                SplitAxis::Horizontal,
                Deck::new(DeckKind::Pattern, Target::Node(11)),
            )
            .unwrap();
        assert_eq!(layout.tile_count(), 3);
        assert_eq!(layout.focus(), child_id);
        assert_eq!(layout.active_preset(), None);
        assert_eq!(
            layout.deck(child_id).unwrap().state.material.tab,
            MaterialRackTab::Panel
        );
    }

    #[test]
    fn toggle_pin_snapshots_live_target_and_blocks_follow_retargeting() {
        let mut layout = layout_with_sound_rack();
        let pat_id = layout.find_kind(DeckKind::Pattern).unwrap();
        assert!(!layout.is_pinned(pat_id));

        // Pinning snapshots the live displayed node (Node(42)), never a stale target.
        let pinned = layout.toggle_pin(pat_id, Some(Target::Node(42))).unwrap();
        assert!(pinned);
        assert_eq!(layout.deck(pat_id).unwrap().target, Target::Node(42));

        // Unpinned Follow tiles retarget while pinned Pattern stays locked to Node(42).
        layout.retarget_unpinned(|t| match t.deck.kind {
            DeckKind::Pattern => Some(Target::Node(99)),
            DeckKind::Rack => Some(Target::Rack(RackRef::Rack(77))),
            _ => None,
        });
        assert_eq!(layout.deck(pat_id).unwrap().target, Target::Node(42));
        let rack_id = layout.find_kind(DeckKind::Rack).unwrap();
        assert_eq!(
            layout.deck(rack_id).unwrap().target,
            Target::Rack(RackRef::Rack(77))
        );
    }

    #[test]
    fn dock_tile_snaps_and_swaps_and_resize_clamps_ratio() {
        let mut layout = layout_with_sound_rack();
        let arr_id = layout.find_kind(DeckKind::Arrange).unwrap();
        let pat_id = layout.find_kind(DeckKind::Pattern).unwrap();
        let rack_id = layout.find_kind(DeckKind::Rack).unwrap();

        // Dock Rack to the Right of Arrange.
        assert!(layout.dock_tile(rack_id, arr_id, DropZone::Right));
        assert_eq!(layout.tile_count(), 3);
        assert_eq!(layout.focus(), rack_id);

        // Swap Arrange and Pattern.
        assert!(layout.dock_tile(arr_id, pat_id, DropZone::Swap));
        assert_eq!(layout.deck(arr_id).unwrap().kind, DeckKind::Pattern);
        assert_eq!(layout.deck(pat_id).unwrap().kind, DeckKind::Arrange);

        // Resize root split and verify strict clamping.
        let root_split = match layout.root() {
            TileNode::Split { id, .. } => *id,
            TileNode::Leaf(_) => panic!("expected split root"),
        };
        assert!(layout.resize_split(root_split, 0.02));
        if let TileNode::Split { ratio, .. } = layout.root() {
            assert!((*ratio - MIN_SPLIT_RATIO).abs() < 1e-5);
        }
        assert!(layout.resize_split(root_split, 0.99));
        if let TileNode::Split { ratio, .. } = layout.root() {
            assert!((*ratio - MAX_SPLIT_RATIO).abs() < 1e-5);
        }
    }

    #[test]
    fn spatial_directional_focus_walks_nested_splits() {
        let mut layout = layout_with_sound_rack();
        let arr_id = layout.find_kind(DeckKind::Arrange).unwrap();
        let pat_id = layout.find_kind(DeckKind::Pattern).unwrap();
        let rack_id = layout.find_kind(DeckKind::Rack).unwrap();

        assert_eq!(layout.focus(), arr_id);
        assert!(layout.move_focus(Direction::Down));
        assert!(layout.focus() == pat_id || layout.focus() == rack_id);

        assert!(layout.set_focus(pat_id));
        assert!(layout.move_focus(Direction::Right));
        assert_eq!(layout.focus(), rack_id);
        assert!(layout.move_focus(Direction::Left));
        assert_eq!(layout.focus(), pat_id);
        assert!(layout.move_focus(Direction::Up));
        assert_eq!(layout.focus(), arr_id);
    }

    #[test]
    fn close_tile_lifts_sibling_and_never_closes_last_tile() {
        let mut layout = layout_with_sound_rack();
        let rack_id = layout.find_kind(DeckKind::Rack).unwrap();
        let pat_id = layout.find_kind(DeckKind::Pattern).unwrap();
        let arr_id = layout.find_kind(DeckKind::Arrange).unwrap();

        assert!(layout.close_tile(rack_id).is_some());
        assert_eq!(layout.tile_count(), 2);
        assert!(layout.close_tile(pat_id).is_some());
        assert_eq!(layout.tile_count(), 1);
        assert!(layout.close_tile(arr_id).is_none());
        assert_eq!(layout.tile_count(), 1);
    }

    #[test]
    fn retain_drops_deleted_targets_and_falls_back_to_arrange() {
        let mut layout = layout_with_sound_rack();
        layout.retain(|d| d.target != Target::Node(10));
        assert_eq!(layout.tile_count(), 2);
        assert!(layout.find_kind(DeckKind::Pattern).is_none());

        layout.retain(|_| false);
        assert_eq!(layout.tile_count(), 1);
        assert_eq!(layout.focused().map(|d| d.kind), Some(DeckKind::Arrange));
    }
}
