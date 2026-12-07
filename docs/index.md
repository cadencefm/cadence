# Cadence

**A GPU-accelerated, keyboard-first musical studio in one native binary — where nonlinear song roadmaps, rational `960 PPQ` patterns, modular synths, drum kits, studio effects, audio recording, and stage performance live inside one linked musical graph.**

Built on a textureless `wgpu` + `Slug` GPU canvas (`Metal` / `Vulkan` / `DX12` / `WebGPU`) and a zero-allocation 32-bit float audio engine, Cadence keeps musical relationships connected instead of flattening them into copy-paste clips. Edit one shared chord progression or motif and your transforms, voices, filters, and nonlinear section passes follow in lockstep while you roam the Causal Starfield, dive into full-stage graphic Lenses, and sculpt live with keyboard, mouse, trackpad, or hardware MIDI.

![Cadence 6-Column Causal Starfield, West Score Column, Arrangement Ribbon, and 3 Corner Moons](screenshots/01b-starfield-fit.png)

---

## Quick Start

Requires a current stable Rust toolchain. macOS uses `Metal` + `CoreAudio` + `CoreMIDI`; Linux uses `Vulkan` + `ALSA` (`libasound2-dev`). Pass `--silent` to run without an audio device, or `--no-default-features` for headless CLI builds.

```sh
git clone https://github.com/cadencefm/cadence.git
cd cadence

# Launch the built-in canonical open-graph demo project
cargo run --release

# Start from an empty Unified Musical Graph workspace
cargo run --release -- --empty

# Open a saved project (.cadence.json) or portable bundle (.cadpkg)
cargo run --release -- path/to/project.cadence.json

# Run with a local --ctl remote-control socket for live CLI or MCP inspection
cargo run --release -- --ctl
```

---

## Core Capabilities

- **Stationary 6-Column Causal Starfield & Strictly Orthogonal `Map | Lens` Modes:** World-space topology is derived deterministically from West → East causal rank (`§ SCORE` far West Top → Bottom with staggered West-margin arches, live pass progress, and DoF `Activate` wires → `◆ SOURCES` → `Δ TRANSFORMS` → foldable living `Voice Groups` with dashed halos → `◈ MIX & RETURNS` → `✶ MASTER`). Stationary Cursor roaming (`focus_id`, `0.0 px` camera motion on `hjkl`) stays decoupled from the Living Hero (`center_id`), with continuous zoom (`0` Fit, `1` `1.00×`, `-`/`=`, cursor-anchored wheel), `lens_stack` exact zoom/pan restore (`Backspace` / Mouse Back), an upgraded Floating Arrangement Ribbon (`g r`) with stacked `1.8 px` windowed voice micro-lanes, 3 non-redundant Corner Moons (`Alt+1..3` / `Tab`: live-auditioning `TR` Tonnetz `P`/`L`/`R`, `BL` Downstream Auto-Follow, `BR` Macros), in-graph `Mix Focus [X]`, `270°` Macro Performance Radial (`g m`), and anchored `Catch [C]` inline event provenance.
- **Pure-Graphic Full-Stage Lenses, Composable Radials & First-Class Mouse/Trackpad UX:** Every `NodeBody` kind opens a dedicated pure-graphic full-stage Lens (`Conductor Orbit` with circular activation-window arcs, `960 PPQ Phrase Bloom`, `Waveform & Slice`, `2D Bode & Spectrum`, `Breakpoint & ADSR`, `Oscilloscope & Unison`, `1:1 Transfer Curve`, `Space/Tap/Modal Field`, `Polyrhythm & Zone Matrix`, `Transform Diff`, `Soundstage Console`, `Macro Topology`) with strict input isolation and zero scrolling parameter lists. Composable `4–8` petal `{h,j,k,l}`-free sub-ring radials decouple `e` Sculpt from `x` Node Ops (`xx` Dissolve, `xd` Delete, `xr` Rename), paired with right-hold marking-menu flicks, pointer-locked drag scrubbing, Bezier wire hit-testing, and magnetic drag-to-patch.
- **Unified Musical Graph, Rational `960 PPQ` Patterns & Nonlinear Score:** One typed `ProjectGraph` (`version = 1`) unifies `Section`s (`Δ` inheritance, `Capo`, `Segno`/`Coda`/`Fine`/`D.S.`/`D.C.`/`Volta`/`LoopBack`, `SectionPin`s, and first-class `WirePayload::Activate(ActivationSpec)` wires), meter-derived `960 PPQ` polyphonic `Notes` (exact `/2`/`/3`/`/4`/`/5` tuplets, ties, chords up to 8 tones), `Euclidean`, `Curve`, multi-target `Macro`s, `Split` key/velocity/choke demuxers, 18 `Transform` operators (incl. `ExtractRhythm`/`ExtractContour`), `Variation`, encapsulated `Group` containers (`GroupKind`, `GroupOutputStage`), owned `BusSpec.inserts`, and `SmartWire`s (with explicit `pre_fader` sends).
- **Pure Composable DSP & Lock-Free 32-Bit Float Audio Engine:** 11 modular voice modules, 8 native zero-alloc studio effects (`Eq`, `Filter`, `Compressor`, lookahead PDC `Limiter`, 2×-oversampled `Drive`, `Chorus`, `Delay`, Hadamard FDN `Reverb`), nested `Group → Group` buses with `+6 dB` headroom, secondary FX aux sends, real lock-free stereo phase correlation (`-1..+1`) & independent L/R RMS telemetry while playing or stopped, non-destructive startup PCM sample hydration, 24-bit WAV recording, hardware MIDI Learn, and unified post-mute Cue/Preview audition.
- **Textureless Slug GPU Renderer & Keyboard-Native Sheets:** Analytic `skrifa` + `slug.wgsl` quadratic-Bézier vector text (`DrawCmd::Glyphs`) and `IconId` micro-icons render in single-pass painter's order alongside SDF quads, curves, and a co-emitted `HitMap` across `CadenceDark`, `MidnightNeon`, and `StudioLight` themes. Zero-jitter fixed-width top chrome, the `;` Jam HUD (`Poly`, `Split` drum kits, DSP chains), Earned-Split Sheets (`Settings`, `Song Properties`, `Action Palette`, `Help`, `Browser` with `PreviewSession`, `Audio & MIDI Devices`, `Take Journal`), and the 5-tab keyboard-native `FileHub (go)` keep every workflow fast and consistent.
- **Scriptable & Agent-Ready:** Strict `version = 1` JSON projects, portable `.cadpkg` bundles, crash-safe `.take.jsonl` performance journals, `SubgraphPreset`s, `--check`, `--script` / `--stdio` / `--key-script`, deterministic WAV + parallel stem export, a local `--ctl` Unix socket (`cadence ctl`), and a built-in stdio JSON-RPC 2.0 MCP server (`cadence mcp`) with full `Map | Lens` and `PointerEvent` parity.

---

## Explore the Documentation

- **[User Guide](guide/README.md)** — Guided walkthrough from your first 10 minutes through sound design, mixing, hardware MIDI, audio recording, performance takes, and CLI scripting.
- **[Unified Graph Model Spec](spec/graph-model.md)** — `ProjectGraph` nodes, `SmartWire`s (`Activate`, `pre_fader`), rational `960 PPQ` patterns, nonlinear `Score` transitions, `Variation`, Neo-Riemannian `P`/`L`/`R` helpers, encapsulated `Group` containers, owned `BusSpec.inserts`, `ParamSpec` / `ParamKey` SPOT, and execution lowering.
- **[Workspace & Interaction Spec](spec/workspace-and-interaction.md)** — 6-column West-Score Causal Starfield, two-stage `focus_id` vs. `center_id`, orthogonal `Map | Lens` modes & `lens_stack`, Floating Arrangement Ribbon micro-lanes, 3 Corner Moons, Pure-Graphic Full-Stage Lenses, `Mix Focus [X]`, `Catch [C]` provenance, composable sub-ring radials, first-class mouse/trackpad UX, Earned-Split Sheets, and 5-tab `FileHub`.
- **[Slug GPU Renderer Spec](spec/slug-gpu-renderer.md)** — Textureless `skrifa` + `slug.wgsl` analytic vector text (`DrawCmd::Glyphs`), `IconId` micro-icons, `UiMetrics` + `FontTokens`, Lengyel weighted-average coverage, luminance-adaptive stem gamma, single-pass painter's order, and co-emitted `HitMap`.
- **[DSP & Audio Engine Spec](spec/dsp-and-audio-engine.md)** — Pure `cadence-core::dsp` signal math, `ModularVoice` runtime, 64-frame sub-block mixer, PDC, honest continuous stop metering, non-destructive startup PCM hydration, and real-time audio invariants.
- **[Protocols & Persistence Spec](spec/protocols.md)** — Schema `version = 1` & `--check` report, `--script` / `--stdio` JSONL actions, typed `PointerEvent` & `Map | Lens` inspection parity, `--ctl` remote-control Unix socket, `cadence mcp` stdio server, `HostIo::read_dir`, and bundle/take/preset formats.
- **[Design Decisions](design-decisions.md)** & **[Verification & Testing](verification.md)** — Architectural rationale and automated verification pyramid.
- **[Source Code on GitHub](https://github.com/cadencefm/cadence)** — MIT-licensed modular Rust workspace.
