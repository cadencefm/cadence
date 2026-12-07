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
pub mod patch;
mod transforms;
mod transforms_pitch;
pub mod walk;

#[cfg(test)]
mod tests;

pub use audition::{
    compile_audition_plan, compile_audition_plan_in, compile_audition_score,
    compile_audition_score_in, compile_group_audition_score, compile_group_audition_score_in,
    AuditionPlan, AUDITION_GATE_STEPS, AUDITION_REFERENCE_MIDI,
};
pub use bar_map::{step_seconds_at_bpm, BarMap, BarSpan};
pub use compile::{
    collect_section_bound_nodes, compile_execution_plan, compile_execution_plan_with_context,
    compile_execution_plan_with_live, compile_graph_project, compile_graph_project_in,
    compile_graph_project_with_live, CompileContext, ExecutionPlan,
};
pub use compile_mixer::StreamOp;
pub use compile_rigs::CompiledVoiceGroup;
pub use control::{
    evaluate_control_node, resolve_node_param_denorm, resolve_signal_wire_payload,
    resolve_target_norm, sample_curve, sample_harmony_degrees, sample_lfo, ControlEvalCtx,
};
pub use events::{
    bake_events_node_to_notes_spec, evaluate_event_wire_window, evaluate_events_window,
    evaluate_events_window_with_provenance, event_node_period_steps, event_node_period_steps_in,
    filter_events_by_route, resolve_kit_pad_labels, EvalEvent, EvalPitch, EventEvalEnv,
    ProvenanceEval,
};
pub use patch::{patch_execution_plan_param, PlanPatchOutcome};
pub use walk::{
    walk_score, walk_score_with_live, PartRole, ScoreTimeline, SectionPartSummary, SectionSpan,
    MAX_SCORE_SPANS,
};

/// 64-bit golden-ratio Weyl sequence constant (`floor(2^64 / phi)`).
pub const GOLDEN_RATIO_64: u64 = 0x9e37_79b9_7f4a_7c15;
/// SplitMix64 mixing multiplier 1 (Stafford Mix13).
pub const SPLITMIX64_MUL1: u64 = 0xbf58_476d_1ce4_e5b9;
/// SplitMix64 mixing multiplier 2 (Stafford Mix13).
pub const SPLITMIX64_MUL2: u64 = 0x94d0_49bb_1331_11eb;
const SPLITMIX64_SALT_MUL: u64 = 0x517c_c1b7_2722_0a95;

/// Pure stateless SplitMix64 finalizer (Stafford Mix13).
#[inline]
pub const fn splitmix64(mut v: u64) -> u64 {
    v = (v ^ (v >> 30)).wrapping_mul(SPLITMIX64_MUL1);
    v = (v ^ (v >> 27)).wrapping_mul(SPLITMIX64_MUL2);
    v ^ (v >> 31)
}

/// Pure stateless SplitMix64 hash mapping `(seed, node_id, step, salt)`
/// deterministically into `[0.0, 1.0)`.
#[inline]
pub fn det_hash(seed: u32, node_id: u64, step: i64, salt: u32) -> f32 {
    let mixed = u64::from(seed).wrapping_mul(GOLDEN_RATIO_64)
        ^ node_id.wrapping_mul(SPLITMIX64_MUL1)
        ^ (step as u64).wrapping_mul(SPLITMIX64_MUL2)
        ^ u64::from(salt).wrapping_mul(SPLITMIX64_SALT_MUL);
    ((splitmix64(mixed) >> 40) as f32) / 16_777_216.0
}
