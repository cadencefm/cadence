# Fivefold Live — Live Section Cueing, Jam HUD & Crash-Safe Take Journal

**60-bar arrangement (62-bar recorded take) · 136 BPM · D natural minor · ~1:49**

*Fivefold Current* performed live over its own Unified Musical Graph arrangement. The score holds the opening `Seed` section on Vamp (**`t` `v`**), cues each of the nine sections on bar boundaries (**`c`** **Cue radial** / `Action::CueSection`), unmutes and releases `Live Clap Build Eighths`, `Live Clap Build Sixteenths`, and `Live Two-bar Lift` over `Weight` (`Action::SetNodeMute`), lifts the shared 64-step `Harmonic Current` curve mid-set (`Action::SetCurvePoint`) and undoes it (`Action::Undo` / **`u`**), rides `M1 Acid Bite` and `M2 Air Bloom` (`Action::LiveValue`), and captures the performance into a crash-safe `.take.jsonl` journal ([takes/set.take.jsonl](takes/set.take.jsonl)).

[Project](project.json) · [Recorded take](takes/set.take.jsonl) · [Setup script](setup.keys.jsonl) · [Performance script](perform.keys.jsonl) · [Compose script](compose.py)

## Play, Perform & Render

```sh
# Open Fivefold Live in Cadence
cargo run --release -- --project examples/fivefold-live/project.json

# Regenerate setup.keys.jsonl and perform.keys.jsonl deterministically
python3 examples/fivefold-live/compose.py --write-only

# Render the recorded 62-bar take to 48 kHz stereo WAV
cargo run --release -- --sample-dir examples/fivefold-live \
  --replay-take examples/fivefold-live/takes/set.take.jsonl \
  --render fivefold-live-take.wav --render-report fivefold-live-take.report.json

# Or render the base 60-bar arrangement directly
cargo run --release -- --project examples/fivefold-live/project.json \
  --render fivefold-live-song.wav --render-report fivefold-live-song.report.json
```

## Voices, Buses & Signal Flow

Eight voices route through three group buses (`Drums`, `Music`, `Low Current`) and three parallel returns (`Dotted Echo`, `Long Echo`, `Prism Space`) into `Master` (`Master Glue` -> `Master Tape` -> `Master Limiter`):

- **`Music`**: `Five-step Cell` (`AcidLowPass` + `Acid Bite` + `Cell Sculpt EQ`), `Refracted Air` (4-voice unison saws + `Air Chorus` + `Air Shimmer EQ`), and `Current Lift` (filtered noise riser), feeding `Dotted Echo` (`3/16`), `Long Echo` (`5/16`), and `Prism Space` (`Reverb` + `Space Clean EQ`).
- **`Low Current`**: `Harmonic Weight` (dual saw + sub bass + `Bass Tape` + `Bass Pocket EQ`).
- **`Drums`**: `Pulse Source` (55 Hz sine/triangle/sub kick + `Kick Weight EQ` + `Kick Punch`), `Closed Spark` (`+12%` R), `Open Spark` (`-12%` L), and `Handclap` (`samples/clap.wav` + `Clap Snap EQ` + automated `Handclap Echo Throw` send to `Dotted Echo`), glued by `Drum Glue`.
- **Sidechain & Contour**: `Four on the Floor` ducks `Music`, `Low Current`, `Dotted Echo`, `Long Echo`, and `Prism Space` in lockstep, while `Section Energy` and four per-voice `Tone` curves shape bus gains and filter cutoffs across all 60 bars.

## Nine Sections Over 60 Bars

| # | Section | Bars | Musical Arc |
| --- | --- | --- | --- |
| **1** | **Seed** | 1–4 | 5-step polymetric `Five-step Cell` alone |
| **2** | **Pulse** | 5–8 | 55 Hz `Pulse Source` kick enters + `SidechainTrig` pumping across music and returns |
| **3** | **Weight** | 9–16 | `Tonic Offbeats` bass locks into `Low Current` + live-launchable clap builds & `Live Two-bar Lift` riser |
| **4** | **Prism** | 17–24 | `Cell Air`, `Closed Spark`, `Open Spark`, and `Clap Backbeat` enter; kick drops on final beat before `Unfold` |
| **5** | **Unfold** | 25–32 | Breakdown exposing the 64-step `Harmonic Current` across `Cell + Current` and `Current Air`, with authored builds & `Two-bar Lift` on bars 31–32 |
| **6** | **Current** | 33–40 | Full groove returns with 16th-note `Current Rolling` bass under `Harmonic Current` |
| **7** | **Crest** | 41–48 | Full-energy climax with `Two-bar Lift` riser into `Landing` |
| **8** | **Landing** | 49–56 | Withdraws stage by stage (`Current Air` and `Current Rolling` out at bar 52, `Current Offbeats` and drums out at bar 54) into a sustained tonic resolution |
| **9** | **Afterglow** | 57–60 | Clean 4-bar decay tail of `Dotted Echo`, `Long Echo`, and `Prism Space` |

## Four Performance Macros (`M1`–`M4`)

| Macro | Rest | Targets |
| --- | --- | --- |
| **`M1 Acid Bite`** | `35%` | `Cell Acid Filter` resonance, filter envelope `WireParam` depth, and `Acid Bite` drive / mix / tone |
| **`M2 Air Bloom`** | `35%` | `Air Chorus` depth & mix, `Music -> Prism Space` `WireParam` send, `Prism Reverb` size, and `Air Shimmer EQ` high shelf |
| **`M3 Dub Echo`** | `35%` | `Music -> Dotted Echo` & `Music -> Long Echo` `WireParam` sends and delay feedback levels |
| **`M4 Club Glue`** | `40%` | `Master Glue` threshold & mix, `Drum Glue` threshold, and `Master Tape` drive & mix |

Once open, press **`t` `f`** to follow the playhead, **`t` `v`** to toggle Vamp hold on the active section, **`c`** (**Cue radial**) to jump between sections on bar boundaries, **`;`** (**Jam HUD**) to play live notes, and **`m`** to mute/unmute build layers directly on the focused node.

See [LICENSE.md](LICENSE.md).
