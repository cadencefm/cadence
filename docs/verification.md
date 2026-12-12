# Verification & Testing Architecture

Cadence enforces audio determinism, real-time safety, pure controller hermeticity, and GPU rendering correctness through automated CI gates (`.github/workflows/ci.yml` across Linux and macOS) and a 4-layer DSP/engine contract pyramid. Contributor rules live in [CONTRIBUTING.md](https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md) and [ARCHITECTURE.md](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md).

> **Related specifications:** [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Arrangement Space](spec/arrangement-space.md) · [Material & Timing](spec/material-and-timing.md) · [DSP & Audio Engine](spec/dsp-and-audio-engine.md) · [Lenses & Interaction](spec/lenses-and-interaction.md) · [Design System](spec/design-system.md) · [Protocols & Persistence](spec/protocols.md)

---

## 1. Compiler Guarantees Before Tests

Structural invariants — crate dependency firewalls, zero `serde` inside core/engine/app/gui, parse-don't-validate domain types, private clip/color constructors, cohesive traits, and exhaustive enum matching — are enforced by **Cargo and `rustc`** rather than fragile source-parsing meta-tests (see [ARCHITECTURE.md §4](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md)).

## 2. Mandatory Automated Verification Gates

| # | Gate Command | What It Verifies |
| :--- | :--- | :--- |
| 1 | `cargo fmt --all -- --check` | Uniform formatting across all crates, tests, and examples |
| 2 | `cargo clippy --workspace --all-targets -- -D warnings` | Zero lint warnings across default features (`audio`, `midi`, `gui`, `rbs`) |
| 3 | `cargo clippy --no-default-features --all-targets -- -D warnings` | Zero lint warnings in minimal headless configuration |
| 4 | `cargo test -p cadence-engine --lib` | Debug stack safety (heap-boxed engine, voice pool, router, scratch, and active effects), `CheckedAllocator` zero-RT-allocation/drop proofs, and engine/routing contracts |
| 5 | `cargo test --workspace` | Full workspace unit, integration, protocol, and headless Metal/Vulkan GPU suites |
| 6 | `cargo test --profile release-fast --no-default-features --test audio_invariants` | Release-mode determinism, offline-vs-real-time parity, pan/limiter/headroom laws, mixed-meter & sub-step timing, asset portability, and showcase signal hygiene |
| 7 | Visual PNG inspection *(on GUI edits)* | Visual review of headless Metal/Vulkan PNG renders across **`85%`, `100%`, and `150%` `ui_scale`** and both dark (`MidnightNeon` / `CadenceDark`) and light (`StudioLight`) themes per [Design System](spec/design-system.md) |

---

Set `CADENCE_DUMP_GPU_DIR` to a fresh directory for visual verification. The GPU and Slug suites require an available adapter when captures are requested. Without a capture request they can skip rendering on a machine without an adapter. Check the exported images at each scale before reporting visual coverage.

## 3. DSP & Audio Engine Contract Pyramid

Core audio verification is deliberately decoupled from demo projects so new processors, operating modes, or routing topologies cannot slip past default patches:

1. **Exhaustive `StereoEffect` Contract Matrix (`crates/core/src/dsp/contract_tests.rs`):**
   - Exhaustive `match` factory over every processor kind and mode using non-neutral parameter pairs across `48 kHz` and `96 kHz`.
   - Verifies frame-vs-block parity across active/bypass/un-bypass and odd block sizes, silent-sleep equivalence (`is_quiet` + `advance_silent_frames` under concurrent parameter mutations), reset determinism, non-finite/hot input hygiene, and dynamics GR parity.
2. **Exhaustive Modular Voice & Rack Contract Matrix (`crates/engine/src/modular_voice/tests.rs`):**
   - Synthetic racks covering every module kind, filter/drive/loop/voice/resonator mode, and `z-1` 1-sample feedback path.
   - Verifies block-vs-frame parity, zero RT heap operations, runaway feedback stability, and complete post-gate tail retirement.
3. **Synthetic Engine Rig & Sleeping-vs-Awake Oracle (`crates/engine/`):**
   - Self-contained multi-bar synthetic rig exercising all 8 non-neutral studio processors, chained bus routing, parallel sends, sidechain ducking, chained PDC, sleeping channels under continuous automation, fractional sub-step offsets, drum choke groups, mono legato, per-note `Control` locks, and off-RT hot-swaps.
   - Verifies arbitrary block-size parity (`1..512`), `CheckedAllocator` zero-RT-allocation/drop proofs, deterministic parallel stem exports, transport-step preservation across device reconfigures, and sleeping-vs-awake output/meter parity.
4. **Showcase Signal Hygiene & Mixed-Meter Timing (`tests/audio_invariants.rs`):**
   - Validates all canonical showcase compositions (*Meridian*, *Afterglow*, *Shared Ground*, *Midnight Pulse*, *Iron Circuit*, *Glass Cathedral*, *Fivefold Live* song + take, and *Signal Garden*) for schema validity, repo-relative asset portability, finite audible levels, zero digital clipping (`!clipped` and `0` full-scale samples), bounded DC offset, and clean tail decay, plus sample-accurate mixed-meter and fractional sub-step timing.

---

## 4. Core, Controller, Protocol & GPU Suites

- **Pure Core & Edge Codecs (`crates/core/`, `crates/formats/`):** Domain validation and parse-don't-validate boundaries, `Node` DAG evaluation & `BarMap` meter mapping, 5-tier parameter resolution, sample-rate-invariant DSP unit suites (`44.1 / 48 / 96 / 192 kHz`), RIFF metadata codecs, crash-safe `.take.jsonl` journals, bounded I/O, and clean-room `.rbs` import (`tests/rbs_import.rs`).
- **Pure Headless Controller (`crates/app/`):** Hermetic in-memory testing via `MemoryHostIo` (zero disk, `$HOME`, private `./samples/`, audio, MIDI, or GPU reliance) verifying declarative keymap collision freedom, BSP Lens tiling, `Follow`/`Pin`, zero-modal creation, composable overlays, revision-guarded `PreviewSession` rollback, confirm guards, MIDI learn/recording, and take workflows.
- **Host Protocols, `--ctl`, MCP & CLI (`tests/integration.rs`):** Bounded `--script`/`--stdio`/`--ctl`/`cadence mcp` dispatch (`state`, `meters`, `keys`, `pointer`, `screenshot`, `action`, `listen`), optimistic revision guards, 24-bit recording, `--key-script`, `--check`, `--render`, `--stems`, `--render-kit`, `--import`, and `--recover`.
- **Headless Metal/Vulkan GPU Suite (`crates/gui/tests/`):** Renders `FrameView`s through pooled `HeadlessGpu` across all 3 themes and `85%`/`100%`/`150%` `ui_scale`, verifying 100% textureless `Slug` vector typography (zero `.notdef` glyphs), co-emitted `HitMap` pointer dispatch, drag gestures, dwell-free radials, unified Rack & Mixer rendering, shared `cable_graph` rendering, and balanced `DisplayList` clipping.

## 5. Musical workflow verification

Record the commit, platform, build options, device, fixture and observed result with each check. Distinguish actual live playback from an offline render, hardware from simulated input and opening a command from completing its workflow. A passing controller test cannot establish how readily a musician can reach an action.

| Exercise | Observable result |
| --- | --- |
| First session | From a clean checkout with Git LFS assets, start Material Sketch with isolated preferences, play it and find the Bank, a source and its instrument. From Moving, follow Moving Lead to Harmony, find Bass notes as another consumer, then return to the same occurrence. Check the return trip after pinning and maximizing a tile. Create a phrase from an empty project through the GUI, edit several notes together, undo, save and reopen it. |
| Shared material | In Afterglow, pin Chord Cell through Arp Shimmer and select Lush Pad in Score. Follow the respective Sound Rack links to Glass Arp and Supersaw. Return to the same step and visit. Check a visit edit against the other Build and undo. |
| Timing | Compare a 14-step phrase against a 16-step bar. Check reversed and scaled readers, an offset branch, a pickup and explicit Silence against the evaluated events. |
| Performance | Stage a launch at a cycle boundary, record a take, reopen and replay it. Compare the chosen [kept intervals](spec/material-and-timing.md#keeping-a-performance) with replay, including a change inside a bar. Check cancellation, undo and recovery after a failed save. |
| Audio and control | Verify device status, output and input monitoring, MIDI Learn, release on loss of input, and the distinction between a ride and a written value. Render a demo and its stems, reopen a bundle away from its original assets and compare the audible result. |
| Remote operation | Use an explicit socket in an isolated session. Verify the project and revision, execute an edit and reject a stale request. Compare state, rendered frame, speaker tap and a render of the corresponding passage. |
