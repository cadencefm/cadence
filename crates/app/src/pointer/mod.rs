//! Typed pointer controller layer (`PointerOp`, `PointerDragSession`, `App::apply_pointer_op`)
//! and deck scroll dispatch with single-gesture coalesced Undo.
//!
//! Frontends translate hit-tested clicks, drags, double-clicks, wheel scrolls, and pinch gestures
//! into pure [`PointerOp`] values and route every mutation through [`App::apply_pointer_op`],
//! reusing the exact same validation, follow, staging, live-riding, and Undo invariants as
//! keyboard and MIDI actions.
mod binding;
use crate::document::CoalesceKey;
use crate::layout::{DeckKind, DropZone, SplitAxis, SplitId, TileId, WorkspacePreset};
use crate::*;
pub use binding::{BindingSource, BindingTarget};
use cadence_core::macros::MAX_PROJECT_MACROS;
use cadence_core::rack::cable_default_amount;

mod gesture;
pub use gesture::PointerDragSession;

/// Sub-pane region inside the dual-live `Bank` deck (`SECTIONS`, `LAUNCH`, `MATERIAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BankPane {
    Sections,
    Launch,
    Material,
}

/// A place in the song that a lens shows under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongSpot {
    Step(u32),
    /// The song bar heard during this bar of the take. A take's bars count from its own start.
    TakeBar(usize),
    /// The start of one visit to a section.
    Visit(Id),
}

/// Domain entity currently hovered under the GUI cursor for hover-first left-hand verb targeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoveredEntity {
    ArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    /// `step` is where the pointer is along an empty part of the lane. A lane's name has none.
    ArrangeLane {
        lane_id: Id,
        step: Option<u32>,
    },
    ArrangeSection {
        instance_id: Id,
    },
    ArrangeStep {
        step: u32,
    },
    PatternNote {
        node_id: Id,
        step: usize,
        voice: usize,
    },
    PatternStep {
        node_id: Id,
        step: usize,
    },
    PatternSource {
        node_id: Id,
    },
    RackModule {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        panel_slot: Option<usize>,
        patchbay_pos: Option<(usize, usize)>,
    },
    RackZone {
        rack_id: Id,
        zone_id: u16,
        zone_idx: usize,
    },
    RackCable {
        rack_id: Id,
        zone_id: u16,
        cable_id: u16,
    },
    ControlRow {
        deck: DeckKind,
        row: usize,
    },
    Effect {
        rack: RackRef,
        device_id: Id,
    },
    RackModulator {
        rack: RackRef,
        modulator: u16,
    },
    BankSection {
        index: usize,
    },
    BankSlot {
        lane_idx: usize,
        slot_idx: usize,
    },
    BankMaterial {
        index: usize,
    },
    BankPane(BankPane),
    MacroSlot {
        index: u8,
        binding: Option<usize>,
    },
    Lens(LensHover),
    TakeBar {
        bar_index: usize,
    },
    DevicesRow {
        row: usize,
    },
    /// Both the phase handle and the part pill identify the same visit.
    OrbitPlacement(crate::layout::MaterialOccurrence),
}

/// Frontend-neutral live pointer hover snapshot synced on pointer motion so single-key
/// left-hand verbs (`W`, `S`, `E`, `0`, `R`, `A`, `D`, `F`, `X`, `Q`, `V`, `C`, `Space`)
/// act hover-first on whatever the cursor points at before falling back to deck selection.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredContext {
    pub cursor_pos: [f32; 2],
    pub tile: Option<TileId>,
    pub deck: Option<DeckKind>,
    pub entity: Option<HoveredEntity>,
    pub param: Option<ParamRef>,
    pub radial_target: Option<crate::radial::RadialTarget>,
}

/// A rendered note hit uses the pitch-sorted voice index. A continuing drag tracks
/// the selection because the index can change after moving into another chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternNoteSource {
    Hit { step: usize, voice: usize, midi: u8 },
    Dragged { step: usize, midi: u8 },
}

mod control;
mod drag;
mod graph;
mod lens;
pub use graph::GraphOp;
pub use lens::{HoverItem, LensHover, LensSource};
pub use sample::SampleOp;
pub use sound::SoundOp;
mod material;
mod mixer;
mod overlay;
pub use crate::state::OverlayStamp;
pub use overlay::{RingOp, SheetOp};
mod performance;
mod sample;
mod score;
mod sound;
mod viewport;
pub use viewport::TimeAnchor;
mod workspace;

// One declaration connects each typed command to the shared dispatch
// boundary. The private domain dispatchers cannot bypass it from a frontend.
macro_rules! pointer_operations {
    ($( $module:ident : $variant:ident ($op:ident) ),+ $(,)?) => {
        $(
            pub use self::$module::$op;

            impl From<$op> for PointerOp {
                fn from(value: $op) -> Self {
                    Self::$variant(value)
                }
            }
        )+

        /// Typed operations accepted by [`App::apply_pointer_op`].
        #[derive(Clone, Debug, PartialEq)]
        pub enum PointerOp { $( $variant($op) ),+ }

        impl PointerOp {
            fn dispatch(self, app: &mut App) -> Result<Outcome> {
                match self {
                    $(Self::$variant(op) => op.dispatch(app)),+
                }
            }
        }
    };
}
pointer_operations! {
    control: Control(ControlOp),
    drag: Drag(DragOp),
    lens: Lens(LensOp),
    material: Material(MaterialOp),
    mixer: Mixer(MixerOp),
    overlay: Overlay(OverlayOp),
    performance: Performance(PerformanceOp),
    score: Score(ScoreOp),
    sound: Chain(ChainOp),
    viewport: Viewport(ViewportOp),
    workspace: Workspace(WorkspaceOp),
}

mod ops;
mod scroll;

#[cfg(test)]
pub(crate) fn focused_test_source(app: &crate::App) -> crate::pointer::LensSource {
    app.frame_view(&Default::default(), "test")
        .focused_lens_source()
        .expect("a projected graph, voice or sampler")
}

#[cfg(test)]
mod tests;

impl App {
    pub fn pointer_drag_session(&self) -> PointerDragSession {
        self.input().drag()
    }

    /// Begin a new undo group, distinct from any previous drag on the same control.
    pub fn begin_pointer_drag(&mut self) {
        let revision = self.revision();
        self.input_mut().begin_drag(revision);
        self.break_coalesce();
    }

    pub fn end_pointer_drag(&mut self) {
        self.input_mut().end_drag();
        self.break_coalesce();
    }

    /// True whenever an exclusive modal sheet, value prompt, confirm dialog, or capsule radial
    /// is open and must absorb wheel/pinch gestures without leaking into background decks.
    pub fn has_blocking_overlay(&self) -> bool {
        !self.overlays().is_empty()
    }
}
