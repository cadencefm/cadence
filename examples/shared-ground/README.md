# Shared Ground

**32 bars · 122 BPM · D minor verse, F major chorus · ~1:03**

A short song in which almost nothing is wired by hand or written twice. One progression is set on the song and every lane follows it. Swing is set once. The kit is one instrument played by three lanes. The chorus changes key and brings a progression of its own, and every lane hears both without being told. The verse and the chorus are each defined once and placed twice.

[Project](project.json) · [Build script](build.jsonl) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [Quick Tour](../../docs/guide/01-quick-tour.md)

## What to look at

| In the song | Where to see it |
|---|---|
| **One harmony for every lane.** `Progression` is the song's harmony. Bass, pad and lead are each written once on the tonic and move with it. | The chrome line reads `follows Progression · swing 16%`. Open a part (`ga`, `Enter`, `Enter`) and it is listed under `FROM THE SONG`. |
| **Swing set once.** `:feel 16%` swings every lane. | **`gP`** → *Feel*. Nudge it with `,`/`.` while the song plays. |
| **A kit over three lanes.** `Kick`, `Hats` and `Clap` each have a lane on the same 909. Each can be muted, launched and edited alone. | Arrange joins the three lanes with a bracket. Their notes are fixed notes (`=C2`), so they stay on their pads when the key changes. |
| **Transforms added in place.** `Hats` plays through a `chance`, and `Lead` answers itself every fourth bar. | The Part deck's `CHAIN` rows: `d` adds a transform, `x` removes one, `,`/`.` move its setting. |
| **A chorus with its own key and harmony.** In the Chorus the song is in F major and follows `Lift`. No part was changed for it. | Each Chorus band in Arrange reads `F4 Major · follows Lift`, and the chrome key changes at bars 9 and 25. |
| **Sections that own their music.** Eight bars were written once for the Verse and eight for the Chorus. `capture` handed them to the sections and `place` put each section on the song again. The lanes hold nothing of their own. | Every block in Arrange carries the section sign `§`, and the Bank reads `Verse ×2` and `Chorus ×2`. To change both choruses: `:section Chorus detach 9`, edit bars 9–16, `:section Chorus capture 9`. |
| **The whole network.** | **`gG`** then **`v`** for the Composition Graph: the progression fans out to the parts that follow it, and three lanes meet at one kit. |

## Open, rebuild & render

```sh
# Open Shared Ground in Cadence
cargo run --release -- --project examples/shared-ground/project.json

# Rebuild project.json from the 30 commands in build.jsonl
cargo run --release -- --empty --preset-dir presets \
  --script examples/shared-ground/build.jsonl \
  --output /tmp/shared-ground.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release -- --project examples/shared-ground/project.json \
  --render shared-ground.wav --render-report shared-ground.report.json
```

## The build, line by line

```text
:title Shared Ground · :bpm 122 · :key D4 minor · :bars 16
:pattern degrees Progression 128 hold 0:0 32:-2 64:3 96:-1
:harmony Progression
:feel 16%

:part new Kick tr-909-synth C2 . . . C2 . . . C2 . . . C2 . . C2
:part new Hats "@Kick sound" . . F#2 . . . F#2 . . . F#2 . . . F#2 A#2
:part new Clap "@Kick sound" . . . . G2 . . . . . . . G2 . . .

:part new Bass sub-bass 0 . . 0 . . 0 . 0 . . 0 . 4 . .
:part new Pad warm-pad 0,2,4 . . . . . . . 0,2,4 . . . . . 0,2,4 .
:part new Lead pulse-lead 0 . 2 4 . 2 . 7 . 4 . 2 0 . . .

:wrap Hats chance 85%
:pattern notes Answer 7 . 6 4 . 2 . 0 . 2 . 4 7 . . .
:wrap Lead every 4 Answer

:section Verse 1 8
:section Chorus 9 8
:section Chorus key F4 major
:pattern degrees Lift 128 hold 0:0 32:3 64:4 96:0
:section Chorus harmony Lift

:section Verse capture
:section Chorus capture
:section Verse place 17
:section Chorus place 25
```

The remaining lines set the bass an octave down, the lead an octave up, two part levels, and a limiter on the master.
