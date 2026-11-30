# Arrangement Space: Nodes, Sheets & Context

This specification defines the arrangement-space material model: addressable nodes, lanes that own their instrument, sections whose sheets override the song beneath them, and context that reaches every event by conductor time or by voice. See [Material & Timing](material-and-timing.md) for the timing and serialization details.

> **Related specifications:** [Material & Timing](material-and-timing.md) · [Decks & Interaction](decks-and-interaction.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md)

---

## 1. Principles

Cadence is a score you can play: music kept as linked material, edited at an explicit scope, and performed by overriding the arrangement and deciding afterwards what to keep.

Four principles follow from that.

1. **Identity is universal and names are optional.** Everything musical can be pointed at from the moment it exists. A name is a label for finding something again, not a condition of using it.
2. **Things point at things.** No object exists only to join two others. A lane has an instrument, a placement points at a node, and a transform points at its inputs.
3. **One rule decides what plays and one decides its context.** What plays is decided by sheets stacked over the arrangement. Context is inherited by conductor time or by voice.
4. **Whatever can be set can be driven, and every operation is available on every surface.** Sound parameters and musical parameters share one address space. Keys, the Action Palette, and typed JSON actions over the control socket expose the same operations.

---

## 2. The model at a glance

Picture the arrangement as a plane with something above it and something below it.

![The arrangement plane with section and live sheets above it and the shared graph below](arrangement-space.svg)

An [interactive version of this figure](arrangement-space-figure.html) can be turned, scrubbed and traced.

- **The plane** is what you hear. Time runs across it and voices run down it. This is the ordinary arrangement view.
- **Above the plane** are sheets that decide what plays: the song's own placements, section sheets over spans of it, and the live performance on top.
- **Below the plane** is one shared graph that says what each thing is made of: sources, and the transforms chained on them.

### Four nouns

| Noun | What it is |
| --- | --- |
| **Node** | Anything musical: a source (notes, rhythm, a value curve) or a transform of other nodes. A node is a function from time to events. It has no position of its own. |
| **Lane** | A voice: an instrument, and the line of things that instrument plays over time. |
| **Section** | A length of time with placements in it and context attached, defined once and placed in the song one or more times. The song itself is the outermost one. |
| **Placement** | A lane, a span of time, and a pointer to a node. It is where the graph surfaces on the plane. |

A part is not an object. It is the role a node plays when a lane places or launches it.

### Two rules

1. **Content is decided by sheet.** On one lane, the highest sheet that says anything wins. Where it says nothing, the sheet below shows through.
2. **Context is decided two ways.** Key, harmony, tempo and feel come from the conductor, by time. Transpose, dynamics and any local feel override come from the voice (the lane and its placement).

---

## 3. Nodes

### 3.1 Identity, names and pointers

- Every node has a stable `Id` from the moment it exists, and anything can point at it.
- A name is an optional label. Sharing or unsharing a node is purely a change in incoming pointers.
- Any number of things may **point** at a node, including a node sitting inside another lane's chain. Whatever shows a node shows how many things point at it.
- Pointers come from placements, launch slots, other nodes (main inputs, side inputs, and variation bases), conductor harmony, modulations, filter grooves and cycle boundaries. All of them count.
- **Lifecycle and visibility follow pointer count and name:**
  - **0 pointers:** An unnamed node with no incoming pointers is collected automatically. A named node with no pointers remains in the Bank marked unused until deleted or reused.
  - **1 pointer, unnamed:** Renders inline inside its single consumer (the placement's chain or parent transform) and stays out of the Bank and top-level Graph columns, while remaining directly addressable by `Id`.
  - **2 or more pointers, or named:** Appears in the Bank and Graph with its live pointer count. A node is never deleted while anything points at it.

Nodes are stored in one flat table, so every edit is a flat upsert by `Id`.

### 3.2 Output types

`Notes`, `Rhythm`, `Values(Degrees)` and `Values(Normalized)`. Inputs are type-checked, and every node has a static signature of type and period.

### 3.3 Sources and transforms

Sources are `Notes`, `Rhythm`, `Values`, `SeededValues` and `Euclidean`.

A transform has one main input and zero or more side inputs. Every input is a pointer to a node. The path of main inputs from a placement down to a source is its **chain**.

| Transform | Main input | Side inputs | Parameters |
| --- | --- | --- | --- |
| Follow | notes | degree curve | none |
| Mask | notes | rhythm or notes | none |
| Transpose | notes | none | semitones |
| Velocity | notes | none | scale |
| Shape | notes | velocity curve, gate curve | none |
| Control | notes | value curve | control name |
| Notes from values | degree curve | rhythm | degree offset, velocity, gate |
| Time scale | notes, rhythm or values | none | numerator, denominator |
| Swing | notes | none | amount |
| Ratchet | notes | none | count |
| Shift | any | none | steps |
| Reverse | any | none | none |
| Chance | notes or rhythm | none | probability, seed |
| Every | any | alternative of the same type | interval |
| Arp | notes | none | mode, rate |
| Range fold | notes | none | low, high |
| Concat | any | the rest, same type | none |
| Stack | notes or rhythm | the rest, same type | none |

- **Velocity** multiplies velocity by a constant. It lives in the chain, so it is shared when one chain is placed several times.
- **Control** sets a named control on each note from a value curve sampled at the note's time at that point in the chain. Evaluated events carry these values. At compile time the control name resolves deterministically against the lane's instrument (a Rack) in strict precedence order:
  1. Matching `panel_pins` label on the Rack.
  2. Rack-level parameter name (e.g., `cutoff`, `resonance`, `tune`, `gain`, `pan`).
  3. Unique matching module parameter name across the Rack's modules.
  4. Explicit `"ModuleName.param"` qualified form.
  A chain holds at most `MAX_LINKS` controls and no resolved target twice. A name that matches nothing or matches more than one module parameter (ambiguous) is warned by the interface and by `--check`, and is otherwise ignored.

**Bypass.** A transform can be bypassed when its output has the same type and period as its main input. That excludes Notes from values, Time scale, Every, Concat and Stack.

### 3.4 Variation and placement exceptions

A node may **vary** another: it points at a base and stores only the steps where it differs, using the same `StepChange` payload as placement exceptions (§5.1):

```rust
struct StepChange { step: u32, events: Vec<NoteEvent> }   // empty events means a rest
```

- In a **`Variation`**, `step` is indexed within the base node's period and replaces everything the base plays on that step on every pass. Evaluation takes the base's result and applies the changes, so later edits to the base reach every untouched step.
- In **`Placement.exceptions`**, `step` is indexed within the placement's own span (`0..length_steps`), so a one-off edit in bar 20 of a long placement does not repeat on earlier passes.
- A **fork** is a `Variation` with no changes yet; a **detach** is a full copy that no longer follows the base.
- When editing notes on a placement whose node is shared or varied, the interface requires an explicit edit scope: **source** (edit the underlying node), **variation** (record a `StepChange` on a `Variation`), or **one-off exception** (record a `StepChange` on `Placement.exceptions`).

### 3.5 The note event

**Pitch is either a degree or an absolute note.**

```rust
enum Pitch { Degree { degree: i16, accidental: i8 }, Midi(u8) }
```

A degree is relative to the key. An absolute note is a fixed MIDI note, which is what a drum pattern uses. Absolute notes ignore key, harmony and transpose wherever they are placed.

**A slot can hold several events.**

| Field | Meaning |
| --- | --- |
| Sub-step offset | Where in the 16th the event falls, `0.0` up to but not including `1.0`. A slot may hold several events at different offsets. |
| Condition | `StepCondition { turn, every }`: which passes the event plays on. |
| Probability | Chance the event sounds, decided by the same position hash `Chance` uses. |
| Retrigger | Evenly spaced repeats inside the event's span. |

**Mini-notation is a way of typing notes.** It writes ordinary events: subdivision becomes offsets, alternation and slow become conditions, `?` becomes probability, `*N` becomes retrigger, and `!` becomes velocity. It is not a kind of node.

### 3.6 Schema

```rust
struct Node { id: Id, name: Option<String>, body: NodeBody }

enum NodeBody {
    Notes { length_steps: u32, events: Vec<NoteEvent> },
    Rhythm { steps: Vec<bool> },
    Values { unit: ValueUnit, period: u32, mode: ValueMode, points: Vec<ValuePoint> },
    SeededValues { unit: ValueUnit, period: u32, seed: u64, min: f32, max: f32 },
    Euclidean { pulses: u16, steps: u16, rotation: i16 },
    Apply { op: Op, bypassed: bool, main: Id, side: Vec<Id> },
    Variation { base: Id, changes: Vec<StepChange> },
}

struct NoteEvent {
    step: u32, offset: f32, pitch: Pitch, velocity: f32, gate: f32,
    condition: StepCondition, probability: f32, retrigger: u8, chord: Vec<ChordTone>,
}
```

---

## 4. Lanes and instruments

```rust
struct Lane { id: Id, name: String, instrument: Id, voice: VoiceSlots, launch: Vec<Launchable> }

struct Launchable { node: Id, phase: PhaseMode, offset_steps: i32 }
```

- **A lane names its instrument.** A placement does not.
- **Several lanes may name one instrument.** The instrument receives every event from every lane that names it, in time order, and applies its own voice rules: zones, polyphony and choke groups.
- **A lane is one line.** Within the song, and within any one section, placements on a lane do not overlap. Layering is a second lane on the same instrument.
- **Order is defined.** Events on the same step and offset reach an instrument in lane order. A mono voice plays the last of them.
- **A sidechain duck is triggered by a lane.**

Compiled events and their provenance carry the lane, the placement and the node.

---

## 5. Sections and sheets

### 5.1 Schema

```rust
struct Song { length_steps: u32, conductor: Conductor, items: Vec<Item>, sections: Vec<SectionInstance> }

struct Section { id: Id, name: String, length_steps: u32, conductor: ConductorSlots,
                 values: Vec<(ParamAddress, f32)>, items: Vec<Item> }

struct SectionInstance { id: Id, section: Id, start_step: u32, conductor: ConductorSlots,
                         values: Vec<(ParamAddress, f32)>, overrides: Vec<Item> }

enum Item {
    Play(Placement),
    Silence { lane: Id, start_step: i32, length_steps: u32 },
}

struct Placement {
    id: Id, lane: Id,
    start_step: i32,               // relative to its section (may be negative); >= 0 on Song
    length_steps: u32,
    node: Id,
    phase: PhaseMode,              // Song | Section | Restart (one enum and parser everywhere)
    offset_steps: i32,
    context: ContextMode,          // §6.3
    voice: VoiceSlots,             // transpose, dynamics, optional local feel
    exceptions: Vec<StepChange>,   // keyed by the placement's own step (0..length_steps)
}
```

- **One item and phase type across all sheets.** Song items, section items, and instance overrides all use `Item::Play(Placement) | Item::Silence { lane, start_step, length_steps }`, and `PhaseMode` (`Song | Section | Restart`) is the single phase enum and parser shared by placements and launch slots.
- **The song's own items are the base of the arrangement.** Their `start_step` is always `>= 0`.
- **A section is defined once and placed as instances.** Sections and instances carry strictly Conductor context and section values across all lanes. A section with no items is a named span.
- **Instances do not overlap.** Their nominal spans, from `start_step` for `length_steps`, are disjoint.
- **A section's items may start before its origin or run past its end.** A pickup that belongs to the chorus has a negative `start_step`, and a tail may run past `section.length_steps`. Anything that falls before song step `0` or at or after `song.length_steps` is clipped.
- **An instance may carry overrides.** Conductor and value overrides change context for that instance, such as modulating the last chorus up a whole step in key. Item overrides replace or silence what one lane plays in that instance. When overriding (`own`) a section item with `start_step < 0`, the override spans the item's full relative range (including its negative start) so the pickup does not leak through from the `Section` sheet underneath.
- **`Silence` is content.** It covers lower sheets on its lane, so a section or instance override can close a lane it does not want showing through (including when keeping a muted lane over a section).

Sections do not contain sections.

### 5.2 Sheets

From lowest to highest:

| Sheet | Holds |
| --- | --- |
| Song | The song's own items |
| Section | The items of each section instance, placed at the instance's start |
| Instance | The overrides of each section instance |
| Live | Launched overrides (§7) |

### 5.3 Which placement plays

For a lane at a song step:

1. Collect every item on that lane whose span covers the step, on every sheet.
2. The item on the highest sheet wins.
3. If two items on the same sheet both cover the step, the one belonging to the instance with the **later `instance.start_step`** wins. Within one section or on the song sheet, items on a lane do not overlap; across adjacent instances, an incoming section's pickup always beats the preceding section's overhanging tail.

A lane that a section does not mention is unaffected by it, so anything placed on the song runs straight through sections. That is how a placement spans a section boundary when it should not repeat with a section: it lives one level up.

### 5.4 Pattern time

| Phase | Clock |
| --- | --- |
| `Song` | `song_step + offset_steps`. Material keeps its place against the song. |
| `Section` | `(song_step - instance.start_step) + offset_steps` (or `song_step + offset_steps` on the song sheet). Periodic nodes wrap via Euclidean modulo so pickups align cleanly into beat 1 of the section. |
| `Restart` | `(song_step - item_abs_start) + offset_steps`. Counts from the placement's own start. |

`Section` phase makes a reused section sound the same each time while keeping its items in step with each other. With `Song` phase, a five-step motif lands differently in each instance, which is sometimes the point.

A jump or loop to a section starts at its origin. A pickup before the origin sounds only when playback arrives through the bars before it.

---

## 6. Context

### 6.1 Slots

Context is split cleanly into **Conductor** (shared across the band by time: `Song → Section → Instance`) and **Voice** (owned by one lane or placement: `Lane → Placement`). A slot holds one value at each level that sets it; levels combine by the slot's rule.

```rust
struct Conductor { key: Key, harmony: Option<Id>, tempo: f64, feel: f32 }
struct ConductorSlots { key: Option<Key>, harmony: Option<Id>, tempo: Option<f64>, feel: Option<f32> }
struct VoiceSlots { transpose: Option<i16>, dynamics: Option<f32>, feel: Option<f32> }
```

| Slot | Kind | Set on | How levels combine | Where it applies |
| --- | --- | --- | --- | --- |
| Key (root and scale) | Conductor | Song, section, instance | Nearest wins | Pitch resolution and key-dependent transforms |
| Harmony (a degree curve) | Conductor | Song, section, instance | Nearest wins | At each notes source |
| Tempo | Conductor | Song, section, instance | Nearest wins | The clock and tempo-synced DSP |
| Feel (swing amount) | Conductor (+ Voice override) | Song, section, instance; optionally overridden on lane or placement | Nearest wins (Voice overrides Conductor) | After the chain, on the song's 16th grid |
| Transpose | Voice | Lane, placement | Adds (`lane + placement`) | After the chain |
| Dynamics (velocity scale) | Voice | Lane, placement | Multiplies (`lane × placement`) | After the chain |

### 6.2 Conductor and voice

**Conductor slots resolve by time (`Song → Section → Instance`).** For an event at a song step, the section instance covering that step supplies `key`, `harmony`, `tempo` and `feel` (checked instance, then section, then song).

**Voice slots resolve by lane and placement (`Lane → Placement`).** A placement reads `transpose` (added with its lane) and `dynamics` (multiplied with its lane), plus an optional local `feel` override (`placement → lane → conductor`). Sections and section instances carry no voice slots; they are strictly Conductor-level.

How each is applied:

- **Harmony** shifts degree-pitched notes where they enter a chain, at each notes source, read at the step the event sounds on. Transforms further up the chain, such as range fold and arp, see harmonised notes. The song's harmony is read from song step `0`. A section's harmony is indexed relative to its instance's origin (`song_step - instance.start_step`) using signed arithmetic; when an `Own`-context pickup sounds before `instance.start_step` (`song_step - instance.start_step < 0`), the harmony clock **clamps to step `0`** (reading the section's bar-1 chord rather than wrapping or underflowing).
- **Key** is read when a degree becomes a pitch, and by the transforms that need pitches: Transpose, Range fold and Arp.
- **Transpose** and **dynamics** apply to a placement's events after its chain.
- **Feel** delays the odd 16ths of the song grid after the chain.
- **Absolute-pitched notes** ignore key, harmony and transpose.

**Explicit beats inherited, for the slots where nearest wins.** A chain that contains Follow does not also receive the inherited harmony. A chain that contains Swing does not also receive the inherited feel (neither conductor nor voice feel). Transpose and dynamics always combine with whatever the chain does.

### 6.3 Own, follow or anchor

```rust
enum ContextMode { Follow, Own, Instance(Id) }
```

Because sections and instances are strictly Conductor-level, `ContextMode` unambiguously governs **Conductor** resolution (`key`, `harmony` and `feel`); Voice slots always come from the placement and its lane.

- **Follow** reads the conductor at each event's own time. It is the default for items on the song. An arp that runs from the verse into the chorus changes key and feel at the boundary.
- **Own** reads the conductor from the section instance the item belongs to, for the item's whole span (including pickups before `instance.start_step`, where harmony clamps to step `0`, and tails past the instance's end). It is the default for items in a section or instance override. A chorus pickup is in the chorus's key and feel from its first note, and a phrase that rings past the end of the chorus stays in the chorus's key and feel.
- **Instance** reads the conductor from a named section instance. It is for an item on the song that should share a section's conductor context without belonging to that section. If the instance is removed, the item falls back to Follow and says so.

Tempo is never anchored, because two tempos cannot run at once.

There are two ways to write a pickup:

| Way | Where it lives | When the section is placed again |
| --- | --- | --- |
| An item in the section with a negative start | In the section | The pickup comes with it |
| A placement on the song, anchored to the instance | On the song | It stays where it was written |

---

## 7. The live sheet

- **Launch** puts an item on the live sheet for one lane. **Release** removes it. Both land on a boundary.
- **Staging** lands several launches, releases and flag changes on one boundary.
- **A launched item reads Conductor context by time and Voice context from its own lane.** Its key, harmony, tempo and conductor feel come from the section instance under it at each moment (or from the song), while its transpose, dynamics and any local feel override come from the lane it launches on.
- **Keep writes down what was heard.** The kept span is split at section boundaries. Each piece inside a section instance becomes an override of that instance (or an `Item::Silence` override when keeping a muted lane over a section), and each piece outside becomes a placement on the song. The override sheet sits above the section's own items, so the kept part still wins.

Parameters have the same layer:

- Any address (§8) can hold a **live value** that overrides its written or driven value. It is heard at once, not on a boundary.
- A hand on a driven control sets its live value: its keys, its value field, or a mapped knob. A command that sets a value writes what is written.
- Release returns the address to what is written.
- Keep writes the live value as the address's constant, and as a held point at the current step if a curve drives it.

Live flags (mute and solo) stay outside undo and outside the song's revision.

---

## 8. One address space

### 8.1 One address type

`ParamAddress` names every parameter that can be set or driven:

| Address | Reaches |
| --- | --- |
| `Rack`, `Zone`, `Module`, `Cable` | An instrument's parameters |
| `Channel`, `Send`, `Effect` | The mixer's parameters |
| `Node { node, param }` | A transform or source parameter: swing amount, chance probability, ratchet count, arp rate |
| `Lane { lane, slot }` | A lane's voice slots (`transpose`, `dynamics`, `feel`) |
| `Song { slot }`, `Section { section, slot }` | Conductor `tempo` and `feel`. Key and harmony are set by edits, not driven. |
| `Macro { index }` | A macro's value |

A direct modulation of channel gain multiplies with the fader and the duck. It does not replace them.

### 8.2 Sound, score and structural addresses

| Class | Examples | Driven over time | Effect of a change |
| --- | --- | --- | --- |
| Sound | Rack, mixer and effect parameters | Yes | Heard at once, through the sound-only path |
| Score | Swing amount, chance probability, ratchet count, arp rate, voice slots, conductor feel | Yes | Changes events, so it recompiles like an edit and lands on the edit boundary |
| Structural | Time scale ratio, Every interval, Euclidean steps, what Concat and Stack contain | No | Changes a node's period or type, so it is an edit only |

The structural class keeps every node's period static.

### 8.3 What can drive an address

A constant, a value curve on the song clock, a macro binding, MIDI learn, a section value, and a live value.

For one address the order is: live value, then direct modulation, then section value, then macro fan-out, then the constant.

**Section values.** A section, or one instance of it, can pin any driven address for its span: "arp rate 2 in the second Build". Section values resolve by time, like the conductor, because the thing they pin often does not belong to the section.

A parameter that varies over time is a pure function of time, so evaluation is stateless and renders are bit-identical.

---

## 9. Operations

Every edit is one of these moves. Keys, the Action Palette, and typed JSON actions over the control socket each expose all of them.

| Operation | What it does |
| --- | --- |
| Place | Put a pointer to a node on a lane for a span, on the song or in a section |
| Launch, release, stage | Put pointers on the live sheet, take them off, or do several at once |
| Keep | Write the live sheet into the arrangement |
| Group, ungroup | Make a section from a span of placements, or dissolve one |
| Silence | Make a lane play nothing for a span |
| Wrap, unwrap | Add or remove a transform in the chain under a placement |
| Bypass, reorder | Switch a transform off without removing it, or move it in its chain |
| Set | Change a parameter or slot at its address |
| Point | Change what a placement, input or slot points at |
| Name | Give a node a label, or remove it |
| Vary, detach | Make a node that follows another except where it differs, or a full copy |
| Freeze | Replace a chain with its result as literal notes |
| Extract | Turn part of some literal notes into shared material: a rhythm, a contour, or a duplicate found elsewhere |
| Own, follow, anchor | Choose how a placement inherits context |

Scope is part of every edit. The interface shows it, together with how many things point at the node being edited.

---

## 10. Compilation and engine contract

- **Evaluation** is a pure recursion over nodes. Static subgraphs (whose nodes have no driven score parameters) memoise on `(node_id, pattern_time, EvalContext)`. Subgraphs containing a driven score parameter additionally include `song_step` (or the resolved parameter tuple at that step) in the memo key, preserving pure stateless evaluation and bit-identical renders.
- **Compilation** resolves content by §5.3 and context by §6.2 for each event.
- **An instrument receives the events of every lane that names it**, ordered by step, offset and lane.
- **The sound-only path** applies to sound addresses. A change to a score address takes the full compile path.
- **A macro** bound to a sound address is heard at once. A macro bound to a score address changes events and lands on the edit boundary.
- **Live values** are recorded in the take journal, so a replayed take matches what was heard. Live values on score addresses are applied at most once per step.
- **Tempo by section** propagates a per-step tempo map into `MixEngine` alongside the compiled event stream, so both step durations (scheduler and offline rendering) and tempo-synced DSP (`Delay`, `LfoNode`, `Filter`) follow section tempo changes smoothly.
- **Limits** such as the lane and instrument counts are constants sized to what the model needs. The engine does not depend on the lane count.
- **The project file** has a schema version and no converters.

---

## 11. Interface

No deck is added.

- The Part deck's `CHAIN` section lists the chain. Transforms are added, bypassed, reordered (`J`/`K` in Edit mode) and nudged there like mixer inserts, with a live evaluated preview in the right half.
- Source chips and pattern headers show each transform's parameters and allow nudging the focused parameter in Edit mode.
- Pickers list what is related to the current node first.
- The Bank lists named and shared (2 or more pointers) nodes, and marks named nodes with 0 pointers as unused. Unnamed single-consumer nodes render inline inside their consumer.
- Arrange draws section sheets (`§`/`‡`) over the song sheet, folds lanes that share an instrument into one row, and scrolls/pages the section list when a song has more sections than fit in one bank.
- The placement detail shows a live evaluated preview alongside timing/scope controls, and offers Own, Follow or an instance when a placement touches more than one context.
- The Graph deck has a Composition view of the graph below the plane: named/shared sources, each stage of transforms, lanes (counting both song and section items) and instruments, with main inputs and side inputs (including song and section harmony) drawn differently and whatever is sounding lit. Transforms are adjusted, added and removed there as well.

---

## 12. Worked examples

### 12.1 Sixteen bars

A song in D minor at 124 BPM with swing 18%. The Verse covers bars 1 to 8 and sets nothing. The Chorus covers bars 9 to 16 and sets F major, 128 BPM, its own harmony and a straight feel. The `Arp` lane has voice dynamics 80%, and the `Kick` lane carries a local feel override of swing 18%.

| Lane | Song | Verse | Chorus | Live |
| --- | --- | --- | --- | --- |
| Kick (local feel: swing 18%) | Beat, bars 1 to 16 | none | Kick fill, bars 13 to 16 | none |
| Lead | none | Motif, bars 3 to 8 | Motif with an answer every fourth pass, from half a bar before bar 9 | Motif up an octave, bars 11 to 13 |
| Arp (dynamics: 80%) | Arp over the chord cell, bars 5 to 12 | none | none | none |

What plays, and in what context:

| Lane and bar | Plays | Why | Key / Harmony | Feel / Voice |
| --- | --- | --- | --- | --- |
| Kick, bar 10 | Beat | The Chorus says nothing for Kick before bar 13, so the song shows through | none: absolute notes | swing 18% (lane voice override beats Chorus conductor) |
| Kick, bar 14 | Kick fill | Section sheet over song sheet | none: absolute notes | swing 18% (lane voice override applies to all items on Kick) |
| Lead, bar 12 | Motif up an octave | Live sheet over section sheet | F major, Chorus harmony (Conductor, by time) | straight (Conductor, by time) |
| Lead, the half bar before bar 9 | The Chorus lead's pickup | Chorus has the later `instance.start_step` on the Section sheet | F major, Chorus bar-1 chord (`Own`, negative harmony clamped to step `0`) | straight (`Own`, from the Chorus) |
| The same pickup, set to Follow | The same | The same | D minor, song harmony (Conductor, by time) | swing 18% (Conductor, by time) |
| Arp, bar 7 | Arp | Only the song says anything for Arp | D minor (Conductor, by time) | swing 18% (Conductor), dynamics 80% (Voice) |
| Arp, bar 10 | Arp | The same placement, still on the song | F major (Conductor, by time) | straight (Conductor, by time), dynamics 80% (Voice) |

The arp and kick show the split in §6.2: `Arp` shifts to F major and straight feel at bar 9 because both come from the Conductor by time while keeping its lane dynamics (`80%`), and `Kick` keeps its swung pocket through the straight Chorus because its lane sets a local Voice feel override.

### 12.2 A loop

Eight bars: a kit, bass, pad and lead on one harmony.

```text
Song   8 bars · D harmonic minor · 124 BPM · harmony: Harmony · feel: swing 18%

Kick   [909 kit]      kick notes
Hats   [909 kit]      hat notes |> time scale ×3 |> chance 30%
Clap   [909 kit]      clap notes
Bass   [Sub bass]     bass notes
Pad    [Warm pad]     chord notes
Lead   [Pulse lead]   Motif |> every 4: reverse        can also launch: Motif |> transpose +12

Named: Harmony, Motif
```

- Three lanes share the kit.
- Bass, pad and lead follow the harmony by context.
- Swing is set once, on the song.
- Two things need names, because two things are shared.

### 12.3 A song with form

Afterglow has eight sections in its timeline. Six are distinct, and two are an earlier one with changes:

| Instance | Section | What the instance changes |
| --- | --- | --- |
| Bars 17 to 24 | Build | nothing |
| Bars 41 to 48 | Build | Arp rate 2, accent off |
| Bars 25 to 32 | Drop | nothing |
| Bars 49 to 56 | Drop, as the Climax | Lead adds an octave layer on alternate passes; Arp rate 2; the ride plays; Bell and Perc play throughout |

What runs where:

```text
On the song, running through sections
  Chords  [Supersaw]   Chord cell |> velocity 54%                  silent in the last bar of each Build
  Arp     [Glass Arp]  Chord cell |> arp |> shape(accent) |> transpose +12

In sections
  Lead    [Anthem Lead]  Hook                                      Drop
                         Hook |> mask(Tease mask) |> velocity 60%  Tease, Build, Outro
  Chords                 Stab voicing |> mask(Stab rhythm)         Drop, covering the pad
  Bass    [Sub Drive]    Sub pulse |> range fold                   Intro, Build, Breakdown, Outro
                         Bass groove |> range fold |> shape(bounce)   Tease, Drop
  Kick    [Club Kick]    Kick 4x4                                  Tease, Drop, Outro
                         a four-bar build phrase                   second half of Build
  Hats, Open hat, Rim  [EDM Kit]   one lane each                   Tease, first half of Build, Drop; hats in the Outro
  Clap    [EDM Kit]                                                second half of Tease, Outro
  Snare   [EDM Kit]      backbeat, tom turnaround every 4th pass   Drop
                         a four-bar roll                           second half of Build
  Crash   [EDM Kit]                                                Drop, first bar of Breakdown, Outro
  Ride    [EDM Kit]                                                the Climax only
  Bell, Perc, FX Sweep   one lane each
```

- The pad and the arp live on the song, so sections do not have to restate them.
- The kit is seven lanes on one instrument. Folded, it is one row.
- The bass is the harmony's root on a rhythm: notes on degree 1 that follow the harmony by context.
- "Arp rate 2" in the second Build is a section value.
