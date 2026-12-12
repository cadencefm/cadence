# Cadence

**Write a phrase, turn it into several parts and play those parts together.**

Cadence keeps the connections between notes, rhythms, automation and instruments editable. Pick a phrase on the Score, follow it through the Material Rack, then open the Sound Rack to change the instrument. Pin a view to compare two passages while the song plays.

**[Play Meridian in the interactive score](spec/arrangement-space-figure.html)**. Hear one chord feed two instruments, a melody arrive early and a live launch take over for three bars. Pause to trace any part back to its sources.

**[Make your own 909 kit](guide/03-instruments-and-assets.md#make-your-own-909-kit)**. Change the kick's decay in the factory source. Hear your edit through a live synth and a sampler playing the same groove.

![Afterglow in Score, Material Rack and Output](screenshots/01-arrange.png)

---

## Quick Start

> **Before upgrading**, check [project compatibility](guide/01-quick-tour.md#project-compatibility). The v0.3.1 development build uses project format 3.

Install stable Rust, Git and [Git LFS](https://git-lfs.com/) for the factory audio. On Linux, install Vulkan support and the ALSA development tools (`libasound2-dev` and `pkg-config` on Debian or Ubuntu).

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence
git lfs install --local
git lfs pull
cargo run --release
```

This opens **Material Sketch**, a self-contained song. Press `Space` to hear it. Follow the [Quick Tour](guide/01-quick-tour.md) to trace the lead instrument and try the Lead lane’s two launch slots in Bank (`G` → `W`). Use `cargo run --release -- --silent` to explore without an audio device.

### Choose another starting point

Run one of these commands from the repository root. The screenshot above shows **Afterglow**.

```sh
# Afterglow
cargo run --release -- --project examples/demo/project.json

# 32-bar arrangement-space showcase ("Shared Ground")
cargo run --release -- --project examples/shared-ground/project.json

# 32-bar harmonic minor groove showcase ("Midnight Pulse")
cargo run --release -- --project examples/midnight-pulse/project.json

# 48-bar Acid Electro & hardware groovebox showcase ("Iron Circuit")
cargo run --release -- --project examples/iron-circuit/project.json

# 32-bar generative ambient / IDM showcase ("Glass Cathedral")
cargo run --release -- --project examples/glass-cathedral/project.json

# Performance set & replayable take ("Fivefold Live")
cargo run --release -- --project examples/fivefold-live/project.json

# Start from a blank canvas
cargo run --release -- --empty
```

---

## Core Capabilities

- **Two-Axis Material Rack & Sound Rack Lenses:** Freely tiled, dockable, pinnable Lenses (**`Score`**, **`Material Rack`**, **`Sound Rack`**, **`Mixer`**, **`Map`**) pairing direct pointer manipulation with stationary left-hand verbs, dwell-free capsule radials (`Right-Click` / `Q`/`G`/`T`/`V`/`Z`), `Trace step` provenance, Score `Compare`, opt-in `Phrase Bloom`, zero-modal creation, and the Action Palette (`` ` `` / `Cmd+K`).
- **Unified Rack-as-Channel Architecture:** Every instrument, bus, return, and Master is a modular `Rack` terminating in an `Out` console strip — combining 11 voice modules, 8 zero-alloc studio FX processors, bipolar attenuverter cables with `z-1` feedback, multi-zone drum kits with choke groups, and chained PDC in one unified graph.
- **Arrangement Space, Retained Node Algebra & Mixed Meters:** Addressable `Node`s (5 source generators, live `Variation`s, and 18 composable `TransformOp`s with inline unnamed chains), layered sheets (`Song → Section → Instance → Live`), fractional sub-step timing (`offset ∈ [0.0, 1.0)`), and song/per-section `Time Signature` with proportional `BarMap` bar rulers and compound `/8` beat grouping.
- **32-Bit Float Headroom, Live Performance & Capture:** Unclipped 32-bit float audio with `+6 dB` fader headroom, quantized lane launching (`Bank` & `Jam`), staging, armed crash-safe `.take.jsonl` journals, 24-bit WAV audio recording directly into samplers, undoable offline WAV edits, and 1-key MIDI Learn (`M`) with bi-directional controller feedback.
- **Scripting and remote control.** Render WAVs and stems (`--render`, `--stems`), build a sample kit (`--render-kit`), or import a ReBirth `.rbs` song (`--import`). Control a live session over a local Unix socket using [`cadence ctl` or `cadence mcp`](guide/08-cli-scripting-and-live-ctl.md).

---

## Explore the Documentation

- **[Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md)** — Flagship system baseline: 6 orthogonal systems, crate firewalls, subsystem boundaries, and compiler-enforced Rust contracts.
- **[Arrangement Space](spec/arrangement-space.md)** — How the [Material Rack and Sound Rack](spec/arrangement-space.md#material-rack-and-sound-rack) meet on the Score, how sections repeat and where edits take effect.
- **[Material & Timing Spec](spec/material-and-timing.md)** — Pure domain model, authoritative bounds, mixed-meter `BarMap`, single-clock timeline, and 5-tier parameter precedence.
- **[DSP & Audio Engine Spec](spec/dsp-and-audio-engine.md)** — Pure `cadence-core::dsp` signal math, Unified Rack-as-Channel engine, 8 studio processors, PDC, and real-time audio invariants.
- **[Lenses & Interaction Spec](spec/lenses-and-interaction.md)** — Modeless Studio + Jam, BSP tiled Lenses, pointer/HitMap contract, dwell-free radials, Phrase Bloom, and composable overlays.
- **[Design System](spec/design-system.md)** — Visual language, quiet-structure hierarchy, `Slug` GPU text, `ui_scale` contract, widget anatomy, and `&Theme` token discipline.
- **[Protocols & Persistence Spec](spec/protocols.md)** — Edge disk codecs, `--script` / `--stdio` / `--ctl` / `cadence mcp` wire interfaces, takes, presets, bundles, and `.rbs` import.
- **[Verification & Testing](verification.md)** — Automated verification gates and contract test pyramid.
- **[User Guide](guide/)** — End-user chapters covering workflows, sound design, mixing, MIDI, takes, and CLI scripting.
