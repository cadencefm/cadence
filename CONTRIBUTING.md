# Contributing to Cadence

Thank you for contributing to Cadence. Before designing, editing, or reviewing code, please read these repository rules, the [architecture](ARCHITECTURE.md) and the [engineering guidelines](AGENTS.md).

## Core Engineering & Repository Rules

- **Private `./samples/` folder:** The gitignored root `./samples/` directory is private and must never be read, copied, committed, packaged, depended on in code or tests, or shown in captures. Use `--sample-roots-only` with explicit `--sample-dir` roots for shareable sessions, and build synthetic fixtures (e.g., via `tempfile::tempdir()` and `tests/common/mod.rs`) in all tests.
- **100% MIT licensed & self-contained assets:** Shipped presets (`presets/`), factory drum samples (`factory-samples/`), app icons (`assets/icons/`), and example audio are original MIT-licensed assets, and each example folder carries its own license note. Binary audio and video assets (`*.wav`, `*.flac`, `*.mp4`, etc.) use Git LFS; PNG screenshots and icons are stored directly in Git.
- **Pre-release — zero legacy:** Never add backwards-compatibility shims, schema migration converters, transitional adapters, or dead-code fallbacks. When a model or interface needs to change, replace it cleanly and update all callers, tests, examples, and docs together.
- **Single Point of Truth (SPOT) & DRY:** Every piece of math, validation, parameter parsing/formatting, preset/metadata loading, and state transition lives in one authoritative module and is composed by all consumers.
- **Pull-request workflow:** Open PRs targeting `main`. CI (`.github/workflows/ci.yml`) gates merges on formatting, strict Clippy with and without the `gui` feature, the Linux and macOS test suites, the documentation build and the `mdBook` site.

## Where things go

The [architecture](ARCHITECTURE.md#the-workspace) divides the workspace into crates and says what each may depend on. Each crate's documentation says how to add to it: a capability to the session, a lens, overlay, widget or command to the workspace, a kind of leaf to the view. Build it with `cargo doc --workspace --no-deps --open`.

For example, a new parameter is one row in the table of the crate that owns it. The keyboard, the pointer, a controller, the control protocol and the file format all read that row, and nothing else formats, parses or bounds the value.

Cadence is being rebuilt on this structure. [`REFACTOR.md`](REFACTOR.md) says what is built and what comes next.

## Verification

Run the [gates](AGENTS.md#4-verification-gates) before opening a PR. [Verification](docs/verification.md) describes how sound and the screen are checked beyond them.

## Examples, presets and documentation

- **Content.** Shipped presets, factory kits and example projects are original MIT-licensed work. A deliberate change to how one sounds is reviewed by ear.
- **Documentation.** Describe the shipped workflow in the [guide](docs/guide/README.md), behaviour a musician or a client can rely on in the [specifications](docs/spec/lenses-and-interaction.md), and structure in the [architecture](ARCHITECTURE.md) and the crate documentation. Track outstanding work in [GitHub Issues](https://github.com/cadencefm/cadence/issues). Build the site with `mdbook build`.
