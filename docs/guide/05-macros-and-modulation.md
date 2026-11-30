# Chapter 5 · Project Macros, Unified Addressing & Live Values

> Previous: [Mixing, FX & Signal Graph](04-mixing-fx-and-routing.md) · **Chapter 5** · Next: [Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md)

In Cadence, **whatever can be set can be driven**. Sound parameters and musical score parameters share **one unified `ParamAddress` space** across Project Macros (`M1–M8`), Global Modulations, pinned `Section.values` / `SectionInstance.values`, MIDI Learn, and ephemeral **Live Values**—complemented by per-note **`TransformOp::Control`** locks inside node chains.

---

## 1. One Address Space (`ParamAddress`)

Every continuous or automatable parameter in Cadence has one canonical `ParamAddress`:

| Address (`kind`) | Class | Reaches |
|---|---|---|
| `rack`, `zone`, `module`, `cable` | **Sound** | Any Rack bus control, Zone parameter, Module parameter, or Patchbay Cable attenuverter. Heard at once through the sound-only path. |
| `channel`, `send`, `effect` | **Sound** | Any Mixer channel `gain`/`pan`, post-fader `Send` amount, or studio `Effect` parameter. |
| `node` (`node`, `param`) | **Score** | Transform parameters: `transpose`, `velocity`, `swing_amount`, `ratchet_count`, `shift_steps`, `chance_prob`, `arp_rate`, `range_low`, `range_high`, `degree_offset`, `notes_vel`, `notes_gate`. |
| `lane` (`lane`, `slot`) | **Score** | A lane's `VoiceSlots` (`transpose`, `dynamics`, `feel`). |
| `song` (`slot`) · `section` (`section`, `slot`) | **Score** | Conductor `tempo` and `feel` on the Song or a Section. *(Key, harmony, and time signature are set by edits, not driven.)* |
| `macro` (`index`) | **Macro** | Project Macro `M1–M8` (`index`: `0..=7`). A macro bound to Sound targets is heard at once; a macro bound to Score targets lands on the edit boundary. |

*Structural* node properties (`TimeScale` ratio, `Every` interval, `Euclidean` steps, `Concat`/`Stack` inputs) are edit-only so every node's static period and type remain invariant.

### Exact Evaluation Precedence

Both the real-time compiler and every GPU visualizer evaluate any `ParamAddress` in this exact deterministic order (highest wins):

1. **Live Value** — ephemeral performance ride heard immediately without editing the song.
2. **Direct `Modulation`** — a normalized `Values` or `SeededValues` node running on the song clock.
3. **Section / Instance Value** — a pinned value in `SectionInstance.values` (beats `Section.values`) resolved by conductor time (e.g., *"Arp rate ×2 in the second Build"*).
4. **Project Macro Fan-Out** (`M1` → `M8` ascending) — automated macros and static macros fanned across their target `min..max` ranges.
5. **Written Constant** — the parameter's authored base value.

> **Multiplicative `Channel` Gain Rule:** Direct modulation on `{"kind": "channel", "channel": ..., "param": "gain"}` multiplies (`0.0..=1.0`) with the channel fader and any active sidechain `Duck`—never replacing your mixer fader—so mixing trim rides and automation work together cleanly.

---

## 2. Project Macros (`gk` / `Ctrl+k`, `M1–M8`)

Press **`gk`** (or **`Ctrl+k`**) to open the **Project Macros Deck**. Each project provides **8 assignable macros (`M1` through `M8`)** in a single horizontal strip above a scrollable Bindings table, and each macro fans out to up to **16 simultaneous targets** across any Sound or Score `ParamAddress` (Rack, Zone, Module, Cable, Channel, Send, Effect, Node, Lane, Song, or Section).

Each target mapping defines its own **`min`** and **`max`** normalized range (`0.0..=1.0` or `0%..=100%`)—displayed inside `gk` in each target's **native units** (Hz, dB, ms, %, pan, st, BPM). Setting **`min > max`** (or pressing **`v`** on a binding row) creates an **inverted sweep** (for instance, opening a synth cutoff while pulling a reverb send dry on the same macro turn!).

![Iron Circuit Project Macros deck showing M1–M8 racks with native units and active sweep indicators](../screenshots/07-macros-deck.png)

### Macros Deck Controls (`gk` / `Ctrl+k`)

| Focus & Keys | Action |
|---|---|
| `h`/`l` · `1–8` · `0`/`$`/`G` | Select Macro slot `M1`–`M8` across the horizontal dial strip |
| `j`/`k` | Move vertically between the **Dial** header and scrollable **Binding rows** (never mutates values in `NORMAL`) |
| **`e`** … **`Esc`** (`EDIT` on **Dial**) | **`h`/`l`** fine (`±2%`) · **`H`/`L`** coarse (`±10%`) · **`Backspace`** resets to `0%` (or releases a **live value** back to its curve) · **`Enter`** exact `ValueInput` |
| **`e`** … **`Esc`** (`EDIT` on **Binding**) | **`h`/`l`** adjusts **`min`** (`±2%`) · **`H`/`L`** adjusts **`max`** (`±2%`) · **`J`/`K`** reorders binding row · **`v`** inverts `min ↔ max` · **`Backspace`** resets `0% → 100%` |
| **Dial (`NORMAL`):** `Enter` · `a` · `r` · `&` (`gl`) · `x` / `X` | Exact **`ValueInput`** (`0..1` or `0%..100%`) · add binding picker (`a`) · rename slot (`r`) · open **Links** (`&` / `gl`) for driving Modulation · unbind all (`x`) / clear slot (`X`) |
| **Binding (`NORMAL`):** `Enter` · `v` · `x` | Jump to target deck (`Enter`) · invert `min ↔ max` (`v`) · unbind row (`x`) |
| **Anywhere on `gk`:** `M` / `R` | Arm 1-key MIDI Learn on the focused slot · toggle real-time Note+CC/Macro recording |

### Typed Macro & Section Value Actions (`--script` / `--ctl` / MCP)

Every Macros deck and pinned section-value operation is exposed as a typed JSON `Action` (`index` is 0-based `0..=7` for `M1..M8`):

```json
{"op": "rename_macro", "index": 0, "name": "Acid Squelch"}
{"op": "bind_macro", "index": 0, "target": {"kind": "module", "instrument": 1, "zone": 1, "module": 5, "param": "cutoff"}, "min": 0.18, "max": 0.92}
{"op": "bind_macro", "index": 0, "target": {"kind": "cable", "instrument": 1, "zone": 1, "cable": 8}, "min": 0.15, "max": 0.95}
{"op": "set_macro", "index": 0, "value": 0.60}
{"op": "set_section_value", "section": 12, "address": {"kind": "node", "node": 7, "param": "arp_rate"}, "value": 2.0}
{"op": "set_instance_value", "instance": 18, "address": {"kind": "lane", "lane": 4, "slot": "dynamics"}, "value": 0.78}
{"op": "unbind_macro", "index": 0, "binding": 1}
{"op": "clear_macro", "index": 0}
```

---

## 3. Live Values & Keeping What You Ride

Any `ParamAddress` can hold an ephemeral **live value** that rides over its written value, section value, or driving curve—heard immediately without altering your song's revision or undo stack:

- **A hand on a driven control rides it:** Entering **`e`** Edit mode on a driven control or Macro dial (`h`/`l`), opening its value field (`Enter`), or turning a mapped MIDI knob sets a **live value** starting from where the curve sits at that moment. Over JSONL / `--ctl`, send `{"op": "live_value", "target": <ParamAddress>, "value": 0.60}`.
- **Typed value actions still write the song:** `set_macro` and `set_param` edit the written constant in the document (as in a build script), and the status line notes when a driving curve is playing over it.
- **Visibility & armed takes:** Driven control rows display a **`LIVE`** pill ahead of the curve name, Macro dials read `LIVE VALUE 60% · OVER Lift Curve`, the Signal Graph badges `M1·LIVE`, and the top chrome bar counts `◆ N LIVE VALUES`. An armed take (`tr`) records every live value change so replayed takes match what was heard.
- **Release gives control back:** Press **`Backspace`** in `e` Edit mode on the control, omit `"value"` in `{"op": "live_value", "target": ...}`, or run **Release All Live Values** in the Action Palette (`:` — or `{"op": "release_live_values"}`).
- **Keep writes a live value into the song (Breakpoint vs. Flatten):**
  - **Keep Live Value (`flatten: false`, default):** If a curve drives the target, inserts a held breakpoint at the current step inside that curve; otherwise writes the live value as the target's constant. Run **Keep Live Value** or **Keep All Live Values** from the Action Palette (`:`), or send `{"op": "keep_live_value", "target": ..., "flatten": false}` / `{"op": "keep_all_live_values"}`.
  - **Flatten to Constant (`flatten: true`):** Removes any direct modulation on the target and writes the live value directly as its constant. Run **Flatten Live Value to Constant** / **Flatten All Live Values to Constant** from the Action Palette (`:`), or pass `"flatten": true` to `keep_live_value` / `keep_all_live_values`. Both commit cleanly as a single `u` undo entry!
- **Recording replaces riding:** With MIDI Note+CC recording on (`R`), twisting a knob writes breakpoints straight into the curve and releases any live value on that control so the recording is heard.

```json
{"op": "live_value", "target": {"kind": "macro", "index": 0}, "value": 0.60}
{"op": "keep_live_value", "target": {"kind": "macro", "index": 0}, "flatten": false}
{"op": "keep_all_live_values", "flatten": true}
{"op": "live_value", "target": {"kind": "macro", "index": 0}}
{"op": "release_live_values"}
```

---

## 4. Global Modulations (`&` / `gl`) & Per-Note `Control` Transforms

### Global Modulations (`&` / `gl`, `n → y`, or `gG → m`)
Drive any automatable `ParamAddress` (Sound, Score, or `Macro`) on the song clock using a normalized `Values` (`Hold` or `Ramp`) or `SeededValues` node. Press **`&`** (or **`gl`**) on any control row across Instrument, Effect, Channel, Mixer, Placement/Lane, or Macros to open **Links** and attach/edit/jump to its driving curve, press **`n → y`** to create a modulation from a form, or press **`m`** on a node in the Signal Graph (`gG`). Over JSONL / `--ctl`, use `Action::AddModulation` and `Action::DeleteModulation`:

```json
{"op": "add_modulation", "name": "Lead Sweep", "target": {"kind": "module", "instrument": 1, "zone": 1, "module": 4, "param": "cutoff"}, "node": 8}
{"op": "add_modulation", "name": "Echo Throw", "target": {"kind": "send", "channel": {"kind": "channel", "id": 5}, "target": 30}, "node": 9}
{"op": "add_modulation", "name": "Filter Lift", "target": {"kind": "macro", "index": 0}, "node": 10}
```

### Per-Note `Control` Transforms (`TransformOp::Control` — P-Locks in the Chain)
Attach a normalized `Values` or `SeededValues` curve directly inside a node's transform chain so every note samples and locks its own parameter value at note onset (following the placement's `Song`/`Section`/`Restart` clock!). Wrap any placement or node with **`d`** on Placement/Lane `CHAIN` (choosing **Control**), or send `Action::Wrap`:

```json
{"op": "wrap", "site": {"placement": 6}, "transform": {"op": "control", "target": "Cutoff"}, "side": [11]}
{"op": "wrap", "site": {"placement": 6}, "transform": {"op": "control", "target": "OH Pan"}, "side": [12]}
```

At compile time, Cadence resolves the control name deterministically against the lane's instrument Rack in strict 4-tier order:
1. Matching **`panel_pins`** label on the Rack (e.g., `"SD Pitch"`, `"OH Pan"`, `"Cutoff"`).
2. Rack-level bus parameter name (`cutoff`, `resonance`, `tune`, `gain`, `pan`).
3. Unique matching module parameter name across the Rack's modules.
4. Explicit qualified form (`"ModuleName.param"`, `"ZoneName.param"` / `"zN.param"`, `"rack.param"` / `"bus.param"`, `"Zone.ModuleName.param"`, or explicit non-pinned cables `"cN"`, `"cableN"`, `"zN.cN"`).

A chain holds up to **16** distinct per-note controls. Any control name that matches nothing, matches multiple module parameters or cables ambiguously, duplicates a resolved target in the same chain, or exceeds the 16-control limit raises a clear `⚠ CTRL` diagnostic badge on the Placement/Lane deck and emits a structured object in `cadence --check`'s `"control_warnings"` array (`kind`, `lane_id`, `lane_name`, optional `node_id`/`node_name`, `instrument_id`/`instrument_name`, optional `target`, and `message`), while keeping the project valid and audio resilient.

Switch any modulation or `Control` curve between stepped **`Hold`** and smooth linear **`Ramp`** in the Pattern deck with **`e`** then **`m`** (or `Action::SetValueMode`), or bind any Macro or continuous parameter straight to hardware knobs via 1-key MIDI Learn (`M`) in [Chapter 6](06-devices-audio-and-midi.md).

---

> **Next:** Configure your audio interface, 24-bit WAV recording, hardware MIDI controllers, and GPU themes/settings in [Chapter 6 · Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md).
