# Host, tools and integrated workflows

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to the repository root. Follow [protocols and persistence](../docs/spec/protocols.md) and [verification](../docs/verification.md). Host code mediates external effects. App owns session decisions. Explicit batch requests can carry different authority from an implicit interactive action.

## Build and executable surface

Review workspace dependency directions, feature edges, shipped binaries and actual platform coverage. Check that minimal builds cannot advertise unavailable behavior. Review the CI procedures for real execution, isolated configuration, LFS inputs and release parity. Keep the lockfile with its manifest changes.

- [ ] [`Cargo.toml`](../Cargo.toml)
- [ ] [`.cargo/config.toml`](../.cargo/config.toml)
- [ ] [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- [ ] [`.github/workflows/pages.yml`](../.github/workflows/pages.yml)
- [ ] [`.github/workflows/screenshots.yml`](../.github/workflows/screenshots.yml)
- [ ] [`src/lib.rs`](../src/lib.rs)

## Startup, host I/O and recovery

[Recovery](../src/host/recovery.rs#L26) now accepts a durable read. Idle polling publishes pending changes. Exit flushes an unsaved read immediately. A skipped prior recovery is preserved beside the next checkpoint. Verify [first-save authority](../crates/app/src/document/persistence.rs#L58) from both startup and interactive paths. Remaining work includes a failed clear or failed archive on a real volume, explicit recovery across changed external roots, and caller handling when a dependent effect fails after a successful file write.

**Live evidence on the ownership branch.** Opened Material Sketch in a disposable session, auditioned Reese on Saw and muted Lead. The first recovery file contained the original patch and mute. Cancelled the trial and muted Bass. Both mutes persisted at revision zero. Created a competing file after opening Save, cancelled replacement and saved elsewhere. The final release build then reopened the recovery copy with a different native startup file. Save opened File Hub. Cancelling preserved the startup bytes. Save and Quit wrote a byte-identical copy of the recovery, cleared the owned snapshot and released the socket. Full workspace, minimal CLI, timing, engine and release audio checks passed. No physical volume loss was simulated.

- [ ] [`src/main.rs`](../src/main.rs)
- [ ] [`src/host/mod.rs`](../src/host/mod.rs)
- [ ] [`src/host/recovery.rs`](../src/host/recovery.rs)
- [ ] [`src/host/io.rs`](../src/host/io.rs)
- [ ] [`src/host/gui.rs`](../src/host/gui.rs)

**Next write-authority checks.** [Native dialog results](../crates/app/src/file_hub/actions.rs#L159) must stay bound to the initiating sheet, document and asset. Trace paths for [Rack presets](../src/host/io.rs#L197) and [MIDI profiles](../src/host/io.rs#L289) through explicit actions, auto-generated names and user choices. Both host writers currently replace by default. Exercise delayed results, source aliases, a competing writer and cancellation. Apply the same review to master WAV, stems and generated sample paths.

## Audio, MIDI and export

**Bundle and import evidence.** The release editor published Afterglow with nine original sample files. Repeating the operation refused the occupied destination and every file hash was unchanged. Reopened the relocated directory with explicit-only roots. Both eight-bar renders at 48 kHz matched byte for byte. The [synthetic import comparison](../tests/rbs_import.rs#L292) exercises different preceding drum kits, sample contents and filter slot automation at 12 kHz. Check the same paths on other host platforms and filesystems.

Preserve capture and performance identity across hardware teardown and reconnection. Compare input compensation at `host/recording.rs:202` with arming. Compare export telemetry with core metering at the same tap point. Verify PCM encoding from actual WAV headers, routing and selected stems. Drive the external MIDI path and check note release, profile selection and feedback.

- [ ] [`src/bin/cadence-midi.rs`](../src/bin/cadence-midi.rs)
- [ ] [`src/host/recording.rs`](../src/host/recording.rs)
- [ ] [`src/host/kit_render.rs`](../src/host/kit_render.rs)

## Remote adapters

**Bank evidence.** The isolated editor classified `nightfall.json` by payload and loaded two grooves. Exporting a project Filter wrote only the chosen groove to `presets/custom.grooves.json`. Selecting that file explicitly worked. Reopening the song restored the 24-slot default. A failed load retained the ongoing browser trial. Replacement and cancellation preserved the imported file, project graph, dirty state and revision.

Full and compact state and key-script assertions share [authored metadata](../src/host/protocol/state_json.rs#L121), with `preview_active` distinguishing the trial. The [real host request test](../src/host/script.rs#L207) compares a durable project and a live rack inspection. Check all other consumers and script assertions. [Issue 90](https://github.com/cadencefm/cadence/issues/90) covers decimal equality. A whole-rack JSON assertion can differ after a text round trip even when the typed patch is unchanged.

CLI, scripts, ctl and MCP translate into typed session requests. Verify expected revision, request bounds, error handling, timeout, cancellation and cleanup. Check durable versus transient state in `host/protocol/state_json.rs:135`. Exercise destructive commands with explicit authority and compare keyboard simulation with physical intent. Preserve preconditions across wire conversions.

- [ ] [`src/host/ctl.rs`](../src/host/ctl.rs)
- [ ] [`src/host/mcp.rs`](../src/host/mcp.rs)
- [ ] [`src/host/script.rs`](../src/host/script.rs)
- [ ] [`src/host/protocol/listen.rs`](../src/host/protocol/listen.rs)
- [ ] [`src/host/protocol/mod.rs`](../src/host/protocol/mod.rs)
- [ ] [`src/host/protocol/state_json.rs`](../src/host/protocol/state_json.rs)
- [ ] [`src/host/protocol/wire.rs`](../src/host/protocol/wire.rs)

## Integrated tests

Exercise public behavior with temporary files, isolated configuration, real sockets and committed fixtures. Recheck CLI configuration at `tests/integration/cli.rs:1019` with an inherited config path. Preserve behavioral in-memory save, import, reload and sample metadata checks in `ctl_bridge.rs`. Include failed writes, invalid inputs and feature-disabled routes.

- [ ] [`tests/audio_invariants.rs`](../tests/audio_invariants.rs)
- [ ] [`tests/common/mod.rs`](../tests/common/mod.rs)
- [ ] [`tests/integration.rs`](../tests/integration.rs)
- [ ] [`tests/integration/asset_readiness.rs`](../tests/integration/asset_readiness.rs)
- [ ] [`tests/integration/audio_recording.rs`](../tests/integration/audio_recording.rs)
- [ ] [`tests/integration/cli.rs`](../tests/integration/cli.rs)
- [ ] [`tests/integration/ctl_bridge.rs`](../tests/integration/ctl_bridge.rs)
- [ ] [`tests/integration/dsp_eq_limiter_fm.rs`](../tests/integration/dsp_eq_limiter_fm.rs)
- [ ] [`tests/integration/external_presets.rs`](../tests/integration/external_presets.rs)
- [ ] [`tests/integration/live_staging_midi_pan.rs`](../tests/integration/live_staging_midi_pan.rs)
- [ ] [`tests/integration/live_workflow.rs`](../tests/integration/live_workflow.rs)
- [ ] [`tests/integration/macros.rs`](../tests/integration/macros.rs)
- [ ] [`tests/integration/modular_rack.rs`](../tests/integration/modular_rack.rs)
- [ ] [`tests/integration/rack_zones_bounce.rs`](../tests/integration/rack_zones_bounce.rs)
- [ ] [`tests/integration/zone_params_and_routing.rs`](../tests/integration/zone_params_and_routing.rs)
- [ ] [`tests/rbs_import.rs`](../tests/rbs_import.rs)

## Tools and factory content

Use the same public project, preset and engine paths as musicians. Inspect catalog resolution, calibrated pads, recipe ownership, deterministic seeds, media metadata and tap points. Pair [factory sources](../factory-sources/), [presets](../presets/) and [renders](../factory-samples/) with their generating code. Evaluate repeated builds on identical inputs. Avoid fixed historic output targets.

- [ ] [`tools/audition.rs`](../tools/audition.rs)
- [ ] [`tools/audition/score.rs`](../tools/audition/score.rs)
- [ ] [`tools/factory.rs`](../tools/factory.rs)
- [ ] [`tools/factory/catalog.rs`](../tools/factory/catalog.rs)
- [ ] [`tools/factory/recipes.rs`](../tools/factory/recipes.rs)
- [ ] [`tools/factory/render.rs`](../tools/factory/render.rs)
- [ ] [`tools/render_docs_screenshots.rs`](../tools/render_docs_screenshots.rs)

## Public projects and scripted inputs

Each project owns its authorized media and declared dependencies. Check builders, actions, example key scripts and take journals against current contracts. Verify relocation, opening and rendering in isolation. Review attribution with each example. Keep recordings as input fixtures, with generation and packaging decisions in their owners.

- [ ] [`examples/agent-session/README.md`](../examples/agent-session/README.md)
- [ ] [`examples/agent-session/mixer.jsonl`](../examples/agent-session/mixer.jsonl)
- [ ] [`examples/agent-session/session.jsonl`](../examples/agent-session/session.jsonl)
- [ ] [`examples/demo/LICENSE.md`](../examples/demo/LICENSE.md)
- [ ] [`examples/demo/README.md`](../examples/demo/README.md)
- [ ] [`examples/demo/build.rs`](../examples/demo/build.rs)
- [ ] [`examples/demo/project.json`](../examples/demo/project.json)
- [ ] [`examples/demo/samples/arp-pluck.wav`](../examples/demo/samples/arp-pluck.wav)
- [ ] [`examples/demo/samples/brass-pad.wav`](../examples/demo/samples/brass-pad.wav)
- [ ] [`examples/demo/samples/cyber-hat.wav`](../examples/demo/samples/cyber-hat.wav)
- [ ] [`examples/demo/samples/gated-snare.wav`](../examples/demo/samples/gated-snare.wav)
- [ ] [`examples/demo/samples/linndrum-kick.wav`](../examples/demo/samples/linndrum-kick.wav)
- [ ] [`examples/demo/samples/reese-bass.wav`](../examples/demo/samples/reese-bass.wav)
- [ ] [`examples/drum-machines/LICENSE.md`](../examples/drum-machines/LICENSE.md)
- [ ] [`examples/drum-machines/README.md`](../examples/drum-machines/README.md)
- [ ] [`examples/drum-machines/build.jsonl`](../examples/drum-machines/build.jsonl)
- [ ] [`examples/drum-machines/project.json`](../examples/drum-machines/project.json)
- [ ] [`examples/fivefold-live/LICENSE.md`](../examples/fivefold-live/LICENSE.md)
- [ ] [`examples/fivefold-live/README.md`](../examples/fivefold-live/README.md)
- [ ] [`examples/fivefold-live/compose.py`](../examples/fivefold-live/compose.py)
- [ ] [`examples/fivefold-live/perform.keys.jsonl`](../examples/fivefold-live/perform.keys.jsonl)
- [ ] [`examples/fivefold-live/project.json`](../examples/fivefold-live/project.json)
- [ ] [`examples/fivefold-live/samples/clap.wav`](../examples/fivefold-live/samples/clap.wav)
- [ ] [`examples/fivefold-live/setup.keys.jsonl`](../examples/fivefold-live/setup.keys.jsonl)
- [ ] [`examples/fivefold-live/takes/set.take.jsonl`](../examples/fivefold-live/takes/set.take.jsonl)
- [ ] [`examples/glass-cathedral/LICENSE.md`](../examples/glass-cathedral/LICENSE.md)
- [ ] [`examples/glass-cathedral/README.md`](../examples/glass-cathedral/README.md)
- [ ] [`examples/glass-cathedral/build.rs`](../examples/glass-cathedral/build.rs)
- [ ] [`examples/glass-cathedral/project.json`](../examples/glass-cathedral/project.json)
- [ ] [`examples/iron-circuit/LICENSE.md`](../examples/iron-circuit/LICENSE.md)
- [ ] [`examples/iron-circuit/README.md`](../examples/iron-circuit/README.md)
- [ ] [`examples/iron-circuit/build.rs`](../examples/iron-circuit/build.rs)
- [ ] [`examples/iron-circuit/project.json`](../examples/iron-circuit/project.json)
- [ ] [`examples/material-lab/LICENSE.md`](../examples/material-lab/LICENSE.md)
- [ ] [`examples/material-lab/README.md`](../examples/material-lab/README.md)
- [ ] [`examples/material-lab/authoring.keys.jsonl`](../examples/material-lab/authoring.keys.jsonl)
- [ ] [`examples/material-lab/build.jsonl`](../examples/material-lab/build.jsonl)
- [ ] [`examples/material-lab/deck.keys.jsonl`](../examples/material-lab/deck.keys.jsonl)
- [ ] [`examples/material-lab/performance.keys.jsonl`](../examples/material-lab/performance.keys.jsonl)
- [ ] [`examples/material-lab/project.json`](../examples/material-lab/project.json)
- [ ] [`examples/material-lab/sounds.keys.jsonl`](../examples/material-lab/sounds.keys.jsonl)
- [ ] [`examples/material-lab/transport.keys.jsonl`](../examples/material-lab/transport.keys.jsonl)
- [ ] [`examples/meridian/LICENSE.md`](../examples/meridian/LICENSE.md)
- [ ] [`examples/meridian/README.md`](../examples/meridian/README.md)
- [ ] [`examples/meridian/perform.keys.jsonl`](../examples/meridian/perform.keys.jsonl)
- [ ] [`examples/meridian/project.json`](../examples/meridian/project.json)
- [ ] [`examples/meridian/takes/lead.take.jsonl`](../examples/meridian/takes/lead.take.jsonl)
- [ ] [`examples/midnight-pulse/project.json`](../examples/midnight-pulse/project.json)
- [ ] [`examples/shared-ground/LICENSE.md`](../examples/shared-ground/LICENSE.md)
- [ ] [`examples/shared-ground/README.md`](../examples/shared-ground/README.md)
- [ ] [`examples/shared-ground/build.jsonl`](../examples/shared-ground/build.jsonl)
- [ ] [`examples/shared-ground/project.json`](../examples/shared-ground/project.json)
- [ ] [`examples/support/showcase.rs`](../examples/support/showcase.rs)
