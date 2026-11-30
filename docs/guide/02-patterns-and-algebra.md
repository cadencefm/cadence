# Chapter 2 · Patterns, Algebra & Mini-Notation

> Previous: [Quick Tour](01-quick-tour.md) · **Chapter 2** · Next: [Modular Rack Instruments & Assets](03-instruments-and-assets.md)

Cadence never forces you to bake musical ideas into disconnected clips. This chapter explains the four core song entities, how shared vs. scoped edits work, all **22 `PatternKind` operations**, the value curve editor, and the complete inline **Mini-Notation** language.

---

## 1. The Four Musical Entities

| Entity | Role | Key Properties |
|---|---|---|
| **Pattern** | Reusable musical definition—independent of sound or song position. | One of 22 `PatternKind`s (literal notes, rhythms, value curves, inline `Mini`, Euclidean rhythms, or retained derivations). |
| **Part** | Joins one **Pattern** to one **Instrument**. | `transpose` (semitones), `velocity_scale`, and per-note **Parameter Links / P-locks** (`a` on the Part deck or `Action::AddPartParamLink`). |
| **Placement** | Schedules one **Part** onto a **Lane** for a bar span. | `start_step`, `length_steps`, **Phase** (`Song` or `Restart`), `offset_steps`, and optional step-level **local exceptions**. |
| **Lane** | Arrangement track & performance channel. | Holds non-overlapping **Placements** plus a **launchpad part list** (`a` in Bank `gb` or `Action::AddLanePart`) for live overrides. |

### Phase Modes: `Song` vs. `Restart`
- **`Song` (default):** Evaluates the pattern against the global song clock (`song_step + offset_steps`). A 5-step motif or 64-step harmony stays phase-aligned across breaks, muting, and separate placements.
- **`Restart`:** Resets pattern time to `0 + offset_steps` at the placement's start step—ideal for drum fills, intro phrases, or turnarounds that must begin from step 1 wherever you place them.

---

## 2. Shared Edits, Local Exceptions, `'` *"From Here"*, Fork & Freeze

Because patterns are shared by reference, Cadence gives you five explicit ways to decide **who hears an edit**:

| Scope | How to Invoke | What Changes |
|---|---|---|
| **Shared definition** *(default)* | Edit normally inside `gp` (Pattern deck) | Updates the pattern everywhere—all placements and downstream derivations update together. |
| **Placement-local exception** | Press **`o`** on a Placement deck (or `Action::OpenLocalScope`); clear a step with **`Backspace`** in `e` Edit mode | Overrides individual steps for *this placement only* while staying linked to upstream sources on every other step. |
| **Scoped *"From here"* fork** | Press **`'`** (apostrophe) in Arrange or Pattern, then make one pattern edit | Forks the edited pattern (plus any dependent derived patterns & parts) and splits/retargets placements from the current bar onward—earlier bars stay untouched, all in one undoable transaction. |
| **Explicit fork** | Press **`f`** on a Pattern or Placement deck (or `Action::Fork`) | Creates a new independent copy of the pattern. Derived forks *keep their upstream source links* so shared harmonic edits still reach them. |
| **Freeze** | Press **`F`** on a Derived/Mini/Generator pattern (or `Action::Freeze`) | Evaluates any derived, Euclidean, seeded, or `Mini` pattern across `[start, start + length)` and bakes the result into a literal `Notes`, `Rhythm`, or `Values` pattern. |

---

## 3. All 22 `PatternKind` Operations

Cadence provides **6 source kinds** and **16 retained derivation operators** (`6 + 16 = 22`). Every derivation is evaluated lazily from its inputs and can be chained up to 32 levels deep.

Press **`r`** on any derived pattern to redefine it in place: it keeps its identity, so every part and derivation that uses it follows. A new derivation does not need a name—leave the Derive form's **Name** empty and it is named after the source of its chain and what it does, such as `Hats motif chance`.

### The chain under a part

A part plays one pattern, and that pattern may be a stack of transforms on a source. The Part deck lists that stack under **`CHAIN`**, below the part's own settings and source first, each row showing the transform and its settings. A row read by more than one thing says how many (`2 readers`).

| Key on the Part deck | What it does |
|---|---|
| **`d`** | **Add a transform.** The form asks only for the operation and its settings. On a `CHAIN` row the transform goes directly above that row; anywhere else it goes on top, so the part plays it. Nothing has to be named or rebound. |
| **`x`** on a `CHAIN` row | **Remove that transform.** Whatever read it reads its input instead. The transform is deleted unless something else still reads it. |
| **`e`** then **`h`/`l`** (`H`/`L`) on a `CHAIN` row | Move that transform's main parameter, as on the Pattern deck. |
| **`r`** on a `CHAIN` row | Edit that transform in the Derive form. |
| **`Enter`** on a `CHAIN` row | Open that pattern in the Pattern deck. |

Over JSONL / `--ctl`, **`Action::Wrap`** adds a transform at a `ChainSite` (`{"part": ID}` or `{"pattern": ID}`) and **`Action::Unwrap`** removes it:

```json
{"op": "wrap", "site": {"part": 12}, "kind": {"type": "chance", "source": 8, "probability": 0.85, "seed": 1}}
{"op": "unwrap", "site": {"part": 12}}
```

Adding below the top row changes a shared pattern, so every part that plays that pattern hears it. A transform that changes the type of its input, such as `NotesFromValues`, cannot be removed this way.

### A. Source Patterns (6)

| `PatternKind` | Modal `n` | Description |
|---|---|---|
| **`Notes`** | `nn` | Literal step/chord sequence (degrees, note names like `C4`, fixed notes like `=C2`, chords `0,2,4` up to 6 tones, `.` rests). |
| **`Rhythm`** | `nr` | Boolean trigger grid (`x`/`X`/`1`/`+` on, `.`/`~`/`-`/`0` off). |
| **`Values`** *(Degrees / Normalized)* | `nd` / `nv` | Sparse breakpoint curve in `Degrees` or `Normalized` (`0..1`) with `Hold` or `Ramp` interpolation. |
| **`SeededValues`** *(Degrees / Normalized)* | `ng` / `ns` | Deterministic hash-based value sequence reproducible across runs and platforms. |
| **`Mini`** | `nm` | Strudel/Tidal-inspired inline mini-notation with fractional sub-step timing. |
| **`Euclidean`** | `ne` | Bjorklund Euclidean rhythm `E(pulses, steps, rotation)`. |

**Degrees and fixed notes.** A note is either a scale degree or a fixed note.

- A **degree** follows the song: change the key, follow a harmony, transpose a part, and it moves. Numbers are degrees (`0` is the tonic), and so is a note name written for a pitched instrument: `D4` in D minor is stored as the first degree.
- A **fixed note** stays on its key whatever happens around it. That is what a drum pattern wants: the kick stays on the kick pad when the song changes key. Note names and piano keys write fixed notes when you are writing for a **kit**, and `=C2` writes one anywhere.
- The Pattern deck shows a fixed note the way it is typed, `=C2`. In `e` Edit mode, **`j`/`k`** moves a fixed note by a semitone (**`J`/`K`** by an octave) where it moves a degree note by a scale degree, and **`[`/`]`** move it by a semitone.
- `AddDegrees`, `Transpose` and `RangeFold` pass fixed notes through unchanged, so a transform over a mixed pattern re-pitches only its degree notes.

**Harmony and feel for the whole song.** Two things can be set once on the song instead of being wired into every part:

| Song setting | Set with | What every lane gets |
|---|---|---|
| **Harmony** | **`gP`** → *Harmony* · `Action::SetSongHarmony` | Degree notes move with the curve at the bar they sound in. Fixed notes do not. |
| **Feel** | **`gP`** → *Feel* · `Action::SetSongFeel` | Swing on the song's 16th grid, after everything else in the chain. |

**A section can set its own.** Edit a section (`r` on its band in Arrange, or `Action::SetSectionKey` / `Action::SetSectionHarmony`) to put everything that sounds inside a section in its own key (e.g., `F4 major`) or give it a harmony of its own, read from the section's first bar so that it plays the same wherever the section sits. Clearing either returns to the song's setting. A section is defined once, so when the Chorus is placed three times all three share its key and harmony, and changing the section changes all three. Arrange writes what a section sets on its band, and the chrome line shows the key at the playhead.

**What you play is what plays back.** A note recorded while the song is playing is stored so that it sounds as you played it at that point: in the key there, under the harmony there, through the part's transpose. Play an A in the chorus and an A plays back in the chorus. The same note then moves with the harmony elsewhere, which is the point of writing in degrees.

A lane whose chain follows a harmony of its own (`AddDegrees`) keeps that one and does not also take the song's, and a lane with its own `Swing` keeps its own. The chrome line shows what the song sets (`follows Harmony · swing 18%`), the Part deck lists what each part takes under **`FROM THE SONG`** (**`r`** there opens Song Properties on that row), and the Composition Graph draws the song harmony as dashed cables into the parts that follow it.

### B. Harmony & Pitch Derivations (5)

| `PatternKind` | JSON `type` | Description |
|---|---|---|
| **`AddDegrees`** | `add_degrees` | Shifts a note pattern's scale degrees by a `Degrees` value pattern on its own independent clock. |
| **`Mask`** | `mask` | Gates a note pattern so notes only sound where `Rhythm` triggers. |
| **`Transpose`** | `transpose` | Chromatically transposes any note pattern by signed semitones. |
| **`NotesFromValues`** | `notes_from_values` | Combines a `Degrees` curve and a `Rhythm` trigger stream into a derived note pattern. |
| **`RangeFold`** | `range_fold` | Octave-folds out-of-range notes cleanly into `[low_midi, high_midi]` (keeps basslines or leads in their sweet spot). |

### C. Time, Groove & Articulation Derivations (6)

| `PatternKind` | JSON `type` | Description |
|---|---|---|
| **`TimeScale`** | `time_scale` | Rational time-scaling (`num > den` speeds up into triplets/subdivisions; `num < den` stretches). |
| **`Swing`** | `swing` | Sub-step 16th-note swing (`0.0..=0.45`, e.g. `20%`), delaying odd 16th steps cleanly. |
| **`Ratchet`** | `ratchet` | Subdivides every active hit into `count` (`1..=8`) evenly spaced sub-step retriggers. |
| **`Shift`** | `shift` | Rotates/shifts any pattern in time by signed 16th-steps. |
| **`Reverse`** | `reverse` | Mirrors any pattern backwards over its natural period. |
| **`Arp`** | `arp` | Arpeggiates held chord tones (`up`/`down`/`up_down`/`random`) at `rate` (`1..=4`) sub-step notes per step. |

### D. Probability, Form & Dynamics Derivations (5)

| `PatternKind` | JSON `type` | Description |
|---|---|---|
| **`Chance`** | `chance` | Deterministic per-hit probability gate (`0..1`) using a pure seeded hash. |
| **`Every`** | `every` | Plays `base` normally and switches to `alt` every `interval`-th cycle (bar/phrase turnarounds). |
| **`Concat`** | `concat` | Sequences multiple patterns end-to-end as a longer linked form. |
| **`Stack`** | `stack` | Layers multiple patterns simultaneously, merging sub-step events in exact time order. |
| **`Shape`** | `shape` | Shapes a note pattern's velocity (and optionally gate length) from normalized `Values` curves. |

---

## 4. Editing Patterns & Value Curves (`gp` / `Ctrl+p`)

Open any pattern in the **Pattern deck (`gp` / `Ctrl+p`)**. Pattern editing follows Cadence's 4-tier keyboard grammar: **`hjkl` strictly navigates**, **`Alt+hjkl` and `,`/`.` sculpt directly in place**, and **`i` opens `Step Insert`** for piano-keyboard entry on editable `Notes` patterns.

### 2D Polyphonic Notes & Rhythm Controls
- **Navigate (never mutates notes):**
  - **`h`/`l`** step · **`H`/`L`** (or `PgUp`/`PgDn`) jump 16 steps (1 bar) · **`0`/`$`/`G`** first/last step · **`w`/`b`** jump active notes/hits · **`=`/`-`** quick zoom.
  - **`j`/`k`** select stacked chord voices vertically (sorted visually from lowest pitch `0` to highest `N-1`; the status bar shows `Voice 2/4 · A♭4 · len 1.50 · vel 88%`).
- **Direct Sculpting on `Notes` (or Placement-local scope via `o`):**
  - **`Alt+j`/`k`** nudge pitch `±1` degree (**`Alt+J`/`K`** `±1` octave) · **`[`/`]`** (and **`#`**) flat/sharp accidental.
  - **`Alt+h`/`l`** gate length `±0.25` steps (**`Alt+H`/`L`** `±1.0`, range `0.05..64.0`).
  - **`,`/`.`** velocity `±5%` (**`<`/`>`** `±15%`).
  - **`c`/`C`** cycle `StepCondition` · **`o`** stack chord voice (up to 6 simultaneous voices) · **`m`** toggle step rest/active (preserving pitch/chord) · **`x`** delete focused voice · **`X`** clear step · **`Backspace`** (in Placement scope) re-inherit step from definition.
- **Direct Editing on `Rhythm`:** **`Enter`** or **`x`** toggles the hit directly under the cursor.
- **Piano Step Entry (`Step Insert` via `i` on `Notes`; `Esc` → `Normal`):**
  - **`1–8`** enters scale degrees; **`z s x d c v g b h n j m ,`** plays and writes chromatic notes (`Shift` accents to `1.0` velocity); **`<`/`>`** shifts octave; **`.`** writes a rest; `Left`/`Right` steps cursor.
  - When overwriting a voice inside an existing chord stack, **`Step Insert` preserves all sibling chord voices** cleanly!
- **Derive / Edit / Inspect:** **`n`** opens the create menu, **`d`** opens the Derive form targeting the current pattern, **`r`** edits the current pattern definition/length/rename in-place (works on `Notes`, `Mini`, `Euclidean`, `SeededValues`, and all derived patterns), **`A`** toggles pattern audition, **`f`** forks, **`F`** freezes derived/generator patterns to literal, **`;`** repeats the last single-step edit, and on derived patterns **`j`/`k`** highlights upstream source chips right in the `SOURCES:` bar while **`Enter`** / **`gs`** opens the selected source directly.
- **Adjust a derivation in place:** On a derived or Euclidean pattern, **`,`/`.`** (fine) and **`<`/`>`** (coarse) move its main parameter directly: swing amount, chance probability, time-scale factor, ratchet count, transpose, shift, `Every` interval, arp rate, degree offset, or Euclidean pulses. Held repeats join one undo entry, and the value stops at its bound. The pattern header and every source chip show the current value (`Chance 30%`, `Time scale ×3`, `Swing 18%`), as do the Bank's Material list and the pattern pickers.
- **Finding what is connected:** The Bank's Material list marks a pattern **`unused`** when no pattern, part, modulation, filter groove or cycle boundary points at it. When you rebind a part's pattern (**`r`** on the Part deck) or replace a placement's pattern, the picker lists the current pattern first, then every pattern derived from it (`· from NAME`), then the patterns it is made of (`· source`), then the rest.
- **Clipboard (`[N]y`, `p`, `P`):** Press `y` to yank the step under the cursor—or type a count like `4y` to yank a 4-step span—then `p` to paste after/at cursor or `P` to paste before. Works seamlessly across `Notes`, `Rhythm`, and `Values` patterns.

### Value Curve Editor (`Degrees` & `Normalized`)
- **Navigate:** **`[count]h`/`l`** steps across time offsets · **`H`/`L`** jumps 1 bar · **`w`/`b`** jumps between authored breakpoints · **`0`/`$`/`G`** first/last step.
- **Direct Sculpting:** **`Alt+j`/`k`** and **`,`/`.`** nudge value fine (`±0.01` / `±1` deg) · **`Alt+J`/`K`** and **`<`/`>`** coarse (`±0.10` / `±7` deg) · **`Alt+h`/`l`** slide breakpoint in time `±1` step (**`Alt+H`/`L`** `±4` steps) · **`Enter`** opens unified instant-validated **Value Entry** (`0.5` or `50%` for Normalized; signed integers for Degrees) · **`m`** toggles `Hold ↔ Ramp` · **`x`** deletes breakpoint · **`e`** inspects or jumps to downstream Modulation/Link consumers.
- **Direct edit from scripts or `--ctl`:** `Action::Edit` with `{"op": "set_value", "pattern": ID, "step": 0_BASED_STEP, "value": FLOAT_OR_NULL}` or `Action::SetValueMode` (`"mode": "hold" | "ramp"`).

---

## 5. Dedicated Mini-Notation Editor & Syntax Reference

Cadence includes a pure, deterministic Strudel/Tidal-inspired mini-notation engine with true fractional sub-step timing—every triplet, quintuplet, Euclidean hit, and ratchet renders directly onto the Pattern roll and audio engine with zero rounding loss.

![Afterglow Bell Mini pattern showing inline Mini-Notation code bar and fractional sub-step piano roll](../screenshots/08-pattern-mini.png)

### Dedicated Instant-Validated Mini-Notation Editor (`Enter` on `Mini`)
- **Open editor:** Select any `Mini` pattern in `gp` and press **`Enter`** (or run **Edit Mini-Notation** from the `:` / `Ctrl+Shift+p` Action Palette) to launch the dedicated **`MINI EDITOR`** modal.
- **As-you-type feedback:** Parses on every keystroke via `cadence_core::mini::parse_mini`, showing a real-time green valid status with **Cycle 1 event count and resolved note preview** (e.g., `C5 E♭5 F5 G5 …`), or highlighting exact syntax errors before you commit.
- **Controls:** Type code directly · **`Ctrl+u`** clear · **`Enter`** commits when valid (single undo entry) · **`Esc`** cancels cleanly.
- **Create or script by name:** Press **`n` → `m`** to create via modal form, **`r`** on `gp` to edit name/step length in-place, or send `Action::CreatePattern` with `"kind": {"type": "mini", "steps": 16, "code": "c4 [e4 g4] ~ <a4 b4>"}` via `--script` / `cadence ctl action`.

### Complete Syntax Reference

| Syntax | Meaning | Example |
|---|---|---|
| `c4`, `eb3`, `f#5`, `bb2` | Absolute MIDI note names (`s` or `#` sharp, `b` flat; octave defaults to `4`) | `c4 eb4 g4 bb4` |
| `1`, `3`, `-2`, `5#`, `3b`, `0` | Scale degrees relative to project key (`1` = tonic, `0` = leading tone below tonic) | `1 3 5 7b` |
| `~` or `.` | Rest (empty slot) | `c4 ~ e4 .` |
| `[a b c]` | Recursive subdivision (fits items evenly inside one slot) | `[c4 [e4 g4]]` |
| `[c4,e4,g4]` or `c4,e4,g4` | Simultaneous chord (up to 6 notes: 1 main + 5 chord tones) | `[c4,eb4,g4]!` |
| `<a b c>` | Cycle alternation (advances one choice per pattern cycle) | `<c4 f4 g4 eb4>` |
| `*N` | Repeat `N` times (`1..=16`) within the item's span | `eb5*2` · `c4*4` |
| `/N` | Slow down (`1..=16`): item plays once every `N` cycles | `[c5 g5]/2` |
| `@N` | Weight / elongate (`0.125..=32.0`) relative to sibling slots | `c4@3 eb4@1` |
| `(k,n)` / `(k,n,r)` | Euclidean distribution (`0 <= k <= n <= 64`, optional rotation `r`) | `c2(5,16)` · `f#2(7,16,2)` |
| `?` / `?p` | Deterministic probability (`?` = 50%, `?0.7` = 70% hit chance) | `g5?0.6` |
| `!` | Accent (`velocity = 0.98` vs. default `0.80`) | `c#3!` |

Modifiers chain cleanly in any order—for instance, `c4(3,8)*2?0.8!` distributes 3 pulses across 8 slots, doubles each pulse into a two-hit ratchet, gates each hit at 80% deterministic probability, and accents every surviving hit.

### Real Recipes from the Showcase Projects

- **Afterglow (`Bell Mini`, 16 steps)** — syncopated sub-step grace notes and a 32nd-note double tap (`eb5*2`):
  ```text
  ~ c5 ~ [eb5 f5] ~ ~ [g5 f5] eb5 ~ c5 ~ [bb4 c5] eb5*2 ~ [f5 g5] ~
  ```
- **Iron Circuit (`808 Conga Mini`, 16 steps)** — triggering `TR-808` multi-zone Rack pads (`B2`=Low Conga, `C3`=Mid Conga, `C#3`=High Conga accented `!`, `D3`=Claves, `F2`=Rimshot):
  ```text
  ~ ~ b2 ~ ~ c3 ~ f2 c#3! ~ ~ b2 ~ d3 ~ c3
  ```
- **Iron Circuit (`808 Drop Perc`, 16 steps)** — denser electro percussion with cowbell (`g#2`) and maracas (`d#3`):
  ```text
  b2 ~ g#2 d3 ~ c3 g#2 ~ c#3! d3 b2 ~ d3 g#2 c3 ~
  ```
- **Glass Cathedral (`Cathedral Bells`, 16 steps)** — cascading sub-step triplets (`[c5 e5 g5]`) and pairs over a gentle ambient clock:
  ```text
  d5 ~ [a5 c6] ~ ~ f5 [e5 d5] ~ a4 ~ [c5 e5 g5] ~ ~ [f5 a5] ~ ~
  ```

---

> **Next:** Build custom modular voices, patch bipolar cables with `z-1` feedback, layer 32-zone kits, and explore the MIT preset/asset library in [Chapter 3 · Modular Rack Instruments, Patchbay, Zones & Assets](03-instruments-and-assets.md).
