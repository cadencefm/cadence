# cadence-engine

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to [crates/engine](../crates/engine/). Follow [DSP and audio](../docs/spec/dsp-and-audio-engine.md). Trace reachable calls and drops from device callbacks, including error paths. The host initiates I/O and core owns pure processing.

## Runtime and real-time publication

Separate stream setup from callback work. Trace snapshots, queue capacity, coalescing, overflow, reclamation, stream replacement and transport boundaries. Exercise underrun and error handling. Establish where values are allocated and released, what can block and which data survives device loss.

- [ ] [`Cargo.toml`](../crates/engine/Cargo.toml)
- [ ] [`src/lib.rs`](../crates/engine/src/lib.rs)
- [ ] [`src/audio/mod.rs`](../crates/engine/src/audio/mod.rs)
- [ ] [`src/audio/runtime.rs`](../crates/engine/src/audio/runtime.rs)
- [ ] [`src/audio/shared.rs`](../crates/engine/src/audio/shared.rs)
- [ ] [`src/audio/engine.rs`](../crates/engine/src/audio/engine.rs)
- [ ] [`src/audio/scheduler.rs`](../crates/engine/src/audio/scheduler.rs)

## Voices and modulation

Scheduled events and live audition enter one voice lifecycle. Inspect allocation, stealing, retrigger, sustain, release and reset with simultaneous readers and voice limits. Each compiled module uses the core processor. Check layer gains and sampler loop boundaries across rate changes.

- [ ] [`src/audio/voice_pool.rs`](../crates/engine/src/audio/voice_pool.rs)
- [ ] [`src/audio/voices.rs`](../crates/engine/src/audio/voices.rs)
- [ ] [`src/modular_voice/mod.rs`](../crates/engine/src/modular_voice/mod.rs)
- [ ] [`src/modular_voice/nodes/drive.rs`](../crates/engine/src/modular_voice/nodes/drive.rs)
- [ ] [`src/modular_voice/nodes/env.rs`](../crates/engine/src/modular_voice/nodes/env.rs)
- [ ] [`src/modular_voice/nodes/filter.rs`](../crates/engine/src/modular_voice/nodes/filter.rs)
- [ ] [`src/modular_voice/nodes/lfo.rs`](../crates/engine/src/modular_voice/nodes/lfo.rs)
- [ ] [`src/modular_voice/nodes/lofi.rs`](../crates/engine/src/modular_voice/nodes/lofi.rs)
- [ ] [`src/modular_voice/nodes/mod.rs`](../crates/engine/src/modular_voice/nodes/mod.rs)
- [ ] [`src/modular_voice/nodes/noise.rs`](../crates/engine/src/modular_voice/nodes/noise.rs)
- [ ] [`src/modular_voice/nodes/out.rs`](../crates/engine/src/modular_voice/nodes/out.rs)
- [ ] [`src/modular_voice/nodes/resonator.rs`](../crates/engine/src/modular_voice/nodes/resonator.rs)
- [ ] [`src/modular_voice/nodes/sampler.rs`](../crates/engine/src/modular_voice/nodes/sampler.rs)
- [ ] [`src/modular_voice/nodes/vca.rs`](../crates/engine/src/modular_voice/nodes/vca.rs)
- [ ] [`src/modular_voice/nodes/vco.rs`](../crates/engine/src/modular_voice/nodes/vco.rs)
- [ ] [`src/modular_voice/tests.rs`](../crates/engine/src/modular_voice/tests.rs)

## Mixer and offline rendering

Codex from 2ba2a728 checked [WAV publication](../crates/engine/src/audio/render.rs#L424) and [stem staging](../crates/engine/src/audio/render.rs#L915). [Failure cases](../crates/engine/src/audio/render.rs#L1186) exercise a missing sample after the master completes, a competing file and temporary file cleanup. Review the remaining generated sample and capture destinations, including failed host publication after successful rendering.

Trace graph scheduling, sidechains, buses, PDC, monitors, mute, solo, bypass and float headroom. Verify final output conversion for master, stems, bounce and capture. Compare repeated builds with identical inputs, the live path and soloed stems. Keep meter measurements explicit about tap point and units.

- [ ] [`src/mix_engine.rs`](../crates/engine/src/mix_engine.rs)
- [ ] [`src/mix_engine/tests.rs`](../crates/engine/src/mix_engine/tests.rs)
- [ ] [`src/audio/render.rs`](../crates/engine/src/audio/render.rs)

## Input and device transport

**Capture from 8adc2c50.** [The gate](../crates/engine/src/audio/capture.rs#L98) binds phase and identity. The first accepted input callback supplies rate and compensation. A [stop racing the first block](../crates/engine/src/audio/capture.rs#L426) sees the complete clock or closes before any frames. Check platform stream callbacks during a real disconnect, reconfiguration and buffer pressure. Validate input timing on a physical loopback independently of synthetic tests.

Preserve channel, timestamp, input rate, order and gaps at the capture boundary. Keep assignment and learned mapping policy in App. Verify reconnect while notes are held, full buffers, feedback and simultaneous capture at unequal rates. Record the device, buffer sizes and actual OS path tested.

- [ ] [`src/audio/input.rs`](../crates/engine/src/audio/input.rs)
- [ ] [`src/audio/capture.rs`](../crates/engine/src/audio/capture.rs)
- [ ] [`src/midi.rs`](../crates/engine/src/midi.rs)
- [ ] [`src/midi/controller.rs`](../crates/engine/src/midi/controller.rs)

## Real-time and integration evidence

Exercise debug stack sizing, allocation and destruction, playback publication, queue pressure and offline parity. Recheck release audio with actual assets from the public tree. Record the limits of synthetic and hardware evidence separately.

- [ ] [`src/test_fixtures.rs`](../crates/engine/src/test_fixtures.rs)
- [ ] [`src/audio/tests.rs`](../crates/engine/src/audio/tests.rs)
- [ ] [`tests/engine_integration.rs`](../crates/engine/tests/engine_integration.rs)
- [ ] [`tests/engine_integration/live_compile.rs`](../crates/engine/tests/engine_integration/live_compile.rs)
