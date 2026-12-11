# 8 · CLI and remote control

[Performance and takes](07-performing-and-takes.md) · [Guide home](README.md)

Run these examples from a source checkout. Build once with `cargo build --release` and use `target/release/cadence` in place of `cadence` if it is not on your path. Use a fresh output directory for generated files. `cadence --help` lists available flags for your build.

## Check a project

```sh
cadence --project examples/demo/project.json --sample-roots-only --check
```

The JSON report includes the song title, tempo, meter, bars, object counts, revision and sample readiness. Check **valid** and **ready** separately. A valid song can still reference unavailable samples. Inspect `sample_issues` for broken paths and `control_warnings` for unresolved or ambiguous per-note control names.

Useful options when starting a session include the following.

| Option | Effect |
|---|---|
| `--empty` | Start a blank project |
| `--write-demo demo.json` | Export the built-in demo |
| `--silent` | Run the editor without an audio output device |
| `--audio-device NAME` and `--buffer-size FRAMES` | Override the output device and buffer size for this session |
| `--sample-dir DIR` and `--preset-dir DIR` | Add search roots. Repeat for multiple directories. |
| `--sample-roots-only` | Limit browsing to explicitly supplied sample roots. Project-relative samples still resolve. |
| `--list-midi` | List ports and exit. Use `--midi-in` or `--midi-out` when connecting devices at launch. |
| `--session-dir DIR` | Choose a session directory for locks, recovery data, takes and the default control socket |
| `--recover` | Restore the session recovery snapshot. Inspect the result and save it to the desired location. |

## Render audio

These commands run without opening the editor. The first renders a stereo WAV plus a report. The second exports a master and stems over the first sixteen bars.

```sh
cadence --project examples/demo/project.json \
  --render afterglow.wav --render-report afterglow-report.json --sample-rate 48000

cadence --project examples/iron-circuit/project.json \
  --stems iron-stems --bars 16 --sample-rate 48000
```

Inspect the report for overloads and the end of the render for effect tails. For a recorded performance, use `--take` with `--render` and the project that produced the take. [Performance and takes](07-performing-and-takes.md#capture-a-take) includes a complete example. Take rendering and stem export are separate operations.

## Import a song or build a kit

Choose **File Hub → Import** or use `--import` for a supported external song. With ReBirth support enabled, use the following command to write a Cadence project to a new path.

```sh
cadence --import classic-acid.rbs --output classic-acid.cadence.json
```

Check the imported song, especially instrument choices, pattern switches and levels, before continuing. Use `--project` to reopen the saved JSON.

For a synthesized drum source project, the kit builder exports samples and a matching kit preset. The optional synth preset keeps the synthesis patches playable. The individual presets can also be loaded one voice at a time.

```sh
mkdir -p built-kit
cadence --render-kit factory-sources/tr-808/project.json \
  --out-samples built-kit/audio --out-preset built-kit/kit.json \
  --out-synth-preset built-kit/synth.json --out-voices-dir built-kit/voices
```

## Script a headless session

Use **JSON Lines**, one complete JSON object per line. A `--script` file contains requests. An optional `id` identifies a response. Set `compact` to request a summary. A request carries one operation, such as an `action` or a `keys` sequence.

Save these two lines as `tempo.jsonl`.

```json
{"id":"tempo","compact":true,"action":{"op":"set_tempo","bpm":132.0}}
{"id":"after","compact":true,"action":{"op":"get_state"}}
```

```sh
cadence --empty --script tempo.jsonl --check --output tempo.json
cadence --empty --sample-roots-only --script examples/material-lab/build.jsonl \
  --check --output signal-garden.json
```

The second example builds **Signal Garden** from its musical operations. Read the script to see how later actions refer to objects created earlier. Use `cadence --empty --stdio` for an ongoing headless session that reads requests from standard input.

### Exercise the editor’s commands

A `--key-script` file contains steps with optional actions, keys, clock advances and expectations. Use one array element per stroke. Use `{"text":"Lift"}` for literal text inside an entry field. A step can test a UI state such as `mode` or a project value by JSON Pointer.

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

To test an interaction during playback, include a transport action and an advance such as `"advance":"4 bars"`. Use explicit actions for edits that should always address the same object. Keystrokes depend on focus, the active overlay and where the pointer is resting.

## Connect to the running editor

Start one editor with a Unix control socket. In this example both terminals use the same explicit path. Choose a different path for each simultaneous editor.

```sh
cadence --project examples/demo/project.json --ctl /tmp/cadence.sock
```

In another terminal, inspect the session before making changes.

```sh
cadence ctl --sock /tmp/cadence.sock state --compact
cadence ctl --sock /tmp/cadence.sock meters
cadence ctl --sock /tmp/cadence.sock screenshot --out studio.png
```

Check the reported title, active mode and revision. Omit `--compact` from `state` to inspect the full project and find actual object IDs. The example below assumes a revision of `4`. Substitute the revision you read. If it changes before the command arrives, inspect the newer state before deciding whether to retry.

```sh
cadence ctl --sock /tmp/cadence.sock action \
  '{"op":"set_tempo","bpm":132.0}' --expected-revision 4 --compact
```

Use `keys` for a keyboard sequence. Use `pointer` for a gesture at logical window coordinates. Choose coordinates from the current frame. The example moves the pointer, opens Help and then closes it from a Studio workspace.

```sh
cadence ctl --sock /tmp/cadence.sock pointer move 240 180
cadence ctl --sock /tmp/cadence.sock keys '?'
cadence ctl --sock /tmp/cadence.sock keys Esc
```

`pointer` also supports `click`, `double_click`, `right_click`, `drag`, `wheel` and `pinch`. A drag needs `--to-x` and `--to-y`. Wheel uses `--dx` and `--dy`. Pinch uses `--delta`. Run `cadence ctl pointer --help` for modifiers and button choices.

### Listen to a change

```sh
cadence ctl --sock /tmp/cadence.sock listen --bars 17..21 --out passage.wav
cadence ctl --sock /tmp/cadence.sock listen --live 4 --out playback.wav
```

The first command renders bars 17 through 20 from the current project. Use `17..=21` to include bar 21. Add `--solo` with lane or rack names for an isolated render without changing the editor’s solo state. The second captures four seconds of live output. Start playback first. Compare meters and the same passage before and after a mix change.

## Use an MCP client

Configure the client to run `cadence mcp --sock /tmp/cadence.sock` over standard input and output. This bridge connects to an editor already running with `--ctl`. When a client has a configured bridge for that socket, select it directly. With multiple sessions, check each bridge’s socket and song title before sending actions.

| Tool | Purpose |
|---|---|
| `cadence_state` | Inspect the document, active workspace and revision |
| `cadence_meters` | Check transport, levels, gain reduction and engine health |
| `cadence_keys` | Send strokes, text and key events |
| `cadence_pointer` | Move, click, drag, scroll or pinch |
| `cadence_screenshot` | Capture the editor frame |
| `cadence_action` | Apply a typed operation with an optional revision check |
| `cadence_listen` | Render a passage or capture live output |

For request fields, file formats and limits, see [Protocols and persistence](../spec/protocols.md).
