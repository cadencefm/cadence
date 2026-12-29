# Contributing to Cadence

Start with [the touchstone](AGENTS.md#the-touchstone). When changing an interface, show how a new caller uses it and what prevents that caller from bypassing the owner. Ask an independent reviewer to try a different caller.

Pursue production-grade quality. Describe the musical outcome and the tradeoffs you will measure before coding. Feel free to change established behavior when you can demonstrate a better result. Separate [regression testing and quality assessment](docs/verification.md#regression-testing-and-quality-assessment) in your review, including any deliberate changes to reference assets.

When a change affects sound or interaction, [try the full range during playback](ARCHITECTURE.md#musical-intent). Describe what happens to the selected part, its neighbors and the next gesture when you turn back or undo.

## Core Engineering & Repository Rules

- **Private `./samples/` folder:** The gitignored root `./samples/` directory is private and must never be read, copied, committed, packaged, depended on in code or tests, or shown in captures. Use `--sample-roots-only` with explicit `--sample-dir` roots for shareable sessions, and build synthetic fixtures (e.g., via `tempfile::tempdir()` and `tests/common/mod.rs`) in all tests.
- **100% MIT licensed & self-contained assets:** Shipped presets (`presets/`), factory drum samples (`factory-samples/`), app icons (`assets/icons/`), and example audio are original MIT-licensed assets, and each example folder carries its own license note. Binary audio and video assets (`*.wav`, `*.flac`, `*.mp4`, etc.) use Git LFS; PNG screenshots and icons are stored directly in Git.
- **Pre-release — zero legacy:** Never add backwards-compatibility shims, schema migration converters, transitional adapters, or dead-code fallbacks. When a model or interface needs to change, replace it cleanly and update all callers, tests, examples, and docs together.
- **Single Point of Truth (SPOT) & DRY:** Every piece of math, validation, parameter parsing/formatting, preset/metadata loading, and state transition lives in one authoritative module and is composed by all consumers.
- **Pull-request workflow:** Open PRs targeting `main`. CI (`.github/workflows/ci.yml`) gates merges on formatting, strict Clippy (full workspace + headless `--no-default-features`), Linux workspace tests with software Vulkan, release audio invariants and the `mdBook` build. Workspace version changes also require macOS tests. See [platform coverage](docs/verification.md#platform-coverage) for release and manual runs.

## Crate Boundaries & Hard Invariants

Read the [workspace boundaries](ARCHITECTURE.md#workspace-crate-boundaries) and [engineering rules](AGENTS.md) before changing a subsystem. The architecture owns crate dependencies, session ownership and real-time invariants. Check [open issues](https://github.com/cadencefm/cadence/issues) and [milestones](https://github.com/cadencefm/cadence/milestones) before extending an interface. Link the relevant issues in your PR, include verification results and keep incomplete work open.

For example, a new parameter needs a single domain descriptor and a single edit path for the keyboard, pointer and MIDI. The app projects the result into `FrameView`. The GUI draws the control with [theme tokens and shared widgets](docs/spec/design-system.md) and dispatches typed actions. Keep file formats and wire encodings at their respective edges.

## Follow-ups

Before changing a subsystem, check [unplanned follow-ups](https://github.com/cadencefm/cadence/issues?q=is%3Aissue+is%3Aopen+label%3Afollow-up+no%3Amilestone) and filter by area, for example [GUI](https://github.com/cadencefm/cadence/issues?q=is%3Aissue+is%3Aopen+label%3Afollow-up+no%3Amilestone+label%3Agui). Finish the ones your change touches.

- **Fix it by default.** Before merging, resolve defects the change introduced, breaches of hard invariants, and anything bad in the code you are changing or that pushes you into a workaround. Give each fix its own small commit and record the check in the PR.
- **Check the evidence.** Drop unsupported suspicions after investigating them. Explain rejected review findings in the PR. A failed test counts even if a rerun passes. Record the command, environment and pass/fail counts separately from any suspected cause.
- **Ask about the rest.** When a fix is unrelated, or bigger than the change itself, bring the maintainer one line: where it is, what it causes and which open issue it belongs to. File or edit an issue only on their yes.
- **Find the owner.** Search open and closed issues by symptom and subsystem. Reuse an open match. For a recurrence, reopen the same issue when appropriate or link a new one to its predecessor. Add evidence only when it changes what the next person needs to know.
- **Group by outcome.** Combine findings as checklist items when one owner can address them in one reviewable change with a shared acceptance check. Split work that can ship independently. Open a new issue only when no open issue covers the consequence and there is a concrete next check. Include a source permalink or failing run.
- **Clear the list before each tag.** Go through every [open follow-up](https://github.com/cadencefm/cadence/issues?q=is%3Aissue+is%3Aopen+label%3Afollow-up). Merge it into the issue that owns it, give it a milestone or close it.

For example, collect repeat failures of stale socket recovery on the same issue. A broken command parser needs a different test and can ship separately.

Give an agreed follow-up the `follow-up` label with its area and kind, and link it in the PR before merge. Use `Refs` for partial work, check off verified items and use `Closes` only when the whole issue is satisfied. Assign a milestone only when the release needs that outcome.

## Verification Gates

Run the [applicable local gates](AGENTS.md#4-verification-gates-before-completing-work) before opening a PR or completing a milestone. [Verification and testing](docs/verification.md) describes what each suite exercises, including the headless audio configuration used in CI.

### Headless GPU tests and visual inspection

Whenever modifying `crates/gui` rendering, shaders, themes, or deck layouts, run the headless `wgpu` test suite and visually inspect regenerated PNGs:

```sh
cargo test -p cadence-gui --test gpu
```

Set `CADENCE_DUMP_GPU_DIR` to dump rendered Metal/Vulkan PNGs for visual inspection without launching an interactive window (for example, `CADENCE_DUMP_GPU_DIR=/tmp/cadence-gpu-check cargo test -p cadence-gui --test gpu`, or filter a single module such as `mixer_and_metering`).

Keep [docs/verification.md](docs/verification.md) aligned with the automated test layers and gates rather than duplicating per-song numeric render logs across docs.

## Examples, Presets & Docs

- **[Factory verification and listening](docs/verification.md#factory-content-and-repeatability).** Run `cargo run --release --example factory -- check` to verify the library and `cargo run --release --example audition -- --output tmp/listening` to render editable comparisons in a new directory. Review deliberate changes by ear and include the regenerated outputs in the same PR.
- **Reproducible examples & kits:** Example songs are generated reproducibly through Rust score builders (`examples/*/build.rs`, e.g. `cargo run --release --example build-afterglow -- --analyze`) or real controller key scripts (`*.keys.jsonl`) verified in integration tests (`tests/integration/cli.rs`). Drumkit sample packs and `v1` Rack kit presets can be baked reproducibly via `cadence --render-kit`.

### Writing documentation

**Teach the musical possibility first, the gesture second, and the mechanism when understanding it gives the musician more power.**

For example, try opening a filter on the accents of a phrase. Move the phrase two bars later. Should the accents follow it? [Modulation and live values](docs/guide/05-macros-and-modulation.md#choose-what-the-control-follows) shows how that answer determines where to put the control.

Give the reader a starting song or an empty lane, a short action to try during playback and something specific to listen or look for. Check the next gesture and how to get back. Link to the detailed reference once the reader has a reason to use it.

Describe the shipped workflow in the [guide](docs/guide/README.md), the target contracts in the [architecture](ARCHITECTURE.md) and [specifications](docs/spec/lenses-and-interaction.md), and outstanding work in [GitHub Issues](https://github.com/cadencefm/cadence/issues). Build the site with `mdbook build` and check links in the rendered pages as well as the Markdown sources.
