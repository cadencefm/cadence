# Arrangement Space: Nodes, Sheets & Context

Judge a production-grade arrangement by how confidently a musician can follow a shared phrase, change one use and recover the original. See [regression testing and quality assessment](../verification.md#regression-testing-and-quality-assessment).

This specification defines Cadence's arrangement-space material model: addressable nodes, lanes targeting Voice Racks, sections whose sheets override the song beneath them, unified parameter addressing, and musical context resolved by conductor time or by voice. See [Material & Timing](material-and-timing.md) for authoritative bounds, meter mapping, transaction invariants, and score compilation.

> **Target design.** See the [user guide](../guide/02-patterns-and-algebra.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Material Rack and Sound Rack](#material-rack-and-sound-rack) · [Material & Timing](material-and-timing.md) · [Lenses & Interaction](lenses-and-interaction.md) · [Design System](design-system.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md)

---

## 1. Principles

Cadence keeps musical ideas linked. Choose which uses an edit affects, play variations over the arrangement and decide afterwards what to keep.

Four principles govern the model:

1. **Identity is universal and names are optional.** Every musical node is addressable by stable `Id` from the moment it exists. A name is an optional label for finding material again, not a prerequisite for referencing it.
2. **Things point at things.** No glue object exists solely to join two others. A lane points directly at a Voice Rack, a placement points at a node, and a transform points at its main and side inputs.
3. **One rule decides what plays and one decides its context.** What plays is decided by sheets stacked over the arrangement. Context is inherited either by conductor time or by voice.
4. **The target declares its capabilities.** Sound parameters, score parameters and project macros share one `ParamRef` address space. Structural edits require a transaction. Every surface offering a given action uses the same domain operation.

---

## 2. The Model at a Glance

Picture the arrangement as a plane with sheets stacked above it and one shared material graph below it.

![The arrangement plane with section and live sheets above it and the shared graph below](arrangement-space.svg)

Play [Meridian in the interactive figure](arrangement-space-figure.html) to hear the [sixteen-bar example](#121-sixteen-bars). Pause at the Chorus pickup, switch between Own and Follow, then inspect the Hats lane in bar 14. The recording plays the original performance. The inspector shows the context of your selection.

- **The plane** is what you hear. Time runs across it and voices run down it.
- **Above the plane** are sheets that decide what plays: the song's placements at the base, section items and instance overrides over spans of it, and live overrides on top.
- **Below the plane** is one shared DAG of musical nodes: sources, variations, and transforms chained on them.

### Four Nouns

| Noun | What it is |
| --- | --- |
| **Node** | Anything musical: a source (notes, rhythm, a value curve), a variation, or a transform of other nodes. A node computes musical output for a given time and context. It has no timeline position of its own. |
| **Lane** | A voice line: targets a Voice Rack (`rack: Id`), owns voice context slots, launchable node slots, and song-sheet placements. |
| **Section** | A named length of time with items, conductor context, and pinned parameter values, defined once and placed on the song as one or more disjoint `SectionInstance`s. |
| **Placement** | A span of time on a lane pointing at a `Notes` node, with phase clock, conductor context mode, voice overrides, and optional step exceptions. It is where the graph surfaces on the plane. |

### Two Rules

1. **Content is decided by sheet.** The highest [covering item](#53-sheet-resolution) wins on that lane. A gap lets lower sheets through. Explicit Silence blocks them.
2. **Context comes from the conductor and the voice.** Tempo and meter follow song time. Key, harmony and feel follow the placement’s conductor anchor. The lane and placement add transposition, multiply dynamics and can override feel. The [phase clock](#54-pattern-time-phasemode) independently determines which source step plays.

### Material Rack and Sound Rack

The Score connects two graphs. Read across time to find when a phrase enters, repeats or rests. Follow its lane to find the instrument and the route to Master. A placement can play a literal melody or the result of a whole chain. In either case its **occurrence** identifies the particular use being heard, including the visit to a repeated section.

| Question | Material Rack | Sound Rack |
| --- | --- | --- |
| What do you open? | A musical output and its upstream definitions, optionally at a specific occurrence | An instrument, bus, return or Master with its own processing and output strip |
| What travels over a connection? | Notes, a rhythm mask, scale degrees or normalized values | Audio, triggers or modulation signals at typed ports |
| What determines the result? | The definitions, requested time and musical context | The input signals and accumulated voice and effect state |
| What is shared? | A definition can appear in several chains and placements | Several lanes can play the same Voice Rack, and several racks can feed the same bus |

In **Panel**, a stage opens its own editor, such as a piano roll or a filter response plot. **Patchbay** shows how the inputs combine. A `Stack` layers parts, a `Concat` sequences them in port order, and a filter sums its audio inputs while reading cutoff modulation on a separate port. Panel order alone cannot describe those connections.

For example, the [Afterglow arrangement](#123-a-song-with-form) uses the same chord both as a pad and as the source of an arpeggio.

```text
Chord Cell (16 steps) ─┐
                       ├─ Follow → Pad Chords ─┬─ Lush Pad (Velocity)
Harmony (64 steps) ────┘                       └─ Sparkle Arp → Shape → Arp Shimmer (Velocity)
                                                                 ↑
                                                            Arp Accent

Placed output      Lane       Voice Rack     Bus
Lush Pad       →   Chords  →  Supersaw   ─┐
                                           ├→ Music → Master
Arp Shimmer    →   Arp     →  Glass Arp  ─┘
```

Changing **Chord Cell** reaches both branches. Changing the arp rate leaves the pad's notes intact. Opening **Chord Cell** from the arp preserves the arp's destination. The lane delivers compiled events with pitch, timing, gate, velocity and per-note controls to the Voice Rack. Its zones render voices, which feed the rack processors and output. The Mixer shows those same outputs.

The distinction matters during a rest. A material query can establish that no note begins at a given step. A delay in the [signal graph](dsp-and-audio-engine.md) can still be ringing from the previous beat. Changing the delay can alter the sound while the compiled notes stay valid. See [which clock drives a control](../guide/05-macros-and-modulation.md#choose-what-the-control-follows).

---

## 3. Nodes

### 3.1 Identity, Names & Pointer Lifecycle

- Every `Node` carries a stable `Id` (`u64`) from creation and an optional `name: Option<String>`. Sharing or unsharing a node is purely a change in incoming pointers.
- Any consumer may point at any type-compatible node, including a node inside another lane's chain. Views display each node's live incoming pointer count (`Project::pointer_counts`).
- Pointers are counted across placements (on Song, Section, and Instance sheets), lane launch slots (`Lane.launch`), other nodes (`Apply::{main, side}` and `Variation::base`), conductor harmony (Song, Section, and Instance), global modulations (`Modulation.node`), rhythmic filter envelopes (`FilterPatch.env_node_id`), and cycle launch boundaries (`Boundary::Cycle { node }`).
- **Lifecycle and visibility follow pointer count and name:**
  - **0 pointers:** Unnamed nodes with zero incoming pointers are garbage-collected automatically to a fixed point on every transaction except gain and pan writes (`Project::gc_unnamed_nodes`). Gain and pan writes leave unplaced phrases available to active and queued launches. Named nodes with zero pointers stay in the Bank marked unused until deleted or reused.
  - **1 pointer, unnamed (`Project::is_inline_node`):** Renders inline inside its single consumer (the placement's chain or parent transform) and stays out of the Bank and top-level Composition Graph columns while remaining directly addressable by `Id`.
  - **2 or more pointers, or named:** Appears as a first-class card in the Bank and Composition Graph with its live pointer count. A node cannot be deleted while anything points at it.

Nodes live in one flat table (`Project.nodes: Vec<Node>`), so every node update is a flat upsert by `Id`.

### 3.2 Output Types

Every node has a statically checked `NodeType` and positive natural period (`u64`):

- `NodeType::Notes`
- `NodeType::Rhythm`
- `NodeType::Values(ValueUnit::Degrees)`
- `NodeType::Values(ValueUnit::Normalized)`

### 3.3 Sources & Transforms (`NodeBody`, `TransformOp`)

Sources are `Notes`, `Rhythm`, `Values`, `SeededValues`, and `Euclidean`.

A transform (`NodeBody::Apply`) takes one `main: Id` input and zero or more `side: Vec<Id>` inputs. Following `main` (and `Variation::base`) from a placement down to its root source defines its **chain** (`Project::chain`).

| `TransformOp` | Main input | Side inputs | Parameters |
| --- | --- | --- | --- |
| `Follow` | `Notes` | `Values(Degrees)` | — |
| `Mask` | `Notes` | `Rhythm \| Notes` | — |
| `Transpose` | `Notes` | — | `semitones` (`-96..=96`) |
| `Velocity` | `Notes` | — | `scale` (`0.0..=2.0`) |
| `Shape` | `Notes` | `Values(Normalized)` (vel), opt. `Values(Normalized)` (gate) | — |
| `Control` | `Notes` | `Values(Normalized)` | `target` (control name) |
| `NotesFromValues` | `Values(Degrees)` | `Rhythm \| Notes` | `degree_offset`, `velocity`, `gate` |
| `TimeScale` | any | — | `num`, `den` (`1..=16`) |
| `Swing` | `Notes` | — | `amount` (`0.0..=0.45`) |
| `Ratchet` | `Notes` | — | `count` (`1..=8`) |
| `Shift` | any | — | `steps` (`-64..=64`) |
| `Reverse` | any | — | — |
| `Chance` | `Notes \| Rhythm` | — | `probability` (`0.0..=1.0`), `seed` |
| `Every` | any | 1 same-type alternative | `interval` (`2..=64`) |
| `Arp` | `Notes` | — | `mode` (`Up`/`Down`/`UpDown`/`Random`), `rate` (`1..=4`) |
| `RangeFold` | `Notes` | — | `low_midi`, `high_midi` (span `>= 11`, `0..=127`) |
| `Concat` | any | 0..=15 same-type inputs (max 16 total) | — |
| `Stack` | `Notes \| Rhythm` | 0..=15 same-type inputs (max 16 total) | — |

- **`Velocity`** multiplies note and chord-tone velocity by a constant inside the chain, so shared chains share the scaling.
- **`Control`** attaches a named per-note control lock from its normalized side curve sampled at the note's exact `time + offset`. At compile time, `resolve_control_for_rack` (`crates/core/src/params.rs`) resolves `target` deterministically against the lane instrument's `RackPatch` in strict 4-tier precedence order:
  1. Matching curated `panel_pins` label on the Rack (case-insensitive, automatable only).
  2. Rack-level parameter name (`gain`, `pan`, `tune`, `cutoff`, `resonance`) or explicit unpinned cable ID (`cN` / `cableN`, flagging `Ambiguous` if multiple zones share that cable ID).
  3. Unique matching automatable `ModuleParam` across all zones and modules (`Ambiguous` if more than one matches).
  4. Explicit qualified path: `ModuleName.param`, `ZoneName.cN` / `zN.cN`, `ZoneName.param` / `zN.param`, `rack.param` / `bus.param`, or `zN.ModuleName.param` (automatable only; ambiguous matches report `Ambiguous`).
  A compiled chain holds at most `MAX_LINKS = 16` unique resolved targets. Downstream controls override duplicate targets, including at capacity. A seventeenth distinct target rejects the transaction before publication, with the lane, material and step identified. The same bound applies to hand-built score windows. `Project::check_control_warnings()` surfaces structured `ControlWarning` diagnostics (`ControlWarningKind::{Unresolved, Ambiguous, DuplicateTarget, ExceedsMaxLinks}`) in the UI and `--check`; unresolved or ambiguous names are otherwise ignored safely at compile time.

**Bypass (`TransformOp::can_bypass`).** Bypass sends the main input onward without applying the transform. The output keeps the main input’s type and period. The available transforms exclude `NotesFromValues`, `TimeScale`, `Every`, `Concat`, and `Stack`. Bypassed `Follow` and `Swing` stages do not opt out of inherited harmony or feel.

### 3.4 Variations & Placement Exceptions

A node may vary another (`NodeBody::Variation { base, changes }`) by storing only the steps where it differs, using the same `StepChange` payload as `Placement.exceptions`:

```rust
struct StepChange { step: u32, events: Vec<NoteEvent> } // empty `events` means an explicit rest
```

- In **`NodeBody::Variation`**, `step` indexes within the base node's natural period (`0..base_period`) and replaces everything the base plays on that step on every pass (supporting per-event pass conditions). Untouched steps continue to evaluate `base`, so edits to the base reach every untouched step.
- In **`Placement.exceptions`**, `step` indexes within the placement's own span (`0..length_steps`) and requires unconditional `StepCondition::ALWAYS` events. An exception belongs to the placement and can recur on each visit to a shared section.
- **`Vary`** creates a `NodeBody::Variation { base, changes: Vec::new() }` following its base. **`Detach`** (`Action::DetachNode`) materializes an independent copy (flattening a literal variation to `Notes`, cloning a literal via `Edit::ForkNode`, or freezing a derived node via `Edit::FreezeNode`) that no longer follows the base.
- The [edit scope](../guide/02-patterns-and-algebra.md#choose-the-scope-before-editing) determines whether a change applies to the shared source, a section, one visit or a placement’s local steps. A Variation is itself a reusable node.

### 3.5 Note Events

**Pitch is either a scale degree or a fixed MIDI note:**

```rust
enum Pitch { Degree { degree: i16, accidental: i8 }, Midi(u8) }
```

A `Degree` pitch is relative to the active key and follows key, harmony, transposition, and range folding. A `Midi(u8)` pitch is an absolute note (such as a drum kit pad) that ignores key, harmony, transpose, and range folding everywhere it is placed.

**A step slot can hold multiple sparse events (`NoteEvent`):**

| Field | Range / Default | Meaning |
| --- | --- | --- |
| `step` | `0..length_steps` | Integer 16th-note slot index inside `Notes`. |
| `offset` | `[0.0, 1.0)`, default `0.0` | Fractional sub-step position inside the 16th. One slot may hold multiple events at different offsets. |
| `pitch` | `Pitch` | Scale degree (`-127..=128`, accidental `-6..=6`) or fixed MIDI (`0..=127`). |
| `velocity` | `0.0..=1.0`, default `0.8` | Normalized hit velocity. |
| `gate` | `0.05..=64.0`, default `0.75` | Gate duration in 16th-note steps. |
| `condition` | `1 <= turn <= every <= 16`, default `1:1` | Pass condition (`StepCondition { turn, every }`). |
| `probability` | `0.0..=1.0`, default `1.0` | Deterministic hit chance via `det_hash(0, node_id, time, idx)`. |
| `retrigger` | `1..=8`, default `1` | Evenly spaced sub-span repeats inside the event's slot interval. |
| `chord` | `0..=5` `ChordTone`s | Extra stacked voices (up to 6 simultaneous notes per event), each with its own `pitch`, `velocity`, and `gate`. |

Sub-step subdivisions, pass alternations, probability, retriggers, accents, and chords are authored directly on `NoteEvent` inside `NodeBody::Notes` (via step/sub-step editing, live MIDI recording, or typed JSON actions) with no separate notation node type.

### 3.6 Schema (`crates/core/src/material/types.rs`, `music.rs`)

```rust
struct Node { id: Id, name: Option<String>, body: NodeBody }

enum NodeBody {
    Notes { length_steps: u32, events: Vec<NoteEvent> },
    Rhythm { steps: Vec<bool> },
    Values { unit: ValueUnit, period: u32, mode: ValueMode, points: Vec<ValuePoint> },
    SeededValues { unit: ValueUnit, period: u32, seed: u64, min: f32, max: f32 },
    Euclidean { pulses: u16, steps: u16, rotation: i16 },
    Apply { op: TransformOp, bypassed: bool, main: Id, side: Vec<Id> },
    Variation { base: Id, changes: Vec<StepChange> },
}

struct NoteEvent {
    step: u32, offset: f32, pitch: Pitch, velocity: Velocity, gate: NoteGate,
    condition: StepCondition, probability: f32, retrigger: u8, chord: Vec<ChordTone>,
}
```

---

## 4. Lanes & Voice Racks

A `Lane` holds its target Voice Rack (`rack: Id`), voice context (`VoiceSlots`), launchable node slots (`launch: Vec<Launchable>`), and song-sheet placements (`placements: Vec<Placement>`).

- **A lane targets a Voice Rack directly (`lane.rack`).** Placements never name a Rack, and there is no intermediate `Instrument → Channel` indirection — the Voice Rack itself terminates in its `Out` console strip.
- **Several lanes may share one Voice Rack.** The Rack receives every event from every lane naming it, ordered by step, sub-step offset, and lane order, and applies its own zone rules (key/velocity splits, polyphony/mono, mute/solo, and choke groups).
- **A lane is one non-overlapping line per sheet.** Within the song sheet (`lane.placements`), within any one `Section.items`, and within any one `SectionInstance.overrides`, items on the same lane do not overlap. Layering is a second lane targeting the same Rack.
- **Deterministic tie-breaking.** Events arriving at the same step and sub-step offset reach a Voice Rack in `Project.lanes` order; a monophonic zone plays the last of them.
- **Sidechain ducks are triggered by lanes (`Duck.source_lane`).**

Compiled `ScoreEvent`s carry `lane_id: Option<Id>`, and `EventOrigin` provenance records `(song_step, lane, placement, node, rack, pattern_time, local_exception)`.

---

## 5. Sections & Sheets

### 5.1 Schema (`crates/core/src/material/types.rs`)

```rust
struct Section {
    id: Id,
    name: String,
    length_steps: u32,
    conductor: ConductorSlots,
    values: Vec<(ParamRef, f32)>,
    node_overrides: Vec<(Id, Id)>,
    items: Vec<Item>,
}

struct SectionInstance {
    id: Id,
    section: Id,
    start_step: u32,
    conductor: ConductorSlots,
    values: Vec<(ParamRef, f32)>,
    node_overrides: Vec<(Id, Id)>,
    overrides: Vec<Item>,
}

enum Item {
    Play { lane: Id, placement: Placement },
    Silence { id: Id, lane: Id, start_step: i32, length_steps: u32 },
}

struct Placement {
    id: Id,
    node: Id,
    start_step: i32,               // >= 0 on Song (`Lane.placements`); signed in sections/instances
    length_steps: u32,
    phase: PhaseMode,              // Song | Section | Restart (Song placements reject Section)
    offset_steps: i32,
    context: ContextMode,          // Follow | Own | Instance(Id)
    voice: VoiceSlots,             // transpose, dynamics, optional local feel
    exceptions: Vec<StepChange>,   // keyed by placement-relative step (0..length_steps)
}
```

- **Song placements live on `Lane.placements` (`start_step >= 0`).** Section items and instance overrides live in `Section.items` and `SectionInstance.overrides` using `Item::{Play, Silence}`. `PhaseMode` (`Song | Section | Restart`) is shared by placements and launch slots.
- **A section is defined once and placed as disjoint `SectionInstance`s.** Nominal spans `[start_step, start_step + length_steps)` never overlap and fit within `Project::arrangement_steps()`. Sections and instances can supply conductor context, pinned values and substitutions for shared nodes across lanes. Sections do not nest.
- **Pickups and tails extend past nominal section boundaries.** An item inside a section or instance may carry a negative `start_step` (pickup) or run past `section.length_steps` (tail). Spans outside `[0, arrangement_steps)` clip cleanly at sheet resolution time.
- **Instance overrides localize changes.** `SectionInstance.{conductor, values, node_overrides, overrides}` override the section for that single visit (modulating a final chorus up a step, pinning a parameter value, substituting a shared upstream node via `node_overrides` so a visit-local edit reaches every consuming branch inside that visit without cloning chains, or replacing/silencing a lane). When creating an instance override from a section item with `start_step < 0`, the override spans the item's full relative range so the pickup does not leak through from the `Section` sheet underneath.
- **`Item::Silence` is content.** It occludes lower sheets on its lane so a section or instance override can close a lane running underneath (including when keeping a muted lane over a section).

### 5.2 Sheet Stack

Within one section visit, from lowest to highest:

| Sheet | Holds |
| --- | --- |
| `Song` | Each lane's own placements (`Lane.placements`) |
| `Section` | Each section instance's `Section.items`, offset by `instance.start_step` |
| `Instance` | Each section instance's `SectionInstance.overrides`, offset by `instance.start_step` |
| `Live` | Active live overrides (`PerformanceState.active`) (§7) |

### 5.3 Sheet Resolution

Resolve one lane at a song step in this order.

1. If the `Live` sheet has an active override on that lane, the live override plays.
2. Beneath `Live`, `Project::sheets()` resolves authored sheets in strict descending precedence:
   - Section instances ordered by **descending `instance.start_step`**, with each instance's `Instance` overrides layered ahead of its `Section` items.
   - The `Song` sheet (`Lane.placements`) at the bottom.
3. Within one instance, `Instance` overrides beat `Section` items. Across adjacent instances, a later instance's item (such as an incoming section's negative pickup) always beats an earlier instance's overhanging tail or override.
4. Both `Item::Play` and `Item::Silence` occlude lower layers; any lane a section or instance does not mention lets lower sheets show straight through. All visible stretches clip to `[0, arrangement_steps)`.

### 5.4 Pattern Time (`PhaseMode`)

| `PhaseMode` | Clock |
| --- | --- |
| `Song` | `song_step + offset_steps`. Material keeps its place against the song clock. |
| `Section` | `(song_step - instance.start_step) + offset_steps` (valid on section/instance items and live launch slots; Song placements reject `Section`). Periodic nodes wrap via Euclidean modulo so negative pickups align cleanly into beat 1 of the section. |
| `Restart` | `(song_step - item_abs_start) + offset_steps` (or `transport_step - anchor + offset_steps` on live launches). Counts from the block's own start. |

Moving a placement shifts its entrance. Slipping its offset selects a different point in the source cycle at that entrance. Both edits preserve the source reference.

A jump or loop to a section begins at `instance.start_step`. A negative pickup sounds only when playback arrives through the steps preceding that origin.

---

## 6. Context

### 6.1 Conductor & Voice Slots

Context splits into **Conductor** (shared across the band: `Song → Section → Instance`) and **Voice** (owned by one lane or placement: `Lane → Placement`):

```rust
struct ConductorSlots {
    key: Option<Key>,
    harmony: Option<Id>,
    tempo: Option<f64>,
    feel: Option<f32>,
    time_signature: Option<TimeSignature>,
}

struct VoiceSlots {
    transpose: Option<i16>,
    dynamics: Option<f32>,
    feel: Option<f32>,
}
```

Song-level conductor defaults live directly on `Project` (`root_midi`, `scale`, `harmony`, `bpm`, `feel`, `time_signature`).

| Slot | Kind | Set on | Combination rule | Where it applies |
| --- | --- | --- | --- | --- |
| `key` (`Key { root_midi, scale }`) | Conductor | Song, section, instance | Nearest wins | Degree-to-MIDI resolution and pitch-dependent transforms |
| `harmony` (`Values(Degrees)` node) | Conductor | Song, section, instance | Nearest wins | Added where degree notes enter a chain |
| `tempo` (`f64`, `20..=300 BPM`) | Conductor | Song, section, instance | Nearest wins (by song time only) | Step clock, `ScoreWindow.step_bpm`, and tempo-synced DSP |
| `time_signature` (`TimeSignature`) | Conductor | Song, section, instance | Nearest wins (by song time only) | `BarMap` bar/beat boundaries, compound `/8` grouping, launch quantization |
| `feel` (`f32`, `0.0..=0.45`) | Conductor (+ Voice override) | Song, section, instance; optionally overridden on lane or placement | Nearest wins (`placement → lane → conductor`) | After the chain, delaying odd 16ths on the song grid |
| `transpose` (`i16`, `-96..=96`) | Voice | Lane, placement | Adds (`lane + placement`) | After the chain (degree pitches only) |
| `dynamics` (`f32`, `0.0..=2.0`) | Voice | Lane, placement | Multiplies (`lane × placement`) | After the chain (clamped `0.0..=1.0`) |

### 6.2 Resolution Rules

- **Conductor resolution (`Song → Section → Instance`):** `key`, `harmony`, and `feel` resolve from the placement's `ConductorAnchor` (`Project::conductor_owner`). `tempo` and `time_signature` resolve strictly by song time (`Project::tempo_at`, `Project::time_signature_at`), because one clock and bar map govern the entire ensemble.
- **Harmony application:** Shifts degree-pitched notes where they enter a chain (`Notes`, `Variation` step changes, `NotesFromValues`, and `Placement.exceptions`) so downstream transforms (`RangeFold`, `Arp`) see harmonised notes. Song harmony reads at `song_step`. Section/instance harmony reads at `(song_step as i64 - instance.start_step as i64).max(0)` — negative pickup offsets clamp cleanly to step `0` (reading bar 1's chord without wrapping or underflowing).
- **Key application:** Read when degrees resolve to MIDI and by chromatic transforms (`Transpose`, `RangeFold`, `Arp`).
- **Voice application:** `transpose` adds and `dynamics` multiplies after the node chain. `feel` resolves `placement.voice.feel → lane.voice.feel (including dynamic overrides) → conductor feel` and delays odd 16th steps on the song grid, carrying `offset + feel >= 1.0` cleanly onto the following step (`Project::sounding_events`).
- **Absolute notes (`Pitch::Midi`):** Ignore key, harmony, transpose, and range folding.
- **Explicit transforms and inheritance (`Project::inheritance`).** An active `Follow` stage opts out of inherited harmony. An active `Swing` stage opts out of inherited feel from both conductor and voice. Transposition and dynamics still combine with the chain.

### 6.3 Context Modes & `ConductorAnchor`

```rust
enum ContextMode { Follow, Own, Instance(Id) }
enum ConductorAnchor { Song, Instance(InstanceAt) }
```

`Project::conductor_owner(song_step, context, owner)` maps `ContextMode` to a `ConductorAnchor` governing `key`, `harmony`, and `feel`:

- **`Follow`** (default on the `Song` sheet): Resolves the conductor at each event's own `song_step`. A placement spanning a verse into a chorus shifts key, harmony, and feel at the section boundary.
- **`Own`** (default inside `Section.items` and `SectionInstance.overrides`): Anchors to the section instance owning the item across its entire span — including negative pickups (with harmony clamped to step `0`) and overhanging tails.
- **`Instance(Id)`**: Anchors a placement (typically on the `Song` sheet) to a specific `SectionInstance`. If that instance or its section is removed (`Edit::RemoveInstance` / `Edit::RemoveSection`), `reset_instance_context_refs` resets referencing placements to `ContextMode::Follow`.

All lanes share one tempo and time signature at each song position, even when different placement clocks or conductor anchors are active.

Two ways to write a pickup:

| Approach | Where it lives | When the section is placed again |
| --- | --- | --- |
| Section item with negative `start_step` (`ContextMode::Own`) | Inside `Section.items` | Moves and repeats with every instance |
| Song placement anchored via `ContextMode::Instance(id)` | Inside `Lane.placements` | Stays where written on the song |

### Musical controls on an output

A musician can expose a small set of controls on a material output. For example, **Density** can vary a Chance stage and **Register** can vary a transposition. Each binding identifies the output, the addressed stage and parameter, the playable range and the direction. Display names can change without redirecting a binding. A topology edit must account for bindings to removed or replaced stages.

The output owns the control definition and default. An individual use can supply a value for that control. Resolve supplied values in the evaluation context of that use, including intermediate stages. Include the effective inputs when sharing computed results. A shared node can therefore produce different results for two simultaneous readers. Use the [parameter resolver](material-and-timing.md#exact-5-tier-parameter-precedence) for driven values and report the winning driver. Exposing a control creates no new project-wide precedence tier.

Keep the clock explicit. A per-note accent moves with its phrase. A change on the second visit follows that visit. A return fade written against the song stays on the song ruler. Moving the arp while a pad reads the same chords must preserve all three relationships. A control on a single use must leave the pad alone. An edit to the shared chord source can reach both parts.

---

## 7. The Live Sheet

- **Launch** places a `Launchable` on the live sheet (`Override { lane, entry, anchor }`) for one lane; **Release** removes it. Both land on a quantized `Boundary` (`Now`, `Beat`, `Bar`, `Bars`, or `Cycle { node }`), honoring `BarMap` meters and `late_tolerance_steps`.
- **Staging** (`StagedChange`) queues multiple launches, releases, lane mutes/solos, and section jumps to land atomically on one boundary.
- **Live context:** A launched item reads Conductor context by song time (`ContextMode::Follow`) and Voice context from its own lane (`lane.rack`, `lane.voice`).
- **Keep** writes the chosen performance into the Score according to [the heard intervals](material-and-timing.md#keeping-a-performance). Write a visit override when a shared section would otherwise win. Use `Item::Silence` to suppress an underlying part and leave genuine gaps uncovered. Preserve unaffected placements and shared material.

Parameters share the same live layer:

- Any valid `ParamRef` (§8) may carry a normalized **live value** (`Change::LiveValue`, stored in `PerformanceState.live_values`) overriding its written or driven value immediately without waiting for a boundary.
- A driven control can accept a temporary ride. A directly modulated output gain retains a separate fader trim. The [parameter resolver](material-and-timing.md#exact-5-tier-parameter-precedence) determines what a hand edit changes.
- **Release** clears the live value back to its driven or written state; **Keep** commits the live value to the authored constant (or inserts a breakpoint at the current step if driven by a curve).
- `LiveFlags` (mute and solo) persist alongside the project document but remain outside undo history and the authored song revision.

---

## 8. One Address Space (`ParamRef`)

### 8.1 Unified Parameter Targets

A `ParamRef` identifies one control. Its `ParamSpec` provides the domain, display and editing rules. Preserve the exact owner at each level, even when a panel displays only the control name.

| Owner | Target families | What they control |
| --- | --- | --- |
| Voice patch | `Rack`, `Zone`, `Module`, `Cable` | Rack-wide synthesis settings, zone behavior, module parameters and cable amounts. Modules and cables are scoped to a zone within a rack. |
| Mix and processing | `Out`, `Send`, `Effect`, `RackMod`, `RackModLink` | Output strip, return level, insert parameter, rack modulator and modulation depth. A rack's patch gain and its output fader are different controls. |
| Music | `Node`, `Lane`, `Placement` | Transform parameters and the voice slots of a lane or placement |
| Conductor | `Song`, `Section` | Tempo and feel |
| Performance | `Macro` | One project macro, classified according to its destinations |

### 8.2 Address Classes (`AddressClass`)

| Class | Examples | Driven over time | Effect of a change |
| :--- | :--- | :--- | :--- |
| `Sound` | Automatable Rack/Zone/Module/Cable/Out/Send parameters and sound-only Macros | Yes | Heard immediately via the fast sound-only update path |
| `Score` | `Node`, `Lane`, `Placement`, `Song`, `Section`, and score-bound Macros | Yes | Alters evaluated events or tempo map; recompiles and lands on the edit boundary |
| `Structural` | `Zone` voice-mode/legato, `Sampler` loop-mode/xfade/one-shot, and structural node fields (`TimeScale` ratio, `Every` interval, `Euclidean` steps, `Concat`/`Stack` inputs) | No | Alters voice topology, node period, or node type; edit-only |

Keeping structural node parameters static guarantees every node's `(NodeType, period)` signature is statically determined.

### 8.3 Unified Resolution Precedence

Use the [same precedence resolver](material-and-timing.md#exact-5-tier-parameter-precedence) for compilation and inspection. MIDI Learn supplies an input binding. A performance ride can temporarily take over an automated parameter. Releasing that ride reveals the underlying driver. On output gain, direct modulation scales the fader trim, so a gain curve and sidechain duck can both reduce the audible level.

---

## 9. Operations

These operations describe musical intent. Each input surface routes supported commands to the same owner.

| Operation | What it does |
| --- | --- |
| Place | Put a pointer to a `Notes` node on a lane for a span (Song, Section, or Instance sheet) |
| Launch, release, stage | Manage live-sheet overrides and stage multi-lane gestures for one boundary |
| Keep | Commit a chosen launch, live adjustment or selected take content at its own scope |
| Group, ungroup | Turn a span of song placements into a reusable `Section`, or dissolve one |
| Silence | Place `Item::Silence` on a section or instance sheet to cover lower sheets on that lane |
| Wrap, unwrap | Insert or remove a `TransformOp` stage in a placement's chain |
| Bypass, reorder | Toggle `Apply.bypassed` without removing a stage, or move stages within a chain |
| Set | Write a parameter or context slot via `ParamRef` |
| Point | Redirect what a placement, transform input, harmony slot, modulation, or filter envelope points at |
| Name | Assign or clear a node's optional `name` |
| Vary, detach | Create a `Variation` following a base node, or materialize an independent copy |
| Freeze | Evaluate a node range into literal `Notes`, `Rhythm`, or `Values` |
| Extract | Pull a literal `Rhythm` or `Values(Degrees)` contour out of a `Notes` node |
| Own, follow, anchor | Choose a placement's `ContextMode` (`Own`, `Follow`, or `Instance(id)`) |

---

## 10. Compilation & Engine Contract

- **Stateless memoized evaluation:** Evaluation is pure recursion over the node DAG. Per-query memoization prevents exponential work on diamond DAGs while keeping driven score parameters exact and renders bit-identical.
- **Single-point sheet & context compilation:** Offline rendering and sliding-ring live compilation resolve content through the same sheet stack and context evaluator.
- **Multi-lane Voice Rack delivery:** A Voice Rack receives events from every lane naming it, ordered by `(step_slot, offset, rack_idx, lane_order)`.
- **Sound-only vs. score dispatch:** `Sound` changes route through the fast sound-only update path without re-evaluating nodes, while `Score` changes (including score-bound macros and dynamic tempo changes) recompile the score window and land on the edit boundary.
- **Take journal parity:** Live values, launches, releases, flags, timeline remaps, and edits record in the take journal, folding through the same state transition during live playback and offline replay.
- **Per-step tempo map:** Compiled scores carry effective per-step BPM when dynamic tempo overrides exist, driving step scheduling, offline rendering, and tempo-synced DSP in lockstep.
- **Bounded construction.** Enforce the [domain limits](material-and-timing.md#13-authoritative-domain-bounds) at construction and the [document format](protocols.md#format-identity-and-rejection) at the codec boundary.

---

## 11. Workspace Lenses

Keep Score and Material Rack visible together to inspect the same musical moment in song time and source time. Following an input retains the downstream output and occurrence. Pinning preserves the inspection target while [edit scope](../guide/02-patterns-and-algebra.md#choose-the-scope-before-editing) determines which uses change. See [Lenses & Interaction](lenses-and-interaction.md) for navigation and focus.

- **Score Lens:** Draws section sheets (`§`), instance overrides (`‡`), and hatched explicit `Silence` spans over the song sheet with a collapsible `§ Form` rail, lane headers with inline `+ Lane`, proportional mixed-meter `BarMap` bars, `Compare` input/output transform overlays, an inline `Placement` drawer (`Start`, `Length`, `Slip`, `Pitch`, `Silence`, `Edit scope`), and direct double-click creation.
- **Material Rack Lens:** Gathers the upstream node DAG of any material output (optionally anchored at a `(visit, lane, placement, step)`) into a unified `Panel | Patchbay` Rack: horizontal stage strip with live sparklines, `Side Inputs` pills, full-width focused stage editor (Piano Roll / Step Grid / Value Curve / Transform `INPUT → OUTPUT` diff), collapsible `Trace step` provenance ribbon, `Uses N` cross-highlighting across the Score, explicit [`Edit scope`](lenses-and-interaction.md#2-bsp-tiled-workspace--self-contained-lenses) (`Source` / `Section` / `Visit` / `Local`), and terminal `Placement Out` bar strip.
- **Sound Rack & Mixer Lenses:** Every Sound Rack (`Voice`, `Bus`, `Return`, `Master`) opens in the matching `Panel` (Macro Circuit + Drill-In) / `Patchbay` / `Zones` Rack shell; the **Mixer Lens** projects every Sound Rack's terminal `Out` strip side by side with selective routing wires.
- **Map Lens (`Composition Graph` / `Signal Graph`):** Zooms out across shared sources, chains, branches, and Sound Rack audio/send/duck/modulation topology with direct `Open rack ↗` jumps.
- **[Orbit](lenses-and-interaction.md#orbit-and-musical-phase):** Compares the phase of selected sources and played parts against a common musical reference.
- **Launchpad (Bank) Lens:** Provides quantized live lane clip launching, Section switching, Staging, and `Keep`.

---

## 12. Worked Examples

### 12.1 Sixteen Bars

The [interactive figure](arrangement-space-figure.html) illustrates a 16-bar song in 4/4. The Verse inherits D minor, 124 BPM, Harmony A and 18% swing for bars 1–8. The Chorus supplies F major, 128 BPM, Harmony B and a straight feel for bars 9–16. Both sections use the same six lanes. Kick and Hats send independent events to one 909 kit.

| Lane | Song | Verse | Chorus | This visit to Chorus | Live |
| --- | --- | --- | --- | --- | --- |
| Kick | Beat, bars 1–16 | — | Beat plus a ratcheted turnaround, bars 13–16 | — | — |
| Hats | — | Hats | Double-speed hats with 52% Chance | Silence, bar 14 | — |
| Bass | — | Bass cell | Same bass cell | — | — |
| Pad | — | Chord cell | Same chord cell | — | — |
| Lead | — | Motif, bars 3–8 | Motif with a reversed alternative every fourth pass, entering half a bar before bar 9 | — | Motif up an octave, bars 11–13 |
| Arp | Arp over the chord cell, bars 5–12 | — | — | — | — |

Trace these positions to distinguish content from context.

- **Lead pickup at bar 8, beat 3.** The incoming Chorus covers the end of the Verse lead. With `Own` it plays in F major with the opening chord of Harmony B and straight feel. Switch to `Follow` to hear D minor, Harmony A and swing until the downbeat. In either case the tempo stays at 124 BPM until bar 9.
- **Arp across bar 9.** One placement follows the change of key, harmony and feel. Its lane dynamics stay at 80%.
- **Lead at bar 12.** The live octave launch covers the Chorus phrase. Releasing the launch reveals the underlying placement at the current song time.
- **Kit at bar 14.** The Chorus stacks a ratcheted turnaround with the song beat. The ratchet affects only the turnaround. The lane's 18% swing still applies. The visit silences the hats for one bar, leaving the kick free to trigger the same kit. In another visit without this override the hats remain eligible to play.

### 12.2 A Loop

Eight bars: a kit, bass, pad, and lead sharing one harmony.

```text
Song   8 bars · 4/4 · D harmonic minor · 124 BPM · harmony: Harmony · feel: swing 18%

Kick   [909 kit]      kick notes
Hats   [909 kit]      hat notes |> time scale ×3 |> chance 30%
Clap   [909 kit]      clap notes
Bass   [Sub bass]     bass notes
Pad    [Warm pad]     chord notes
Lead   [Pulse lead]   Motif |> every 4: reverse        can also launch: Motif |> transpose +12

Named: Harmony, Motif
```

- Three lanes share the kit instrument.
- Bass, pad, and lead follow the song harmony by context.
- Swing is set once on the song.
- Only `Harmony` and `Motif` need names, because only those two nodes are shared; every single-consumer chain stage stays inline.

### 12.3 A Song with Form

[Afterglow](https://github.com/cadencefm/cadence/tree/main/examples/afterglow) places six sections across eight visits in 64 bars. Follow the [shared chord](#material-rack-and-sound-rack) through the two Builds and Drops. The Chords and Arp lanes both carry song placements. Chords plays Lush Pad through Supersaw. Arp plays Arp Shimmer through Glass Arp with a lane transposition of +12 semitones.

| Bars | Section | What the listener hears |
| --- | --- | --- |
| 17–24 | Build | Arp Shimmer reads Sparkle Arp through the accent curve. The last half-bar has explicit Silence on both Chords and Arp. |
| 25–32 | Drop | Drop Stabs covers the pad. Afterglow Hook plays on Lead. |
| 41–48 | Build | The visit pins Sparkle Arp’s rate to ×2 and places Arp 32nd Lift, which skips the accent curve. The override ends before the section’s half-bar Silence. |
| 49–56 | Drop | The visit retains the fast arp and substitutes Hook Climax, adding an octave layer on alternate passes. Ride, Bell and Perc join. |

The Build rate change targets `NodeParam::ArpRate` in `SectionInstance.values`. The choice of branch lives separately in `SectionInstance.overrides`. Removing the rate pin alone keeps the alternate branch. Replacing that branch alone can still leave the rate pin active.

This distinction also applies to shared instruments. Crash, Snare, Clap, Hats, Open Hat, Ride and Rim all play EDM Kit. Changing one lane’s phrase leaves the others intact. Changing the kit’s output affects all seven.

See [two causes of a missing note](../guide/02-patterns-and-algebra.md#trace-a-missing-note) to compare a material rest with a section silence in this song.
