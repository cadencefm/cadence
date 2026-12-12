# Edge Persistence Codecs, External Formats & Host Wire Protocols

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
| **Portable Bundle** (`<dir>/project.json` + `samples/`) | `16 MiB` JSON + `128 MiB`/sample | Self-contained directory copying all referenced samples into `./samples/` with sanitized unique filenames and rewritten relative locators. |
| **Performance Take** (`.take.jsonl`) | `32 MiB` | Crash-safe NDJSON score log (`TakeHeader`, interleaved `TakeEvent` deltas + `TakeMark` heartbeats, `TakeEnd` seal) streamed on a dedicated off-thread writer (`cadence-take-journal`). Unsealed files after a crash remain valid through the last flushed line and render bit-identically offline (`--take --render`). |
| **Instrument / Rack Preset** (`.json`) | `512 KiB` | External `Rack` preset (`name`, `category` ∈ `Synth`/`Sampler`/`Drums`/`Kit`/`Modular`, unified `Rack` patch DTO). Discovered across configured `preset_dirs` with bounded directory scans; missing roots degrade cleanly to the 4 bare engine templates. |
| **Filter Groove Bank** (`presets/filter_grooves.json`) | Bounded | Sparse-safe external rhythmic filter groove catalog (up to 128 slots, resolutions `8`/`16`/`32`, length `1..=64`) passed explicitly into compilation via `CompileContext`. |
| **MIDI Profile** (`.json`) | Bounded | Data-driven controller mapping profiles (encoders, pads, soft-pickup, OLED/RGB feedback) with validated non-empty bounded IDs and names (`EntityName`). |
| **User Config** (`config.json`) | Bounded | Persistent theme, font family, `ui_scale`, audio/MIDI device preferences, asset directories, and workspace defaults. |
| **Session Recovery** (`<session>/recovery.json`) | `16 MiB` | Periodic atomic autosave inside an exclusive PID-locked `SessionDir`, restored non-destructively via `--recover`. |

### Take persistence and recovery

A recording starts only after its sink accepts the header. Create a new journal exclusively. Preserve any file already at that path. A take armed during playback includes the sounding lane overrides, flags, timeline and initial live values. The bounded in-memory event stream remains available if the background writer disconnects. The configured size cap still applies.

Sealing a nonempty journal has two outcomes. A successful seal publishes the take and its session path. A failed seal returns the take with the error. The session retains that performance in memory, clears any claim that it has a sealed path and blocks replacement, rearming over it and normal exit until an explicit save succeeds or the user discards it. A failed manual save of an unsaved take receives the same protection. Stop still sends the transport stop command. A forced process exit can only recover data that reached storage.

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
      - `cue_bar` takes a zero-based bar index. The editor's cue prompt uses the displayed bar number. To play the first bar of the Drop in Afterglow, send `{"op":"cue_bar","bar":24}`. To hear just that bar, request Listen bars 25 through 26 with the end excluded. To bounce it, use `start_bar: 25` and `end_bar: 25` with the end included.
      - **Bounce and audio recording targets** use `{"kind":"new_sampler"}`, `{"kind":"replace_zone","rack":7,"zone_id":3}` or `{"kind":"new_zone","rack":7,"midi":60}`. Both zone targets accept an optional `zone_name`. Read `zone_id` from the rack in the project response. The visible row number can differ. A replacement follows the original zone across a rename or reorder. Removing the zone or replacing its voice patch expires the request even when undo restores the number. Appending a zone requires the original rack. Creating a sampler requires the original document.
      - The host publishes a generated recording or bounce only under an unused filename. An intervening file creation fails the write and preserves the existing file. If the WAV was written but its destination expired, the host reports the path for recovery. A cancelled recording cannot finish a subsequent capture.
    - **`keys`** — zero-delimiter `KeySequence` array (1-char literals, validated named keys / `+`-separated chords, literal `{"text": "..."}` runs, or explicit `press`/`repeat`/`release` events) dispatched live through the controller.
    - **`pointer`** — structured pointer gestures (`click`, `double_click`, `right_click`, `move`, `drag`, `wheel`, `pinch`) dispatched through the same `HitMap` → `PointerOp` pipeline as native window input.
    - **`meters`** — real-time Rack `Out` peak/hold/`hot`/`clipped` meters, dynamics GR meters, transport position, and audio health.
    - **`listen`** — deterministic offline bar-range render (`mode: "bars"`, up to `256` bars with temporary `--solo` filtering) or live speaker capture (`mode: "live"`, `0.25..=30.0 s` from the lock-free audio tap ring), returning WAV path + loudness/peak/clip telemetry.
    - **`screenshot`** — offscreen GPU render of the live `FrameView` to PNG (independent of OS window occlusion or screen-capture permissions).
- **Headless validation (`cadence --project FILE --check`):** Validates the project through the edge codec, checks sample readiness and `ControlWarning`s, and prints one structured JSON health summary to `stdout`. Each sample issue carries `rack_id`, `zone_id` and `module_id` so consumers can identify the exact sampler even when two modules in a zone refer to the same file.

---

## 4. GUI Remote Control Socket (`--ctl`) & Stdio MCP (`cadence mcp`)

- **Local Unix socket (`--ctl [<SOCK>]`):** Defaults to `<session_dir>/ctl.sock` with automatic short-path hashing under macOS's `104`-byte `sun_path` limit, `0o600` owner-only permissions, active-listener probing before stale unlink, bounded request queue (`32`), I/O timeouts (`40 s`), and immediate event-loop wakeup so idle/occluded windows respond instantly.
- **Stdio MCP Server (`cadence mcp`):** Zero-dependency JSON-RPC 2.0 MCP server resolving the active `--ctl` socket dynamically per tool call and exposing `cadence_state`, `cadence_meters`, `cadence_keys`, `cadence_pointer`, `cadence_screenshot`, `cadence_action`, and `cadence_listen` (with optional inline base64 PNG / WAV content blocks).
- **Hybrid Key-Script Replay (`--key-script`):** Bounded NDJSON session runner executing mixed wire commands, `KeySequence` strokes, transport advances, and JSON-pointer state assertions directly against `HostSession`.

---

## 5. Provenance Factory Kit Builder (`--render-kit`)

`cadence --render-kit` renders each unmuted Voice Rack of a synthesized source project in 32-bit float with 1:1 loudness parity, trims leading/trailing silence (`-72 dBFS` + `2 ms` half-cosine fade), auto-detects mono channels, writes 16-bit PCM WAVs embedding canonical **RIFF `inst` and `smpl` metadata**, and emits validated portable multi-zone Kit and single-voice presets under `factory-samples/` and `presets/`.
