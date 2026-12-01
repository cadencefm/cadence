# Shared Ground — Section `Δ` Inheritance, Conductor Overrides & Non-Linear Score

**32 unrolled bars · 122 BPM Verse / 126 BPM Chorus · D natural minor Verse / F major Chorus · ~1:02**

*Shared Ground* demonstrates how shared compositional cells, `Section` `Δ` inheritance, per-section conductor overrides (`bpm`, `scale`, `swing`, `HarmonyIn`, and `SectionDelta::Pin`), non-linear `ScoreEdge` transitions (`VoltaPass` + `LoopBack` with pickup anacrusis), and dedicated `SidechainTrig` routing work together cleanly on the Unified Musical Graph without duplicating pattern nodes.

[Project](project.json) · [Build script](build.jsonl) · [Unified Graph Spec](../../docs/spec/graph-model.md) · [Workspace & Interaction](../../docs/spec/workspace-and-interaction.md)

## Open, Rebuild & Render

```sh
# Open Shared Ground in Cadence
cargo run --release -- --project examples/shared-ground/project.json

# Rebuild project.json from scratch via typed JSONL actions in build.jsonl
cargo run --release -- --empty --script examples/shared-ground/build.jsonl \
  --output /tmp/shared-ground.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/shared-ground/project.json \
  --render shared-ground.wav --render-report shared-ground.report.json
```

## Capabilities Showcased

| Feature | How it is wired in the graph |
| --- | --- |
| **Shared named material** | `Progression` (D minor `Curve`), `Lift` (F major `Curve`), `ChordCell`, `Motif`, `ChorusHook`, `Bass Cell`, `Kick Groove`, `Hat Shimmer`, and `Clap Backbeat` live once in `ProjectGraph` and fan out across `Follow`, `Arp`, `Swing`, and `Degrade` transforms. |
| **Conductor overrides & `Δ` inheritance** | `Verse` (bars 1–8 and 17–24) inherits the project's 122 BPM, D minor scale, `16%` swing, and `Progression`. `Chorus` (`[Δ Verse]`, bars 9–16) overrides `bpm: 126.0`, `scale: F4 Major`, `swing: 0.0` (straight feel), swaps `Verse Lead` → `ChorusHook`, feeds `Lift` into `HarmonyIn`, and pins `Arp` rate to `2×` while opening `Warm Pad` filter cutoff. `Chorus 2` (`[Δ Chorus]`, bars 25–32) enters with a 2-step pickup (`VoltaPass { pass: 2, pickup_steps: 2 }`) and opens `Glass Arp` brightness further. |
| **Local groove preservation** | `Kick Groove` applies an explicit `TransformOp::Swing { amount: 0.16 }` stage, keeping its swung 909 pocket even when `Chorus` switches the section feel to straight (`0.0`). |
| **Selective `SidechainTrig` ducking** | `Kick Groove`, `Hat Shimmer`, and `Clap Backbeat` all trigger the shared `TR-909 Kit` (`GroupScope::Kit` with hi-hat choke group `1`), while `Kick Groove` alone connects to `Music` (`InPort::SidechainTrig`) so hats and claps never falsely pump the mix. |

Once open, press **`c`** (**Cue radial**) or **`g`** (**Go & Surfaces** / section jump) to inspect the `VoltaPass` / `LoopBack` arc on the **Score Ribbon**, **`h` / `j` / `k` / `l`** and **`f`** (**Flash Jump**) to walk wires in the **Compass Cluster**, **`o`** to open any **Leaf Drawer**, or **`;`** to perform live in the **Jam HUD**.

See [LICENSE.md](LICENSE.md).
