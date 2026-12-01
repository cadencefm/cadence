# Fivefold Live — Live Section Cueing, Jam HUD & Crash-Safe Take Journal

**60-bar arrangement (62-bar recorded take) · 136 BPM · D natural minor · ~1:49**

*Fivefold Current* performed live over its own Unified Musical Graph arrangement. The score holds the opening `Seed` section on Vamp (**`t` `v`**), cues each of the nine sections on bar boundaries (**`c`** **Cue radial** / `Action::CueSection`), unmutes and releases `Clap Build Eighths`, `Clap Build Sixteenths`, and `Two-bar Lift` over the groove (`Action::SetNodeMute`), lifts the shared 64-step `Harmonic Current` curve mid-set (`Action::SetCurvePoint`) and undoes it (`Action::Undo` / **`u`**), rides `M1 Acid Bite` (`Action::LiveValue`), and captures the performance into a crash-safe `.take.jsonl` journal ([takes/set.take.jsonl](takes/set.take.jsonl)).

[Project](project.json) · [Recorded take](takes/set.take.jsonl) · [Setup script](setup.keys.jsonl) · [Performance script](perform.keys.jsonl) · [Compose script](compose.py)

## Play, Perform & Render

```sh
# Open Fivefold Live in Cadence
cargo run --release -- --project examples/fivefold-live/project.json

# Regenerate setup.keys.jsonl and perform.keys.jsonl deterministically
python3 examples/fivefold-live/compose.py --write-only

# Render the recorded 62-bar take to 48 kHz stereo WAV
cargo run --release -- --project examples/fivefold-live/project.json \
  --take examples/fivefold-live/takes/set.take.jsonl \
  --render fivefold-live-take.wav --render-report fivefold-live-take.report.json

# Or render the base 60-bar arrangement directly
cargo run --release -- --project examples/fivefold-live/project.json \
  --render fivefold-live-song.wav --render-report fivefold-live-song.report.json
```

## Nine Sections Over 60 Bars

| # | Section | Bars | Musical Arc |
| --- | --- | --- | --- |
| **1** | **Seed** | 1–4 | 5-step polymetric `Five-step Cell` (`AcidLowPass` + `HardClip`) alone |
| **2** | **Pulse** `[Δ Seed]` | 5–8 | 55 Hz `Pulse Source` kick enters + `SidechainTrig` pumping on `Music` |
| **3** | **Weight** `[Δ Pulse]` | 9–16 | `Tonic Offbeat` bass locks in + live-launchable clap builds & `Two-bar Lift` riser |
| **4** | **Prism** | 17–24 | `Harmonic Current` opens across `Cell + Current`, `Refracted Air`, `Spark Eighths`, and `Clap Backbeat` (`samples/clap.wav`) |
| **5** | **Unfold** | 25–32 | Breakdown exposing the 64-step `Harmonic Current` across acid lead and chorused `Refracted Air` |
| **6** | **Current** `[Δ Prism]` | 33–40 | Swaps `Tonic Offbeat` → 16th-note `Current Roll` bass under the shared harmony |
| **7** | **Crest** `[Δ Current]` | 41–48 | Full-energy climax with `M1 Acid Bite`, `M2 Air Bloom`, and `M3 Dub Echo` throws |
| **8** | **Landing** | 49–56 | Withdraws cleanly to `Cell + Current`, `Four on the Floor`, and `Tonic Offbeat` |
| **9** | **Afterglow** | 57–60 | Dotted `3/16` & `5/16` ping-pong delays and `Prism Space` reverb tails |

## Four Performance Macros (`M1`–`M4`)

| Macro | Rest | Targets |
| --- | --- | --- |
| **`M1 Acid Bite`** | `35%` | `Cell Acid Ladder` cutoff, resonance, bite envelope `WireParam` depth, and `Acid Bite Drive` |
| **`M2 Air Bloom`** | `35%` | `Air Chorus` mix, `Prism Space` `WireParam` send level, and `Prism FDN` room size |
| **`M3 Dub Echo`** | `35%` | `Dotted Echo` (`3/16`) & `Long Echo` (`5/16`) `WireParam` sends and feedback levels |
| **`M4 Club Glue`** | `40%` | `Master Glue` & `Drum Glue` parallel compression mix + `Master Tape` saturation |

Once open, press **`t` `f`** to follow the playhead, **`t` `v`** to toggle Vamp hold on the active section, **`c`** (**Cue radial**) to jump between sections on bar boundaries, **`;`** (**Jam HUD**) to play live notes, and **`m`** to mute/unmute build layers directly on the focused node.

See [LICENSE.md](LICENSE.md).
