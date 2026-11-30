# Shared Ground

**32 bars · 122 BPM · D minor verse, F major chorus · ~1:03**

A short song in which almost nothing is wired by hand or written twice. One progression is set on the song and every lane follows it. Swing is set once. The kit is one instrument played by three lanes. The chorus changes key and brings a progression of its own, and every lane hears both without being told. The verse and the chorus are each defined once and placed twice.

[Project](project.json) · [Build script](build.jsonl) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [Quick Tour](../../docs/guide/01-quick-tour.md)

## What to look at

| In the song | Where to see it |
|---|---|
| **One harmony for every lane.** `Progression` is the song's harmony. Bass, pad and lead are each written once on the tonic and move with it. | The chrome line reads `follows Progression · swing 16%`. Open a part (`ga`, `Enter`, `Enter`) and it is listed under `FROM THE SONG`. |
| **Swing set once.** Song Feel (`16%`) swings every lane. | **`gP`** → *Feel*. Nudge it with `,`/`.` while the song plays. |
| **A kit over three lanes.** `Kick`, `Hats` and `Clap` each have a lane on the same 909. Each can be muted, launched and edited alone. | Arrange joins the three lanes with a bracket. Their notes are fixed notes (`=C2`), so they stay on their pads when the key changes. |
| **Transforms added in place.** `Hats` plays through a `chance`, and `Lead` answers itself every fourth bar. | The Part deck's `CHAIN` rows: `d` adds a transform, `x` removes one, `,`/`.` move its setting. |
| **A chorus with its own key and harmony.** In the Chorus the song is in F major and follows `Lift`. No part was changed for it. | Each Chorus band in Arrange reads `F4 Major · follows Lift`, and the chrome key changes at bars 9 and 25. |
| **Sections that own their music.** Eight bars were written once for the Verse and eight for the Chorus. `capture_section` handed them to the sections and `place_section` put each section on the song again. The lanes hold nothing of their own. | Every block in Arrange carries the section sign `§`, and the Bank reads `Verse ×2` and `Chorus ×2`. To reshape both choruses, move the Arrange cursor to bar 9, open the Action Palette (`:`) → *Detach Section: Chorus*, edit bars 9–16, then *Capture Into Section: Chorus*. |
| **The whole network.** | **`gG`** then **`v`** for the Composition Graph: the progression fans out to the parts that follow it, and three lanes meet at one kit. |

## Open, rebuild & render

```sh
# Open Shared Ground in Cadence
cargo run --release -- --project examples/shared-ground/project.json

# Rebuild project.json from the 30 typed actions in build.jsonl
cargo run --release -- --empty --preset-dir presets \
  --script examples/shared-ground/build.jsonl \
  --output /tmp/shared-ground.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/shared-ground/project.json \
  --render shared-ground.wav --render-report shared-ground.report.json
```

## The build, step by step

[build.jsonl](build.jsonl) is a 30-line JSONL `--script` of typed `Action`s:

1. **Song context (`step-01`–`step-07`):** `set_title` (*Shared Ground*), `set_tempo` (`122`), `set_key` (`D4 minor`), `set_bars` (`16`), `create_pattern` (`Progression`, 128-step degree curve), `set_song_harmony`, and `set_song_feel` (`0.16`).
2. **Shared kit & pitched parts (`step-08`–`step-17`):** `placed_part` creates `Kick` (`tr-909-synth`), then shares that same instrument (`{"instrument": 4}`) across `Hats` and `Clap`; `Bass` (`sub-bass`, `-24 st`), `Pad` (`warm-pad`, `55%` velocity), and `Lead` (`pulse-lead`, `+12 st`, `70%` velocity) each get their own instruments and `update_part` settings.
3. **In-place transforms (`step-18`–`step-20`):** `wrap` inserts `chance` (`85%`) on `Hats`, `create_pattern` defines `Answer`, and `wrap` inserts `every` (`4`, `Answer`) on `Lead`.
4. **Sections & form (`step-21`–`step-29`):** `create_section` defines `Verse` (bars 1–8) and `Chorus` (bars 9–16); `set_section_key` (`F4 major`), `create_pattern` (`Lift`), and `set_section_harmony` configure the Chorus; `capture_section` captures bars 1–8 and 9–16 into their sections; `place_section` places the second `Verse` at bar 17 and `Chorus` at bar 25.
5. **Master (`step-30`):** `add_effect` puts a native `limiter` on the Master bus.
