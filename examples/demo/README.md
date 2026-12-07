# Afterglow — Flagship Modern EDM Showcase

**64 unrolled bars · 128 BPM · F natural minor · 2:00 full arrangement**

*Afterglow* is Cadence's flagship composition on the Unified Musical Graph — showing how small polymorphic `Events` cells, `Transform` chains, `Section` `Δ` inheritance (`Hook Tease`, `Breakdown`, and `Outro` inheriting `Intro`; `Climax` inheriting `Drop`) with sub-section `ActivationSpec` windows and pass-2 overrides, non-linear `ScoreEdge` transitions (`VoltaPass` + `LoopBack`), a 9-pad stereo `Split` kit (`EDM Kit` referencing MIT `../../factory-samples/edm-kit/*.wav` with hi-hat choke group `1` and per-hit `Lock` sweeps), 8 `GroupScope::Poly` synths (`Kick`, `Perc`, `Bass`, `Chords`, `Lead`, `Arp`, `Bell`, `FX Sweep`), 6 multi-target `Macro`s (`M1..M6`) driven by 64-bar `CurveClock::Song` automation arcs, 5 `SidechainTrig` kick ducks, and 20 studio bus & mastering processors combine into a punchy, club-ready melodic EDM journey.

## Play, Inspect & Render

```sh
# Open Afterglow in Cadence
cargo run --release -- --project examples/demo/project.json

# Validate graph topology, sample readiness & unrolled 64-bar ScoreTimeline
cargo run --release -- --project examples/demo/project.json --check

# Render full 48 kHz stereo WAV
cargo run --release -- --project examples/demo/project.json --render afterglow.wav

# Rebuild project.json from the reproducible Rust builder & inspect 48 kHz section loudness
cargo run --release --example build-demo -- --analyze
```

Once open on the Unified Musical Graph:
- Press **`Space`** to play from Bar 1, or press **`c`** (**Cue radial**) to jump to **`Intro`**, **`Hook Tease`**, **`Build`**, **`Drop`**, **`Breakdown`**, **`Climax`**, or **`Outro`** on the next bar boundary.
- Use **`h` / `j` / `k` / `l`** to roam the **Compass Cluster** (**`Enter`** recenters on the focused satellite, **`f`** / **`f` `f`** invokes **Flash Jump**), or press **`g`** (**Go & Surfaces radial**) plus a section tag to jump directly to any `Section` node on the **Score Ribbon**.
- Focus any `Notes`, `Curve`, or `Bus` node and press **`o`** (**Leaf Drawer**) to edit piano-roll spans, per-hit `Lock` curves, 64-bar `Song` automation curves, or 32-bit float console faders and GR meters inline (or press **`g` `b`** for the **Console Strip Drawer**).
- Press **`g` `m`** to open the **Macros Sheet**, or focus **`M1 Filter Lift`** through **`M6 Gate Pump`** and use **`e`** (**Sculpt radial**) or **`W`** (**Parameter Bind**) to ride and wire multi-target macro fan-outs in real time.
- Press **`;`** to toggle the **Jam HUD** and play chromatic or scale-degree melodies (`/` cycles chord voicings) into the focused `Poly` or `Kit` group.

## Score Roadmap (7 Section Nodes · 8 Unrolled Spans = 64 Bars)

`Build` loops back after `Breakdown` via `ScoreEdge::LoopBack { repeats: 1 }`, branching into `Drop` on pass 1 (`VoltaPass { pass: 1 }`) and surging into `Climax` on pass 2 (`VoltaPass { pass: 2 }`). Within `Build`, pass-2 `ActivationSpec` overrides swap in unshaped `Arp 32nd Lift` (`ArpRate = ×2`) while `M6 Gate Pump` automates the rhythmic `Music Filter` trance-gate.

| Span | Section | Bars | Musical Arc |
| --- | --- | --- | --- |
| **1** | **Intro** | 1–8 | Quiet filtered Fm7–Dbmaj7–Abmaj7–Eb `Supersaw` pad (bars 1–4), then dotted-8th `Sparkle Arp` and `Warm Sub` enter at bar 5 |
| **2** | **Hook Tease** `[Δ Intro]` | 9–16 | Masked `Anthem Hook` enters over sculpted F1 `Club Kick`, `Rolling Bass`, and swung `EDM Kit` hats, rimshot & backbeat clap |
| **3** | **Build** (pass 1/2) | 17–24 | `FX Sweep` riser + `M1 Filter Lift` & `M2 Drop Wash` surge, driving 8th-note kick, 4-bar festival snare build (`0 → +12 st` pitch & `4.2 → 18.5 kHz` cutoff `Lock` sweeps), silencing chords & arp for the final half-bar breath |
| **4** | **Drop** (`Volta 1`) | 25–32 | `FX Sweep` downlifter + Crash impact into sidechain-ducked `Drop Stabs`, `Afterglow Hook`, `Rolling Bass`, choked `EDM Kit` hats, `Every(4)` stereo tom turnarounds, and `Euclidean(5, 16)` `Tech Perc` |
| **5** | **Breakdown** `[Δ Intro]` | 33–40 | Release crash & `FX Sweep` downlifter into hushed `Sky Hall` pad + sub-step `Bell Shimmer` FM counter-melody, with `Warm Sub` swelling in bars 37–40 |
| **6** | **Build** (pass 2/2) | 41–48 | Re-enters `Build` via `LoopBack(1)` with pass-2 `Arp 32nd Lift` (`ArpRate = ×2`) and `M6 Gate Pump` rhythmic `Music Filter` trance-gate |
| **7** | **Climax** `[Δ Drop]` (`Volta 2`) | 49–56 | Inherits `Drop` via `Δ`, swaps `Afterglow Hook` -> octave-stacked `Hook Climax`, pins `ArpRate = ×2`, and adds 8th-note `Climax Ride`, `Bell Shimmer`, and full 8-bar `Tech Perc` |
| **8** | **Outro** `[Δ Intro]` | 57–64 | Graceful groove wind-down over bars 57–60, then `Supersaw`, `Sparkle Arp`, and `Warm Sub` release into dotted-8th `Echo` and `Sky Hall` tails fading cleanly to silence |

## Six Multi-Target Project Macros (`M1`–`M6`)

| Macro | Role | Targets |
| --- | --- | --- |
| **`M1 Filter Lift`** | 64-bar `Song` arc | `Supersaw`, `Anthem Lead`, and `Glass Arp` filter cutoffs + `Supersaw` resonance |
| **`M2 Drop Wash`** | 64-bar `Song` arc | `WireParam` send levels (`Chords`, `Lead`, `EDM Kit Bus` into `Hall` & `Echo`) + `Dotted 8th` delay feedback (snaps dry on Drops) |
| **`M3 Kit Crisp`** | Performance (`72%`) | `EDM Kit Filter` cutoff, `CH`/`OH` pad filters, and `Drum Punch` EQ high shelf |
| **`M4 Bass Grit`** | Performance (`45%`) | `Sub Drive` filter cutoff & drive + `Bass Drive` tape drive & mix |
| **`M5 Space Air`** | Performance (`44%`) | `Sky Hall` decay, damping, & room size + `Shimmer Bell` FM modulation `WireParam` depth |
| **`M6 Gate Pump`** | 64-bar `Song` arc (Build #2) + live | Rhythmic `Gate Pulse` step-envelope `Music Filter` (inverse cutoff sweep, envelope depth, and resonance) |

See [LICENSE.md](LICENSE.md).
