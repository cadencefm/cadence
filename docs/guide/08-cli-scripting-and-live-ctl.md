# 8 · CLI and remote control

[Performance and takes](07-performing-and-takes.md) · [Guide home](./)

Run these examples from the repository root with the Git LFS assets downloaded. Build once and put the release binaries first on the current terminal’s search path. Use a fresh output directory for generated files.

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
cadence --version
cadence --help
```

Cadence 0.3.6 reads native project schema 3. The same identifier applies to a bundle’s `project.json`, a recovery snapshot and projects embedded in a take. The take envelope has its own version, 1. If a file reports an unsupported version, keep the original and open it with the matching build. Editing the version number alone cannot change the document’s structure.

## Check a project

```sh
cadence --project examples/afterglow/project.json --sample-roots-only --check
```

The JSON report includes the song title, tempo, meter, bars, object counts, revision and sample readiness. Check **valid** and **ready** separately. A valid project with missing required samples prints its report and exits with an error. An invalid document can fail before producing a report. Inspect `sample_issues` for broken paths and `control_warnings` for unresolved or ambiguous per-note control names.

Useful options when starting a session include the following.

| Option | Effect |
|---|---|
| `--empty` | Start a blank project |
| `--silent` | Run the synth and transport without opening an audio device |
| `--audio-device NAME` and `--buffer-size FRAMES` | Request an output device by name substring and a buffer size of 32–8,192 frames for this session |
| `--sample-dir DIR` and `--preset-dir DIR` | Add search roots. Repeat for multiple directories. |
| `--sample-roots-only` | Limit browsing to explicitly supplied sample roots. Project-relative samples still resolve. |
| `--list-midi` | List ports and exit. Use `--midi-in NAME` and `--midi-out NAME` to select ports by name at launch. See [MIDI setup](06-devices-audio-and-midi.md#connect-a-midi-controller). |
| `--session-dir DIR` | Choose a session directory for locks, recovery data, takes and the default control socket. Without it, the song you start with has its own folder in `~/Library/Application Support/cadence/sessions` on a Mac or `~/.local/state/cadence/sessions` on Linux. If `XDG_STATE_HOME` is set, look in its `cadence/sessions` folder. Recordings are in `takes`, including those of songs you open later in the same window. |
| `--recover` | Bring back the unsaved work from the last interrupted session. Listen, then choose what to keep. **Save** replaces the saved song and **Save As** keeps both. Undo takes the recovered edits out again, though recovered mutes and solos stay. The work then waits for the next `--recover`, even if you save or quit without it. To let it go, choose **Discard & Quit** in the editor while it is in the song. If earlier interrupted sessions also left unsaved work, the status counts the snapshots that remain. Launch with `--recover` again to bring back the next one. Keep that one with **Save As**, because **Save** replaces the version you have saved since then. A snapshot this version of Cadence cannot read is named and left in place. |

## Render audio

These commands run without opening the editor. The first renders a stereo WAV plus a report. The second exports a master and stems over the first sixteen bars.

```sh
cadence --sample-roots-only --project examples/afterglow/project.json \
  --render afterglow.wav --render-report afterglow-report.json --sample-rate 48000

cadence --sample-roots-only --project examples/iron-circuit/project.json \
  --stems iron-stems --bars 16 --sample-rate 48000
```

Files are 24-bit. Use `--bit-depth 16` or `--bit-depth 32` for 16-bit or 32-bit float, and `--no-dither` to leave the faint smoothing noise out of a 16-bit file. In the report, `mix` holds the true peaks and `output` holds what the file kept. If a `mix` peak is above `1.0`, a 16-bit or 24-bit file clipped it.

Inspect the report for overloads and listen for effect tails at the end of the render. For a recorded performance, use `--take` with `--render` and the matching project to locate its assets. The take’s recorded timeline determines the length. `--take-tail-bars` adds two bars by default. [Performance and takes](07-performing-and-takes.md#capture-a-take) includes a complete example. Take rendering and stem export are separate operations.

## Import a song or build a kit

Choose **File Hub → Import** or use `--import` for a supported external song. With ReBirth support enabled, use the following command to write a Cadence project to a new path.

```sh
cadence --sample-roots-only --import classic-acid.rbs --output classic-acid.cadence.json
```

Check the imported song, especially instrument choices, pattern switches and levels, before continuing. Use `--project` to reopen the saved JSON.

Follow [Make your own 909 kit](03-instruments-and-assets.md#make-your-own-909-kit) to use the factory recipe, including its final kit trim. To choose your own output names and hear the source levels directly, use `--render-kit`. The optional synth preset keeps the synthesis patches playable. The individual presets can also be loaded one voice at a time.

```sh
mkdir -p built-kit
cadence --sample-roots-only --render-kit factory-sources/tr-808/project.json \
  --out-samples built-kit/audio --out-preset built-kit/kit.json \
  --out-synth-preset built-kit/synth.json --out-voices-dir built-kit/voices
```

Give each drum a single dry voice and one trigger. Keep the sound design inside the zone. A separate channel insert or shared return cannot follow the patch into a synth pad. The sampled and synthesized kits share a note map. Keep the WAVs with the sampler preset when moving your files.

## Script a headless session

Use **JSON Lines**, one complete JSON object per line. Each `--script` request carries one operation, such as an `action` or a `keys` sequence. An optional `id` identifies a response. Set `compact` to request a summary. Set `expected_revision` to reject an edit if the authored project has changed.

Save these two lines as `tempo.jsonl`.

```json
{"id":"tempo","compact":true,"action":{"op":"set_tempo","bpm":132.0}}
{"id":"after","compact":true,"action":{"op":"get_state"}}
```

```sh
cadence --empty --sample-roots-only --script tempo.jsonl --check --output tempo.json
cadence --empty --sample-roots-only --preset-dir presets \
  --script examples/material-lab/build.jsonl \
  --check --output signal-garden.json
```

The first example prints two responses followed by the check report. The second builds **Signal Garden** from musical operations. Inspect `examples/material-lab/build.jsonl` to see how later actions refer to objects created earlier.

Check each response’s `ok` and the process exit status. A failed request does not roll back earlier successes. Later requests can still run. If any request fails, the batch exits with an error before the final `--check` and `--output` steps. A script is limited to 16 MiB and each request to 64 KiB.

A script never replaces another file by accident. `save`, `save_bundle`, `save_preset`, `save_take` and `export` stop with an error if the name is taken. Add `"replace": true` to the action when you mean to write over it, such as in a script you run again and again. The files you name with `--output`, `--render`, `--render-report`, `--stems` and the `--render-kit` options are always written, and so is the file you give `listen` or `screenshot`. If a `--script` or `--key-script` run ends on a question, it fails, so you know the save didn’t happen.

For a continuing JSON Lines session, use `cadence --empty --sample-roots-only --stdio`. This starts its own engine without a window. Add `--silent` to avoid opening a device. To control an existing window, use [the control socket](#connect-to-the-running-editor).

For a new rack, `"sound": {"preset": "reese"}` selects an exact catalog ID. Use `"sound": {"template": "synth"}` for a neutral template. A missing preset ID fails the command, even if a template has that name.

### Exercise the editor’s commands

A `--key-script` file contains JSON Lines steps, up to 4 MiB in total. Within one step, Cadence runs `action`, then `actions` in order, then `keys`, `advance` and `expect`. Use one array element per stroke. Use `{"text":"Lift"}` for literal text inside an entry field. Expectations compare exact JSON values. A plain key such as `mode` reads the controller summary. A JSON Pointer such as `/bpm` reads the project itself.

Save this as `tour.keys.jsonl`.

```json
{"keys":["Ctrl+i"],"expect":{"mode":"SONG PROPS"}}
{"keys":["Esc","Ctrl+j"],"expect":{"mode":"JAM"}}
{"keys":["Esc"],"expect":{"mode":"STUDIO"}}
{"action":{"op":"set_tempo","bpm":132.0},"expect":{"/bpm":132.0}}
```

```sh
cadence --empty --sample-roots-only --key-script tour.keys.jsonl --check
```

To test an interaction during playback, include a transport action and an advance such as `"advance":"4 bars"`. Use explicit actions for edits that should always address the same object. Keystrokes depend on focus, the active overlay and pointer position. Try this checked-in session to follow a pinned rack and restore a split layout.

```sh
cadence --sample-roots-only --project examples/material-lab/project.json \
  --key-script examples/material-lab/deck.keys.jsonl --check
```

## Connect to the running editor

In a terminal at the repository root, start Afterglow with an isolated session. Choose a fresh directory for each simultaneous editor. The session directory holds locks, recovery and takes. Preferences have their own path, so set both when testing another build.

```sh
session="$PWD/tmp/guide-session"
mkdir -p "$session"
CADENCE_CONFIG_PATH="$session/config.json" target/release/cadence \
  --project examples/afterglow/project.json --sample-roots-only \
  --session-dir "$session" --ctl
```

In a second terminal at the same repository root, connect to that session. Inspect the full response’s `project.title`, `selection`, `mode` and `revision`. The compact response omits the project, including its title.

```sh
export PATH="$PWD/target/release:$PATH"
session="$PWD/tmp/guide-session"
cadence ctl --session-dir "$session" state
cadence ctl --session-dir "$session" state --compact
cadence ctl --session-dir "$session" meters
cadence ctl --session-dir "$session" screenshot --out "$session/studio.png"
```

With `--ctl` alone, the listener normally lives at `<session-dir>/ctl.sock`. The editor may shorten a long socket path. Passing the same `--session-dir` after `ctl` or `mcp` resolves it consistently. If you specify an explicit socket instead, pair `--ctl /tmp/cadence-demo.sock` in the editor with `--sock /tmp/cadence-demo.sock` in the client. The editor prints the actual path at startup.

A client with neither option checks `CADENCE_CTL_SOCK`, then searches the default session directory for a reachable socket. Use an explicit address with multiple editors. After switching builds, verify the path and the song again.

### Edit with a revision check

Use object IDs from the full response. This example assumes a newly opened project at revision 0. Substitute the revision you read. A mismatch rejects the request. Inspect the newer state before retrying. The revision guards the authored document. Moving focus or opening a menu can change the meaning of a key without changing the revision.

```sh
cadence ctl --session-dir "$session" action \
  '{"op":"set_tempo","bpm":132.0}' --expected-revision 0 --compact
```

Use `keys` for a keyboard sequence and `pointer` for a gesture at logical window coordinates. Choose coordinates from the current frame. These commands move the pointer, open Help and close it from Studio.

```sh
cadence ctl --session-dir "$session" pointer move 240 180
cadence ctl --session-dir "$session" keys '?'
cadence ctl --session-dir "$session" keys Esc
```

`pointer` also supports `click`, `double_click`, `right_click`, `drag`, `wheel` and `pinch`. A drag needs `--to-x` and `--to-y`. Wheel uses `--dx` and `--dy`. Pinch uses `--delta`. Both `keys` and `pointer` accept `--expected-revision` and return a compact response unless you add `--full`. Run `cadence ctl pointer --help` for modifiers and buttons.

### Listen to a change

```sh
cadence ctl --session-dir "$session" listen --bars 17..21 --out "$session/passage.wav"
cadence ctl --session-dir "$session" action '{"op":"play","playing":true}' --compact
cadence ctl --session-dir "$session" listen --live 4 --sr 48000 --out "$session/playback.wav"
cadence ctl --session-dir "$session" action '{"op":"stop"}' --compact
```

The first command renders bars 17 through 20 from the current project without moving the playhead. Use `17..=21` to include bar 21. The live example captures four seconds of actual output from the current transport position. Listen writes a 16-bit stereo WAV at 24 kHz unless you set `--sr`.

To hear one part on a shared drum kit, add `--solo lane:2` to the bar render. For the whole kit, use its rack ID, for example `--solo rack:3`. Find your IDs in `project.lanes` and `project.racks` from `ctl state`. Bare IDs and case-insensitive names work when they identify exactly one lane or rack. An ambiguous selection lists specific choices and leaves the previous WAV intact. Check `listen.resolved_solo` to confirm what played.

Repeat `--solo` to hear several lanes together. If you combine lane and rack solos, both filters apply. The render temporarily unmutes selected targets and preserves other mutes. The editor’s flags stay unchanged. Live capture always follows the actual speaker mix.

Read `listen.peak_db` and `listen.rms_db` for the float signal before conversion. In a bar render, check `listen.bars` for the loudest passage. A peak of +2.9 dBFS with `listen.wav.peak_db` at 0 dBFS means the signal exceeded the file’s range. A `hot` internal rack can still reach Master at a safe level. Check `clipped` and `non_finite` for faults, then `listen.wav.full_scale_samples` for how often the file reached full scale. For live capture, `listen.source` measures the original tap before resampling.

For the first bar of Afterglow’s Drop, the editor’s cue prompt takes `25`. The wire action uses `{"op":"cue_bar","bar":24}`. Listen uses `--bars 25..26`. A Bounce range includes both ends, so set both bar fields to 25.

## Use an MCP client

Configure the client with the absolute path of the matching `target/release/cadence` executable and arguments `mcp --session-dir /absolute/path/to/tmp/guide-session`. Use `mcp --sock PATH` for an explicit listener. This stdio bridge needs a running editor with `--ctl`. If a bridge is already configured for the right session, select it directly.

At initialization, `serverInfo.version` reports the bridge’s package version. The negotiated `protocolVersion` is independent. This build recognizes `2024-11-05`, `2025-03-26` and `2025-06-18`, defaulting to `2025-03-26`. A successful handshake confirms the bridge started. Check the editor connection with `cadence_state` and `{"compact":false}` before editing.

| Tool | Purpose |
|---|---|
| `cadence_state` | Poll compact status or request the complete project and selection |
| `cadence_meters` | Check transport, levels, gain reduction and engine health |
| `cadence_keys` | Send strokes, text and key events |
| `cadence_pointer` | Move, click, drag, scroll or pinch |
| `cadence_screenshot` | Capture the editor frame |
| `cadence_action` | Apply a typed operation with an optional revision check |
| `cadence_listen` | Render a passage or capture live output |

Send `{"mode":"bars","start_bar":17,"end_bar":21}` to `cadence_listen` for the same four-bar passage. Set `include_audio` or `include_image` to `false` when a file path and metadata suffice. Inline media is limited to 16 MiB. For request fields, file formats and limits, see [Protocols and persistence](../spec/protocols.md).
