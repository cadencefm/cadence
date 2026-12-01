# Afterglow — Flagship Modern EDM Showcase

**64 unrolled bars · 128 BPM · F natural minor · 2:00 full arrangement**

*Afterglow* is Cadence's flagship composition on the Unified Musical Graph — showing how small polymorphic `Events` cells, `Transform` chains, `Section` `Δ` inheritance (`Hook Tease`, `Breakdown`, and `Outro` inheriting `Intro`; `Climax` inheriting `Drop`), non-linear `ScoreEdge` transitions (`VoltaPass` + `LoopBack`), a 9-zone `GroupScope::Kit` (`EDM Kit` referencing MIT `../../factory-samples/edm-kit/*.wav` with hi-hat choke group `1` and per-hit `locks`), 7 `GroupScope::Poly` synths, 6 multi-target `Macro`s (`M1..M6`), `SidechainTrig` kick ducking, and studio bus & mastering processors combine into a punchy, club-ready melodic EDM journey.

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
- Focus any `Notes`, `Curve`, or `Bus` node and press **`o`** (**Leaf Drawer**) to edit piano-roll spans, per-hit `locks`, automation curves, or 32-bit float console faders and GR meters inline (or press **`g` `b`** for the **Console Strip Drawer**).
- Press **`g` `m`** to open the **Macros Sheet**, or focus **`M1 Filter Lift`** through **`M6 Gate Pump`** and use **`e`** (**Sculpt radial**) or **`W`** (**Parameter Bind**) to ride and wire multi-target macro fan-outs in real time.
- Press **`;`** to toggle the **Jam HUD** and play chromatic or scale-degree melodies (`/` cycles chord voicings) into the focused `Poly` or `Kit` group.

## Score Roadmap (7 Section Nodes · 8 Unrolled Spans = 64 Bars)

`Build` loops back after `Breakdown` via `ScoreEdge::LoopBack { repeats: 1 }`, branching into `Drop` on pass 1 (`VoltaPass { pass: 1 }`) and surging into `Climax` with a 2-step pickup anacrusis on pass 2 (`VoltaPass { pass: 2, pickup_steps: 2 }`).

| Span | Section | Bars | Musical Arc |
| --- | --- | --- | --- |
| **1** | **Intro** | 1–8 | Chorused Fm7–Dbmaj7–Abmaj7–Eb `Supersaw` pad + dotted-8th `Sparkle Arp` + warm sub |
| **2** | **Hook Tease** `[Δ Intro]` | 9–16 | Swaps `Warm Sub` -> `Rolling Bass` and activates `Anthem Hook`, `Four Kick`, and `Tease Kit` |
| **3** | **Build** (pass 1/2) | 17–24 | `Build Riser` + `Riser Cutoff Arc`, 8th-note kick, 4-bar `Ratchet` festival snare build with per-hit pitch/cutoff `locks`, and `M1`/`M2` sweep |
| **4** | **Drop** (`Volta 1`) | 25–32 | Crash impact into sidechain-ducked `Drop Stabs`, `Anthem Hook`, `Rolling Bass`, choked `EDM Kit` hats, and `Every(2)` stereo tom turnarounds |
| **5** | **Breakdown** `[Δ Intro]` | 33–40 | Hushed `Sky Hall` pad + `Shimmer Bell` modal bar counter-melody (`ResonatorMode::Bar`) |
| **6** | **Build** (pass 2/2) | 41–48 | Re-enters `Build` via `LoopBack(1)` and launches into `Climax` with a 2-step pickup |
| **7** | **Climax** `[Δ Drop]` (`Volta 2`) | 49–56 | Inherits `Drop` via `Δ`, swaps `Anthem Hook` -> octave-stacked `Hook Climax`, pins `Arp` rate to `2×`, and activates `Climax Ride`, `Shimmer Bell`, and `Euclidean(5, 16)` rimshot |
| **8** | **Outro** `[Δ Intro]` | 57–64 | Gentle groove wind-down into dotted-8th ping-pong `Echo` and `Sky Hall` reverb tails |

## Six Multi-Target Project Macros (`M1`–`M6`)

| Macro | Role | Targets |
| --- | --- | --- |
| **`M1 Filter Lift`** | Section-pinned arc | `Supersaw`, `Anthem Lead`, and `Glass Arp` filter cutoffs + `Supersaw` resonance |
| **`M2 Drop Wash`** | Section-pinned arc | `WireParam` send levels into `Sky Hall` & `Echo` + `Dotted 8th Delay` feedback (snaps dry on Drops) |
| **`M3 Kit Crisp`** | Performance (`72%`) | `EDM Kit` `CH`/`OH` filters, `Supersaw` air filter, and `Drum Air EQ` high shelf |
| **`M4 Bass Grit`** | Section-pinned + live | `Sub Drive` filter cutoff and `Drive::Tape` saturation |
| **`M5 Space Air`** | Section-pinned + live | `Sky Hall` room size & decay + `Shimmer Bell` FM modulation `WireParam` depth |
| **`M6 Gate Pump`** | Section-pinned + live | Inverse cutoff sweep (`-0.42`) + simultaneous resonance lift (`+0.32`) on `Music Gate Filter` |

See [LICENSE.md](LICENSE.md).
