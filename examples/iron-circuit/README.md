# Iron Circuit — Acid Electro & Hardware Groovebox Showcase

**48 bars (768 steps in 4/4) · 132 BPM · A natural minor · 1:27 full hardware-groovebox arrangement**

*Iron Circuit* is Cadence's Acid Electro flagship showcase on the Unified Musical Graph — channeling Drexciya, Aphex Twin's *Analord*, and Underground Resistance through dual sampled `Split` kit drum machines (`TR-808` + `TR-909`), a dedicated `808 Kick` sidechain driver, a filtered Detroit chord `Sampler` (`Electro Stab`), mono-legato `AcidLowPass` 303 squelch with `HardClip` diode drive, West-Coast `Drive::Fold` electro bass (`Fold Bass`), a rhythmic `Filter` (`TrigIn`) gated unison `Gate Pad`, nested `Bus -> Bus` console routing, all 8 native DSP processors, and all 8 assignable Project `Macro`s (`M1..M8`).

## Play, Inspect & Render

```sh
# Open Iron Circuit in Cadence
cargo run --release -- --project examples/iron-circuit/project.json

# Render full 48 kHz stereo WAV + loudness/metering report
cargo run --release -- --project examples/iron-circuit/project.json \
  --render iron-circuit.wav --render-report iron-circuit.report.json

# Rebuild project.json from the reproducible Rust builder & inspect 48 kHz section dynamics
cargo run --release --example build-iron-circuit
```

Once open:
- Press **`Space`** to play from Bar 1, or press **`c`** (**Cue radial**) to jump on bar boundaries between **`Boot`**, **`Circuit`**, **`Acid Line`**, **`Overload`**, **`Voltage Drop`**, and **`Surge & Out`**.
- Use **`h` / `j` / `k` / `l`** and **`f`** (**Flash Jump**) in the **Compass Cluster** to trace the nested `Bus -> Bus` console DAG (`808 Kick` + `TR-808` → `808 Kit` + `TR-909` → `909 Kit` → `Percussion` → `Rhythm` ← `Fold Bass`; `Acid 303` + `Electro Stab Bus` + `Gate Pad Bus` → `Synths` ducked via `SidechainTrig` from `808 Kick`; plus `Dub Tape`, `PingPong`, and `Room` aux returns).
- Focus **`TR-808`** or **`TR-909`** and press **`z` `z`** (**Fold / Unfold Group**) to unfold the kit subgraph or inspect its `SafeTag` `panel_pins`, or press **`o`** (**Leaf Drawer**) on **`Acid 303 Main`** / **`Acid 303 Overload`** to inspect overlapping mono-legato slides and `vel >= 0.95` accents.
- Press **`;`** (**Jam HUD**) to play live acid riffs or trigger drum pads directly from the computer keyboard.

## Musical Structure (6 Sections × 8 Bars = 48 Bars)

| Section | Bars | Musical Arc |
| --- | --- | --- |
| **1. Boot** | 1–8 | Syncopated `TR-808` electro break + dub-echoed `Electro Stab` chords + bar-5 `Fold Bass Teaser` |
| **2. Circuit** | 9–16 | `TR-909` crash, swung hats & snare lock in + `Fold Bass Main` (`Follow` + `Fold(33..45)` + `Mask`) + dark bar-13 `Acid 303` entry |
| **3. Acid Line** | 17–24 | Resonant `Acid 303` lead (mono-legato glides + `vel >= 0.95` accents) + swung `TR-808` congas + rhythmic `Pad Gate` (`TrigIn`) Am9 chords |
| **4. Overload** | 25–32 | Peak electro climax: `Euclidean(5, 16)` 808 cowbell, `Euclidean(7, 16)` 909 ride, alternating `Acid 303 Overload` octave leaps, and dub turnaround throws |
| **5. Voltage Drop** | 33–40 | Stripped hypnotic breakdown: tuned 808 congas & cowbell, blooming `Pad Gate`, rising 303, and 8-bar `Ratchet` 909 snare roll |
| **6. Surge & Out** | 41–48 | Explosive final electro surge → bar-47 impact chord (`Kick End`, `909 Fin`, `Acid Fin`, `Stab Fin`) → clean dub/room decay |

## All 8 Project Macros (`M1`–`M8`)

- **`M1 Acid Squelch`** *(automated)* — `Acid 303` cutoff (`190–1900 Hz`), resonance (`0.56–0.79`), `303 Diode` drive, and filter env `WireParam` depth
- **`M2 Fold Grit`** *(automated)* — `West Fold` (`Drive::Fold`) drive, tone (`1500–4400 Hz`), and `Fold Filter` cutoff (`420–1450 Hz`)
- **`M3 Dub Throw`** *(automated)* — `WireParam` send throws into `PingPong` (`6/16`) & `Dub Tape` (`3/16` stereo) + dub feedback (`0.32–0.60`)
- **`M4 808 Pitch`** *(automated)* — `TR-808` cowbell coarse tune/cutoff, mid conga filter cutoff, and low conga fine tune
- **`M5 909 Air`** *(automated)* — `909 Air` filter cutoff/resonance, `909 Crisp` high shelf, and `909 CH` filter cutoff
- **`M6 Pad Gate`** *(automated)* — Opens `Pad Gate` cutoff (`280–2400 Hz`), env amount (`0.9–3.3`), env decay (`95–310 ms`), and inversely tames resonance (`0.60 → 0.20`)
- **`M7 Wide Field`** *(automated)* — `Stab Width` chorus width, `Pad Swirl` chorus mix, counter-balanced equal-power `Electro Stab Bus` / `Gate Pad Bus` pan, and `Machine Room` width
- **`M8 Bus Glue`** — `Perc Comp` parallel mix, `Perc Tape` drive, inversely scaled `Rhythm Glue` threshold (`-8 → -15 dB`), and makeup gain

See [LICENSE.md](LICENSE.md).
