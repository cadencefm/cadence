# Material Graph, Domain Model & Single-Clock Timing

For production-grade timing, judge a gesture by the music heard at its boundary and by the editable result on replay. See [regression testing and quality assessment](../verification.md#regression-testing-and-quality-assessment).

This specification defines Cadence's pure in-memory song domain (`cadence-core`), authoritative capacity bounds, parse-don't-validate domain invariants, Unified Rack-as-Channel ownership, universal `EntityRef` / `ParamRef` addressing, single-clock timeline and performance overlay semantics, and flat executable score compilation (`ScoreWindow`). On-disk `serde` DTOs and wire schemas live strictly at the edge (see [Protocols & Persistence](protocols.md)).

> **Target design.** See the [user guide](../guide/02-patterns-and-algebra.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Arrangement Space](arrangement-space.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Lenses & Interaction](lenses-and-interaction.md) · [Protocols & Persistence](protocols.md)

---

## 1. Pure In-Memory Domain Model (`Project`)

Retained musical definitions — not flattened clips or baked audio — are Cadence's source of truth. In-memory domain structs in `cadence-core` carry **zero `serde` dependencies** and enforce structural invariants by type construction (**parse, don't validate**):

```text
Project (pure in-memory domain value)
├── title: EntityName<120>             (validated 1..=120 printable non-control chars, bounded raw length)
├── bpm: Bpm                           (validated finite f64 in 20.0..=300.0)
├── time_signature: TimeSignature      (validated { numerator, denominator }, <= MAX_STEPS_PER_BAR)
├── key: Key                           (root_midi 0..=127 + validated 1..=12 ascending scale offsets, scale[0] == 0)
├── bars: BarCount                     (1..=MAX_BARS)
├── harmony: Option<Id>                (Values(Degrees) node followed by context)
├── feel: Option<SwingAmount>          (0.0..=0.45)
├── nodes: Vec<Node>                   (flat shared DAG: { id, name?: EntityName, body: NodeBody })
├── racks: Vec<Rack>                   (Voice, Bus and Return)
├── master: Rack                       (one mandatory terminal Master)
├── lanes: Vec<Lane>                   (targets a Voice Rack, owns VoiceSlots, launch slots, song placements)
├── sections: Vec<Section>             (reusable bar spans with ConductorSlots, pinned values, node_overrides, items)
├── instances: Vec<SectionInstance>    (disjoint timeline placements of Sections with local values, node_overrides, overrides)
├── ducks: Vec<Duck>                   (lane-triggered sidechain envelopes targeting any Rack Out strip)
├── modulations: Vec<Modulation>       ({ id, name, target: ParamRef, node: Id })
├── macros: Vec<MacroControl>          (up to 8 Project Macros M1..M8)
├── timing: LiveTiming                 (quantized launch/edit boundaries & late tolerance)
└── end: EndRule                       (Loop | Stop | Continue)

LiveFlags (sibling live state — saved beside Project, never undone, never bumps authored revision)
├── muted_lanes / solo_lanes
└── muted_racks / solo_racks           (including Master Rack mute)
```

### 1.1 Unified Rack-as-Channel Model
Every audio/CV signal strip in a project is a **`Rack`** terminating in a **mandatory structural `out: OutStrip` field** (guaranteed present by type — never an optional list element):

- **`RackRole::Voice` (Instrument):** Holds `1..=32` `RackZone`s (each mapping key/velocity ranges, choke group, mute/solo, voice settings, and a per-voice modular graph terminating in its zone `Out`) whose summed stereo output feeds the Rack's stereo processor/modulator chain and terminal `OutStrip`. Multiple `Lane`s may target the same Voice Rack.
- **`RackRole::Bus` (Group) & `RackRole::Return`:** Hold `0` voice zones. Routed child Racks (for `Bus`) or parallel sends (for `Return`) feed directly into the same rack-level stereo processor/modulator graph (allowing LFOs, envelopes, and studio effects directly on buses and returns) and terminate in `OutStrip`.
- **`RackRole::Master`:** Exactly one terminal Master Rack per project (`0` voice zones, no outgoing sends or output target), hosting Master processors/limiters and the final `OutStrip`.
- **Routing invariants:** `Voice → Bus | Master`; `Bus → Bus | Master` (strictly acyclic DAG); `Return → Master` (no outgoing sends); `Master` is the singular sink.
- **Curated Quick Pins (`panel_pins: Vec<PanelPin>`, `0..=16`):** Performance-surface shortcuts into any zone, module, cable, or strip parameter of the Rack.

### 1.2 Universal `EntityRef` & `ParamRef` / `ParamSpec`
- **One `EntityRef`:** Closed enum identifying any addressable object (`Song`, `Section`, `Instance`, `Node`, `Lane`, `Placement`, `Rack`, `Zone`, `Module`, `Cable`, `Pin`, `Effect`, `Send`, `Duck`, `Modulation`, `RackMod`, `RackModLink`, `Macro`) so structural verbs (`Rename`, `Delete`, `Duplicate`, `Bypass`, `Mute`, `Solo`, `Audition`, `Inspect`, `Links`) share one implementation.
- **One `ParamRef` + `ParamSpec` contract:** Every controllable parameter across Racks, Zones, voice Modules, Cables, Out strips, Sends, Effects, Rack Modulators and their Links, Nodes, Lanes, Placements, Song, Sections, and Macros exposes one authoritative `ParamSpec` describing bounds, law/taper, unit, default, parse, format, normalize/denormalize, nudge, reset, and capability class:
  - **`AddressClass::Sound`:** Automatable Rack, Zone, Module, Cable, Out strip, Send, Effect, Rack Modulator, modulation link and sound-only Macro parameters (heard immediately via fast sound-only updates).
  - **`AddressClass::Score`:** `Node`, `Lane`, `Placement`, `Song`, `Section`, and score-bound Macros (recompiles score window and lands on edit boundary).
  - **`AddressClass::Structural`:** Topology/discrete voice or node settings (`VoiceMode`, `Legato`, `LoopMode`, `LoopXfade`, `OneShot`, `TimeScale` ratio, `Every` interval, `Euclidean` steps, `Concat`/`Stack` inputs) — edit-only, rejected by modulation/automation binders by type/capability check.
- **Per-note `TransformOp::Control` 4-tier deterministic resolution:** Resolves control names against the target Voice Rack strictly in order: (1) matching automatable `panel_pins` label, (2) Rack-level parameter or unambiguous cable ID, (3) unique automatable `ModuleParam` across zones/modules (flagging ambiguity if >1), (4) explicit qualified path (`Module.param`, `Zone.param`, `zN.Module.param`, `rack.param`). Unresolved, ambiguous, duplicate, or over-limit links surface structured `ControlWarning` diagnostics.

### 1.3 Authoritative Domain Bounds

| Constant | Value | Meaning |
| :--- | :--- | :--- |
| `MAX_STEPS_PER_BAR` | `64` | Maximum 16th-note steps per bar for any valid `TimeSignature` |
| `MAX_BARS` | `2048` | Maximum arrangement length (`MAX_BARS * MAX_STEPS_PER_BAR = 131_072` max step bound) |
| `MAX_NODES` | `4096` | Maximum nodes in `Project.nodes` |
| `MAX_LITERAL_STEPS` | `1024` | Maximum stored steps for literal `Notes`, `Rhythm`, `Euclidean`, and frozen snapshots |
| `MAX_DEPTH` | `32` | Maximum root-to-leaf DAG depth |
| `MAX_VOICE_RACKS` / `MAX_BUS_RACKS` / `MAX_RETURN_RACKS` | `16` / `4` / `4` | Bounded Rack counts per role (`MAX_RACKS = 24` user racks, `MAX_RACK_SLOTS = 25` including Master) |
| `MAX_LANES` | `32` | Maximum arrangement lanes |
| `MAX_LANE_LAUNCHABLES` / `MAX_LAUNCHABLES` | `32` / `512` | Launchable slots per lane and project-wide |
| `MAX_PLACEMENTS` | `4096` | Maximum total items across Song, Section, and Instance sheets |
| `MAX_LINKS` | `16` | Maximum unique resolved per-note `Control` targets per chain |
| `MAX_GLOBAL_MODULATIONS` | `256` | Maximum global `Modulation` links |
| `MAX_SECTIONS` / `MAX_SECTION_INSTANCES` | `256` / `1024` | Maximum Section definitions and timeline instances |
| `MAX_TRANSACTION_EDITS` | `16_384` | Maximum edits per atomic transaction |
| `MAX_DERIVED_OFFSET` | `1_048_576` | Maximum `\|offset_steps\|` on placements or launchables |
| `MAX_CHORD_TONES` | `5` | Extra stacked voices per `NoteEvent` (up to 6 simultaneous notes) |
| `MIN_GATE_STEPS` / `MAX_GATE_STEPS` | `0.05` / `64.0` | Validated note and chord-tone gate duration bounds in 16th steps |
| `MIN_VELOCITY` / `MAX_VELOCITY` | `0.0` / `1.0` | Validated note velocity bounds (interactive edit floor `0.05`) |
| `MAX_RETRIGGER` | `8` | Maximum sub-slot retriggers per `NoteEvent` (`1..=8`) |
| `MIN_DEGREE` / `MAX_DEGREE` | `-127` / `128` | Scale degree bounds covering full MIDI `0..=127` in any scale |
| `MAX_ZONES` / `MAX_CHOKE_GROUPS` | `32` / `8` | Zones and choke groups per Voice Rack |
| `MAX_MODULES_PER_SCOPE` / `MAX_RESONATORS_PER_ZONE` / `MAX_CABLES_PER_SCOPE` | `24` / `4` / `64` | Modules, modal resonators, and cables per zone or rack chain |
| `MAX_PANEL_PINS` | `16` | Curated Quick Panel pins per Rack |
| `MAX_SENDS_PER_RACK` / `MAX_DUCKS` | `4` / `16` | Parallel sends per Rack `Out` and sidechain ducks project-wide |
| `MAX_PROJECT_MACROS` / `MAX_MACRO_BINDINGS` | `8` / `16` | Project Macros `M1..M8` and bindings per Macro |
| `MAX_BOUNDARY_BARS` / `MAX_LATE_TOLERANCE` | `64` / `4` | Maximum `Boundary::Bars` span and late-tolerance steps |
| `LIVE_RING_BARS` / `LIVE_RING_STEPS` | `64` / `1024` | Sliding live compilation ring horizon |
| `MAX_PROJECT_BYTES` | `16 MiB` | Bounded project file read/write limit (`cadence-core::store` / `cadence-formats`) |

### 1.4 Musical Primitives, `BarMap`, Sheets & Context
- **Note events:** Sparse `NoteEvent` records carrying `step`, fractional `offset ∈ [0.0, 1.0)`, `Pitch::{Degree { degree, accidental } | Midi(u8)}`, `velocity`, `gate`, `StepCondition { turn, every }` (`1 <= turn <= every <= 16`), `probability`, `retrigger` (`1..=8`), and up to 5 `ChordTone`s. `NAMED_SCALES` provides the 13 authoritative built-in scales.
- **Meter & `BarMap`:** Validated `TimeSignature` (`denominator ∈ {2, 4, 8, 16}`, `1 <= numerator <= 32`, `steps_per_bar <= 64`, compound `/8` grouping for `6/8`, `9/8`, `12/8`, …). `BarMap` uses O(1) `Uniform` representation when no section overrides meter, and contiguous `Variable` `BarSpan`s otherwise, governing arrangement length, `BBB.B.S` formatting, snapping, and quantized launch boundaries.
- **Sheets & Context:** Layered sheet precedence (`Live > descending-start Instance overrides > Section items > Song placements`, with `Item::Silence` occluding lower sheets) and Conductor (`Song → Section → Instance`) vs. Voice (`Lane → Placement`) inheritance are defined in [Arrangement Space](arrangement-space.md).

---

## 2. Node Algebra & Stateless Evaluation

Every `Node { id, name, body }` in `Project.nodes` has a statically validated `(NodeType, period: u64)` signature across 4 output types (`Notes`, `Rhythm`, `Values(Degrees)`, `Values(Normalized)`), rejecting cycles, type mismatches, non-positive periods, and depth `>= MAX_DEPTH`. Unnamed 0-pointer nodes are garbage-collected to a fixed point on every transaction except gain and pan writes; unnamed 1-pointer nodes render inline inside their consumer.

### 2.1 Generators & Variations (6)

| `NodeBody` Variant | Bounds & Semantics | Output Type | Natural Period |
| :--- | :--- | :--- | :--- |
| `Notes` | `length_steps: 1..=1024`, sparse `events` (`ev.step < length_steps`) | `Notes` | `length_steps * lcm(condition.every)` |
| `Rhythm` | `steps: Vec<bool>` (`1..=1024`) | `Rhythm` | `steps.len()` |
| `Values` | `unit`, `period`, `mode` (`Hold`/`Ramp`), unique sorted `points` | `Values(unit)` | `period` |
| `SeededValues` | `unit`, `period`, `seed`, `min <= max` (SplitMix64, `Hold`) | `Values(unit)` | `period` |
| `Euclidean` | `0 <= pulses <= steps <= 1024`, `rotation` (Bjorklund) | `Rhythm` | `steps` |
| `Variation` | `base: Id` (`Notes`), sparse `StepChange` overrides (`step < base_period`) | `Notes` | `base_period * lcm(condition.every)` |

### 2.2 All 18 Composable Transforms (`NodeBody::Apply`)

| `TransformOp` | Input Types (`main`, `side`) | Parameters & Bounds | Bypass | Output & Period | Semantics |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `Follow` | `Notes`, `Values(Degrees)` | — | Yes | `Notes`, `lcm` | Shifts degree pitches & chords by rounded degree curve at `time + offset` |
| `Mask` | `Notes`, `Rhythm \| Notes` | — | Yes | `Notes`, `lcm` | Passes `main` events only where `side[0]` is active |
| `Transpose` | `Notes` | `semitones: -96..=96` | Yes | `Notes`, `p` | Chromatically transposes degree pitches; MIDI notes pass through |
| `Velocity` | `Notes` | `scale: 0.0..=2.0` | Yes | `Notes`, `p` | Multiplies note & chord velocities, clamped `0.0..=1.0` |
| `Shape` | `Notes`, 1–2 `Values(Norm)` | — | Yes | `Notes`, `lcm` | Scales velocity by `side[0]` (`0.01..=1.0`) and optional gate by `side[1] * 2.0` |
| `Control` | `Notes`, `Values(Norm)` | `target: EntityName<120>` | Yes | `Notes`, `lcm` | Attaches per-note control lock sampled at `time + offset` |
| `NotesFromValues` | `Values(Degrees)`, `Rhythm \| Notes` | `degree_offset: -63..=63`, `velocity`, `gate` | No | `Notes`, `lcm` | Emits notes on rhythm sub-step offsets with `degree = round(val) + offset + 1` |
| `TimeScale` | Any | `num: 1..=16`, `den: 1..=16` | No | Same, scaled | Compresses/expands timing and scales gate by `den/num` |
| `Swing` | `Notes` | `amount: 0.0..=0.45` | Yes | `Notes`, `lcm(p, 2)` | Delays odd steps by `amount`, carrying `offset + amount >= 1.0` cleanly |
| `Ratchet` | `Notes` | `count: 1..=8` | Yes | `Notes`, `p` | Subdivides hits into `count` retriggers (`5%` taper floored at `0.5×`) |
| `Shift` | Any | `steps: -64..=64` | Yes | Same, `p` | Rotates node in time (`source(time - steps)`) |
| `Reverse` | Any | — | Yes | Same, `p` | Exact period involution, mirroring fractional `offset > 0` to `1.0 - offset` |
| `Chance` | `Notes \| Rhythm` | `probability: 0.0..=1.0`, `seed` | Yes | Same, `p` | Deterministic per-hit gate via SplitMix64 `det_hash < probability` |
| `Every` | Two same-type nodes | `interval: 2..=64` | No | Same, `lcm(p_m*i, p_s)` | Evaluates `side[0]` on every `interval`-th cycle of `main` |
| `Arp` | `Notes` | `mode` (`Up`/`Down`/`UpDown`/`Random`), `rate: 1..=4` | Yes | `Notes`, `p` | Steps pitches held at `time` at `rate`/step |
| `RangeFold` | `Notes` | `0 <= low <= high <= 127`, span `>= 11` | Yes | `Notes`, `p` | Octave-folds degree pitches & chords into `[low, high]` (enforced on write & validation) |
| `Concat` | Any + `0..=15` same-type | — | No | Same, `sum(p_i)` | Sequences up to 16 inputs end-to-end |
| `Stack` | `Notes \| Rhythm` + `0..=15` | — | No | Same, `lcm(p_i)` | Layers up to 16 inputs simultaneously |

- **Pure stateless evaluation, scoped `node_overrides`, & stage provenance (`trace_step`):**
  - Offline rendering, sliding-ring compilation, and UI previews evaluate through one stateless memoized evaluator (`det_hash` SplitMix64 + shared temporal step-mapping function) so querying any step in any order is bit-identical.
  - **`Section` and `SectionInstance` `node_overrides: Vec<(NodeId, NodeId)>`:** Threaded through `EvalContext` (instance overrides taking precedence over section overrides, checked acyclic at transaction commit), allowing visit-local or section-local edits to a shared upstream node (e.g. `Chord Cell`) to reach every consuming branch inside that visit (`Lush Pad` and `Arp Shimmer`) without duplicating downstream transform chains.
  - **Stage-level provenance query (`trace_step`):** Pure read-only query over the same stateless evaluator returning the per-stage input/output values and sheet-resolution reason (`Sounded`, `MaterialRest`, `ExplicitSilence`) at any `(visit, lane, step)` — powering Material Rack's `Trace step` ribbon, `INPUT → OUTPUT` transform diffs, and Score `Compare` overlays with zero audio-path cost.

---

## 3. Atomic Transactions & Reference Integrity

All persistent document edits execute as atomic transactions (`EditTx`, up to `MAX_TRANSACTION_EDITS`) against a candidate `Project` snapshot; any failure discards the candidate completely:

1. **Monotonic stable IDs:** Entity IDs (`Id = u64`) are monotonically allocated and never recycled across undo/redo.
2. **Centralized reference pruning:** Removing or replacing *any* entity (`Node`, `Lane`, `Section`, `SectionInstance`, `Rack`, `Zone`, `Module`, `Cable`) runs one centralized pruning pass that cleans dangling `panel_pins`, `modulations`, `section.values`, `instance.values`, `macros[*].bindings`, `placement` references, and `ContextMode::Instance` anchors, followed by fixed-point unnamed-node GC.
3. **Structural invariance:** Rack role and module/processor kinds are type-invariant for the lifetime of an entity ID; every Voice Rack keeps `>= 1` zone, every Rack/Zone carries its mandatory `Out` strip/module by type, and every sample locator across all zones is project-relative or a catalog label (absolute paths rejected).
4. **No duplicate edit paths:** Parameter updates (including cable amounts, strip gains, sends, and node/conductor parameters) flow through one unified `SetParam(ParamRef, value)` edit rather than parallel bespoke edit variants.

---

## 4. Single-Clock Timeline & Live Performance Overlay

- **Single monotonic clock (`Timeline`):** An ordered non-empty list of `Segment { from, song, region, end }` maps transport steps onto song steps in O(log n) for arrangement playback, looping sections, `EndRule::{Loop, Stop, Continue}`, and unbounded `Keep` extensions.
- **Quantized `Boundary` & late tolerance:** Live changes (`Song`, `Flags`, `Launch`, `Timeline`, `Release`, `ReleaseAll`) land on `Now`, `Beat`, `Bar`, `Bars(1..=64)`, or `Cycle(node)` using `BarMap` meters. When playing, late-tolerance snapping (`0..=4` steps) catches just-late presses onto the preceding boundary; `LiveValue` rides take effect immediately.
- **Staging & sliding ring:** `StagedChange` batches launches, releases, mutes/solos, and section jumps onto one boundary. Live playback compiles a rolling `LIVE_RING_STEPS` (`1024`) horizon and extends smoothly ahead of playback or on rewind.
- **Explicit `CompileContext`:** Compilation takes explicit `(Project, PerformanceState, &CompileContext)` (carrying the active external `FilterGrooveCatalog` — zero global state or empty fallback stubs).

### Keeping a performance

A bar selection identifies a transport interval. Use the recorded meter and timeline to find its boundaries. A bar can contain several different phrases or a gap. The unit of reconstruction is the interval for which a particular lane has the same effective source and clock.

1. Replay the recorded state up to the selection. Split the selected half-open interval at timeline jumps and wraps, effective changes to the performance, and each selected lane's resolved placement, sheet and silence edges. Use the same sheet resolution as playback, including pickups that start before their owning section.
2. Map the audible pieces to the destination. Song passages retain their song positions. A loop captured across repetitions unfolds from the chosen Score position in performance order. Preserve phase, offsets, fractional onsets, local exceptions and the effective conductor. Preserve sharing where the heard definition still matches. If it changed during the take, preserve the distinct versions needed for replay.
3. Project the selected launches, notes and parameter rides separately. A retained ride over time needs editable automation, including the return to its underlying driver on release. Keeping a single live value at the cursor is a separate operation. Identify unsupported events, conflicting destinations and any loss of timing before the musician accepts the edit.
4. Compare replay and the proposed result at the corresponding musical positions. Acceptance changes only the selected content in one transaction. Failure or cancellation leaves the take and document available. Undo restores the previous Score.

**Example.** A 16-step bar plays A for eight steps and B for eight steps. With no performance changes, keeping that bar preserves A then B, even though there is no journal event at step eight. Repeat with a gap, then with explicit Silence over a sustained lower sheet. The latter must continue to block that sheet.

---

## 5. Flat `ScoreWindow` Compilation & 5-Tier Precedence

Both full song compilation and sliding-ring live compilation emit one flat, zero-allocation-friendly `ScoreWindow`:

- **`time_signature`, `bpm`, and optional `step_bpm`:** Effective per-step tempo map aligned to step ranges (omitted when tempo is uniform so sound-only tempo updates apply instantaneously).
- **`racks` (`ScoreRack` array):** Each Rack carries its compiled voice-zone DAGs (Kahn topological order with deterministic `z-1` feedback flags, `lifetime_envs`, `env_gated_vcas`, and `post_gate_tail_slots` covering every tail-holding module including `Filter`, `Drive`, `LoFi`, `Resonator`, and `Out`), compiled rack-level processor/modulator graph, `OutStrip` parameters, sends, ducks, and topological routing order with differential PDC delays.
- **`events` + `step_ranges` + `locks`:** Flattened hits sorted by `(step_slot, offset, rack_idx, lane_order)` for O(1) RT lookup, carrying `lane_id` (for ducks), fractional `offset`, resolved MIDI/velocity/gate, inline chord tones, and per-note parameter lock slices.
- **`mod_lanes` & `provenance`:** Sparse normalized automation lanes obeying the **Value Rule** (unmodulated parameters emit no lane and read native values directly), plus event provenance for inspection.

The score owns one immutable set of hits, step ranges, locks, required Racks and origins. A mix change can share those notes while rebuilding the sound, automation and tempo. Arrangement edits, previews and same-project history use the same compatibility check. Live playback retains at most one evaluated segment. A new ring position, timeline, launch, lane mute or solo, or score control needs a fresh evaluation. Auditions and windows spanning multiple revisions always evaluate in full.

Gain and pan apply immediately to the heard mix and each queued song revision. A fader move leaves the scheduled steps of launches, releases, lane flags and arrangement jumps intact. A take must reproduce both the move and the subsequent transitions at their original steps.

The score stores each sampler marker in its native or normalized units. A frame lane distinguishes a written value from a pin in frames and a live, curve or Macro value in normalized units. Resolve the full crop and loop at trigger time against the decoded buffer. The same resolution supplies the Sound Rack readouts. A missing sample has no frame scale.

### Sound automation between steps

A control interval belongs to the source active when that step begins. A ride, pin, release or section override takes effect on its own step. Until then, an authored Ramp continues on its own clock. Hold changes at the next transformed breakpoint, which can fall inside a song step. Live values and native frame pins stay fixed for their interval. A reversed chain selects the child being entered. A live ring stores its final interval independently of the next physical slot.

For example, if a pan ramp rises from 0.5 to 0.6 during step 3, it reads 0.55 at step 3.5 even when a live ride lands at 1.0 on step 4. Render and replay must agree on the first changed frame. Gain scale and fader trim each follow their own source.

Prepare written motion off the audio thread. The callback consumes immutable results without traversing the Material graph. Preserve the turns and edges of playable gestures. Judge very fast motion by the resulting contour, tempo and destination. Bound preparation before expanding repeated detail. Any reduction in resolution applies only to prepared output. The source remains editable at its original resolution.

A prepared lane holds flat periodic breakpoints and the clock for each source interval. Compose speed as a reduced ratio and keep fractional musical time through playback. Repeat a joined interval only while its enclosing source owns it. Live ring storage can rotate without changing which side of an edge the musician hears. A driven Shift selects a whole-step offset at the start of each song step. Consecutive identical offsets share the same motion.

The engine samples note attacks and the sends that route those triggers at the hit position. Sustained controls follow the same musical clock. Each destination owns its response to rapid motion and manual edits. It cannot pull a later edit into earlier audio. See [automation timing targets](../verification.md#automation-timing-targets).

### Exact 5-Tier Parameter Precedence
One pure resolver shared by compilation and live UI projection resolves every automatable `ParamRef` in strict descending order:

1. **Live value** (`PerformanceState.live_values`)
2. **Direct `Modulation`** (song-clock `Values` node)
3. **Section / Instance pinned value** (`SectionInstance.values` over `Section.values`)
4. **Project Macro fan-out** (`min + (max - min) * x`, supporting inverted ranges; highest macro index wins on collision)
5. **Written constant** (authored domain value)

The parameter descriptor owns the unit, bounds, default, taper, text grammar, display and nudge increments. Transpose, dynamics and swing use the same musical units wherever they occur. The destination port determines the range and units of a cable amount.

A hand edit continues an active ride, including a keyboard nudge or exact entry. Direct curves also take hand edits as rides except on output gain, where the fader edits trim. A pinned Macro accepts a manual ride while the pin remains intact. An explicit `SetMacro` command writes the authored value.

**Multiplicative Rack `Out` Gain Rule:** Macro bindings and section pins targeting a Rack's `Out` gain drive fader trim directly (via the `+6 dB` console power taper), whereas direct `Modulation` (and live overrides on it) compiles to an independent multiplicative gain scale so fader trim, modulation curves, and sidechain ducks compose cleanly (`gain * scale * duck`).
