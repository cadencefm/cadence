# Cadence Architecture

Cadence is a strict 6-crate Rust workspace separating the pure musical/DSP domain, feature-gated format codecs, real-time 32-bit float audio engine, zero-I/O headless controller, textureless GPU renderer, and thin host binary.

## Workspace Crates

```mermaid
flowchart LR
  Core["cadence-core<br/>Unified Musical Graph · 960 PPQ · Split · Variation<br/>18 TransformOps · Pure DSP · SubgraphPresets"]
  Formats["cadence-formats<br/>Feature-gated format codecs<br/>Clean-room RBS importer (feature: rbs)"]
  Engine["cadence-engine<br/>64-frame sub-block AudioEngine · ModularVoice<br/>MixerEngine · PDC · 32f · Stereo Telemetry · Stems"]
  App["cadence-app<br/>Pure zero-IO controller · HostIo · param_ops<br/>Scoped Responder Stack · Starfield · WorkspaceView"]
  Gui["cadence-gui<br/>wgpu Metal/Vulkan/DX12 · skrifa + Slug WGSL<br/>Layout Kernel · Typed HitMap · HeadlessGpu"]
  Host["cadence (bin)<br/>CLI · Outcome dispatcher · Native dialogs<br/>CPAL + MIDI · --ctl socket · cadence mcp"]

  Formats --> Core
  Engine --> Core
  App --> Core
  App --> Formats
  Gui --> App
  Host --> App
  Host --> Engine
  Host --> Formats
  Host --> Gui
  Host --> Core
```

### `crates/core` (`cadence-core`)
Single source of truth for the domain model and pure DSP — zero audio I/O, MIDI I/O, GUI, or third-party song-format importer dependencies.
- **Unified Musical Graph (`graph/`):** Strict `version = 1` `Project` containing `ProjectMeta` (including song-level `default_harmony`), `start_section`, and `ProjectGraph` (`nodes`, `wires`, `groups`). Unifies 26 `NodeBody` kinds (`Section`, rational `960 PPQ` `Notes`, `Euclidean`, `Curve`, `Macro`, 18 `TransformOp`s incl. `ExtractRhythm`/`ExtractContour`, `Variation`, `Split`, `Vco`, `Sampler`, `Noise`, `AudioIn`, `Env`, `Lfo`, `Filter`, `Drive`, `LoFi`, `Resonator`, `Vca`, `Eq`, `Compressor`, `Limiter`, `Chorus`, `Delay`, `Reverb`, `Bus`), unified `SmartWire`s (`Signal`, `Events`, `Score`, `Activate(ActivationSpec)` + `pre_fader`), owned `BusSpec.inserts`, encapsulated `Group` containers (`GroupKind::{Visual, Voice, Kit, FxChain}`, `GroupScope::{Visual, Poly}`, `GroupOutputStage`), semantic `ParamKey` / `ParamSpec` metadata, and Neo-Riemannian `P`/`L`/`R` + chord analysis (`music.rs`).
- **Evaluation & Lowering (`eval/`):** Bounded nonlinear `walk_score`, multi-hop `evaluate_events_window_with_provenance`, single-law `resolve_effective_param`, 1:1 `Poly` & `Split` execution plan compilation (`compile.rs`), owned bus insert & FX aux-send lowering, and isolated `AuditionPlan` slicing.
- **Pure DSP (`dsp/`):** 16 zero-allocation composable DSP modules (`math`, `gain`, `biquad`, `noise`, `osc`, `env`, `filter`, `saturate`, `lofi`, `resonator`, `sampler_voice`, `dynamics`, `chorus`, `delay`, `reverb`, `resample`) plus the `StereoEffect` trait and contract test suite.
- **Assets & Storage:** Universal sample decoding with RIFF `smpl`/`inst` metadata (`sampler.rs`), portable `.cadpkg` bundles (`bundle.rs`), crash-safe `.take.jsonl` journals (`take.rs`), filter groove banks (`filter_patterns.rs`), hardware MIDI maps (`midi_map.rs`), bounded/atomic file I/O (`store.rs`), and `UserConfig` (`config.rs`).

### `crates/formats` (`cadence-formats`)
Feature-gated third-party song-format importers and preset catalog utilities behind a format-agnostic façade (`supported_import_formats`, `import_bytes_with_presets`, `import_file_with_presets`). Houses the clean-room ReBirth `rbs/` importer behind `feature = "rbs"`, constructing strictly public `cadence_core::graph::Project` values with zero runtime hooks into `cadence-core` or `cadence-engine`.

### `crates/engine` (`cadence-engine`)
Real-time lock-free audio orchestration composing `cadence_core::dsp::*` exclusively — never duplicating DSP math.
- **Sub-block audio runtime (`audio/`):** Event-split 64-frame sub-block `Engine`, zero-alloc 256-slot sub-step `StepScheduler`, 256-voice pool of heap-boxed `ModularVoice`s, 128-byte cache-line-isolated `Shared` atomics, CPAL device/hot-plug runtime preserving transport step across reconfigures, lock-free SPSC audio input monitoring & 24-bit WAV capture, and work-stealing parallel offline stem export.
- **Mixer, PDC & Honest Stereo Telemetry (`mix_engine.rs`):** Dense active channel/effect/duck lists, causal topological `Group → Group` routing, pre-fader and post-fader aux sends (including secondary FX sends), lookahead `Limiter` Plugin Delay Compensation (`pdc_lines`), silent/muted channel sleeping, off-RT `PreparedEffect` / `Box<ActiveEffect>` swaps, real lock-free stereo phase correlation (`-1.0..+1.0`) and independent L/R RMS metering, and `CheckedAllocator` zero-RT-allocation proofs.

### `crates/app` (`cadence-app`)
Pure zero-I/O headless session controller. `Cargo.toml` depends strictly on `anyhow`, `cadence-core`, optional feature-gated `cadence-formats`, `serde`, and `serde_json`.
- Routes all filesystem/library/preset/config/take I/O through `HostIo` (`CoreHostIo` on disk, `MemoryHostIo` in tests) and all parameter resolution, parsing, formatting, and nudging through `param_ops.rs`.
- Implements the 13-layer scoped responder stack (`router/`), declarative `commands/{mod,registry,exec}.rs`, stationary derived 6-column Causal Starfield solver (`starfield/`), composable 4–8 petal sub-ring radials (`radial/`), full-stage graphic Lens controllers (`lens/`), Jam performance controller (`jam/`), Earned-Split Sheets (`sheet/`), pointer & undo-coalesced gesture controller (`pointer_ops.rs`), and immutable `WorkspaceView` projection (`view/`).

### `crates/gui` (`cadence-gui`)
Pure native GPU renderer (`winit` + `wgpu` + `skrifa` + textureless `slug.wgsl` + SDF/scope/bloom WGSL shaders) consuming `WorkspaceView` and `&Theme` (with zero direct dependency on `cadence-core`).
- Embeds the cross-platform app icon (`icon.rs`) and dual hermetic monospace faces (`Intel One Mono` default + `JetBrains Mono`).
- Composes immediate-mode `&UiMetrics` layout primitives (`layout.rs`: `HStack`, `VStack`, `Dock`, `SheddingRow`, `CardShell`), typed semantic `HitTarget` / `HitMap` (`hit.rs`), pointer state machine (`pointer.rs`), 3-layer painter-ordered `DisplayList` with balanced clip stacks and zero hardcoded RGBA outside `theme.rs`, and `HeadlessGpu` (`headless.rs`) for automated Metal/Vulkan visual tests.

### `src/` (`cadence`)
Thin host binary owning CLI & `cadence ctl` / `cadence mcp` parsing (`cli.rs`, `main.rs`), unified outcome dispatching (`host/`), native OS dialogs, CPAL/midir host threads (`host/bridge/`, `host/gui.rs`), `--render-kit`, `--import`, `--key-script` runners (`host/script.rs`), `--ctl` Unix socket (`host/ctl.rs`), and stdio JSON-RPC 2.0 MCP server (`host/mcp.rs`).

---

## Core Architectural Invariants

1. **Single Pure Evaluator & Rational `960 PPQ` Timing (`crates/core/src/eval/`):**
   Offline WAV rendering, live playback, UI Lens projections, and `Catch` provenance evaluate patterns through `evaluate_events_window_with_provenance` and `walk_score` in exact rational `960 PPQ` ticks.
2. **Single Mathematical DSP Source of Truth (`crates/core/src/dsp/`):**
   All synthesis, filter, EQ, waveshaping, dynamics, spatial, pan, and fader math lives once in `cadence_core::dsp::*` and is composed directly by `cadence-engine` and `cadence-app::view`.
3. **Zero Audio-Thread Allocations, 64-Frame Sub-Blocks & Unclipped 32-Bit Float Chain (`crates/engine/`):**
   Callbacks split on step boundaries, sub-step events, and control ticks (`<= 64` frames). Internal float buses preserve unrestricted headroom (`hot > 1.0`); `clipped` fires strictly on Master post-fader `> 1.0` or non-finite samples anywhere, and `[-1.0, 1.0]` clamping occurs strictly at final DAC/WAV output.
4. **Bounded Capacities & Bounded Atomic I/O:**
   Every graph collection enforces validated hard caps (`MAX_NODES = 1_024`, `MAX_WIRES = 4_096`, `MAX_GROUPS = 128`, `MAX_BARS = 2_048`, `MAX_PATTERN_EVENTS = 4_096`). Disk I/O enforces `store::read_bounded` and atomic writes.
5. **Zero-I/O Controller & Theme-Tokenized GPU Presentation:**
   `cadence-app` routes all external I/O through `HostIo`; `cadence-gui` draws strictly from `&Theme` tokens into one painter-ordered `DisplayList` with balanced clip stacks and typed `HitTarget` regions.

---

## Further Reading

- [Unified Graph Model Specification](docs/spec/graph-model.md)
- [Workspace & Interaction Specification](docs/spec/workspace-and-interaction.md)
- [Slug GPU Renderer Specification](docs/spec/slug-gpu-renderer.md)
- [DSP & Audio Engine Specification](docs/spec/dsp-and-audio-engine.md)
- [Protocols & Remote Control (`--ctl` / MCP) Specification](docs/spec/protocols.md)
- [Design Decisions](docs/design-decisions.md)
- [Verification & Testing](docs/verification.md)
