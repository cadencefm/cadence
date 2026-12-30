# Cadence Agent & Engineering Guidelines

## The touchstone

**If a competent Rust developer opened this crate with no knowledge of our conversations, would the easiest way to make the next change also be the right one?**

**Can the musician accomplish the task confidently, expressively and without interrupting their musical thought?**

**Aim for the best production-grade instrument we can build.** Define what a musician should hear, see or be able to do before choosing the implementation. Challenge the current design when a better one is possible. Apply the same standard to responsiveness, resource use and the Rust interface.

**Make experimentation safe without making it tame.** Try a musically useful setting, push it to an extreme during playback, then come back. Preserve the musician’s control, source material and unrelated parts. Judge deliberate timbre separately from unintended clicks, instability and dropouts. See [musical intent](ARCHITECTURE.md#musical-intent).

Report regression testing and quality assessment separately. Use byte-identical checks for deterministic outputs that must stay fixed. Judge improvements against the musical target in context. When a change sounds better, explain why, recalibrate affected sounds and regenerate their references. See [verification](docs/verification.md#regression-testing-and-quality-assessment).

For musician-facing docs, follow [Writing documentation](CONTRIBUTING.md#writing-documentation). **Teach the musical possibility first, the gesture second, and the mechanism when understanding it gives the musician more power.** Try the steps from the reader’s starting state and verify the result you promise.

When starting or resuming work, trace one likely change from the caller to the owner. If getting it right depends on remembering a warning, change the interface so the mistake cannot compile or write a behavioral test that catches it.

For changes a musician can see, hear or use, exercise the [musical task](ARCHITECTURE.md#musical-intent) during playback. Preserve what works well. Correct broken expectations and improve a design where the musical task demonstrates a benefit. For input changes, try the next gesture too, with the pointer hand still on the instrument and the other hand near WASD.

Read [`ARCHITECTURE.md`](ARCHITECTURE.md) and this file before designing, editing, or reviewing code in this repository.

## 1. Core Engineering Philosophy
- **Pre-release — zero legacy:** Never add backwards-compatibility shims, schema converters, transitional adapters, or dead-code fallbacks. When a model or interface is wrong, replace it cleanly and update all callers, tests, and examples together.
- **Git is for history — code describes the present:** Never write filenames, test names, fixtures, docstrings, comments, or strings narrating prior audits, wave/track/sprint/phase/item numbers (`Wave*`, `Track*`, `Sprint*`, `Phase*`, `B1`/`C11`/`D17`/`E1`/`F3`/`H12`), `"smell"`/`"sweep"`/`"followup"`/`"regression"` grab-bags, historical workarounds, retired architectures (`v4`/`v5`/`v6`, `TUI`, `MultiSampler`, `SynthPatch`, `DrumKit`, `Mode::Edit`, `glyphon`), or `"fix for X"` lore. Code, tests, and comments must always describe the current domain and invariants directly.
- **Compile-time encapsulation, SPOT & DRY:** Follow the subsystem boundaries and idiomatic Rust patterns in [`ARCHITECTURE.md`](ARCHITECTURE.md). Enforce invariants through types, private fields, cohesive traits, exhaustive matches, and Cargo crate firewalls rather than prose disclaimers or brittle source-scanning meta-tests.
- **100% MIT licensed & self-contained tests:** Never read, copy, commit, or depend on the private gitignored `./samples/` folder in code or tests. All tests must build synthetic fixtures (e.g., via `tempfile::tempdir()`) or use committed MIT demo assets.
- **Pushing to `origin`:** You may push to `origin` after clean, verified local commits or merges. **Never rewrite remote history or force-push** (`--force`, `--force-with-lease`, etc.) without explicit user discussion.

### Planning and parallel ownership

- [`ARCHITECTURE.md`](ARCHITECTURE.md) and [`docs/spec/`](docs/spec/lenses-and-interaction.md) describe the target contracts. [GitHub Issues](https://github.com/cadencefm/cadence/issues) tracks open implementation work, defects and cleanup. [Milestones](https://github.com/cadencefm/cadence/milestones) group agreed release requirements. Preserve unfinished work when closing verified parts.
- Before changing a subsystem, identify the owning type, the authoritative transition or calculation, and the related issues and dependencies. Fix a missing boundary before extending behavior that relies on it. Bring an unresolved gap to the maintainer [as you would a smell](#3-code-smell-radar--fix-what-you-find).
- Parallel assignments need explicit file or API ownership. Coordinate shared type changes before migrating call sites. Integration includes testing the combined tree and exercising the user workflow. Passing an isolated crate suite alone cannot close a cross-crate item.
- If a feature needs `&mut App`, a wider dependency, a mutable accessor or a second copy of a rule, first check the [owner’s interface](ARCHITECTURE.md#designing-a-controller-boundary). Give the caller the smallest operation it needs. Migrate all callers and remove the bypass in the same change. Keep the owner’s fields private in a module separate from its callers. Crate-root privacy still lets descendants reach the fields.
- When several inputs promise the same action, find the owning operation before writing a new branch. Handlers supply intent. The owner decides validity and effects. Avoid returning raw mutable state or making the caller repeat a precondition. An overridable default trait method cannot guarantee a mandatory check.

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

## 3. Code Smell Radar — Fix What You Find
**Don’t ignore something bad because it was there before you.** Fix it on the same branch, in its own small commit, when it is in the code you are changing or pushes you into an awkward choice. A workaround means the fix belongs to this change.

When the fix is unrelated, or bigger than the change itself, ask the maintainer. Give one line with the `file:line`, the consequence and the open issue it belongs to. File or edit an issue only on their yes. Reviewers and sub-agents report to the integrating agent, who checks the [follow-ups](CONTRIBUTING.md#follow-ups) and asks once.

Look for:

1. **God-structs & monolithic match ladders:** Adding new state fields onto `App` instead of an owned sub-controller/Lens, or adding parallel N-variant `match` arms instead of composing a shared trait or metadata table.
2. **Snowflake paths & backdoor constructors:** A preset, command, or special flag creating or mutating an entity outside the canonical domain/UI path.
3. **Duplicate logic, drifted SPOTs & magic literals:** Copy-pasted parsers, formatters, DSP/curve formulas, validation rules, undo/commit pipelines, ad-hoc `font.* ± N` or alpha/glow floats, unscaled px ceilings fighting `150%` `ui_scale`, or duplicated domain bounds across crates.
4. **Leaky internal variants & scattered ban checks:** Exposing an internal-only variant on a public enum and rejecting it with scattered `if`/`match` checks across callers.
5. **Ad-hoc conversions & silent data/metadata drops:** Inline unit conversions (`20.0 * log10`, manual pan/dB math), NaN-unsafe `.clamp` calls, lossy headroom clamps, or secondary load/save paths dropping RIFF metadata or path relativization.
6. **Encapsulation leaks:** Shadow fields duplicating authoritative state, mutating `Project`/`LiveFlags` around `Document::commit`, bypassing undo coalescing, or `cadence-gui` reaching into `app.project()` / `app.view_state()`.
7. **Asymmetric coverage across sibling variants:** A capability wired for some variants (`Rack`, `Zone`, `Module`, `Send`, `EffectKind`, `TransformOp`, `ParamRef`) while silently missing for peers across UI creation, pointer ops, radials, MIDI Learn, Live CC Rec, Signal Graph, and Help.
8. **Unbounded I/O or missing dirty-state guards:** Raw `std::fs::read` / `File::open` without bounded caps (`store::read_bounded`), or destructive open/import/load/quit flows that skip `Confirm` (or save the wrong artifact when confirming unsaved takes vs. projects).

## 4. Verification Gates (Before Completing Work)

Before landing code, have someone who did not write it read the whole diff against the hard invariants and smell radar. The reviewer independently picks a plausible next caller and tries the most tempting mistake. Show where Rust rejects it or which behavior exposes it. The reviewer also asks: **what was changed only to satisfy a check?** If a name, wording or structure changed to get past a test or lint that was wrong, undo it and fix or remove the check in the same change. Resolve findings before landing. For performance claims, measure the same operation on the same project and build profile before and after.

Run all applicable gates after your final edit and report exact results:
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo clippy --no-default-features --all-targets -- -D warnings`
4. `cargo clippy --workspace -- -D warnings` (the program without the fixtures that tests and examples switch on)
5. `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
6. `cargo test -p cadence-engine --lib` (debug stack safety)
7. `cargo test --workspace` (all unit, integration, and headless GPU suites)
8. `cargo test --release --test audio_invariants` (required whenever touching `core`, `engine`, or `examples`)
9. `cargo run --locked --profile release-fast --no-default-features --example factory -- check` (required whenever touching `core`, `engine`, `formats`, `presets`, `factory-sources`, or `factory-samples`; [rebuild and review](docs/verification.md#factory-content-and-repeatability) any kit it reports)
10. Visually inspect regenerated Metal GPU PNGs via `read_file` whenever modifying GUI rendering or layouts (verifying [`docs/spec/design-system.md`](docs/spec/design-system.md) compliance across `85%`, `100%`, and `150%` `ui_scale` and dark/light themes when changing chrome or layout metrics).
11. Say in the completion report what you fixed along the way and what you need the maintainer to decide.
