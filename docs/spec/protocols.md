# Automation Protocols, `PointerEvent`, Remote `--ctl` Socket, MCP, Takes, Presets & Host I/O

This specification defines Cadence's standalone binary contract and external interfaces: the `Project` graph document & `--check` report contract, the `serde`-validated JSONL host protocol (`--script`, `--stdio`, `--ctl`) unified behind `HostSession`, typed `PointerEvent` dispatch and `Map | Lens` / `cam_zoom` / `lens_stack` / Ribbon / Corner Moon telemetry & inspection parity across `--ctl` and stdio MCP (`cadence mcp`), zero-delimiter key-script replay (`--key-script`), crash-safe `.take.jsonl` performance journals and `.cadpkg` portable bundles, `SubgraphPreset` (`SUBGRAPH_PRESET_VERSION = 1`) and `--render-kit`, and the narrow `HostIo` boundary (`HostIo::read_dir` for 5-tab keyboard-native `FileHub` and format-agnostic `HostIo::import_external`).

> **Related specifications:** [Unified Graph Model](graph-model.md) · [Workspace & Interaction](workspace-and-interaction.md) · [Slug GPU Renderer](slug-gpu-renderer.md) · [DSP & Audio Engine](dsp-and-audio-engine.md)

---

## 1. Standalone Binary Contract, Graph Document Schema & JSONL Host Protocol

### 1.1 Standalone Self-Contained Binary Contract

The `cadence` binary is **100% standalone and self-contained at runtime**:
- Zero bundled factory presets, example songs, external sample folders, filter groove JSON files, or third-party format importers are required on disk for creating projects, authoring open-modular graphs (`Split`, `Poly`, `Visual`, DSP, `Bus`), playing audio, recording takes, saving `.cadence.json`/`.cadpkg` bundles, or running `--check`, `--script`, `--stdio`, `--ctl`, or `cadence mcp`.
- Optional user/factory asset directories (`presets/`, `filter_grooves.json`, user sample folders) are discovered opportunistically and fall back cleanly when absent.
- Optional third-party song format importers live strictly in feature-gated `crates/formats` crates (such as `feature = "rbs"` for clean-room ReBirth `.rbs` import) and plug in behind the format-agnostic **`HostIo::import_external`** façade (`Action::ImportExternal { path }`) with zero format-specific leaks into `cadence-core`, `cadence-engine`, or `cadence-app`.

### 1.2 Project Graph Schema (`crates/core/src/graph/`)

All internal crate boundaries pass strongly typed Rust structs and enums — never untyped `serde_json::Value` payloads or ad-hoc JSON round-trips.

Saved `.cadence.json` / `project.json` documents use strict deserialization (`#[serde(deny_unknown_fields)]`, `PROJECT_VERSION = 1`):
- **Top-level fields:** `version: 1`, `meta` (`title`, `bpm`, `time_signature`, `scale`, `swing`, `end_rule`), `start_section: NodeId`, and `graph: ProjectGraph` (`nodes`, `wires`, `groups` where `GroupScope` is strictly `Visual` or `Poly`).
- **Rational `960 PPQ` patterns & nonlinear sections:** `NotesSpec` serializes `length_bars` and `events: Vec<NoteSpan>` with exact rational `start_tick`, `dur_tick`, optional `tuplet_group`, polyphonic `notes: Vec<PitchSpec>` (`1..=MAX_CHORD_TONES = 8`), `velocity`, `probability`, `ratchet`, `slide`, and `locks`. `SectionSpec` serializes `bars`, optional `bpm`, `time_signature`, `scale`, `swing`, `capo`, nonlinear markers `is_segno`, `is_coda`, `is_fine`, `base_section`, and `deltas: Vec<SectionDelta>` (`Pin`, `MuteOverride`). `WirePayload::Score(ScoreEdge)` serializes `ScoreTransition::{Next, VoltaPass, LoopBack, DalSegno, DaCapo, ToCoda, Fine}` plus `pickup_steps`, while `WirePayload::Activate(ActivationSpec)` owns per-section voice activation, half-open step-window slicing (`window: Option<(u16, u16)>`), `phase_offset_steps`, `transpose_semitones`, optional `pass`, and `suppress`.
- **Unified `ParamTarget` addressing:** All `SmartWire`s, `Macro` fan-outs, `SectionDelta::Pin`s, `NoteSpan.locks`, `Action::SetParam`, `Action::LiveValue`, `TakeChange::Param`, and `MidiTarget::Param` address typed `ParamTarget::Node { node: NodeId, param: ParamId }` (`{"kind": "node", "node": 5, "param": 1}`) or `ParamTarget::Wire { wire: WireId, param: WireParam }` (`{"kind": "wire", "wire": 9, "param": "amount"}`) resolved through `cadence-core::graph::params::ParamSpec`.

### 1.3 Unified `HostSession` & JSONL Host Protocol (`--script`, `--stdio`, `--ctl`, `cadence mcp`)

GUI, `--script`, `--stdio`, `--ctl`, and `cadence mcp` all execute through one cohesive, error-accumulating **`HostSession`** (guaranteeing forced recovery flush on exit and cleanup of `stop_audition` / `live_notes_off` even if earlier operations fail), sharing one request envelope (`HostRequest`) and one dispatch function (`execute_host_request`) in `src/host/protocol/`:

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
  Exactly **one** operation field must be present per request (`action`, `keys`, `pointer`, `meters`, `listen`, `screenshot`, or `quit`):
  - **`action`** — a typed `cadence_app::Action` (`#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]`):
    - **Session & transactions:** `get_state` (`compact: bool`), `transaction` (`actions: Vec<Action>`), `undo`, `redo`, `new` (`title?`), `save` (`path?`), `save_bundle` (`dir`), `load` (`path`), `export` (`path`, `bars?`, `stems`), `import_external` (`path`).
    - **Project metadata:** `set_title`, `set_tempo`, `set_time_signature`, `set_key`, `set_swing`, `set_end_rule`, `set_start_section`.
    - **Graph topology (nodes, smart wires & groups):** `create_node` (`name`, `body: NodeBody` incl. `Split`, `Variation`, `Bus`, `group?`), `rename_node`, `delete_node`, `dissolve_node` (`node` — removes node and heals upstream -> downstream wires), `splice_node` (`wire`, `name`, `body`), `clone_subgraph` (`source: SubgraphRef`, `attach_to?`), `insert_preset` (`preset: SubgraphPreset`, `attach_to?`), `fork_filter_groove` (`filter_node`), `freeze_node` (`node`), `set_node_mute`, `set_node_solo`, `connect_wire` (`from`, `to`, `payload: WirePayload` — `Signal` | `Events(EventRoute)` | `Score(ScoreEdge)` | `Activate(ActivationSpec)`), `update_wire` (`wire`, `payload`, `muted?`), `set_wire_pre_fader` (`wire`, `pre_fader`), `disconnect_wire`, `attach_bus_insert` (`bus`, `fx`, `index?`), `detach_bus_insert` (`bus`, `fx`), `wrap_group` (`name`, `scope: GroupScope::{Visual, Poly}`, `members`), `rename_group`, `set_group_scope`, `unwrap_group`, `set_group_members`, `toggle_group_fold`, `pin_group_macro` (`group`, `preferred_tag?`, `label`, `node`, `param`).
    - **Parameters, Macros, Node Contents, Metering & Live Performance:** `set_param` (`target: ParamTarget`, `value: ParamValueInput` — normalized float or unit-suffixed string `"1.2 kHz"`), `reset_param`, `bind_param_to_macro` (`target`, `macro_node?`, `amount`), `attach_modulator` (`target`, `name`, `body`, `amount`), `set_note` (`node`, `note: NoteSpan`), `set_notes_events` (`node`, `events`, `coalesce_step?`), `delete_note` (`node`, `step`, `pitch?`), `set_curve_point` (`node`, `point: CurvePoint`), `move_curve_point` (`node`, `index`, `step_pos`, `value`), `delete_curve_point` (`node`, `index`), `set_section_base` (`section`, `base_section?`), `set_section_flags` (`section`, `is_segno?`, `is_coda?`, `is_fine?`), `set_section_delta` (`section`, `delta: SectionDelta::{Pin, MuteOverride}`, `remove`), `set_section_activation` (`section`, `target`, `pass?`, `activation: Option<ActivationSpec>`), `load_sample` (`node`, `path`), `set_sampler_region` (`node`, `sample_start`, `sample_end`, `loop_mode`, `loop_start`, `loop_end`, `loop_xfade_ms`), `set_sampler_slices` (`node`, `slices`), `process_sample` (`node`, `operation: SampleBufferOp`), `cue_section` (`section?`, `pass?`), `set_vamp` (`enabled`), `set_follow` (`enabled`), `set_play` (`playing`), `seek_step` (`step`), **`clear_clips`** (`Action::ClearClips` — atomically clears latched `clipped` and peak-hold latches across Master and all mixer buses via `MixerEngine::clear_clips()`), `audition_node` (`node?`), `live_value` (`target`, `norm`), `release_live_values`, `keep_live_values`, `arm_midi_learn` (`target?`), `bind_midi` (`source`, `mode`, `target: MidiTarget`), `unbind_midi` (`id`), `toggle_audio_record` (`armed?`), `configure_audio_input` (`stream?`, `input?`, `latency_trim_ms?`).
  - **`keys`** — a zero-delimiter `cadence_app::KeySequence` (`Vec<KeyStep>`) dispatched live through `App` (see §3). Responses include all `StateReport` fields plus `keys_sent` and `quit`.
  - **`pointer`** — a typed `cadence_app::PointerEvent` (or sequence of `PointerEvent`s; see §1.4) hit-tested against the latest co-emitted `HitMap` in live GUI mode and dispatched through `App::handle_pointer`. Responses include updated `StateReport` fields (`focus_node`, `center_node`, `mode`, `cam_zoom`, `lens_stack`, etc.).
  - **`meters: true`** — returns continuous real-time playback status (reflecting honest tail decay down to `-inf dBFS` even while stopped, with latched `clipped` persisting until `Action::ClearClips`), `master` (`peak`, `peak_hold`, `clipped`), `bus_meters` (`node_id`, `name`, `role`, `input_peak`, `input_peak_hold`, `output_peak`, `output_peak_hold`, `hot`, `clipped`), Compressor/Limiter `effect_meters` (`node_id`, `name`, `device_id`, `gain_reduction_db`, `gr_hold_db`), `health`, and `audio_input`.
  - **`listen`** — structured audio capture (`ListenRequest::Bars` or `ListenRequest::Live`; see §2).
  - **`screenshot`** — renders the live `WorkspaceView` to PNG offscreen (`ScreenshotRequest { out_path?, width?, height? }`) and returns `{ path, width, height, scale, mode, active_lens, focus_node, center_node, active_section, cam_zoom, pan_x, pan_y, lens_stack_depth, ribbon_visible, active_corner_moon, status }`.
  - **`quit: true`** — requests clean session shutdown (`{"id": ..., "ok": true, "revision": N, "quit": true}`).
- **`StateReport` response fields (`crates/app/src/action.rs`):**
  - Core domain & transport: `revision`, `dirty`, `title`, `bpm`, `active_bpm`, `time_signature`, `active_time_signature`, `playing`, `step`, `nodes`, `wires`, `groups`, and `project` (omitted when `compact == true`).
  - Workspace, Starfield, Lens, Ribbon & Corner Moon telemetry (`insert_starfield_state_fields`):
    - `workspace_mode` (`"Map"` | `"Lens"`), `lens_kind` (active Lens kind when inside a Lens), and `lens_stack_depth: usize`.
    - `focus_id` (focused node or folded group endpoint) and `center_id: NodeId` (Living Hero), alongside `active_section: NodeId`.
    - `cam_zoom: f32` and `pan: [f32; 2]` (continuous `Map` viewport state).
    - `ribbon_visible: bool` (Floating Arrangement Ribbon visibility toggled via `g r`), `mix_focus: bool` (in-graph Mix Focus toggled via `X` / `g x`), `provenance_open: bool`, and `provenance_node: Option<NodeId>` (Inline Event Provenance Catch popover toggled via `C`).
    - `focused_moon: Option<MoonCorner>` (`"TopRight"` | `"BottomLeft"` | `"BottomRight"` — the 3 live performance Corner Moons, `Alt+1..3`).
    - `font_family` and `ui_scale` typography/scale preferences.
    - Host envelope fields: `id`, `ok`, `status`, `vamp`, `follow`, `record_armed`, `audition_node`, `cued_section`, optional `created_node` / `created_wire` / `created_group`, and live telemetry when connected to `AudioRuntime`.
- **Optimistic concurrency (`expected_revision`):** If supplied and `expected_revision != app.revision()`, the request is rejected without side effects (`ok: false`, `"Revision conflict: expected X, current Y"`).
- **Execution modes:**
  - **`--script FILE`:** Headless offline execution (`audio: None`). Successful requests remain applied if a later request fails; process exits non-zero on failure.
  - **`--stdio`:** Live `AudioRuntime` mode (hardware CPAL or `--silent`), ticking `observe_live_engine` every `16 ms` while idle.

### 1.4 Typed `PointerEvent` Protocol (`crates/app`, `crates/gui`, `src/host/gui.rs`)

Both interactive `winit` mouse/trackpad input and remote `--ctl` / `cadence mcp` pointer automation speak one strongly typed `PointerEvent` contract resolved against the co-emitted `HitMap` (`crates/gui/src/hit.rs`):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerModifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PointerEvent {
    Move  { x: f32, y: f32, dx: f32, dy: f32, modifiers: PointerModifiers },
    Down  { x: f32, y: f32, button: PointerButton, click_count: u8, modifiers: PointerModifiers },
    Up    { x: f32, y: f32, button: PointerButton, modifiers: PointerModifiers },
    Wheel { x: f32, y: f32, delta_x: f32, delta_y: f32, modifiers: PointerModifiers },
    Pinch { x: f32, y: f32, delta: f32, modifiers: PointerModifiers },
}
```

- Coordinates `(x, y)` are logical viewport pixels; relative `(dx, dy)` deltas drive pointer-locked continuous scrub (`CursorGrabMode::Locked` / `Confined` fallback) and Marking-Menu Flick (`> 38 px` right-hold).
- `src/host/gui.rs` resolves `HitMap::hit_test(x, y)` before passing `(event, hit_target)` into `App::handle_pointer`, guaranteeing identical z-order precedence (`Confirm > Radial > Sheet > Corner Moons & Ribbon > Active Lens > Starfield Cards & Ports > Bezier Wires > Empty Sky`) for both human pointer gestures and scripted `--ctl` / `cadence mcp` verification.

### 1.5 Headless Validation Report (`--check`, `src/main.rs`)

`cadence [PATH] --check` validates `Project` graph invariants, runs bounded nonlinear `walk_score`, compiles the `ExecutionPlan` with an explicit `CompileContext`, verifies sample readiness, and prints one JSON summary object:
`valid`, `ready`, `sample_issues`, `title`, `bpm`, `time_signature`, `nodes`, `wires`, `groups`, `sections`, `bars`, `total_steps`, and `revision`.

---

## 2. GUI Remote Control Socket (`--ctl` & `cadence ctl`) & Stdio MCP (`cadence mcp`)

Launching the GUI with `--ctl [<SOCK>]` binds a local Unix domain control socket (`src/host/ctl.rs`) wired directly into the running `winit` event loop so external tools and AI co-producers can inspect, edit, navigate, and audition the active session interactively.

### Socket Lifecycle, Security & Path Resolution

- **Default per-workspace/session socket & `SUN_LEN` short-path fallback (`SessionDir::ctl_socket_path`):** Defaults to `<session_dir>/ctl.sock` scoped cleanly per workspace/session so multiple concurrent Cadence instances do not collide. On Unix, if the path exceeds `MAX_UNIX_SOCKET_PATH_BYTES = 96` bytes, it hashes the session root with FNV-1a 64-bit to `<temp_dir>/cadence-ctl-<hash16>.sock` (falling back to `/tmp/cadence-ctl-<hash16>.sock`).
- **Owner-only permissions, connection cap & liveness checks:** Refuses to overwrite non-socket files; probes existing sockets with `UnixStream::connect` to reject a second active server before unlinking any stale socket; binds with `0o600` mode bits; bounds concurrent connections at `MAX_CTL_CONNECTIONS = 16`.
- **Non-blocking GUI integration:** Accepts connections on `cadence-ctl-accept` and enqueues requests over a bounded `CTL_QUEUE_CAPACITY = 32` `sync_channel` (`CLIENT_IO_TIMEOUT = 40 s`), invoking `set_wake` (`EventLoopProxy`) so requests execute immediately even when the window is idle or occluded. Dropping `CtlServer` stops the listener and deletes the socket plus auto-generated `ear.wav` and `eye.png`.
- **Client discovery (`resolve_ctl_socket`):** Checks in priority order: (1) `--sock PATH`, (2) `--session-dir DIR`, (3) `CADENCE_CTL_SOCK` environment variable, (4) active socket for the current workspace/session, (5) newest active socket under `<platform_state_dir>/sessions/*/ctl.sock`.

### `cadence ctl` CLI Subcommands (`src/cli.rs`)

| Subcommand | Request Dispatched | Notes |
| --- | --- | --- |
| `cadence ctl state [--compact]` | `action: { op: "get_state", compact }` | Full or compact `StateReport` (`Map \| Lens`, `focus_node`, `center_node`, `cam_zoom`, `pan`, `lens_stack`, `ribbon_visible`, `active_corner_moon`) + live `transport` telemetry |
| `cadence ctl meters` | `meters: true` | Real-time continuous `master`, `bus_meters`, `effect_meters`, `health`, and `audio_input` (honest stop tails + latched `clipped`) |
| `cadence ctl keys [--text STR] [STROKES...] [--expected-revision N] [--full]` | `keys: KeySequence` | Dispatches discrete zero-delimiter strokes/chords/literal text through the live GUI controller and returns `StateReport` |
| `cadence ctl pointer <JSON> [--expected-revision N]` | `pointer: PointerEvent` | Dispatches a typed `PointerEvent` (or sequence) through the live `HitMap` + `App::handle_pointer` and returns `StateReport` |
| `cadence ctl screenshot [--out PATH] [--width W] [--height H]` | `screenshot: { ... }` | Renders the live `WorkspaceView` offscreen via `WindowGpu` `FrameCapture` (or `HeadlessGpu`) to PNG (`<session_dir>/eye.png` by default) with full `Map \| Lens` / `cam_zoom` / `lens_stack` metadata |
| `cadence ctl action <JSON> [--expected-revision N] [--compact]` | `action: JSON` | Executes any typed `cadence_app::Action` JSON object (including `clear_clips`; undoable via `u` where mutating) |
| `cadence ctl listen --bars A..B [--solo ...] [--sr HZ] [--out PATH]` | `listen: { mode: "bars", ... }` | Offline deterministic render of 1-based half-open `A..B` or inclusive `A..=B` mapped through `plan.timeline.bar_map` (`MAX_LISTEN_BARS = 256`, default `24_000 Hz`, range `8_000..=192_000 Hz`) |
| `cadence ctl listen --live SECONDS [--sr HZ] [--out PATH]` | `listen: { mode: "live", ... }` | Captures `0.25..=30.0 s` of real-time speaker output from `AudioRuntime`'s lock-free SPSC stereo tap ring on `cadence-live-listen`, resamples via `dsp::resample_stereo`, writes 16-bit WAV atomically, and returns peak/RMS/clip/drop telemetry |
| `cadence ctl quit` | `quit: true` | Requests clean shutdown of the live Cadence GUI session |

### Stdio MCP Server (`cadence mcp [--sock PATH | --session-dir DIR]`, `src/host/mcp.rs`)

`cadence mcp` runs a zero-dependency stdio JSON-RPC 2.0 Model Context Protocol server (`initialize` negotiating `2024-11-05` / `2025-03-26` / `2025-06-18`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, bounded to `MAX_MCP_REQUEST_BYTES = 1 MiB`), resolving the active `--ctl` socket dynamically per tool call and exposing 7 typed tools:

- **`cadence_state`** (`{ compact?: boolean }` — default `true`): inspect live `StateReport` including `revision`, `mode`, `active_lens`, `focus_node`, `center_node`, `cam_zoom`, `pan_x`, `pan_y`, `lens_stack`, `ribbon_visible`, and `active_corner_moon`.
- **`cadence_meters`** (`{}`): fetch real-time `Bus` peaks/headroom/latched clip flags (including honest continuous tail decay while stopped), Compressor/Limiter gain reduction, `master` levels, transport, and audio health.
- **`cadence_keys`** (`{ keys: KeySequence, expected_revision?: integer, full?: boolean }`): send zero-delimiter strokes, chords, literal text runs, or sustained `press`/`repeat`/`release` events.
- **`cadence_pointer`** (`{ events: PointerEvent[], expected_revision?: integer }`): send typed pointer gestures (`Move`, `Down`, `Up`, `Wheel`, `Pinch`) evaluated against the live co-emitted `HitMap`.
- **`cadence_screenshot`** (`{ out_path?: string, width?: integer, height?: integer, include_image?: boolean }`): render the live `WorkspaceView` to PNG offscreen and return structured JSON metadata plus an inline base64 `image/png` content block when within `16 MiB` (`inline_media_omitted: true` when larger).
- **`cadence_action`** (`{ action: Action, expected_revision?: integer, compact?: boolean }`): execute any typed `cadence_app::Action` JSON object (including `clear_clips`) with optional `expected_revision` guard.
- **`cadence_listen`** (`{ mode: "bars" | "live", start_bar?: integer, end_bar?: integer, solo?: string[], seconds?: number, sample_rate?: integer, out_path?: string, include_audio?: boolean }`): capture 16-bit stereo WAV and return structured JSON telemetry plus an inline base64 `audio/wav` content block when within `16 MiB`.

---

## 3. Zero-Delimiter Key Protocol & Headless Key-Script Replay (`--key-script`)

`cadence_app::KeySequence` (`Vec<KeyStep>` in `crates/app/src/keys.rs`) is the single key representation shared by `--key-script`, `--ctl keys`, `HostRequest.keys`, and `cadence mcp`. Because steps are discrete JSON array items with `+`-separated chords rather than `<...>` delimited substrings, no ASCII character is reserved:

- **1-character string** (`"f"`, `"e"`, `"t"`, `"<"`, `" "`): literal `KeyCode::Char` press.
- **Multi-character string** (`"Enter"`, `"Shift+Enter"`, `"Esc"`, `"Tab"`, `"Shift+Tab"`, `"BackTab"`, `"Backspace"`, `"Space"`, `"Up"`/`"Down"`/`"Left"`/`"Right"`, `"Home"`, `"End"`, `"PageUp"`/`"PageDown"`, and `+`-separated chords such as `"Ctrl+Shift+j"`, `"Ctrl+Shift+p"`, `"Alt+1"`..`"Alt+3"`, `"Ctrl+s"`, `"Ctrl+z"`): validated strictly at decode time.
- **`{"text": "..."}`**: literal run of printable characters pressed in order with zero escaping.
- **`{"key": "...", "kind": "press" | "repeat" | "release"}`**: explicit event kind sustaining held Jam notes until `release`.

`--key-script FILE` (`src/host/script.rs`, `ScriptStep`) replays deterministic hybrid keyboard and typed-action sessions directly through `cadence-app`'s controller (blank lines and `#` comments skipped). Each step specifies at least one of `action`, `actions`, `keys`, `advance`, or `expect`, executed in strict order:
1. **`action`** / **`actions`** — typed `cadence_app::Action`(s) applied through `App::apply` and `EngineRuntimeState::apply_outcome`.
2. **`keys`** — `cadence_app::KeySequence` replayed through the strict 12-layer scoped modal router (`crates/app/src/router/`: `Confirm -> Sheet -> Radial -> Provenance -> Jam -> Flash -> Moon -> Lens -> GlobalChords -> Starfield`).
3. **`advance`** — duration string (`"2 bars"`, `"4 beats"`, `"16 steps"`) parsed in the active section's `time_signature` via `App::advance`.
4. **`expect`** — assertions checked against controller summary fields (`title`, `revision`, `dirty`, `workspace_mode`, `lens_kind`, `bpm`, `active_bpm`, `time_signature`, `active_time_signature`, `playing`, `step`, `vamp`, `follow`, `record_armed`, `audition_node`, `focus_id`, `center_id`, `active_section`, `cam_zoom`, `pan`, `lens_stack_depth`, `ribbon_visible`, `focused_moon`, `mix_focus`, `provenance_open`, `provenance_node`, `nodes`, `wires`, `groups`, `quit`) or RFC 6901 JSON Pointers against the serialized `Project` JSON (`"/meta/bpm"`).

---

## 4. Crash-Safe `.take.jsonl` Journal, Portable `.cadpkg` Bundles & Session Storage

### Bounded Atomic Storage & Portable Bundles (`crates/core/src/{store.rs, bundle.rs}`)

- **Bounded reads (`store::read_bounded`):** Checks `metadata().len() <= max_bytes` *and* caps reads via `File::take(max_bytes + 1)` before allocating memory.
- **Atomic writes (`store::write_atomic`):** Rejects payloads over `max_bytes` before touching disk, writes a unique sibling temp file, `sync_all()`s, atomically `rename`s over the destination, and `fsync`s the parent directory on Unix.
- **Single path-predicate SPOT (`store::is_native_project_path`):** Authoritative classifier for native `.cadence`/`.json`/`.cadpkg` project paths shared across CLI startup, `FileHub`, and host adapters.
- **Portable `.cadpkg` bundles (`bundle::export_bundle` / `load_bundle` / `load_graph_project_or_bundle`):** Copies all referenced `Sampler` audio files into `<dir>/samples/` via collision-safe staging (so in-place bundling never overwrites another node's source WAV) with portable relative locators, and writes `<dir>/project.json` atomically (`Action::SaveBundle`).
- **Per-project `SessionDir` (`<platform_state_dir>/sessions/<stem>-<fnv1a64>/` or `--session-dir`):**
  - `lock` (`SessionLock`): race-safe exclusive PID lock rejecting concurrent active editors while cleaning stale locks left by dead PIDs across Unix and non-Unix hosts.
  - `recovery.json`: periodic atomic `Project` autosave (flushed unconditionally on `HostSession` exit) restored non-destructively via `--recover`.
  - `takes/`: auto-recorded `.take.jsonl` session journals when `UserConfig::auto_record_takes` is enabled, pruned to `DEFAULT_UNKEPT_TAKES = 20`.

### Crash-Safe `.take.jsonl` Format (`crates/core/src/take.rs` & `src/host/recording/`)

A take records the exact timeline of a live performance (`TAKE_VERSION = 1`, `MAX_TAKE_BYTES = 32 MiB`) as newline-delimited JSON via `--record-take PATH` or `UserConfig::auto_record_takes`:

1. **Header (line 1):** `TakeHeader { take: 1, title, start_step, active_section: Option<NodeId>, vamp: bool, live_values: BTreeMap<ParamTarget, f32>, project: Box<Project> }` (validated strictly against `TAKE_VERSION = 1` and `PROJECT_VERSION = 1`).
2. **Events & marks:** `TakeEvent { at: u64, label, change: TakeChange }` interleaved with periodic `TakeMark { mark: u64 }` bar heartbeats:
   - **`Param { target: ParamTarget, norm: f32 }`**: lightweight streaming delta for authored parameter edits (`SetParam` / `ResetParam`), avoiding full-project snapshots on every fader or knob gesture.
   - **`LiveValue { target: ParamTarget, value: Option<f32> }`**: live performance ride override or release.
   - **`CueSection { section, pass }`**, **`SetVamp { vamp }`**, **`NodeMute { node, muted }`**, **`NodeSolo { node, solo }`**, **`RecordedNote { node, span: NoteSpan }`**.
   - **`ReplaceProject { project }`**: full validated graph snapshot emitted strictly on structural graph edits, undo, or redo.
3. **Seal line:** `TakeEnd { end: u64 }` followed by `sync_data()`.

**Off-thread streaming & offline rendering:** `open_disk_journal_sink` streams lines on a background `cadence-take-journal` thread so GUI/audio loops never block on disk I/O. `--replay-take FILE` replays a take into `App`, and `--replay-take FILE --render OUT.wav [--take-tail-bars N]` compiles each timestamped `TakeState` segment via `compile_execution_plan_with_live` with an explicit `CompileContext` and renders sample-accurately via `render_schedule_report` while retaining sample buffers from earlier segments.

---

## 5. `SubgraphPreset` Schema (`SUBGRAPH_PRESET_VERSION = 1`) & `--render-kit`

### Unified `SubgraphPreset` (`crates/core/src/graph/project/preset.rs`)

Every reusable synth, drum voice, FX chain, or multi-pad kit preset on disk (`.json` / `.cadpreset`, `SUBGRAPH_PRESET_VERSION = 1`, `MAX_PRESET_BYTES = 512 KiB`, `#[serde(deny_unknown_fields)]`) is a pure `ProjectGraph` sub-graph using the exact same open-modular primitives (`NodeBody::Split`, `WirePayload::Events(EventRoute)`, `GroupScope::Visual`, and `GroupScope::Poly`):

```json
{
  "version": 1,
  "name": "Electro Kit",
  "category": "Kit",
  "graph": {
    "nodes": {
      "1": { "id": 1, "name": "Electro Split", "body": { "type": "split", "spec": {} }, "group": 1 },
      "2": { "id": 2, "name": "Kick Sampler",  "body": { "type": "sampler", "spec": { "...": "..." } }, "group": 1 },
      "3": { "id": 3, "name": "Electro Bus",   "body": { "type": "bus", "spec": { "role": "group" } }, "group": 1 }
    },
    "wires": {
      "1": {
        "id": 1,
        "from": [1, "out"],
        "to": [2, "events"],
        "payload": {
          "kind": "events",
          "low_midi": 36,
          "high_midi": 36,
          "low_vel": 0.0,
          "high_vel": 1.0,
          "choke_group": null,
          "transpose": 0,
          "root_override": 36
        }
      },
      "2": {
        "id": 2,
        "from": [2, "out"],
        "to": [3, "audio_in"],
        "payload": { "kind": "signal", "mode": "add", "amount": 1.0, "curve": "linear" }
      }
    },
    "groups": {
      "1": {
        "id": 1,
        "name": "Electro Kit",
        "scope": { "kind": "visual" },
        "members": [1, 2, 3],
        "folded": true
      }
    }
  },
  "entry_port": [1, "events"],
  "exit_port": [3, "out"]
}
```

- Polyphonic synth presets wrap their voice modules in `GroupScope::Poly { voices, legato, glide_ms }` with `entry_port` targeting `InPort::Events`.
- `SubgraphPreset::extract` extracts the induced sub-graph over any node selection (pruning external references and validating `SUBGRAPH_PRESET_VERSION = 1`), and `ProjectGraph::insert_preset` (`Action::InsertPreset`) instantiates it into any `Project` with collision-free monotonic `NodeId`, `WireId`, and `GroupId` remapping.
- **Optional `SubgraphPresetCatalog` & Synthetic Factory Sub-Graph Presets:** Discovers `.json` / `.cadpreset` files across `--preset-dir`, project-adjacent `presets/`, `UserConfig::preset_dirs`, user config `presets/`, and `./presets/` (`MAX_PRESET_FILES = 2_048`) when present (skipping `filter_grooves.json`), alongside built-in 100% synthetic Factory Sub-Graph Presets surfaced in `Browser (gs)`.

### Offline Kit Stem & Preset Builder (`--render-kit` — `src/host/kit_render/`)

```sh
cadence --render-kit presets/kits/electro-synth.json \
  --out-samples factory-samples/electro \
  --out-preset presets/kits/electro.json \
  [--out-synth-preset presets/kits/electro-live.json] \
  [--out-voices-dir presets/drums] \
  [--kit-name "Electro Kit"] [--sample-rate 48000]
```

For each pad route fanning out from the source `NodeBody::Split` in a `SubgraphPreset` (or `Project`):
1. Renders the isolated pad in 32-bit float via `compile_audition_score` + `render_schedule_f32` (or `render_graph_project_f32` for arranged projects), rejecting silent or clipped voices.
2. Trims leading silence at `ONSET_THRESHOLD = 1e-6`, trims trailing silence at `TAIL_THRESHOLD_DBFS = -72.0` (`dsp::db_to_lin(-72.0)`) plus a `TAIL_FADE_MS = 2.0 ms` half-cosine fade-out (`dsp::hann_fade_out`), and writes compact mono WAVs when `|L - R| < MONO_EPSILON = 1e-5`.
3. Writes each 16-bit PCM WAV atomically via `cadence_core::sampler::write_wav_with_metadata`, embedding both **RIFF `inst`** and **RIFF `smpl`** MIDI root/key/velocity chunks.
4. Anchors portable sample locators relative to `--out-preset` (or `factory-samples/...`), constructs `[Sampler -> Vca]` pad sub-graphs routed from a `NodeBody::Split` via `WirePayload::Events(EventRoute)` (preserving key ranges, velocity windows, and choke groups) summing into a kit `Bus`, folds them inside a `GroupScope::Visual` `SubgraphPreset` (`SUBGRAPH_PRESET_VERSION = 1`), and optionally writes live synth (`--out-synth-preset`) and per-pad `"Drum"` (`--out-voices-dir`) presets.

---

## 6. Narrow `HostIo` Boundary (`HostIo::read_dir` & `HostIo::import_external`)

`cadence-app` performs zero direct filesystem or OS-dialog syscalls; all host I/O crosses the injected **`HostIo`** trait (`crates/app/src/host_io/mod.rs`), implemented by `CoreHostIo` (production OS adapter) and `MemoryHostIo` (100% synthetic in-memory test harness):

### 6.1 Directory Listing for 5-Tab Keyboard-Native `FileHub` (`HostIo::read_dir`)
- `HostIo::read_dir(&self, path: &Path) -> Result<Vec<DirEntryInfo>>` returns typed directory entries (`DirEntryInfo { path, file_name, is_dir, is_file }`) alongside `current_dir`, `home_dir`, `exists`, `is_dir`, `is_file`, `file_len`, `canonicalize`, `read_bounded`, and `write_atomic`.
- The 5-tab keyboard-native **`FileHub (go)`** sheet (`Recent`, `Projects`, `Save & Bundle`, `Export WAV/Stems`, `Import External`) browses project directories, `.cadpkg` bundles, and external import candidates directly through `HostIo::read_dir` — making the entire file workflow keyboard-driven and 100% unit-testable under `MemoryHostIo` while keeping native OS file pickers (`PromptOpenProject`, `PromptSaveProjectAs`, etc.) strictly opt-in behind **`[F]`**.

### 6.2 Format-Agnostic External Importers (`HostIo::import_external` & `crates/formats`)

Third-party song format importers are strictly optional, feature-gated modules inside `crates/formats` invoked uniformly through **`HostIo::import_external`** (`Action::ImportExternal { path }`, `FileHub`, or opening a recognized file extension on the CLI). Every importer constructs a strictly public `cadence_core::graph::Project` with zero runtime hooks into `cadence-core`, `cadence-engine`, or `cadence-app`.

#### Clean-Room ReBirth RB-338 `.rbs` Importer (`feature = "rbs"`, `crates/formats/src/rbs/`)

- **Bounded inputs:** `MAX_RBS_BYTES = 16 MiB`, `TICKS_PER_BAR = 768`, `POS_PER_BAR = 32` (32nd-note automation resolution), `MAX_RBS_POS = 32_000` (1000 bars).
- **Supported binary formats:**
  - **ReBirth 1.x (`MThd`):** Standard MIDI File with a 7-bit-packed `TinY` SysEx block -> imports `TB-303 A`, `TB-303 B`, and `TR-808`.
  - **ReBirth 2.0 (`CAT .... RB40`, versions `4.0`, `4.1`, `4.2`):** IFF container -> imports `TB-303 A`, `TB-303 B`, `TR-808`, and `TR-909` (with BPM-calibrated sub-step flam `NoteSpan`s lowered to rational `960 PPQ` ticks).
- **Open-Graph Topology Mapping:**
  - `TB-303 A/B` -> `GroupScope::Poly { voices: 1, legato: true, ... }` Acid sub-graphs (`Vco -> Filter(AcidLowPass) -> Vca`, `Amp Env`, `Filter Env`) driven via 1-wire `InPort::Events`, with `song.vintage` filter-envelope scaling, mono slide ties, and cross-section slide lookahead.
  - `TR-808` / `TR-909` -> `NodeBody::Split` + `WirePayload::Events(EventRoute)` pad chains summing into a kit `Bus`, folded cleanly in `GroupScope::Visual` (instantiated from optional external presets when present, or falling back cleanly to synthesized drum pad sub-graphs with non-fatal import notices), Global Accent velocity calibration, and TR-808 primary/alt voice routing.
  - **Console Buses, FX & Automation:** `Synths` and `Drums` Aux `Bus`es, `Echo` Return `Bus` (`DelayMode::Stereo` straight 16ths / triplet `4/3x`), `Drive(HardClip)` with synced output trim, rhythmic `Filter` PCF (resolved via `CompileContext`, falling back neutrally if external groove banks are absent), `Compressor`, `Section` nodes chained via `ScoreEdge` transitions activating deduplicated `Notes` patterns (with `TransformOp::Transpose` and `TransformOp::Swing`), and jump-vs-sweep compressed `Curve` nodes wired via `SmartWire`s onto `ParamTarget`s.
