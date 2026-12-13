# Host, tools and integrated workflows

[Ownership review](../REFACTOR.md) · [Binding and hint review](bindings.md)

Paths are relative to the repository root. Follow [protocols and persistence](../docs/spec/protocols.md) and [verification](../docs/verification.md). Host code mediates external effects. App owns session decisions. Explicit batch requests can carry different authority from an implicit interactive action.

**Host integration based on eae129ac.** [Key dispatch](../src/host/mod.rs), [protocol sequences](../src/host/protocol/mod.rs), Unix socket and MCP tests passed. Live input rejected a stale revision, accepted the same tempo edit at the current revision and restored the clean song through keyboard Undo. Check physical note release across a window change and a failed sequence while a chord is held.

[Session startup](../src/main.rs) records the interactive document only after the directory lock is acquired. The controller owns the recording directory and processes native chooser replies as typed input. Check replacement guards, save continuations, script-only sessions and host inventory updates in both feature sets.

## Build and executable surface

Review workspace dependency directions, feature edges, shipped binaries and actual platform coverage. Check that minimal builds cannot advertise unavailable behavior. Review the CI procedures for real execution, isolated configuration, LFS inputs and release parity. Keep the lockfile with its manifest changes.

- [ ] [`Cargo.toml`](../Cargo.toml)
- [ ] [`.cargo/config.toml`](../.cargo/config.toml)
- [ ] [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- [ ] [`.github/workflows/pages.yml`](../.github/workflows/pages.yml)
- [ ] [`.github/workflows/screenshots.yml`](../.github/workflows/screenshots.yml)
- [ ] [`src/lib.rs`](../src/lib.rs)

## Startup, host I/O and recovery

[Recovery](../src/host/recovery.rs#L26) now accepts a durable read. Idle polling publishes pending changes. Exit flushes an unsaved read immediately. A skipped prior recovery is preserved beside the next checkpoint. Verify [first-save authority](../crates/app/src/controller/dispatch/playback/document/persistence.rs#L58) from both startup and interactive paths. Remaining work includes a failed clear or failed archive on a real volume, explicit recovery across changed external roots, and caller handling when a dependent effect fails after a successful file write.

**Live evidence on the ownership branch.** Opened Material Sketch in a disposable session, auditioned Reese on Saw and muted Lead. The first recovery file contained the original patch and mute. Cancelled the trial and muted Bass. Both mutes persisted at revision zero. Created a competing file after opening Save, cancelled replacement and saved elsewhere. The final release build then reopened the recovery copy with a different native startup file. Save opened File Hub. Cancelling preserved the startup bytes. Save and Quit wrote a byte-identical copy of the recovery, cleared the owned snapshot and released the socket. Full workspace, minimal CLI, timing, engine and release audio checks passed. No physical volume loss was simulated.

- [ ] [`src/main.rs`](../src/main.rs)
- [ ] [`src/host/mod.rs`](../src/host/mod.rs)
- [ ] [`src/host/recovery.rs`](../src/host/recovery.rs)
- [ ] [`src/host/io.rs`](../src/host/io.rs)
- [ ] [`src/host/gui.rs`](../src/host/gui.rs)

**Dialog and write authority from 2ba2a728.** [Native replies](../crates/app/src/controller/editor/file_hub/dialog.rs#L208) check the session, initiating sheet and subject and consume the request on every result. [Host hooks](../src/host/mod.rs#L795) exercise Save and Quit, cancellation, duplicate results and an unavailable chooser. Disk checks cover aliasing through a redirected parent, refusal of redirected leaf names and reserved destinations. [Output resolution](../crates/app/src/host_io.rs#L215) cannot identify every case alias of a future file. Test on both case-sensitive and case-insensitive volumes. [Existing assets](../crates/app/src/controller/dispatch/playback/assets/publication.rs#L115) are compared before replacement. Verify a late competing change cannot be lost between comparison and rename. Include project, groove and native replacement routes.

## Audio, MIDI and export

**Local microphone verification based on ecb109d5.** Selected the MacBook Pro microphone at 48 kHz, mono left, monitor off. Started a free capture over the socket. Created an unrelated file at the intended output before stopping. The recording stayed in memory with no revision change. The file retained its original bytes. Disabled the input, moved the test file aside and chose Retry. [Publication](../crates/app/src/controller/dispatch/app.rs#L3066) wrote a 24-bit stereo WAV with 102,400 frames (2.13 seconds), no drops and one edit. Undo returned to clean revision 6 and Quit released the session. Deleted the temporary microphone file. Compared both project and take with their untouched sources. Physical hot-unplug and external loopback remain open.

**Capture delivery open from eae129ac.** [Host recording](../src/host/recording.rs), [engine handoff](../src/host/mod.rs), [control protocol](../src/host/protocol/mod.rs) and the [recording integration cases](../tests/integration/audio_recording.rs) now submit host observations through the restricted recording input. Exercise the combined tree with delayed and failed arms, input loss and delayed publication before closing these paths.

**Open from eae129ac.** Codex consolidated [preview enqueue results](../src/host/mod.rs#L424). Check both failed rack routes and a successful rack, sample and transient note. Acknowledging Stop must never arm a preview. Verify a late audio snapshot leaves a newer preview alone. The current editor is awaiting app reconstruction.

**Coordinated hardware verification** for [issue 84](https://github.com/cadencefm/cadence/issues/84). With the maintainer present, record a known pulse sequence, change the system device during playback, then unplug the recording interface during a separate pass. Check the actual frame count, original clock, channel assignment, interrupted status, saved prefix and ability to rearm after reconnect. Repeat before punch-in and during the compensation tail. Keep physical latency measurements distinct from synthetic results.

**Generated media from 8f84dd66.** [Bounce execution](../src/host/mod.rs#L192) receives the bank retained alongside the requested score. The [same-key test](../tests/integration/rack_zones_bounce.rs#L451) reloads an 880 Hz file over 220 Hz and checks every rendered PCM sample against the original. Tests also replace the project and redirect a missing directory before rendering. Check a directory swap during the actual [temporary-file write](../crates/engine/src/audio/render.rs#L454).

**Capture from 8adc2c50.** [HostRecorder](../src/host/recording.rs#L170) waits for the last producer and transfers the sealed frames and immutable clock before the first write. [Disk tests](../tests/integration/audio_recording.rs#L150) preserve a late arrival and compare every byte on retry. They also exercise repeated failures, explicit discard, stale stops, Panic, a rate switch before the first drain and [abrupt exit](../src/host/recording.rs#L219). [Two control clients](../src/host/ctl.rs#L693) verify terminal Save and Quit stops trailing input. Simulated device and stream changes cover sample timing. Verify with physical loopback and a live device unplug. The in-memory buffer cannot survive process loss if the final attempt to write still fails.

**Audio export from 2ba2a728.** [Host rendering](../src/host/mod.rs#L122) checks the bound source before reading it. [Tests](../src/host/mod.rs#L651) cover a late master collision, stale selection and exact replacement through the chooser. [CLI output](../src/main.rs#L942) rejects aliases among inputs and outputs. The optional report is published after its WAV. Check that a failed report clearly identifies the valid WAV and permits a safe retry. Compare authorization and collision handling for generated audio, control-socket Listen and factory outputs.

**Bundle and import evidence.** The release editor published Afterglow with nine original sample files. Repeating the operation refused the occupied destination and every file hash was unchanged. Reopened the relocated directory with explicit-only roots. Both eight-bar renders at 48 kHz matched byte for byte. The [synthetic import comparison](../tests/rbs_import.rs#L292) exercises different preceding drum kits, sample contents and filter slot automation at 12 kHz. Check the same paths on other host platforms and filesystems.

Preserve capture and performance identity across hardware teardown and reconnection. Compare the [published input clock](../src/host/recording.rs#L103) with measured impulse latency. Compare export telemetry with core metering at the same tap point. Verify PCM encoding from actual WAV headers, routing and selected stems. Drive the external MIDI path and check note release, profile selection and feedback.

- [ ] [`src/bin/cadence-midi.rs`](../src/bin/cadence-midi.rs)
- [ ] [`src/host/recording.rs`](../src/host/recording.rs)
- [ ] [`src/host/kit_render.rs`](../src/host/kit_render.rs)

### Live release checks

Codex from 2ba2a728 ran the release editor in a separate session with normal audio and explicit-only sample roots. These checks used a disposable Material Sketch project.

- Auditioned Reese over Saw and submitted a rename for a missing lane. The browser stayed on the trial at revision zero. Load advanced revision once. Undo returned the complete starting graph and cleared dirty state.
- Cancel preserved a competing preset. Replace wrote the named Saw patch. The next profile save prompted and cancellation preserved the checksum. The native file chooser itself was covered through simulated host callbacks. The local app driver could not address the standalone executable.
- File Hub refused an occupied WAV. A new output at 48 kHz rendered 28.2 seconds with zero clips. The stem folder held the master and three instruments. Its master matched the single-file render byte for byte. A second export failed and all four checksums matched.
- Rewound under Brass Pad, played a two-bar take and muted Lead. The trial stayed active across Stop. After cancelling the preview and declining a typed discard, the saved journal started from the exact project saved to disk and recorded one mute at step 16. Retrying the same short name failed without changing the bytes. Wire floats still use different decimal precision from disk. See [issue 90](https://github.com/cadencefm/cadence/issues/90).

## Remote adapters

**Publication based on eae129ac.** [Project write authority](../crates/app/src/controller/dispatch/playback/document/persistence.rs) supplies one writer. The CLI and snapshot tests submit a typed project copy that preserves the active destination, dirty state and audible preview. Ordinary Save adopts the destination after a successful write. [Recovery](../src/host/recovery.rs) submits the project, live flags and checkpoint path together. The controller remaps media before accepting the snapshot. [Bundle export](../crates/app/src/controller/dispatch/app.rs#L2315) returns the report to the host. Recheck delayed native choices and growing takes on hardware.

**Dispatch review from 61c7be39.** The [action declaration](../src/host/protocol/wire.rs#L624) defines the wire fields for both exhaustive conversions. [Field conversions](../src/host/protocol/wire.rs#L484) delegate to the domain codecs, including optional and repeated values. An unknown effect now fails on decode. The [script runner](../src/host/script.rs#L52) applies single actions, action lists and duration advances through the same outcome and browser handling. Clock advancement requires the typed action. Compare cancellation and host errors across replay, interactive keys, pointer simulation and the [control socket](../src/host/protocol/mod.rs#L1494).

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

**Catalog supply from 68db54ec.** The [audition utility](../tools/audition/score.rs#L67), screenshot tool and external preset fixtures supply explicit catalogs through a typed session command. Groove fixtures change the backing host files and use load or reload. The [export check](../src/host/mod.rs#L778) now invalidates an old render request by rescan.

**Navigation from c64ec17e.** The [screenshot tool](../tools/render_docs_screenshots.rs#L87), script and recovery fixtures now use public commands to open subjects. Palette queries use text input. The control protocol retains its named selection actions.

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
