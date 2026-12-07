# Unified Musical Graph, Smart Wires, Split Routing, Groups & Execution Compiler

This specification defines Cadence's core musical domain (`crates/core/src/{graph,eval,music,store}`): one typed directed graph unifying nonlinear score structure, rational `960 PPQ` polyphonic event/pattern algebra, Neo-Riemannian harmony helpers, key/velocity/choke demuxing, modulation curves, multi-target macros, synthesis modules, studio processors, and console buses, together with its Single-Point-of-Truth parameter system and deterministic execution compiler.

> **Related specifications:** [Workspace & Interaction](workspace-and-interaction.md) · [Slug GPU Renderer](slug-gpu-renderer.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md) · [Verification](../verification.md)

---

## 1. Core Domain Model (`Project` & `ProjectGraph`)

Every musical entity and relationship in a Cadence project lives inside one `ProjectGraph`. There are no parallel wiring tables, separate lane/placement glue layers, or walled instrument/mixer containers.

```rust
pub struct Project {
    pub meta: ProjectMeta,      // title, default bpm, TimeSignature, root ScaleSpec, swing, EndRule
    pub start_section: NodeId,  // Entry section for the deterministic nonlinear Score walk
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
- **`SafeTag` (`#[repr(u8)] enum SafeTag`):** The 22-letter tag alphabet `{A, B, C, D, E, F, G, I, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z}`. Excluding `{h, j, k, l}` at the type level guarantees that spatial navigation/rotation (`h/l`) and value sculpting (`k/j`) never collide with radial petals or flash tags anywhere in Cadence.

### 1.2 Bounded Capacities & Timing Constants

All graph collections and pattern structures enforce deterministic hard bounds at validation and deserialization boundaries:
- **Timing resolution:** `TICKS_PER_BEAT = 960` (rational `960 PPQ`, divisible evenly by `2`, `3`, `4`, `5`, `6`, `8`, `10`, `12`, `15`, `16`, `20`, `24`, `30`, `32`, `40`, `48`, `60`, `64`).
- **Graph bounds:** `MAX_NODES = 1_024`, `MAX_WIRES = 4_096`, `MAX_GROUPS = 128`, `MAX_GROUP_MEMBERS = 256`, `MAX_MODULES_PER_ZONE = 24` (per `Poly` group or compiled voice chain), `MAX_MACRO_PINS = 16`.
- **Musical bounds:** `MAX_BARS = 2_048`, `MAX_CHORD_TONES = 8`, `MAX_RATCHET = 8`, `MAX_SECTION_INHERITANCE_DEPTH = 8`, `MAX_PATTERN_EVENTS = 4_096`.
- **Engine pool bounds:** `MAX_POLY_VOICES_PER_GROUP = 32` (within the engine's global `VOICES = 256` pool), `MAX_AUDIO_CHANNELS = 128`, `MAX_INSTRUMENTS = 128`, `MAX_CHOKE_GROUPS = 8`.

---

## 2. Four Port Signal Domains (`SignalKind`), 1-Wire `Events` Default & Cross-Port Overrides

Every `OutPort` and `InPort` declares one of four `SignalKind`s. Connections are statically validated at wire creation time with deterministic domain coercions at port boundaries:

| `SignalKind` | Payload Semantics | Accepted Targets & Boundary Coercions |
| --- | --- | --- |
| **`Score`** | Nonlinear section roadmap transition & activation | `Section.Out -> Section.ScoreIn` carries `WirePayload::Score(ScoreEdge)` (nonlinear roadmap flow). `Section.Activate -> Node.ScoreActivate` carries `WirePayload::Activate(ActivationSpec)` to activate root event/control generators while that section plays. |
| **`Events`** | Discrete musical events in rational `960 PPQ` beat/tick time, unifying pitched notes, polyphonic chords, tuplets, ties, and unpitched rhythmic triggers | Feeds `Transform.{MainIn, SideIn}`, `Split.Events`, voice-chain entry `InPort::Events` (1-wire default), explicit cross-port inputs `PitchCv` (`1V/Oct` resolved in active `Harmony` + `capo`), `TrigIn` (gate/strike onset + velocity), `Choke` (voice choke trigger), and `Compressor/Bus.SidechainTrig` (rhythmic ducking). |
| **`Control`** | Scalar modulation streams (`[0, 1]` unipolar or `[-1, 1]` bipolar) and `Harmony` scale/degree streams | Feeds **any modulatable `InPort::Param(ParamId)`** or **`InPort::WireParam { wire, param }`** on any node or wire, `Transform.SideIn` (`Follow`, `Shape`), `Section.HarmonyIn`, `Macro.Value`, and continuous `Cv` / `PitchCv` / `PwCv` / `TrigIn` ports. |
| **`Audio`** | Stereo sample streams (`[f64; 2]` voice-rate, `[f32; 2]` stream-rate) | Feeds any processor/bus `AudioIn` port (multiple incoming `Audio` wires sum linearly) as well as audio-rate modulation ports (`Vco.FmIn` through-zero linear FM, `Filter.Cv` filter FM, `Vca.Cv` 4-quadrant ring mod, `Drive.Cv`, `Resonator.Cv`). |

### 2.1 1-Wire `Events` Default & Explicit Cross-Port Overrides

- **1-Wire `Events` Default (`InPort::Events`):** Connecting a single `Events` wire to `InPort::Events` on a `Poly` group voice chain or synthesis entry node automatically distributes `Pitch`, `Gate/Trig`, `Velocity`, `Slide`, and per-hit `NoteSpan.locks` across that voice chain (oscillators, samplers, resonators, and envelopes) with zero boilerplate wiring.
- **Explicit Cross-Port Overrides (`PitchCv`, `TrigIn`, `FmIn`, `Choke`):** Explicit wires targeting `InPort::PitchCv`, `InPort::TrigIn`, `InPort::FmIn`, `InPort::PwCv`, `InPort::Choke`, or `InPort::Cv` remain first-class overrides for multi-source modular synthesis. For example, a chord progression node can drive `Resonator.PitchCv` while an independent `Euclidean` node drives `Resonator.TrigIn`, or a percussive trigger can strike `InPort::Choke` directly.

---

## 3. Orthogonal `NodeBody` Taxonomy

Every entity in the graph is a first-class `Node { id, name, muted, solo, group: Option<GroupId>, body: NodeBody }`:

### 3.1 Nonlinear Score Structure (`Score` Domain) & `resolve_section_orchestration` SPOT

- **`Section(SectionSpec)`:**
  - Local conductor fields: `bars: u16`, plus inherit-aware optional overrides `bpm: Option<f64>`, `time_signature: Option<TimeSignature>`, `scale: Option<ScaleSpec>`, `swing: Option<f32>`, and **`capo: Option<i8>`** (`-12..=+12` semitones, validated at mutation and deserialization boundaries).
  - Nonlinear roadmap markers: **`is_segno: bool`** (target for `DalSegno`), **`is_coda: bool`** (target for `ToCoda`), and **`is_fine: bool`** (terminal endpoint honored on return passes).
  - **Unified Activation Wires (`WirePayload::Activate(ActivationSpec)`):** Section part orchestration lives directly on first-class `Section.Activate -> Node.ScoreActivate` wires carrying `ActivationSpec { window: Option<(u16, u16)>, phase_offset_steps: i16, transpose_semitones: i8, pass: Option<u8>, suppress: bool }` — enabling sub-section breaths/entrances (`window`), pass-scoped overrides (`pass`), per-part timing offsets (`phase_offset_steps`), transpositions (`transpose_semitones`), and inherited part suppression (`suppress`) directly on visible graph cables.
  - **`Δ` Section Inheritance (`base_section: Option<NodeId>`):** When set (acyclic inheritance chain capped at `MAX_SECTION_INHERITANCE_DEPTH = 8`), the section inherits its base section's resolved activations, `HarmonyIn` source, conductor overrides (including `capo`), semantic **`pins: Vec<SectionPin>`**, and **`mute_overrides: BTreeMap<NodeId, bool>`**, layering local `Activate` wires, pins, and mute overrides on top.
  - **Single Authoritative `resolve_section_orchestration` SPOT:** One pure function in `cadence-core` resolves the `base_section` chain, `WirePayload::Activate(ActivationSpec)` wires (with pass-scoped filtering), `pins`, `mute_overrides`, conductor overrides (`bpm`, `time_signature`, `scale`, `swing`, `capo`), and `HarmonyIn` source into `ResolvedSection`. Both `eval/walk.rs` / `eval/compile.rs` (audio compilation) and `crates/app` (Column 0 `§ SCORE`, `Conductor Orbit` Lens, Floating Arrangement Ribbon, Corner Moons) consume `resolve_section_orchestration` directly so orchestration previews and audio playback never diverge.
  - **Nonlinear `Score` Roadmap Wires (`WirePayload::Score(ScoreEdge)`):** `Section.Out -> Section.ScoreIn` carries `ScoreEdge { transition: ScoreTransition, pickup_steps: i8 }`:
    - `ScoreTransition::Next` — unconditional advance (default).
    - `ScoreTransition::VoltaPass { pass: u8 }` — conditional ending branch taken on pass `pass` (`1..=32`).
    - `ScoreTransition::LoopBack { repeats: u8 }` — loops back (including self-loops `Section A -> Section A`) for `repeats` iterations (`1..=64`).
    - `ScoreTransition::DalSegno` — jumps back to the project's `is_segno` section (entering return-pass semantics for `ToCoda` / `Fine`).
    - `ScoreTransition::DaCapo` — jumps back to `project.start_section` (entering return-pass semantics for `ToCoda` / `Fine`).
    - `ScoreTransition::ToCoda` — jumps forward to the project's `is_coda` section when taken on a return pass (or explicitly targeted).
    - `ScoreTransition::Fine` — terminates the unrolled score cleanly at the end of a `is_fine` section on a return pass.
    - `pickup_steps: i8` (`-64..=+64`) — signed anacrusis overlap shifting entry relative to the bar boundary.

### 3.2 Rational `960 PPQ` Material, Curve & Macro Generators (`Events` & `Control` Domains)

- **`Notes(NotesSpec)` (Exact Rational `960 PPQ` Multi-Pitch Pattern):**
  - `length_bars: u16` (`1..=MAX_BARS`), `events: Vec<NoteSpan>` (bounded to `MAX_PATTERN_EVENTS = 4_096`).
  - **Meter-Derived Bar Ticks:** Bar duration in ticks is computed dynamically from the active `TimeSignature` via:
    $$\text{bar\_ticks}(\text{ts}) = \text{beats\_per\_bar} \times 960 \times \frac{4}{\text{beat\_unit}}$$
    yielding exact rational bar lengths across all meters (`4/4` = `3_840`, `3/4` = `2_880`, `5/4` = `4_800`, `7/8` = `3_360`, `6/8` = `2_880`, `7/16` = `1_680`) without hardcoding `4/4` (`3_840`).
  - **Exact Rational Subdivisions, Tuplets & Ties:** At `TICKS_PER_BEAT = 960`, binary and odd subdivisions represent exact integer ticks with zero floating-point drift:
    - `/2` (eighth) = `480` ticks
    - `/3` (eighth triplet) = `320` ticks
    - `/4` (sixteenth) = `240` ticks
    - `/5` (sixteenth quintuplet) = `192` ticks
    - Sustained ties (`=`) extend `dur_tick` across beat and bar boundaries seamlessly.
  - **Multi-Pitch `NoteSpan`:**
    ```rust
    pub struct TupletGroup {
        pub actual: u8,     // e.g. 3 for triplet, 5 for quintuplet
        pub normal: u8,     // e.g. 2 for 3:2 triplet, 4 for 5:4 quintuplet
        pub group_id: u16,  // ties sibling tuplet notes together for Phrase Bloom rendering
    }

    pub struct NoteSpan {
        pub start_tick: u32,                     // Exact onset in 960 PPQ ticks within the pattern
        pub dur_tick: u32,                       // Exact gate/tie duration in 960 PPQ ticks (>= 1)
        pub tuplet_group: Option<TupletGroup>,   // Optional rational tuplet bracket metadata
        pub notes: Vec<PitchSpec>,               // 1..=MAX_CHORD_TONES (8) polyphonic chord tones
        pub velocity: f32,                       // 0.0..=1.0
        pub probability: f32,                    // 0.0..=1.0
        pub ratchet: u8,                         // 1..=8
        pub slide: bool,                         // Legato portamento / acid slide flag
        pub locks: Vec<(ParamTarget, f32)>,      // Optional per-hit parameter locks
    }
    ```
  - Each tone in `notes` is a `PitchSpec`: `Trigger` (unpitched drum/percussion hit), `Midi(u8)` (`0..=127`), or `Degree { degree: i8, accidental: i8, octave: i8, chord: ChordVoicing }`, supporting both authored polyphonic voicings in `notes` and scale-relative degree chords up to `MAX_CHORD_TONES = 8`.
- **Neo-Riemannian `P / L / R` & Chord Analysis SPOT (`crates/core/src/music.rs`):**
  - Pure triad transformation operators operating on pitch-class triads `(root_pc, TriadQuality::{Major, Minor})`:
    - **`P` (Parallel):** flips major ↔ minor keeping the fifth fixed (e.g., `C maj` ↔ `C min`).
    - **`L` (Leading-Tone Exchange):** shifts the root of a major triad down 1 semitone (or fifth of a minor triad up 1 semitone), preserving two common tones (e.g., `C maj` ↔ `E min`).
    - **`R` (Relative):** shifts the fifth of a major triad up 2 semitones (or root of a minor triad down 2 semitones), preserving two common tones (e.g., `C maj` ↔ `A min`).
  - Pure **chord-name analyzer** resolving any active set of MIDI notes (`1..=MAX_CHORD_TONES`) to canonical chord symbols (triads, inversions, sus2/sus4, 7ths, 9ths, slash basses) shared across `cadence-core` and `cadence-app` (TR Harmony & Groove Corner Moon and `Phrase Bloom` Lens).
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
  - One composable primitive unifies **drum kits**, **pitched multi-zone samplers**, **velocity-layered synths**, and **keyboard splits**:
    ```text
    Kit Groove  ──▶ [ 909 Split ] ──(C1/36)─────────▶ [Kick: Vco -> Env -> Vca]   ──┐
                                  ──(D1/38)─────────▶ [Snare: Smpl -> Filter]     ──┼──▶ [909 Bus] ──▶ Drums Bus
    Euclid Hats ─────────────────▶───────────────────▶ [CH: Smpl -> Vca] (Choke 1) ──┤
                                  ──(A#1/46)────────▶ [OH: Smpl -> Vca] (Choke 1) ──┘
                                                     └── Kick also taps Bass Comp.SidechainTrig
    ```
  - **1 wire in, 1 wire out:** A pattern connects to a kit with one wire (`Pattern -> Split`), and the kit sums cleanly through a `Bus` (`Kit Bus -> Drums Bus`).
  - **Open-modular freedom:** Any external pattern can target a single pad directly bypassing `Split`; any subset of pads can splice dedicated FX before summing; any individual pad can tap another node's `SidechainTrig` or `Cv` port; and the same `Split` node builds multi-zone pitched samplers or left/right keyboard splits.
- **`Transform(TransformOp)` (`Events -> Events`, 18 Atomic Operators) & `Variation(VariationSpec)`:**
  - Each operator is an atomic node (`1` node = `1` operator) with its own `NodeId`, mute/bypass (`m`), dissolve (`x -> x`), and modulatable `ParamSpec`s, operating polymorphically over rational `960 PPQ` `Notes`, chords, triggers, and `Euclidean` streams (evaluated across arbitrary-depth chains via `evaluate_events_window_with_provenance`):
  - **Pitch & Harmony (5):** `Transpose { amount, mode: TransposeMode::{Semitones, Degrees} }`, `Fold { low_midi, high_midi }`, `Arp { mode, rate_div, octaves, gate }`, `Follow { voice_lead }`, `ExtractContour` (derives pitched melodic contour from a polyphonic source).
  - **Dynamics (1):** `Velocity { scale }`.
  - **Time, Groove & Combinators (12):** `TimeScale { num, den }`, `Swing { amount }`, `Rotate { steps }`, `Reverse`, `Ratchet { count, decay }`, `Degrade { prob, seed }`, `Every { period, cycle_hit, op }`, `Mask` (gates `MainIn` by `SideIn` `Events`), `Shape` (scales velocity/gate of `MainIn` by `SideIn` `Control`), `ExtractRhythm` (strips pitch into pure trigger groove), `Concat`, `Stack`.
  - **`Variation(VariationSpec)`:** Non-destructive musical variation node applying deterministic seeded embellishments, accents, and density shifts downstream of any shared event source.

### 3.4 Synthesis, Modulation, Studio DSP & Buses (`Audio` & `Control` Domains)

All DSP nodes compose `cadence_core::dsp::*` exclusively (see [DSP & Audio Engine](dsp-and-audio-engine.md) for exact transfer functions and parameter ranges):
- **Audio Sources (4):** `Vco`, `Sampler` (with RIFF metadata, loop crossfade, and `1..=64` slices), `Noise`, `AudioIn` (hardware input stream).
- **Signal Modulators (2):** `Env` (`Adsr` / `HoldDecay` + multi-burst), `Lfo` (free `Hz` or tempo-synced).
- **Processors (11 — usable inside `Poly` voice groups, `Split` pad chains, AND as continuous stream processors):** `Filter` (`Svf`, `LowPass6`, `AcidLadder`), `Drive` (`Tape`, `HardClip`, `Fold` 2× oversampled), `LoFi`, `Resonator` (32-mode modal bank), `Vca` (amp / 4-quadrant ring mod), `Eq` (HPF + 3-band), `Compressor` (soft-knee + sidechain), `Limiter` (`1.5 ms` lookahead + PDC), `Chorus`, `Delay` (`PingPong` / `Stereo`), `Reverb` (8×8 Hadamard FDN).
- **Console Buses (1):** `Bus(BusSpec)` (`Gain` `-inf..+6 dB` console power taper, `Pan`, `Width`, `BusRole::{Group, Return, Master}`, plus ordered owned **`inserts: Vec<NodeId>`** chains). Every project contains one non-deletable `Master` sink `Bus`. Auxiliary sends are attenuated `Audio` `SmartWire`s (supporting both `pre_fader: true` and post-fader tapping, including secondary sends off serial FX nodes) into `Return` or `Group` buses.

### 3.5 Canonical Open-Graph Demo Project (`graph/demo.rs`)

`canonical_open_graph_project()` constructs a self-contained 100% synthetic showcase graph exercising decoupled shared material (`Chord Harmony`, `Seed Motif`, `Chorus Hook`, `Sub Rolling`, `Pocket Swing`, `Kit Groove`, `Euclid Hats`, `Motif Xform`, `Rise Curve`) routed across `Poly` synths, `Split` percussion chains, `Macro`s, FX returns, and a nonlinear score roadmap (`Intro -> Verse [Segno] -> Turnaround [Volta 1 / LoopBack] -> Chorus [Volta 2 / To Coda] -> Bridge Δ [Capo +3 st / D.S.] -> Coda [Fine]`).

---

## 4. Unified `SmartWire`, `WirePayload::Events` & Modulation Precedence

```rust
pub struct SmartWire {
    pub id: WireId,
    pub from: (NodeId, OutPort),
    pub to: (NodeId, InPort),
    pub payload: WirePayload,
    pub muted: bool,
    pub pre_fader: bool,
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
    Score(ScoreEdge),               // Next | VoltaPass | LoopBack | DalSegno | DaCapo | ToCoda | Fine + pickup_steps
    Activate(ActivationSpec),       // Section.Activate -> Node.ScoreActivate (window, phase, transpose, pass, suppress)
}
```

Every `SmartWire` payload exposes typed wire parameters sculptable directly at the cable midpoint (`w`):
- `WirePayload::Signal`: `Amount`, `Mode`, `Curve`, `RangeMin`, `RangeMax`, `PreFader`.
- `WirePayload::Events`: `low_midi`, `high_midi`, `low_vel`, `high_vel`, `choke_group`, `transpose` (plus optional `root_override`).
- `WirePayload::Score`: `Transition` (`Next` / `VoltaPass` / `LoopBack` / `DalSegno` / `DaCapo` / `ToCoda` / `Fine`), `Repeats` / `Pass`, `PickupSteps`.
- `WirePayload::Activate`: `Win Start`, `Win End`, `Phase`, `Transpose`, `Pass`, `State` (Active / Suppressed).

### Single Parameter Evaluation Law

Both `cadence-core::eval` (audio compilation) and `cadence-app::view` (live UI rings, `Filter` modulation sweep corridors, and meters) evaluate effective parameter values through one function `resolve_effective_param`:
1. **Base:** Node's authored `norm ∈ [0.0, 1.0]`, overridden by the active `Section`'s `SectionDelta::Pin` if present, or overridden by an active live performance `LiveValue` ride if held.
2. **Incoming `Control` `SmartWire`s** (Macros, Curves, LFOs, Envelopes) ordered deterministically by `WireId`:
   - Shaped signal $s' = \text{curve}(s) \cdot \text{amount}$.
   - `CombineMode::Set`: $v \leftarrow \text{remap}(s', \text{range})$.
   - `CombineMode::Add`: $v \leftarrow \text{clamp}(v + s', \text{range})$.
   - `CombineMode::Mul`: $v \leftarrow \text{clamp}(v \cdot (1 + s'), \text{range})$.
3. **Per-Voice Locks:** `NoteSpan.locks` apply as per-voice offsets inside `ModularVoice` on note onset.

---

## 5. Encapsulated `Group` Containers (`GroupKind`, `GroupScope` & `GroupOutputStage`)

`Group` combines transparent cross-boundary node addressing with clean semantic container roles and an optional output stage:

```rust
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub kind: GroupKind,            // Visual | Voice | Kit | FxChain
    pub scope: GroupScope,          // Visual | Poly { voices, legato, glide_ms }
    pub output: GroupOutputStage,   // gain, pan, muted, solo
    pub members: BTreeSet<NodeId>,
    pub folded: bool,
    pub macro_pins: Vec<(SafeTag, String, NodeId, ParamId)>,
}
```

- **Cross-Boundary Transparency:** External nodes (`Macro`, `Curve`, sidechain `Events`, audio taps) wire directly to any internal `(NodeId, InPort)` inside a `Group`. Folding a `Group` proxies member endpoints visually to the `Group` card in the derived Causal Starfield (`StarfieldLayout`) while leaving all `SmartWire` IDs and audio semantics unchanged.
- **Entry Focus on Unfold:** Unfolding or peeking inside a `Visual` kit group lands focus directly on its entry `Split` node, keeping navigation anchored with zero stranded sub-graph islands. Ephemeral fold/peek browsing never dirties the document or pushes Undo.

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

## 7. Nonlinear Score Walk, Execution Compiler & Unified Audition (`cadence-core::eval`)

1. **Explicit `CompileContext<'a>`:** All evaluation, compilation, offline rendering, and validation entry points receive an explicit `&CompileContext<'a>` carrying external read-only resources (resolved filter groove banks, sample metadata) with zero global mutable state.
2. **Bounded Nonlinear `walk_score(&Project) -> ScoreTimeline`:**
   - Traverses `Score` wires starting from `start_section`, tracking per-section pass counters, return-pass state (`DalSegno` / `DaCapo` active), and bounded step/bar limits (`MAX_BARS = 2_048`) to guarantee cycle-safe termination for arbitrary combinations of `Next`, `VoltaPass { pass }`, `LoopBack { repeats }` (including self-loops), `DalSegno`, `DaCapo`, `ToCoda`, and `Fine`.
   - Applies `pickup_steps` anacrusis overlaps, evaluates `resolve_section_orchestration` across `base_section` chains (resolving `WirePayload::Activate(ActivationSpec)` window/phase/transpose/pass/suppress edges, `SectionDelta::{Pin, MuteOverride}`, `capo`, and conductor overrides), and builds the mixed-meter `BarMap`.
   - Emits per-span `pass_index`, `pass_total`, meter-derived `960 PPQ` tick span length, and active rig/part density summaries consumed identically by real-time transport, offline WAV/stem rendering, `--check`, and the Floating Arrangement Ribbon.
3. **`compile_execution_plan_with_live(&Project, &CompileContext, live_values, sample_rate)`:**
   - **Rational `960 PPQ` Event Lowering:** Evaluates `NotesSpec` spans (`start_tick`, `dur_tick`, tuplets, ties, polyphonic `notes`, `ratchet`, `probability`, `locks`), `Euclidean` generators, `ActivationSpec::{window, phase_offset_steps, transpose_semitones}` + `capo`, and `TransformOp` / `Variation` chains in exact rational beat/tick time before lowering to fractional sample offsets.
   - **`GroupScope::Poly` & `Split` Voice Chains (1:1 Open-Graph Lowering):** Lower directly 1:1 onto native 1-zone `ScoreInstrument`s and dedicated `Audio` channels (`MAX_AUDIO_CHANNELS = 128`, `MAX_INSTRUMENTS = 128`, `MAX_GROUPS = 16`, `MAX_RETURNS = 8`, `MAX_EFFECT_DEVICES = 256`) executed on `cadence-engine`'s zero-allocation `f64` `ModularVoice` pool (`VOICES = 256`). Every pad/voice chain feeds its downstream `Bus` or FX branch naturally while preserving cross-instrument choke scoped by `(choke_scope_id, choke_group)` and explicit `InPort::Choke` triggers.
   - **Continuous & Cross-Port Nodes:** DSP and `Bus` nodes outside voice-cloned groups compile into a single Kahn-ordered stereo stream DAG (`z⁻¹` back-edges bounded via `voice_guard_f64`) with automatic `Limiter` lookahead Plugin Delay Compensation (`pdc_delay`) across parallel branches into `Bus` and `Master` nodes.
   - **Independent Port Triggers:** Events targeting `PitchCv` update pitch state without retriggering envelopes, while events targeting `TrigIn` fire onset gates without clobbering pitch, and `Choke` triggers clean voice choke fades.
   - **Tiered Incremental Patching:** `eval::patch_execution_plan_param` patches `UpdatePolicy::OnTrigger` parameter changes in place without re-running full graph DFS validation or rebuilding the `SampleBank`.
4. **Unified Audition Slicing (`AuditionSession`):**
   - Auditioning **any** `NodeId` compiles an isolated preview slice from that node through its downstream audio path (or a clean default preview voice for unconnected `Events` nodes, and an attack-aware gated reference note for bare synthesis/processor nodes with clean release tail drain on stop), feeding the dedicated post-mute Cue/Preview bus and live UI oscilloscopes.
