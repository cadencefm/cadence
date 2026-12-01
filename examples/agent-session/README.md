# Structured Authoring & Remote Control Session

These JSONL scripts exercise the exact typed `cadence_app::Action` protocol used by interactive editing, `--script`, `--stdio`, `--ctl`, and `cadence mcp`. Starting from an empty `Project` (`VERSION = 1`), assigned `NodeId`, `WireId`, and `GroupId` handles are 100% deterministic, and `expected_revision` optimistic concurrency guards reject stale assumptions immediately.

## Batch `--script` Execution

```sh
cargo run --release -- --empty --script examples/agent-session/session.jsonl --output /tmp/session.json
cargo run --release -- --project /tmp/session.json --script examples/agent-session/mixer.jsonl --output /tmp/mixed-session.json --check
```

1. **`session.jsonl`** sets 128 BPM, creates a 4-node modular voice (`Lead VCO` → `Lead Filter` → `Lead VCA` ← `Lead Env`), wraps it in a `GroupScope::Poly` group (`Pulse Lead`) routed to `Master`, builds a 5-step polymetric `Motif`, a 64-step `Harmony` (`CurveDomain::Degrees`), and a `TransformOp::Follow` node (`Moving`), connects `Moving` to `Lead VCO` (`PitchCv`) + `Lead Env` (`TrigIn`) and activates it from the entry `Section`, then queries `get_state` (`compact: true`).
2. **`mixer.jsonl`** creates an auxiliary `Return` `Bus` (`Room`) with a `Reverb` insert (`Room` → `Room Reverb` → `Master`), wires a parallel send (`WirePayload::Signal { amount: 0.28 }`) from `Lead VCA` to `Room`, and queries `get_state`.

## Remote `--ctl` Control Socket & `cadence mcp`

To drive a live Cadence GUI session from scripts or an AI co-producer (with every mutation undoable via **`u`** and audible immediately):

```sh
# Launch GUI session with local Unix domain control socket enabled
cadence --empty --ctl

# Inspect compact state, run typed actions or zero-delimiter keys, and capture audio
cadence ctl state --compact
cadence ctl action '{"op":"set_tempo","bpm":128.0}' --compact
cadence ctl action '{"op":"set_play","playing":true}' --compact
cadence ctl keys ";" "/" "1" "Esc"
cadence ctl meters
cadence ctl listen --bars 1..5 --out /tmp/preview.wav
```

For an end-to-end JSONL project build and radial key-script tour, see [Signal Garden](../material-lab/README.md) and [Protocols Specification](../../docs/spec/protocols.md).
