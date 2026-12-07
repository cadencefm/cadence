# Glass Cathedral — Modal Cross-Port & Mixed-Meter Showcase

**32 bars (544 steps across 4/4 & 5/4) · 108 BPM · D Dorian · ~1:16**

*Glass Cathedral* showcases Cadence's contemplative, generative, and cross-port modular capabilities on the Unified Musical Graph — built from 100% pure synthesis (`ResonatorMode::{Bell, Bar, String}` + chorused unison pads), **cross-port synthesis** where independent melodic `Notes` (`PitchCv`) and polymetric `Euclidean` rhythms (`TrigIn`) converge on the same modal `Poly` voice, mixed-meter `Section` overrides (`5/4` on `Refraction` and `Resonance`), playable `Macro`s (`M1..M4`), and lush spatial DSP (`Chorus`, `5/16` ping-pong `Delay`, `5.8s` `Reverb`, surgical `Eq`, and a 4-stage `Master` chain).

## Play, Inspect & Render

```sh
# Open in Cadence
cargo run --release -- --project examples/glass-cathedral/project.json

# Render full 48 kHz stereo WAV
cargo run --release -- --project examples/glass-cathedral/project.json --render glass-cathedral.wav

# Rebuild project.json from the reproducible Rust builder & inspect 48 kHz audio metrics
cargo run --release --example build-glass-cathedral -- --analyze
```

Once open:
- Press **`Space`** to play from Bar 1, or press **`c`** (**Cue radial**) to cue **`Nave`**, **`Refraction`** (`5/4`), **`Resonance`** (`5/4`), or **`Stillness`** (`4/4`) on the next bar boundary.
- Use **`h` / `j` / `k` / `l`** and **`Enter`** (or **`f`** **Flash Jump**) in the **Compass Cluster** on **`Glass Marimba`** or **`Crystal Chimes`** to inspect the cross-port wiring: pitched `Follow` streams feed `PitchCv` while coprime `Euclidean(5, 11)` and `Euclidean(7, 16)` generators fire `TrigIn` independently!
- Press **`o`** (**Leaf Drawer**) on **`Cathedral Harmony`**, **`Tap`**, **`Cathedral`**, or **`Master`** to inspect harmonic curves and studio bus metering, or press **`;`** (**Jam HUD**) to play live Dorian modal voicings into the cathedral vault.

## Musical Structure (4 Sections = 32 Bars / 544 Steps)

| Section | Bars | Meter | Musical Arc |
| --- | --- | --- | --- |
| **1. Nave** | 1–8 | `4/4` | Chorused D-Dorian 9th `Cathedral Pad` opens inside the stone vault with bowed `String` `Warm Cello` drone and cross-port `Glass Marimba` (`PitchCv` × `Euclidean(5, 11)` `TrigIn`) |
| **2. Refraction** | 9–16 | `5/4` | Meter expands to `5/4` (20 steps/bar); `Crystal Chimes` (`ResonatorMode::Bell`) and soft modal pulse enter |
| **3. Resonance** `[Δ Refraction]` | 17–24 | `5/4` | Inherits `Refraction` via `Δ`, adds cascading `Triplet Rain` (`Arp` + `Stretch`), and peaks `M1 Vault Bloom` & `5/16` delay throws |
| **4. Stillness** `[Δ Nave]` | 25–32 | `4/4` | Returns to `4/4`, receding gracefully into `Cathedral Pad` + `Warm Cello` dissolving into the `5.8s` reverb tail |

## Macros & Spatial Processing

- **`M1 Vault Bloom`** — Section-pinned arc opening `Cathedral Pad` filter cutoff, `Vault Verb` room decay, and spatial `WireParam` sends.
- **`M2 Glass Shimmer`** — Shapes modal `brightness` and silk filter cutoffs across `Glass Marimba` (`Bar`) and `Crystal Chimes` (`Bell`).
- **`M3 Echo Orbit`** — Controls `Tap 5/16` ping-pong delay feedback and send depth.
- **`M4 Cello Depth`** — Shapes `Warm Cello` (`ResonatorMode::String`) body damping and warm low-pass contour.

See [LICENSE.md](LICENSE.md).
