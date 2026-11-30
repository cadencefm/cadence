# Arrangement Space: Nodes, Sheets & Context

This specification defines the material model Cadence is being built towards on this branch: addressable nodes, lanes that own their instrument, sections whose sheets override the song beneath them, and context that reaches every event by time or by membership. The model the code implements today is defined in [Material & Timing](material-and-timing.md).

> **Related specifications:** [Material & Timing](material-and-timing.md) · [Decks & Interaction](decks-and-interaction.md) · [Protocols & Persistence](protocols.md) · [Design Decisions](../design-decisions.md)

---

## 1. Principles

Cadence is a score you can play: music kept as linked material, edited at an explicit scope, and performed by overriding the arrangement and deciding afterwards what to keep.

Four principles follow from that.

1. **Identity is universal and names are optional.** Everything musical can be pointed at from the moment it exists. A name is a label for finding something again, not a condition of using it.
2. **Things point at things.** No object exists only to join two others. A lane has an instrument, a placement points at a node, and a transform points at its inputs.
3. **One rule decides what plays and one decides its context.** What plays is decided by sheets stacked over the arrangement. Context is inherited by time or by membership.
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
2. **Context is decided two ways.** Key, harmony and tempo come from the conductor, by time. Everything else comes from what a placement belongs to.

---

## 3. Nodes

### 3.1 Identity, names and pointers

- Every node has a stable `Id` from the moment it exists, and anything can point at it.
- A name is an optional label.
- A node has one **owner**: the placement, launch slot or node whose chain it sits in, or the project itself for free-standing material. Any number of other things may **point** at it.
- Pointing at a node inside another lane's chain is allowed. Whatever shows a node shows how many things point at it.
- Pointers come from placements, launch slots, other nodes, conductor harmony, modulations, filter grooves and cycle boundaries. All of them count.
- A node is never deleted while something points at it. If its owner is removed, the node moves to the project as free-standing material. A node the project owns, with no name and no pointers, is collected.

Nodes are stored in one flat table. Ownership is a field, not nesting, so edits are flat upserts by `Id`.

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
- **Control** sets a named control on each note from a value curve sampled at the note's time at that point in the chain. Evaluated events carry these values. At compile time the name resolves against the lane's instrument and becomes a parameter lock. A chain holds at most `MAX_LINKS` controls and no name twice. A name the instrument does not have is reported by the interface and by `--check`, and is otherwise ignored.

**Bypass.** A transform can be bypassed when its output has the same type and period as its main input. That excludes Notes from values, Time scale, Every, Concat and Stack.

### 3.4 Variation

A node may **vary** another: it points at a base and stores only the steps where it differs.

```rust
struct StepChange { step: u32, events: Vec<NoteEvent> }   // no events means a rest
```

- A change is keyed by step within the base's period and replaces everything the base plays on that step.
- Evaluation takes the base's result and applies the changes. Later edits to the base reach every step the variation has not changed.
- A **fork** is a variation with no changes yet.
- A **detach** is a full copy that no longer follows the base.

Placement exceptions are a separate thing (§5.1). They are keyed by the placement's own step, so a single change in bar 20 of a long placement does not repeat with the pattern.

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
struct Node { id: Id, name: Option<String>, owner: Owner, body: NodeBody }

enum Owner { Project, Node(Id), Placement(Id), Launch { lane: Id, slot: u16 } }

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
struct Lane { id: Id, name: String, instrument: Id, slots: MemberSlots, launch: Vec<Launchable> }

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
struct Song { length_steps: u32, conductor: Conductor, slots: MemberSlots, items: Vec<Item>, sections: Vec<SectionInstance> }

struct Section { id: Id, name: String, length_steps: u32, conductor: ConductorSlots, slots: MemberSlots,
                 values: Vec<(ParamAddress, f32)>, items: Vec<Item> }

struct SectionInstance { id: Id, section: Id, start_step: u32, conductor: ConductorSlots, slots: MemberSlots,
                         values: Vec<(ParamAddress, f32)>, overrides: Vec<Item> }

enum Item {
    Play(Placement),
    Silence { lane: Id, start_step: i32, length_steps: u32 },
}

struct Placement {
    id: Id, lane: Id,
    start_step: i32,            // relative to its section; may be negative there
    length_steps: u32,
    node: Id,
    phase: PhaseMode,           // Song | Restart | Section
    offset_steps: i32,
    context: ContextMode,       // §6.3
    slots: MemberSlots,
    exceptions: Vec<Exception>, // keyed by the placement's own step
}
```

- **The song's own items are the base of the arrangement.** They start at or after step 0.
- **A section is defined once and placed as instances.** A section with no items is a named span.
- **Instances do not overlap.** Their nominal spans, from `start_step` for `length_steps`, are disjoint.
- **A section's items may start before its origin or run past its end.** A pickup that belongs to the chorus has a negative start. Anything that would fall before the song's first step or after its last is cut off.
- **An instance may carry overrides.** Slot and value overrides change context for that instance, such as the last chorus up a tone. Item overrides replace or silence what one lane plays in that instance.
- **`Silence` is content.** It covers lower sheets on its lane, so a section can close a lane it does not want showing through.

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
3. If two items on the same sheet both cover the step, the one that starts later wins. Within one section this cannot happen. Between two instances it happens when one section's tail meets the next section's pickup.

A lane that a section does not mention is unaffected by it, so anything placed on the song runs straight through sections. That is how a placement spans a section boundary: it lives one level up.

### 5.4 Pattern time

| Phase | Clock |
| --- | --- |
| `Song` | The song step plus the offset. Material keeps its place against the song. |
| `Restart` | Counts from the placement's own start. |
| `Section` | Counts from the start of the section instance the item belongs to. |

`Section` phase makes a reused section sound the same each time while keeping its items in step with each other. With `Song` phase, a five-step motif lands differently in each instance, which is sometimes the point.

A jump or loop to a section starts at its origin. A pickup before the origin sounds only when playback arrives through the bars before it.

---

## 6. Context

### 6.1 Slots

A slot holds one value at each level that sets it. Levels combine by the slot's rule.

```rust
struct ConductorSlots { key: Option<Key>, harmony: Option<Id>, tempo: Option<f64> }   // Conductor: all three set
struct MemberSlots { feel: Option<f32>, transpose: Option<i16>, dynamics: Option<f32> }
```

| Slot | Kind | Set on | How levels combine | Where it applies |
| --- | --- | --- | --- | --- |
| Key (root and scale) | Conductor | Song, section, instance | Nearest wins | Pitch resolution and key-dependent transforms |
| Harmony (a degree curve) | Conductor | Song, section, instance | Nearest wins | At each notes source |
| Tempo | Conductor | Song, section, instance | Nearest wins | The clock |
| Feel (swing amount) | Member | Song, section, instance, lane, placement | Nearest wins | After the chain, on the song's 16th grid |
| Transpose | Member | Song, section, instance, lane, placement | Adds | After the chain |
| Dynamics (velocity scale) | Member | Song, section, instance, lane, placement | Multiplies | After the chain |

### 6.2 Conductor and membership

**Conductor slots resolve by time.** For an event at a song step, the section instance covering that step supplies the value if it or its section sets one, and otherwise the song does.

**Member slots resolve by membership.** A placement reads them from itself, then its lane, then the instance and section that own it if any, then the song.

How each is applied:

- **Harmony** shifts degree-pitched notes where they enter a chain, at each notes source, read at the step the event sounds on. Transforms further up the chain, such as range fold and arp, see harmonised notes. A section's harmony is read from the instance's first step, so it plays the same in every instance; the song's is read from the start of the song.
- **Key** is read when a degree becomes a pitch, and by the transforms that need pitches: Transpose, Range fold and Arp.
- **Transpose** and **dynamics** apply to a placement's events after its chain.
- **Feel** delays the odd 16ths of the song grid after the chain.
- **Absolute-pitched notes** ignore key, harmony and transpose.

**Explicit beats inherited, for the slots where nearest wins.** A chain that contains Follow does not also receive the inherited harmony. A chain that contains Swing does not also receive the inherited feel. Transpose and dynamics always combine with whatever the chain does.

### 6.3 Own, follow or anchor

```rust
enum ContextMode { Follow, Own, Instance(Id) }
```

- **Follow** reads the conductor at each event's own time. It is the default for items on the song. An arp that runs from the verse into the chorus changes key at the boundary.
- **Own** reads the conductor from the section instance the item belongs to, for the item's whole span. It is the default for items in a section. A chorus pickup is in the chorus's key from its first note, and a phrase that rings past the end of the chorus stays in the chorus's key.
- **Instance** reads every inherited slot, conductor and member, from a named instance. It is for an item on the song that should behave as part of a section without belonging to it. If the instance is removed, the item falls back to Follow and says so.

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
- **A launched item reads context by time.** Its conductor and its member slots both come from the section instance under it at each moment, or from the song.
- **Keep writes down what was heard.** The kept span is split at section boundaries. Each piece inside a section instance becomes an override of that instance, and each piece outside becomes a placement on the song. The override sheet sits above the section's own items, so the kept part still wins.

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
| `Lane { lane, slot }` | A lane's member slots |
| `Song { slot }`, `Section { section, slot }` | Tempo and the member slots. Key and harmony are set by edits, not driven. |
| `Macro { index }` | A macro's value |

A direct modulation of channel gain multiplies with the fader and the duck. It does not replace them.

### 8.2 Sound, score and structural addresses

| Class | Examples | Driven over time | Effect of a change |
| --- | --- | --- | --- |
| Sound | Rack, mixer and effect parameters | Yes | Heard at once, through the sound-only path |
| Score | Swing amount, chance probability, ratchet count, arp rate, member slots | Yes | Changes events, so it recompiles like an edit and lands on the edit boundary |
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

- **Evaluation** is a pure recursion over nodes. Three transforms and pitch resolution read the key, so a node's result depends on the context it is asked in. Results are memoised by node `Id` together with that context.
- **Compilation** resolves content by §5.3 and context by §6.2 for each event.
- **An instrument receives the events of every lane that names it**, ordered by step, offset and lane.
- **The sound-only path** applies to sound addresses. A change to a score address takes the full compile path.
- **A macro** bound to a sound address is heard at once. A macro bound to a score address changes events and lands on the edit boundary.
- **Live values** are recorded in the take journal, so a replayed take matches what was heard. Live values on score addresses are applied at most once per step.
- **Tempo by section** means the duration of a step varies over the song. The scheduler and offline rendering take each step's duration from the conductor.
- **Limits** such as the lane and instrument counts are constants sized to what the model needs. The engine does not depend on the lane count.
- **The project file** has a schema version and no converters.

---

## 11. Interface

No deck is added.

- The Part deck's `PERFORMANCE` section lists the chain. Transforms are added, bypassed, reordered and nudged there like mixer inserts.
- Source chips and pattern headers show each transform's parameters, and `,` and `.` nudge the focused one.
- Pickers list what is related to the current node first.
- The Bank lists named and shared nodes, and marks anything nothing points at.
- Arrange draws section sheets the way it draws a live override over the arranged part. Lanes that share an instrument can fold into one row.
- The placement detail offers Own, Follow or an instance when a placement touches more than one context.
- The Graph deck has a Composition view of the graph below the plane: sources, each stage of transforms, lanes and instruments, with main inputs and side inputs drawn differently and whatever is sounding lit. Transforms are adjusted, added and removed there as well.

---

## 12. Worked examples

### 12.1 Sixteen bars

A song in D minor at 124 BPM with swing 18%. The Verse covers bars 1 to 8 and sets nothing. The Chorus covers bars 9 to 16 and sets F major, 128 BPM, its own harmony and a straight feel.

| Lane | Song | Verse | Chorus | Live |
| --- | --- | --- | --- | --- |
| Kick | Beat, bars 1 to 16 | none | Kick fill, bars 13 to 16 | none |
| Lead | none | Motif, bars 3 to 8 | Motif with an answer every fourth pass, from half a bar before bar 9 | Motif up an octave, bars 11 to 13 |
| Arp | Arp over the chord cell, bars 5 to 12 | none | none | none |

What plays, and in what context:

| Lane and bar | Plays | Why | Key | Feel |
| --- | --- | --- | --- | --- |
| Kick, bar 10 | Beat | The Chorus says nothing for Kick before bar 13, so the song shows through | none: absolute notes | swing 18%, from the song |
| Kick, bar 14 | Kick fill | Section sheet over song sheet | none: absolute notes | straight, from the Chorus |
| Lead, bar 12 | Motif up an octave | Live sheet over section sheet | F major, by time | straight, from the Chorus under it |
| Lead, the half bar before bar 9 | The Chorus lead's pickup | It starts later than the Verse lead on the same sheet | F major: it belongs to the Chorus | straight, from the Chorus |
| The same pickup, set to Follow | The same | The same | D minor, by time | straight, from the Chorus |
| Arp, bar 7 | Arp | Only the song says anything for Arp | D minor, by time | swing 18%, from the song |
| Arp, bar 10 | Arp | The same placement, still on the song | F major, by time | swing 18%, from the song |

The arp shows the split in §6.2: it changes key at bar 9 because key comes by time, and it keeps the song's swing because feel comes by membership.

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
