# Verification & Testing Architecture

Cadence enforces audio determinism, real-time safety, pure controller hermeticity, and GPU rendering correctness through automated CI gates (`.github/workflows/ci.yml` across Linux and macOS) and a 4-layer DSP/engine contract pyramid. Contributor rules live in [CONTRIBUTING.md](https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md) and [ARCHITECTURE.md](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md).

> **Related specifications:** [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Arrangement Space](spec/arrangement-space.md) · [Material & Timing](spec/material-and-timing.md) · [DSP & Audio Engine](spec/dsp-and-audio-engine.md) · [Lenses & Interaction](spec/lenses-and-interaction.md) · [Design System](spec/design-system.md) · [Protocols & Persistence](spec/protocols.md)

---

## Platform coverage

Each pull request to `main` runs formatting, Clippy, Rustdoc, the book, the full Linux workspace and release audio invariants. Linux uses software Vulkan with captures required so a missing adapter fails the job. For native changes, run the relevant platform tests locally before pushing.

A change to the workspace version in `Cargo.toml` also requires the macOS workspace and release audio checks. Pushes to `rc/**` and manual CI runs cover both platforms. Each merge to `main` runs the Linux checks again and saves their builds, so the next pull request doesn’t compile every dependency from scratch. Tests that record and play through the system’s own MIDI ports run on macOS only. To request a native check on a branch, run `gh workflow run ci.yml --ref <branch>`. Pages deploys separately from `main`.

Before tagging, [clear the open follow-ups](https://github.com/cadencefm/cadence/blob/main/CONTRIBUTING.md#follow-ups). Then verify that both platform jobs passed and compare `git rev-parse 'HEAD^{tree}'` on the merged release commit with the tested Git tree in the run summary under Linux audio and factory. When they match, use that run and its factory auditions. If the tree differs, either job was skipped, the summary is missing or an administrator bypassed the checks, dispatch CI on the intended revision and verify its SHA and results before publishing.

## Project capacity

Run `cargo capacity` from the checkout to compare how much music fits in an audio buffer. This runs a locked release build of the engine tests with device features disabled. After fetching dependencies once, set `CARGO_NET_OFFLINE=true` to run offline. The command atomically replaces `target/capacity.csv` on success. Copy it before running a second build. Normal workspace and device-free CI tests check the fixtures, routing, repeatability, timing arithmetic and heap guard without wall-clock thresholds.

To add a six-second passage from a local project, set `CADENCE_CAPACITY_PROJECT` to its absolute or checkout-relative JSON path. `CADENCE_CAPACITY_STEP` selects a zero-based start step, defaulting to 0. Choose an audible passage with time for warm-up. Samples must resolve from the project without global library roots. The CSV labels it `local` and omits its path. Record the project and asset versions alongside your results. Run from a Git checkout for revision and dirty-state metadata. Use `CADENCE_CAPACITY_HOST` to identify the hardware if automatic detection is unavailable or to include memory and power settings.

- **Compare like with like.** Hold the first lane fixed while adding idle racks. Compare the same 16 synth lines on one rack and 16 racks. The routed cases use an EQ on each instrument, four buses with Drive and four returns with chorus. Each instrument sends to one return. Signal Garden exercises a committed arrangement.
- **Read the matrix.** The main cases run for six seconds at 48 kHz and 128 frames. The routed 32-lane case and songs also run at 48 kHz with 64 and 512 frames and at 96 kHz with 128 frames. Chord runs last three seconds. Warm-up takes about 250 ms before each measurement.
- **Check overlap.** The default synth releases over 180 ms. At 120 BPM the chord cases attack together on 32 lanes every 500 ms. Compare `chord128` (437.5 ms gates) with `short128` (187.5 ms gates). Counts refer to note starts per beat. Releases and voice stealing affect simultaneous voices.
- **Read each row as one pass.** Warm-up and measured buffer counts are explicit. Compare the median of per-pass means and p99s. Keep the worst zero-based block and count of late buffers with the total. Percentages measure render time divided by buffer duration. These calls include scheduling delays and exclude device I/O. Confirm suspected dropouts on hardware.
- **Separate preparation from playback.** Score and engine columns give net bytes retained on the constructing thread, excluding project and preloaded sample payloads. Compile is the median of seven builds. Engine initialization includes shared state. Fader and frame-view medians time an in-memory playing controller and synthetic snapshots separately from audio, GPU and device delivery. Each render pass must match the first at the same settings, have audible finite samples and use no heap operations in the callback.

## Gesture checks

Run `cargo gestures` to exercise the editor’s projected hit maps, pointer gestures and command dispatch without opening a window. Pass a Rust test filter to narrow the run. For example, `cargo gestures mixer_shortcuts` starts playback in an in-memory song and checks what changes when the musician reaches from the Score into the Mixer and back. Check the intended target, untouched neighbors, focus and selection through the next gesture.

## Regression testing and quality assessment

Aim for production-grade results. State the intended improvement, what must remain stable and how to judge both **before** implementing a change.

- **Regression testing** asks what changed unexpectedly. With fixed inputs, seeds, clock, build and platform, use byte-identical comparisons for reproducible renders or unchanged paths. Use justified tolerances where a platform or format requires them. Attribute differences before accepting a new reference.
- **Quality assessment** asks whether the instrument is better. Set measurable bounds and try a real musical task. Listen at matched levels, then at the authored levels. Sweep across control settings, inspect transients, phase and tails, and try the busiest passage. For the editor, inspect useful detail and exercise the gesture during playback. For engineering, check the next caller and measure resource costs.

A repeatable render can sound bad. An improved render can differ intentionally. Explain the tradeoff, recalibrate affected sources and regenerate dependent outputs. Keep the tests for the desired behavior independent of the reference files.

### Automation timing targets

Use a sustained note and a short attack. Move a pair of sends in opposite directions, first with direct curves and then with one Macro. Keep an unrelated part playing. Judge the result at the destination. Compressing a long contour can yield a useful pulse at the same ratio that turns a short gate into timbre.

**Ordinary gestures**

- **Shape.** Compare the compiled target with the source and binding within `1e-6` at musical positions including both sides of a Hold edge and the peak of a Ramp. Try double time, half time, 3:2, reversal, joins, repeated cycles and a live ring wrap. Check that the preview conveys the motion and playback and export agree at the same settings.
- **Timing.** No movement before the intended frame. The first applicable target is due on the first frame at or after the edge, independent of callback partition. Compare the first changed sample, half-height and 90% crossings, and the error on a one-step ramp. For a clean, linear send, aim for normalized tracking error below `0.001` on the moving ramp. Measure deliberate smoothing separately. Listen for clicks on manual edits and never treat intentional pitch glide as automation latency.
- **Routing.** Equivalent direct and Macro paths should agree within `1e-6` at the same destination. Check simultaneous and inverted bindings and verify an override on one destination leaves the others alone. Out gain has two roles. Measure trim and scale separately and check their product.

**Experimentation and recovery**

- Push a pulse into audible modulation. Listen for useful changes in timbre, spurious tones, clicks and sudden jumps. Check the specific response of a continuous control and a note trigger. Show dense motion honestly in previews.
- Chain extreme transforms. Require finite, repeatable output, responsive edits and uninterrupted playback. Check the unaffected part. Turn back and undo separately, then save, reopen and render. Recover the original gesture from its source. Exact cancellation of extreme reciprocal stages is optional.
- Measure at 44.1, 48, 96 and 192 kHz. Compare matched release builds on the same host. Record lane storage, compilation and render cost separately. Keep callback work bounded and free of heap operations. Valid nested clocks must not require storage or iteration proportional to the product of their speed factors. Revisit a design if the common untransformed case costs more than 10% extra in repeated measurements.

Run `cargo run --locked --release --example automation` for a synthetic sustained note through two isolated returns. The shape rows compare compiled values against point queries and a rotated live window. Audio rows divide each rendered channel by its unmodulated reference. Times are relative to the start of the Hold or Ramp. The 125 ms Ramp should reach half level at 62.5 ms. The 3:2 Hold reports frames relative to its first interior edge. Append `-- --trace` for per-frame CSV at 48 kHz. The nested clock is probed in score space only. Inspect tracking errors and missing peaks even if both paths agree.

## 1. Compiler Guarantees Before Tests

Structural invariants — crate dependency firewalls, zero `serde` inside core/engine/app/gui, parse-don't-validate domain types, private clip/color constructors, cohesive traits, and exhaustive enum matching — are enforced by **Cargo and `rustc`** rather than fragile source-parsing meta-tests (see [ARCHITECTURE.md §4](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md)).

## 2. Mandatory Automated Verification Gates

| # | Gate Command | What It Verifies |
| :--- | :--- | :--- |
| 1 | `cargo fmt --all -- --check` | Uniform formatting across all crates, tests, and examples |
| 2 | `cargo clippy --workspace --all-targets -- -D warnings` | Zero lint warnings across default features (`audio`, `midi`, `gui`, `rbs`) |
| 3 | `cargo clippy --no-default-features --all-targets -- -D warnings` | Zero lint warnings in minimal headless configuration |
| 3a | `cargo clippy --workspace -- -D warnings` | The program builds without the test fixtures that tests and examples switch on |
| 4 | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | Rustdoc rejects warnings such as unresolved references to Rust items. |
| 5 | `cargo test -p cadence-engine --lib` | Debug stack safety (heap-boxed engine, voice pool, router, scratch, and active effects), `CheckedAllocator` zero-RT-allocation/drop proofs, and engine/routing contracts |
| 5a | `cargo test -p cadence-engine --no-default-features --lib` | Run the engine unit suite, including silent metering, without device backends. Linux CI checks this independently of the root headless build. |
| 6 | `cargo test --workspace` | Full workspace unit, integration, protocol, and headless Metal/Vulkan GPU suites |
| 7 | `cargo test --profile release-fast --no-default-features --test audio_invariants` | Release-mode determinism, offline-vs-real-time parity, pan/limiter/headroom laws, mixed-meter & sub-step timing, asset portability, and signal hygiene of the shipped examples |
| 8 | Visual PNG inspection *(on GUI edits)* | Visual review of headless Metal/Vulkan PNG renders across **`85%`, `100%`, and `150%` `ui_scale`** and both dark (`MidnightNeon` / `CadenceDark`) and light (`StudioLight`) themes per [Design System](spec/design-system.md) |

---

Set `CADENCE_DUMP_GPU_DIR` to a fresh directory for visual verification. The GPU and Slug suites require an available adapter when captures are requested. Without a capture request they can skip rendering on a machine without an adapter. Check the exported images at each scale before reporting visual coverage.

## Live mixer edits

Run the same gesture on the same machine before and after changing the live edit path.

```sh
cargo test --release --test integration -- --exact live_workflow::afterglow_fader_drag_updates_playback_and_undo_restores_the_mix --nocapture
```

The test drives the Anthem Lead fader through the pointer controller with simulated transport. For each move, it checks the host notification and the gain in both the document and the prepared score. It advances one step, checks the gain heard by the performance, then verifies the same path on undo. The timing covers each controller update, including preparation of the playback window. It excludes transport advancement, the GUI, control socket and device callback. Compare several runs under similar load. Only behavior determines pass or fail.

## Factory content and repeatability

Start at the repository root with Git LFS media present. Keep generated checks separate from changes to authored input. Only the explicit rebuild writes to the factory library.

```sh
cargo run --locked --profile release-fast --no-default-features --example factory -- check
cargo test --locked --profile release-fast --no-default-features --example factory
cargo test --locked --profile release-fast --no-default-features --test integration \
  external_presets::factory_sources_presets_samples_metadata_and_24khz_kit_audition_are_valid
```

For a deliberate sound change, edit the [source](guide/03-instruments-and-assets.md#make-your-own-909-kit) and run `cargo run --release --example factory -- rebuild`. Use `--kit tr-909` to limit either operation to one kit. Review every changed file. Include dependent examples, take journals and recordings with their inputs.

| Comparison | What must hold |
| --- | --- |
| Two fresh builds of one recipe | Identical bytes on the same build and host. A changed input must affect the intended outputs. |
| Checked-in kit against the current recipe | Verify ownership, names, presets, pad mapping, metadata and samples. A cross-host comparison permits at most one PCM16 code of rounding per sample with the same RIFF layout and metadata. |
| One performance repeated | Start from the same project, flags, assets, seeds and clock. Replay the same actions at the same boundaries. Compare authored state, active launches, timed changes, audio frames and reports. Ignore incidental paths and runtime load. |
| A synthesized kit and its sampled counterpart | Play the same notes. Inspect dynamics and tails by ear. The reference groove checks peak and RMS differences at 44.1 and 48 kHz and synth energy through 96 kHz. A sampled strike repeats the same captured waveform. |
| Different code or sound design | Explain the changed sound and regenerate the dependent outputs. Preserve timing, musical intent and signal integrity. Previous releases are listening references. |

### Listening review

```sh
review=$(mktemp -d)
cargo run --release --example audition -- --output "$review/sounds"
```

Open `review.md` in the output directory. Each passage has a portable project, a WAV and a signal report. Add `--compare /path/to/other/checkout` for paired renders of both libraries through this build of the engine. The Linux CI artifact **factory-auditions** includes the pull request base when available. For a DSP comparison, render each revision with its own binary and the same input.

Listen to sparse strikes, the dense backbeat, bass articulations, single notes and sustained voicings. Compare tone at matched playback level, then return to the authored levels to judge balance. For the specific 909, Acid 303 and Glass Pluck ensemble, check both kit variants with triads and sevenths across 44.1, 48 and 96 kHz. Keep the attacks together. The reference mix must leave at least 2 dB of peak headroom with the default Master and no limiter. Other instruments and arrangements have their own musical requirements.

The Rust builders for Afterglow, Glass Cathedral and Iron Circuit check their projects by default. Use `--analyze` to inspect the renderer's measurements, `--analyze --wav <new-path>` to keep the audio, `--output <new-path>` to stage a project or `--write` for a deliberate update of the canonical project. The example checks also replay JSONL builders and timed take scripts. Independently authored projects are validated and rendered directly.

## 3. DSP & Audio Engine Contract Pyramid

Core audio verification is deliberately decoupled from the example projects so new processors, operating modes, or routing topologies cannot slip past default patches:

1. **Exhaustive `StereoEffect` Contract Matrix (`crates/core/src/dsp/contract_tests.rs`):**
   - Exhaustive `match` factory over every processor kind and mode using non-neutral parameter pairs across `48 kHz` and `96 kHz`.
   - Verifies frame-vs-block parity across active/bypass/un-bypass and odd block sizes, silent-sleep equivalence (`is_quiet` + `advance_silent_frames` under concurrent parameter mutations), reset determinism, non-finite/hot input hygiene, and dynamics GR parity.
2. **Exhaustive Modular Voice & Rack Contract Matrix (`crates/engine/src/modular_voice/tests.rs`):**
   - Synthetic racks covering every module kind, filter/drive/loop/voice/resonator mode, and `z-1` 1-sample feedback path.
   - Verifies block-vs-frame parity, zero RT heap operations, runaway feedback stability, and complete post-gate tail retirement.
3. **Synthetic Engine Rig & Sleeping-vs-Awake Oracle (`crates/engine/`):**
   - Self-contained multi-bar synthetic rig exercising all 8 non-neutral studio processors, chained bus routing, parallel sends, sidechain ducking, chained PDC, sleeping channels under continuous automation, fractional sub-step offsets, drum choke groups, mono legato, per-note `Control` locks, and off-RT hot-swaps.
   - Verifies arbitrary block-size parity (`1..512`), `CheckedAllocator` zero-RT-allocation/drop proofs, deterministic parallel stem exports, transport-step preservation across device reconfigures, and sleeping-vs-awake output/meter parity.
4. **Example Signal Hygiene & Mixed-Meter Timing (`tests/audio_invariants.rs`):**
   - Validates every song in `examples/`, and the takes shipped with them, for schema validity, repo-relative asset portability, finite audible levels, zero digital clipping (`!clipped` and `0` full-scale samples), bounded DC offset, and clean tail decay, plus sample-accurate mixed-meter and fractional sub-step timing.

---

## 4. Core, Controller, Protocol & GPU Suites

- **Pure Core & Edge Codecs (`crates/core/`, `crates/formats/`):** Domain validation and parse-don't-validate boundaries, `Node` DAG evaluation & `BarMap` meter mapping, 5-tier parameter resolution, sample-rate-invariant DSP unit suites (`44.1 / 48 / 96 / 192 kHz`), RIFF metadata codecs, crash-safe `.take.jsonl` journals, bounded I/O, and clean-room `.rbs` import (`tests/rbs_import.rs`).
- **Pure Headless Controller (`crates/app/`):** Hermetic in-memory testing via `MemoryHostIo` (zero disk, `$HOME`, private `./samples/`, audio, MIDI, or GPU reliance) verifying declarative keymap collision freedom, BSP Lens tiling, `Follow`/`Pin`, zero-modal creation, composable overlays, revision-guarded `PreviewSession` rollback, confirm guards, MIDI learn/recording, and take workflows.
- **Host Protocols, `--ctl`, MCP & CLI (`tests/integration.rs`):** Bounded `--script`/`--stdio`/`--ctl`/`cadence mcp` dispatch (`state`, `meters`, `keys`, `pointer`, `screenshot`, `action`, `listen`), optimistic revision guards, 24-bit recording, `--key-script`, `--check`, `--render`, `--stems`, `--render-kit`, `--import`, and `--recover`.
- **Headless Metal/Vulkan GPU Suite (`crates/gui/tests/`):** Renders `FrameView`s through pooled `HeadlessGpu`s that share one device per process, across all 3 themes and `85%`/`100%`/`150%` `ui_scale`, verifying 100% textureless `Slug` vector typography (zero `.notdef` glyphs), co-emitted `HitMap` pointer dispatch, drag gestures, dwell-free radials, unified Rack & Mixer rendering, shared `cable_graph` rendering, and balanced `DisplayList` clipping.

## 5. Musical workflow verification

Record the commit, platform, build options, device, fixture and observed result with each check. Distinguish actual live playback from an offline render, hardware from simulated input and opening a command from completing its workflow. A passing controller test cannot establish how readily a musician can reach an action.

| Exercise | Observable result |
| --- | --- |
| First session | From a clean checkout with Git LFS assets, start Material Sketch with isolated preferences, play it and find the Bank, a source and its instrument. From Moving, follow Moving Lead to Harmony, find Bass notes as another consumer, then return to the same occurrence. Check the return trip after pinning and maximizing a tile. Create a phrase from an empty project through the GUI, edit several notes together, undo, save and reopen it. |
| Shared material | In Afterglow, pin Chord Cell through Arp Shimmer and select Lush Pad in Score. Follow the respective Sound Rack links to Glass Arp and Supersaw. Return to the same step and visit. Check a visit edit against the other Build and undo. |
| Timing | Compare a 14-step phrase against a 16-step bar. Check reversed and scaled readers, an offset branch, a pickup and explicit Silence against the evaluated events. |
| Performance | Stage a launch at a cycle boundary, record a take, reopen and replay it. Compare the chosen [kept intervals](spec/material-and-timing.md#keeping-a-performance) with replay, including a change inside a bar. Check cancellation, undo and recovery after a failed save. |
| Audio and control | Verify device status, output and input monitoring, MIDI Learn, release on loss of input, and the distinction between a ride and a written value. Render an example and its stems, reopen a bundle away from its original assets and compare the audible result. |
| Remote operation | Use an explicit socket in an isolated session. Verify the project and revision, execute an edit and reject a stale request. Compare state, rendered frame, speaker tap and a render of the corresponding passage. |
