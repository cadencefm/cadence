# Cadence

**A modeless, bimanual musical studio in one native binary — where synths, drum kits, studio effects, audio recording, and stage performance share one linked musical graph.**

Built on a native `wgpu` GPU canvas (`Metal` / `Vulkan` / `DX12`) with textureless `Slug` vector typography and a zero-allocation 32-bit float audio engine, Cadence keeps musical relationships connected instead of flattening them into copy-paste clips. Edit one chord in a progression and your pads, stabs, arpeggios, and bassline follow in lockstep while you ride macros, patch modular racks, and launch lane overrides on bar boundaries.

![Afterglow in Score, Material Rack and Output](screenshots/01-arrange.png)

---

## Quick Start

Requires a current stable Rust toolchain. macOS uses `Metal` + `CoreAudio` + `CoreMIDI`; Linux uses `Vulkan` + `ALSA` (`libasound2-dev`). Pass `--silent` to run without an audio device, or `--no-default-features` for headless CLI builds.

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence

# Flagship 64-bar melodic EDM showcase ("Afterglow")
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
- **Scriptable & Agent-Ready:** Clean edge-serialized JSON projects, external presets, portable bundles, deterministic WAV + parallel stem export (`--render`, `--stems`, `--render-kit`), clean-room ReBirth `.rbs` import (`--import-rbs`), a local `--ctl` Unix socket (`cadence ctl`), and a built-in stdio JSON-RPC 2.0 MCP server (`cadence mcp`).

---

## Explore the Documentation

- **[Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md)** — Flagship system baseline: 6 orthogonal systems, crate firewalls, subsystem boundaries, and compiler-enforced Rust contracts.
- **[Material Rack and Sound Rack](material-and-sound-racks.md)** — Design note on the two-axis composition/signal duality, control ownership, and Score/Rack workflow.
- **[Arrangement Space Spec](spec/arrangement-space.md)** — Addressable nodes, inline chains, layered sheets, and conductor/voice context inheritance.
- **[Material & Timing Spec](spec/material-and-timing.md)** — Pure domain model, authoritative bounds, mixed-meter `BarMap`, single-clock timeline, and 5-tier parameter precedence.
- **[DSP & Audio Engine Spec](spec/dsp-and-audio-engine.md)** — Pure `cadence-core::dsp` signal math, Unified Rack-as-Channel engine, 8 studio processors, PDC, and real-time audio invariants.
- **[Lenses & Interaction Spec](spec/lenses-and-interaction.md)** — Modeless Studio + Jam, BSP tiled Lenses, pointer/HitMap contract, dwell-free radials, Phrase Bloom, and composable overlays.
- **[Design System](spec/design-system.md)** — Visual language, quiet-structure hierarchy, `Slug` GPU text, `ui_scale` contract, widget anatomy, and `&Theme` token discipline.
- **[Protocols & Persistence Spec](spec/protocols.md)** — Edge disk codecs, `--script` / `--stdio` / `--ctl` / `cadence mcp` wire interfaces, takes, presets, bundles, and `.rbs` import.
- **[Verification & Testing](verification.md)** — Automated verification gates and contract test pyramid.
- **[User Guide](guide/)** — End-user chapters covering workflows, sound design, mixing, MIDI, takes, and CLI scripting.
