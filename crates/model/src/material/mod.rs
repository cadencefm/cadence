//! Retained musical material and its uses: the authoring document.
//!
//! Definitions have no track ownership. Persistence and editors retain these
//! source relationships; evaluating and compiling them is another crate's work.

mod controls;
pub use controls::{ControlWarning, ControlWarningKind};
mod demo;
mod diff;
pub use diff::diff_project_edits;
mod form;
mod graph;
mod groove_nodes;
mod meter;
mod mutate;
pub use mutate::SheetEdits;
mod set;
mod sheets;
mod types;
mod validate;

#[cfg(test)]
mod rack_edit_tests;

pub use form::ConductorAnchor;
pub use graph::{eval_value_points, DagWalkOptions, Inheritance};
pub use groove_nodes::{groove_node, groove_project_nodes};
pub use types::MAX_DERIVED_OFFSET;

pub use meter::{BarMap, BarSpan};
pub use set::{edit_label, Boundary, EditTiming, LiveTiming, MAX_LATE_TOLERANCE};
pub use sheets::{Block, BlockKind, Home, InstanceAt, Played, PlayedKind, Sheet, Sheets};
pub use types::{
    ArpMode, ConductorSlots, Consumer, ContextMode, Edit, Id, Item, Key, Lane, Launchable,
    Modulation, Node, NodeBody, NodeOverrideScope, NodeType, NodeValue, PhaseMode, Placement,
    PlacementSample, PreviewStep, Project, Section, SectionInstance, TransformOp, ValuePoint,
    ValueUnit, VoiceSlots, DEFAULT_PROJECT_BPM, MAX_COMBINE_INPUTS, MAX_DEPTH,
    MAX_GLOBAL_MODULATIONS, MAX_LANES, MAX_LANE_LAUNCHABLES, MAX_LAUNCHABLES, MAX_LITERAL_STEPS,
    MAX_NAME_LEN, MAX_NODES, MAX_PLACEMENTS, MAX_SECTIONS, MAX_SECTION_INSTANCES,
    MAX_TRANSACTION_EDITS, VERSION,
};
pub use types::{
    ARP_RATE, CHANCE_PROBABILITY, DEGREE_OFFSET, EVERY_INTERVAL, RATCHET_COUNT, SHIFT_STEPS,
    SWING_AMOUNT, TIME_SCALE_FACTOR, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
