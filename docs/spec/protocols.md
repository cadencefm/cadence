# Automation Protocols, Remote `--ctl` Socket, MCP, Takes, Presets & ReBirth `.rbs` Import

This specification defines Cadence's external interfaces and on-disk contracts: the `Project` graph document & `--check` report contract, the `serde`-quarantined JSONL host protocol (`--script`, `--stdio`, `--ctl`), the GUI Unix remote-control socket and stdio MCP server (`cadence mcp`), zero-delimiter key-script replay, crash-safe performance takes, sub-graph presets and `--render-kit`, and the clean-room ReBirth RB-338 `.rbs` importer.

> **Related specifications:** [Unified Graph Model](graph-model.md) · [Workspace & Interaction](workspace-and-interaction.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [CLI & Scripting Guide](../guide/08-cli-scripting-and-live-ctl.md)

---

## 1. Graph Document Schema, Strong Typing & Unified JSONL Host Protocol

### Strong Internal Types & Project Graph Schema (`crates/core/src/store/`)

All internal crate boundaries pass strongly typed Rust structs and enums — never untyped `serde_json::Value` payloads, stringly-typed target paths, or ad-hoc JSON round-trips. Deriving `Serialize`/`Deserialize` on domain types (and using `serde` for persistence, host protocols, presets, configs, or structured parameter/value parsing) is welcome wherever strong types are preserved.

Saved `.cadence` / `project.json` documents use strict deserialization (`#[serde(deny_unknown_fields)]`):
- **Top-level fields:** `version: 1`, `meta` (`title`, `bpm`, `time_signature`, `root_midi`, `scale`, `swing`, `end_rule`), `start_section: NodeId`, and `graph: ProjectGraph` (`nodes`, `wires`, `groups`).
- **Unified `(NodeId, ParamId)` & `(WireId, WireParam)` addressing:** All `SmartWire`s, `Macro` fan-outs, `SectionDelta::Pin`s, `NoteSpan.locks`, `Action::SetParam`, and `Action::LiveValue` address typed `(NodeId, ParamId)` or `WireId` targets resolved through `ParamSpec`.

### Unified JSONL Host Protocol (`--script`, `--stdio`, `--ctl`, `cadence mcp`)

All four machine-control surfaces share one request envelope (`HostRequest`) and one dispatch function (`execute_host_request`) in `src/host/protocol.rs`:

- **Line framing:** Newline-delimited UTF-8 JSON; blank lines are ignored. Maximum line length is `MAX_REQUEST_BYTES = 65_536` (64 KiB). Oversized lines return `{"ok": false, "error": "JSONL request exceeds 64 KiB"}` without dropping the connection.
- **Request envelope (`#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "id": "optional-client-token",
    "expected_revision": 12,
    "compact": true,
    "action": { "op": "set_tempo", "bpm": 132.0 }
  }
  ```
  Exactly **one** operation field must be present per request (`action`, `keys`, `meters`, `listen`, or `screenshot`):
  - **`action`** — a typed `cadence_app::Action` (`#[serde(tag = "op", rename_all = "snake_case")]`), including:
    - Session & transactions: `get_state`, `transaction` (atomic batch of actions), `undo`, `redo`, `new`, `save`, `save_bundle`, `load`, `export` (plus `import_rbs` under `--features rbs`).
    - Project metadata: `set_title`, `set_tempo`, `set_time_signature`, `set_key`, `set_swing`, `set_end_rule`, `set_start_section`.
    - Graph nodes, wires & groups: `create_node` (`NodeBody`), `rename_node`, `delete_node`, `dissolve_node` (`X` — removes node and heals upstream -> downstream wires), `splice_node` (`i` — splits wire `A -> B` into `A -> New -> B`), `clone_subgraph` (`Y`/`P` — duplicates node/group and attaches wire), `set_node_mute`, `set_node_solo`, `connect_wire` (`SmartWire`), `update_wire` (`mode`, `amount`, `range`, `curve`, `ScoreEdge`), `disconnect_wire`, `wrap_group` (`GroupScope::{Visual, Poly, Kit}`), `unwrap_group`, `set_group_members`, `toggle_group_fold`, `pin_group_macro`.
    - Parameters, Macros, Leaf Contents & Live Performance: `set_param` (`(NodeId, ParamId)` normalized or parsed string value via `ValueScale`), `reset_param`, `set_note` / `delete_note` (`Notes`), `set_curve_point` (`Curve`), `set_section_delta` (`Activate`, `Suppress`, `Swap`, `Pin`), `set_sampler_region` / `set_sampler_slices` / `process_sample`, `cue_section`, `set_vamp`, `audition_node`, `live_value` / `release_live_values` / `keep_live_values`, `bind_midi` / `unbind_midi`, `toggle_audio_record`, and `configure_audio_input`.
  - **`keys`** — a zero-delimiter `cadence_app::KeySequence` (`Vec<KeyStep>`) dispatched live through `App` (see §3). Responses include `keys_sent`, `quit`, `mode`, `center_node`, and `focus_node`.
  - **`meters: true`** — returns real-time playback status, `Bus` meters (`input_peak`, `input_peak_hold`, `output_peak`, `output_peak_hold`, `hot`, `clipped`), Compressor/Limiter `effect_meters` (`node_id`, `gain_reduction_db`, `gr_hold_db`), and live `transport` telemetry.
  - **`listen`** — structured audio capture (`ListenRequest::Bars` or `ListenRequest::Live`; see §2).
  - **`screenshot`** — renders the live `WorkspaceView` to PNG offscreen (`ScreenshotRequest { out_path?, width?, height? }`) without touching the OS swapchain or requiring window-capture permissions.
- **Optimistic concurrency (`expected_revision`):** If supplied and `expected_revision != app.revision()`, the request is rejected without side effects (`ok: false`, `"Revision conflict: expected X, current Y"`).
- **Execution modes:**
  - **`--script FILE`:** Headless offline execution (`audio: None`). Successful requests remain applied if a later request fails; process exits non-zero when any request fails.
  - **`--stdio`:** Interactive engine mode (hardware CPAL or `--silent`).

### Headless Validation Report (`--check`, `src/main.rs`)

`cadence --project FILE --check` validates the `ProjectGraph`, checks sample readiness, walks `ScoreTimeline`, and prints one JSON summary object (`valid`, `ready`, `sample_issues`, `title`, `bpm`, `time_signature`, `nodes`, `wires`, `groups`, `sections`, `unrolled_bars`, `unrolled_steps`, `revision`).

---

## 2. GUI Remote Control Socket (`--ctl` & `cadence ctl`) & Stdio MCP (`cadence mcp`)

Launching the GUI with `--ctl [<SOCK>]` binds a local Unix domain control socket (`src/host/ctl.rs`) wired directly into the running `winit` event loop so external tools and AI co-producers can inspect, edit, and audition the active session interactively.

### Socket Lifecycle, Security & Path Resolution

- **Default socket & `SUN_LEN` short-path fallback (`SessionDir::ctl_socket_path` in `crates/core/src/store.rs`):** Defaults to `<session_dir>/ctl.sock`. On Unix, if the path exceeds `MAX_UNIX_SOCKET_PATH_BYTES = 96` bytes (safely below macOS's 104-byte `sun_path` limit), it hashes the session root with FNV-1a 64-bit to `<temp_dir>/cadence-ctl-<hash16>.sock` (falling back to `/tmp/cadence-ctl-<hash16>.sock`).
- **Owner-only permissions & liveness checks:** Refuses to overwrite non-socket files; probes existing sockets with `UnixStream::connect` to reject a second active server before unlinking any stale socket; binds with `0o600` mode bits.
- **Non-blocking GUI integration:** Accepts connections on `cadence-ctl-accept` and enqueues parsed requests over a bounded `CTL_QUEUE_CAPACITY = 32` `sync_channel` (`CLIENT_IO_TIMEOUT = 40 s`), invoking `set_wake` (`EventLoopProxy`) so requests execute immediately even when the window is idle or occluded. Dropping `CtlServer` stops the listener and deletes the socket plus any auto-generated `ear.wav` and `eye.png`.
- **Client discovery (`resolve_ctl_socket`):** Checks in priority order: (1) `--sock PATH`, (2) `--session-dir DIR`, (3) `CADENCE_CTL_SOCK` environment variable, (4) newest active socket under `<platform_state_dir>/sessions/*/ctl.sock`.

### `cadence ctl` CLI Subcommands (`src/main.rs`)

| Subcommand | Request Dispatched | Notes |
| --- | --- | --- |
| `cadence ctl state [--compact]` | `action: GetState` | Full or lightweight telemetry snapshot (includes `time_signature`, `active_bpm`, `active_time_signature`, and live `transport`) |
| `cadence ctl meters` | `meters: true` | Real-time channel peaks/holds/`hot`/`clipped` + Comp/Limiter GR + `transport` |
| `cadence ctl keys [--text STR] [STROKES...] [--expected-revision N] [--full]` | `keys: KeySequence` | Dispatches discrete zero-delimiter strokes/chords/literal text through the live GUI controller and returns compact UI state (`mode`, `workspace`, `focused_deck`, `keys_sent`) |
| `cadence ctl screenshot [--out PATH] [--width W] [--height H]` | `screenshot: { ... }` | Renders the live `FrameView` offscreen via `WindowGpu` (or `HeadlessGpu` when headless) to PNG (`<session_dir>/eye.png` by default); works even when the window is unfocused or occluded |
| `cadence ctl action <JSON> [--expected-revision N] [--compact]` | `action: JSON` | Runs any typed `Action` JSON object (undoable via `u`) |
| `cadence ctl listen --bars A..B [--solo ...] [--sr HZ] [--out PATH]` | `listen: { mode: "bars", ... }` | Offline deterministic render of 1-based half-open `A..B` or inclusive `A..=B` mapped through `project.bar_map()` (up to `MAX_LISTEN_BARS = 256`, default `24_000 Hz`, range `8_000..=192_000 Hz`) from current in-memory state; `--solo` accepts channel/lane/instrument names or IDs temporarily without mutating GUI flags; returns per-bar & overall peak/RMS/clip/channel/effect metrics |
| `cadence ctl listen --live SECONDS [--sr HZ] [--out PATH]` | `listen: { mode: "live", ... }` | Captures `0.25..=30.0 s` of real-time speaker output from `AudioRuntime`'s lock-free SPSC stereo tap ring (`AUDIO_TAP_CAPACITY = 262_144` frames) on a background `cadence-live-listen` thread (`LiveListenJob`, guarded by atomic `live_tap_busy` + RAII `TapBusyGuard`), resamples via `dsp::resample_stereo`, writes 16-bit WAV atomically, and returns `{ path, sample_rate, source_sample_rate, frames, duration_sec, peak_db, rms_db, clipped, full_scale_samples, dropped_frames }` |

### Stdio MCP Server (`cadence mcp [--sock PATH | --session-dir DIR]`, `src/host/mcp.rs`)

`cadence mcp` runs a zero-dependency stdio JSON-RPC 2.0 Model Context Protocol server (`initialize` negotiating `2024-11-05` / `2025-03-26` / `2025-06-18`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`, bounded to `MAX_MCP_REQUEST_BYTES = 1 MiB`), resolving the active `--ctl` socket dynamically per tool call and exposing 6 typed tools:

- **`cadence_state`** — inspect live session state and revision (`compact` defaults to `true`).
- **`cadence_meters`** — fetch real-time channel peaks/headroom/clip flags, Compressor/Limiter GR, transport, and audio health.
- **`cadence_keys`** — send zero-delimiter `KeySequence` strokes, chords, literal text runs, or sustained `press`/`repeat`/`release` events.
- **`cadence_screenshot`** — render the live GUI frame to PNG offscreen and return structured JSON metadata plus an inline base64 `image/png` content block (`include_image` defaults to `true`).
- **`cadence_action`** — execute any typed `cadence_app::Action` JSON object with optional `expected_revision` guard.
- **`cadence_listen`** — capture 16-bit stereo WAV (`mode: "bars"` or `"live"`) and return structured JSON telemetry plus an inline base64 `audio/wav` content block (`include_audio` defaults to `true`, up to `16 MiB`).

---

## 3. Zero-Delimiter Key Protocol & Headless Key-Script Replay (`--key-script`)

`cadence_app::KeySequence` (`Vec<KeyStep>` in `crates/app/src/keys.rs`, decoded by `crates/app/src/input/parse.rs`) is the single key representation shared by `--key-script`, `--ctl keys`, `HostRequest.keys`, and `cadence mcp`. Because steps are discrete JSON array items with `+`-separated chords rather than `<...>` delimited substrings, no ASCII character (`<`, `>`, `(`, `)`, `[`, `]`, `{`, `}`) is ever reserved:

- **1-character string** (`"g"`, `"<"`, `"("`, `" "`): literal `KeyCode::Char` press.
- **Multi-character string** (`"Enter"`, `"Esc"`, `"Tab"`, `"Shift+Tab"`, `"BackTab"`, `"Backspace"`, `"Space"`, `"Up"`/`"Down"`/`"Left"`/`"Right"`, `"Home"`, `"End"`, `"PageUp"`/`"PageDown"`, and `+`-separated chords such as `"Alt+1"`, `"Alt+m"`, `"Ctrl+Shift+p"`, `"Ctrl++"`): validated strictly at decode time; unknown modifiers or key names fail loudly.
- **`{"text": "..."}`**: literal run of printable characters pressed in order with zero escaping.
- **`{"key": "...", "kind": "press" | "repeat" | "release"}`**: explicit event kind sustaining held Jam notes until `release`.

`--key-script FILE` (`src/host/script.rs`, `ScriptStep`) replays deterministic hybrid keyboard and typed-action sessions directly through `cadence-app`'s controller. Lines are JSON objects (blank lines and `#` comment lines are skipped; extra metadata fields such as `wait_ms` are ignored):

```json
{"label": "Set tempo, enter Jam, and advance 2 bars", "action": {"op": "set_tempo", "bpm": 136.0}, "keys": ["g", "j", "Space"], "advance": "2 bars", "expect": {"mode": "JAM", "playing": true, "/bpm": 136.0}}
```

Each step must specify at least one of `action`, `actions`, `keys`, `advance`, or `expect`, executed in strict order:

- **`action`** *(optional)* — a single typed `cadence_app::Action` applied through `App::apply` and `apply_outcome`.
- **`actions`** *(optional)* — an ordered array of typed `cadence_app::Action` values applied sequentially.
- **`keys`** *(optional)* — a `cadence_app::KeySequence` replayed through the interactive modal router (`:` opens the Fuzzy Action Palette `Mode::Palette`).
- **`advance`** *(optional)* — duration string parsed in the song's active `time_signature` by `cadence_app::parse_duration_in` (e.g., `"2 bars"`, `"4 beats"`, `"16 steps"`) to advance the headless transport clock.
- **`expect`** *(optional)* — map of assertions checked after `action`, `actions`, `keys`, and `advance`:
  - Plain keys match controller summary fields (`title`, `nodes`, `instruments`, `lanes`, `placements`, `channels`, `sections`, `instances`, `ducks`, `bpm`, `active_bpm`, `time_signature`, `active_time_signature`, `revision`, `dirty`, `ready`, `mode`, `draft_open`, `value_entry_open`, `step`, `playing`, `active`, `pending`, `launchables`, `workspace`, `quit`).
  - Keys starting with `/` are evaluated as RFC 6901 JSON Pointers against the serialized `Project` JSON.

---

## 4. Crash-Safe Take Journal & Atomic Session Storage

### Bounded Atomic Storage (`crates/core/src/store.rs`)

- **Bounded reads (`store::read_bounded`):** Checks `metadata().len() <= max_bytes` *and* caps reads via `File::take(max_bytes + 1)` before allocating memory.
- **Atomic writes (`store::write_atomic` / `write_atomic_bytes`):** Rejects payloads over `max_bytes` before touching disk, creates a unique sibling temp file `.name.<pid>.<counter>.tmp` (`create_new(true)`), flushes + `sync_all()`, atomically `rename`s over destination, and `fsync`s the parent directory on Unix.
- **Per-project `SessionDir` (`<platform_state_dir>/sessions/<stem>-<fnv1a64>/` or `--session-dir`):**
  - `lock` (`InstanceLock`): exclusive PID lock rejecting concurrent active editors while cleaning stale locks left by dead PIDs.
  - `recovery.json` (`MAX_RECOVERY_BYTES = 16 MiB`): periodic atomic autosave restored non-destructively via `--recover` (never overwrites the user's project file on disk).
  - `takes/`: armed session take journals (explicitly armed via `tr` / `Action::SetTakeArmed`, default OFF, or opt-in via `UserConfig::auto_record_takes`), pruned to `DEFAULT_UNKEPT_TAKES = 20`.

### Crash-Safe `.take.jsonl` Format (`crates/core/src/take.rs`)

A take records the exact score of a performance (`TAKE_VERSION = 1`, `MAX_TAKE_BYTES = 32 MiB`) as newline-delimited JSON whenever take recording is armed (`Action::ToggleTakeArmed` / `Action::SetTakeArmed` / `UserConfig::auto_record_takes`; `Action::DiscardTake` discards an unsaved take; `TakeJournal::is_capped()` surfaces a `● TAKE CAPPED` warning badge if the in-memory cap is reached):

1. **Header (line 1):** `TakeHeader { take: 1, title, start_step, active: Vec<Override>, project: Box<Project>, flags?, segment? }` (validated strictly against `TAKE_VERSION = 1` and `Project::VERSION = 2`).
2. **Events & marks:** `TakeEvent { at: u64, label, change: TakeChange }` (`Launch { lane, entry: Launchable }`, `Release`, `ReleaseAll`, `Flags`, `LiveValue { target: ParamAddress, value? }`, `Edits`, `Replace`, `Segment`) interleaved with periodic transport `TakeMark { mark: u64 }` heartbeats.
3. **Seal line:** `TakeEnd { end: u64 }` followed by `sync_data()`.

**Off-thread streaming:** `open_disk_journal_sink` spawns a dedicated `cadence-take-journal` background thread so UI/audio loops never stall on disk I/O; in-memory tests substitute `MemoryJournalSink`. Unsealed files left by a hard crash remain valid up to their last flushed event or mark. Offline `--take FILE --render OUT.wav --take-tail-bars N` folds every event through the exact same `PerformanceState::apply` transition as real-time playback, producing bit-identical WAV renders.

---

## 5. External `InstrumentPreset` Schema, `PresetCatalog` & `--render-kit`

### Unified External `InstrumentPreset` (`crates/core/src/presets.rs`)

Zero instrument presets are compiled into the binary; only the 4 bare neutral engine templates (`Init Synth`, `Blank Sampler`, `Blank Kit`, `Blank Modular` via `RackTemplate::{Synth, Sampler, Kit, Modular}` and `InstrumentPreset::bare_default`) are defined in code. Every external preset `.json` (`INSTRUMENT_PRESET_VERSION = 1`, `MAX_PRESET_BYTES = 512 KiB`, `#[serde(deny_unknown_fields)]`) shares one unified `RackPatch` schema:

```json
{
  "version": 1,
  "name": "TR-808",
  "category": "Kit",
  "patch": {
    "kit_name": "TR-808",
    "zones": [
      {
        "id": 1,
        "name": "BD",
        "low_midi": 36,
        "high_midi": 36,
        "root_midi": 36,
        "modules": [ "...RackModule..." ],
        "cables": [ "...PatchCable..." ]
      }
    ],
    "panel_pins": []
  }
}
```

- `name`: `1..=80` printable non-control characters; optional `category`: `1..=48` characters (conventional categories `"Synth"`, `"Sampler"`, `"Drums"`, `"Kit"`, `"Modular"` backing the Preset Browser's 6 category filter tabs `All` / `Synth` / `Sampler` / `Drums` / `Kit` / `Modular`).
- **`PresetCatalog`:** Discovers `.json` presets across configured `UserConfig::preset_dirs`, CLI `--preset-dir`, and project-adjacent directories (`MAX_PRESET_FILES = 2_048`, `MAX_PRESET_SCAN_ITEMS = 16_384`), exposing `by_category`, `find`, `find_by_category`, `is_bare_default_token`, and `names_hint`. Missing or empty roots degrade cleanly with zero errors. `normalize_preset_key` maps common short aliases (`808`/`tr808` → `tr-808`, `909`/`tr909` → `tr-909`, `edm`/`edmkit`/`kit` → `edm-kit`, `303`/`acid`/`tb303`/`tb-303` → `acid-303`, `lead` → `pulse-lead`, `pad` → `warm-pad`, `bass`/`sub` → `sub-bass`, `hat` → `closed-hat`).

### Provenance Factory Kit Builder (`--render-kit` — `src/host/kit_render.rs`)

```sh
cadence --render-kit source-kit.json \
  --out-samples factory-samples/my-kit \
  --out-preset presets/kits/my-kit.json \
  [--out-synth-preset presets/kits/my-kit-synth.json] \
  [--out-voices-dir presets/drums/my-kit] \
  [--kit-name "My Kit"] [--sample-rate 48000]
```

For each unmuted `ChannelKind::Audio` channel of the source project:
1. Solos and renders the channel in 32-bit float (`render_schedule_f32`) with 1:1 baked-vs-synth loudness parity, rejecting silent or clipped voices.
2. Trims leading silence at `ONSET_THRESHOLD = 1e-6`, trims trailing silence at `TAIL_THRESHOLD = -72 dBFS` (`0.00025118864`) plus a `TAIL_FADE_MS = 2.0 ms` half-cosine tail fade, and writes mono WAVs automatically when `|L - R| < MONO_EPSILON = 1e-5`.
3. Writes each 16-bit PCM WAV atomically via `cadence_core::sampler::write_wav_with_metadata`, embedding both **RIFF `inst`** (7-byte MIDI unity note, fine tune, key & velocity range) and **RIFF `smpl`** (unity note, pitch fraction, and optional loop points) chunks.
4. Maps canonical drum channel names (`BD`, `SD`, `CH`/`OH` → choke group `1`, etc.) to `rack::drum_midi` (`36..=51`), anchors portable sample locators at `factory-samples/...`, builds 1-based `RackZone::sample_pad` zones (`[Sampler -> Out]`), and writes the validated `InstrumentPreset` JSON (`category: "Kit"`), plus optional live multi-zone modular synth kit (`--out-synth-preset`) and individual 1-zone voice presets (`--out-voices-dir`).

---

## 6. Clean-Room ReBirth RB-338 `.rbs` Import Contract

`crates/formats/src/rbs/` (`cadence-formats`, gated behind `feature = "rbs"`, enabled by default in the root `cadence` binary) implements a clean-room MIT binary parser and converter invoked via `--import-rbs FILE`, `--project FILE.rbs`, `Action::ImportRbs`, or `FileHub`:

- **Bounded inputs:** `MAX_RBS_BYTES = 16 MiB`, `TICKS_PER_BAR = 768`, `POS_PER_BAR = 32` (32nd-note automation resolution), `MAX_RBS_POS = 32_000` (1000 bars). `peek_rbs_header` reads title/version/BPM/mode metadata for File Hub previews without full decoding.
- **Supported binary formats:**
  - **ReBirth 1.x (`MThd`):** Standard MIDI File with a 7-bit-packed `TinY` SysEx block → creates 3 instruments & 3 lanes (`TB-303 A`, `TB-303 B`, `TR-808`; omits absent `TR-909`).
  - **ReBirth 2.0 (`CAT .... RB40`, file versions `4.0`, `4.1`, `4.2`):** IFF container → creates 4 instruments & 4 lanes (adding `TR-909` with BPM-calibrated sub-step flam `NoteEvent`s inside flat `NodeBody::Notes`).
- **Target Modular Rack & Mixer Mapping:**
  - `TB-303 A/B` → canonical 6-module Acid `RackPatch` (`Vco -> Filter(AcidLowPass) -> Vca -> Out`, `Amp Env -> Vca.Cv`, `Filter Env -> Filter.Cv`) with curated `panel_pins`, official `song.vintage` shorter filter-envelope decay scaling, mono legato glide, 2-step slide-into-rest ties, and cross-bar/cross-segment Song Mode slide lookahead.
  - `TR-808` / `TR-909` → multi-zone `Rack` kits resolved from external `PresetCatalog` with fixed `Pitch::Midi` drum notes (`drum_midi`), Global Accent (`ctrl 2`) velocity calibration, BPM-calibrated TR-909 flams (`10..=42 ms` / `step_ms`), flat multi-event `NodeBody::Notes` handling dense simultaneous drum hits without voice caps, and TR-808 primary/alt voice switch timelines (`LT/MT/HT/RS/CP` vs `LC/MC/HC/CL/MA`; missing external presets degrade gracefully with non-fatal `RbsImportSummary::notices`).
  - **Mixer & FX:** `Synths` and `Drums` Group buses; Master Level (`ctrl 0`) automation via `ParamAddress::Channel { channel: ChannelRef::Master, param: ChannelParam::Gain }`; per-channel Enable/Mute (`ctrls 5,11,17,23`) composed with channel gain; `Echo` Return using `DelayMode::Stereo` (straight 16ths / eighth-note triplets `4/3x`) fed via post-fader, pre-strip-pan `ChannelSend` + `ParamAddress::Send`; `Dist` using `DriveMode::HardClip` with synced output trim; PCF → rhythmic `Filter` referencing `presets/filter_grooves.json`; `Comp` → `Compressor` (zero auto makeup gain).
  - **Musical structure & automation:** Declarative per-device control tables (`controls.rs`), deduplicated shared `Node`s, `TransformOp::Transpose` sharing for transposed 303 motifs, full launchpad `lane.launch` slots, Global Shuffle via `TransformOp::Swing`, reusable `Section` definitions placed as `SectionInstance`s with relative `Item::Play`/`Item::Silence`, event-driven sub-bar Song Mode placements preserving bar-locked/odd-length phase, and jump-vs-sweep compressed `Values` automation curves targeting `ParamAddress::{Module, Cable, Channel, Send, Effect}` cleanly while leaving `project.macros` empty so direct edits respond immediately.
