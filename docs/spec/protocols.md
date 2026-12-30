# Edge Persistence Codecs, External Formats & Host Wire Protocols

Aim for production-grade interchange and recovery. Verify the musical result and exercise failures that could lose work or change what plays. See [regression testing and quality assessment](../verification.md#regression-testing-and-quality-assessment).

This specification defines **System 6 (Edge Codecs & Host Shell)**: all on-disk persistence formats, external song-format codecs, and external wire control protocols (`--script`, `--stdio`, `--ctl`, `cadence mcp`).

In accordance with [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md), **`serde` and `serde_json` are strictly quarantined to System 6**:
- **`crates/formats` (`cadence-formats`)** owns all on-disk persistence `serde` DTOs (`.cadence.json`, portable bundles, presets, filter grooves, MIDI profiles, `config.json`, `.take.jsonl`) and pluggable third-party song formats (`.rbs`, future `.mid`).
- **`src/host/protocol`** owns all wire RPC `serde` DTOs (`--script`, `--stdio`, `--ctl`, `cadence mcp`), translating strictly onto pure Rust `cadence-app` / `cadence-core` operations.
- Every DTO enforces `#[serde(deny_unknown_fields)]`, converts once through `TryFrom<Dto> -> Result<Domain>` at load/ingress, and carries zero legacy schema converters or fallback aliases.

> **Target design.** See the [user guide](../guide/08-cli-scripting-and-live-ctl.md) for available workflows.
>
> [Architecture](https://github.com/cadencefm/cadence/blob/main/ARCHITECTURE.md) · [Material & Timing](material-and-timing.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Lenses & Interaction](lenses-and-interaction.md)

---

## 1. On-Disk Persistence Codecs (`cadence-formats`)

All file I/O enforces bounded reads (`store::read_bounded` verifying both file metadata size and `Read::take(max + 1)` before allocation) and atomic writes (unique sibling temp file + `sync_all()` + atomic `rename` + parent dir `fsync`).

### Format identity and rejection

The application release, project schema, take envelope and wire protocol have independent identities. Assign a distinct schema identifier when the required document structure or interpretation changes. The same project identifier must have one meaning in standalone files, bundles, recovery snapshots, take headers and embedded project edits.

The formats crate checks the bounded input's format identity before interpreting its payload. Diagnose an unsupported schema with the artifact type and observed and accepted versions. Diagnose malformed current documents separately. Do not infer a schema from field names or silently convert it. A failed load leaves the source bytes, current session, recovery data and any unsaved take intact. The GUI, CLI and remote clients report the same reason. An unreadable preferences file survives startup with defaults and a visible diagnostic.

### Stored artifacts

| Artifact | Size Cap | Format & Contract |
| :--- | :--- | :--- |
| **Project Document** (`.cadence.json`) | `16 MiB` | Human-readable JSON DTO representing `Project` + optional sibling `flags: LiveFlags` (omitted when empty). Rejects unknown fields and absolute sample paths; all sample references are project-relative or catalog labels. |
| **Portable Bundle** (`<dir>/project.json` + `samples/`) | `16 MiB` JSON + `129 MiB`/sample | Self-contained directory copying all referenced samples into `./samples/` with sanitized unique filenames and rewritten relative locators. |
| **Performance Take** (`.take.jsonl`) | `32 MiB` | Crash-safe NDJSON score log (`TakeHeader`, interleaved `TakeEvent` deltas + `TakeMark` heartbeats, `TakeEnd` seal) streamed on a dedicated off-thread writer (`cadence-take-journal`). Unsealed files after a crash remain valid through the last flushed line and render bit-identically offline (`--take --render`). |
| **Instrument / Rack Preset** (`.json`) | `512 KiB` | External `Rack` preset (`name`, `category` ∈ `Synth`/`Sampler`/`Drums`/`Kit`/`Modular`, unified `Rack` patch DTO). Discovered across configured `preset_dirs` with bounded directory scans; missing roots degrade cleanly to the 4 bare engine templates. |
| **Filter Groove Bank** (`presets/filter_grooves.json`) | Bounded | Sparse-safe external rhythmic filter groove catalog (up to 128 slots, resolutions `8`/`16`/`32`, length `1..=64`) passed explicitly into compilation via `CompileContext`. |
| **MIDI Profile** (`controllers/*.midi.json`) | `128 KiB` | Data-driven controller mapping profiles (encoders, pads, soft-pickup, OLED/RGB feedback) with validated non-empty bounded IDs and names (`EntityName`). The file name, without `.midi.json`, is the ID. Adding a controller needs a file, never a rebuild. Bounded scans read the musician's `controllers` folder, beside `config.json`, then the one that ships with Cadence. The first file with a name wins, so a musician can replace a shipped profile. Opening the profile picker reads the folders again and applies any change to the profile in use, leaving knob pickup and lights alone when nothing changed. A file that cannot be read is named with its reason, at launch as well as in the picker, and what it last held stays in use while Cadence runs. The same goes for a folder. A profile numbers its own mappings, apart from learned ones. A mapping without a `label` is named after its target. Saving the active profile takes in any change made to its file since the last look, then moves the learned mappings into that file. It goes to the musician's own folder unless they choose another place, so the file that came with Cadence stays as it was. Saving never replaces a file that cannot be read. When the chosen profile is missing, an unmapped Generic MIDI that sends the device nothing stands in. The choice is kept, and Devices names the profile it could not find. |
| **User Config** (`config.json`) | Bounded | Persistent theme, font family, `ui_scale`, audio/MIDI device preferences, asset directories, and workspace defaults. |
| **Session Recovery** (`<session>/recovery.json`, then `recovery-2.json` and up) | `16 MiB` each | Periodic atomic autosave inside an exclusive PID-locked `SessionDir`. Each session with unsaved work writes its own snapshot beside any left by interrupted sessions. It holds the committed song with its current mutes and solos, never a preset or groove being auditioned. `--recover` restores the newest one it can read and takes it over. It leaves an unreadable snapshot in place and names it, and it says how many earlier ones remain. A normal launch counts the snapshots and offers a restore only when one of them can be read. A normal launch never deletes an interrupted session's snapshot. `--recover` lets one go at once when the saved song already holds all of its work. Saving the song, replacing it with another or discarding it ends the snapshots whose work the song holds and leaves any others. Undoing a recovery puts its snapshot back to what was restored, without the edits that followed, and ends it only if the saved song holds all of that work. Redo or the next `--recover` brings that work back, and edits made after the undo go to a snapshot of their own. When the session's own edits are undone, their snapshot ends. |

### Take persistence and recovery

A recording starts only after its sink accepts the header. Create a new journal exclusively. Preserve any file already at that path. A take armed during playback includes the sounding lane overrides, flags, timeline and initial live values. The bounded in-memory event stream remains available if the background writer disconnects. The configured size cap still applies.

Sealing a nonempty journal has two outcomes. A successful seal publishes the take and its session path. A failed seal returns the take with the error. The session retains that performance in memory, clears any claim that it has a sealed path and blocks replacement, rearming over it and normal exit until an explicit save succeeds or the user discards it. A failed manual save of an unsaved take receives the same protection. Stop still sends the transport stop command. A forced process exit can only recover data that reached storage.

A session keeps the newest 20 of its own recordings and clears older ones after each seal. It clears only files it named itself, so a take saved into the same folder stays, and counts a file dated after the one it has just sealed as the oldest, so a clock that was wrong costs no newer recording. Discard drops the rolling recording and the file written for it. The take before it stays, and is discarded only when nothing is rolling. A recording whose write failed takes its partial file with it. When a file cannot be removed, the message about what ended the recording also says why and where the file is. Quitting says nothing about it, since the next recording tries again. That never counts as a failed recording and never blocks Stop, recording again or exit.

When Save As changes the project folder, keep the same audio sources across every edit and recorded segment, including when another file has the same name. If the active recording needs different locators, prepare a separate journal with its translated header and events before publishing the save. A failed save leaves the original recording active. On success the new journal continues at the same clock position. The prior stream closes with its original references. A manually saved take stays on disk unchanged.

Settings activation prepares layout and monitor visibility before changing take arming. A failed open or seal leaves the previous configuration and layout in force. The recovery state remains visible independently of transient prompts.

---

## 2. Pluggable External Song Formats (`cadence-formats`)

External song formats register through a format-agnostic façade (`supported_import_formats`, header peek for File Hub previews, bounded byte/file import) constructing strictly validated public `cadence-core::Project` values with zero format-specific enums leaking into `core`, `engine`, `app`, or `gui`.

### Standard MIDI Files

Export a selected performance interval or phrase through the same evaluated events used for playback. Preserve the chosen occurrence, tempo and meter changes, fractional timing, note lengths and channel assignments within the file's time resolution. Name the exported range and report quantization and omitted controls. Import builds editable material and placements from supported messages. Report unmapped events. A round trip compares musical events within the stated resolution. Native graph identity, synth patches and audio routing belong to the project file.

### Clean-Room ReBirth RB-338 `.rbs` Importer (`feature = "rbs"`)
- **Bounded inputs:** `MAX_RBS_BYTES = 16 MiB`, `TICKS_PER_BAR = 768`, `POS_PER_BAR = 32`, `MAX_RBS_POS = 32_000`.
- **Supported containers:** ReBirth 1.x (`MThd` + 7-bit-packed `TinY` SysEx: `TB-303 A/B`, `TR-808`) and ReBirth 2.0 (`CAT .... RB40` versions `4.0`/`4.1`/`4.2`, adding `TR-909` with BPM-calibrated sub-step flams).
- **Target domain mapping:** Maps `TB-303 A/B` to canonical Acid Voice Racks, `TR-808`/`TR-909` to multi-zone Kit Voice Racks resolved via external `PresetCatalog`, `Synths`/`Drums` Bus Racks, `Echo` Return Rack (`DelayMode::Stereo`), `Dist` (`DriveMode::HardClip`), `PCF` (rhythmic `Filter`), `Comp` (`Compressor`), shared deduplicated `Node`s, `Section` definitions + `SectionInstance`s, launchpad slots, and compressed `Values` automation curves.

---

## 3. Unified Wire Protocol (`--script`, `--stdio`, `--ctl`, `cadence mcp`)

All four external machine-control surfaces share one edge request envelope and dispatch layer in `src/host/protocol`, translating wire DTOs onto pure Rust operations inside `HostSession`:

- **Bounded framing across every transport:**
  - Newline-delimited UTF-8 JSON with `MAX_REQUEST_BYTES = 64 KiB` per line (MCP JSON-RPC 2.0 bounded to `MAX_MCP_REQUEST_BYTES = 1 MiB`), plus total script/drain caps so `--script`, `--stdio`, `--ctl`, and MCP never read or drain unbounded input streams indefinitely.
- **Request envelope (`#[serde(deny_unknown_fields)]`):**
  - Optional `id`, `expected_revision` (optimistic concurrency — rejects mismatched revisions without side effects), `compact` response toggle, and **exactly one** operation:
    - **`action`** — edge wire DTO translating into pure Rust domain edits (`EditTx`), transport/live operations, or session operations.
      - With unsaved project changes, `new`, `load` and `import_external` return `mode: "CONFIRM"` and leave the current revision in place. Send `{"keys":["Esc"]}` to cancel, `{"keys":["y"]}` to discard, or `{"keys":["Enter"]}` to save and continue. An untitled project opens Save As. Until the prompt and any Save As sheet are resolved, direct actions are limited to state and inspection queries, Stop and Audio Panic. Edits and saves return an error. Both `--script` and `--key-script` must resolve the request before batch output or rendering.
      - `save`, `save_bundle`, `save_preset`, `save_take` and `export` never replace another file unless the action carries `"replace": true`. Otherwise they return an error that names the file and leave it as it was. Saving the song over its own file needs no `replace`. `save_take` without a `path` picks a free name.
      - `export` accepts `depth`: `16_bit`, `24_bit` (the default) or `32_bit_float`. `dither` applies to 16-bit and is on unless the action says otherwise. The response's `export` gives the depth, the full mix's true peaks and, under `over`, every file that went above full scale and how far.
      - `cue_bar` takes a zero-based bar index. The editor's cue prompt uses the displayed bar number. To play the first bar of the Drop in Afterglow, send `{"op":"cue_bar","bar":24}`. To hear just that bar, request Listen bars 25 through 26 with the end excluded. To bounce it, use `start_bar: 25` and `end_bar: 25` with the end included.
      - **Bounce and audio recording targets** use `{"kind":"new_sampler"}`, `{"kind":"replace_zone","rack":7,"zone_id":3}` or `{"kind":"new_zone","rack":7,"midi":60}`. Both zone targets accept an optional `zone_name`. Read `zone_id` from the rack in the project response. The visible row number can differ. A replacement follows the original zone across a rename or reorder. Removing the zone or replacing its voice patch expires the request even when undo restores the number. Appending a zone requires the original rack. Creating a sampler requires the original document.
      - The host publishes a generated recording or bounce only under an unused filename. An intervening file creation fails the write and preserves the existing file. If the WAV was written but its destination expired, the host reports the path for recovery. A cancelled recording cannot finish a subsequent capture.
    - **`keys`** — zero-delimiter `KeySequence` array (1-char literals, validated named keys / `+`-separated chords, literal `{"text": "..."}` runs, or explicit `press`/`repeat`/`release` events) dispatched live through the controller.
    - **`pointer`** — structured pointer gestures (`click`, `double_click`, `right_click`, `move`, `drag`, `wheel`, `pinch`) dispatched through the same `HitMap` → `PointerOp` pipeline as native window input.
    - **`meters`** — real-time Rack `Out` peak/hold/`hot`/`clipped` meters, dynamics GR meters, transport position, and audio health.
    - **`listen`** — deterministic offline bar render (`mode: "bars"`) or live speaker capture (`mode: "live"`, `0.25..=30.0 s` from the lock-free audio tap ring). Both return a stereo 16-bit WAV path and measurements.
    - **`screenshot`** — offscreen GPU render of the live `FrameView` to PNG (independent of OS window occlusion or screen-capture permissions).
- **Headless validation (`cadence --project FILE --check`):** Validates the project through the edge codec, checks sample readiness and `ControlWarning`s, and prints one structured JSON health summary to `stdout`. Each sample issue carries `rack_id`, `zone_id` and `module_id` so consumers can identify the exact sampler even when two modules in a zone refer to the same file.

---

## 4. GUI Remote Control Socket (`--ctl`) & Stdio MCP (`cadence mcp`)

- **Local Unix socket (`--ctl [<SOCK>]`):** Defaults to `<session_dir>/ctl.sock` with automatic short-path hashing under macOS's `104`-byte `sun_path` limit, `0o600` owner-only permissions, active-listener probing before stale unlink, bounded request queue (`32`), I/O timeouts (`40 s`), and immediate event-loop wakeup so idle/occluded windows respond instantly.
- **Stdio MCP Server (`cadence mcp`):** Zero-dependency JSON-RPC 2.0 MCP server resolving the active `--ctl` socket dynamically per tool call and exposing `cadence_state`, `cadence_meters`, `cadence_keys`, `cadence_pointer`, `cadence_screenshot`, `cadence_action`, and `cadence_listen` (with optional inline base64 PNG / WAV content blocks).
- **Hybrid Key-Script Replay (`--key-script`):** Bounded NDJSON session runner executing mixed wire commands, `KeySequence` strokes, transport advances, and JSON-pointer state assertions directly against `HostSession`.

### Listen requests and measurements

JSONL, `ctl listen` and `cadence_listen` use the same host operation. For example, `{"listen":{"mode":"bars","start_bar":1,"end_bar":3,"solo":["lane:2"],"sample_rate":48000}}` renders bars 1 and 2. MCP takes the inner object, with optional `include_audio`. Setting it to `false` omits the inline content block and still writes the WAV.

- **Bars** use one-based `[start_bar, end_bar)`, at most 256 bars. An omitted or empty `solo` preserves live flags. A nonempty list replaces both solo sets in the render only and unmutes the selected objects. Lane solos filter composition events. Rack solos filter the mixer. Both filters apply when combined, and other mutes remain active.
- **Selectors** `rack:<id>` and `lane:<id>` match only the addressed kind. A bare token matches a decimal ID or an exact ASCII case-insensitive name across both kinds. Exactly one object must match. Unknown or ambiguous selectors reject the entire operation before writing a file and list qualified choices when available. The response echoes `solo` and gives canonical `resolved_solo` IDs in request order. Live capture does not accept `solo`.
- **Float measurements** at `listen` and each `listen.bars[]` carry `measurement: "pre_conversion"`, `frames`, linear `peak` and `rms` pairs in left/right order, and aggregate `peak_db` and `rms_db` in dBFS. Peak takes the louder channel. RMS weights every sample equally, including silence and bars of different duration. Both precede export fading, clamping and quantization. The dB floor is −120.
- **Overloads** above unity at Master or non-finite samples latch `clipped`. An internal Rack can be `hot` even when the output is clean. Bars measure the sanitized float output. The passage and `racks[]` also flag `non_finite` faults detected upstream by the mixer.
- **Live capture** reports original tap measurements under `listen.source` at `source_sample_rate`, with `dropped_frames` reported separately. The top-level float measurements describe the output at the requested `sample_rate` after resampling.
- **File measurements** under `listen.wav` describe the actual encoded PCM, normalized by 32767. The report includes `frames`, `peak`, `rms`, `peak_db`, `rms_db`, `dc` and `full_scale_samples`. The latter count is also at `listen.full_scale_samples` and counts individual channel samples reaching full scale. Exact unity or rounding can produce a full-scale sample without a float overload.

---

## Factory kit generation

The [kit renderer](https://github.com/cadencefm/cadence/blob/main/src/host/kit_render.rs) implements `cadence --render-kit`. The [factory recipes](https://github.com/cadencefm/cadence/blob/main/tools/factory/recipes.rs) use this same operation to prepare the library. A recipe names a kit under `factory-sources/<kit>/project.json` and selects its sample rate and assembled kit trim.

- **Inputs.** The paired factory export uses dry, single-zone synthesized voices routed directly to Master. Each has one trigger without chord tones or control locks. Keep processing that shapes the voice inside its zone. Reject sources whose routing or processing cannot be expressed by the generated synth pads.
- **Shared mapping.** Resolve each voice's note and choke group once. Preserve the resulting order across samples, synth and sampler zones. Remap curated panel controls to the generated zones.
- **Sample path.** Solo each source rack through the ordinary float renderer. Trim the onset and tail, including a −72 dBFS tail threshold and 2 ms end fade. Write mono where possible, or stereo where required, as 16-bit PCM with RIFF `inst` and `smpl` metadata. The WAV already contains the source hit, channel and Master levels. A sample pad plays it at its assigned root.
- **Synth path.** Copy the voice graph. Fold the reference velocity into its Out gain within the supported range. Distribute remaining gain, including the original channel, Master and center-pan contribution, between patch and zone. The individual voice preset retains independent pitch access.
- **Assembly.** Apply the recipe's trim once to each assembled kit. Leave the source, individual voices and WAVs at their authored levels. Emit the kit pair under `presets/kits`, individual presets under `presets/drums` and media under `factory-samples/<kit>`. Sample references must remain usable after relocation.

Check and rebuild stage a complete set in isolation. Verify repeated generation, media, metadata, mappings and playback before replacing owned files. Report unexpected files for review. Preserve other presets. See [verification](../verification.md#factory-content-and-repeatability) and [the user workflow](../guide/03-instruments-and-assets.md#make-your-own-909-kit).
