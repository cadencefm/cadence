//! Capability-scoped pointer operations (`MaterialOp`, `ScoreOp`, `MixerOp`,
//! `ChainOp`, `ControlOp`, `DragOp`, `LensOp`, `PerformanceOp`, `OverlayOp`,
//! `ViewportOp`) and deck scroll dispatch with single-gesture coalesced Undo.
//!
//! Frontends translate hit-tested clicks, drags, double-clicks, wheel scrolls, and pinch gestures
//! into narrow domain operation values and call the matching scoped entry point on [`App`],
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

/// Domain entity currently hovered under the GUI cursor for hover-first left-hand verb targeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoveredEntity {
    ArrangePlacement {
        lane_id: Id,
        placement_id: Id,
        start_step: u32,
    },
    ArrangeLane {
        lane_id: Id,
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
        midi: u8,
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
    MixerRack {
        rack: RackRef,
        slot: Option<MixerSlot>,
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

/// Pointer motion supplies a subject for contextual entity commands.
/// Viewport gestures capture their own address independently of keyboard focus.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredContext {
    pub cursor_pos: [f32; 2],
    pub tile: Option<TileId>,
    pub deck: Option<DeckKind>,
    pub entity: Option<HoveredEntity>,
    pub param: Option<ParamRef>,
    pub radial_target: Option<crate::radial::RadialTarget>,
}

/// A fresh hit map may refresh an existing hover, but only physical interaction
/// can reclaim the pointer target after a keyboard focus change.
pub enum PointerObservation {
    Refresh(Option<HoveredContext>),
    Contact(HoveredContext),
    Leave,
}

/// A rendered note hit uses the pitch-sorted voice index. A continuing drag tracks
/// the selection because the index can change after moving into another chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternNoteSource {
    Hit { step: usize, voice: usize, midi: u8 },
    Dragged { step: usize, midi: u8 },
}

pub(in crate::controller) mod control;
pub(in crate::controller) mod drag;
pub(in crate::controller) mod graph;
pub(in crate::controller) mod lens;
pub(in crate::controller) mod material;
pub(in crate::controller) mod mixer;
pub(in crate::controller) mod overlay;
pub(in crate::controller) mod performance;
pub(in crate::controller) mod sample;
pub(in crate::controller) mod score;
pub(in crate::controller) mod sound;
pub(in crate::controller) mod viewport;
mod workspace;

pub use crate::state::OverlayStamp;
pub use control::ControlOp;
pub use drag::DragOp;
pub use graph::GraphOp;
pub use lens::{HoverItem, LensHover, LensOp, LensSource};
pub use material::MaterialOp;
pub use mixer::MixerOp;
pub use overlay::{OverlayOp, RingOp, SheetOp};
pub use performance::PerformanceOp;
pub use sample::SampleOp;
pub use score::ScoreOp;
pub use sound::{ChainOp, SoundOp};
pub use viewport::{TimeAnchor, ViewportOp, ViewportTarget};
pub use workspace::WorkspaceOp;

mod scroll;

#[cfg(test)]
pub(crate) fn focused_test_source(app: &crate::App) -> crate::pointer::LensSource {
    app.frame_view(&Default::default(), "test")
        .focused_lens_source()
        .expect("a projected graph, voice or sampler")
}

#[cfg(test)]
pub(crate) fn choose_petal(
    app: &mut crate::App,
    target: RadialTarget,
    wanted: impl Fn(&RadialCommand) -> bool,
) {
    fn find(
        petals: &[RadialPetal],
        wanted: &impl Fn(&RadialCommand) -> bool,
    ) -> Option<Vec<usize>> {
        for (index, petal) in petals.iter().enumerate() {
            match &petal.kind {
                RadialPetalKind::Action { command, .. } if wanted(command) => {
                    return Some(vec![index])
                }
                RadialPetalKind::SubRing { petals, .. } => {
                    if let Some(mut path) = find(petals, wanted) {
                        path.insert(0, index);
                        return Some(path);
                    }
                }
                _ => {}
            }
        }
        None
    }
    app.open_menu(target, RadialOrigin::Keyboard).unwrap();
    let ring = app
        .editor()
        .overlays()
        .radial()
        .unwrap()
        .active_ring()
        .unwrap();
    let path =
        find(&ring.petals, &wanted).unwrap_or_else(|| panic!("Missing command on {target:?}"));
    for index in path {
        let action = app
            .overlay_stamp()
            .unwrap()
            .respond(SheetOp::Ring(RingOp::Activate { index }));
        app.pointer_overlay(action).unwrap();
    }
}

#[cfg(test)]
pub(crate) fn select_module(app: &mut crate::App, rack: Id, module: u16) {
    let project = app.document().project();
    let zone = app
        .editor()
        .workspace()
        .active_rack_zone(project, rack)
        .unwrap();
    let index = zone.modules.iter().position(|m| m.id == module).unwrap();
    if app.editor().detail_rack() != Some(RackRef::Rack(rack)) {
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
    }
    app.studio(StudioCommand::SetRackTab(RackTab::Panel))
        .unwrap();
    app.view(Cursor::Panel(index + 1)).unwrap();
}

#[cfg(test)]
pub(crate) fn open_waveform(app: &mut crate::App, key: cadence_core::rack::ModuleSampleKey) {
    app.studio(StudioCommand::OpenRack(RackRef::Rack(key.rack_id)))
        .unwrap();
    let patch = app.document().project().voice_patch(key.rack_id).unwrap();
    let zone = patch
        .zones
        .iter()
        .position(|z| z.id == key.zone_id)
        .unwrap();
    app.pointer_lens(focused_test_source(app).sound(SoundOp::SelectRackZone(zone)))
        .unwrap();
    app.pointer_lens(focused_test_source(app).sound(SoundOp::OpenRackSampleDeck {
        module_id: key.module_id,
    }))
    .unwrap();
}

#[cfg(test)]
pub(crate) fn choose_graph(app: &mut crate::App, target: crate::view::CompositionTarget) {
    let columns = crate::view::CompositionTarget::columns(app.document().project());
    let (col, row) = crate::workspace::GraphPage::locate(&columns, target).unwrap();
    app.pointer_lens(focused_test_source(app).graph(GraphOp::SelectNode {
        col,
        row,
        open: false,
    }))
    .unwrap();
}

#[cfg(test)]
mod tests;
