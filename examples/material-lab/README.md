# Signal Garden

**10 bars (8 musical bars + 2-bar tail) · 136 BPM · D natural minor · ~0:18**

A five-step motif plays against an independent 64-step harmony. The lead and bass share material. Two drum lanes, a placement-local ending, seeded per-note pan, delay and reverb returns, and kick-triggered ducking complete the song.

[Project](project.json) · [Build script](build.jsonl) · [User Guide](../../docs/guide/README.md) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [CLI & Scripting](../../docs/guide/08-cli-scripting-and-live-ctl.md)

The project holds twelve nodes — including a per-note `Control` pan transform (`MovingPan`), a linked fork (`MovingCopy`) that keeps its dependency links, unnamed inline drum `Notes` nodes, and a deliberately frozen 32-step snapshot (`EightBeats`). Four lanes and five placements schedule four native synths. `Lead` uses a three-voice stereo unison patch.

## Open, rebuild & render

```sh
# Open Signal Garden in Cadence
cargo run --release --locked -- --project examples/material-lab/project.json

# Rebuild project.json from scratch via typed JSONL actions in build.jsonl
cargo run --release --locked -- --empty --sample-roots-only --preset-dir presets \
  --script examples/material-lab/build.jsonl \
  --output /tmp/signal-garden.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release --locked -- --project examples/material-lab/project.json --sample-roots-only \
  --render signal-garden.wav --render-report signal-garden.report.json
```

[build.jsonl](build.jsonl) runs typed actions through Cadence’s controller to reproduce the checked-in [project.json](project.json) deterministically.

## What to try

- Edit the point at step 25 of `Harmony`. Listen to `Lead` and `Bass` change together while the placement-local ending at bar 8 stays as written.
- Inspect `MovingCopy` to see how a fork retains links to `Motif` and `Harmony`. Open `EightBeats` to compare the frozen result.
- Press `4` for Mixer. Drag the `Music` trim or press `=` for exact entry. Open Graph with `g e 2` and choose Signal with `v w`. Follow the kick-triggered `Breath` duck and the `Contour` gain modulation.

## Scripts & key sessions

The two construction sessions start empty. They use Phrase Bloom to write individual steps. In the first, `c 1 a r d r w` opens Bloom, selects sixteenth notes and writes scale degrees 1, 5, 3, 7 and 8. The sampler session uses `x` for rests.

```sh
target/release/cadence --empty --sample-roots-only --preset-dir presets \
  --key-script examples/material-lab/authoring.keys.jsonl --check --render /tmp/lead.wav
target/release/cadence --empty --sample-roots-only --sample-dir examples/demo/samples \
  --key-script examples/material-lab/sounds.keys.jsonl --check --render /tmp/sampler.wav
```

Replay the other three sessions on Signal Garden. Each leaves the song and its mute and solo flags unchanged.

```sh
for session in deck performance transport; do
  target/release/cadence --project examples/material-lab/project.json --sample-roots-only \
    --key-script "examples/material-lab/${session}.keys.jsonl" --check
done
```

| Session | What to watch for |
| --- | --- |
| [Authoring](authoring.keys.jsonl) | A motif follows a Degrees curve, then a Control stage reads a pan curve. The lead fader ends at −3 dB. |
| [Sounds](sounds.keys.jsonl) | Cancelling the Brass Pad audition keeps Reese Bass. Four notes trigger on steps 1, 2, 5 and 7 of an eight-step phrase. |
| [Deck](deck.keys.jsonl) | The pinned Lead rack stays in place while the selected source changes. |
| [Performance](performance.keys.jsonl) | `Enter` opens Event Provenance. `Down s` follows the selected source. `Esc` returns to the same row. The session deletes a placement and undoes the edit. |
| [Transport](transport.keys.jsonl) | Cue bar three, toggle the Output monitor twice, and return to song start. |

Original notes, patches, arrangement, and scripts are available under the repository's MIT license or CC0 1.0, at your choice. See [LICENSE.md](LICENSE.md).
