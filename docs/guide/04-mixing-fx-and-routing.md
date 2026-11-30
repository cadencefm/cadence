# Chapter 4 · Mixing, Studio FX & Interactive Signal Graph

> Previous: [Modular Rack Instruments & Assets](03-instruments-and-assets.md) · **Chapter 4** · Next: [Project Macros, Unified Addressing & Live Values](05-macros-and-modulation.md)

Cadence's audio engine runs an **unclipped 32-bit float signal chain** with zero hidden post-master soft-clipping, `+6 dB` studio console headroom, nested `Group → Group` DAG routing, **8 zero-allocation native studio effects**, and an interactive **Signal Graph** & **Composition Graph** (`gG` / `v`).

---

## 1. 32-Bit Float Console & Metering (`gm` / `Ctrl+m` & `go` / `Ctrl+o`)

Press **`gm`** (or **`Ctrl+m`**, or **`z4`** for the Mix layout) to open the Mixer Console, and **`go`** (`Ctrl+o`) to toggle the bottom Output oscilloscope and peak monitor.

![Afterglow 32-bit float Mixer Console with 0 dB hairline, +6 dB headroom, and gain reduction meters](../screenshots/03-mixer.png)

### How Metering Works
- **Scale & `0 dB` Hairline:** Every strip meters **`-60..+6 dBFS`** with a crisp **`0 dB` hairline** reference.
- **Pre-Fader & Post-Fader:** Narrow input bars show pre-fader level feeding your insert chain, alongside wide stereo post-fader peak and peak-hold meters.
- **`HOT (32f)` vs. `!CLIP`:** Internal 32-bit float Audio, Group, and Return buses have virtually unlimited transient headroom. When an internal bus crosses `0 dBFS` (`> 1.0`), Cadence informs you with **`HOT (32f)`**—never silently distorting it. True digital clipping (**`!CLIP`**) fires strictly when **Master post-fader exceeds `1.0` (`0 dBFS`)** at the final DAC / 16-bit WAV boundary (or if any non-finite sample occurs anywhere). Clear latched peak/clip indicators with **`C`** (selected strip) or **`tC`** (all strips).
- **Top-Down Gain Reduction (GR) Micro-Meters:** Any channel hosting an active `Compressor` (`CMP`) or `Limiter` (`LIM`) displays a top-down gain-reduction meter directly on its strip.

### `+6 dB` Headroom, Pan Law & Clean Gain Staging
- **Channel Fader (`-inf..+6.0 dB`):** Linear gain spans `0.0..=2.0` (`+6.0 dB` boost headroom above unity, with exact `0.0 dB` unity at the 75% console detent).
- **Equal-Power Stereo Balance Panning:** Stereo mixer channels use unity-normalized equal-power stereo balance (`[1.0, 1.0]` exact center pass-through with true analog-console L/R attenuation across `L100..C..R100`), while mono voices use `-3.01 dB` constant-power panning.
- **Three Independent Level Layers:** Static channel trim (`Enter` on a fader for exact dB entry like `+3dB`, or **`e`** Edit mode), automated **`Channel` `gain`** modulation (a `0..1` multiplicative level envelope), and lane-triggered sidechain **`Duck`** envelopes multiply cleanly—pulling down a strip fader preserves every volume ride and sidechain pump without fighting automation.

### Mixer Console Keys (`gm` / `Ctrl+m`) — Modal Mixing

Every Mixer strip presents its vertical detail slots below the fader strip in canonical top-to-bottom order: **`Fader` → `Pan` → `Inserts` → `Sends` → `Output` → `Ducks`** (omitting unfocusable `Output` on Return/Master). Navigate cleanly with **`h`/`j`/`k`/`l`** in `NORMAL`, press **`e`** to sculpt in **`EDIT`** mode (`Esc` returns to `NORMAL`), and press **`&`** (`gl`) for Links:

| Keys | Action |
|---|---|
| `h`/`l` · `H`/`L` (`PgUp`/`PgDn`) · `0`/`$`/`G` | Select channel strip · page strips · jump first / Master |
| `j`/`k` | Focus vertical slot on the selected strip (`Fader`, `Pan`, `Insert`, `Send`, `Output`, `Duck`) |
| **`e`** … **`Esc`** (`EDIT` mode) | **`h`/`l`** fine (**`H`/`L`** coarse) adjusts `Fader` (`±0.5` / `±3 dB`), `Pan` (`±5%` / `±25%`), `Send` level, `Duck` depth, or cycles `Output` bus · **`j`/`k`** switches vertical slot · **`J`/`K`** reorders focused `Insert` FX · **`b`** bypasses `Insert` · **`Backspace`** resets to default (or releases live value) · **`Enter`** exact `ValueInput` |
| `Enter` | Open focused `Insert` FX deck · Output route picker · `EditDuck` · or exact **`ValueInput`** on scalars |
| `o` | Open the full **Channel** detail deck (`trim`, `pan`, output bus, sends, inserts, ducks) |
| `a` *(or `f` / `w` / `d`)* | Contextual Add picker (`c` Channel / `f` Effect / `w` Send / `d` Duck) |
| `m` / `s` · `b` | Mute / solo channel (performance flags—never pollute song undo history) · bypass focused `Insert` (`b`) |
| `v` · `&` (`gl`) · `r` · `C` | Move Insert to another channel (`v`) · open **Links** (`&` / `gl`) to inspect/bind Macros & Modulations · rename (`r`) · clear clip (`C`) |
| `x` / `X` | Remove focused Insert/Send/Duck (`x`) · delete channel (`X`, confirm-guarded) |
| **Channel / Effect Deck (`Enter` / `o`):** `j`/`k` · `w`/`b` · `e` (`h`/`l`, `H`/`L`, `J`/`K`, `Backspace`) · `&` · `m` · `v` | Walk controls/groups (`h`/`l` strictly no-op in `NORMAL`) · sculpt & reorder Insert (`J`/`K`) in `EDIT` · Links (`&`) · bypass FX (`m`, or `b` on Channel insert row) · move FX (`v`) |

---

## 2. Nested `Group → Group` Routing, Sends & Sidechain Ducking

Cadence supports up to **16 Audio**, **4 Group**, and **4 Return** channels plus **Master** (with up to 4 inserts and 4 sends per channel, 24 total FX devices, and 16 sidechain ducks).

- **Nested Group DAGs:** Any `Audio` or `Group` channel can route into another `Group` or `Master` (validated acyclic at edit time). For example, *Iron Circuit* routes `808 Kit` + `909 Kit` → **`Percussion` Group** → **`Rhythm` Group** (alongside `Fold Bass`) → **`Master`**.
- **Sends & Automated Send Throws:** Post-fader sends feed `Return` buses (`Echo`, `Hall`, `Dub Tape`). Automate any send amount with `ParamAddress::Send` for dub throws and build swells.
- **Lane-Triggered Sidechain Ducking:** Any **Lane**'s note triggers (`source_lane`) can duck any target channel (`Audio`, `Group`, `Return`, or `Master`) with configurable depth (`0%..100%`) and exponential recovery time (`ms`). Because a drum kit can split `Kick`, `Hats`, and `Clap` onto separate lanes sharing one kit instrument, ducking off `source_lane: Kick` pumps your bass and pads strictly on kick hits—never on hats or claps!

### Routing & Mixer Operations

Create channels, route buses, add sends, and wire sidechain ducks interactively from the Mixer (`a` picker, `o` Channel deck, `Enter` on `Output`/`Send`/`Duck`) or the Signal Graph (`gG`: `o` route output, `a`/`s`/`m`/`d` add connections). For scripts and `--ctl`, use the corresponding typed `Action`s: `create_channel`, `rename_channel`, `set_channel_output`, `route_instrument`, `set_channel_send`, `add_duck`, `update_duck`, `delete_duck`, and `set_param`.

---

## 3. All 8 Zero-Allocation Native Studio Effects

Insert any effect with **`a`** → **`f`** (or **`f`** in Mixer/Channel deck), **`n → f`**, the Fuzzy Action Palette (`:` → *Quick Add Effect*), or `Action::AddEffect` (`{"op": "add_effect", "channel": ..., "kind": "filter"}`). Manage inserts directly on the Mixer/Channel deck (`b`/`m` bypass, `v` move, `x` delete) or via `set_effect_bypass`, `move_effect`, `rename_effect`, and `delete_effect`.

| Effect | Modes / Architecture | Key Parameters |
|---|---|---|
| **`eq`** | 4-stage zero-alloc studio EQ with real-time frequency response plot | `hpf` (Hz), `low` (dB), `mid` (dB), `mid_hz` (Hz), `mid_q` (Q), `high` (dB) |
| **`filter`** | Stereo resonant multi-mode filter (`LowPass`, `BandPass`, `HighPass`, `AcidLowPass`, `LowPass6`) + built-in rhythmic **Pattern-Controlled Filter (`FilterEnv`)** | `mode`, `cutoff`, `resonance`, `drive`, `mix`, `env_pattern` (`00..=127` bank slots), `env_amount` (`-4..+4` oct), `env_decay` (`15..1500 ms`), **`P`** Groove Browser (incl. Save to Bank), **`f`** Fork to Node, and `set_filter_env_source` |
| **`comp`** / `compressor` | Stereo-linked feed-forward soft-knee (6 dB) bus/master compressor + transfer curve & GR meter | `threshold` (dB), `ratio`, `attack` (ms), `release` (ms), `makeup` (dB), `mix` |
| **`limiter`** | Stereo-linked lookahead (`1.5 ms`, full PDC latency compensation) brickwall peak limiter (2 dB soft knee) | `ceiling` (dB), `input_drive` (dB), `release` (ms), `mix` |
| **`drive`** | Multi-circuit stereo waveshaper: **`Tape`** (warm saturation), **`HardClip`** (aggressive diode/fuzz), **`Fold`** (West-Coast wavefolder, 2× `Halfband2x` oversampled) | `drive_mode`, `drive`, `asymmetry`, `tone` (Hz), `output` (dB), `mix` |
| **`chorus`** | Dual-tap stereo modulated chorus | `rate` (Hz), `depth`, `width`, `mix` |
| **`delay`** | Tempo-synced stereo delay (`0.5..=32.0` 16th-steps) in **`PingPong`** or **`Stereo`** mode | `delay_mode`, `time` (steps), `feedback`, `mix` |
| **`reverb`** | Algorithmic stereo 8×8 Hadamard FDN hall/room reverb | `size`, `decay` (s), `damping` (Hz), `predelay` (ms), `width`, `mix` |

### Rhythmic `Filter` (Pattern-Controlled Filter / PCF)
When `env_amount` is `0`, `Filter` acts as a clean static/modulated studio filter. Dial `env_amount` positive or negative (`-4.0..=+4.0` octaves) to turn it into a tempo-locked rhythmic filter:
- **Extensible Groove Bank (`00..=127`, 24 Clean-Room Factory Grooves):** Ships with 24 original MIT grooves (`00..=23`) in `presets/filter_grooves.json` spanning `Pulses`, `Grooves`, `Syncopation`, `Swells`, `32nd Gates`, and `Polyrhythms` (8th, 16th, and 32nd-note resolutions, odd lengths, per-step velocity accents, and snappy vs. smooth wah contours). Drop a custom bank (up to 128 grooves, `00..=127`) into `<project_dir>/presets/filter_grooves.json` or `~/.config/cadence/presets/filter_grooves.json`, or load any arbitrary `filter_grooves.json` / `*.grooves.json` file at runtime via File Hub (`gf` → **Import** / **Browse** / `F` Finder), **`o`** inside the Filter Groove Browser, Action Palette (**`Load Filter Groove Bank`**), or `Action::LoadGrooveBank` / `ReloadGrooveBank`.
- **Filter Groove Browser (`P` or `Enter` on `Pattern`):** Open the Groove Picker from any Filter deck (or Action Palette: **`Browse Filter Grooves`**) with **`/`** instant search, step-bar + coupled-ODE envelope contour preview, non-destructive audio audition while scrolling, single-undo commit on **`Enter`**, zero-trace restore on **`Esc`**, **`o`** to pick another groove bank file, and **`s`** Save-to-Bank (`presets/filter_grooves.json`) with instant audio-engine reload.
- **Fork to Node (`f`):** Press **`f`** (or Action Palette: **`Fork Filter Groove to Node`**) to extract any bank groove into an editable project `Node` (preserving exact step velocities, 8th/16th/32nd resolution, and `Hold`/`Ramp` attack contour) and bind it in one undoable step.
- **Bind Any Project Node (`FilterPatch.env_node_id`):** Inside the Filter deck, select the `Source` row (or send `{"op": "set_filter_env_source", "device": ID, "node": NODE_ID}`) to drive the filter envelope directly from any `Notes`, `Rhythm`, `Euclidean`, or normalized `Values` node in your project—persisted as `FilterPatch.env_node_id` (set `"node": null` to return to the loaded groove bank). Press **`gs`** from a Filter deck to jump straight to its bound envelope node.

![Iron Circuit rhythmic Filter PCF effect deck showing frequency response curve and groove envelope](../screenshots/06-fx-filter-pcf.png)

---

## 4. Interactive Signal Graph & Composition Graph (`gG` / `Ctrl+g`)

Press **`gG`** (`Ctrl+g`) to inspect and patch your entire song as an interactive left-to-right DAG:

1. **`SOURCES`** — named or shared root source nodes (`Notes`, `Rhythm`, `Values`, `SeededValues`, `Euclidean`)
2. **`DERIVED`** — named or shared transform and `Variation` nodes
3. **`LANES`** — arrangement lanes (with live placement & launch counts)
4. *(Optional **`MACROS`** column when Project Macros are configured)*
5. **`INSTRUMENTS`** — Unified Modular `Rack` instruments (displaying `RACK` badges + zone/module counts like `16z/48m`)
6. **`MIXER / FX`** — Audio, Group, Return, and Master buses **plus every insert FX node**

![Iron Circuit interactive Signal Graph DAG with Rack badges, FX nodes, and illuminated signal cables](../screenshots/02-signal-graph.png)

Selecting any node illuminates its complete **upstream and downstream signal path** across all 6 cable types (Pattern, Signal, Routing, Modulation, Macro, Sidechain) and displays real-time peak/hot/clip telemetry on every audio node.

### Direct Undo-Safe Cable Patching in `gG`

| Key | Action |
|---|---|
| `h`/`j`/`k`/`l` | Move across columns and nodes (`0`/`gg` top, `G`/`End` bottom of column) |
| `Enter` | Open the selected Node, Lane, Macro, Instrument, Channel, or Effect deck |
| `o` | Re-route selected Instrument → Audio channel, or Channel/Effect → Group/Master bus |
| `a` *(or `s` / `m` / `d`)* | Add a connection (or quick-add a **Send**, **Modulation**, or **Sidechain Duck** pre-filled from the selected node) |
| `e` | Edit an attached Send, Modulation, or Duck cable (opens a picker if multiple cables touch the node) |
| `x` / `X` | Unlink one cable (picker if multiple) / unlink **all** removable cables on the selected node |
| `zz` | Zoom the Signal Graph full-screen |
| `v` | Switch to the **Composition Graph** |

### Composition Graph (`v` in `gG`)

The Signal Graph follows sound from lanes to the master. Press **`v`** and the same deck follows the music below the arrangement plane instead, from where it is written to where it is played:

1. **`SOURCES`** — named or shared source nodes (`Notes`, `Rhythm`, `Values`, `SeededValues`, `Euclidean`)
2. **`STAGE 1`, `STAGE 2`, …** — one column per level of named/shared transforms (`Apply` / `Variation`)
3. **`LANES`** — every lane (counting both Song and Section/Instance placements and launch slots)
4. **`INSTRUMENTS`** — the instruments those lanes name, so lanes sharing one instrument converge cleanly onto a single card

Unnamed single-consumer nodes (`1` pointer) collapse compactly inline inside their consumer's card rather than cluttering the columns, while preserving both main and side wires.

![Afterglow in the Composition Graph with the harmony selected and every chain that follows it lit](../screenshots/19-composition-graph.png)

Rows follow lane order, and a card takes its lane's color so each lane's chain reads left-to-right as one band. Solid cables carry **main inputs**; dashed cables carry **side inputs** (harmonies including Song & Section conductor harmonies, masks, shapes, per-note `Control` curves, and `Every` alternatives). Named nodes with 0 pointers dim and read `unused`; bypassed transforms show their bypassed badge. While the song plays, everything sounding at the playhead lights up back through every input.

| Key | Action |
|---|---|
| `h`/`j`/`k`/`l` | Move across columns and cards; the selected card's full upstream and downstream path lights up |
| `Enter` | Open the Node, Lane, or Instrument |
| **`e`** … **`Esc`** (`EDIT` mode) | **`h`/`l`** fine (**`H`/`L`** coarse) nudges the selected transform's parameter in place · **`j`/`k`** steps cards · **`d`** wrap · **`x`** unwrap · **`r`** edit |
| `d` / `x` / `r` | Wrap a transform (`d`) · unwrap a transform (`x`) · edit node or rename lane (`r`) |
| `v` | Switch back to the Signal Graph |

---

> **Next:** Explore the unified `ParamAddress` space, Project Macros (`M1–M8`), pinned `Section.values`, Live Values + Keep, Global Modulations, and per-note `Control` transforms in [Chapter 5 · Project Macros, Unified Addressing & Live Values](05-macros-and-modulation.md).
