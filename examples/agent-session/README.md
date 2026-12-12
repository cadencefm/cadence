# Structured Authoring & Remote Control Session

Run the scripts in order from the repository root. The first starts with an empty song. The second opens the saved song and uses the rack IDs assigned during creation.

## Batch `--script` Execution

```sh
cargo run --release --locked -- --empty --sample-roots-only --preset-dir presets --script examples/agent-session/session.jsonl --output /tmp/session.json
cargo run --release --locked -- --project /tmp/session.json --sample-roots-only --script examples/agent-session/mixer.jsonl --output /tmp/mixed-session.json --check
```

[session.jsonl](session.jsonl) creates a five-note lead, a separate harmonic degree curve (`Harmony`), and a `Follow` transform (`Moving`). The placement plays the transform’s output. The `expected_revision` guards reject edits based on stale state. [mixer.jsonl](mixer.jsonl) adds a `Room` return, inserts Reverb and sends 20% of the lead to it.

## Remote `--ctl` Control Socket

Start Cadence with `--ctl` to drive the live editor from scripts or an agent. Authored edits share the editor’s undo history. Press `Cmd+Z` on macOS or `Ctrl+Z` on other platforms to undo.

```sh
# Open the mixed song in the first terminal.
target/release/cadence --project /tmp/mixed-session.json --sample-roots-only --ctl /tmp/cadence-session.sock
```

In a second terminal, inspect the song, start playback and render bars 1–4. The range ends just before bar 5.

```sh
target/release/cadence ctl --sock /tmp/cadence-session.sock state --compact
target/release/cadence ctl --sock /tmp/cadence-session.sock action '{"op":"set_tempo","bpm":128.0}' --compact
target/release/cadence ctl --sock /tmp/cadence-session.sock action '{"op":"play","playing":true}' --compact
target/release/cadence ctl --sock /tmp/cadence-session.sock meters
target/release/cadence ctl --sock /tmp/cadence-session.sock listen --bars 1..5 --out /tmp/preview.wav
target/release/cadence ctl --sock /tmp/cadence-session.sock action '{"op":"stop"}' --compact
```

For a keyboard-driven construction recording, see [Signal Garden](../material-lab/README.md). For full CLI, JSONL, and `--ctl` protocol details, read [CLI, Scripting & Remote Control](../../docs/guide/08-cli-scripting-and-live-ctl.md) and the [Protocols Specification](../../docs/spec/protocols.md).
