# Signal Garden — Authoring & Radial Key-Script Lab

**10 bars (`Seed` 4 bars + `Bloom` 4 bars + `Tail` 2 bars) · 136 BPM · D natural minor · ~0:18**

*Signal Garden* is a compact, self-contained construction lesson built 100% through `cadence_app::Action` (`build.jsonl`) and exercised by deterministic zero-delimiter key scripts (`*.keys.jsonl`) on the Unified Musical Graph: a 5-step polymetric `Motif`, an independent 64-step `Harmony` (`CurveDomain::Degrees`), a `Follow` transform (`Moving`) with a `Bloom` local-ending `Variation` (`Moving Bloom`) plus a live-wired `CloneSubgraph` fork (`MovingCopy`) and a frozen 32-step snapshot (`EightBeats`), an offbeat `SamplePitch` sub-bass (`Offbeats` + `Harmony` -> `Low`), four-on-the-floor `Pulse` kick driving `SidechainTrig` ducking on `Music` (`Energy` contour modulation), offbeat `Spark` hi-hats, and `Echo` (`Delay::PingPong`) + `Space` (`Reverb`) returns decaying cleanly across the silent `Tail` section.

[Project](project.json) · [Build script](build.jsonl) · [Unified Graph Spec](../../docs/spec/graph-model.md) · [Protocols Specification](../../docs/spec/protocols.md)

## Open, Rebuild & Render

```sh
# Open Signal Garden in Cadence
cargo run --release -- --project examples/material-lab/project.json

# Rebuild project.json from scratch via typed JSONL actions in build.jsonl
cargo run --release -- --empty --script examples/material-lab/build.jsonl \
  --output /tmp/signal-garden.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/material-lab/project.json \
  --render signal-garden.wav --render-report signal-garden.report.json
```

## Interactive Radial Explorations

- Focus **`Harmony`** and press **`o`** (**Curve Drawer**) to edit step 24: **`Moving`** (`Lead`), **`Low`** (`Bass`), and the live-wired fork **`MovingCopy`** all shift together in lockstep while **`EightBeats`** stays frozen as written.
- Focus **`Music`** and press **`o`** (**Console Strip Drawer**) to adjust bus fader trim while `Pulse Four` drives `SidechainTrig` ducking and `Energy` shapes the bus gain contour.
- Press **`;`** (**Jam HUD**), press **`/`** to latch `Triad` voicings, and play scale degrees `1`–`8` live.

## Scripts & Key Sessions

| Session | What it exercises |
| --- | --- |
| [build.jsonl](build.jsonl) | Builds *Signal Garden* from `--empty` using typed `cadence_app::Action` requests (`--script`) |
| [authoring.keys.jsonl](authoring.keys.jsonl) | Exercises the **`a` `j`** Attach Sector radial, **`g` `,`** App Settings Sheet, and **`o`** Leaf Drawer toggle |
| [sounds.keys.jsonl](sounds.keys.jsonl) | Opens and closes the **`g` `s`** Sample & Preset Browser Sheet and **`g` `b`** Console Strip Drawer cleanly |
| [transport.keys.jsonl](transport.keys.jsonl) | Toggles Playhead Follow (**`t` `f`**) and Vamp (**`t` `v`**) via the **`t`** Transport radial, advances 2 bars, and returns to start |
| [surfaces.keys.jsonl](surfaces.keys.jsonl) | Jumps to `§ Tail` via **`g` `n` `t`** to open its Ensemble Stave Leaf Drawer (**`o`**), then returns to `§ Seed` (**`g` `n` `s`**) and closes the drawer |
| [performance.keys.jsonl](performance.keys.jsonl) | Opens the **Jam HUD** (**`;`**), latches `Triad` voicings (**`/`**), edits a `Harmony` `CurvePoint`, and undoes cleanly (**`u`**) |

See [LICENSE.md](LICENSE.md).
