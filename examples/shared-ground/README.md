# Shared Ground — Section `Δ` Inheritance, Conductor Overrides & Non-Linear Score

**32 unrolled bars · 122 BPM Verse / 126 BPM Chorus · D natural minor Verse / F major Chorus · ~1:02**

*Shared Ground* demonstrates how shared compositional cells, `Section` `Δ` inheritance, per-section conductor overrides (`bpm`, `scale`, `swing`, `HarmonyIn`, and `SectionDelta::Pin`), live `Variation` nodes, non-linear `ScoreEdge` transitions (`VoltaPass` + `LoopBack` with anacrusis pickup), and dedicated `SidechainTrig` routing work together cleanly on the Unified Musical Graph without duplicating pattern nodes.

[Project](project.json) · [Build script](build.jsonl) · [Unified Graph Spec](../../docs/spec/graph-model.md) · [Workspace & Interaction](../../docs/spec/workspace-and-interaction.md)

## Open, Rebuild & Render

```sh
# Open Shared Ground in Cadence
cargo run --release -- --project examples/shared-ground/project.json

# Rebuild examples/shared-ground/project.json reproducibly from build.jsonl
cargo run --release -- --empty --script examples/shared-ground/build.jsonl --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/shared-ground/project.json \
  --render shared-ground.wav --render-report shared-ground.report.json
```

## Capabilities Showcased

| Feature | How it is wired in the graph |
| --- | --- |
| **Shared named material & live variation** | `Progression` (D minor `Curve`), `Lift` (F major `Curve`), `ChordCell`, `Motif`, `Answer`, `ChorusHook` (a live `Variation` over `Motif`), `FilterContour`, `PanScatter`, `Bass Line`, `Kick Cell`, `Hat Pulse`, and `Clap Backbeat` live once in `ProjectGraph` and fan out across `Every`, `Arp`, `Swing`, `Degrade`, `Velocity`, `Transpose`, and `Lock` transforms. |
| **Conductor overrides & `Δ` inheritance** | `Verse` (bars 1–8 and 17–24) inherits the project's 122 BPM, D minor scale, `16%` swing, and `Progression`, with `Clap Backbeat` and `Arp` entering on bar 5 via `ActivationSpec.window`. `Chorus` (`[Δ Verse]`, bars 9–16) overrides `bpm: 126.0`, `scale: F4 Major`, `swing: 0.0` (straight feel), feeds `Lift` into `HarmonyIn`, anticipates `Chorus Lead` by half a bar (`pickup_steps: 8`), and pins `Arp` rate to `2×` while opening `Warm Pad` filter cutoff to `3.2 kHz`. `Chorus 2` (`[Δ Chorus]`, bars 25–32) raises `Arp Dynamics` to `0.78` and resolves bar 32 with `Arp Turnaround`. |
| **Local groove preservation** | `Kick Groove` applies an explicit `TransformOp::Swing { amount: 0.16 }` stage, keeping its swung 909 pocket even when `Chorus` switches the section feel to straight (`0.0`). |
| **Full modular synth & 909 rigs** | `TR-909 Split` routes `BD`, `CH` / `OH` (shared choke group `1`, plate resonators + 6-bit EPROM Lo-Fi), and 4-burst `CP` into `Drums`. `Sub Bass` (dual sine VCOs + driven LP), `Pulse Lead` (pulse/saw/sub + vibrato/PWM LFO + per-note `FilterContour` cutoff lock), `Warm Pad` (detuned saw/triangle + air noise + dual envelopes/LFO), and `Glass Arp` (triangle/+12st sine + filtered noise pluck + `PanScatter` stereo pan automation) sum into `Music`, `Echo` (ping-pong delay), and `Space` (hall reverb) into a `-1.0 dBFS` `Master` limiter. |
| **Selective `SidechainTrig` ducking** | `Kick Groove`, `Hat Shimmer`, and `Clap Backbeat` all trigger `TR-909 Split`, while `Kick Groove` alone connects to `Music` (`InPort::SidechainTrig`, depth `0.50`, release `150 ms`) so hats and claps never falsely pump the mix. |

Once open, press **`c`** (**Cue radial**) or **`g`** (**Go & Surfaces** / section jump) to inspect the `VoltaPass` / `LoopBack` arc on the **Score Ribbon**, **`h` / `j` / `k` / `l`** and **`f`** (**Flash Jump**) to walk wires in the **Compass Cluster**, **`o`** to open any **Leaf Drawer**, or **`;`** to perform live in the **Jam HUD**.

See [LICENSE.md](LICENSE.md).
