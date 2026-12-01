# Iron Circuit — Acid Electro & Hardware Groovebox Showcase

**48 bars · 132 BPM · A natural minor · 1:27 full hardware-groovebox arrangement**

*Iron Circuit* is Cadence's Acid Electro flagship showcase on the Unified Musical Graph — channeling Drexciya, Aphex Twin's *Analord*, and Underground Resistance through dual sampled `GroupScope::Kit` drum machines (`TR-808` + `TR-909`), a filtered Detroit chord `Sampler`, mono-legato `AcidLowPass` 303 squelch with `HardClip` diode drive, West-Coast `Drive::Fold` electro bass, nested `Bus -> Bus` console routing, `SidechainTrig` kick ducking, all 8 native DSP processors, and all 8 assignable Project `Macro`s (`M1..M8`).

## Play, Inspect & Render

```sh
# Open Iron Circuit in Cadence
cargo run --release -- --project examples/iron-circuit/project.json

# Render full 48 kHz stereo WAV
cargo run --release -- --project examples/iron-circuit/project.json --render iron-circuit.wav

# Rebuild project.json from the reproducible Rust builder & inspect 48 kHz section dynamics
cargo run --release --example build-iron-circuit
```

Once open:
- Press **`Space`** to play from Bar 1, or press **`c`** (**Cue radial**) to jump on bar boundaries between **`Boot`**, **`Circuit`**, **`Acid Line`**, **`Overload`**, **`Voltage Drop`**, and **`Surge & Out`**.
- Use **`h` / `j` / `k` / `l`** and **`f`** (**Flash Jump**) in the **Compass Cluster** to trace the nested `Bus -> Bus` console DAG (`TR-808` + `TR-909` → `Percussion` → `Rhythm` ← `808 Kick` + `Fold Bass`, `Synths` ducked via `SidechainTrig` from `Electro Kick` / `Overload Kick`, plus `Dub Tape`, `PingPong`, and `Room` aux returns).
- Focus **`TR-808`** or **`TR-909`** and press **`z` `z`** (**Fold / Unfold Group**) to unfold the kit subgraph or inspect its `SafeTag` `panel_pins`, or press **`o`** (**Leaf Drawer**) on **`Acid Main Cell`** / **`Acid Overload Cell`** to inspect `slide: true` glides, `vel = 1.0` accents, and per-hit cutoff `locks`.
- Press **`;`** (**Jam HUD**) to play live acid riffs or trigger drum pads directly from the computer keyboard.

## Musical Structure (6 Sections × 8 Bars = 48 Bars)

| Section | Bars | Musical Arc |
| --- | --- | --- |
| **1. Boot** | 1–8 | Syncopated `TR-808` electro break + dub-echoed `Electro Stabs` + bar-5 `Fold Bass Tease` |
| **2. Circuit** | 9–16 | `TR-909` crash, swung hats & snare lock in + `Fold Bass Groove` (`Follow` + `Fold(33..48)`) + dark bar-13 `Acid Tease` |
| **3. Acid Line** | 17–24 | Resonant `Acid 303` lead (`slide: true` mono glides + `vel = 1.0` accents) + swung tuned `TR-808` congas + rhythmic `Pad Gate` Am9 chords |
| **4. Overload** `[Δ Acid Line]` | 25–32 | Inherits `Acid Line` via `Δ`, swaps in `Overload Kick` & octave-jumping `Acid Overload`, and activates `Euclidean(5, 16)` 808 cowbell + `Euclidean(7, 16)` 909 ride |
| **5. Voltage Drop** | 33–40 | Hypnotic breakdown: sparse sub heartbeat, tuned congas & cowbell, blooming `Gate Pad`, 303, and 8-bar `Ratchet` 909 snare roll with rising cutoff `locks` |
| **6. Surge & Out** `[Δ Overload]` | 41–48 | Final full-throttle electro surge with widened stereo field and dub throws |

## All 8 Project Macros (`M1`–`M8`)

- **`M1 Acid Squelch`** — `Acid 303` cutoff, resonance, accent env `WireParam` depth, and `303 Diode Clip` drive
- **`M2 Fold Grit`** — `West Wavefolder` (`Drive::Fold`) drive, tone, and `Fold LowPass` cutoff
- **`M3 Dub Throw`** — `WireParam` send throws into `Dub Tape` (`3/16` stereo) & `PingPong` (`6/16`) + dub feedback
- **`M4 808 Pitch`** — Bipolar tuning & tone across `TR-808` cowbell and low conga
- **`M5 909 Air`** — `TR-909` closed/open hi-hat filter cutoffs and `Rhythm EQ` high shelf
- **`M6 Pad Gate`** — Opens `Pad Gate` cutoff while inversely taming resonance (`amount: -0.22`)
- **`M7 Wide Field`** — `Stab Chorus` width/mix, counter-balanced equal-power `Stab Trim` / `Pad Trim` pan, and `Machine Room` width
- **`M8 Bus Glue`** — `Perc Comp` parallel mix, `Perc Tape` saturation, inverse `Rhythm Glue` threshold, and makeup gain

See [LICENSE.md](LICENSE.md).
