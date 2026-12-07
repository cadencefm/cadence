# Glass Cathedral — Generative Ambient & Polymetric Showcase

**32 bars (512 steps in 4/4) · 108 BPM · D Dorian · ~1:11**

*Glass Cathedral* highlights Cadence's contemplative, polymetric generative side on the Unified Musical Graph — built from 100% pure synthesis across 6 `Poly` voice instruments (`Cathedral Pad`, `Glass Marimba`, `Crystal Chime`, `Warm Cello`, `Soft Pulse`, and `Micro Click`), retained pattern algebra, playable ambient `Macro`s (`M1..M4`), automated spatial `Send` swells, and lush native DSP (`Chorus`, polymetric `5/16` ping-pong `Delay`, `5.8s` `Reverb`, surgical `Eq`, and a 4-stage `Master` bus chain).

## Play, Inspect & Render

```sh
# Open in Cadence
cargo run --release -- --project examples/glass-cathedral/project.json

# Render full 48 kHz stereo WAV
cargo run --release -- --project examples/glass-cathedral/project.json --render glass-cathedral.wav

# Rebuild project.json from the reproducible Rust builder & inspect 48 kHz section dynamics
cargo run --release --example build-glass-cathedral -- --analyze
```

Once open:
- Press **`Space`** to play from Bar 1, or press **`c`** (**Cue radial**) to cue **`Nave`**, **`Refraction`**, **`Resonance`**, or **`Stillness`** on the next bar boundary.
- Use **`h` / `j` / `k` / `l`** and **`Enter`** (or **`f`** **Flash Jump**) in the **Compass Cluster** to inspect the `Poly` voice groups, `Micro` percussion submix, `Tap` (`5/16`) and `Cathedral` (`5.8s`) returns, and `Master` bus inserts.
- Press **`o`** (**Leaf Drawer**) on **`Cathedral Harmony`**, **`Cathedral Bells`**, **`Glass Phasing`**, or **`Triplet Rain`** to inspect harmonic curves, sub-step chime timings, and polymetric generators, or press **`;`** (**Jam HUD**) to play live Dorian voicings into the cathedral vault.

## Musical Structure (4 Sections × 8 Bars = 32 Bars)

| Section | Bars | Musical Arc |
| --- | --- | --- |
| **1. Nave** | 1–8 | Chorused D-Dorian 9th `Cathedral Pad` opens inside the stone vault; mono legato `Warm Cello` drone & 7×11 `Glass Marimba` canon enter at Bar 5 |
| **2. Refraction** | 9–16 | Celesta-voiced `Crystal Chime` bells (`Cathedral Bells`) enter on the right; `Euclidean(5, 16)` `Soft Pulse` & swung `Micro Click` dust arrive at Bar 13 |
| **3. Resonance** | 17–24 | `Glass Phasing` shifts into cascading `Triplet Rain` (`3/2` random arp); `M1 Vault Bloom` peaks with breathing `5/16` delay swells |
| **4. Stillness** | 25–32 | Layers recede gracefully into `Cathedral Pad` + `Warm Cello`; `Pad -> Cathedral` blooms on Bar 31 and Bar 32 dissolves naturally into the `5.8s` reverb tail |

## Playable Macros & Automated Spatial Sends

| Control | Automation | Targets |
| --- | --- | --- |
| **`M1 Vault Bloom`** | Automated 32-bar ramp (`0.24 → 0.86 → 0.10`) | `Cathedral Pad` cutoff (`340–3200 Hz`), `Chimes -> Cathedral` (`0.36–0.78`), `Glass -> Cathedral` (`0.32–0.68`), `Vault Verb` damping (`2100–3900 Hz`) |
| **`M2 Glass Shimmer`** | Performance macro (rests at `0.50`) | `Glass Marimba` cutoff (`1150–4600 Hz`), `Crystal Chime` cutoff (`1050–4200 Hz`), `Glass Silk` & `Chime Silk` high shelves |
| **`M3 Echo Orbit`** | Performance macro (rests at `0.50`) | `Tap 5/16` feedback (`0.22–0.72`), `Tap` return gain trim (`0.42–0.92`), `Tap HPF` high shelf (`-4.0..0.0 dB`) |
| **`M4 Cello Depth`** | Performance macro (rests at `0.50`) | `Warm Cello` cutoff (`240–1400 Hz`), `SubLevel` (`0.18–0.66`), `Cello Warm` low shelf (`-1.0..+4.0 dB`) |
| **`Glass Tap Swell`** | Automated 8-bar `WireParam` ramp (`0.34–0.66`) | `Glass -> Tap` `5/16` delay send blooms organically at 4-bar and 8-bar harmonic cadences |
| **`Pad Vault Swell`** | Automated 32-bar `WireParam` ramp (`0.50–0.74`) | `Pad -> Cathedral` reverb send opens gently across the song and floats the final Bar 31 chord into Bar 32 stillness |

## Key Generative Techniques

- **Polymetric Phasing (`7-step seeded melody` × `Euclidean(5, 11)`):** A 7-step seeded melody paired with an 11-step Euclidean rhythm creates a 77-step evolving glass marimba canon, mirrored every 3rd cycle via **`Every(3, GlassStream, Reverse(GlassStream))`**.
- **Triplet Rain (`Stretch(2/3)` over `Arp(Random)`):** A random arpeggiator sampling sustained D-Dorian 9th chords (`Dm9 → G13 → Cmaj7 → Am7`) is time-compressed `3:2` into floating triplet raindrops, transposed `+12 st` and scaled to `52%` velocity in its transform chain.
- **Dedicated Celesta-Voiced Chimes (`Cathedral Bells`):** Sub-step `NoteSpan` flourishes (half-step pairs and triplet triad arpeggiations) play through `Crystal Chime` panned right (`+0.32`) against `Glass Marimba` panned left (`-0.18`).
- **Grounded Cello & Micro-Percussion:** `Fold(36..48)` keeps the mono legato `Warm Cello` locked in `C2..C3`, paired with an `Euclidean(5, 16)` warm `D2` `Soft Pulse` and `Swing(0.22)` → `Chance(0.36)` bandpass `Micro Click` summed into the `Micro` group bus.

## Studio Mix & Mastering Chain

- **Spatial Returns:** `Tap` (`5/16` ping-pong `Delay` + `260 Hz` HPF / gentle `3.2 kHz` & high-shelf taming) and `Cathedral` (`5.8s` `Vault Verb`, `3200 Hz` damping + `190 Hz` HPF).
- **Master Bus (4 Owned Inserts):** `Tape Warmth` (`Drive(Tape)`) → `Cathedral Glue` (`Compressor`) → `Master Tone` (`Eq`, `26 Hz` HPF, gentle low warmth & `3.2 kHz` silk dip) → `Master Limiter` (`-1.5 dBFS` ceiling).

See [LICENSE.md](LICENSE.md).
