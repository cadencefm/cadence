//! Unified musical graph domain (`Project`, `ProjectGraph`, `Node`, `SmartWire`, `Group`,
//! `{h, j, k, l}`-free `SafeTag`, `ParamSpec` / `ValueScale` SPOT, and bounded JSON persistence).

pub mod demo;
pub mod groups;
pub mod ids;
pub mod io;
pub mod nodes;
pub mod params;
pub mod ports;
pub mod project;
pub mod wires;

#[cfg(test)]
mod tests;

pub use groups::{
    effective_cluster_node, ClusterEndpoint, Group, GroupBoundaryPorts, GroupKind,
    GroupOutputStage, GroupScope, MAX_CHOKE_GROUPS, MAX_GROUP_MEMBERS, MAX_MACRO_PINS,
    MAX_MODULES_PER_ZONE, MAX_POLY_VOICES_PER_GROUP, MAX_ZONE_MEMBERS,
};
pub use ids::{
    GroupId, NodeId, ParamId, ParamTarget, SafeTag, SafeTagAllocator, WireId, MAX_SAFE_ID,
};
pub use io::{
    load_preset, load_project, parse_preset_json, parse_project_json, save_preset, save_project,
    serialize_preset_json, serialize_project_json, MAX_PROJECT_BYTES, MAX_SUBGRAPH_PRESET_BYTES,
};
pub use nodes::{
    is_bus_insert_body, ArpMode, AudioInSpec, BusRole, BusSpec, ChordVoicing, CurveClock,
    CurveDomain, CurvePoint, CurveSeed, CurveSpec, EuclidSpec, MacroSpec, Node, NodeBody, NoteSpan,
    NotesSpec, PhraseClock, PitchSpec, ResolvedSection, ScaleSpec, SectionDelta, SectionSpec,
    SegmentShape, SplitSpec, TransformOp, TransposeMode, TupletGroup, VariationOverride,
    VariationSpec, DEFAULT_DUR_TICKS, MAX_BARS, MAX_BARS_PER_PATTERN, MAX_CHORD_TONES,
    MAX_CURVE_LENGTH_STEPS, MAX_DEGRADE_SEED, MAX_DUR_TICKS, MAX_LOCKS_PER_NOTE, MAX_PATTERN_TICKS,
    MAX_RATCHET, MAX_SECTION_INHERITANCE_DEPTH, MAX_VARIATION_ADDITIONS, MAX_VARIATION_MUTED_TICKS,
    MAX_VARIATION_OVERRIDES, MIN_DUR_TICKS, SAMPLE_PITCH_OFFSET_MAX, SAMPLE_PITCH_OFFSET_MIN,
    SECTION_CAPO_MAX, SECTION_CAPO_MIN, SECTION_PHASE_MAX, SECTION_PHASE_MIN,
    SECTION_TRANSPOSE_MAX, SECTION_TRANSPOSE_MIN, TICKS_PER_BEAT, TICKS_PER_STEP,
    VARIATION_TRANSPOSE_MAX, VARIATION_TRANSPOSE_MIN, VARIATION_VEL_SCALE_MAX,
    VARIATION_VEL_SCALE_MIN,
};
pub use params::{
    normalize_choice_token, ChoiceEnum, ParamKey, ParamSpec, UpdatePolicy, ValueScale,
};
pub use ports::{
    accepts_in_port, can_connect, coerce_port, out_port_signal, InPort, OutPort, PortCoercion,
    SignalKind,
};
pub use project::{
    PresetInsertion, Project, ProjectGraph, ProjectMeta, SubgraphPreset, MAX_GROUPS, MAX_NODES,
    MAX_WIRES, SUBGRAPH_PRESET_VERSION, VERSION,
};
pub use wires::{
    activate_wire_param_specs, event_wire_param_specs, resolve_effective_param,
    score_wire_param_specs, velocity_in_range, wire_param_specs, ActivationSpec, CombineMode,
    EventRoute, IncomingControlWire, ScoreEdge, ScoreTransition, SmartWire, WireCurve, WirePayload,
    ACTIVATE_MAX_PASS, ACTIVATE_MAX_WINDOW_STEPS, ACTIVATE_PARAM_PASS, ACTIVATE_PARAM_PHASE,
    ACTIVATE_PARAM_SUPPRESS, ACTIVATE_PARAM_TRANSPOSE, ACTIVATE_PARAM_WIN_END,
    ACTIVATE_PARAM_WIN_START, EVENT_PARAM_CHOKE_GROUP, EVENT_PARAM_HIGH_MIDI, EVENT_PARAM_HIGH_VEL,
    EVENT_PARAM_LOW_MIDI, EVENT_PARAM_LOW_VEL, EVENT_PARAM_TRANSPOSE, EVENT_ROUTE_TRANSPOSE_MAX,
    EVENT_ROUTE_TRANSPOSE_MIN, SCORE_PARAM_COUNT, SCORE_PARAM_PICKUP, SCORE_PARAM_TRANSITION,
    WIRE_AMOUNT_DEFAULT_NORM, WIRE_AMOUNT_MAX, WIRE_AMOUNT_MIN, WIRE_PARAM_AMOUNT,
    WIRE_PARAM_CURVE, WIRE_PARAM_MODE, WIRE_PARAM_RANGE_MAX, WIRE_PARAM_RANGE_MIN,
};
