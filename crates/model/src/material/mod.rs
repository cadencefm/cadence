//! Retained musical material and its uses: the authoring document.
//!
//! Definitions have no track ownership. Compilation creates a private, dense
//! performance score; persistence and editors retain these source relationships.

mod compile;
pub use compile::{ControlWarning, ControlWarningKind, SoundingNote};
mod demo;
pub(crate) mod eval;
mod eval_events;
mod live;
mod meter;
mod mutate;
pub use mutate::SheetEdits;
mod set;
mod sheets;
mod trace;
mod types;
mod validate;

#[cfg(test)]
mod tests;

use compile::ScoreBuilder;
pub use eval::{
    eval_value_points, ConductorAnchor, DagWalkOptions, EvalContext, Inheritance, OutGainMode,
    ParamTime,
};
pub use types::MAX_DERIVED_OFFSET;

pub use crate::macros::{MacroBinding, MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};
pub use crate::mixer::LiveFlags;
pub use crate::music::{NoteEvent, StepChange, TimeSignature, MAX_STEPS_PER_BAR};
pub use live::{
    Audition, LiveSegment, Override, AUDITION_RACK_ID, LIVE_RING_BARS, LIVE_RING_STEPS,
};
pub use meter::{BarMap, BarSpan};
pub use set::{edit_label, Boundary, EditTiming, LiveTiming, MAX_LATE_TOLERANCE};
pub use sheets::{Block, BlockKind, Home, InstanceAt, Played, PlayedKind, Sheet, Sheets};
pub use trace::{SideInputTrace, StageTrace, StepResolution, StepTrace};
pub use types::{
    ArpMode, ConductorSlots, Consumer, ContextMode, Edit, EventOrigin, Id, Item, Key, Lane,
    Launchable, Modulation, Node, NodeBody, NodeOverrideScope, NodeType, NodeValue, PhaseMode,
    Placement, PlacementSample, PreviewStep, Project, Section, SectionInstance, TransformOp,
    ValuePoint, ValueUnit, VoiceSlots, DEFAULT_PROJECT_BPM, MAX_BARS, MAX_COMBINE_INPUTS,
    MAX_DEPTH, MAX_GLOBAL_MODULATIONS, MAX_LANES, MAX_LANE_LAUNCHABLES, MAX_LAUNCHABLES, MAX_LINKS,
    MAX_LITERAL_STEPS, MAX_NAME_LEN, MAX_NODES, MAX_PLACEMENTS, MAX_SECTIONS,
    MAX_SECTION_INSTANCES, MAX_SONG_STEPS, MAX_TRANSACTION_EDITS, VERSION,
};
pub use types::{
    ARP_RATE, CHANCE_PROBABILITY, DEGREE_OFFSET, EVERY_INTERVAL, RATCHET_COUNT, SHIFT_STEPS,
    SWING_AMOUNT, TIME_SCALE_FACTOR, TRANSPOSE_SEMITONES, VELOCITY_SCALE,
};
