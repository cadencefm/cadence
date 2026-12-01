# Unified Musical Graph, Smart Wires, Macros, Groups & Execution Compiler

This specification defines Cadence's core musical domain (`crates/core/src/{graph,eval,store}`): one typed directed graph unifying score structure, event/pattern algebra, modulation curves, multi-target macros, synthesis modules, studio processors, and console buses, together with its Single-Point-of-Truth parameter system and real-time execution compiler.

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
- `MAX_NODES = 1_024`, `MAX_WIRES = 4_096`, `MAX_GROUPS = 128`, `MAX_GROUP_MEMBERS = 256` (`MAX_MODULES_PER_ZONE = 24` per `Poly` group or `KitZoneSpec`), `MAX_MACRO_PINS = 16`.
- `MAX_BARS = 2_048`, `MAX_STEPS_PER_PATTERN = 512`, `MAX_CHORD_TONES = 8`, `MAX_RATCHET = 8`.
- `MAX_POLY_VOICES_PER_GROUP = 32` (within the engine's global `VOICES = 256` pool), `MAX_KIT_ZONES = 32`, `MAX_CHOKE_GROUPS = 8`.

---

## 2. Four Port Signal Domains (`SignalKind`) & Coercions

Every `OutPort` and `InPort` declares one of four `SignalKind`s. Connections are statically validated at wire creation time with deterministic domain coercions at port boundaries:

| `SignalKind` | Payload Semantics | Accepted Targets & Boundary Coercions |
| --- | --- | --- |
| **`Score`** | Section transition & activation | `Section.Out -> Section.In` carries `ScoreEdge` (roadmap flow). `Section.Activate -> Node` activates root event/control generators while that section plays. |
| **`Events`** | Discrete musical events in rational beat time (`BeatPos`), unifying pitched notes, chords, and unpitched rhythmic triggers | Feeds `Transform.{MainIn, SideIn}`, `PolyGroup.NotesIn`, `KitGroup.NotesIn`, `Vco/Sampler/Resonator.PitchCv` (`1V/Oct` pitch resolved against active `Harmony` context), `Env/Sampler/Resonator.TrigIn` (gate/strike onset + velocity), and `Compressor/Bus.SidechainTrig` (rhythmic ducking). |
| **`Control`** | Scalar modulation streams (`[0, 1]` unipolar or `[-1, 1]` bipolar) and `Harmony` scale/degree streams | Feeds **any modulatable `InPort::Param(ParamId)`** on any node or wire, `Transform.SideIn` (`Follow`, `Shape`), `Section.HarmonyIn`, `Macro.Value`, and continuous `Cv` ports. |
| **`Audio`** | Stereo sample streams (`[f64; 2]` voice-rate, `[f32; 2]` stream-rate) | Feeds any processor/bus `AudioIn` port (multiple incoming `Audio` wires sum linearly) as well as audio-rate modulation ports (`Vco.FmIn` through-zero linear FM, `Filter.Cv` filter FM, `Vca.Cv` 4-quadrant ring mod, `Drive.Cv`). |

> **Cross-Port Synthesis by Construction:** Because `PitchCv` and `TrigIn` are independent ports on synthesis modules (`Vco`, `Sampler`, `Resonator`, `Env`), two distinct `Events`/`Control` streams can drive different ports of the same module (for example, a chord progression node driving `Resonator.PitchCv` while a Euclidean rhythm node drives `Resonator.TrigIn`).

---

## 3. Orthogonal `NodeBody` Taxonomy

Every entity in the graph is a first-class `Node { id, name, muted, solo, group: Option<GroupId>, body: NodeBody }`:

### 3.1 Score Structure (`Score` Domain)
- **`Section(SectionSpec)`:**
  - Local conductor fields: `bars: u16`, optional overrides `bpm: Option<f64>`, `time_signature: Option<TimeSignature>`, `scale: Option<ScaleSpec>`, `swing: Option<f32>`.
  - **`Δ` Section Inheritance (`base_section: Option<NodeId>`):** When set (acyclic inheritance chain capped at depth `8`), the section inherits its base section's `Activate` set, `HarmonyIn` source, conductor overrides, and parameter `Pin`s, applying local `SectionDelta` diffs:
    - `Activate(NodeId)` / `Suppress(NodeId)`
    - `Swap { inherited: NodeId, replacement: NodeId }`
    - `Pin { target: ParamTarget, norm: f32 }` (sets a section-scoped base value for any node parameter or `Macro` while that section plays).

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
  - **Fan-out:** Outgoing `SmartWire`s from `Macro.Out` connect to any number of `InPort::Param(ParamId)` targets across synth modules, studio effects, transforms, buses, or other wires' `amount`s — each wire carrying its own `CombineMode`, bipolar `amount` (enabling simultaneous inverse sweeps on one knob), `range`, and response `WireCurve` (`Linear` | `Exp` | `SCurve`).
  - **Upstream control:** Because `Macro.Value` is itself a standard `ParamSpec`, a `Macro` can be swept manually (`e` radial), bound via 1-key **MIDI Learn** to hardware knobs/encoders, pinned per `Section`, or driven upstream by an automation `Curve`, `Lfo`, or `Env` node (`Curve -> Macro -> N Parameters`).

### 3.3 Polymorphic Event & Time Algebra (`Events -> Events`)
Each operator is an atomic **`Transform(TransformOp)`** node (`1` node = `1` operator) so every stage has its own `NodeId`, bypass (`m`), dissolve (`X`), and modulatable `ParamSpec`s, and works uniformly across pitched `Notes`, chords, triggers, and `Euclidean` streams:

- **Pitch & Harmony:** `Transpose { semitones_or_degrees }`, `Fold { low_midi, high_midi }`, `Arp { mode, rate_div, octaves, gate }`, `Follow { voice_lead: bool }` (resolves against `SideIn` `Harmony`).
- **Time, Groove & Combinators:** `TimeScale { num, den }`, `Swing { amount }`, `Rotate { steps }`, `Reverse`, `Ratchet { count, decay }`, `Degrade { prob, seed }`, `Every { period, cycle_hit, op }`, `Mask` (gates `MainIn` by `SideIn` `Events`), `Shape` (scales velocity/gate of `MainIn` by `SideIn` `Control`), `Concat`, `Stack`.

### 3.4 Synthesis, Modulation, Studio DSP & Buses (`Audio` & `Control` Domains)
All DSP nodes compose `cadence_core::dsp::*` exclusively (see [DSP & Audio Engine](dsp-and-audio-engine.md) for exact transfer functions and parameter ranges):
- **Audio Sources:** `Vco`, `Sampler` (with RIFF metadata, loop crossfade, and `1..=64` slices), `Noise`, `AudioIn` (hardware input stream).
- **Signal Modulators:** `Env` (`Adsr` / `HoldDecay` + multi-burst), `Lfo` (free `Hz` or tempo-synced).
- **Processors (usable inside `Poly` voice groups AND as shared continuous stream processors):** `Filter` (`Svf`, `LowPass6`, `AcidLadder`), `Drive` (`Tape`, `HardClip`, `Fold` 2× oversampled), `LoFi`, `Resonator` (32-mode modal bank), `Vca` (amp / 4-quadrant ring mod), `Eq` (HPF + 3-band), `Compressor` (soft-knee + sidechain), `Limiter` (`1.5 ms` lookahead + PDC), `Chorus`, `Delay` (`PingPong` / `Stereo`), `Reverb` (8×8 Hadamard FDN).
- **Console Buses:** `Bus(BusSpec)` (`Gain` `-inf..+6 dB` console power taper, `Pan`, `Width`, `BusRole::{Group, Return, Master}`). Every project contains one non-deletable `Master` sink `Bus`. Auxiliary sends are ordinary attenuated `Audio` `SmartWire`s into `Return` or `Group` buses.

---

## 4. Unified `SmartWire` & Modulation Precedence

```rust
pub struct SmartWire {
    pub id: WireId,
    pub from: (NodeId, OutPort),
    pub to: (NodeId, InPort),
    pub payload: WirePayload,
    pub muted: bool,
}

pub enum WirePayload {
    Signal {
        mode: CombineMode,          // Set | Add | Mul
        amount: f32,                // Bipolar attenuverter (-2.0..=+2.0 audio; -1.0..=+1.0 norm param)
        range: Option<(f32, f32)>,  // Optional normalized target clamp/remap window
        curve: WireCurve,           // Linear | Exp | SCurve
    },
    Score(ScoreEdge),               // Next | VoltaPass(u8) | LoopBack { repeats: u8 } + pickup_steps: i8
    Activate,                       // Section -> root generator activation
}
```

### Single Parameter Evaluation Law
Both `cadence-core::eval` (audio compilation) and `cadence-app::view` (live UI rings/meters) evaluate effective parameter values through one function `resolve_effective_param`:
1. **Base:** Node's authored `norm ∈ [0.0, 1.0]`, overridden by active `Section`'s `Pin` if present, or overridden by an active live performance `LiveValue` ride if held.
2. **Incoming `Control` `SmartWire`s** (Macros, Curves, LFOs, Envelopes) ordered deterministically by `WireId`:
   - Shaped signal $s' = \text{curve}(s) \cdot \text{amount}$.
   - `CombineMode::Set`: $v \leftarrow \text{remap}(s', \text{range})$.
   - `CombineMode::Add`: $v \leftarrow \text{clamp}(v + s', \text{range})$.
   - `CombineMode::Mul`: $v \leftarrow \text{clamp}(v \cdot (1 + s'), \text{range})$.
3. **Per-Voice Locks:** `NoteSpan.locks` apply as per-voice offsets inside `ModularVoice` on note onset.

---

## 5. Transparent `Group` Scopes (Polyphony, Kits & Folding)

`Group`s define polyphonic voice-cloning, drum/multisample zone splits, or visual organization **without** encapsulating away member `NodeId`s:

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
    /// Organizational sub-graph folder; members execute as continuous stream nodes.
    Visual,
    /// Voice-cloned polyphonic synthesis patch (`1..=32` voices, legato, portamento glide).
    Poly { voices: u8, legato: bool, glide_ms: f32 },
    /// Key/velocity zone router with choke groups (`1..=8`) for drum kits and multisamplers.
    Kit { zones: Vec<KitZoneSpec> },
}
```

- **Cross-Boundary Transparency:** External nodes (`Macro`, `Curve`, sidechain `Events`) wire directly to any internal `(NodeId, InPort)` inside a `Group`. Folding a `Group` (`z -> z`) proxies member endpoints visually to the `Group` card in `ClusterSolver` while leaving all `SmartWire` IDs and audio semantics unchanged.

---

## 6. Parameter Metadata SPOT (`ParamSpec` & `ValueScale`)

Every `NodeBody` and `WirePayload` returns `&'static [ParamSpec]`. No ranges, tapers, units, step sizes, string parsers, or formatters are duplicated outside `crates/core/src/graph/params.rs`:

```rust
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

1. **`walk_score(&Project) -> ScoreTimeline`:**
   - Traverses `Score` wires from `start_section`, tracking per-section pass counters for `LoopBack { repeats }` and `VoltaPass(k)`, applying `pickup_steps` anacrusis overlaps, and building the mixed-meter `BarMap`.
   - Consumed identically by real-time transport, offline WAV/stem rendering, `--check`, and the UI `ScoreRibbon`.
2. **`compile_execution_plan(&Project, sample_rate)`:**
   - **`GroupScope::Poly` & `GroupScope::Kit`:** Lower directly to `CompiledZoneGraph` programs executed on `cadence-engine`'s zero-allocation `f64` `ModularVoice` pool (`VOICES = 256`).
   - **Continuous & Cross-Port Nodes:** All DSP and `Bus` nodes outside `Poly`/`Kit` groups compile into a single Kahn-ordered stereo stream DAG (`z⁻¹` back-edges bounded via `voice_guard_f64`), with automatic `Limiter` lookahead Plugin Delay Compensation (`pdc_delay`) across parallel branches into `Bus` and `Master` nodes.
   - **Independent Port Triggers:** Events targeting a continuous module's `PitchCv` update pitch state without retriggering envelopes, while events targeting `TrigIn` fire onset gates without clobbering pitch.
3. **Unified `AuditionController`:**
   - Auditioning **any** `NodeId` compiles an isolated preview slice from that node through its downstream audio path (or a clean default preview voice for unconnected `Events` nodes, and a gated reference note for bare `Audio` synthesis/processor nodes with clean release tail drain on stop) and drives one `PreviewTransport` state feeding both DAC preview output and live UI oscilloscopes.
