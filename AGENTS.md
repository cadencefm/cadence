# Cadence Agent & Engineering Guidelines

Read [`ARCHITECTURE.md`](ARCHITECTURE.md) and this file before designing, editing, or reviewing code in this repository.

## 1. Core Engineering Philosophy
- **Pre-release — zero legacy:** Never add backwards-compatibility shims, schema converters, transitional adapters, or dead-code fallbacks. When a model or interface is wrong, replace it cleanly and update all callers, tests, and examples together.
- **Git is for history — code describes the present:** Never write filenames, test names, fixtures, docstrings, comments, or strings narrating prior audits, wave/track/sprint/phase/item numbers (`Wave*`, `Track*`, `Sprint*`, `Phase*`, `B1`/`C11`/`D17`/`E1`/`F3`/`H12`), `"smell"`/`"sweep"`/`"followup"`/`"regression"` grab-bags, historical workarounds, retired architectures (`v4`/`v5`/`v6`, `TUI`, `MultiSampler`, `SynthPatch`, `DrumKit`, `Mode::Edit`, `glyphon`), or `"fix for X"` lore. Code, tests, and comments must always describe the current domain and invariants directly.
- **Compile-time encapsulation, SPOT & DRY.** Follow the subsystem boundaries in [`ARCHITECTURE.md`](ARCHITECTURE.md). Enforce invariants through types, private fields, cohesive traits, exhaustive matches and Cargo dependency boundaries.
- **Never use an ad hoc source scanner as a test or architectural guarantee.** Do not write, add or retain a test, script, build step or CI check that searches, tokenizes or parses source code to police architecture, ownership, duplication or code shape. Flag any such check as an engineering violation during review. Remove it, identify the invariant at stake and enforce it at its owner. Test observable behavior through real interfaces. Ordinary source navigation during review is fine.
- **100% MIT licensed & self-contained tests:** Never read, copy, commit, or depend on the private gitignored `./samples/` folder in code or tests. All tests must build synthetic fixtures (e.g., via `tempfile::tempdir()`) or use committed MIT demo assets.
- **Pushing to `origin`:** Push a working branch whenever a remote copy is useful, whether or not it builds. **Never rewrite remote history or force-push** (`--force`, `--force-with-lease`, etc.) without explicit user discussion.

### Planning and parallel ownership

- **Feature freeze.** Read the temporary [ownership review](REFACTOR.md) before taking work. Limit changes to correctness, encapsulation, consolidation and verification. Defer new features, workflow changes and visual polish. Update the affected subsystem closure entry in [`REFACTOR.md`](REFACTOR.md) in the same change. There is no line-count target.
- [`ARCHITECTURE.md`](ARCHITECTURE.md) and [`docs/spec/`](docs/spec/lenses-and-interaction.md) describe the target contracts. [GitHub Issues](https://github.com/cadencefm/cadence/issues) tracks open implementation work, defects and cleanup. [Milestones](https://github.com/cadencefm/cadence/milestones) group agreed release requirements. Preserve unfinished work when closing verified parts.
- Before changing a subsystem, identify the owning type, the authoritative transition or calculation, and the related issues and dependencies. Fix a missing boundary before extending behavior that relies on it. Report unresolved gaps with a concrete source location, consequence and verification criterion. Link the existing issue when one applies.
- Parallel assignments need explicit file or API ownership. Coordinate shared type changes before migrating call sites. Integration includes testing the combined tree and exercising the user workflow. Passing an isolated crate suite alone cannot close a cross-crate item.
- Moving fields into a public bag or splitting a long `impl App` across files leaves responsibility unchanged. Put the transition behind an owner method. Restrict write access in Rust and exercise the public workflow. Keep fields private inside the owning module. Crate-root private fields and `pub(crate)` fields are available to sibling subsystems.
- When several inputs promise the same action, find the owning operation before writing a new branch. Handlers supply intent. The owner decides validity and effects. Avoid returning raw mutable state or making the caller repeat a precondition. An overridable default trait method cannot guarantee a mandatory check.
- Submit session changes through the capability-scoped `App` facade (`view`, `live`, `author`, `hardware`, `session`, and domain-scoped `pointer_*` / interactive entries). Keep execution, cross-owner orchestration, and document publication private to the session facade. Each editor handler and drag driver emits a narrow domain outcome enum and cannot construct unrelated session operations. Keep wire parsing and JSON serialization strictly at the host boundary. Use the immutable frame projection for lens builders.

## 2. Crate Boundaries & Hard Invariants
Target crate firewalls and subsystem contracts are defined in [`ARCHITECTURE.md`](ARCHITECTURE.md) (do not expand existing boundary violations while migrating toward them):

- **`crates/core` (`cadence-core`):** Pure domain model, material algebra, sample/RIFF codecs, bounded byte I/O primitives, AND **all pure composable DSP (`crates/core/src/dsp/`)**. Target: **zero `serde`**, zero audio/MIDI/GUI or third-party song-format dependencies. Encode domain invariants via parse-don't-validate types.
- **`crates/formats` (`cadence-formats`):** Edge persistence and third-party song-format codecs (target home of all on-disk `serde` DTOs + feature-gated external formats like `rbs`). Constructs strictly validated public `cadence-core` domain values with zero runtime hooks into `core`, `engine`, `app`, or `gui`.
- **`crates/engine` (`cadence-engine`):** Real-time audio orchestration, routing, PDC, voice management, CPAL, lock-free rings, MIDI I/O, and offline WAV/stem rendering.
  - **MUST compose `cadence_core::dsp::*`** — never re-implement DSP, meter, interpolation, or PCM quantization math inside `cadence-engine`.
  - **Real-time safety:** Zero heap allocations, zero locks (`Mutex`/`RwLock`), zero unbounded channels (`mpsc::channel`), and zero `.unwrap()` / `.expect()` / `panic!` on audio-thread paths (including stream error callbacks).
  - **Unclipped 32-bit float signal chain:** No hidden post-master `tanh`/soft-clipping; clamp `[-1.0, 1.0]` strictly at the final DAC/WAV conversion boundary. Internal float buses report `hot` (`> 1.0`); `clipped` fires strictly on Master post-fader `> 1.0` or non-finite samples anywhere.
  - **Debug stack safety:** Heap-box large engine structs (`MixerEngine`, `Shared`, voice/delay pools, active effects) so `cargo test -p cadence-engine --lib` never overflows debug stacks.
- **`crates/app` (`cadence-app`):** Pure zero-I/O headless session controller and `FrameView` projection.
  - **Pure Rust boundary:** Route all external I/O through `HostIo`; keep internal operations pure Rust (do not introduce new `serde`/RPC coupling into internal controller state or commands).
  - **Zero duplicated DSP/UI math:** Views compose `cadence_core::dsp::*` directly and resolve live modulation/Macros/Pins through one authoritative parameter precedence resolver.
  - **Unified parameter & overlay handling:** Route parameter parsing, formatting, nudging, and metadata through one authoritative descriptor/ops layer; compose overlays from shared primitives rather than bespoke modal loops.
- **`crates/gui` (`cadence-gui`):** Pure `wgpu`/`winit` GPU renderer consuming `(&FrameView, &Theme)`.
  - **Design System compliance:** Follow [`docs/spec/design-system.md`](docs/spec/design-system.md) for visual hierarchy (quiet neutral resting hairlines vs. active/signal color), chrome budgets, 100% textureless `Slug` GPU text, proportional `ui_scale` (`85%–150%`), widget anatomy, and zero-modal creation. Raise any justified exception for explicit discussion rather than silently drifting.
  - **Complete `&Theme` token discipline:** Zero hardcoded RGBA outside `crates/gui/src/theme.rs`; zero arithmetic on `FontTokens` (`theme.font.small - 1.5`); prefer semantic `Theme` spacing/stroke/glow/tint tokens and per-deck scaled geometry structs over scattered raw float literals.
  - **Painter's order & boundary purity:** Emit quads and curves into the single ordered `DisplayList` with scoped `with_clip` only; pointer handlers read strictly from `FrameView` + `HitMap` and mutate strictly through typed `App` pointer/command entry points.
- **`src/` (`cadence` host binary):** Owns CLI, unified `HostSession`, OS/hardware I/O, native file dialogs, `HostIo` implementation, and the edge wire RPC / `--ctl` / MCP protocol codec.

## 3. Code Smell Radar — Actively Hunt & Bubble Up
While reading or modifying code for your assigned task, actively hunt for structural smells — fix in-scope smells cleanly and bubble up out-of-scope smells in a `### Smells / Follow-ups Spotted` section (with exact `file:line` references) in your completion report:

1. **God-structs & monolithic match ladders:** Adding new state fields onto `App` instead of an owned sub-controller/Lens, or adding parallel N-variant `match` arms instead of composing a shared trait or metadata table.
2. **Snowflake paths & backdoor constructors:** A preset, command, or special flag creating or mutating an entity outside the canonical domain/UI path.
3. **Duplicate logic, drifted SPOTs & magic literals:** Copy-pasted parsers, formatters, DSP/curve formulas, validation rules, undo/commit pipelines, ad-hoc `font.* ± N` or alpha/glow floats, unscaled px ceilings fighting `150%` `ui_scale`, or duplicated domain bounds across crates.
4. **Leaky internal variants & scattered ban checks:** Exposing an internal-only variant on a public enum and rejecting it with scattered `if`/`match` checks across callers.
5. **Ad-hoc conversions & silent data/metadata drops:** Inline unit conversions (`20.0 * log10`, manual pan/dB math), NaN-unsafe `.clamp` calls, lossy headroom clamps, or secondary load/save paths dropping RIFF metadata or path relativization.
6. **Encapsulation leaks:** Shadow fields duplicating authoritative state, mutating `Project`/`LiveFlags` around `Document::commit`, bypassing undo coalescing, or `cadence-gui` reaching into `app.project()` / `app.view_state()`.
7. **Asymmetric coverage across sibling variants:** A capability wired for some variants (`Rack`, `Zone`, `Module`, `Send`, `EffectKind`, `TransformOp`, `ParamRef`) while silently missing for peers across UI creation, pointer ops, radials, MIDI Learn, Live CC Rec, Signal Graph, and Help.
8. **Unbounded I/O or missing dirty-state guards:** Raw `std::fs::read` / `File::open` without bounded caps (`store::read_bounded`), or destructive open/import/load/quit flows that skip `Confirm` (or save the wrong artifact when confirming unsaved takes vs. projects).

## 4. Verification Gates (Before Completing Work)
The gates certify a tree that is meant to be whole. While restructuring, expect the workspace not to build and leave it broken: never add a bridge, adapter, forwarder or re-export to keep an intermediate state compiling or passing, and never hold a change back until it is green. Say plainly what builds and what does not.

Run all applicable gates before reporting a restructuring milestone or any other change as complete, and report exact results:
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo clippy --no-default-features --all-targets -- -D warnings`
4. `cargo test -p cadence-engine --lib` (debug stack safety)
5. `cargo test --workspace` (all unit, integration, and headless GPU suites)
6. `cargo test --release --test audio_invariants` (required whenever touching `core`, `engine`, or `examples`)
7. Visually inspect regenerated Metal GPU PNGs via `read_file` whenever modifying GUI rendering or layouts (verifying [`docs/spec/design-system.md`](docs/spec/design-system.md) compliance across `85%`, `100%`, and `150%` `ui_scale` and dark/light themes when changing chrome or layout metrics).
8. Include **`### Smells / Follow-ups Spotted`** (or explicitly state `None spotted`) in every completion report.
