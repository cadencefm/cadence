# Automation Protocols, Remote `--ctl` Socket, MCP, Takes, Presets & ReBirth `.rbs` Import

This specification defines Cadence's external interfaces and on-disk contracts: the Unified Musical Graph `Project` document & `--check` report contract, the `serde`-validated JSONL host protocol (`--script`, `--stdio`, `--ctl`), the GUI Unix remote-control socket and stdio MCP server (`cadence mcp`), zero-delimiter key-script replay (`--key-script`), crash-safe `.take.jsonl` performance journals and `.cadpkg` portable bundles, `SubgraphPreset` (`SUBGRAPH_PRESET_VERSION = 1`) and `--render-kit`, and the clean-room ReBirth RB-338 `.rbs` importer.

> **Related specifications:** [Unified Graph Model](graph-model.md) · [Workspace & Interaction](workspace-and-interaction.md) · [DSP & Audio Engine](dsp-and-audio-engine.md)

---

## 1. Graph Document Schema, `StateReport` & Unified JSONL Host Protocol

### Strong Internal Types & Project Graph Schema (`crates/core/src/graph/`)

All internal crate boundaries pass strongly typed Rust structs and enums — never untyped `serde_json::Value` payloads, stringly-typed target paths, or ad-hoc JSON round-trips.

Saved `.cadence.json` / `project.json` documents use strict deserialization (`#[serde(deny_unknown_fields)]`, `PROJECT_VERSION = 1`):
- **Top-level fields:** `version: 1`, `meta` (`title`, `bpm`, `time_signature`, `scale`, `swing`, `end_rule`), `start_section: NodeId`, and `graph: ProjectGraph` (`nodes`, `wires`, `groups`).
- **Unified `ParamTarget` addressing:** All `SmartWire`s, `Macro` fan-outs, `SectionDelta::Pin`s, `NoteSpan.locks`, `Action::SetParam`, `Action::LiveValue`, and `MidiTarget::Param` address typed `ParamTarget::Node { node: NodeId, param: ParamId }` (`{"kind": "node", "node": 5, "param": 1}`) or `ParamTarget::Wire { wire: WireId, param: WireParam }` (`{"kind": "wire", "wire": 9, "param": "amount"}`) resolved through `ParamSpec`.

### Unified JSONL Host Protocol (`--script`, `--stdio`, `--ctl`, `cadence mcp`)

All four machine-control surfaces share one request envelope (`HostRequest`) and one dispatch function (`execute_host_request`) in `src/host/protocol/`:

- **Line framing:** Newline-delimited UTF-8 JSON; blank lines are ignored. Maximum request line length is `MAX_REQUEST_BYTES = 65_536` (64 KiB). Oversized lines return `{"ok": false, "error": "JSONL request exceeds 64 KiB"}` without dropping the connection.
- **Request envelope (`#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "id": "optional-client-token",
    "expected_revision": 12,
    "compact": true,
    "action": { "op": "set_tempo", "bpm": 132.0 }
  }
  ```
  Exactly **one** operation field must be present per request (`action`, `keys`, `meters`, `listen`, `screenshot`, or `quit`):
  - **`action`** — a typed `cadence_app::Action` (`#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]`):
    - **Session & transactions:** `get_state` (`compact: bool`), `transaction` (`actions: Vec<Action>`), `undo`, `redo`, `new` (`title?`), `save` (`path?`), `save_bundle` (`dir`), `load` (`path`), `export` (`path`, `bars?`, `stems`), `import_rbs` (`path`).
    - **Project metadata:** `set_title`, `set_tempo`, `set_time_signature`, `set_key`, `set_swing`, `set_end_rule`, `set_start_section`.
    - **Graph topology (nodes, smart wires & groups):** `create_node` (`name`, `body: NodeBody`, `group?`), `rename_node`, `delete_node`, `dissolve_node` (`node` — removes node and heals upstream -> downstream wires), `splice_node` (`wire`, `name`, `body` — splits `A -> B` into `A -> New -> B`), `clone_subgraph` (`source: SubgraphRef`, `attach_to?`), `insert_preset` (`preset: SubgraphPreset`, `attach_to?`), `set_node_mute`, `set_node_solo`, `connect_wire` (`from`, `to`, `payload: WirePayload`), `update_wire` (`wire`, `payload`, `muted?`), `disconnect_wire`, `wrap_group` (`name`, `scope: GroupScope`, `members`), `unwrap_group`, `set_group_members`, `toggle_group_fold`, `pin_group_macro` (`group`, `tag: SafeTag`, `label`, `node`, `param`).
    - **Parameters, Macros, Leaf Contents & Live Performance:** `set_param` (`target: ParamTarget`, `value: ParamValueInput` — `{"norm": 0.5}`, `{"denorm": 1200.0}`, or `{"text": "1.2 kHz"}`), `reset_param`, `bind_param_to_macro` (`target`, `macro_node?`, `amount`), `attach_modulator` (`target`, `name`, `body`, `amount`), `set_note` (`node`, `note: NoteSpan`), `delete_note` (`node`, `step`, `pitch?`), `set_curve_point` (`node`, `point: CurvePoint`), `delete_curve_point` (`node`, `index`), `set_section_base` (`section`, `base_section?`), `set_section_delta` (`section`, `delta: SectionDelta`, `remove`), `load_sample` (`node`, `path`), `set_sampler_region` (`node`, `sample_start`, `sample_end`, `loop_mode`, `loop_start`, `loop_end`, `loop_xfade_ms`), `set_sampler_slices` (`node`, `slices`), `process_sample` (`node`, `operation: SampleBufferOp`), `cue_section` (`section?`, `pass?`), `set_vamp` (`enabled`), `set_follow` (`enabled`), `set_play` (`playing`), `seek_step` (`step`), `audition_node` (`node?`), `live_value` (`target`, `norm`), `release_live_values`, `keep_live_values`, `arm_midi_learn` (`target?`), `bind_midi` (`source`, `mode`, `target: MidiTarget`), `unbind_midi` (`id`), `toggle_audio_record` (`armed?`), `configure_audio_input` (`stream?`, `input?`, `latency_trim_ms?`).
  - **`keys`** — a zero-delimiter `cadence_app::KeySequence` (`Vec<KeyStep>`) dispatched live through `App` (see §3). Responses include all `StateReport` fields plus `keys_sent` and `quit`.
  - **`meters: true`** — returns real-time playback status, `master` (`peak`, `peak_hold`, `clipped`), `bus_meters` (`node_id`, `name`, `role`, `input_peak`, `input_peak_hold`, `output_peak`, `output_peak_hold`, `hot`, `clipped`), Compressor/Limiter `effect_meters` (`node_id`, `name`, `device_id`, `gain_reduction_db`, `gr_hold_db`), `health`, and `audio_input`.
  - **`listen`** — structured audio capture (`ListenRequest::Bars` or `ListenRequest::Live`; see §2).
  - **`screenshot`** — renders the live `WorkspaceView` to PNG offscreen (`ScreenshotRequest { out_path?, width?, height? }`) and returns `{ path, width, height, scale, mode, center_node, active_section, status }`.
  - **`quit: true`** — requests clean session shutdown (`{"id": ..., "ok": true, "revision": N, "quit": true}`).
- **`StateReport` response fields (`crates/app/src/action.rs`):**
  Every `action` and `keys` response embeds the authoritative `StateReport` fields:
  `revision`, `dirty`, `mode` (`"CLUSTER"`, `"DRAWER"`, `"JAM"`, `"RADIAL"`, or `"SHEET"`), `title`, `bpm`, `active_bpm`, `time_signature`, `active_time_signature`, `playing`, `step`, `center_node`, `active_section`, `nodes`, `wires`, `groups`, and `project` (omitted when `compact == true`), alongside host envelope fields (`id`, `ok`, `status`, `vamp`, `follow`, `record_armed`, `audition_node`, `cued_section`, optional `created_node` / `created_wire` / `created_group`, and live `bus_meters` / `effect_meters` / `transport` when connected to `AudioRuntime`).
- **Optimistic concurrency (`expected_revision`):** If supplied and `expected_revision != app.revision()`, the request is rejected without side effects (`ok: false`, `"Revision conflict: expected X, current Y"`).
- **Execution modes:**
  - **`--script FILE`:** Headless offline execution (`audio: None`). Successful requests remain applied if a later request fails; process exits non-zero when any request fails.
  - **`--stdio`:** Live `AudioRuntime` mode (hardware CPAL or `--silent`), ticking `observe_live_engine` every `16 ms` while idle.

### Headless Validation Report (`--check`, `src/main.rs`)

`cadence [PATH] --check` validates `Project` graph invariants, compiles the `ExecutionPlan` (`ScoreTimeline` + lowered voice/mixer graph), verifies sample readiness, and prints one JSON summary object:
`valid`, `ready`, `sample_issues`, `title`, `bpm`, `time_signature`, `nodes`, `wires`, `groups`, `sections`, `bars`, `total_steps`, and `revision`.

---

## 2. GUI Remote Control Socket (`--ctl` & `cadence ctl`) & Stdio MCP (`cadence mcp`)

Launching the GUI with `--ctl [<SOCK>]` binds a local Unix domain control socket (`src/host/ctl.rs`) wired directly into the running `winit` event loop so external tools and AI co-producers can inspect, edit, and audition the active session interactively.

### Socket Lifecycle, Security & Path Resolution

- **Default socket & `SUN_LEN` short-path fallback (`SessionDir::ctl_socket_path`):** Defaults to `<session_dir>/ctl.sock`. On Unix, if the path exceeds `MAX_UNIX_SOCKET_PATH_BYTES = 96` bytes, it hashes the session root with FNV-1a 64-bit to `<temp_dir>/cadence-ctl-<hash16>.sock` (falling back to `/tmp/cadence-ctl-<hash16>.sock`).
- **Owner-only permissions & liveness checks:** Refuses to overwrite non-socket files; probes existing sockets with `UnixStream::connect` to reject a second active server before unlinking any stale socket; binds with `0o600` mode bits.
- **Non-blocking GUI integration:** Accepts connections on `cadence-ctl-accept` and enqueues requests over a bounded `CTL_QUEUE_CAPACITY = 32` `sync_channel` (`CLIENT_IO_TIMEOUT = 40 s`), invoking `set_wake` (`EventLoopProxy`) so requests execute immediately even when the window is idle or occluded. Dropping `CtlServer` stops the listener and deletes the socket plus any auto-generated `ear.wav` and `eye.png`.
- **Client discovery (`resolve_ctl_socket`):** Checks in priority order: (1) `--sock PATH`, (2) `--session-dir DIR`, (3) `CADENCE_CTL_SOCK` environment variable, (4) newest active socket under `<platform_state_dir>/sessions/*/ctl.sock`.

### `cadence ctl` CLI Subcommands (`src/cli.rs`)

| Subcommand | Request Dispatched | Notes |
| --- | --- | --- |
| `cadence ctl state [--compact]` | `action: { op: "get_state", compact }` | Full or compact `StateReport` + live `transport` telemetry |
| `cadence ctl meters` | `meters: true` | Real-time `master`, `bus_meters` (`node_id`, `name`, `role`, peaks/holds/`hot`/`clipped`), `effect_meters` (Compressor/Limiter GR), `health`, and `audio_input` |
| `cadence ctl keys [--text STR] [STROKES...] [--expected-revision N] [--full]` | `keys: KeySequence` | Dispatches discrete zero-delimiter strokes/chords/literal text through the live GUI controller and returns `StateReport` (`mode`, `center_node`, `active_section`, `keys_sent`, `quit`) |
| `cadence ctl screenshot [--out PATH] [--width W] [--height H]` | `screenshot: { ... }` | Renders the live `WorkspaceView` offscreen via `WindowGpu` `FrameCapture` (or `HeadlessGpu` when headless) to PNG (`<session_dir>/eye.png` by default); works even when unfocused or occluded |
| `cadence ctl action <JSON> [--expected-revision N] [--compact]` | `action: JSON` | Executes any typed `cadence_app::Action` JSON object (undoable via `u`) |
| `cadence ctl listen --bars A..B [--solo ...] [--sr HZ] [--out PATH]` | `listen: { mode: "bars", ... }` | Offline deterministic render of 1-based half-open `A..B` or inclusive `A..=B` mapped through `plan.timeline.bar_map` (up to `MAX_LISTEN_BARS = 256`, default `24_000 Hz`, range `8_000..=192_000 Hz`) from live `Project` + `live_values`; `--solo` accepts `Node` or `Group` names/IDs on a temporary clone without mutating GUI state |
| `cadence ctl listen --live SECONDS [--sr HZ] [--out PATH]` | `listen: { mode: "live", ... }` | Captures `0.25..=30.0 s` of real-time speaker output from `AudioRuntime`'s lock-free SPSC stereo tap ring on a background `cadence-live-listen` thread (`LiveListenJob` + RAII `TapBusyGuard`), resamples via `dsp::resample_stereo`, writes 16-bit WAV atomically, and returns peak/RMS/clip/drop telemetry |
| `cadence ctl quit` | `quit: true` | Requests clean shutdown of the live Cadence GUI session |

### Stdio MCP Server (`cadence mcp [--sock PATH | --session-dir DIR]`, `src/host/mcp.rs`)

`cadence mcp` runs a zero-dependency stdio JSON-RPC 2.0 Model Context Protocol server (`initialize` negotiating `2024-11-05` / `2025-03-26` / `2025-06-18`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, bounded to `MAX_MCP_REQUEST_BYTES = 1 MiB`), resolving the active `--ctl` socket dynamically per tool call and exposing 6 typed tools:

- **`cadence_state`** (`{ compact?: boolean }` — default `true`): inspect live `StateReport` and `revision`.
- **`cadence_meters`** (`{}`): fetch real-time `Bus` peaks/headroom/clip flags, Compressor/Limiter gain reduction, `master` levels, transport, and audio health.
- **`cadence_keys`** (`{ keys: KeySequence, expected_revision?: integer, full?: boolean }`): send zero-delimiter strokes, chords, literal text runs, or sustained `press`/`repeat`/`release` events.
- **`cadence_screenshot`** (`{ out_path?: string, width?: integer, height?: integer, include_image?: boolean }`): render the live `WorkspaceView` to PNG offscreen and return structured JSON metadata plus an inline base64 `image/png` content block when within `16 MiB` (`include_image` defaults to `true`; files exceeding `16 MiB` return `inline_media_omitted: true` in metadata so callers read `path` from disk).
- **`cadence_action`** (`{ action: Action, expected_revision?: integer, compact?: boolean }`): execute any typed `cadence_app::Action` JSON object (e.g. `{"op": "set_play", "playing": true}`) with optional `expected_revision` guard.
- **`cadence_listen`** (`{ mode: "bars" | "live", start_bar?: integer, end_bar?: integer, solo?: string[], seconds?: number, sample_rate?: integer, out_path?: string, include_audio?: boolean }`): capture 16-bit stereo WAV and return structured JSON telemetry plus an inline base64 `audio/wav` content block when within `16 MiB` (`include_audio` defaults to `true`; files exceeding `16 MiB` return `inline_media_omitted: true` in metadata so callers read `path` from disk).

---

## 3. Zero-Delimiter Key Protocol & Headless Key-Script Replay (`--key-script`)

`cadence_app::KeySequence` (`Vec<KeyStep>` in `crates/app/src/keys.rs`) is the single key representation shared by `--key-script`, `--ctl keys`, `HostRequest.keys`, and `cadence mcp`. Because steps are discrete JSON array items with `+`-separated chords rather than `<...>` delimited substrings, no ASCII character (`<`, `>`, `(`, `)`, `[`, `]`, `{`, `}`) is ever reserved:

- **1-character string** (`"f"`, `"e"`, `"t"`, `"<"`, `" "`): literal `KeyCode::Char` press.
- **Multi-character string** (`"Enter"`, `"Esc"`, `"Tab"`, `"Shift+Tab"`, `"BackTab"`, `"Backspace"`, `"Space"`, `"Up"`/`"Down"`/`"Left"`/`"Right"`, `"Home"`, `"End"`, `"PageUp"`/`"PageDown"`, and `+`-separated chords such as `"Ctrl+Shift+j"`, `"Ctrl+s"`, `"Ctrl+z"`, `"Alt+m"`): validated strictly at decode time; unknown modifiers or key names fail loudly.
- **`{"text": "..."}`**: literal run of printable characters pressed in order with zero escaping.
- **`{"key": "...", "kind": "press" | "repeat" | "release"}`**: explicit event kind sustaining held Jam notes until `release`.

`--key-script FILE` (`src/host/script.rs`, `ScriptStep`) replays deterministic hybrid keyboard and typed-action sessions directly through `cadence-app`'s controller. Lines are JSON objects (blank lines and `#` comment lines are skipped; extra metadata fields such as `wait_ms` are ignored):

```json
{"label": "Set tempo, start playback, open Jam HUD, and advance 2 bars", "action": {"op": "set_tempo", "bpm": 136.0}, "keys": ["Space", "Ctrl+Shift+j"], "advance": "2 bars", "expect": {"mode": "JAM", "playing": true, "step": 32, "/meta/bpm": 136.0}}
```

Each step must specify at least one of `action`, `actions`, `keys`, `advance`, or `expect`, executed in strict order:

1. **`action`** *(optional)* — a single typed `cadence_app::Action` applied through `App::apply` and `EngineRuntimeState::apply_outcome`.
2. **`actions`** *(optional)* — an ordered array of typed `cadence_app::Action` values applied sequentially.
3. **`keys`** *(optional)* — a `cadence_app::KeySequence` replayed through the modal keyboard router (`Space` -> `Sheet` -> `Radial` -> `Attach` -> `Jam HUD` -> `Leaf Drawer` -> `Cluster`).
4. **`advance`** *(optional)* — duration string parsed in the active section's `time_signature` via `App::advance` (e.g., `"2 bars"`, `"4 beats"`, `"16 steps"`) advancing the headless transport clock (honoring `cued_section`, `vamp`, and `follow`).
5. **`expect`** *(optional)* — map of assertions checked after `action`, `actions`, `keys`, and `advance`:
   - Plain keys match controller summary fields (`title`, `revision`, `dirty`, `mode`, `bpm`, `active_bpm`, `time_signature`, `active_time_signature`, `playing`, `step`, `vamp`, `follow`, `record_armed`, `audition_node`, `center_node`, `active_section`, `nodes`, `wires`, `groups`, `sheet_open`, `radial_open`, `drawer_open`, `jam_open`, `quit`).
   - Keys starting with `/` are evaluated as RFC 6901 JSON Pointers against the serialized `Project` JSON (e.g., `"/meta/bpm"`).

---

## 4. Crash-Safe `.take.jsonl` Journal, Portable `.cadpkg` Bundles & Session Storage

### Bounded Atomic Storage & Portable Bundles (`crates/core/src/{store.rs, bundle.rs}`)

- **Bounded reads (`store::read_bounded`):** Checks `metadata().len() <= max_bytes` *and* caps reads via `File::take(max_bytes + 1)` before allocating memory.
- **Atomic writes (`store::write_atomic`):** Rejects payloads over `max_bytes` before touching disk, writes a unique sibling temp file, `sync_all()`s, atomically `rename`s over the destination, and `fsync`s the parent directory on Unix.
- **Portable `.cadpkg` bundles (`bundle::export_bundle` / `load_bundle` / `load_graph_project_or_bundle`):** Copies all referenced `Sampler` audio files into `<dir>/samples/` with collision-free portable relative locators and writes `<dir>/project.json` atomically (`Action::SaveBundle`).
- **Per-project `SessionDir` (`<platform_state_dir>/sessions/<stem>-<fnv1a64>/` or `--session-dir`):**
  - `lock` (`InstanceLock`): exclusive PID lock rejecting concurrent active editors while cleaning stale locks left by dead PIDs.
  - `recovery.json`: periodic atomic `Project` autosave restored non-destructively via `--recover` (never overwrites the user's project file on disk).
  - `takes/`: auto-recorded `.take.jsonl` session journals when `UserConfig::auto_record_takes` is enabled, pruned to `DEFAULT_UNKEPT_TAKES = 20`.

### Crash-Safe `.take.jsonl` Format (`crates/core/src/take.rs` & `src/host/recording/`)

A take records the exact timeline of a live performance (`TAKE_VERSION = 1`, `MAX_TAKE_BYTES = 32 MiB`) as newline-delimited JSON via `--record-take PATH` or `UserConfig::auto_record_takes`:

1. **Header (line 1):** `TakeHeader { take: 1, title, start_step, active_section: Option<NodeId>, vamp: bool, live_values: BTreeMap<ParamTarget, f32>, project: Box<Project> }` (validated strictly against `TAKE_VERSION = 1` and `PROJECT_VERSION = 1`).
2. **Events & marks:** `TakeEvent { at: u64, label, change: TakeChange }` (`CueSection { section }`, `SetVamp { vamp }`, `NodeMute { node, muted }`, `NodeSolo { node, solo }`, `WireMute { wire, muted }`, `LiveValue { target: ParamTarget, value: Option<f32> }`, `SectionDelta { section, delta, remove }`, `RecordedNote { node, span: NoteSpan }`, `ReplaceProject { project }`) interleaved with periodic `TakeMark { mark: u64 }` bar heartbeats.
3. **Seal line:** `TakeEnd { end: u64 }` followed by `sync_data()`.

**Off-thread streaming & offline rendering:** `open_disk_journal_sink` streams lines on a background `cadence-take-journal` thread so GUI/audio loops never block on disk I/O. `--replay-take FILE` replays a take into `App`, and `--replay-take FILE --render OUT.wav [--take-tail-bars N]` (or `--take FILE --render OUT.wav`) compiles each timestamped `TakeState` segment via `compile_execution_plan_with_live` and renders sample-accurately via `render_schedule_report` while retaining sample buffers from earlier segments.

---

## 5. `SubgraphPreset` Schema (`SUBGRAPH_PRESET_VERSION = 1`) & `--render-kit`

### Unified `SubgraphPreset` (`crates/core/src/graph/project/preset.rs`)

Every reusable synth, drum voice, FX chain, or multi-pad kit preset on disk (`.json` / `.cadpreset`, `SUBGRAPH_PRESET_VERSION = 1`, `MAX_PRESET_BYTES = 512 KiB`, `#[serde(deny_unknown_fields)]`) is a pure `ProjectGraph` sub-graph with zero wrapper types:

```json
{
  "version": 1,
  "name": "Electro Kit",
  "category": "Kit",
  "graph": {
    "nodes": { "...NodeId -> Node..." },
    "wires": { "...WireId -> SmartWire..." },
    "groups": {
      "1": {
        "id": 1,
        "name": "Electro Kit",
        "scope": {
          "kind": "kit",
          "zones": [
            {
              "name": "Kick",
              "low_midi": 36,
              "high_midi": 36,
              "root_midi": 36,
              "low_vel": 0.0,
              "high_vel": 1.0,
              "nodes": [1, 2]
            }
          ]
        },
        "members": [1, 2],
        "folded": true
      }
    }
  },
  "entry_port": [1, { "kind": "trig_in" }],
  "exit_port": [2, "out"]
}
```

- `SubgraphPreset::extract` extracts the induced sub-graph over any node selection (pruning external references and validating `SUBGRAPH_PRESET_VERSION = 1`), and `ProjectGraph::insert_preset` (`Action::InsertPreset`) instantiates it into any `Project` with collision-free monotonic `NodeId`, `WireId`, and `GroupId` remapping.
- **`SubgraphPresetCatalog` (`crates/formats/src/presets.rs`):** Discovers `.json` / `.cadpreset` files across `--preset-dir`, project-adjacent `presets/`, `UserConfig::preset_dirs`, user config `presets/`, and `./presets/` (`MAX_PRESET_FILES = 2_048`), skipping `filter_grooves.json` automatically.

### Offline Kit Stem & Preset Builder (`--render-kit` — `src/host/kit_render/`)

```sh
cadence --render-kit presets/kits/electro-synth.json \
  --out-samples factory-samples/electro \
  --out-preset presets/kits/electro.json \
  [--out-synth-preset presets/kits/electro-live.json] \
  [--out-voices-dir presets/drums] \
  [--kit-name "Electro Kit"] [--sample-rate 48000]
```

For each pad/zone of the source `SubgraphPreset` (`cadence_core::graph::load_preset`, or a `cadence_core::graph::Project`):
1. Renders the isolated pad in 32-bit float via `compile_audition_score` + `render_schedule_f32` (or `render_graph_project_f32` when rendering a soloed `Project` with arranged events), rejecting silent or clipped voices.
2. Trims leading silence at `ONSET_THRESHOLD = 1e-6`, trims trailing silence at `TAIL_THRESHOLD_DBFS = -72.0` (`dsp::db_to_lin(-72.0)`) plus a `TAIL_FADE_MS = 2.0 ms` half-cosine fade-out (`dsp::hann_fade_out`), and writes compact mono WAVs when `|L - R| < MONO_EPSILON = 1e-5`.
3. Writes each 16-bit PCM WAV atomically via `cadence_core::sampler::write_wav_with_metadata`, embedding both **RIFF `inst`** and **RIFF `smpl`** MIDI root/key/velocity chunks.
4. Anchors portable sample locators at `factory-samples/...` (or relative to `--out-preset`), constructs `[Sampler -> Vca]` pad sub-graphs inside a folded `GroupScope::Kit` (`KitZoneSpec` per pad, preserving choke groups), and writes validated `SubgraphPreset` JSON (`SUBGRAPH_PRESET_VERSION = 1`), plus optional multi-zone modular synth `GroupScope::Kit` `SubgraphPreset` (`--out-synth-preset`) and per-pad `"Drum"` `SubgraphPreset`s (`--out-voices-dir`).

---

## 6. Clean-Room ReBirth RB-338 `.rbs` Import Contract

`crates/formats/src/rbs/` (`cadence-formats`, gated behind `feature = "rbs"`, enabled by default in the root `cadence` binary) implements a clean-room MIT binary parser and converter invoked via `--import-rbs FILE`, `cadence FILE.rbs`, `Action::ImportRbs`, or `FileHub`, constructing a strictly public `cadence_core::graph::Project` with zero runtime engine hooks:

- **Bounded inputs:** `MAX_RBS_BYTES = 16 MiB`, `TICKS_PER_BAR = 768`, `POS_PER_BAR = 32` (32nd-note automation resolution), `MAX_RBS_POS = 32_000` (1000 bars).
- **Supported binary formats:**
  - **ReBirth 1.x (`MThd`):** Standard MIDI File with a 7-bit-packed `TinY` SysEx block -> imports `TB-303 A`, `TB-303 B`, and `TR-808` (omits absent `TR-909`).
  - **ReBirth 2.0 (`CAT .... RB40`, file versions `4.0`, `4.1`, `4.2`):** IFF container -> imports `TB-303 A`, `TB-303 B`, `TR-808`, and `TR-909` (with BPM-calibrated sub-step flam `NoteSpan`s).
- **Unified Graph Topology Mapping:**
  - `TB-303 A/B` -> `GroupScope::Poly { voices: 1, legato: true, ... }` Acid sub-graphs (`Vco -> Filter(AcidLowPass) -> Vca`, `Amp Env`, `Filter Env`) with `song.vintage` filter-envelope scaling, mono slide ties, and cross-section slide lookahead.
  - `TR-808` / `TR-909` -> `GroupScope::Kit` sub-graphs instantiated from `SubgraphPresetCatalog` (falling back cleanly to synthesized drum pad sub-graphs with non-fatal `RbsImportSummary::notices` when external presets are absent), Global Accent velocity calibration, and TR-808 primary/alt voice selector routing.
  - **Console Buses, FX & Automation:** `Synths` and `Drums` Aux `Bus`es, `Echo` Return `Bus` (`DelayMode::Stereo` straight 16ths / triplet `4/3x`), `Drive(HardClip)` distortion with synced output trim, rhythmic `Filter` PCF referencing `presets/filter_grooves.json`, `Compressor`, `Section` nodes chained via `ScoreEdge` transitions activating deduplicated `Notes` patterns (with `TransformOp::Transpose` and global `TransformOp::Swing`), and jump-vs-sweep compressed `Curve` nodes wired via `SmartWire`s onto `ParamTarget`s.
