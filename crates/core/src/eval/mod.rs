//! Unified `ProjectGraph` score walker (`walk_score`), mixed-meter [`BarMap`], polymorphic
//! `Events` & `Control` evaluation, Graph-to-Engine execution compiler (`compile_execution_plan`,
//! `compile_graph_project`), and isolated node/group audition (`compile_audition_score`).

pub mod audition;
mod audition_routing;
pub mod bar_map;
pub mod compile;
mod compile_dag;
mod compile_mixer;
mod compile_modulation;
mod compile_rigs;
mod compile_zone;
pub mod control;
pub mod events;
mod transforms;
mod transforms_pitch;
pub mod walk;

#[cfg(test)]
mod tests;

pub use audition::{
    compile_audition_plan, compile_audition_score, compile_group_audition_score, AuditionPlan,
    AUDITION_GATE_STEPS, AUDITION_REFERENCE_MIDI,
};
pub use bar_map::{step_seconds_at_bpm, BarMap, BarSpan};
pub use compile::{
    compile_execution_plan, compile_execution_plan_with_live, compile_graph_project,
    compile_graph_project_with_live, ExecutionPlan,
};
pub use compile_mixer::StreamOp;
pub use compile_rigs::CompiledVoiceGroup;
pub use control::{
    evaluate_control_node, resolve_node_param_denorm, resolve_signal_wire_payload,
    resolve_target_norm, sample_curve, sample_harmony_degrees, sample_lfo, ControlEvalCtx,
};
pub use events::{
    evaluate_events_window, event_node_period_steps, EvalEvent, EvalPitch, EventEvalEnv,
};
pub use walk::{walk_score, walk_score_with_live, ScoreTimeline, SectionSpan};
