# Arrangement Space: Nodes, Sheets & Context

This specification defines Cadence's arrangement-space material model: addressable nodes, lanes targeting Voice Racks, sections whose sheets override the song beneath them, unified parameter addressing, and musical context resolved by conductor time or by voice. See [Material & Timing](material-and-timing.md) for authoritative bounds, meter mapping, transaction invariants, and score compilation.

> **Related specifications:** [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Material Rack and Sound Rack](../material-and-sound-racks.md) · [Material & Timing](material-and-timing.md) · [Lenses & Interaction](lenses-and-interaction.md) · [Design System](design-system.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Protocols & Persistence](protocols.md)

---

## 1. Principles

Cadence is a score you can play: music kept as linked material, edited at an explicit scope, and performed by overriding the arrangement and deciding afterwards what to keep.

Four principles govern the model:

1. **Identity is universal and names are optional.** Every musical node is addressable by stable `Id` from the moment it exists. A name is an optional label for finding material again, not a prerequisite for referencing it.
2. **Things point at things.** No glue object exists solely to join two others. A lane points directly at a Voice Rack, a placement points at a node, and a transform points at its main and side inputs.
3. **One rule decides what plays and one decides its context.** What plays is decided by sheets stacked over the arrangement. Context is inherited either by conductor time or by voice.
4. **Whatever can be set can be driven, and every operation is available on every surface.** Sound parameters, score parameters, and project macros share one `ParamRef` address space. Direct pointer manipulation, radials, the Action Palette, and edge JSON protocols invoke the same pure domain operations.

---

## 2. The Model at a Glance

Picture the arrangement as a plane with sheets stacked above it and one shared material graph below it.

![The arrangement plane with section and live sheets above it and the shared graph below](arrangement-space.svg)

An [interactive version of this figure](arrangement-space-figure.html) can be turned, scrubbed, and traced.

- **The plane** is what you hear. Time runs across it and voices run down it.
- **Above the plane** are sheets that decide what plays: the song's placements at the base, section items and instance overrides over spans of it, and live overrides on top.
- **Below the plane** is one shared DAG of musical nodes: sources, variations, and transforms chained on them.

### Four Nouns

| Noun | What it is |
| --- | --- |
| **Node** | Anything musical: a source (notes, rhythm, a value curve), a variation, or a transform of other nodes. A node is a pure function from time to musical output with no timeline position of its own. |
| **Lane** | A voice line: targets a Voice Rack (`rack: Id`), owns voice context slots, launchable node slots, and song-sheet placements. |
| **Section** | A named length of time with items, conductor context, and pinned parameter values, defined once and placed on the song as one or more disjoint `SectionInstance`s. |
| **Placement** | A span of time on a lane pointing at a `Notes` node, with phase clock, conductor context mode, voice overrides, and optional step exceptions. It is where the graph surfaces on the plane. |

### Two Rules

1. **Content is decided by sheet.** On one lane, the highest sheet that covers a step wins (Live overrides beat section instances; later section instances beat earlier ones across pickup/tail overlaps, with each instance's `Instance` overrides over its `Section` items; everything sits over the `Song` sheet). Where higher sheets say nothing, lower sheets show through.
2. **Context is decided two ways.** Key, harmony, tempo, feel, and time signature come from the conductor, by time. Transpose, dynamics, and optional local feel overrides come from the voice (the lane and its placement).

---

## 3. Nodes

### 3.1 Identity, Names & Pointer Lifecycle

- Every `Node` carries a stable `Id` (`u64`) from creation and an optional `name: Option<String>`. Sharing or unsharing a node is purely a change in incoming pointers.
- Any consumer may point at any type-compatible node, including a node inside another lane's chain. Views display each node's live incoming pointer count (`Project::pointer_counts`).
- Pointers are counted across placements (on Song, Section, and Instance sheets), lane launch slots (`Lane.launch`), other nodes (`Apply::{main, side}` and `Variation::base`), conductor harmony (Song, Section, and Instance), global modulations (`Modulation.node`), rhythmic filter envelopes (`FilterPatch.env_node_id`), and cycle launch boundaries (`Boundary::Cycle { node }`).
- **Lifecycle and visibility follow pointer count and name:**
  - **0 pointers:** Unnamed nodes with zero incoming pointers are garbage-collected automatically to a fixed point at transaction commit (`Project::gc_unnamed_nodes`). Named nodes with zero pointers stay in the Bank marked unused until deleted or reused.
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

**Bypass (`TransformOp::can_bypass`).** A transform may set `bypassed: true` whenever bypassing preserves its output type and static period. That covers every transform except `NotesFromValues`, `TimeScale`, `Every`, `Concat`, and `Stack`. Bypassed `Follow` and `Swing` stages do not opt out of inherited harmony or feel.

### 3.4 Variations & Placement Exceptions

A node may vary another (`NodeBody::Variation { base, changes }`) by storing only the steps where it differs, using the same `StepChange` payload as `Placement.exceptions`:

```rust
struct StepChange { step: u32, events: Vec<NoteEvent> } // empty `events` means an explicit rest
```

- In **`NodeBody::Variation`**, `step` indexes within the base node's natural period (`0..base_period`) and replaces everything the base plays on that step on every pass (supporting per-event pass conditions). Untouched steps continue to evaluate `base`, so edits to the base reach every untouched step.
- In **`Placement.exceptions`**, `step` indexes within the placement's own span (`0..length_steps`), applying only to that one occurrence (and requiring unconditional `StepCondition::ALWAYS` events).
- **`Vary`** creates a `NodeBody::Variation { base, changes: Vec::new() }` following its base. **`Detach`** (`Action::DetachNode`) materializes an independent copy (flattening a literal variation to `Notes`, cloning a literal via `Edit::ForkNode`, or freezing a derived node via `Edit::FreezeNode`) that no longer follows the base.
- When editing notes on a placement whose node is shared or varied, the interface requires an explicit edit scope: **definition** (edit the underlying node), **variation** (record a `StepChange` on a `Variation`), or **local exception** (record a `StepChange` on `Placement.exceptions`).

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
    step: u32, offset: f32, pitch: Pitch, velocity: f32, gate: f32,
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
    items: Vec<Item>,
}

struct SectionInstance {
    id: Id,
    section: Id,
    start_step: u32,
    conductor: ConductorSlots,
    values: Vec<(ParamRef, f32)>,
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
- **A section is defined once and placed as disjoint `SectionInstance`s.** Nominal spans `[start_step, start_step + length_steps)` never overlap and fit within `Project::arrangement_steps()`. Sections and instances carry strictly Conductor context and pinned section values across all lanes; sections do not nest.
- **Pickups and tails extend past nominal section boundaries.** An item inside a section or instance may carry a negative `start_step` (pickup) or run past `section.length_steps` (tail). Spans outside `[0, arrangement_steps)` clip cleanly at sheet resolution time.
- **Instance overrides localize changes.** `SectionInstance.{conductor, values, node_overrides, overrides}` override the section for that single visit (modulating a final chorus up a step, pinning a parameter value, substituting a shared upstream node via `node_overrides` so a visit-local edit reaches every consuming branch inside that visit without cloning chains, or replacing/silencing a lane). When creating an instance override from a section item with `start_step < 0`, the override spans the item's full relative range so the pickup does not leak through from the `Section` sheet underneath.
- **`Item::Silence` is content.** It occludes lower sheets on its lane so a section or instance override can close a lane running underneath (including when keeping a muted lane over a section).

### 5.2 Sheet Stack

From lowest to highest:

| Sheet | Holds |
| --- | --- |
| `Song` | Each lane's own placements (`Lane.placements`) |
| `Section` | Each section instance's `Section.items`, offset by `instance.start_step` |
| `Instance` | Each section instance's `SectionInstance.overrides`, offset by `instance.start_step` |
| `Live` | Active live overrides (`PerformanceState.active`) (§7) |

### 5.3 Sheet Resolution (`Project::sheets` in `crates/core/src/material/sheets.rs`)

For any lane at a song step:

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
- **Explicit beats inherited (`Project::inheritance`):** A chain containing a non-bypassed `TransformOp::Follow` opts out of inherited harmony; a chain containing a non-bypassed `TransformOp::Swing` opts out of inherited feel (both conductor and voice). `transpose` and `dynamics` always combine with chain transforms.

### 6.3 Context Modes & `ConductorAnchor`

```rust
enum ContextMode { Follow, Own, Instance(Id) }
enum ConductorAnchor { Song, Instance(InstanceAt) }
```

`Project::conductor_owner(song_step, context, owner)` maps `ContextMode` to a `ConductorAnchor` governing `key`, `harmony`, and `feel`:

- **`Follow`** (default on the `Song` sheet): Resolves the conductor at each event's own `song_step`. A placement spanning a verse into a chorus shifts key, harmony, and feel at the section boundary.
- **`Own`** (default inside `Section.items` and `SectionInstance.overrides`): Anchors to the section instance owning the item across its entire span — including negative pickups (with harmony clamped to step `0`) and overhanging tails.
- **`Instance(Id)`**: Anchors a placement (typically on the `Song` sheet) to a specific `SectionInstance`. If that instance or its section is removed (`Edit::RemoveInstance` / `Edit::RemoveSection`), `reset_instance_context_refs` resets referencing placements to `ContextMode::Follow`.

Tempo and time signature are never anchored per placement, because two clocks cannot run simultaneously.

Two ways to write a pickup:

| Approach | Where it lives | When the section is placed again |
| --- | --- | --- |
| Section item with negative `start_step` (`ContextMode::Own`) | Inside `Section.items` | Moves and repeats with every instance |
| Song placement anchored via `ContextMode::Instance(id)` | Inside `Lane.placements` | Stays where written on the song |

---

## 7. The Live Sheet

- **Launch** places a `Launchable` on the live sheet (`Override { lane, entry, anchor }`) for one lane; **Release** removes it. Both land on a quantized `Boundary` (`Now`, `Beat`, `Bar`, `Bars`, or `Cycle { node }`), honoring `BarMap` meters and `late_tolerance_steps`.
- **Staging** (`StagedChange`) queues multiple launches, releases, lane mutes/solos, and section jumps to land atomically on one boundary.
- **Live context:** A launched item reads Conductor context by song time (`ContextMode::Follow`) and Voice context from its own lane (`lane.instrument`, `lane.voice`).
- **Keep** writes what was heard back into the arrangement: splitting the kept span at section boundaries, writing pieces inside section instances as `SectionInstance.overrides` (or `Item::Silence` when keeping a muted lane over a section), and writing pieces outside sections onto `Lane.placements`. Because `Instance` overrides sit above `Section` items, kept material remains audible on replay.

Parameters share the same live layer:

- Any valid `ParamRef` (§8) may carry a normalized **live value** (`Change::LiveValue`, stored in `PerformanceState.live_values`) overriding its written or driven value immediately without waiting for a boundary.
- Interacting with a driven control (dragging a dial/fader, inline exact entry, or turning a mapped MIDI knob) writes a live value; explicit authored edits write the constant into the document.
- **Release** clears the live value back to its driven or written state; **Keep** commits the live value to the authored constant (or inserts a breakpoint at the current step if driven by a curve).
- `LiveFlags` (mute and solo) persist alongside the project document but remain outside undo history and the authored song revision.

---

## 8. One Address Space (`ParamRef`)

### 8.1 Unified Parameter Targets

Under Unified Rack-as-Channel, every sound, console, score, conductor, placement, and macro parameter lives in one closed `ParamRef` address space paired with a single `ParamSpec` metadata contract:

| Target Family | Class | Reaches |
| :--- | :--- | :--- |
| `Rack { rack, param }` | `Sound` | Rack bus tone/pitch controls (plus per-Rack `Out` strip: `Gain`, `Pan`) |
| `Zone { rack, zone, param }` | `Sound` / `Structural` | Voice Rack zone gain, pan, glide, pitch tracking, phase reset, root MIDI (`VoiceMode`, `Legato` are `Structural`) |
| `Module { rack, scope, module, param }` | `Sound` / `Structural` | Any voice-zone or rack-chain module parameter — including all synthesis, sampling, modulation, and studio FX processors (`LoopMode`, `LoopXfade`, `OneShot` are `Structural`) |
| `Cable { rack, scope, cable }` | `Sound` | Bipolar patch cable attenuverter amount |
| `Send { rack, target }` | `Sound` | Rack `Out` parallel send amount to a Return Rack |
| `Node { node, param }` | `Score` | Automatable transform and note parameters (`Transpose`, `Velocity`, `SwingAmount`, `RatchetCount`, `ShiftSteps`, `ChanceProb`, `ArpRate`, `RangeLow`, `RangeHigh`, `DegreeOffset`, `NotesVel`, `NotesGate`) |
| `Lane { lane, slot }` | `Score` | Lane voice slots (`Transpose`, `Dynamics`, `Feel`) |
| `Placement { placement, slot }` | `Score` | Placement voice slots (`Transpose`, `Dynamics`, `Feel`) |
| `Song { slot }` | `Score` | Song conductor `Tempo` and `Feel` |
| `Section { section, slot }` | `Score` | Section conductor `Tempo` and `Feel` |
| `Macro { index }` | `Sound` or `Score` | Project Macro `M1..M8` (`0..8`); classified as `Score` if any binding targets a `Score` address, `Sound` otherwise |

A direct `Modulation` targeting a Rack's `Out` `Gain` compiles to a multiplicative gain scale, composing independently with fader trim and sidechain ducking (`gain * scale * duck`) rather than overwriting the fader.

### 8.2 Address Classes (`AddressClass`)

| Class | Examples | Driven over time | Effect of a change |
| :--- | :--- | :--- | :--- |
| `Sound` | Automatable Rack/Zone/Module/Cable/Out/Send parameters and sound-only Macros | Yes | Heard immediately via the fast sound-only update path |
| `Score` | `Node`, `Lane`, `Placement`, `Song`, `Section`, and score-bound Macros | Yes | Alters evaluated events or tempo map; recompiles and lands on the edit boundary |
| `Structural` | `Zone` voice-mode/legato, `Sampler` loop-mode/xfade/one-shot, and structural node fields (`TimeScale` ratio, `Every` interval, `Euclidean` steps, `Concat`/`Stack` inputs) | No | Alters voice topology, node period, or node type; edit-only |

Keeping structural node parameters static guarantees every node's `(NodeType, period)` signature is statically determined.

### 8.3 Unified Resolution Precedence

Any automatable `ParamRef` can be supplied by a written constant, a macro binding, a covering section/instance pinned value, a direct `Modulation` curve on the song clock, MIDI learn, or a live value. One pure precedence resolver shared by compilation and live UI projection enforces exact order:

1. **Live value** (active live performance ride)
2. **Direct modulation** (normalized `Values` node evaluated on the song clock)
3. **Section / instance pinned value** (`SectionInstance.values` over `Section.values`, resolved by covering song step)
4. **Macro fan-out** (`MacroBinding` in ascending macro index order; highest macro index wins on collision)
5. **Written constant** (authored domain value)

Because every time-varying parameter is a pure function of `(song_step, live_values)`, evaluation remains stateless and renders are bit-identical.

---

## 9. Operations

Every authoring and performance move reduces to this core vocabulary, exposed uniformly across keyboard bindings, the Action Palette, and typed JSON actions:

| Operation | What it does |
| --- | --- |
| Place | Put a pointer to a `Notes` node on a lane for a span (Song, Section, or Instance sheet) |
| Launch, release, stage | Manage live-sheet overrides and stage multi-lane gestures for one boundary |
| Keep | Commit the live sheet and live values into the authored arrangement |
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
- **Bounded capacities & parse-don't-validate:** Hard domain bounds (`MAX_NODES = 4096`, `MAX_LANES = 32`, `MAX_RACKS = 24`, `MAX_PLACEMENTS = 4096`, `MAX_SECTIONS = 256`, `MAX_SECTION_INSTANCES = 1024`) are enforced on construction; on-disk serialization uses strict edge DTOs (`#[serde(deny_unknown_fields)]`) in `cadence-formats` with zero legacy converters.

---

## 11. Workspace Lenses

The arrangement-space model surfaces across Cadence's five primary Lenses (see [Material Rack and Sound Rack](../material-and-sound-racks.md) and [Lenses & Interaction](lenses-and-interaction.md)):

- **Score Lens:** Draws section sheets (`§`), instance overrides (`‡`), and hatched explicit `Silence` spans over the song sheet with a collapsible `§ Form` rail, lane headers with inline `+ Lane`, proportional mixed-meter `BarMap` bars, `Compare` input/output transform overlays, an inline `Placement` drawer (`Start`, `Length`, `Slip`, `Pitch`, `Silence`, `Edit scope`), and direct double-click creation.
- **Material Rack Lens:** Gathers the upstream node DAG of any material output (optionally anchored at a `(visit, lane, placement, step)`) into a unified `Panel | Patchbay` Rack: horizontal stage strip with live sparklines, `Side Inputs` pills, full-width focused stage editor (Piano Roll / Step Grid / Value Curve / Transform `INPUT → OUTPUT` diff), collapsible `Trace step` provenance ribbon, `Uses N` cross-highlighting across the Score, explicit `Edit scope` (`This visit` / `Shared section` / `Shared source`), and terminal `Placement Out` bar strip.
- **Sound Rack & Mixer Lenses:** Every Sound Rack (`Voice`, `Bus`, `Return`, `Master`) opens in the matching `Panel` (Macro Circuit + Drill-In) / `Patchbay` / `Zones` Rack shell; the **Mixer Lens** projects every Sound Rack's terminal `Out` strip side by side with selective routing wires.
- **Map Lens (`Material Map` / `Signal Map`):** Zooms out across shared sources, chains, branches, and Sound Rack audio/send/duck/modulation topology with direct `Open rack ↗` jumps.
- **Launchpad (Bank) Lens:** Provides quantized live lane clip launching, Section switching, Staging, and `Keep`.

---

## 12. Worked Examples

### 12.1 Sixteen Bars

A song in D minor at 124 BPM (`4/4`) with swing 18%. The Verse covers bars 1 to 8 and sets no overrides. The Chorus covers bars 9 to 16 and sets F major, 128 BPM, its own harmony, and a straight feel (`0%`). The `Arp` lane carries voice dynamics `80%`, and the `Kick` lane carries a local voice feel override of `18%`.

| Lane | Song | Verse | Chorus | Live |
| --- | --- | --- | --- | --- |
| Kick (local feel: swing 18%) | Beat, bars 1 to 16 | — | Kick fill, bars 13 to 16 | — |
| Lead | — | Motif, bars 3 to 8 | Motif with an answer every fourth pass, from half a bar before bar 9 | Motif up an octave, bars 11 to 13 |
| Arp (dynamics: 80%) | Arp over the chord cell, bars 5 to 12 | — | — | — |

What plays, and in what context:

| Lane & bar | Plays | Why | Key / Harmony | Feel / Voice |
| --- | --- | --- | --- | --- |
| Kick, bar 10 | Beat | Chorus says nothing for Kick before bar 13, so Song shows through | none: absolute MIDI notes | swing 18% (lane voice override beats Chorus conductor) |
| Kick, bar 14 | Kick fill | Section sheet over Song sheet | none: absolute MIDI notes | swing 18% (lane voice override applies to all items on Kick) |
| Lead, bar 12 | Motif up an octave | Live sheet over Section sheet | F major, Chorus harmony (Conductor, by time) | straight (Conductor, by time) |
| Lead, half bar before bar 9 | Chorus lead's pickup | Chorus has the later `instance.start_step` on the Section sheet | F major, Chorus bar-1 chord (`Own`, negative harmony clamped to step `0`) | straight (`Own`, from the Chorus) |
| Same pickup, set to `Follow` | Chorus lead's pickup | Same sheet precedence | D minor, song harmony (Conductor, by time) | swing 18% (Conductor, by time) |
| Arp, bar 7 | Arp | Only Song covers Arp | D minor (Conductor, by time) | swing 18% (Conductor), dynamics 80% (Voice) |
| Arp, bar 10 | Arp | Same Song placement | F major (Conductor, by time) | straight (Conductor, by time), dynamics 80% (Voice) |

`Arp` shifts to F major and straight feel at bar 9 because both come from the Conductor by time while retaining its lane dynamics (`80%`), whereas `Kick` keeps its swung pocket through the straight Chorus because its lane sets a local Voice feel override.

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

A 64-bar arrangement built from six distinct sections placed across eight instances, with two instances carrying local overrides:

| Instance | Section | What the instance changes |
| --- | --- | --- |
| Bars 17 to 24 | Build | none |
| Bars 41 to 48 | Build | Pinned value: Arp rate `2`, accent off |
| Bars 25 to 32 | Drop | none |
| Bars 49 to 56 | Drop (Climax) | Lead adds an octave layer on alternate passes; pinned Arp rate `2`; Ride, Bell, and Perc enter |

What runs where:

```text
On the song, running through sections
  Chords  [Supersaw]   Chord cell |> velocity 54%                     silent in the last bar of each Build
  Arp     [Glass Arp]  Chord cell |> arp |> shape(accent) |> transpose +12

In sections
  Lead    [Anthem Lead]  Hook                                         Drop
                         Hook |> mask(Tease mask) |> velocity 60%     Tease, Build, Outro
  Chords                 Stab voicing |> mask(Stab rhythm)            Drop, covering the pad
  Bass    [Sub Drive]    Sub pulse |> range fold                      Intro, Build, Breakdown, Outro
                         Bass groove |> range fold |> shape(bounce)   Tease, Drop
  Kick    [Club Kick]    Kick 4x4                                     Tease, Drop, Outro
                         a four-bar build phrase                      second half of Build
  Hats, Open hat, Rim  [EDM Kit]   one lane each                      Tease, first half of Build, Drop; hats in Outro
  Clap    [EDM Kit]                                                   second half of Tease, Outro
  Snare   [EDM Kit]      backbeat, tom turnaround every 4th pass      Drop
                         a four-bar roll                              second half of Build
  Crash   [EDM Kit]                                                   Drop, first bar of Breakdown, Outro
  Ride    [EDM Kit]                                                   Climax instance override only
  Bell, Perc, FX Sweep   one lane each
```

- The pad and arp live on the Song sheet so sections do not restate them; Build silences Chords on its last bar via `Item::Silence`.
- The kit is seven lanes sharing one Rack instrument, folding cleanly into one row in Arrange.
- The bass is degree `1` on a rhythm node, following the active harmony automatically by context.
- "Arp rate `2`" in the second Build is a pinned `SectionInstance.values` entry targeting `ParamRef::Node { node, param: NodeParam::ArpRate }`.
