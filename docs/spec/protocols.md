# Automation Protocols, Remote `--ctl` Socket, MCP, Takes, Presets & ReBirth `.rbs` Import

This specification defines Cadence's external interfaces and on-disk contracts: the `Project` (`VERSION = 2`) document & `--check` report contract, the unified JSONL host protocol (`--script`, `--stdio`, `--ctl`), the GUI Unix remote-control socket and stdio MCP server (`cadence mcp`), zero-delimiter key-script replay, crash-safe performance takes, external presets and `--render-kit`, and the clean-room ReBirth RB-338 `.rbs` importer.

> **Related specifications:** [Arrangement Space](arrangement-space.md) · [Material & Timing](material-and-timing.md) · [DSP & Audio Engine](dsp-and-audio-engine.md) · [Decks & Interaction](decks-and-interaction.md) · [CLI & Scripting Guide](../guide/08-cli-scripting-and-live-ctl.md)

---

## 1. Document Schema (`VERSION = 2`), Unified JSONL Host Protocol & `--check`

### Project Schema (`Project::VERSION = 2`)

Saved projects use strict deserialization (`#[serde(deny_unknown_fields)]`) at schema **`Project::VERSION = 2`**:

- **Required top-level fields:** `version: 2`, `title`, `bpm`, **`time_signature`** (`{ "numerator", "denominator" }`), `root_midi`, `scale`, `bars`, `nodes`, `instruments`, `lanes`, `sections`, `instances`, `mixer`, `ducks`, `modulations`, `end` (plus optional `harmony`, `feel`, `macros`, `timing`, and sibling `flags: LiveFlags`).
- **Unified parameter & filter envelope references:** All `Modulation`s, `MacroBinding`s, `Section.values` / `SectionInstance.values`, `Action::SetParam`, and `Action::LiveValue` address the single orthogonal **`ParamAddress`** enum (`rack`, `zone`, `module`, `cable`, `channel`, `send`, `effect`, `macro`, `node`, `lane`, `song`, `section`). Rhythmic filter envelopes bind project nodes via **`FilterPatch.env_node_id: Option<u64>`** (falling back to external groove slot `env_pattern: u8` when omitted).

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
    - Session & transactions: `get_state`, `edit`, `transaction` (atomic up to `16_384` `Edit`s), `undo`, `redo`, `new`, `save`, `save_bundle`, `load`, `export` (plus `import_rbs` under `--features rbs`).
    - Song metadata & conductor: `set_title`, `set_tempo`, `set_time_signature`, `set_bars`, `set_key`, `set_song_harmony`, `set_song_feel`, `set_timing`, `set_end_rule`.
    - Nodes & chains: `create_node` (`NodeBody::{notes, rhythm, values, seeded_values, euclidean, apply, variation}`), `rename_node`, `delete_node`, `resize_node`, `set_node_bypass`, `set_note` (sparse `NoteEvent` objects carrying `step`, fractional `offset`, `"degree"`+optional `"accidental"` or fixed `"midi"`, `velocity`, `gate`, `condition`, `probability`, `retrigger`, `chord`), `set_rhythm`, `set_value`, `set_value_mode`, `vary_node`, `detach_node`, `set_variation_step`, `fork_node`, `freeze_node`, `extract_rhythm`, `extract_contour`, `wrap`, `unwrap`, and `reorder_chain` over `ChainSite::{placement, node, launch}`.
    - Instruments, lanes, placements & sections: `create_instrument` (`SoundChoice::{template, preset, sampler, folder}`), `create_lane`, `update_lane`, `placed_lane` (`PlacedSound::{instrument, ...}`), `place_node`, `update_placement`, `set_exception`, `silence_lane`, `create_section`, `place_section`, `unplace_section`, `move_section_instance`, `rename_section`, `resize_section`, `set_section_key`/`harmony`/`tempo`/`time_signature`/`feel`/`value`, `set_instance_conductor`/`value`, `capture_section`, `detach_section`, `own_section_block`, `revert_section_block`, `open_local_scope`, `delete_*`.
    - Parameters, Racks, Mixer, Modulation & Macros: `set_param` (`ParamAddress`), `set_rack`, `rack_add_module`/`remove_module`/`rename_module`/`connect_cable`/`disconnect_cable`/`pin_control`/`unpin_control`, `load_preset`/`save_preset`/`reload_presets`, `create_channel`/`rename_channel`/`delete_channel`/`add_effect`/`delete_effect`/`move_effect`/`set_effect_bypass`/`rename_effect`/`route_instrument`/`set_channel_output`/`set_channel_send`, `set_filter_env_source` (sets `FilterPatch.env_node_id`), `add_modulation`/`delete_modulation`, `add_duck`/`update_duck`/`delete_duck`, `set_macro`/`rename_macro`/`bind_macro`/`unbind_macro`/`clear_macro`, `live_value` (`{"target": ParamAddress, "value": 0.0..=1.0}` rides a driven or authored parameter without editing the song; omit `value` to release), `release_live_values`, `keep_live_value`, and `keep_all_live_values` (active overrides appear under `live.live_values`).
    - Zones, Samples, Live Performance, Recording & MIDI: `zone_*`, `set_sampler_region`/`set_sampler_slices`/`slice_to_rack_kit`/`write_sample_riff_metadata`/`process_sample` (`SampleEditOp::{trim, normalize, reverse, fade_in, fade_out}`), `add_launchable`/`drop_launchable`/`launch`/`release`/`release_all`/`toggle_lane`/`keep_override`/`jump_section`/`stage`/`finish_staging`/`advance`, `bounce` (`BounceTarget::{new_sampler, rack_zone}`), `toggle_audio_record`/`start_audio_record`/`stop_audio_record`/`cancel_audio_record`/`cycle_input_monitor`, `set_midi_profile`/`set_midi_pad_mode`/`set_midi_pickup`, and `configure_audio_input`.
  - **`keys`** — a zero-delimiter `cadence_app::KeySequence` (`Vec<KeyStep>`) dispatched live through `App` and `apply_outcome_with_hooks` (see §3). Responses include `keys_sent`, `quit`, `mode`, `workspace`, and `focused_deck`.
  - **`meters: true`** — returns real-time playback status, channel meters (`input_peak`, `input_peak_hold`, `output_peak`, `output_peak_hold`, `hot`, `clipped`), Compressor/Limiter `effect_meters` (`device_id`, `gain_reduction_db`, `gr_hold_db`), and live `transport` telemetry.
  - **`listen`** — structured audio capture (`ListenRequest::Bars` or `ListenRequest::Live`; see §2).
  - **`screenshot`** — renders the live `FrameView` to PNG offscreen (`ScreenshotRequest { out_path?, width?, height? }`) without touching the OS swapchain or requiring window-capture permissions; returns `{ screenshot: { path, width, height, scale, mode, workspace, focused_deck, status } }`.
- **Optimistic concurrency (`expected_revision`):** If supplied and `expected_revision != app.revision()`, the request is rejected without side effects (`ok: false`, `"Revision conflict: expected X, current Y"`). Entity IDs (`Id = u64`) are monotonically allocated and never recycled across undo/redo.
- **Full vs. compact responses (`crates/app/src/apply/session.rs`, `src/host/protocol.rs`):**
  - `compact: false` (default): returns `{ id, ok, revision, message, status, dirty, bpm, time_signature, active_bpm, active_time_signature, project, flags, selection, inspection, ready, sample_issues, required_sample_issues, audition, follow, live, transport?, export? }`.
  - `compact: true`: omits `project`/`flags`/`selection` for fast polling, returning `{ id, ok, revision, playing, step, bpm, time_signature, active_bpm, active_time_signature, status, message, dirty, ready, channel_meters, effect_meters, inspection?, transport?, export? }`.
  - When connected to a live `AudioRuntime`, `transport` exposes `{ channel_meters, effect_meters, health, audio_input, playing, absolute_step, pending, next_step, active_bpm, active_time_signature }`.
- **Execution modes:**
  - **`--script FILE`:** Headless offline execution (`audio: None`). Successful requests remain applied if a later request fails; process exits non-zero when any request fails.
  - **`--stdio`:** Interactive engine mode (hardware CPAL or `--silent`). A reader thread decouples stdin reads so the host ticks `observe_transport` every `IDLE_TICK = 16 ms` while idle, landing boundary changes and sliding the rolling ring without waiting for input.

### Headless Validation Report (`--check`, `src/main.rs`)

`cadence --project FILE --check` validates the `Project` (`VERSION = 2`), checks sample readiness, emits any control warnings to `stderr`, and prints one JSON object to `stdout`:

```json
{
  "valid": true,
  "ready": true,
  "sample_issues": [],
  "control_warnings": [],
  "title": "Shared Ground",
  "bpm": 122.0,
  "time_signature": "4/4",
  "nodes": 19,
  "instruments": 5,
  "lanes": 7,
  "sections": 2,
  "instances": 4,
  "bars": 32,
  "arrangement_steps": 512,
  "revision": 0
}
```

- `time_signature`: song default meter label (e.g. `"4/4"`, `"7/8"`, `"6/8"`).
- `arrangement_steps`: exact step count computed through `Project::bar_map()` across all uniform or mixed-meter sections.
- `control_warnings`: array of structured `ControlWarning` objects (`crates/core/src/material/compile.rs`) for non-bypassed `TransformOp::Control` stages: `{ lane_id, lane_name, node_id?, node_name?, instrument_id, instrument_name, target?, kind, message }` with flattened `ControlWarningKind` (`duplicate_target { resolved }`, `exceeds_max_links { limit }`, `unresolved`, or `ambiguous { matches }`).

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
