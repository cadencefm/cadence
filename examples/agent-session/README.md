# Structured Authoring & Remote Control Session

These JSONL files exercise the same typed `Action` model used by interactive keyboard editing. They start from an empty project, so the assigned stable IDs are completely reproducible.

## Batch `--script` Execution

```sh
cargo run --release --locked -- --empty --script examples/agent-session/session.jsonl --output /tmp/session.json
cargo run --release --locked -- --project /tmp/session.json --script examples/agent-session/mixer.jsonl --output /tmp/mixed-session.json --check
```

`session.jsonl` creates a playable lead lane, a separate harmonic degree curve (`Harmony`), and a retained `Follow` transform (`Moving`), then points the placement at it. Optimistic `expected_revision` guards make stale assumptions fail visibly. `mixer.jsonl` adds an independent `Return`, inserts a native `Reverb`, and wires a `Send` from the Lead `Audio` channel. Responses include the authored state; running interactively with `--stdio` adds real-time transport and meter observations.

## Remote `--ctl` Control Socket

To drive a running Cadence GUI session from scripts or an AI/agent co-producer (with every change mirrored immediately on the `u` undo stack and audible in real time), start Cadence with `--ctl` and use `cadence ctl`:

```sh
# Launch GUI session with Unix control socket enabled
cadence --empty --ctl

# Inspect compact state, run typed actions or modal keys, and listen to stereo audio
cadence ctl state --compact
cadence ctl action '{"op":"set_tempo","bpm":128.0}' --compact
cadence ctl action '{"op":"play","playing":true}' --compact
cadence ctl meters
cadence ctl listen --bars 1..5 --out /tmp/preview.wav
```

For a keyboard-driven construction recording, see [Signal Garden](../material-lab/README.md). For full CLI, JSONL, and `--ctl` protocol details, read [CLI, Scripting & Remote Control](../../docs/guide/08-cli-scripting-and-live-ctl.md) and the [Protocols Specification](../../docs/spec/protocols.md).
