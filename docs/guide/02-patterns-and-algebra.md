# Chapter 2 · Nodes, Chains & Arrangement Space

> Previous: [Quick Tour](01-quick-tour.md) · **Chapter 2** · Next: [Modular Rack Instruments & Assets](03-instruments-and-assets.md)

Cadence never forces you to bake musical ideas into disconnected clips. This chapter covers the four nouns of arrangement space, unnamed inline nodes vs. named Bank material, **Conductor vs. Voice context** (`Follow` / `Own` / `Instance`), **per-section time signatures & `BarMap`**, all **5 source bodies + 18 transforms + `Variation`**, native sub-step `NoteEvent`s with interactive sub-step editing, and the Pattern & Value Curve editor.

---

## 1. The Four Nouns of Arrangement Space

Picture the arrangement as a plane with **sheets** stacked above it (Song, Section, Instance, Live) and one shared **node graph** below it:

| Noun | What It Is | Key Properties |
|---|---|---|
| **Node** | Anything musical: a source (`Notes`, `Rhythm`, `Values`, `SeededValues`, `Euclidean`), a transform (`Apply`), or a `Variation` over another node. Has no song position of its own. | Stable `Id`, optional `name` (`Option<String>`), static output type (`Notes`, `Rhythm`, `Values(Degrees)`, `Values(Normalized)`) and static period. |
| **Lane** | A voice: owns its instrument and the line of non-overlapping music that instrument plays. | `instrument: Id`, **`VoiceSlots`** (`transpose`, `dynamics`, optional local `feel`), Song-sheet placements, and **`launch`** slots (`Launchable { node, phase, offset_steps }`). Multiple lanes can share one instrument (bracketed & foldable with `f` in Arrange). |
| **Section** | A reusable length of time with placements/silences, conductor context, and pinned parameter values, defined once and placed as one or more disjoint **SectionInstances**. | `ConductorSlots` (`key`, `harmony`, `tempo`, `feel`, `time_signature`), **`Section.values`** / **`SectionInstance.values`** (`Vec<(ParamAddress, f32)>`), `items` (`Item::Play(Placement)` or `Item::Silence`), and per-instance `overrides`. |
| **Placement** | A lane, a span of time, and a pointer to a `Notes` node—where the graph surfaces on the plane. | `start_step` (may be `< 0` in sections for pickups), `length_steps`, `PhaseMode` (`Song` \| `Section` \| `Restart`), `offset_steps`, **`ContextMode`** (`Follow` \| `Own` \| `Instance`), **`VoiceSlots`**, and one-off **`exceptions`**. |

### Identity, Optional Names & Inline Folding
Every node has a stable `Id` from the moment it exists; a name is simply an optional label for finding it again. Visibility and lifecycle follow **pointer count** (placements, launch slots, transform inputs, variation bases, conductor harmonies, modulations, filter grooves, and cycle boundaries all count):

- **0 pointers:** Unnamed nodes with zero incoming pointers are collected automatically. Named nodes with zero pointers remain in the **Bank (`gb`)** marked **`unused`** until reused or deleted.
- **1 pointer, unnamed:** Renders **inline** inside its single consumer (the placement's `CHAIN` rows or its parent transform in the Composition Graph) and stays out of the Bank and top-level Graph columns, while remaining directly addressable by `Id` (for `ParamAddress::Node`, wrapping, bypassing, or naming later).
- **2 or more pointers, or named:** Appears as a first-class card in the **Bank** and **Graph** with its live pointer count (e.g., `3 pointers`). A node cannot be deleted while anything points at it.

### Phase Modes: `Song`, `Section` & `Restart`
One unified `PhaseMode` enum governs both placements and launch slots:
- **`Song`:** `song_step + offset_steps`. Material keeps its place against the global song clock across breaks, mutes, and separate placements.
- **`Section`:** `(song_step - instance.start_step) + offset_steps` (wrapping via Euclidean modulo for negative-start pickups so pickups align cleanly into beat 1 of the section). Every instance of a reused section sounds the same while keeping its items in step.
- **`Restart`:** `(song_step - item_abs_start) + offset_steps`. Counts from step `0` at the placement's own start—ideal for drum fills, risers, and turnarounds.

---

## 2. Conductor Context, Voice Context & `ContextMode`

Context splits cleanly into **Conductor** (shared across the band by time: `Song → Section → Instance`) and **Voice** (owned by one line: `Lane → Placement`):

| Slot | Kind | Set On | How Levels Combine | Where It Applies |
|---|---|---|---|---|
| **Key** *(root & scale)* | Conductor | Song, Section, Instance | Nearest wins | Degree-to-pitch resolution, `Transpose`, `RangeFold`, `Arp` |
| **Harmony** *(degree curve)* | Conductor | Song, Section, Instance | Nearest wins | At each `Notes` source (section harmony indexes from `instance.start_step`, clamping negative `Own` pickups to step `0`) |
| **Tempo** *(BPM)* | Conductor | Song, Section, Instance | Nearest wins | Global scheduler clock, offline render, and tempo-synced DSP (`Delay`, `Lfo`, `Filter`) |
| **Time Signature** *(meter)* | Conductor | Song, Section, Instance | Nearest wins | `BarMap` bar/beat boundaries, Arrange ruler & meter pills, Pattern grid & `{`/`}` jumps, Chrome `BBB.B.S`, and live beat/bar quantization |
| **Feel** *(swing `0..0.45`)* | Conductor (+ Voice override) | Song, Section, Instance; optionally overridden on Lane or Placement | Nearest wins (`Placement → Lane → Conductor`) | After the chain, on the song's 16th grid |
| **Transpose** *(semitones)* | Voice | Lane, Placement | Adds (`lane + placement`) | After the chain (degree notes only; fixed MIDI notes ignore it) |
| **Dynamics** *(velocity scale)* | Voice | Lane, Placement | Multiplies (`lane × placement`) | After the chain |

**Explicit beats inherited** for nearest-wins slots: a chain containing `Follow` does not also receive inherited conductor harmony, and a chain containing `Swing` does not also receive inherited conductor or voice feel. `Transpose` and `Dynamics` always combine with whatever the chain does.

### `ContextMode`: `Follow`, `Own` or `Instance`
`ContextMode` governs how a placement inherits **Conductor** context (`key`, `harmony`, `feel`, `time_signature`; tempo is never anchored because two tempos cannot run at once):

- **`Follow`** *(default on the Song sheet)*: Reads the conductor at each event's own time. A pad or arp placed across bars 1–32 on the Song sheet automatically changes key, harmony, feel, and active meter whenever it crosses into a Chorus.
- **`Own`** *(default inside a Section or Instance override)*: Anchors to its own sheet's conductor—inside a Section/Instance override it reads that instance's conductor for the placement's entire span, including **pickups** (`start_step < 0`, where section harmony clamps to step `0` so the pickup already sings in the Chorus's key and chord 1) and **overhanging tails** past the section's end; when explicitly set on a Song-sheet placement, it stays anchored to the Song conductor even while crossing covering sections.
- **`Instance(id)`**: Anchors a Song-sheet placement to a specific section instance so it foreshadows or echoes that instance's key, harmony, feel, and meter without belonging to the section. (If that instance is removed, it falls back cleanly to `Follow`.)

### Per-Section Time Signatures & `BarMap`
Cadence represents musical meter in 16th-note step units (`TimeSignature { numerator, denominator }` with `denominator ∈ {2, 4, 8, 16}`, `1 <= numerator <= 32`, and up to `64` steps/bar), computed across the song through one authoritative **`BarMap`**:

- **Song Default (`gP` / Palette `:` `"Set Song Time Signature"`):** Open **Song Properties (`gP` / `Ctrl+Shift+i`)** and select **`Time Signature`** (`e` + `h`/`l` cycles 14 built-in presets `2/4`–`11/16`, `H`/`L` steps by 3, `Enter` parses any exact `N/D` meter, `Backspace` resets to `4/4`), or send `Action::SetTimeSignature`. Whenever switching to a shorter meter (e.g., `4/4` → `3/4` or `7/8`) would otherwise leave existing placements or sections past `bars`, Cadence atomically expands `bars` in the same undo transaction so nothing is clipped.
- **Per-Section & Per-Instance Overrides:** Any Section or Section Instance can set `ConductorSlots.time_signature` via Section create/edit forms (`n → t` / `r`), the `<Section> Meter` row inside Placement/Lane Detail (`e` + `h`/`l` cycles `Inherited` and all 14 presets, `Enter` types `N/D`, `Backspace` clears to `Inherited`), or `Action::SetSectionTimeSignature` / `Action::SetInstanceConductor`.
- **Uniform vs. Variable `BarMap`:** Uniform-meter songs use a zero-allocation `O(1)` `BarMap::Uniform(meter)` path. Mixed-meter songs build `BarMap::Variable`—partitioning `[0, ∞)` into exact contiguous `BarSpan`s and starting a fresh downbeat whenever the effective meter changes (cleanly truncating any partial preceding bar at mid-bar transitions). Top Chrome (`BBB.B.S` + active meter), Arrange bar spans, live beat/bar quantization, and `--render`/`--stems`/`ctl listen --bars` all read this single `BarMap`.
- **Compound vs. Simple Beat Grouping:**
  - **Simple `/4` meters** (`2/4`, `3/4`, `4/4`, `5/4`, `6/4`, `7/4`): **4** 16th-steps per beat (quarter-note pulse).
  - **Compound `/8` meters** (`6/8`, `9/8`, `12/8`, … where `numerator >= 6` and divisible by 3): **6** 16th-steps per beat (dotted-quarter pulse: `6/8` = 2 beats of 6 steps, `9/8` = 3, `12/8` = 4).
  - **Odd & short `/8` meters** (`3/8`, `5/8`, `7/8`): **2** 16th-steps per beat (eighth-note pulse).
  - **`/2` & `/16` meters:** `2/2` = **8** steps/beat; `7/16`, `11/16` = **1** step/beat.
- **Variable-Meter Arrange Ruler & Meter-Aware Pattern Grid:** Arrange renders bars at proportional widths matching each bar's exact `length_steps`, drawing accented downbeat barlines and meter-change pills (such as `7/8`, `6/8`, `4/4`) on every bar that introduces a meter change (plus bar 1 on non-`4/4` or mixed-meter songs). Opening a node or placement in the **Pattern deck (`gp`)** resolves its active editing meter from its placement/section context (falling back to song meter) so grid barlines, beat accents, step rulers, and `{`/`}` (`PgUp`/`PgDn`) bar jumps match the exact `steps_per_bar` and `steps_per_beat`.

---

## 3. Scoped Editing: Source, `Variation`, `Placement.exceptions`, `'` *"From Here"*, Fork & Freeze

Because nodes are shared by pointer, Cadence makes edit scope explicit—showing pointer counts wherever a node appears:

| Scope | How to Invoke | What Changes |
|---|---|---|
| **Shared source** *(default)* | Edit normally inside `gp` (Pattern deck) | Updates the node everywhere—all placements, launch slots, and downstream transforms update together. |
| **`Variation`** | Press **`v`** on a Placement deck, run **Vary Node** in Palette (`:`), or `Action::VaryNode` / `SetVariationStep` | Creates a `NodeBody::Variation { base, changes }` node storing only changed or rested `StepChange`s indexed within the base node's period. Untouched steps keep tracking future edits to the base! Materialize into an independent copy anytime with **Detach Node** (`Action::DetachNode`). |
| **One-off `Placement.exceptions`** | Press **`o`** on a Placement deck (or `Action::OpenLocalScope` / `SetException`); **`Backspace`** in `e` Edit mode clears a step (`X` on Placement clears all) | Overrides single steps indexed within *this placement's own span* (`0..length_steps`), so a turnaround in bar 20 never repeats on earlier passes. |
| **Scoped *"From here"* fork** | Press **`'`** (apostrophe) in Arrange or Pattern, then make one edit | Forks the edited node (and dependent chain) and splits/retargets placements from the current bar onward—earlier bars stay untouched, all in one undoable transaction. |
| **Explicit fork** | Press **`f`** on a Pattern or Placement deck (or `Action::ForkNode`) | Duplicates the node with a fresh `Id` while keeping upstream inputs shared. |
| **Freeze** | Press **`F`** on a derived/generator/variation node (or `Action::FreezeNode`) | Evaluates the chain across `[start, start + length)` and bakes it into a literal `Notes`, `Rhythm`, or `Values` node. |
| **Extract** | Run **Extract Rhythm** or **Extract Contour** in Palette (`:`), or `Action::ExtractRhythm` / `ExtractContour` | Pulls a reusable `Rhythm` or `Values(Degrees)` node out of a literal `Notes` node. |

---

## 4. All 5 Sources, 18 Transforms & Transform Chains

Every node holds one `NodeBody`: **5 source kinds**, **`Apply`** (wrapping any of **18 composable `TransformOp`s** with optional **`bypassed`** flag), or **`Variation`**. Transforms evaluate lazily and can be chained up to 32 levels deep.

### The Chain Under a Placement or Lane (`CHAIN`)
Open a Placement or Lane detail deck (`Enter` in Arrange) to inspect its **`CHAIN`** rows (source first, with a live evaluated preview on the right half and live pointer counts when shared):

| Key on Placement / Lane Detail | What It Does |
|---|---|
| **`d`** | **Wrap a transform** onto the chain (`Action::Wrap`). On a `CHAIN` row it inserts directly above that row; anywhere else it wraps the top. Leave **Name** empty to keep it compact and inline (1 pointer). |
| **`b`** | **Bypass / unbypass** the focused transform (`Action::SetNodeBypass`) without removing it—available on every transform that preserves type and period (all except `NotesFromValues`, `TimeScale`, `Every`, `Concat`, `Stack`). |
| **`e`** then **`h`/`l`** (`H`/`L`) | Sculpt the focused transform's parameter directly with coalesced undo. |
| **`e`** then **`J`/`K`** | **Reorder** the focused transform earlier or later in its chain (`Action::ReorderChain`). |
| **`x`** | **Unwrap** that transform (`Action::Unwrap`) so its consumer reads its main input directly; unreferenced unnamed stages are collected automatically. |
| **`r`** / **`Enter`** | Edit that stage in the authoring form / open that node in the Pattern deck (`gp`). |

Over JSONL / `--ctl`, **`Action::Wrap`**, **`Action::Unwrap`**, **`Action::ReorderChain`**, and **`Action::SetNodeBypass`** operate on any `ChainSite` (`{"placement": ID}`, `{"node": ID}`, or `{"launch": {"lane": ID, "slot": N}}`):

```json
{"op": "wrap", "site": {"placement": 12}, "transform": {"op": "chance", "probability": 0.85, "seed": 1}}
{"op": "wrap", "site": {"placement": 12}, "transform": {"op": "control", "target": "Cutoff"}, "side": [11]}
{"op": "set_node_bypass", "node": 15, "bypassed": true}
{"op": "unwrap", "site": {"placement": 12}, "stage": 15}
```

### A. Source Bodies (5)

| `NodeBody` | Modal `n` | Output Type | Description |
|---|---|---|---|
| **`Notes`** | `nn` | `Notes` | Sparse polyphonic `NoteEvent` sequence with scale degrees or fixed MIDI notes, fractional sub-step offsets (`0.0..1.0`), pass conditions, probability, retriggers, and chords (up to 6 tones). |
| **`Rhythm`** | `nr` | `Rhythm` | Boolean trigger grid (`1..=64` steps). |
| **`Values`** | `nd` / `nv` | `Values(Degrees)` / `Values(Normalized)` | Sparse breakpoint curve in scale degrees (`Hold`) or normalized `0..1` (`Hold` or `Ramp`). |
| **`SeededValues`** | `ng` / `ns` | `Values(Degrees)` / `Values(Normalized)` | Deterministic hash-based value sequence over `period` steps between `min` and `max`. |
| **`Euclidean`** | `ne` | `Rhythm` | Bjorklund Euclidean rhythm `E(pulses, steps, rotation)`. |

### B. All 18 `TransformOp`s (`Apply`)

| Transform | JSON `op` | Inputs (Main + Side) | Parameters | Bypassable | Description |
|---|---|---|---|---|---|
| **Follow** | `follow` | `Notes` + `Values(Degrees)` | — | Yes | Shifts degree-pitched notes by an explicit degree curve (replaces inherited conductor harmony). |
| **Mask** | `mask` | `Notes` + `Rhythm` or `Notes` | — | Yes | Gates notes so they sound only where the side input triggers. |
| **Transpose** | `transpose` | `Notes` | `semitones` (`-48..=48`) | Yes | Chromatically transposes degree notes (fixed MIDI notes pass unchanged). |
| **Velocity** | `velocity` | `Notes` | `scale` (`0.0..=2.0`) | Yes | Multiplies note velocity inside the chain so every placement sharing the chain inherits the balance. |
| **Shape** | `shape` | `Notes` + 1–2 `Values(Normalized)` | — | Yes | Shapes note velocity (and optional gate length) from normalized value curves. |
| **Control** | `control` | `Notes` + `Values(Normalized)` | `target` (control name) | Yes | Locks a named Rack/module/pin parameter per note at note onset (4-tier deterministic resolution; up to 16 controls per chain; unresolved/ambiguous names warn in UI and `--check`). |
| **Notes from values** | `notes_from_values` | `Values(Degrees)` + `Rhythm`/`Notes` | `degree_offset`, `velocity`, `gate` | No | Combines a degree curve and trigger stream into `Notes`. |
| **Time scale** | `time_scale` | Any | `num`, `den` | No | Rational time-scaling (`num > den` speeds up into triplets/subdivisions; `num < den` stretches). |
| **Swing** | `swing` | `Notes` | `amount` (`0.0..=0.45`) | Yes | Delays odd 16th steps cleanly (replaces inherited conductor/voice feel). |
| **Ratchet** | `ratchet` | `Notes` | `count` (`1..=8`) | Yes | Subdivides each active hit into `count` evenly spaced sub-step retriggers. |
| **Shift** | `shift` | Any | `steps` (`-64..=64`) | Yes | Rotates any node in time by signed 16th-steps. |
| **Reverse** | `reverse` | Any | — | Yes | Mirrors any node backwards over its period. |
| **Chance** | `chance` | `Notes` or `Rhythm` | `probability` (`0..1`), `seed` | Yes | Deterministic per-hit probability gate using a pure position hash. |
| **Every** | `every` | Any + same-type alt | `interval` (`1..=16`) | No | Plays main input normally and switches to alternative every `interval`-th cycle. |
| **Arp** | `arp` | `Notes` | `mode` (`up`/`down`/`up_down`/`random`), `rate` (`1..=4`) | Yes | Arpeggiates held chord tones at `rate` sub-step notes per step. |
| **Range fold** | `range_fold` | `Notes` | `low_midi`, `high_midi` | Yes | Octave-folds out-of-range degree notes into `[low_midi, high_midi]`. |
| **Concat** | `concat` | Any + up to 15 same-type | — | No | Sequences nodes end-to-end into a longer linked form. |
| **Stack** | `stack` | `Notes`/`Rhythm` + up to 15 same-type | — | No | Layers nodes simultaneously, merging sub-step events in exact time order. |

### Degrees vs. Fixed MIDI Notes & Native Sub-Step `NoteEvent`s

Every `NoteEvent` in a `Notes` node carries rich per-event articulation directly—no separate notation dialect or node type required:

- **Pitch (`Degree { degree, accidental }` or `Midi(u8)`):** Scale degrees follow song/section key, conductor harmony, and voice/chain transpose. Fixed MIDI notes (e.g., `=C2` or piano entry on a drum kit) stay locked to their pad regardless of key or harmony changes.
- **Fractional sub-step `offset` (`0.0..1.0`):** Multiple events can occupy the same 16th slot at exact fractional offsets—powering triplets (e.g., `0.0`, `0.333`, `0.667` in *Glass Cathedral*'s `Cathedral Bells`), 32nd-note grace flourishes (`0.0`, `0.5` in *Afterglow*'s `Bell Shimmer`), and drum flams.
- **Pass `condition` (`StepCondition { turn, every }`):** Controls which pattern cycles an event plays on (e.g., `2:2` plays every second pass, `4:4` plays only on turnaround bar 4).
- **Deterministic `probability` (`0.0..=1.0`):** Pure position-hashed hit chance using the same deterministic hash as `Chance`.
- **`retrigger` (`1..=8`):** Evenly spaced sub-step repeats inside the event's span (e.g., 32nd-note double taps `retrigger: 2` or snare rolls).
- **Polyphonic `chord`:** Up to 6 simultaneous tones per event (1 primary pitch + up to 5 stacked chord tones).

---

## 5. Editing Nodes & Value Curves (`gp` / `Ctrl+p`)

Open any node in the **Pattern deck (`gp` / `Ctrl+p`)**. In **`NORMAL`** mode, **`hjkl` strictly navigates**; press **`e`** to enter **`EDIT`** mode for home-row sculpting (`Esc` returns to `NORMAL`), or **`i`** on editable `Notes` for **`Step Insert`**.

![Afterglow Bell Shimmer Pattern Deck showing native sub-step hits, offset grid, and live voice readout](../screenshots/08-pattern-substeps.png)

### 2D Polyphonic `Notes` & `Rhythm` Controls
- **Navigate (`NORMAL` — never mutates):**
  - **`h`/`l`** step · **`{`/`}`** (or `PgUp`/`PgDn`) jump 1 meter-aware bar (`steps_per_bar`, e.g., `16` in `4/4`, `14` in `7/8`, `12` in `6/8` or `3/4`) · **`0`/`$`/`G`** first/last step · **`w`/`b`** jump active notes/hits · **`=`/`-`** quick zoom.
  - **`j`/`k`** select stacked chord voices and sub-step hits vertically (sorted from lowest pitch `0` to highest `N-1`; status/header readout shows voice index, pitch, length, velocity, `+{offset}s`, probability, and retrigger, while multi-hit steps display a `×N` badge).
- **Sculpting inside `EDIT` mode (`e` … `Esc`, also works inside `Variation` or Placement-local `o` scope):**
  - **`j`/`k`** nudge pitch `±1` degree (or `±1` semitone on fixed MIDI notes) · **`J`/`K`** `±1` octave · **`[`/`]`** (and **`#`**) flat/sharp accidental.
  - **`h`/`l`** gate length `±0.25` steps (**`H`/`L`** `±1.0`, range `0.05..64.0`).
  - **`,`/`.`** velocity `±5%` (**`<`/`>`** `±15%`).
  - **`p`/`P`** probability `±10%` · **`t`/`T`** retrigger count `±1` (`1..=8`) · **`c`/`C`** cycle `StepCondition`.
  - **`o`** stack chord voice (up to 6 simultaneous tones) · **`m`** toggle step rest/active (preserving pitch/chord) · **`x`** delete focused voice · **`X`** clear step · **`Backspace`** (in Placement-local or `Variation` scope) re-inherit step from base/source.
  - **`w`/`b`** jump active note · **`{`/`}`** jump 1 meter-aware bar · **`i`** switch straight into `Step Insert`.
- **Interactive Sub-Step Editing inside `EDIT` mode (`e` … `Esc`):**
  - **`O`** *(horizontal companion to `o`)* — add a new independent sub-step hit at the midpoint of the largest open offset gap in `[0.0, 1.0)` (for example `+0.50` on a single downbeat hit; up to **8** independent sub-step events per step) and focus it immediately.
  - **`s`** — cycle even subdivisions across the current step: **`1 → 2 → 3 → 4 → 1`** (`0`; `0, 1/2`; `0, 1/3, 2/3`; `0, 1/4, 1/2, 3/4`), preserving pitch, chord tones, velocity, condition, and probability.
  - **`(` / `)`** — snap the focused event's offset backward/forward across the musical grid: **`0`, `1/4`, `1/3`, `1/2`, `2/3`, `3/4`**.
  - **`n` / `N`** — fine micro-timing nudge **`+0.05` / `-0.05`** steps (`0.00..=0.95`), coalescing key-repeats into a single `u` undo entry.
  - **`v` / `V`** — cycle focused voice/sub-step hit forward/backward on the current step *without leaving `Mode::Edit`*, highlighting the single focused sub-step pill on the piano roll.
  - **Action Palette (`:`) → `"Set Note Sub-Step Offset"`** — enter any exact decimal (`0.00..=0.99`) or musical fraction (e.g., `5/8`, `1/3`, `2/3`, `3/4`) via `ValueInput`.
- **Editing `Rhythm`:** **`Enter`** or **`x`** toggles the hit in `NORMAL`, or press **`e`** (`h`/`l` step, `j`/`k`/`Enter` toggle).
- **Piano Step Entry (`Step Insert` via `i` on `Notes`; `Esc` → `NORMAL`):**
  - **`1–8`** enters scale degrees; **`z s x d c v g b h n j m ,`** plays and writes chromatic notes (`Shift` accents to `1.0` velocity); **`<`/`>`** shifts octave; **`.`** writes a rest; `Left`/`Right` steps cursor. Sibling chord voices are preserved cleanly when overwriting one voice.
- **Derive, Edit, Inspect & Clipboard:**
  - **`n`** opens the Create menu (`nn`, `nr`, `nd`, `nv`, `ng`, `ns`, `ne`, `na`, `np`, `ni`, `nl`, `no`, `nt`, …), **`d`** wraps a transform onto the current node, **`r`** edits metadata/length/parameters in place, **`A`** auditions, **`f`** forks, **`F`** freezes derived/generator/variation nodes to literal, **`I`** inspects dependencies and pointer counts, **`;`** repeats the last single-step edit, and **`[N]y` / `p` / `P`** yanks and pastes across `Notes`, `Rhythm`, and `Values`.
  - On derived/generator nodes: **`H`/`L`** cycles horizontal `SOURCES:` chips (**`Enter`** / **`gs`** opens the selected source), and **`e`** + **`h`/`l`** (`H`/`L`) nudges the transform's primary parameter directly (`Chance 85%`, `Swing 18%`, `Time scale ×3`, `Velocity 54%`, `Arp ×2`, `Euclidean 5/16`).
  - Pickers order related nodes first: current node, nodes derived from it, its upstream sources, then the rest.

### Value Curve Editor (`Degrees` & `Normalized`)
- **Navigate (`NORMAL`):** **`[count]h`/`l`** steps across time offsets · **`{`/`}`** (or `PgUp`/`PgDn`) jumps 1 meter-aware bar · **`w`/`b`** jumps between authored breakpoints · **`0`/`$`/`G`** first/last step · **`Enter`** opens unified instant-validated **Value Entry** (`0.5` or `50%` for Normalized; signed integers for Degrees) · **`x`** deletes breakpoint · **`&`** / **`gl`** inspects or jumps to downstream Modulation, Control, or Harmony consumers.
- **Sculpt inside `EDIT` mode (`e` … `Esc`):** **`j`/`k`** (or `,`/`.`) nudges value fine (`±0.01` / `±1` deg) · **`J`/`K`** (or `<`/`>`) coarse (`±0.10` / `±7` deg) · **`h`/`l`** slides breakpoint in time `±1` step (**`H`/`L`** `±4` steps) · **`m`** toggles `Hold ↔ Ramp` · **`x`** deletes breakpoint · **`Enter`** exact `ValueInput`.
- **Direct edit from scripts or `--ctl`:** `{"op": "set_value", "node": ID, "step": 0_BASED_STEP, "value": FLOAT_OR_NULL}` or `{"op": "set_value_mode", "node": ID, "mode": "hold" | "ramp"}`.

---

> **Next:** Build custom modular voices, patch bipolar cables with `z-1` feedback, slice waveforms, layer 32-zone kits, and explore the MIT preset/asset library in [Chapter 3 · Modular Rack Instruments, Patchbay, Zones & Assets](03-instruments-and-assets.md).
