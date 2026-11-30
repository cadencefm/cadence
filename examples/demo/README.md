# Afterglow — Flagship Modern EDM Showcase

**64 bars · 128 BPM · F natural minor · 2:00 full arrangement**

*Afterglow* is Cadence's flagship demo composition — showing how small, clean musical cells compose through retained node algebra, reusable sections (`Build ×2`, `Drop ×2` with instance overrides and pinned section values), folded multi-lane kits on a 100% MIT `Rack` drum kit with per-note `Control` locks, a dedicated automated `FX Sweep` riser/downlifter lane, 6 playable & automated Project Macros, 5 lane-triggered sidechain ducks, and 20 studio bus & mastering FX into a punchy, club-ready modern melodic EDM track.

![Afterglow Arrange View](../../docs/screenshots/01-arrange.png)

## Play & Perform

```sh
# Open Afterglow in Cadence's GPU instrument
cargo run --release -- --project examples/demo/project.json

# Verify project & repo-relative MIT sample assets
cargo run --release -- --project examples/demo/project.json --sample-roots-only --check

# Render full 48 kHz stereo WAV
cargo run --release -- --project examples/demo/project.json --render afterglow.wav

# Rebuild project.json from the reproducible Rust score & inspect section loudness
cargo run --release --example build-demo -- --analyze
```

Once open:
- Press **`Space`** to play from Bar 1, or press **`⌥4`** (`Drop`) / **`⌥7`** (`Drop` / Climax) to jump straight into the drops on the next bar boundary!
- Press **`gk`** to open the **Macros Deck** and ride **`M3 Kit Crisp`**, **`M4 Bass Grit`**, **`M5 Space Air`**, or crank **`M6 Gate Pump`** in real time while `M1 Filter Lift` and `M2 Drop Wash` sweep the arrangement!
- Press **`gm`** to inspect the 32-bit float **Mixer Console** (`0 dB` hairline, `+6 dB` headroom, sidechain ducks, and GR meters), or **`gG`** then **`zz`** for the entire 6-column **Signal Graph**!
- Press **`gb`** then **`zz`** for the full-screen **Launchpad Matrix** — launch `Drop Stabs`, `Arp 32nd Lift`, `EDM Snare Build`, `Drop Kit Backbeat`, `Hook Climax`, `Build Riser`, or `Drop Impact` over the song!
- Press **`gj`** (or **`Ctrl+Shift+j`**) to enter **Jam Mode**, press **`q`** to pop open the Lead lane layer, or play melodies on `z–,`!
- Press **`:`** (Fuzzy Action Palette), type **`Bell Shimmer`**, and press **`Enter`** to inspect the sub-step and retrigger bell counter-melody!

## Musical Structure (6 Reusable Sections · 8 Instances × 8 Bars)

`Chords` (`Lush Pad`) and `Arp` (`Arp Shimmer`) run across the Song sheet underneath the sections; `Build` silences both for the final half-bar pre-drop breath, and `Drop` covers `Chords` with `Drop Stabs`. `Build` and `Drop` are each defined once and placed twice, with instance-level pinned values and overrides shaping `Build #2` and the `Climax`.

| Instance | Section | Bars | Key | Musical Arc |
| --- | --- | --- | --- | --- |
| **1** | **Intro** | 1–8 | `⌥1` | Warm chorused Fm7–Dbmaj7–Abmaj7–Eb pad + crystalline dotted-8th Arp + breathing Warm Sub |
| **2** | **Hook Tease** | 9–16 | `⌥2` | Masked vocal-anthem hook enters + sculpted F1 Analog Kick + restrained Rolling Bass + swung `EDM Kit` hats, rimshot & backbeat clap |
| **3** | **Build** (#1) | 17–24 | `⌥3` | Sub drops out, `FX Sweep` riser + `M1 Filter Lift` & `M2 Drop Wash` surge, driving 8th-note kick + 4-bar festival snare build (quarters → 8ths → 16ths → 32nd ratchet, `0 → +12 st` pitch sweep) → 1-beat vacuum breath & tom/snare drop fill |
| **4** | **Drop** (#1) | 25–32 | `⌥4` | `FX Sweep` downlifter + Crash impact into pumping 5-voice wide supersaws, octave-stacked 5-voice anthem hook, F1 Analog Kick (`Kick Sculpt` EQ), rolling sub-locked bass, layered snare/clap, choked hats & stereo tom fills |
| **5** | **Breakdown** | 33–40 | `⌥5` | Release crash & `FX Sweep` downlifter into hushed Sky Hall pad + shimmering sub-step `Bell Shimmer` counter-melody, with Warm Sub swelling in bars 37–40 |
| **6** | **Build** (#2) | 41–48 | `⌥6` | Same `Build` section + instance value `Sparkle Arp.ArpRate = ×2` and unshaped `Arp 32nd Lift` override + `M6 Gate Pump` rhythmic `Music Filter` trance-gate + `FX Sweep` riser + 4-bar festival snare build |
| **7** | **Drop** (Climax) | 49–56 | `⌥7` | Same `Drop` section + instance overrides adding velocity-halo octave-stacked `Hook Climax`, `Sparkle Arp.ArpRate = ×2`, silvery 8th-note `Climax Ride`, `Bell Shimmer`, full 8-bar `Euclidean(5,16)` Tech Perc, and 100% kit lane dynamics |
| **8** | **Outro** | 57–64 | `⌥8` | Graceful groove wind-down into dotted-8th ping-pong stereo delay & Sky Hall reverb trails dissolving cleanly to silence |

## 6 Project Macros (`M1–M6`)

| Macro | Mode | What It Shapes |
| --- | --- | --- |
| **M1 Filter Lift** | Automated (64-bar arc) | Sweeps `Supersaw`, `Anthem Lead`, and `Glass Arp` cutoffs + `Supersaw` resonance together across builds, drops, and breakdown |
| **M2 Drop Wash** | Automated (64-bar arc) | Swells `Chords`, `Lead`, and `EDM Kit` sends into `Hall` + `Echo` and lifts `Dotted 8th` feedback on build peaks, snapping razor-dry on both Drops |
| **M3 Kit Crisp** | Playable (`72%`) | Shapes `EDM Kit` master cutoff, `CH`/`OH` zone filters, and `Drum Punch` EQ air shelf |
| **M4 Bass Grit** | Playable (`45%`) | Sweeps `Sub Drive` filter cutoff, synth drive, and `Bass Drive` tape saturation & mix |
| **M5 Space Air** | Playable (`44%`) | Expands `Sky Hall` decay, damping, and room size alongside `Shimmer Bell` FM brilliance |
| **M6 Gate Pump** | Automated (Build #2) + playable | Engages the rhythmic `Gate Pulse` step-envelope `Music Filter` (inverted cutoff sweep + envelope depth + resonance) |

## How Simple Cells Create the Whole Track

- **One 4-bar `Harmony` node** (`0, -2, +2, -1` in F minor) drives `Pad Chords` (`Follow`), `Drop Stabs` (`Follow` + `Mask`), `Sparkle Arp` (`Arp(UpDown)` + `Shape`, with `ArpRate` pinned to `×2` on Build #2 and Climax), `Rolling Bass` (`NotesFromValues` + `RangeFold(36..48)` + `Shape`), and `Warm Sub` (`RangeFold(36..48)` + `Velocity`). Edit one chord degree in `Harmony` and every harmonic layer follows in lockstep!
- **MIT `Rack` `EDM Kit` + 7 Folded Lanes & Per-Note `Control` Locks:** 9 stereo-placed kit zones (`SD`, `CP`, `CH`, `OH`, `CR`, `RD`, `LT`, `HT`, `RS`) loaded from repo-relative MIT `../../factory-samples/edm-kit/` WAVs are sequenced across 7 focused lanes (`Crash`, `Snare`, `Clap`, `Hats`, `Open Hat`, `Ride`, `Rim`, folded to one instrument row in Arrange), with hi-hat choke group `1`, `Every(4)` stereo tom turnarounds (`HT → LT`), `Swing(0.14)` → `Chance(0.90)` hats, a 4-bar festival snare build (`Concat` + `Ratchet(2)` + `Shape(Crescendo)`), and per-note `Control` locks resolved via curated `panel_pins` pitching `SD` up an octave (`0 → +12 st`), sweeping `SD` cutoff (`4.2 → 18.5 kHz`), and panning `RS` rimshots across drops.
- **Dedicated `FX Sweep` Riser & Downlifter Lane (16 Lanes Folding to 9 Instruments):** A 3-voice unison mono-legato noise + fifth-detuned saw synth driven by `Build Riser` and `Drop Impact` nodes plus three 64-bar modulation arcs (`Sweep Cutoff Arc`, `Sweep Pitch Arc` sweeping `+24 st` up into drops and `-12 st` down on impact, and `Sweep Gain Arc`), sculpted with `Sweep Sculpt` EQ, sent into `Hall` + `Echo`, and sidechain-ducked off the `Kick` lane.
- **Studio Mixing & Mastering (20 FX Devices):** 8 sculpted Synth Racks (F1 Analog Kick, Tech Perc, Sub Drive, widened 5-voice `Supersaw`, octave-stacked 5-voice `Anthem Lead`, Glass Arp, Shimmer Bell, `FX Sweep`) + 1 multi-zone Kit `Rack` (`EDM Kit`) feeding 9 Audio channels → `Drums` (`Compressor` + `Drive(Tape)` + `Eq`) and `Music` (rhythmic `Filter` + `Compressor` + `Eq`) groups + `Echo` (`Delay(PingPong)` dotted-8th + `Eq`) and `Hall` (`Reverb` + `Eq`) returns + sculpted channel inserts (`Kick` `Kick Sculpt` Eq, `Bass` Drive+Eq, `Chords` Chorus+Eq, `Lead` Eq, `FX Sweep` `Sweep Sculpt` Eq) → `Master` (`Compressor` glue + `Eq` + `Limiter` at `-0.8 dBFS` ceiling), with 5 lane-triggered sidechain `Duck` envelopes off `Kick` and `Build Kick` (`Kick -> Music`, `Kick -> Bass`, `Kick -> Hall`, `Build Kick -> Music`, `Kick -> FX Sweep`). Run `--render-report` or `build-demo -- --analyze` to inspect loudness, stereo width, and bus telemetry.

## Explore Further

- **Screenshots:** [Arrange & Output](../../docs/screenshots/01-arrange.png) · [32-Bit Float Mixer](../../docs/screenshots/03-mixer.png) · [Anthem Lead Rack Panel](../../docs/screenshots/05-rack-panel.png) · [Jam HUD & Launchpad](../../docs/screenshots/09-jam-perform.png) · [Studio Light](../../docs/screenshots/10-studio-light.png)
- **User Guide:** [Quick Tour](../../docs/guide/01-quick-tour.md) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [Mixing, FX & Routing](../../docs/guide/04-mixing-fx-and-routing.md) · [Macros & Modulation](../../docs/guide/05-macros-and-modulation.md)
- See [LICENSE.md](LICENSE.md).
