# Verification & Testing Architecture

Cadence enforces audio determinism, real-time safety, pure controller hermeticity, and GPU rendering correctness through automated CI gates (`.github/workflows/ci.yml` across Linux and macOS) and a 4-layer DSP/engine contract pyramid. Contributor rules live in [CONTRIBUTING.md](https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md).

> **Related specifications:** [Unified Graph Model](spec/graph-model.md) · [Workspace & Interaction](spec/workspace-and-interaction.md) · [DSP & Audio Engine](spec/dsp-and-audio-engine.md) · [Protocols & Persistence](spec/protocols.md)

---

## 1. Mandatory Automated Verification Gates

| # | Gate Command | What It Verifies |
| --- | --- | --- |
| 1 | `cargo fmt --all -- --check` | Uniform formatting across all crates, tests, and examples |
| 2 | `cargo clippy --workspace --all-targets -- -D warnings` | Zero lint warnings across default features (`audio`, `midi`, `gui`, `rbs`) |
| 3 | `cargo clippy --no-default-features --all-targets -- -D warnings` | Zero lint warnings in minimal headless configuration |
| 4 | `cargo test -p cadence-engine --lib` | Debug stack safety (heap-boxed `MixerEngine`, `MixerBlockScratch`, `VoiceBlockOut`, `Engine`, `Shared`, `Box<ModularVoice>`, `Box<ActiveEffect>`), `CheckedAllocator` zero-RT-allocation/drop proofs, and engine/mixer contracts |
| 5 | `cargo test --workspace` | Full workspace suite: `Project` (`PROJECT_VERSION = 1`) open-modular graph / `960 PPQ` / nonlinear `walk_score` / `ActivationSpec` / `Variation` / `ParamKey` core tests, 12-layer scoped router & Starfield/Lens/Radial/Provenance controller tests, `cadence-formats` `.rbs` import, pure `MemoryHostIo`, CLI / `--ctl` / `cadence mcp`, and headless Metal/Vulkan Slug GPU + pointer hit-dispatch suites |
| 6 | `cargo test --release --test audio_invariants` | Release-mode determinism, offline-vs-real-time parity, pan/limiter/headroom laws, mixed-meter & sub-step timing, asset portability, and showcase signal hygiene |
| 7 | Visual PNG inspection *(on GUI edits)* | Visual review of regenerated headless Metal/Vulkan PNG renders (`crates/gui/tests/gpu_starfield.rs` and `tools/render_docs_screenshots.rs`) |

---

## 2. DSP & Audio Engine Contract Pyramid

Core audio verification is deliberately decoupled from demo projects so new effects, operating modes, or routing topologies cannot slip past default/neutral patches:

1. **Exhaustive `StereoEffect` Contract Matrix (`crates/core/src/dsp/contract_tests.rs`):**
   - Compile-time exhaustive `match` factory over `EffectKindTag::ALL`, `FilterMode::ALL` (static + clocked rhythmic envelope), `DriveMode::ALL`, and `DelayMode::ALL` using non-neutral `(PresetA, PresetB)` parameter pairs across `48 kHz` and `96 kHz`.
   - Verifies six universal invariants for every entry: 0-ULP frame-vs-block parity across active/bypass/idle-bypass/un-bypass and odd block sizes, silent-sleep equivalence (`is_quiet` + `advance_silent_frames` under concurrent parameter mutations), bypass-idle parameter-mutation equivalence, reset determinism, non-finite/hot input hygiene, and dynamics gain-reduction parity.
2. **Exhaustive `ModularVoice` Contract Matrix (`crates/engine/src/modular_voice/tests.rs`):**
   - Synthetic voice sub-graphs covering every `ModuleKindTag::ALL`, `FilterMode::ALL`, `DriveMode::ALL`, `SampleLoopMode::ALL`, `VoiceMode::ALL`, `ResonatorMode::ALL`, and `z-1` 1-sample feedback path.
   - Verifies `render_block` vs `next_frame` 0-ULP parity, zero RT heap operations, runaway feedback stability, and post-VCA tail retirement.
3. **Synthetic Kitchen-Sink Engine Rig & Sleeping-vs-Awake Oracle (`crates/engine/src/test_fixtures.rs`, `audio/tests.rs`, `mix_engine/tests.rs`):**
   - Self-contained 4-bar synthetic rig exercising all 8 non-neutral effects, chained `Bus -> Bus` routing, multi-Return aux sends (pre/post-fader), parallel + send + sidechain-duck PDC, muted channels with active pre-insert metering, late-entering `Chorus` & clocked `Filter` groove channels sleeping across bars under continuous automation, rational `960 PPQ` sub-step offsets, drum choke groups, mono legato, per-note `NoteSpan.locks`, and real-time effect hot-swaps.
   - Verifies arbitrary block-size parity (`1..512`), `CheckedAllocator` zero-RT-allocation/drop proofs across `Engine::render_block`, `MixerEngine::{process_block, adopt_prepared}`, and rapid coalesced project swaps, deterministic parallel stem exports, transport-step preservation across `reconfigure_device`, real lock-free stereo correlation & L/R RMS metering, and a **Sleeping-vs-Awake Oracle** comparing full channel sleeping against an always-awake engine across audio, channel meters, and dynamics GR stats.
4. **Showcase Signal Hygiene & Mixed-Meter Timing (`tests/audio_invariants.rs`):**
   - Validates the canonical showcase compositions ([Afterglow](https://github.com/cadencefm/cadence/blob/main/examples/demo/README.md), [Shared Ground](https://github.com/cadencefm/cadence/blob/main/examples/shared-ground/README.md), [Midnight Pulse](https://github.com/cadencefm/cadence/blob/main/examples/midnight-pulse/project.json), [Iron Circuit](https://github.com/cadencefm/cadence/blob/main/examples/iron-circuit/README.md), [Glass Cathedral](https://github.com/cadencefm/cadence/blob/main/examples/glass-cathedral/README.md), [Fivefold Live](https://github.com/cadencefm/cadence/blob/main/examples/fivefold-live/README.md), and [Signal Garden](https://github.com/cadencefm/cadence/blob/main/examples/material-lab/README.md)) for `PROJECT_VERSION = 1` schema validity, repo-relative asset portability, finite audible levels, zero digital clipping (`!ch.clipped` and `0` full-scale samples — internal 32-bit float bus headroom is allowed), bounded DC offset (`|DC| < 0.005`), and clean tail decay.
   - Verifies multi-section mixed-meter `BarMap` spans and exact sample-accurate fractional sub-step transient timing in rendered PCM.

---

## 3. Core, Controller, Protocol & GPU Suites

- **Pure Core & Formats (`crates/core`, `crates/formats`):** `PROJECT_VERSION = 1` open-modular graph validation (`ProjectGraph`, `NodeBody` incl. `Split`/`Variation`/`Bus`, `SmartWire` payloads `Signal`/`Events`/`Score`/`Activate(ActivationSpec)`, `Group` with `GroupKind`/`GroupScope`/`GroupOutputStage`), rational `960 PPQ` `NoteSpan` & `BarMap` evaluation, nonlinear `walk_score`, `ParamSpec` / `ParamKey` SPOT, `SubgraphPreset` validation, sample-rate-invariant DSP suites (`44.1 / 48 / 96 / 192 kHz`), RIFF `inst`/`smpl`/`cue `/`labl` codecs, crash-safe `.take.jsonl` journals, bounded I/O (`store::read_bounded`), and clean-room `.rbs` import (`tests/rbs_import.rs`).
- **Pure Controller & Workflows (`crates/app/tests/`):** Hermetic in-memory testing via `HostIo` / `MemoryHostIo` (zero host `$HOME` or private `./samples/` reliance, zero audio/MIDI/GPU link scope) verifying the 12-layer scoped `router/`, Starfield 6-column layout & DoF wiring, `ConductorOrbit` arc-window handles & section stepping, living `FoldedGroup` cards & dashed Group halos, 3 Corner Moons (`Alt+1..3` incl. Tonnetz live preview), in-graph `Mix Focus [X]`, Macro Performance Radial (`g m`), Inline Event Provenance (`C`), 9 graphic Lenses, Radials, Sheets, File Hub, and Preset/Groove browsers.
- **Host Protocols, MCP, Audio Recording & CLI (`tests/integration.rs`, `tests/architecture_invariants.rs`):** Unix `--ctl` socket (`0o600`, `SUN_LEN` fallback, `state`/`meters`/`keys`/`pointer`/`screenshot`/`action`/`listen`, optimistic revision guards), stdio `cadence mcp` JSON-RPC 2.0 server, 24-bit WAV recording, hybrid `--key-script` sessions, `--script`, `--stdio`, `--check`, `--render`, `--stems`, `--render-kit`, `--import`, `--recover`, and workspace architecture invariants (command-chord reachability, zero hardcoded RGBA outside `theme.rs`, pure graphic Lenses).
- **Headless Metal/Vulkan Slug GPU & Pointer Suites (`crates/gui/tests/gpu_starfield.rs`, `crates/gui/tests/pointer_hit_dispatch.rs`, `tools/render_docs_screenshots.rs`):** Renders full `WorkspaceView` frames across all 3 GPU themes (`Cadence Dark`, `Midnight Neon`, `Studio Light`) via `HeadlessGpu`, verifying exact quadratic Bezier Slug glyph coverage (zero `.notdef` glyphs across `JetBrains Mono` / `Inter`), balanced `push_clip`/`pop_clip` stacks, typed `HitMap` hit-testing & pointer dispatch across Starfield cards, FoldedGroups, Group halos, Ribbon spans, Orbit arc handles, Soundstage orbs, Catch popovers, Radials, and Sheets, and zero hardcoded RGBA outside `crates/gui/src/theme.rs`.
