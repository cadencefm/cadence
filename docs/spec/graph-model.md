# Unified Musical Graph, Smart Wires, Split Routing, Groups & Execution Compiler

This specification defines Cadence's core musical domain (`crates/core/src/{graph,eval,store}`): one typed directed graph unifying score structure, event/pattern algebra, key/velocity/choke demuxing, modulation curves, multi-target macros, synthesis modules, studio processors, and console buses, together with its Single-Point-of-Truth parameter system and deterministic execution compiler.

> **Related specifications:** [Workspace & Interaction](workspace-and-interaction.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md) · [Verification](../verification.md)

---

## 1. Core Domain Model (`Project` & `ProjectGraph`)

Every musical entity and relationship in a Cadence project lives inside one `ProjectGraph`. There are no parallel wiring tables, separate lane/placement glue layers, or walled instrument/mixer containers.

```rust
pub struct Project {
    pub meta: ProjectMeta,      // title, default bpm, TimeSignature, root ScaleSpec, swing, EndRule
    pub start_section: NodeId,  // Entry section for the deterministic Score walk
    pub graph: ProjectGraph,    // Nodes, SmartWires, and transparent Groups
}

pub struct ProjectGraph {
    nodes: BTreeMap<NodeId, Node>,
    wires: BTreeMap<WireId, SmartWire>,
    groups: BTreeMap<GroupId, Group>,
}
```

### 1.1 Strongly Typed Identifiers & `SafeTag`

- **`NodeId(NonZeroU64)`**, **`WireId(NonZeroU64)`**, **`GroupId(NonZeroU64)`**, **`ParamId(u16)`**: Monotonically allocated, `Copy` newtypes; IDs are never recycled across undo/redo.
- **`SafeTag` (`#[repr(u8)] enum SafeTag`):** The 22-letter tag alphabet `{A, B, C, D, E, F, G, I, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z}`. Excluding `{h, j, k, l}` at the type level guarantees that spatial navigation/rotation (`h/l`) and value sculpting (`k/j`) never collide with radial or flash tags anywhere in Cadence.

### 1.2 Bounded Capacities

All graph collections enforce deterministic hard bounds at validation and deserialization boundaries:
- `MAX_NODES = 1_024`, `MAX_WIRES = 4_096`, `MAX_GROUPS = 128`, `MAX_GROUP_MEMBERS = 256`, `MAX_MODULES_PER_ZONE = 24` (per `Poly` group or compiled voice chain), `MAX_MACRO_PINS = 16`.
- `MAX_BARS = 2_048`, `MAX_STEPS_PER_PATTERN = 512`, `MAX_CHORD_TONES = 8`, `MAX_RATCHET = 8`, `MAX_SECTION_INHERITANCE_DEPTH = 8`.
- `MAX_POLY_VOICES_PER_GROUP = 32` (within the engine's global `VOICES = 256` pool), `MAX_AUDIO_CHANNELS = 128`, `MAX_INSTRUMENTS = 128`, `MAX_CHOKE_GROUPS = 8`.

---

## 2. Four Port Signal Domains (`SignalKind`), 1-Wire `Events` Default & Cross-Port Overrides

Every `OutPort` and `InPort` declares one of four `SignalKind`s. Connections are statically validated at wire creation time with deterministic domain coercions at port boundaries:

| `SignalKind` | Payload Semantics | Accepted Targets & Boundary Coercions |
| --- | --- | --- |
| **`Score`** | Section transition & activation | `Section.Out -> Section.ScoreIn` carries `WirePayload::Score(ScoreEdge)` (roadmap flow). `Section.Activate -> Node.ScoreActivate` carries `WirePayload::Activate` to activate root event/control generators while that section plays. |
| **`Events`** | Discrete musical events in rational beat time (`BeatPos`), unifying pitched notes, chords, and unpitched rhythmic triggers | Feeds `Transform.{MainIn, SideIn}`, `Split.Events`, voice-chain entry `InPort::Events` (1-wire default), explicit cross-port inputs `PitchCv` (`1V/Oct` resolved in active `Harmony`), `TrigIn` (gate/strike onset + velocity), `Choke` (voice choke trigger), and `Compressor/Bus.SidechainTrig` (rhythmic ducking). |
| **`Control`** | Scalar modulation streams (`[0, 1]` unipolar or `[-1, 1]` bipolar) and `Harmony` scale/degree streams | Feeds **any modulatable `InPort::Param(ParamId)`** or **`InPort::WireParam { wire, param }`** on any node or wire, `Transform.SideIn` (`Follow`, `Shape`), `Section.HarmonyIn`, `Macro.Value`, and continuous `Cv` / `PitchCv` / `PwCv` / `TrigIn` ports. |
| **`Audio`** | Stereo sample streams (`[f64; 2]` voice-rate, `[f32; 2]` stream-rate) | Feeds any processor/bus `AudioIn` port (multiple incoming `Audio` wires sum linearly) as well as audio-rate modulation ports (`Vco.FmIn` through-zero linear FM, `Filter.Cv` filter FM, `Vca.Cv` 4-quadrant ring mod, `Drive.Cv`, `Resonator.Cv`). |

### 2.1 1-Wire `Events` Default & Explicit Cross-Port Overrides

- **1-Wire `Events` Default (`InPort::Events`):** Connecting a single `Events` wire to `InPort::Events` on a `Poly` group voice chain or synthesis entry node automatically distributes `Pitch`, `Gate/Trig`, `Velocity`, `Slide`, and per-hit `NoteSpan.locks` across that voice chain (oscillators, samplers, resonators, and envelopes) with zero boilerplate wiring.
- **Explicit Cross-Port Overrides (`PitchCv`, `TrigIn`, `FmIn`, `Choke`):** Explicit wires targeting `InPort::PitchCv`, `InPort::TrigIn`, `InPort::FmIn`, `InPort::PwCv`, `InPort::Choke`, or `InPort::Cv` remain first-class overrides for multi-source modular synthesis. For example, a chord progression node can drive `Resonator.PitchCv` while an independent `Euclidean` node drives `Resonator.TrigIn`, or a percussive trigger can strike `InPort::Choke` directly.

---

## 3. Orthogonal `NodeBody` Taxonomy

Every entity in the graph is a first-class `Node { id, name, muted, solo, group: Option<GroupId>, body: NodeBody }`:

### 3.1 Score Structure (`Score` Domain) & Full 5-Dimension `SectionDelta`

- **`Section(SectionSpec)`:**
  - Local conductor fields: `bars: u16`, plus inherit-aware optional overrides `bpm: Option<f64>`, `time_signature: Option<TimeSignature>`, `scale: Option<ScaleSpec>`, `swing: Option<f32>`.
  - **`Δ` Section Inheritance (`base_section: Option<NodeId>`):** When set (acyclic inheritance chain capped at `MAX_SECTION_INHERITANCE_DEPTH = 8`), the section inherits its base section's resolved activations, `HarmonyIn` source, conductor overrides, parameter `Pin`s, and node `MuteOverride`s, layering local overrides across all five dimensions:
    1. **`base_section` & Activation Diffs:** `SectionDelta::Activate { node }`, `SectionDelta::Suppress { node }`, and `SectionDelta::Swap { inherited, replacement }`.
    2. **`bpm` (`Option<f64>`):** Inherits from parent section chain (falling back to `ProjectMeta.bpm`) unless locally overridden; resetting clears back to `None` (`inherit`).
    3. **`swing` (`Option<f32>`):** Inherits from parent section chain (falling back to `ProjectMeta.swing`) unless locally overridden (alongside optional `time_signature` and `scale` conductor overrides).
    4. **`pins` (`SectionDelta::Pin { target: ParamTarget, norm: f32 }`):** Sets a section-scoped base value for any modulatable node parameter, wire parameter, or `Macro` while that section plays.
    5. **`mute_overrides` (`SectionDelta::MuteOverride { node: NodeId, muted: bool }`):** Overrides any node's active mute state strictly within the scope of that section.
  - **`Score` Roadmap Wires (`WirePayload::Score(ScoreEdge)`):** `Section.Out -> Section.ScoreIn` carries `ScoreEdge { transition: ScoreTransition, pickup_steps: i8 }`:
    - `ScoreTransition::Next` — unconditional advance (default).
    - `ScoreTransition::LoopBack { repeats: u8 }` — loops back (including self-loops `Section A -> Section A`) for `repeats` iterations.
    - `ScoreTransition::VoltaPass { pass: u8 }` — conditional branch taken on pass `pass` (`1..=32`).
    - `pickup_steps: i8` (`Pickup`) — anacrusis overlap shifting entry relative to the bar boundary.

### 3.2 Material, Curve & Macro Generators (`Events` & `Control` Domains)

- **`Notes(NotesSpec)`:**
  - `length_steps: u16`, `step_div: u8` (steps per beat, default `4` = 16th notes), `events: Vec<NoteSpan>`.
  - Each `NoteSpan` stores `step: u16`, `micro: i8` (`-45..=+45%` sub-step offset), `gate: f32` (in steps), `pitch: PitchSpec` (`Trigger` | `Midi(u8)` | `Degree { degree: i8, accidental: i8, octave: i8, chord: ChordVoicing }`), `velocity: f32` (`0.0..=1.0`), `probability: f32` (`0.0..=1.0`), `ratchet: u8` (`1..=8`), `slide: bool`, and optional per-hit `locks: Vec<(ParamTarget, f32)>`.
- **`Euclidean(EuclidSpec)`:**
  - `pulses: u8`, `steps: u8`, `rotate: i8`, `pitch: PitchSpec`, `velocity: f32`, `accent: f32`, `gate: f32`.
- **`Curve(CurveSpec)`:**
  - Unified step/breakpoint modulator and harmonic degree progression: `length_steps: u16`, `clock: CurveClock` (`Section` | `Song` | `Trigger`), `domain: CurveDomain` (`Unipolar` | `Bipolar` | `Degrees`), `points: Vec<CurvePoint>` (`step_pos: f32`, `value: f32`, `shape: SegmentShape::{Hold, Linear, Smooth, Exp(f32)}`).
- **`Macro(MacroSpec)`:**
  - First-class multi-target parameter controller: `value: f32` (`0.0..=1.0`), `bipolar: bool`.
  - **Fan-out:** Outgoing `SmartWire`s from `Macro.Out` connect to any number of `InPort::Param(ParamId)` or `InPort::WireParam` targets across synth modules, studio effects, transforms, buses, or other wires — each wire carrying its own `CombineMode`, bipolar `amount` (enabling simultaneous inverse sweeps on one knob), `range`, and response `WireCurve` (`Linear` | `Exp` | `SCurve`).
  - **Upstream control:** Because `Macro.Value` is itself a standard `ParamSpec`, a `Macro` can be sculpted directly, bound via 1-key **MIDI Learn** to hardware controllers, pinned per `Section`, or driven upstream by an automation `Curve`, `Lfo`, or `Env` (`Curve -> Macro -> N Parameters`).

### 3.3 Event Demuxing (`Split`) & Polymorphic Time Algebra (`Transform`)

- **`Split(SplitSpec)` (`Events -> Events` Key/Velocity/Choke Demuxer):**
  - Accepts `InPort::Events` and fans out `SmartWire`s carrying `WirePayload::Events(EventRoute)`.
  - One composable primitive unifies **drum kits**, **pitched multisamplers**, **velocity-layered synths**, and **keyboard splits**:
    ```text
    Drop Backbeat ──▶ [ 909 Split ] ──(C1/36)─────────▶ [Kick: Vco -> Env -> Vca]   ──┐
                                    ──(D1/38)─────────▶ [Snare: Smpl -> Filter]     ──┼──▶ [909 Bus] ──▶ Drums Bus
    Euclid (5/8) ──────────────────▶───────────────────▶ [CH: Smpl -> Vca] (Choke 1) ──┤
                                    ──(A#1/46)────────▶ [OH: Smpl -> Vca] (Choke 1) ──┘
                                                       └── Kick also taps Bass Comp.SidechainTrig
    ```
  - **1 wire in, 1 wire out:** A pattern connects to a kit with one wire (`Pattern -> Split`), and the kit sums cleanly through a `Bus` (`Kit Bus -> Drums Bus`).
  - **Open-modular freedom:** Any external pattern can target a single pad directly bypassing `Split`; any subset of pads can splice dedicated FX before summing; any individual pad can tap another node's `SidechainTrig` or `Cv` port; and the same `Split` node builds multi-zone pitched samplers or left/right keyboard splits.
- **`Transform(TransformOp)` (`Events -> Events`, 16 Atomic Operators):**
  - Each operator is an atomic node (`1` node = `1` operator) with its own `NodeId`, mute/bypass (`m`), dissolve (`X`), and modulatable `ParamSpec`s, operating polymorphically over pitched `Notes`, chords, triggers, and `Euclidean` streams:
  - **Pitch & Harmony (4):** `Transpose { amount, mode: TransposeMode::{Semitones, Degrees} }`, `Fold { low_midi, high_midi }`, `Arp { mode, rate_div, octaves, gate }`, `Follow { voice_lead }`.
  - **Dynamics (1):** `Velocity { scale }`.
  - **Time, Groove & Combinators (11):** `TimeScale { num, den }`, `Swing { amount }`, `Rotate { steps }`, `Reverse`, `Ratchet { count, decay }`, `Degrade { prob, seed }`, `Every { period, cycle_hit, op }`, `Mask` (gates `MainIn` by `SideIn` `Events`), `Shape` (scales velocity/gate of `MainIn` by `SideIn` `Control`), `Concat`, `Stack`.

### 3.4 Synthesis, Modulation, Studio DSP & Buses (`Audio` & `Control` Domains)

All DSP nodes compose `cadence_core::dsp::*` exclusively (see [DSP & Audio Engine](dsp-and-audio-engine.md) for exact transfer functions and parameter ranges):
- **Audio Sources:** `Vco`, `Sampler` (with RIFF metadata, loop crossfade, and `1..=64` slices), `Noise`, `AudioIn` (hardware input stream).
- **Signal Modulators:** `Env` (`Adsr` / `HoldDecay` + multi-burst), `Lfo` (free `Hz` or tempo-synced).
- **Processors (usable inside `Poly` voice groups, `Split` pad chains, AND as continuous stream processors):** `Filter` (`Svf`, `LowPass6`, `AcidLadder`), `Drive` (`Tape`, `HardClip`, `Fold` 2× oversampled), `LoFi`, `Resonator` (32-mode modal bank), `Vca` (amp / 4-quadrant ring mod), `Eq` (HPF + 3-band), `Compressor` (soft-knee + sidechain), `Limiter` (`1.5 ms` lookahead + PDC), `Chorus`, `Delay` (`PingPong` / `Stereo`), `Reverb` (8×8 Hadamard FDN).
- **Console Buses:** `Bus(BusSpec)` (`Gain` `-inf..+6 dB` console power taper, `Pan`, `Width`, `BusRole::{Group, Return, Master}`). Every project contains one non-deletable `Master` sink `Bus`. Auxiliary sends are ordinary attenuated `Audio` `SmartWire`s into `Return` or `Group` buses.

---

## 4. Unified `SmartWire`, `WirePayload::Events` & Modulation Precedence

```rust
pub struct SmartWire {
    pub id: WireId,
    pub from: (NodeId, OutPort),
    pub to: (NodeId, InPort),
    pub payload: WirePayload,
    pub muted: bool,
}

pub struct EventRoute {
    pub low_midi: u8,               // Inclusive MIDI key range low (0..=127, low_midi <= high_midi)
    pub high_midi: u8,              // Inclusive MIDI key range high (0..=127)
    pub low_vel: f32,               // Inclusive velocity window low (0.0..=1.0, low_vel <= high_vel)
    pub high_vel: f32,              // Inclusive velocity window high (0.0..=1.0)
    pub choke_group: Option<u8>,    // Optional choke group 1..=MAX_CHOKE_GROUPS (8)
    pub transpose: i8,              // Semitone offset (-48..=+48) applied to matched events
    pub root_override: Option<u8>,  // Optional MIDI root override for pitched zones/pads
}

pub enum WirePayload {
    Signal {
        mode: CombineMode,          // Set | Add | Mul
        amount: f32,                // Bipolar attenuverter (-4.0..=+4.0 covering full port ranges)
        range: Option<(f32, f32)>,  // Optional normalized target clamp/remap window
        curve: WireCurve,           // Linear | Exp | SCurve
    },
    Events(EventRoute),             // Key/velocity/choke/transpose/root routing on Events wires
    Score(ScoreEdge),               // Next | VoltaPass { pass } | LoopBack { repeats } + pickup_steps
    Activate,                       // Section.Activate -> Node.ScoreActivate
}
```

Every `SmartWire` payload exposes typed wire parameters sculptable directly at the cable midpoint (`w`):
- `WirePayload::Signal`: `Amount`, `Mode`, `Curve`, `RangeMin`, `RangeMax`.
- `WirePayload::Events`: `low_midi`, `high_midi`, `low_vel`, `high_vel`, `choke_group`, `transpose` (key/velocity range, choke group, transpose; plus optional `root_override`).
- `WirePayload::Score`: `Transition` (`Next` / `LoopBack` / `VoltaPass`), `Repeats` / `Pass`, `PickupSteps`.

### Single Parameter Evaluation Law

Both `cadence-core::eval` (audio compilation) and `cadence-app::view` (live UI rings/meters) evaluate effective parameter values through one function `resolve_effective_param`:
1. **Base:** Node's authored `norm ∈ [0.0, 1.0]`, overridden by the active `Section`'s `SectionDelta::Pin` if present, or overridden by an active live performance `LiveValue` ride if held.
2. **Incoming `Control` `SmartWire`s** (Macros, Curves, LFOs, Envelopes) ordered deterministically by `WireId`:
   - Shaped signal $s' = \text{curve}(s) \cdot \text{amount}$.
   - `CombineMode::Set`: $v \leftarrow \text{remap}(s', \text{range})$.
   - `CombineMode::Add`: $v \leftarrow \text{clamp}(v + s', \text{range})$.
   - `CombineMode::Mul`: $v \leftarrow \text{clamp}(v \cdot (1 + s'), \text{range})$.
3. **Per-Voice Locks:** `NoteSpan.locks` apply as per-voice offsets inside `ModularVoice` on note onset.

---

## 5. Transparent `Group` Scopes (`Visual` & `Poly`)

`Group` has strictly **two orthogonal, minimal roles** without encapsulating away member `NodeId`s:

```rust
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub scope: GroupScope,
    pub members: BTreeSet<NodeId>,
    pub folded: bool,
    pub macro_pins: Vec<(SafeTag, String, NodeId, ParamId)>,
}

pub enum GroupScope {
    /// Pure transparent visual folding + curated `macro_pins`.
    /// Any non-`Master` node may belong (including `Split`, `Bus`, `Transform`, `Macro`, and DSP).
    Visual,
    /// Voice-cloned polyphonic synthesis slice (`1..=32` voices, legato, portamento glide).
    Poly { voices: u8, legato: bool, glide_ms: f32 },
}
```

- **Cross-Boundary Transparency:** External nodes (`Macro`, `Curve`, sidechain `Events`, audio taps) wire directly to any internal `(NodeId, InPort)` inside a `Group`. Folding a `Group` (`z -> z`) proxies member endpoints visually to the `Group` card in `ClusterSolver` while leaving all `SmartWire` IDs and audio semantics unchanged.
- **Entry Focus on Unfold:** Unfolding a folded `Visual` kit group lands focus directly on its entry `Split` node (West = incoming patterns, East = cleanly windowed pad chains), ensuring zero stranded sub-graph islands.

---

## 6. Parameter Metadata & `UpdatePolicy` SPOT (`cadence-core::graph::params`)

`crates/core/src/graph/params.rs` is the **sole Single Point of Truth** for parameter metadata, physical scaling, string parsing/formatting, and real-time update classification across the entire workspace. Every `NodeBody` and `WirePayload` returns `&'static [ParamSpec]`:

```rust
pub enum UpdatePolicy {
    /// Smoothed continuously on real-time control ticks; freely modulatable.
    /// Dispatched via Tier 0 lock-free RT parameter push (`< 0.1 ms`).
    Continuous,
    /// Latched on note/trigger onset; modulatable per voice/event.
    /// Dispatched via Tier 1 in-place execution plan patch (`< 1 ms`).
    OnTrigger,
    /// Alters graph/voice topology or discrete mode; edit-only (not modulatable via Control wires).
    /// Dispatched via Tier 2 structural recompile.
    Structural,
}

pub struct ParamSpec {
    pub id: ParamId,
    pub tag: SafeTag,           // Compile-time {h,j,k,l}-free mnemonic tag
    pub name: &'static str,
    pub scale: ValueScale,
    pub default_norm: f32,
    pub policy: UpdatePolicy,   // Continuous | OnTrigger | Structural
}

pub enum ValueScale {
    Linear    { min: f32, max: f32, step: f32, unit: &'static str },
    Log       { min: f32, max: f32, unit: &'static str }, // Composes dsp::math::{log_to_norm, norm_to_log}
    LogHz     { min_hz: f32, max_hz: f32 },
    DbFader,                    // Composes dsp::gain::{norm_to_channel_gain, nudge_channel_gain_db}
    DbLinear  { min_db: f32, max_db: f32, step_db: f32 },
    Semitones { min: i16, max: i16 },
    Percent   { bipolar: bool },
    Choice(&'static [&'static str]),
    Bool,
}
```

---

## 7. Score Walk, Execution Compiler & Unified Audition (`cadence-core::eval`)

1. **Explicit `CompileContext<'a>`:** All evaluation, compilation, offline rendering, and validation entry points receive an explicit `&CompileContext<'a>` carrying external read-only resources (resolved filter groove banks, sample metadata) with zero global mutable state.
2. **`walk_score(&Project) -> ScoreTimeline`:**
   - Traverses `Score` wires from `start_section`, tracking per-section pass counters for `LoopBack { repeats }` (including self-loops) and `VoltaPass { pass }`, applying `pickup_steps` anacrusis overlaps, resolving 5-dimension `Section` inheritance (`base_section`, `bpm`, `swing`, `pins`, `mute_overrides`), and building the mixed-meter `BarMap`.
   - Consumed identically by real-time transport, offline WAV/stem rendering, `--check`, and the UI `ScoreRibbon`.
3. **`compile_execution_plan_with_live(&Project, &CompileContext, live_values, sample_rate)`:**
   - **`GroupScope::Poly` & `Split` Voice Chains (1:1 Open-Graph Lowering):** Lower directly 1:1 onto native 1-zone `ScoreInstrument`s and dedicated `Audio` channels (`MAX_AUDIO_CHANNELS = 128`, `MAX_INSTRUMENTS = 128`, `MAX_GROUPS = 16`, `MAX_RETURNS = 8`, `MAX_EFFECT_DEVICES = 256`) executed on `cadence-engine`'s zero-allocation `f64` `ModularVoice` pool (`VOICES = 256`). Every pad/voice chain feeds its downstream `Bus` or FX branch naturally while preserving cross-instrument choke scoped by `(choke_scope_id, choke_group)` and explicit `InPort::Choke` triggers.
   - **Continuous & Cross-Port Nodes:** DSP and `Bus` nodes outside voice-cloned groups compile into a single Kahn-ordered stereo stream DAG (`z⁻¹` back-edges bounded via `voice_guard_f64`) with automatic `Limiter` lookahead Plugin Delay Compensation (`pdc_delay`) across parallel branches into `Bus` and `Master` nodes.
   - **Independent Port Triggers:** Events targeting `PitchCv` update pitch state without retriggering envelopes, while events targeting `TrigIn` fire onset gates without clobbering pitch, and `Choke` triggers clean voice choke fades.
   - **Tiered Incremental Patching:** `eval::patch_execution_plan_param` patches `UpdatePolicy::OnTrigger` parameter changes in place without re-running full graph DFS validation or rebuilding the `SampleBank`.
4. **Unified Audition Slicing (`AuditionSession`):**
   - Auditioning **any** `NodeId` compiles an isolated preview slice from that node through its downstream audio path (or a clean default preview voice for unconnected `Events` nodes, and an attack-aware gated reference note for bare synthesis/processor nodes with clean release tail drain on stop), feeding the dedicated post-mute Cue/Preview bus and live UI oscilloscopes.
