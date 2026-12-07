# Architectural Design Decisions

The engineering principles and architectural trade-offs that govern Cadence. Detailed wire formats, bounds, and DSP formulas live in [Unified Graph Model](spec/graph-model.md), [Workspace & Interaction](spec/workspace-and-interaction.md), [Slug GPU Renderer](spec/slug-gpu-renderer.md), and [DSP & Audio Engine](spec/dsp-and-audio-engine.md).

---

## 1. One Unified Open-Modular Musical Graph as Saved Truth

- **Musical definitions outlive clips:** Persisted `Project` (`PROJECT_VERSION = 1`) documents store one flat, open-modular `ProjectGraph` (`nodes`, `wires`, `groups`) covering composition, synthesis, routing, and mixing — never flattened MIDI clips, siloed instrument racks, or separate mixer schemas.
- **First-class graph primitives:** Nonlinear `Section` nodes (`Score` transitions + `Activate(ActivationSpec)` bar-windowed activation wires), rational `960 PPQ` `Notes` / `Euclidean` / `Curve` sources, live `Transform` and `Variation` modifiers, open-modular DSP synthesis/effect modules, `Split` key/velocity routers, `Bus`es (with owned `inserts` and pre/post-fader aux sends), `Macro`s, and `Group` containers (`GroupKind`, `GroupScope::{Visual, Poly}`, `GroupOutputStage`) all inhabit the same graph, share typed `SmartWire`s, and compose freely.
- **Compiled plans are private execution artifacts:** `ExecutionPlan` is an internal compiled structure optimized for O(1) zero-allocation real-time playback and deterministic offline rendering, never a persistence or compatibility format.

## 2. Zero-Legacy Pre-Release Discipline

- **Clean replacement over shims:** Cadence carries zero schema migration converters, backwards-compatibility aliases, or dead-code fallbacks. When a domain model, parameter curve, or UI contract is wrong, it is replaced cleanly and every caller, test, and showcase example is updated together.
- **Strict deserialization:** Domain structs enforce `#[serde(deny_unknown_fields)]` so typos or stale fields fail loudly at load time instead of silently dropping musical data.

## 3. Pure `cadence-core::dsp` Single Point of Truth (SPOT)

- **One math implementation for audio and visuals:** Every filter transfer function (`Svf`, `AcidLadder`, `TptOnePoleLpf`, complex parallel dry/wet mix), 4-band EQ response, multi-mode `Drive` waveshaper, `Halfband2x` 2x oversampling filter, sample-rate-invariant `NoiseGen`/`PinkFilter`/`ModalResonator`, `LoFiProcessor`, `ModularEnv` (`Adsr`/`HoldDecay` + pre-delay + multi-burst), 7-voice PolyBLEP/FM oscillator math, `SamplerVoice`, soft-knee dynamics gain computer, RT60 tail curve, quadrature LFO, pan law, fader power taper, `-60 dB` decay coefficient (`decay_coeff_60db_ms`), and dB formatter lives once in `crates/core/src/dsp/` with zero I/O and zero heap allocation.
- **Structural impossibility of drift:** Both `cadence-engine` (real-time DSP) and `cadence-app::view` (GPU curves, modulation sweeps, and readouts) call `cadence_core::dsp::*` directly and evaluate effective parameters through one shared `resolve_effective_param` law.

## 4. Unclipped 32-Bit Float Headroom & Console Gain Staging

- **No hidden Master soft-clipping:** Internal channels, groups, returns, and Master inserts run in uncolored 32-bit float with zero hidden `tanh` or limiter behind Master. Clamping to `[-1.0, 1.0]` happens strictly at the final CPAL hardware DAC conversion and PCM WAV export boundaries.
- **Honest `hot` vs. `clipped` metering & real stereo correlation:** Internal float buses exceeding `0 dBFS` latch informational `hot` (recoverable headroom via faders or a Master Limiter); `clipped` latches strictly on non-finite samples anywhere or Master post-fader output `> 1.0` and clears atomically via `Action::ClearClips`. Stereo correlation and L/R RMS telemetry stream lock-free from the audio thread (`AudioSnapshot`), never synthesized in the UI.
- **Independent gain factors & `+6 dB` headroom:** Channel trim (`0.0..=2.0`, `CHANNEL_GAIN_UNITY_NORM = 0.75` console power taper), direct channel-gain modulation, and sidechain compression/ducking compose cleanly. Mono sources use constant-power panning (`pan_mono_equal_power`); stereo mixer buses use unity-normalized equal-power balance (`pan_stereo_balance`) so centered buses pass at exact `[1.0, 1.0]` unity.

## 5. Open-Modular Voice Compilation & Explicit `CompileContext`

- **1:1 open-graph lowering:** `GroupScope::Poly` voice groups and `Split`-routed drum kits lower directly onto `cadence-engine`'s zero-allocation `f64` `ModularVoice` pool (`VOICES = 256`) and stereo bus/FX stream DAG (`z-1` back-edges bounded via `voice_guard_f64`) with automatic lookahead Plugin Delay Compensation (`pdc_delay`).
- **Explicit `CompileContext<'a>`:** Evaluation, compilation, validation, and rendering take an explicit read-only `&CompileContext<'a>` carrying external resources (such as resolved `FilterGrooveCatalog` banks) with zero global mutable state.
- **Multi-hop material reuse & provenance:** Multiple `Transform` or `Variation` nodes may share a single upstream `Notes` source cleanly, each resolving its own isolated post-transform event stream while preserving full provenance links for Inline Event Provenance (`Catch` / `C`).

## 6. Pure Zero-IO Controller (`cadence-app` + `HostIo`)

- **Strict crate separation:** `cadence-app` depends solely on `anyhow`, `cadence-core`, `cadence-formats` (feature-gated `rbs`), `serde`, and `serde_json` — no audio backend, no MIDI backend, no windowing, and no direct `std::fs`/`std::env` access. All host I/O flows through `HostIo` (`CoreHostIo` on disk, `MemoryHostIo` in pure tests).
- **One controller, every surface:** Interactive keyboard and pointer input, hardware MIDI, `--key-script`, `--script`, `--stdio`, the `--ctl` remote-control Unix socket, and the stdio `cadence mcp` JSON-RPC 2.0 server all converge onto `App::apply(Action)`, `App::handle_key_sequence`, and `App::handle_pointer`.

## 7. Causal Starfield, Pure Graphic Lenses & GPU Slug Rendering

- **Spatial `Map | Lens` duality:** Rather than switching between siloed screens or multi-pane racks, Cadence presents one derived 6-column **Causal Starfield Map** (Column 0 far-West `§ SCORE` flowing Top -> Bottom with staggered West return arches, flowing East through Material -> Transforms -> Voices -> Mix & Returns -> Master) paired with **9 pure graphic Lenses** (`ConductorOrbit`, `PianoRoll`, `StepMatrix`, `CurveEditor`, `SamplerEditor`, `ModularDsp`, `SoundstageMix`, `MacroPerf`, `EffectsChain`) that render live visual instruments and curves with zero raw parameter table lists — all parameter sculpting happens via tactile Radials (`e` / `w` / `g m`) or direct graphical handle drags.
- **Floating Arrangement Ribbon, 3 Corner Moons & Mix Focus:** The top Floating Arrangement Ribbon shows the real unfolded nonlinear `walk_score` timeline with voice micro-lanes; 3 live Corner Moons (`Alt+1..3`: Harmony/Tonnetz/Groove, Quick Pins & Voice Chain, Live Macros) keep performance tools at hand without covering the West `§ SCORE` column; `X` (`Mix Focus`) isolates the bus/return/master mixing stage in place; and `C` (`Catch`) opens an anchored Inline Event Provenance popover with Root A / Output B audition and one-key freeze (`k`).
- **GPU Slug vector text & immediate-mode layout:** `cadence-gui` renders all geometry and crisp resolution-independent quadratic Bezier glyphs (`crates/gui/src/slug/`) on `wgpu` through one 3-layer painter-ordered `DisplayList` (`base`, `overlay`, `bloom`) with balanced scissor clipping, immediate-mode `&UiMetrics` layout primitives (`layout.rs`), a co-emitted typed `HitMap` (`hit.rs`), and zero hardcoded RGBA values outside `crates/gui/src/theme.rs` (`Cadence Dark`, `Midnight Neon`, `Studio Light`).
- **12-layer scoped modal router:** Input routes cleanly through `crates/app/src/router/` (`Confirm -> Sheet -> Radial -> Provenance -> Jam -> Flash -> Moon -> Lens -> GlobalChords -> Starfield`), keeping `h/j/k/l` navigation safe and reserving `SafeTag` mnemonic keys free of navigation collisions.

## 8. Single-Clock Live Performance, 24-Bit Recording & Crash-Safe Takes

- **Performing over the score:** One monotonic transport clock drives song playback, quantized `CueSection` jumps, Vamp pass looping (`Alt+Click` on Ribbon / `v`), and live `LiveValue` rides without mutating authored graph values until explicitly kept.
- **24-bit audio recording into the graph:** Hardware audio input streams lock-free through SPSC capture and monitor rings, converts cleanly across mismatched hardware sample rates, writes a portable 24-bit WAV, and commits the recorded `Sampler` + `Notes` nodes atomically onto the undo stack.
- **Crash-safe `.take.jsonl` journals:** Explicitly armed Takes stream timestamped `TakeEvent`s off-thread (`TAKE_VERSION = 1`) alongside the starting `Project` (`PROJECT_VERSION = 1`), survive hard crashes up to the last flushed event, and render deterministically offline (`--replay-take ... --render`).

## 9. Self-Contained Binary & 100% MIT External Assets

- **Standalone binary:** Zero factory presets, filter grooves, or samples are compiled into the binary; external `SubgraphPreset` JSONs (`presets/`, `SUBGRAPH_PRESET_VERSION = 1`), MIT `presets/filter_grooves.json`, and `--render-kit`-generated `factory-samples/` load opportunistically and degrade cleanly to neutral defaults when absent.
- **Clean crate boundary for third-party formats:** Feature-gated `crates/formats` (`feature = "rbs"` for clean-room ReBirth `.rbs` import) produces strictly public `cadence_core::graph::Project` values behind `HostIo::import_external` with zero format-specific hooks into `cadence-core`, `cadence-engine`, or `cadence-app`.
