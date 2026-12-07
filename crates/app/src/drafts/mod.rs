//! Cancellable authoring and object-creation drafts (`Draft`, `WorkflowDraft`) and modal commit handlers.
mod commit;
pub(crate) use commit::CREATE_CHOICES;
pub mod form;
pub mod pattern;
mod pattern_view;
pub mod plan;
pub mod workflow;
mod workflow_view;

pub use form::{
    parse_position_in, DraftCandidate, DraftField, DraftFieldView, DraftInput, DraftOutcome,
    DraftSubmission, DraftView,
};
pub use pattern::Draft;
pub use plan::{
    ChannelChoice, InstrumentChoice, InstrumentSpec, LaneChoice, LaneSpec, ModNodeChoice,
    NodeChoice, PlacementSpec, SoundChoice, WorkflowContext, WorkflowKind, WorkflowOutcome,
    WorkflowPlan,
};
pub use workflow::WorkflowDraft;
