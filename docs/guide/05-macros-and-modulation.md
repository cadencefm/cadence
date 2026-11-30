# Chapter 5 · Project Macros & Modulation

> Previous: [Mixing, FX & Signal Graph](04-mixing-fx-and-routing.md) · **Chapter 5** · Next: [Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md)

Cadence connects sound design and dynamic performance through two complementary modulation layers: **8 Assignable Project Macros (`M1–M8`)** for multi-target song-wide sweeps, and **Global Modulations & Per-Note P-Locks** for sample-accurate continuous and note-onset automation across every Rack, Zone, Module, Cable, Effect, Send, and Mixer parameter.

---

## 1. Project Macros (`gk` / `Ctrl+k`, `M1–M8`)

Press **`gk`** (or **`Ctrl+k`**) to open the **Project Macros Deck**. Each project provides **8 assignable macros (`M1` through `M8`)** in a single horizontal strip above a scrollable Bindings table, and each macro fans out to up to **16 simultaneous targets** across:

- Any **Rack bus**, **Zone**, **Module**, or **Patchbay Cable attenuverter** parameter (`Rack`, `Zone`, `Module`, `Cable`)
- Individual multi-zone kit targets (`KIT.ZONE.PARAM` or `KIT.ZONE.MODULE.PARAM`)
- Any of the 8 Studio **`Effect`** parameters
- **`Channel`** gain/pan and **`Send`** amounts

Each target mapping defines its own **`min`** and **`max`** normalized range (`0.0..=1.0` or `0%..=100%`)—displayed inside `gk` in each target's **native units** (Hz, dB, ms, %, pan). Setting **`min > max`** (or pressing **`v`** on a binding row) creates an **inverted sweep** (for instance, opening a synth cutoff while pulling a reverb send dry on the same macro turn!).

![Iron Circuit Project Macros deck showing M1–M8 racks with native units and active sweep indicators](../screenshots/07-macros-deck.png)

### Macros Deck Controls (`gk` / `Ctrl+k`)

| Focus & Keys | Action |
|---|---|
| `h`/`l` · `1–8` · `0`/`$`/`G` | Select Macro slot `M1`–`M8` across the horizontal dial strip |
| `j`/`k` | Move vertically between the **Dial** header and scrollable **Binding rows** (never mutates values) |
| **Dial:** `Alt+h`/`l` & `,`/`.` *(coarse: `Alt+H`/`L` & `<`/`>`)* | Nudge macro dial fine (`±2%`) · coarse (`±10%`) · **`Alt+Backspace`** resets to `0%`. On a macro that a curve drives, the nudge rides it with a **live value** and `Alt+Backspace` releases it (see below) |
| **Dial:** `Enter` · `a` · `r` · `e` · `x` / `X` | Exact **`ValueInput`** (`0..1` or `0%..100%`) · add binding picker (`a`) · rename slot (`r`) · edit/jump driving Modulation (`e`) · unbind all (`x`) / clear slot (`X`) |
| **Binding:** `Alt+h`/`l` & `,`/`.` · `Alt+H`/`L` & `<`/`>` | Adjust binding **`min`** (`±2%`) · adjust binding **`max`** (`±2%`) |
| **Binding:** `Alt+j`/`k` · `Enter` · `v` · `x` | Reorder binding row · jump to target deck · invert `min ↔ max` · unbind row |
| **Anywhere on `gk`:** `M` / `R` | Arm 1-key MIDI Learn on the focused slot · toggle real-time Note+CC/Macro recording |

### Typed Macro Actions (`--script` / `--ctl` / MCP)

Every Macros deck operation is also exposed as a typed JSON `Action` (`index` is 0-based `0..=7` for `M1..M8`):

```json
{"op": "rename_macro", "index": 0, "name": "Acid Squelch"}
{"op": "bind_macro", "index": 0, "target": {"kind": "module", "instrument": 1, "zone": 1, "module": 5, "param": "cutoff"}, "min": 0.18, "max": 0.92}
{"op": "bind_macro", "index": 0, "target": {"kind": "cable", "instrument": 1, "zone": 1, "cable": 8}, "min": 0.15, "max": 0.95}
{"op": "set_macro", "index": 0, "value": 0.60}
{"op": "live_value", "target": {"type": "macro", "index": 0}, "value": 0.60}
{"op": "live_value", "target": {"type": "macro", "index": 0}}
{"op": "unbind_macro", "index": 0, "binding": 1}
{"op": "clear_macro", "index": 0}
```

### Static vs. Automated Macros & Exact Compilation Precedence

You can turn a macro by hand or MIDI **or** automate any macro slot over time with a `Values` pattern (press **`&`** / **`gl`** on a Macro dial, or send `Action::CreateModulation` with `"target": {"type": "macro", "index": 0}`). Both the real-time audio compiler and every GPU visualizer evaluate controls in this exact deterministic order:

1. **Static Macros** (`M1` → `M8` ascending) — applied to bound targets, *skipping* any macro slot that has a `ModulationTarget::Macro` driving it.
2. **Automated Macro Fan-Out** (`M1` → `M8` ascending) — fans each automated macro's current value across every automatable target range.
3. **Direct `Modulation`** — always overrides Macro fan-out on that specific target parameter.

### Live Values: Riding a Driven Control by Hand

A control that a curve drives does not play its written value, so a hand on it is not an edit. It sets a **live value**: the control is heard at that value at once, in place of the curve, until you release it.

- **A hand on the control rides it:** entering `e` Edit mode on a dial or control row (`h`/`l`), opening its value field (`Enter`), or turning a mapped MIDI knob. A nudge starts from where the curve has the control at that moment, and a MIDI knob picks up from there. Over JSONL / `--ctl`, `{"op": "live_value", "target": ..., "value": 0.60}` does the same.
- **Typed value actions still write the song:** `set_macro` and `set_param` edit the written value, as they do in a build script, and the status line says when a curve plays over what was written.
- **Release gives the curve back:** `Backspace` in Edit mode on the control, `{"op": "live_value", "target": ...}` (omitting `value`), or `{"op": "release_live_values"}` (and **Release All Live Values** in the Action Palette `:`) for every live value at once.
- **Nothing is written to the song.** A live value changes no revision and has nothing to undo. An armed take records it, so a replayed take sounds as it was played. It is dropped if the modulation it rides is removed, and it is not saved with the project.
- **You can see it:** the dial reads `LIVE VALUE 60% · OVER Lift Curve`, driven control rows carry a `LIVE` pill ahead of the curve's name, the Signal Graph badges the macro `M1·LIVE`, and the top bar counts `◆ 1 LIVE VALUE` for as long as anything is ridden.
- **Recording replaces riding:** with Note+CC recording on (`R`), a knob writes into the curve itself, and any live value on that control is released so the recording is heard.

A live value sits at the top of the order above: it replaces the curve for a ridden macro (stage 2) or a ridden direct modulation (stage 3).

> **Multiplicative `ChannelGain` Rule:** Direct `ModulationTarget::ChannelGain` compiles as a multiplicative scale (`0.0..=1.0`) on top of the channel's strip/macro trim—never replacing your mixer fader—so mixing trim adjustments and volume rides always work together cleanly.

---

## 2. Global Modulations & Per-Note P-Locks

### Global Modulations (`&` / `gl` or `n → y` or `gG → m`)
Drive any automatable parameter on the song clock using a `Values` (`Hold` or `Ramp`) or `SeededValues` pattern. Press **`&`** (or **`gl`**) on any control row across Instrument, Effect, Channel, Mixer, or Macros to bind or inspect its driving curve, press **`n → y`** to create a modulation from a form, or press **`m`** on a node in the Signal Graph (`gG`). Over JSONL / `--ctl`, use `Action::CreateModulation` and `Action::DeleteModulation`:

```json
{"op": "create_modulation", "name": "Lead Sweep", "target": {"type": "instrument", "instrument": 1, "parameter": {"scope": "module", "zone": 1, "module": 4, "param": "cutoff"}}, "pattern": 8}
{"op": "create_modulation", "name": "Echo Throw", "target": {"type": "send", "channel": {"kind": "channel", "id": 5}, "target": 30}, "pattern": 9}
{"op": "create_modulation", "name": "Filter Lift", "target": {"type": "macro", "index": 0}, "pattern": 10}
```

### Per-Note Parameter Links / P-Locks (`a` on Part Deck or `add_part_param_link`)
Attach a normalized `Values` or `SeededValues` pattern directly to a **Part** so each note samples and locks its own parameter value at note onset (using the placement's own `Song`/`Restart` clock!). Press **`a`** on any **Part** deck to bind a parameter link (`x` removes it), or send `Action::AddPartParamLink` / `Action::RemovePartParamLink`:

```json
{"op": "add_part_param_link", "part": 6, "param": "cutoff", "source": 11}
{"op": "add_part_param_link", "part": 6, "param": "OH.decay", "source": 12}
{"op": "remove_part_param_link", "part": 6, "param": "cutoff"}
```

Switch any modulation or P-lock curve between stepped **Hold** and smooth linear **Ramp** right in the Pattern deck with **`e`** then **`m`** (or `Action::SetValueMode`), or bind any Macro or continuous parameter straight to hardware knobs via 1-key MIDI Learn (`M`) in [Chapter 6](06-devices-audio-and-midi.md).

---

> **Next:** Configure your audio interface, 24-bit WAV recording, hardware MIDI controllers, and GPU themes/settings in [Chapter 6 · Audio Devices, Recording & Hardware MIDI](06-devices-audio-and-midi.md).
