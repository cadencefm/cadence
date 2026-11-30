# Shared Ground

**32 bars · 122 BPM Verse / 126 BPM Chorus · D minor verse, F major chorus · ~1:02**

A flagship arrangement-space song in which shared harmony, reusable sections, context inheritance, inline transform chains, variations, and a multi-lane kit work together without manual rewiring or duplication. One progression (`Progression`) lives on the song and every melodic lane follows it. The `Chorus` switches key, harmony, tempo, and feel at once while pinning `Arp` to double-time and opening `Warm Pad`. `Pad` and `Arp` live on the Song sheet and cross straight through section boundaries, while `Kick` keeps its swung 909 pocket through the straight Chorus via a lane-level voice override and drives the sidechain duck on the `Music` bus alone.

[Project](project.json) · [Build script](build.jsonl) · [Arrangement Space Spec](../../docs/spec/arrangement-space.md) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [Quick Tour](../../docs/guide/01-quick-tour.md)

## What to look at

| In the song | Where to see it |
|---|---|
| **Shared named material vs unnamed inline nodes.** Fourteen named nodes (`Progression`, `Lift`, `Motif`, `Answer`, `ChorusHook`, `ChordCell`, `FilterContour`, `PanScatter`, plus playable launch material `Kick Groove`, `Hat Pulse`, `Hat Shimmer`, `Clap Backbeat`, `Bass Line`, `Arp Pan`) populate the Bank and Graph; five unnamed single-consumer transform stages (`Every`, two `Control`, `Velocity`, `Arp`) render inline inside their consumers. | Open Bank (`gb`) to see the curated shared material and launchable slots across all 7 lanes, or inspect any placement's `CHAIN` rows in the Detail deck (`Enter`). |
| **Conductor context & reusable sections.** `Verse` (bars 1–8, 17–24) inherits the Song's D minor key, `Progression`, 122 BPM, and 16% swing. `Chorus` (bars 9–16, 25–32) overrides `ConductorSlots` to F major, `Lift`, 126 BPM, and straight feel (`0%`), and pins `Section.values` (`ArpRate ×2`, `Warm Pad Cutoff 3.2 kHz`); the second Chorus instance additionally raises `Arp` dynamics (`78%`). | Each Chorus band in Arrange reads `F4 Major · follows Lift · 126 BPM · straight`, and every section block carries `§`. |
| **All three `ContextMode`s.** `Pad` and `Arp` live on the Song sheet in `Follow` mode, shifting key, harmony, feel, and pinned values automatically at section boundaries. `Chorus` `Lead` enters half a bar early (`start_step: -8`) in `Own` mode so its pickup already sings in F major and straight feel. `Arp`'s bar-24 transition sits on the Song sheet anchored with `Instance(Chorus 2)` to foreshadow the final Chorus one bar ahead. | Inspect placements on `Pad`, `Arp` (bars 5–16, bar 24, bars 25–32), and `Lead` (Chorus pickup) in Arrange (`ga`, `Enter`). |
| **`VoiceSlots` across lanes & placements.** `Kick` carries a local voice `feel: 16%` override so its 909 pocket stays swung through the straight Chorus; `Bass` (`-24 st`, `95%`), `Lead` (`+12 st`, `72%`), and `Arp` (`+12 st`, `66%`; `80%` on the bar-24 pickup) compose transpose and dynamics after their chains. | Select any lane header or placement in Arrange (`ga`) to inspect its `VoiceSlots`. |
| **`Velocity`, `Control`, `Variation`, & `Placement.exceptions`.** `Pad` wraps `ChordCell` in inline `Velocity (54%)`. `Lead` shapes per-note filter `Cutoff` via `Control` (`FilterContour`) and `Arp` scatters per-note `Pan` via `Control` (`PanScatter`). `ChorusHook` is a live `Variation` over `Motif` (edits to untouched steps of `Motif` propagate into both Choruses), and `Arp`'s final bar carries a one-off `Placement.exceptions` turnaround chord. | Open `ChorusHook` or `Arp` bar 32 in the Pattern deck (`gp`) and inspect `CHAIN` rows or local exceptions. |
| **Multi-lane Kit + lane-triggered Duck.** `Kick`, `Hats`, and `Clap` share one `TR-909 Kit` instrument on three lanes (`Hats` wraps an inline `Chance 85%` transform). `Kick Pump` sidechains the `Music` bus strictly from `source_lane: Kick` so hats and claps never falsely pump the mix. | Arrange brackets the three kit lanes (`f` toggles fold); **`gG`** then **`v`** shows the Composition Graph where three lanes converge on one kit and harmonies fan out. |

## Open, rebuild & render

```sh
# Open Shared Ground in Cadence
cargo run --release -- --project examples/shared-ground/project.json

# Rebuild project.json from the typed JSONL actions in build.jsonl
cargo run --release -- --empty --preset-dir presets \
  --script examples/shared-ground/build.jsonl \
  --output /tmp/shared-ground.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/shared-ground/project.json \
  --render shared-ground.wav --render-report shared-ground.report.json
```

## The build, step by step

[build.jsonl](build.jsonl) is a 108-line JSONL `--script` of typed `Action`s:

1. **Song context & shared material (`step-01`–`step-18`):** sets title, 122 BPM, D4 minor, `loop`, Song Harmony (`Progression`), and Song Feel (`16%`), then defines shared named nodes `Lift`, `Motif`, `Answer`, `ChorusHook` (`Variation` over `Motif`), `ChordCell`, `FilterContour`, and `PanScatter`.
2. **Shared 909 Kit & section voices (`step-19`–`step-36`):** `placed_lane` creates `Kick` (`tr-909-synth`, local voice `feel: 16%`), shares that kit across `Hats` (wrapped in inline `Chance 85%`) and `Clap`, adds `Bass` (`sub-bass`, `-24 st`) and `Lead` (`pulse-lead`, `+12 st`, `Every 4` + `Control("Cutoff")` chains + Jam launchables).
3. **Reusable sections & pickup (`step-37`–`step-47`):** defines `Verse` (bars 1–8) and `Chorus` (bars 9–16, F4 major, `Lift`, 126 BPM, straight `0%`), captures both sections, places `Verse 2` (bar 17) and `Chorus 2` (bar 25), and pulls `Chorus` `Lead` half a bar early (`-8` steps, `ContextMode::Own`).
4. **Song-sheet layers, pinned values & exception (`step-48`–`step-63`):** places `Pad` (`ChordCell |> Velocity 54%`, `Follow`) and `Arp` (`ChordCell |> Arp |> Control("Pan")`, `Follow` + bar-24 `ContextMode::Instance(Chorus 2)` pickup + final-bar `set_exception`) directly on the Song sheet, then pins `Section.values` (`ArpRate ×2`, `Warm Pad Cutoff`) on `Chorus` and `SectionInstance.values` (`Arp dynamics 78%`) on `Chorus 2`.
5. **Mixer, returns, lane duck & mastering (`step-64`–`step-94`):** routes `Bass`, `Lead`, `Pad`, and `Arp` into the `Music` group, adds `Echo` (Delay) and `Space` (Reverb) returns, attaches the `Kick`-lane-triggered `Kick Pump` sidechain duck on `Music`, trims channel levels, and inserts a Master `Limiter` (`-1.0 dBFS` ceiling).
6. **Playable names & Bank launchpad (`step-95`–`step-108`):** names the drum, bass, and arp nodes (`Kick Groove`, `Hat Pulse`, `Hat Shimmer`, `Clap Backbeat`, `Bass Line`, `Arp Pan`) and wires Bank launch slots across all 7 lanes (`10` launchables total).
