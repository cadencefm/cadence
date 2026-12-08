# Signal Garden

**10 bars (8 musical bars + 2-bar tail) · 136 BPM · D natural minor · ~0:18**

A compact, original construction lesson built through Cadence's typed action model and modeless bimanual studio workflows: a five-step motif, independent 64-step harmony, shared lead and bass transforms, two drum lanes, a placement-local ending, seeded per-note pan control, native Delay and Reverb returns, and kick-triggered sidechain ducking.

[Project](project.json) · [Build script](build.jsonl) · [User Guide](../../docs/guide/README.md) · [Patterns & Algebra](../../docs/guide/02-patterns-and-algebra.md) · [CLI & Scripting](../../docs/guide/08-cli-scripting-and-live-ctl.md)

The project holds twelve nodes — including a per-note `Control` pan transform (`MovingPan`), a linked fork (`MovingCopy`) that keeps its dependency links, unnamed inline drum `Notes` nodes, and a deliberately frozen 32-step snapshot (`EightBeats`). Four lanes and five placements schedule four native Synth instruments; `Lead` uses a warm three-voice stereo unison patch.

## Open, rebuild & render

```sh
# Open Signal Garden in Cadence
cargo run --release --locked -- --project examples/material-lab/project.json

# Rebuild project.json from scratch via typed JSONL actions in build.jsonl
cargo run --release --locked -- --empty --sample-roots-only \
  --script examples/material-lab/build.jsonl \
  --output /tmp/signal-garden.json --check

# Render to 48 kHz stereo WAV with measurements
cargo run --release --locked -- --project examples/material-lab/project.json --sample-roots-only \
  --render signal-garden.wav --render-report signal-garden.report.json
```

[build.jsonl](build.jsonl) is the authoritative authoring source: every typed `Action` runs through Cadence's controller and reproduces the checked-in [project.json](project.json) deterministically.

## What to try

- Open `Harmony` and edit its point at step 25: `Lead` and `Bass` update together while the placement-local ending at bar 8 stays as written.
- Open `MovingCopy` and inspect its sources: a fork keeps its retained links to `Motif` and `Harmony`.
- Open `EightBeats`: freeze captured literal material independent of future edits.
- Open the Mixer (`gw`): drag `Music` trim directly (or press `=` for exact value entry) or open Signal Graph (`g → s`) while the kick-triggered `Breath` duck envelope and `Contour` gain modulation stay active.

## Scripts & key sessions

Run [build.jsonl](build.jsonl) with `--empty --script FILE`, and each interactive key session with `--key-script FILE` (add `--project examples/material-lab/project.json` unless it starts `--empty`):

| Session | What it does |
| --- | --- |
| [build.jsonl](build.jsonl) | Builds Signal Garden from `--empty` with typed JSONL `Action`s (`--script`) |
| [authoring.keys.jsonl](authoring.keys.jsonl) | Builds a small score through node dialogs, typed source pickers, exact point entry, placement forms, `Control` wrapping, Signal Graph routing, and exact mixer shaping (starts `--empty`) |
| [sounds.keys.jsonl](sounds.keys.jsonl) | Creates a Sampler from bundled assets, auditions and cancels a replacement, creates a lane and placement, and follows playback (starts `--empty --sample-roots-only --sample-dir examples/demo/samples`) |
| [transport.keys.jsonl](transport.keys.jsonl) | Exercises cueing, dry/final scopes, monitor visibility, and stop-to-start without editing |
| [deck.keys.jsonl](deck.keys.jsonl) | Pins `Lead` beside source material and exercises cursor rewind and arrangement focus |
| [performance.keys.jsonl](performance.keys.jsonl) | Opens the evaluated overview and piano roll, follows a source through provenance, edits and undoes the local ending |

Original notes, patches, arrangement, and scripts are available under the repository's MIT license or CC0 1.0, at your choice; see [LICENSE.md](LICENSE.md).
