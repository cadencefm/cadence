# cadence-core

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/core](../crates/core/). Follow the [musical model](../docs/spec/material-and-timing.md) and [DSP contract](../docs/spec/dsp-and-audio-engine.md) from construction through evaluation. Reject invalid input at construction and keep expressive domain queries available to every consumer.

## Domain entry and bounds

Keep identity, validated names, pitch, tempo, gates and configuration semantics here. Trace parse and constructor paths from codecs, App edits, presets and examples. Check non-finite input, invalid references, empty names and exact legal endpoints. Keep representations private where invalid construction is possible.

- [ ] [`Cargo.toml`](../crates/core/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/core/src/lib.rs)
- [ ] [`src/domain.rs`](../crates/core/src/domain.rs)
- [ ] [`src/music.rs`](../crates/core/src/music.rs)
- [ ] [`src/config.rs`](../crates/core/src/config.rs)

## Material and ownership

**Grouped sheet edits from b6bcc292.** Codex removed the app's partial edit interpreter. [SheetEdits](../crates/core/src/material/mutate.rs#L21) uses core mutation to prepare successive placement and Silence writes, preserving earlier changes to the same section or visit. The intermediate project stays private. Only the combined edit list reaches document validation and history. Check pickup overlaps and repeated section uses alongside the remaining sheet traversal review.

Project and its material graph own references, placements, conductor sheets and mutations. Verify references through branch, unlink, remove, scope override, mute, bypass and undo. Distinguish silence blocking lower sheets from absent placement. Demo creation must obey the same domain constraints.

**Launch validation from 41339bb7.** Codex traced stored slots, [direct and staged launches](../crates/app/src/live_session/staging.rs#L97), take headers and [replayed events](../crates/core/src/take.rs#L924) to [Project](../crates/core/src/material/set.rs#L221). Each checks the destination lane, playable output and signed offset bound. Verify pending launches across intervening graph edits when reviewing the performance clock.

- [ ] [`src/material/types.rs`](../crates/core/src/material/types.rs)
- [ ] [`src/material/mod.rs`](../crates/core/src/material/mod.rs)
- [ ] [`src/material/mutate.rs`](../crates/core/src/material/mutate.rs)
- [ ] [`src/material/set.rs`](../crates/core/src/material/set.rs)
- [ ] [`src/material/sheets.rs`](../crates/core/src/material/sheets.rs)
- [ ] [`src/material/validate.rs`](../crates/core/src/material/validate.rs)
- [ ] [`src/material/demo.rs`](../crates/core/src/material/demo.rs)
- [ ] [`src/material/tests.rs`](../crates/core/src/material/tests.rs)

## Evaluation and score

**Recording from 8d877384.** [Pitch spelling](../crates/core/src/material/eval.rs#L2752) and playback share effective lane and placement transpose. The signed inverse checks the sounded pitch before accepting a degree. [Input through trace](../crates/app/src/controller/hardware/midi/tests.rs#L346) covers MIDI 4 through +12 and 124 through −12. Include a degree beyond the representable range and conductor harmony at the same step when reviewing parameter resolution. Separately verify what each downstream Material transform does to the authored pitch.

One scoped graph traversal should drive evaluation, compilation, warnings and traces. Compare `material/compile.rs:255,328` with App control discovery and `material/eval.rs:1512` with `compile.rs:1583`. Trace a multi-parent graph with shifted inputs, bypass and different readers. Playback and event provenance must agree on occurrence, pitch and timing.

- [ ] [`src/evaluate.rs`](../crates/core/src/evaluate.rs)
- [ ] [`src/material/compile.rs`](../crates/core/src/material/compile.rs)
- [ ] [`src/material/eval.rs`](../crates/core/src/material/eval.rs)
- [ ] [`src/material/eval_events.rs`](../crates/core/src/material/eval_events.rs)
- [ ] [`src/material/trace.rs`](../crates/core/src/material/trace.rs)
- [ ] [`src/material/meter.rs`](../crates/core/src/material/meter.rs)
- [ ] [`src/score.rs`](../crates/core/src/score.rs)

## Clocks and observations

**Capture from 8adc2c50.** [CaptureClock](../crates/core/src/runtime.rs#L226) fixes a recording's rate and signed trim. The [arm](../crates/core/src/runtime.rs#L208) combines both hardware buffers, mixer latency and manual adjustment once. Keep the physical timing check open alongside the engine and host review.

Live performance, arrangement, replay and follow queries share tempo, meter, restart, override and wrap arithmetic. Verify a restarted, shifted override during a conductor transition. Include rests and the difference between scheduled and heard events. Telemetry at `runtime.rs:229` defines capture time and delay units consumed by App and host.

- [ ] [`src/arrangement_view.rs`](../crates/core/src/arrangement_view.rs)
- [ ] [`src/follow.rs`](../crates/core/src/follow.rs)
- [ ] [`src/live.rs`](../crates/core/src/live.rs)
- [ ] [`src/material/live.rs`](../crates/core/src/material/live.rs)
- [ ] [`src/playback.rs`](../crates/core/src/playback.rs)
- [ ] [`src/playback/clocks.rs`](../crates/core/src/playback/clocks.rs)
- [ ] [`src/timeline.rs`](../crates/core/src/timeline.rs)
- [ ] [`src/runtime.rs`](../crates/core/src/runtime.rs)

## Parameters and controller data

Resolve metadata, ranges, units, capabilities and effective value precedence for every address family. Preserve configurable macro ranges and distinguish relative neutral from absolute inputs in `midi_map.rs:107`. Compare the same address in an authored edit, playback and feedback. Keep MIDI device access in engine.

- [ ] [`src/params.rs`](../crates/core/src/params.rs)
- [ ] [`src/params/score.rs`](../crates/core/src/params/score.rs)
- [ ] [`src/macros.rs`](../crates/core/src/macros.rs)
- [ ] [`src/midi_map.rs`](../crates/core/src/midi_map.rs)

## Rack and routing

Rack, zone, module and effect definitions own valid wiring and parameter identity. Trace source, sidechain, modulation, send, output and bus routing through validation and compilation. Verify bypass, role-specific capabilities, missing endpoints, cycles and defaults in direct authoring and presets. Keep patch identity distinct from invocation context.

- [ ] [`src/rack/compile.rs`](../crates/core/src/rack/compile.rs)
- [ ] [`src/rack/mod.rs`](../crates/core/src/rack/mod.rs)
- [ ] [`src/rack/modules.rs`](../crates/core/src/rack/modules.rs)
- [ ] [`src/rack/params.rs`](../crates/core/src/rack/params.rs)
- [ ] [`src/rack/templates.rs`](../crates/core/src/rack/templates.rs)
- [ ] [`src/rack/tests.rs`](../crates/core/src/rack/tests.rs)
- [ ] [`src/rack/types.rs`](../crates/core/src/rack/types.rs)
- [ ] [`src/mixer/effect_params.rs`](../crates/core/src/mixer/effect_params.rs)
- [ ] [`src/mixer/effects.rs`](../crates/core/src/mixer/effects.rs)
- [ ] [`src/mixer/flags.rs`](../crates/core/src/mixer/flags.rs)
- [ ] [`src/mixer/mod.rs`](../crates/core/src/mixer/mod.rs)
- [ ] [`src/mixer/rack.rs`](../crates/core/src/mixer/rack.rs)
- [ ] [`src/mixer/tests.rs`](../crates/core/src/mixer/tests.rs)
- [ ] [`src/mixer/validate.rs`](../crates/core/src/mixer/validate.rs)
- [ ] [`src/presets.rs`](../crates/core/src/presets.rs)

## Samples and grooves

Codex from 8f84dd66 replaced separate path walks with [sample bindings](../crates/core/src/assets.rs#L26) for command collision checks, assignment validation and decoded media invalidation. [GeneratedSample](../crates/core/src/sampler.rs#L1142) pairs decoded data with a checked relative path. [Catalog publication](../crates/core/src/sampler.rs#L1477) reuses that buffer. Verify bounded growth at the library entry limit, active search with an in-flight decode and canonical aliases introduced between validation and publication.

Core owns sample metadata, supported audio formats, readiness and filter pattern lookup. Audit bounded decode, crop, loop, slice labels, missing resources and repeated module identities. Supply explicit bank context to slot resolution at `filter_patterns.rs:508`. Compare identical authorized input across preview, live playback and export.

- [ ] [`src/assets.rs`](../crates/core/src/assets.rs)
- [ ] [`src/assets/bundle.rs`](../crates/core/src/assets/bundle.rs)
- [ ] [`src/sampler.rs`](../crates/core/src/sampler.rs)
- [ ] [`src/sampler/tests.rs`](../crates/core/src/sampler/tests.rs)
- [ ] [`src/filter_patterns.rs`](../crates/core/src/filter_patterns.rs)

## DSP

Each processor or numeric conversion owns its units, bounds, coefficient updates and state transitions. Follow the core algorithm into engine processing and App plots. Check finite output, reset state, extreme rates, deterministic seeds, stereo behavior, meter laws and float headroom. Quantize only at output edges.

- [ ] [`src/dsp/biquad.rs`](../crates/core/src/dsp/biquad.rs)
- [ ] [`src/dsp/chorus.rs`](../crates/core/src/dsp/chorus.rs)
- [ ] [`src/dsp/contract_tests.rs`](../crates/core/src/dsp/contract_tests.rs)
- [ ] [`src/dsp/delay.rs`](../crates/core/src/dsp/delay.rs)
- [ ] [`src/dsp/dynamics.rs`](../crates/core/src/dsp/dynamics.rs)
- [ ] [`src/dsp/env.rs`](../crates/core/src/dsp/env.rs)
- [ ] [`src/dsp/filter.rs`](../crates/core/src/dsp/filter.rs)
- [ ] [`src/dsp/gain.rs`](../crates/core/src/dsp/gain.rs)
- [ ] [`src/dsp/lofi.rs`](../crates/core/src/dsp/lofi.rs)
- [ ] [`src/dsp/math.rs`](../crates/core/src/dsp/math.rs)
- [ ] [`src/dsp/meter.rs`](../crates/core/src/dsp/meter.rs)
- [ ] [`src/dsp/mod.rs`](../crates/core/src/dsp/mod.rs)
- [ ] [`src/dsp/noise.rs`](../crates/core/src/dsp/noise.rs)
- [ ] [`src/dsp/osc.rs`](../crates/core/src/dsp/osc.rs)
- [ ] [`src/dsp/resample.rs`](../crates/core/src/dsp/resample.rs)
- [ ] [`src/dsp/resonator.rs`](../crates/core/src/dsp/resonator.rs)
- [ ] [`src/dsp/reverb.rs`](../crates/core/src/dsp/reverb.rs)
- [ ] [`src/dsp/sampler_voice.rs`](../crates/core/src/dsp/sampler_voice.rs)
- [ ] [`src/dsp/saturate.rs`](../crates/core/src/dsp/saturate.rs)
- [ ] [`src/dsp/slice.rs`](../crates/core/src/dsp/slice.rs)

## Persistence primitives and takes

[Folder publication](../crates/core/src/store.rs#L358) now stages both portable bundles and sets of stems. [Late arrivals](../crates/core/src/store.rs#L814) cover a competing writer, symlink and interrupted build. Verify a preexisting empty directory on Windows and directory durability where syncing metadata is unsupported.

Byte limits, atomic publication and journal ownership protect unrelated files. [CreateNew](../crates/core/src/store.rs#L275) claims an unused name at publication. [Journal cleanup](../crates/core/src/store.rs#L661) verifies directory and file identity before deletion. Verify unsupported filesystems and capacity limits, partial records, stale handles, write failure and editable keep ranges. If stable identity or hard links are unavailable, recording remains readable and cleanup is skipped with a warning. Review concurrent replacement between filesystem identity checks and unlink.

- [ ] [`src/store.rs`](../crates/core/src/store.rs)
- [ ] [`src/take.rs`](../crates/core/src/take.rs)
- [ ] [`src/take/review.rs`](../crates/core/src/take/review.rs)

## Public domain workflows

Exercise projections with multiple visits, source sharing, changing time signatures, silence and live overrides. Confirm query purity and consistency against compiled events.

- [ ] [`tests/core_integration.rs`](../crates/core/tests/core_integration.rs)
- [ ] [`tests/core_integration/arrangement_projection.rs`](../crates/core/tests/core_integration/arrangement_projection.rs)
- [ ] [`tests/core_integration/follow_projection.rs`](../crates/core/tests/core_integration/follow_projection.rs)
- [ ] [`tests/core_integration/material_core.rs`](../crates/core/tests/core_integration/material_core.rs)
- [ ] [`tests/core_integration/playback_projection.rs`](../crates/core/tests/core_integration/playback_projection.rs)
