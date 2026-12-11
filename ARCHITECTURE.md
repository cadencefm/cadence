# Cadence Architecture

This document is Cadence's authoritative architectural baseline. It defines the overall system topology, crate and subsystem ownership boundaries, target domain and UI abstractions, and the idiomatic Rust mechanisms used to enforce encapsulation, Single Point of Truth (SPOT), and real-time safety at compile time.

All subsystem specifications under [`docs/spec/`](docs/spec/) align to this baseline:

- **[Material Rack and Sound Rack](docs/material-and-sound-racks.md)** — Design note on the two-axis composition/signal duality, control ownership, and Score/Rack synergy.
- **[Arrangement Space](docs/spec/arrangement-space.md)** — Musical mental model: addressable nodes, layered sheets, and conductor/voice context.
- **[Material & Timing](docs/spec/material-and-timing.md)** — Authoritative domain model, bounds, single-clock timeline, parameter addressing, and score compilation.
- **[DSP & Audio Engine](docs/spec/dsp-and-audio-engine.md)** — Pure DSP library, unified Rack-as-Channel audio architecture, studio processors, PDC, 32-bit float headroom, and RT execution contract.
- **[Lenses & Interaction](docs/spec/lenses-and-interaction.md)** — Modeless Studio + Jam interaction, BSP tiled Lenses, hover/pointer direct manipulation, dwell-free radials, Phrase Bloom, composable overlays, and MIDI/recording workflows.
- **[Design System](docs/spec/design-system.md)** — UI visual language, quiet-structure hierarchy, textureless `Slug` typography, `ui_scale` contract, widget anatomy, and GUI theme token discipline.
- **[Protocols & Persistence](docs/spec/protocols.md)** — Edge disk codecs (native JSON/JSONL, presets, bundles, external song formats) and host wire interfaces (`--script`, `--stdio`, `--ctl`, `cadence mcp`).

---

## 1. Six Orthogonal Systems & Workspace Firewalls

Cadence is structured as **six orthogonal systems** with strict one-way dependencies, mapped onto a **6-crate Cargo workspace** so illegal dependencies fail to compile:

```mermaid
flowchart TD
    S1["1. Authored Song Domain\nPure algebraic Project · Unified Rack-as-Channel\nEntityRef · ParamRef & ParamSpec · Atomic EditTx"]
    S2["2. Evaluation, Compilation & RT Audio\nStateless Evaluator · ScoreWindow · Pure DSP\nLock-free Sub-block Engine · PDC · 32-bit Float"]
    S3["3. Live Performance, Audition & Capture\nSingle-Clock Transport · Overrides & Staging\nUnified Audition · Armed Takes · MIDI & Audio Capture"]
    S4["4. Workspace, Lenses & Interaction\nSelf-Contained Lenses · Focus/Hover Context\nComposable OverlayStack · Pure Commands & PointerOps"]
    S5["5. Visual Scene & GPU Presentation\nShared Scene Widgets · Complete Theme Tokens\nScoped DisplayList & HitMap · Textureless Slug + wgpu"]
    S6["6. Edge Codecs & Host Shell\nAll serde DTOs (Disk & External Formats · Wire RPC/CTL/MCP)\nUnified HostSession · OS/Hardware Bridge"]

    S2 --> S1
    S3 --> S1
    S3 --> S2
    S4 --> S1
    S4 --> S2
    S4 --> S3
    S5 --> S4
    S6 --> S1
    S6 --> S2
    S6 --> S3
    S6 --> S4
    S6 --> S5
```

### Workspace Crate Boundaries

```mermaid
flowchart LR
    Core["cadence-core\nDomain · Evaluator · Score\nPure DSP · Audio Codecs\n(ZERO serde)"]
    Engine["cadence-engine\nSub-block RT Audio\nVoice & Rack Router · PDC\n(ZERO serde)"]
    App["cadence-app\nPure Headless Controller\nLenses · Overlays · FrameView\n(ZERO serde / ZERO I/O)"]
    Gui["cadence-gui\nwgpu · Textureless Slug\nTheme Tokens · HitMap · Pointer\n(ZERO serde)"]
    Formats["cadence-formats\nDisk Persistence DTOs\nExternal Importers/Exporters\n(owns disk serde)"]
    Host["cadence (bin)\nCLI · HostSession · CoreHostIo\nWire RPC / --ctl / MCP · HW I/O\n(owns wire serde)"]

    Engine --> Core
    App --> Core
    Gui --> App
    Formats --> Core
    Host --> App
    Host --> Engine
    Host --> Formats
    Host --> Gui
    Host --> Core
```

| Crate | Owns | Hard Firewall (Forbidden Dependencies) |
| :--- | :--- | :--- |
| **`crates/core`** (`cadence-core`) | Pure musical domain algebra, validated domain primitives, stateless node evaluator, flat `ScoreWindow` compiler, **all pure composable DSP**, sample/RIFF binary codecs, and bounded atomic byte I/O helpers. | Zero `serde` / `serde_json`, zero audio/MIDI/OS-windowing backends, zero GUI, zero third-party song-format importers. |
| **`crates/engine`** (`cadence-engine`) | Real-time lock-free audio orchestration, voice pool, Rack/bus router with PDC, CPAL/midir streaming, SPSC capture/monitor/tap rings, and deterministic parallel offline WAV/stem rendering. | Zero `serde`, zero duplicated DSP math (composes `cadence-core::dsp` exclusively), zero RT heap allocations, locks, unbounded channels, or panics. |
| **`crates/app`** (`cadence-app`) | Pure zero-I/O headless session controller: `Document` undo/coalescing, live performance/audition/take state, BSP Lens layout, self-contained Lens controllers, composable `OverlayStack`, pure Rust commands & pointer ops, MIDI/recording coordination, and immutable `FrameView` projection. | Zero `serde` / `serde_json`, zero `cadence-formats`, zero direct filesystem/env/audio/MIDI/GPU access (all external I/O passes through typed domain methods on `HostIo`). |
| **`crates/gui`** (`cadence-gui`) | Native `wgpu`/`winit` GPU renderer, textureless `Slug` vector text (`skrifa` outlines + WGSL shaders), semantic `&Theme` token system, shared scene widgets, 3-layer painter-ordered `DisplayList`, co-emitted `HitMap`, and pointer controller. | Zero `serde`, zero domain mutation outside `App` pointer/command entry points, zero peeking into internal `App`/`Project` state beyond `FrameView` + `HitMap`, zero raw RGBA literals outside `theme.rs`. |
| **`crates/formats`** (`cadence-formats`) | **All on-disk persistence and external song-format codecs:** native Cadence project, bundle, preset, filter-groove, MIDI-profile, config, and `.take.jsonl` `serde` DTOs, plus feature-gated third-party importers/exporters (e.g., clean-room ReBirth `.rbs`, future `.mid` SMF). | Zero runtime hooks into `core`, `engine`, `app`, or `gui`; constructs strictly validated public `cadence-core` domain values at the codec boundary. |
| **`src/`** (`cadence`) | Thin host binary: CLI, unified `HostSession` driver across interactive GUI and headless modes, `HostIo` implementation bridging `cadence-formats` to `cadence-app`, native dialogs, hardware audio/MIDI host threads, and the **wire RPC / `--ctl` / `cadence mcp` protocol codec**. | Zero domain rules, DSP math, or layout logic; translates wire DTOs cleanly onto pure `cadence-app` / `cadence-engine` operations. |

---

## 2. Core Architectural Pillars

### 2.1 Two-Axis Material Rack & Sound Rack Architecture
Cadence unifies musical composition and sound design around a symmetric two-axis model over the **Score** (see [Material Rack and Sound Rack](docs/material-and-sound-racks.md)):

- **Horizontal axis — Material Racks (composition graphs over Time / Sections):**
  - Saved songs store a flat, shared DAG of addressable `Node`s (5 source generators, live sparse `Variation`s, and 18 composable `TransformOp`s), reusable `Section`s and `SectionInstance`s, layered sheets (`Song → Section → Instance → Live`), scoped `node_overrides` (allowing visit-local edits to shared upstream nodes to propagate cleanly across all consuming branches inside that visit without cloning chains), and inherited Conductor/Voice context.
  - A **Material Rack** is a Lens projection gathered upstream from any `Node` output (optionally anchored at a `(visit, lane, placement, step)`), never a walled container — so one shared node can simultaneously be placed directly on one lane and serve as an intermediate stage in another lane's chain.
  - Material evaluation is a **pure, stateless, random-access function** of `(score_time, EvalContext) -> Events | Rhythm | Values`, supporting exact stage-level provenance (`trace_step`) and `Compare` overlays with zero audio-path overhead.
- **Vertical axis — Sound Racks (Unified Rack-as-Channel signal graphs over Lanes):**
  - Every audio/CV signal strip in Cadence is a **`Sound Rack`** (`Rack`) terminating in a mandatory **`Out` strip** (gain with `+6 dB` console headroom, unity-normalized equal-power stereo balance, mute/solo live flags, sends, output target, lane-triggered ducking, metering):
    - **Voice Racks (instruments)** hold `1..=32` polyphonic/monophonic `Zone`s summing into a rack-level stereo processor/modulator chain and terminal `Out`. Multiple arrangement `Lane`s may target the same Voice Rack.
    - **Bus, Return, and Master Racks** hold `0` voice zones: routed or sent stereo audio feeds straight into the same rack-level processor/modulator graph and terminates in `Out`.
  - **The Mixer Lens is a view, not a separate domain engine:** It projects every Sound Rack's terminal `Out` strip, sends, meters, quick processor summary, and selective routing wires side by side.
- **Keep pure composition and stateful DSP distinct in `core`/`engine`:** Material Racks and Sound Racks share one UX/controller vocabulary (`Panel | Patchbay`, clickable stage strip + full-width focused editor, `Bypass`, `Uses`, terminal `Out`, `Follow | Pin`) and one typed-port `CableGraph` renderer, while remaining strictly separate Rust types in `cadence-core` and `cadence-engine` connected at three explicit bridges: `Lane → Voice Rack` (compiled note events), `TransformOp::Control` (per-note control locks traveling with the motif), and song-clock `Modulation` (`Values` driving any `ParamRef`).

### 2.2 Edge Quarantine of `serde` & Pure Rust Internal Operations
- **`serde` lives strictly in System 6 (`cadence-formats` for disk files; `src/host/protocol` for wire RPC/CTL/MCP).**
- Internal domain structs (`cadence-core`), audio runtime telemetry (`cadence-engine`), controller commands/pointer operations (`cadence-app`), and scene views (`cadence-gui`) are **pure Rust types**.
- Internal controller flows never construct serialized wire RPC enums or carry JSON patch quirks (`Option<Option<T>>`, `#[serde(untagged)]`, RPC query variants). Wire DTOs deserialize at the host edge (`#[serde(deny_unknown_fields)]`), convert via `TryFrom<Dto> -> Result<Domain>`, and dispatch onto pure Rust controller methods and transactional `Edit` commits.
- **`HostIo` speaks domain types:** `cadence-app` requests typed domain snapshots (`Project`, `InstrumentPreset`, `UserConfig`, `ImportedProject`) from `HostIo`; the production host delegates serialization to `cadence-formats`, while in-memory tests store pure domain values directly without touching JSON.

### 2.3 Single Point of Truth for Domain Math & Parameters
- **Pure DSP SPOT (`cadence-core::dsp`):** Every oscillator, filter, envelope, waveshaper, dynamics gain computer, spatial processor, meter ballistic, pan law, fader taper, dB conversion, waveform peak/RMS binning, and PCM quantization lives once in `cadence-core::dsp` and is composed by both `cadence-engine` and `cadence-app` visualizers.
- **Universal `EntityRef` and `ParamRef` / `ParamSpec`:**
  - One closed **`EntityRef`** identifies any addressable object in a song (Song, Section, Instance, Node, Lane, Placement, Rack, Zone, Module, Cable, Pin, Send, Duck, Macro) so generic verbs (`Rename`, `Delete`, `Duplicate`, `Bypass`, `Mute`, `Solo`, `Audition`, `Inspect`, `Links`) are implemented once rather than across N×M per-entity functions.
  - One closed **`ParamRef`** paired with a single authoritative **`ParamSpec`** contract (range, taper/law, unit, default, parse, format, normalize/denormalize, nudge, reset, capabilities: automatable vs. structural) powers inspectors, inline value entry, radial sculpt/bind petals, MIDI Learn, Live CC recording, Macros, Modulations, and Section/Instance value pins.
- **Single 5-Tier Parameter Precedence:** One pure resolver computes effective parameter values (`Live Ride → Direct Modulation → Section/Instance Pin → Macro Fan-Out → Written Constant`) for both score compilation and live UI readouts, preserving the strict **Value Rule** (unmodulated parameters read native values directly with zero normalize/denormalize round-trips).

### 2.4 Real-Time Audio Safety & 32-Bit Float Headroom
- **Unclipped 32-bit float internal chain:** Zero hidden post-master saturation or soft-clipping. Internal float buses latch informational `hot` (`> 1.0`); `clipped` fires strictly on Master post-fader `> 1.0` or non-finite samples anywhere. Clamping to `[-1.0, 1.0]` happens strictly at the final DAC conversion and PCM WAV export boundaries.
- **Zero audio-thread allocations, locks, or panics:** Event-split 64-frame sub-blocks, pre-sized off-RT retirement queues, lock-free atomics isolated on 128-byte cache lines, heap-boxed large structs for debug stack safety, and zero locks/allocations in both audio data and stream error callbacks.
- **Single engine across all outputs:** Real-time playback, live speaker tap, bounce resampling, parallel offline WAV/stem export, and replayable `.take.jsonl` rendering run through the same evaluation, compilation, and DSP pipeline.

---

## 3. Target Subsystem Architecture for `cadence-app` & `cadence-gui`

Core and engine stay compact because their abstractions are narrow and compiler-checked. To eliminate god-structs, giant `match` monoliths, and scattered magic numbers in the controller and renderer, `cadence-app` and `cadence-gui` organize around **five strict subsystem contracts**:

### 3.1 Session Decomposition (No `App` God-Struct)
`App` acts strictly as a **thin root session facade** coordinating cohesive, privately encapsulated sub-controllers rather than holding dozens of flat fields and 35 `impl App` monoliths:

| Sub-Controller | Exclusive Ownership |
| :--- | :--- |
| **`Document`** | Authored `Project`, `LiveFlags`, monotonic ID allocator, atomic `EditTx` commit, reference pruning, undo/redo history with explicit gesture coalescing, dirty tracking, and compiled `ScoreWindow` invalidation. |
| **`LiveSession`** | Single authoritative transport clock (`Timeline`), live lane overrides, live parameter rides, staging buffer, unified mutually exclusive **`Audition`** state machine (`ScoreAudition` vs. `VoiceAudition`), and armed `TakeSession`. |
| **`CaptureSession`** | Hardware MIDI port/profile state, 1-key `MidiLearn` across all `ParamRef` families, live note/CC/macro recording, smart macro feedback, and 24-bit audio input monitoring/recording. |
| **`Workspace`** | BSP tiling tree of freely dockable, pinnable, zoomable **Lenses**, workspace presets (`Compose`, `Sound Design`, `Mix`, `Song Map`), navigation trail, and `Follow`/`Pin` synchronization. |
| **`OverlayStack`** | Ordered stack of active transient/modal overlays (radials, popovers, sheets, pickers, confirms) with uniform input routing, Escape unwinding, dirty/unsaved confirmation guards, and automatic `PreviewSession` rollback. |
| **`AssetCatalog`** | Bounded sample library, decoded waveform cache, external preset catalog, and external filter-groove bank loaded through `HostIo`. |

### 3.2 Self-Contained Lenses & `FocusContext` / `HoverContext`
- The workspace centers on **five primary Lenses** (**`Score`**, **`Material Rack`**, **`Sound Rack`**, **`Mixer`**, **`Map`**) plus focused utility Lenses (`Sample`, `Macros`, `Launchpad`, `Take`, `Devices`, `Output`).
- Each open tiled **Lens** **owns its own typed viewport, scroll, zoom, tab, edit scope, and selection state**. Switching focus between tiles changes only the active tile ID — **never unpacking or repacking focused state into global `App` fields**.
- Lenses expose a uniform **`FocusContext` / `HoverContext`** query carrying `(visit/occurrence, lane, entity: Option<EntityRef>, param: Option<ParamRef>, step, musical_scope)` so `Follow`/`Pin`, cross-highlighting (`Uses N`, `Compare`, `Trace step`), and global verbs (`Rename`, `Delete`, `Audition`, `Reset`, `Bind`, `MIDI Learn`, `Quantize`) compose cleanly without deck-specific switch ladders.

### 3.3 Composable `OverlayStack` Primitives (Zero Bespoke Modal Loops)
Everyday creation is **zero-modal** (direct clicks, double-click to create/place, inline `+ Lane` / `+ New`, compact single-line `InlineRename`). Every remaining overlay composes from **three reusable primitives** on `OverlayStack` instead of per-modal state machines or flattened multi-pane draft wizards:

1. **`FilterPicker<T>`:** Searchable filter list with category tabs, keyboard + wheel/pointer scroll, and optional revision-guarded **`PreviewSession`** (transactional live audio preview with guaranteed zero-trace rollback on cancel, rejecting stale rollback if revision diverged). Powers Action Palette, Preset Browser, Groove Browser, Sample Browser, Entity/Param Pickers, and File Hub browsing.
2. **`PropertySheet` / `InlineEntry`:** Driven directly by `ParamSpec` / typed field descriptors (scalar, toggle, choice, entity reference, validated text) — sharing the exact same parsing, validation, and formatting rules as inline controls. Powers Song Properties, Settings, inline exact value/rename entry, and compact configuration sheets (e.g., Export/Bounce/Record).
3. **`OverlayCard` / `Confirm`:** Lightweight non-scrolling cards (`Confirm` with target-aware save/discard actions — distinguishing project saves from take saves — `Help`, `Inspect`, and `Radial` marking menus).

### 3.4 Complete `Theme` Token Surface & Shared Scene Primitives (`cadence-gui`)
- **All visual tokens live exclusively on `&Theme`:**
  - `surface` (L0–L4 elevation), `glass`, `border`, `text`, `accent`, `meter`, `tracks` (zero hardcoded RGBA anywhere else).
  - **`font: FontTokens`** — scaled 6-step ramp (`title`, `body`, `small`, `caption`, `micro`, `nano`); **arithmetic on font sizes (`font.small - 1.5`) is forbidden**.
  - **`space: SpaceTokens`** — scaled spacing rhythm (`xs`, `sm`, `md`, `lg`, `gap`, `row_h`, `pill_h`) derived from `UiMetrics` (never inventing freehand `3.5`/`4.5`/`6.0 * s` formulas per file).
  - **`radii`, `stroke`, `glow`, and semantic tint/dim helpers** — polarity-aware across `CadenceDark`, `MidnightNeon`, and `StudioLight` (replacing arbitrary `dimmed(c, 0.37)` and freehand alpha/glow floats).
- **Shared scene primitives live once in `crates/gui/src/widgets/`:** `RotaryDial`, `Pill` / `PillStrip`, `ControlRow` / `ScrollList`, `StereoMeter` / `GrMeter`, `Oscilloscope` / `SampleWaveform`, `ResponsePlot`, `TimeGrid`, `CableGraph`, `OverlaySheet`, and `RadialHalo`. Lenses compose these primitives rather than re-drawing raw quads or re-implementing dials, meters, or grouped-list rows.
- **One scaled `Geometry` per Lens:** Each complex Lens computes one `Geometry::compute(area, theme)` struct shared by rendering and co-emitted `HitMap` regions so measurement, rendering, and hit-testing cannot drift across `85%`–`150%` `ui_scale`.
- **3-layer `DisplayList` with scoped clipping:** `Base → BaseFloat → Overlay` emitted in exact painter's order. Clip stack manipulation is exposed strictly through a scoped `dl.with_clip(rect, |dl| ...)` closure so unbalanced clips are impossible to construct.

### 3.5 Strict `FrameView` + `HitMap` → `PointerOp` Boundary
- `cadence-gui` renders from immutable `(&FrameView, &Theme)` and co-emits typed `HitTarget` regions into `HitMap`.
- Pointer click, hover, scroll, and drag handlers are **modular per-domain handlers** (implementing a cohesive interaction/drag trait rather than one 3,000-line `match`) that read **strictly from `FrameView` + `HitMap`** — never reaching into `app.project()` or `app.view_state()`.
- All interaction constants (drag sensitivities, deadzones, slop, zoom step, snap thresholds) live in one authoritative table (scaled by `ui_scale` for screen-space distances) and all musical/parameter bounds come directly from `cadence-core` domain constants.
- Every state mutation flows through typed `PointerOp` / command entry points on `App` (with explicit drag-gesture begin/end bracketing for undo coalescing).

---

## 4. Idiomatic Rust Enforcement (Compiler Over Meta-Tests)

Rules written only as prose drift over time, and fragile meta-tests that regex-parse source files create maintenance noise without fixing root causes. Cadence relies on **Rust's type system, module privacy, traits, and Cargo dependency boundaries** to get SPOT, DRY, and safety *for free*:

1. **Workspace `Cargo.toml` firewalls:** Keep `serde`, `serde_json`, audio/MIDI backends, and format crates out of `core`/`engine`/`app`/`gui` dependency manifests so boundary leaks cannot compile.
2. **Parse, don't validate (validated newtypes & structural types):** Encode invariants in types (`Bpm`, `EntityName<N>`, `TimeSignature`, `NoteGate`, mandatory `out: OutStrip` field on every `Rack`) with private fields and fallible constructors at the edge so invalid values cannot propagate through memory or require scattered defensive clamps.
3. **Encapsulation through private fields & scoped APIs:** Make low-level escape hatches private (`DisplayList::push_clip`/`pop_clip` private behind `with_clip`; `Color::rgb`/`rgba` private to `theme.rs`; `Document` mutations private behind validated `commit`; `App` sub-controller internals private behind cohesive methods).
4. **Cohesive traits over open match ladders:** Use narrow, closed traits (`StereoEffect`, `VoiceModule`, `HostIo`, `OverlaySurface`, `LensController`, `DragSession`) so adding a new effect, rack module, lens, overlay, or drag interaction requires implementing the complete contract at compile time.
5. **Exhaustive `match` without silent `_ =>` catch-alls:** On closed domain enums (`ParamRef`, `EntityRef`, `ModuleKind`, `EffectKind`, `TransformOp`, `ConfirmAction`), match exhaustively so introducing a new variant forces every consumer (compiler, undo coalescer, MIDI feedback, radial builder, visualizer) to handle it explicitly.
6. **Single metadata tables for sibling variants:** Drive range, unit, formatting, parsing, nudging, and capability queries from one declarative table per enum (`ParamSpec`, `ChoiceEnum`, `Binding<Command>`) instead of duplicating parallel `match` arms across files.
7. **Heap-boxed real-time ownership & deterministic tests:** Box large audio structures (`MixerEngine`, voice pools, delay lines, active effects) and verify real-time invariants with targeted contract suites (`CheckedAllocator` zero-RT-alloc proofs, exhaustive `StereoEffect` / `ModularVoice` matrices, audio signal hygiene, and headless GPU visual tests across `85%`/`100%`/`150%` `ui_scale` and dark/light themes) rather than brittle source-scanning tests.
