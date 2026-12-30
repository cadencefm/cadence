//! Binary Split Tree (BSP) tiled workspace layout.
//!
//! Pure data with zero knowledge of the session or pixel dimensions, so all tiling
//! operations (`split`, `close`, `resize`, `dock`/`swap`, `pin`/`follow`, `presets`,
//! and spatial directional focus) are verified independently of rendering.
use crate::workspace::GraphLensState;
pub use crate::workspace::{GraphViewport, GraphWindow};
use crate::RackUiState;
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
        // A control may still name the section's copy after the visit has its own.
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
        let is_effective_for = |source| {
            let (effective, _) = project.resolve_node_override(self.override_scope(), source);
            effective == id
        };
        let mut current = id;
        for _ in 0..cadence_core::material::MAX_DEPTH {
            let Some(&(source, _)) = bindings.clone().find(|&&(source, replacement)| {
                replacement == current
                    && (is_effective_for(source) || is_only_a_copy(project, current))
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

/// Whether sections and visits use `id` in place of another stage and nothing plays it directly.
fn is_only_a_copy(project: &cadence_core::material::Project, id: Id) -> bool {
    let sections = project.sections.iter().flat_map(|s| &s.node_overrides);
    let visits = project.instances.iter().flat_map(|i| &i.node_overrides);
    let copies = sections.chain(visits).filter(|(_, copy)| *copy == id);
    project.pointer_counts().get(&id).copied().unwrap_or(0) == copies.count()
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
    pin_output_monitor: bool,
    /// Up to 2 additional user-pinned intermediate stages monitored live in this Lens.
    pinned_stages: [Option<Id>; 2],
    /// Horizontal scroll offset for the top stage chip strip.
    pub strip_scroll: usize,
    patchbay: GraphViewport,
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
            patchbay: GraphViewport::default(),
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
        self.center_patchbay();
    }

    /// Whether `node` is the placed phrase this rack shows or feeds it, counting the copies its
    /// section and visit use.
    pub(crate) fn shows(&self, project: &cadence_core::material::Project, node: Id) -> bool {
        use cadence_core::material::NodeOverrideScope;
        let visit = self.occurrence.and_then(|at| at.visit);
        let scopes = [
            visit.map(NodeOverrideScope::Instance),
            self.edit_scope.override_scope(),
        ];
        let placement = self.occurrence.map(|at| at.placement);
        placement
            .or(self.edit_scope.local_placement())
            .and_then(|id| project.any_placement(id))
            .is_some_and(|(_, placed)| {
                let shown = |scope| project.contains_material(placed.node, node, scope);
                scopes.into_iter().any(shown)
            })
    }

    pub(crate) fn center_patchbay(&mut self) {
        self.patchbay.recenter();
    }

    pub(crate) fn patchbay_viewport(&self) -> GraphViewport {
        self.patchbay
    }

    pub(crate) fn pan_patchbay(
        &mut self,
        origin: (usize, usize),
        rows: &[usize],
        dx: isize,
        dy: isize,
        window: Option<GraphWindow>,
    ) {
        self.patchbay.pan(origin, rows, dx, dy, window);
    }

    pub(crate) fn zoom_patchbay(&mut self, change: crate::workspace::GraphZoom) -> Option<f32> {
        (self.tab == MaterialRackTab::Patchbay).then(|| self.patchbay.zoom(change))
    }

    pub(crate) fn with_scope(self, edit_scope: MaterialEditScope) -> Self {
        Self { edit_scope, ..self }
    }

    pub(crate) fn output_pinned(&self) -> bool {
        self.pin_output_monitor
    }

    pub(crate) fn pinned_stages(&self) -> impl Iterator<Item = Id> + '_ {
        self.pinned_stages.iter().copied().flatten()
    }

    pub(crate) fn monitor_pinned(&self, node_id: Id, is_output: bool) -> bool {
        if is_output {
            self.pin_output_monitor
        } else {
            self.pinned_stages.contains(&Some(node_id))
        }
    }

    /// Placement Out has its own switch. Intermediate monitors are ordered
    /// by pin time so overflow always replaces the oldest surviving stage.
    pub(crate) fn toggle_monitor(
        &mut self,
        node_id: Id,
        focused: Id,
        project: &cadence_core::material::Project,
    ) -> &'static str {
        let output = self.output_node.unwrap_or(focused);
        let effective = project
            .resolve_node_override(self.edit_scope.override_scope(), output)
            .0;
        if node_id == effective || node_id == output {
            self.pin_output_monitor = !self.pin_output_monitor;
            return if self.pin_output_monitor {
                "Pinned Placement Out live monitor"
            } else {
                "Unpinned Placement Out live monitor"
            };
        }
        if let Some(i) = self
            .pinned_stages
            .iter()
            .position(|slot| *slot == Some(node_id))
        {
            self.pinned_stages[i] = None;
            self.pinned_stages[i..].rotate_left(1);
            return "Unpinned stage monitor";
        }
        if let Some(slot) = self.pinned_stages.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(node_id);
        } else {
            self.pinned_stages.rotate_left(1);
            self.pinned_stages[self.pinned_stages.len() - 1] = Some(node_id);
        }
        "Pinned stage live monitor"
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

/// Each Score tile keeps its own viewport, Compare mode and inline editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreLensState {
    pub(crate) position: crate::ArrangeUiState,
    /// Optional explicit page stride override; when `None`, paging uses `arrange_page_steps()`.
    pub page_steps: Option<usize>,
    /// Horizontal zoom factor for Arrange (`1.0` = `song_bars.min(16)` bars, down to `0.125` for 128 bars).
    pub zoom: f32,
    /// Vertical lane row-height zoom for Arrange (`0.5..=2.5`, default `1.0`).
    pub v_zoom: f32,
    /// Bar/step-aligned horizontal viewport anchor used for smooth scrolloff in Arrange.
    pub viewport_start_step: usize,
    /// True when horizontal viewport follows `step`; `false` during free wheel/trackpad pan.
    pub viewport_follow_cursor: bool,
    /// Top visible lane row index for decoupled vertical Arrange scrolling.
    pub lane_scroll: usize,
    /// True when vertical Arrange window centers on `selected_lane`; `false` during free wheel pan.
    pub lane_follow_cursor: bool,

    /// Overlay the focused sibling Material Rack transform's input vs. output directly on Score.
    pub compare_transform: bool,
    /// Explicit inline contextual bottom-bar target (`Auto` follows active placement/section/lane).
    pub inline_focus: ScoreInlineFocus,
}
impl Default for ScoreLensState {
    fn default() -> Self {
        Self {
            position: Default::default(),
            page_steps: None,
            zoom: 1.0,
            v_zoom: 1.0,
            viewport_start_step: 0,
            viewport_follow_cursor: true,
            lane_scroll: 0,
            lane_follow_cursor: true,
            compare_transform: false,
            inline_focus: ScoreInlineFocus::default(),
        }
    }
}
/// Self-contained per-tile Lens state owned directly by each [`Tile`].
///
/// Focusing another tile changes only `Layout::focus` — zero stashing or loading into global fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeckState {
    pub(crate) position: crate::workspace::MaterialPosition,
    pub(crate) bloom: crate::workspace::Bloom,
    pub control_cursor: usize,
    horizontal: ZoomScale,
    vertical: ZoomScale,
    /// Material Rack tiles: per-tile vertical pitch scroll offset.
    pub pattern_pitch_scroll: isize,
    /// Material Rack tiles: height the Notes lens was last drawn with.
    pub(crate) roll_height: Option<crate::view::RollHeight>,
    /// Material Rack tiles: per-tile horizontal step scroll offset.
    pub pattern_step_scroll: usize,
    pub pattern_free_pan: bool,
    /// Sound Rack tiles: self-contained tab, panel slot, zone cursor, and 2D Patchbay state.
    pub rack: RackUiState,
    pub(crate) mixer: crate::MixerUiState,
    pub(crate) sample: crate::SampleDeckUiState,
    /// Material Rack tiles: self-contained tab, stage chain anchor, edit scope, trace, and live monitors.
    pub material: MaterialRackState,
    /// Score tiles: Compare transform overlay and inline contextual bar focus.
    pub score: ScoreLensState,
    pub(crate) graph: GraphLensState,
    pub(crate) bank: crate::BankUiState,
    pub(crate) macros: crate::MacroUiState,
}

impl DeckState {
    /// Reset target-bound cursors on Follow retarget while keeping user tab/monitor preferences.
    pub fn reset_for_retarget(&mut self) {
        self.position = Default::default();
        self.sample = Default::default();
        self.control_cursor = 0;
        self.pattern_pitch_scroll = 0;
        self.pattern_step_scroll = 0;
        self.pattern_free_pan = false;
        self.material.reset_for_retarget();
        self.rack.reset_for_retarget();
    }
    pub fn pattern_zoom(&self) -> f32 {
        self.horizontal.0
    }
    pub fn pattern_v_zoom(&self) -> f32 {
        self.vertical.0
    }

    pub(crate) fn set_pattern_zoom(&mut self, zoom: f32) {
        self.horizontal = ZoomScale::new(zoom);
    }

    pub(crate) fn set_pattern_v_zoom(&mut self, zoom: f32) {
        self.vertical = ZoomScale::new(zoom);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoomScale(f32);

impl Default for ZoomScale {
    fn default() -> Self {
        Self(1.0)
    }
}

impl ZoomScale {
    fn new(scale: f32) -> Self {
        if scale.is_finite() && scale > 0.0 {
            Self(scale)
        } else {
            Self::default()
        }
    }
}

/// Semantic content payload displayed inside a [`Tile`].
#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub kind: DeckKind,
    pub target: Target,
    pub state: DeckState,
}

impl Deck {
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
#[derive(Clone, Debug, PartialEq)]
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
    fn first_tile_id(&self) -> TileId {
        match self {
            Self::Leaf(tile) => tile.id,
            Self::Split { first, .. } => first.first_tile_id(),
        }
    }

    fn first_matching(&self, predicate: &impl Fn(&Tile) -> bool) -> Option<&Tile> {
        match self {
            Self::Leaf(tile) => predicate(tile).then_some(tile),
            Self::Split { first, second, .. } => first
                .first_matching(predicate)
                .or_else(|| second.first_matching(predicate)),
        }
    }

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
        new_tile: &Tile,
        insert_first: bool,
    ) -> bool {
        match self {
            Self::Leaf(existing) if existing.id == target => {
                let old = existing.as_ref().clone();
                let (first, second) = if insert_first {
                    (
                        Box::new(Self::Leaf(Box::new(new_tile.clone()))),
                        Box::new(Self::Leaf(Box::new(old))),
                    )
                } else {
                    (
                        Box::new(Self::Leaf(Box::new(old))),
                        Box::new(Self::Leaf(Box::new(new_tile.clone()))),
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

fn next_id(counter: &mut u32) -> u32 {
    let id = *counter;
    *counter = id.wrapping_add(1).max(1);
    id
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
        Self::build_preset(preset, pattern, instrument, None)
    }

    /// Allocate fresh identities so deferred hits cannot address a different
    /// tile or divider when the preset changes.
    pub(crate) fn with_preset(
        &self,
        preset: WorkspacePreset,
        pattern: Deck,
        instrument: Option<Deck>,
    ) -> Self {
        Self::build_preset(preset, pattern, instrument, Some(self))
    }

    fn build_preset(
        preset: WorkspacePreset,
        pattern: Deck,
        instrument: Option<Deck>,
        previous: Option<&Self>,
    ) -> Self {
        let mut next_tile = previous.map_or(1, |layout| layout.next_tile_id);
        let mut next_split = previous.map_or(1, |layout| layout.next_split_id);
        let mut mk_tile =
            |deck: Deck, pinned: bool| Tile::new(TileId(next_id(&mut next_tile)), deck, pinned);
        let mut mk_split = |axis: SplitAxis, ratio: f32, first: TileNode, second: TileNode| {
            let id = SplitId(next_id(&mut next_split));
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
                let score = mk_tile(Deck::song(DeckKind::Arrange), true);
                let focus = score.id;
                let material = mk_tile(pattern, false);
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
                let material = mk_tile(pattern, false);
                let sound = mk_tile(
                    instrument.unwrap_or_else(|| Deck::song(DeckKind::Bank)),
                    false,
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
                let arrange = mk_tile(Deck::song(DeckKind::Arrange), true);
                let mixer = mk_tile(Deck::song(DeckKind::Mixer), false);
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
                let graph = mk_tile(Deck::song(DeckKind::Graph), false);
                let pat = mk_tile(pattern, false);
                let score = mk_tile(Deck::song(DeckKind::Arrange), true);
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

        let mut layout = Self {
            root,
            focus,
            zoomed: false,
            active_preset: Some(preset),
            next_tile_id: next_tile,
            next_split_id: next_split,
        };
        if previous.is_some_and(|old| old.find_kind(DeckKind::Output).is_some()) {
            layout.append_output();
        }
        layout
    }

    fn alloc_tile_id(&mut self) -> TileId {
        TileId(next_id(&mut self.next_tile_id))
    }

    fn alloc_split_id(&mut self) -> SplitId {
        SplitId(next_id(&mut self.next_split_id))
    }

    fn take_root(&mut self) -> TileNode {
        let placeholder = TileNode::Leaf(Box::new(Tile::new(
            TileId(0),
            Deck::song(DeckKind::Arrange),
            true,
        )));
        std::mem::replace(&mut self.root, placeholder)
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
        self.root
            .first_matching(&|t| t.deck.kind == kind)
            .map(|t| t.id)
    }

    /// Maximizing one tile keeps the other tiles in the layout but hides them.
    pub(crate) fn displays_kind(&self, kind: DeckKind) -> bool {
        if self.zoomed {
            self.focused().is_some_and(|deck| deck.kind == kind)
        } else {
            self.find_kind(kind).is_some()
        }
    }

    /// Authoritative active tile for `kind`: focused tile if it has `kind`, else first unpinned
    /// tile of `kind`, else first tile of `kind`.
    pub fn active_tile_id_for_kind(&self, kind: DeckKind) -> Option<TileId> {
        self.active_matching(|deck| deck.kind == kind)
    }

    pub fn active_object_tile_id(&self) -> Option<TileId> {
        self.active_matching(|deck| deck.kind.is_object())
    }

    /// Focus wins, followed by the first following tile, then the first pinned tile.
    fn active_matching(&self, accepts: impl Fn(&Deck) -> bool) -> Option<TileId> {
        self.focused_tile()
            .filter(|tile| accepts(&tile.deck))
            .or_else(|| self.root.first_matching(&|t| !t.pinned && accepts(&t.deck)))
            .or_else(|| self.root.first_matching(&|t| accepts(&t.deck)))
            .map(|tile| tile.id)
    }

    pub fn set_focus(&mut self, id: TileId) -> bool {
        if self.tile(id).is_none() {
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
            .split_leaf(tile_id, split_id, axis, 0.5, &new_tile, false)
        {
            return None;
        }
        self.zoomed = false;
        self.active_preset = None;
        self.focus = new_id;
        Some(new_id)
    }

    /// Close `tile_id`, lifting its sibling into the parent split. Refuses to close the last tile.
    pub fn close_tile(&mut self, tile_id: TileId) -> Option<Deck> {
        if self.tile_count() <= 1 || self.tile(tile_id).is_none() {
            return None;
        }
        let root = self.take_root();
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
            self.focus = self.root.first_tile_id();
        }
        Some(removed.deck)
    }

    /// Close the currently focused tile.
    pub fn close_focused(&mut self) -> Option<Deck> {
        self.close_tile(self.focus)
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
            let Some(a) = self.tile(src).cloned() else {
                return false;
            };
            let Some(b) = self.tile(dst).cloned() else {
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

        let root = self.take_root();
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
        if !next_root.split_leaf(dst, split_id, axis, 0.5, &src_tile, insert_first) {
            self.root = next_root;
            return false;
        }
        self.root = next_root;
        self.zoomed = false;
        self.active_preset = None;
        self.focus = src_tile.id;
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

    /// Return the displaced lens so its owner can retain detached state.
    pub(crate) fn replace_deck(&mut self, tile_id: TileId, deck: Deck) -> Option<Deck> {
        let tile = self.tile_mut(tile_id)?;
        let previous = std::mem::replace(&mut tile.deck, deck);
        if tile.deck.kind == DeckKind::Arrange {
            tile.show_form = true;
        }
        self.active_preset = None;
        self.focus = tile_id;
        Some(previous)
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

    /// The global monitor switch affects all Output tiles. Local close and
    /// docking commands still address one tile. Showing a monitor preserves
    /// focus and an existing tile's docking and pin choices.
    pub(crate) fn set_output_visible(&mut self, visible: bool) -> anyhow::Result<()> {
        let present = self.find_kind(DeckKind::Output).is_some();
        if visible {
            if !present {
                anyhow::ensure!(self.tile_count() < MAX_TILES, "Maximum tile count reached");
                self.append_output();
            }
            self.zoomed = false;
        } else if present {
            let keep = |deck: &Deck| deck.kind != DeckKind::Output;
            anyhow::ensure!(
                self.root.first_matching(&|tile| keep(&tile.deck)).is_some(),
                "Open another lens before hiding the last Output tile"
            );
            self.retain(keep);
        }
        Ok(())
    }

    fn append_output(&mut self) {
        let output = Tile::new(self.alloc_tile_id(), Deck::song(DeckKind::Output), true);
        let first = self.take_root();
        self.root = TileNode::Split {
            id: self.alloc_split_id(),
            axis: SplitAxis::Vertical,
            ratio: 0.87,
            first: Box::new(first),
            second: Box::new(TileNode::Leaf(Box::new(output))),
        };
    }

    /// Show a deck and focus it.
    ///
    /// Priority:
    /// 1. Existing tile already showing `(kind, target)` -> focus it.
    /// 2. Existing unpinned (`Follow`) tile with the same `kind` -> retarget & focus it.
    /// 3. Best unpinned non-`Arrange` tile -> replace its deck & focus it.
    /// 4. Otherwise split the focused tile cleanly and focus the new tile.
    ///
    /// A full pinned workspace rejects the request without changing focus or maximization.
    pub(crate) fn show(&mut self, deck: Deck) -> anyhow::Result<Option<Deck>> {
        if let Some(id) = self.find(deck.kind, deck.target) {
            self.zoomed = false;
            self.set_focus(id);
            return Ok(None);
        }
        if let Some(id) = self
            .root
            .first_matching(&|tile| !tile.pinned && tile.deck.kind == deck.kind)
            .map(|tile| tile.id)
        {
            if let Some(t) = self.tile_mut(id) {
                t.deck.target = deck.target;
                t.deck.state.reset_for_retarget();
            }
            self.zoomed = false;
            self.set_focus(id);
            return Ok(None);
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
            let replaced = self
                .replace_deck(id, deck)
                .ok_or_else(|| anyhow::anyhow!("Tile no longer exists"))?;
            self.zoomed = false;
            return Ok(Some(replaced));
        }

        // Every tile is pinned: split the focused tile cleanly.
        let axis = if self.focused().is_some_and(|d| d.kind == DeckKind::Arrange) {
            SplitAxis::Vertical
        } else {
            SplitAxis::Horizontal
        };
        self.split_tile(self.focus, axis, deck)
            .ok_or_else(|| anyhow::anyhow!("Unpin or close a tile to open another lens"))?;
        Ok(None)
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

    fn visit_kind_mut(&mut self, kind: DeckKind, mut visit: impl FnMut(&mut Tile)) {
        self.root.visit_leaves_mut(&mut |tile| {
            if tile.deck.kind == kind {
                visit(tile);
            }
        });
    }

    pub(crate) fn following_materials_mut(&mut self, mut visit: impl FnMut(&mut Deck)) {
        self.visit_kind_mut(DeckKind::Pattern, |tile| {
            if !tile.pinned {
                visit(&mut tile.deck);
            }
        });
    }

    pub(crate) fn for_each_bank_mut(
        &mut self,
        mut visit: impl FnMut(&mut crate::BankUiState, bool),
    ) {
        self.visit_kind_mut(DeckKind::Bank, |tile| {
            visit(&mut tile.deck.state.bank, tile.pinned)
        });
    }

    pub(crate) fn for_each_macro_mut(&mut self, mut visit: impl FnMut(&mut crate::MacroUiState)) {
        self.visit_kind_mut(DeckKind::Macros, |tile| visit(&mut tile.deck.state.macros));
    }

    pub(crate) fn for_each_score_mut(&mut self, mut visit: impl FnMut(&mut ScoreLensState)) {
        self.visit_kind_mut(DeckKind::Arrange, |tile| visit(&mut tile.deck.state.score));
    }

    pub(crate) fn sync_mixers(
        &mut self,
        mut resolve: impl FnMut(&Tile) -> (RackRef, crate::MixerUiState),
    ) {
        self.visit_kind_mut(DeckKind::Mixer, |tile| {
            let (rack, state) = resolve(tile);
            tile.deck.target = Target::Rack(rack);
            tile.deck.state.mixer = state;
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
        let Some(tile) = self.focused_tile().cloned() else {
            return;
        };
        self.focus = tile.id;
        self.root = TileNode::Leaf(Box::new(tile));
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

    /// Cycle focus forward or backward through all tiles in tree order.
    pub fn cycle(&mut self, forward: bool) -> TileId {
        let visible = self.visible();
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
            if id == self.focus {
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

    /// Shows the rack that `stand_in` names for the object in a tile, in place. Focus stays
    /// where it is. Returns the rack now shown in the focused tile if it changed.
    pub(crate) fn stand_in_racks(
        &mut self,
        stand_in: impl Fn(&Deck) -> Option<RackRef>,
    ) -> Option<RackRef> {
        let focus = self.focus;
        let mut focused = None;
        self.root.visit_leaves_mut(&mut |tile| {
            if let Some(rack) = stand_in(&tile.deck) {
                tile.deck = Deck::new(DeckKind::Rack, Target::Rack(rack));
                if tile.id == focus {
                    focused = Some(rack);
                }
            }
        });
        focused
    }

    /// Drop tiles whose underlying project objects were deleted, keeping at least Arrange.
    pub fn retain(&mut self, keep: impl Fn(&Deck) -> bool) {
        let root = self.take_root();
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
            self.focus = self.root.first_tile_id();
            self.zoomed = false;
        }
    }
}

impl Layout {
    /// A stage can disappear or move while another pinned lens has focus.
    pub(crate) fn repair_rack_chain_focus(&mut self, project: &cadence_core::material::Project) {
        self.root.visit_leaves_mut(&mut |tile| {
            let Target::Rack(target) = tile.deck.target else {
                return;
            };
            if let Some(rack) = project.rack_ref(target) {
                if let Some(patch) = rack.voice_patch() {
                    tile.deck.state.rack.repair_voice(patch);
                }
                if tile.deck.state.rack.repair_chain_stage(rack) {
                    tile.deck.state.control_cursor = 0;
                }
            }
        });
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

    #[test]
    fn a_sections_copy_stands_for_its_stage_until_something_plays_it_directly() {
        let mut project = cadence_core::material::Project::demo();
        let placement = project.lanes[0].placements[0].clone();
        let stage = project.node(placement.node).unwrap().clone();
        let [section_copy, visit_copy] = [9001, 9002];
        for id in [section_copy, visit_copy] {
            project.nodes.push(cadence_core::material::Node {
                id,
                ..stage.clone()
            });
        }
        let (visit, section) = (project.instances[0].id, project.instances[0].section);
        let owner = project.sections.iter_mut().find(|s| s.id == section);
        owner.unwrap().node_overrides.push((stage.id, section_copy));
        let visits = &mut project.instances[0].node_overrides;
        visits.push((stage.id, visit_copy));

        let scope = MaterialEditScope::ThisVisit(visit);
        assert_eq!(scope.authored_stage_id(&project, visit_copy), stage.id);
        assert_eq!(scope.authored_stage_id(&project, section_copy), stage.id);

        project.lanes[0].placements[0].node = section_copy;
        assert_eq!(
            scope.authored_stage_id(&project, section_copy),
            section_copy
        );
    }

    #[test]
    fn a_stage_under_one_added_for_a_visit_keeps_its_own_identity() {
        use cadence_core::material::{Node, NodeBody, Project, TransformOp};
        let mut project = Project::demo();
        let stage = project
            .node(project.lanes[0].placements[0].node)
            .unwrap()
            .clone();
        let [section_copy, visit_copy, added] = [9001, 9002, 9003];
        for id in [section_copy, visit_copy] {
            project.nodes.push(Node {
                id,
                ..stage.clone()
            });
        }
        project.nodes.push(Node {
            id: added,
            body: NodeBody::Apply {
                op: TransformOp::Reverse,
                bypassed: false,
                main: section_copy,
                side: vec![],
            },
            ..stage.clone()
        });
        let (visit, section) = (project.instances[0].id, project.instances[0].section);
        let owner = project.sections.iter_mut().find(|s| s.id == section);
        owner.unwrap().node_overrides.push((stage.id, section_copy));
        let own = &mut project.instances[0].node_overrides;
        own.extend([(stage.id, added), (section_copy, visit_copy)]);

        let scope = MaterialEditScope::ThisVisit(visit);
        assert_eq!(scope.authored_stage_id(&project, visit_copy), section_copy);
        assert_eq!(scope.authored_stage_id(&project, added), stage.id);
    }

    #[test]
    fn preset_switches_preserve_output_without_reusing_tile_or_divider_ids() {
        let mut layout = compose_layout();
        layout.set_output_visible(true).unwrap();
        let ids = layout.visible();
        let TileNode::Split { id: divider, .. } = *layout.root() else {
            unreachable!()
        };
        let mut next =
            layout.with_preset(WorkspacePreset::Mix, Deck::song(DeckKind::Pattern), None);
        assert!(next.displays_kind(DeckKind::Output));
        assert!(next.visible().iter().all(|id| !ids.contains(id)));
        assert!(!next.resize_split(divider, 0.55));
        assert_eq!(next.active_preset(), Some(WorkspacePreset::Mix));
    }

    #[test]
    fn monitor_toggle_honors_capacity_and_last_tile_and_hides_all_copies() {
        let mut layout = Layout::single(Deck::song(DeckKind::Output));
        let before = layout.clone();
        assert!(layout.set_output_visible(false).is_err());
        assert_eq!(layout, before);
        let other = layout
            .split_tile(
                layout.focus(),
                SplitAxis::Vertical,
                Deck::song(DeckKind::Output),
            )
            .unwrap();
        let score = layout
            .split_tile(other, SplitAxis::Vertical, Deck::song(DeckKind::Arrange))
            .unwrap();
        assert!(layout.move_focus(Direction::Up));
        assert_eq!(layout.focus(), other);
        layout.set_output_visible(false).unwrap();
        assert_eq!(layout.visible(), [score]);
        assert_eq!(layout.focus(), score);
        for _ in 1..MAX_TILES {
            layout
                .split_tile(score, SplitAxis::Horizontal, Deck::song(DeckKind::Graph))
                .unwrap();
        }
        let before = layout.clone();
        assert!(layout.set_output_visible(true).is_err());
        assert_eq!(layout, before);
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
