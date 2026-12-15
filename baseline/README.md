# Baseline

What the released editor at `191bc75b` does, recorded so the rebuilt one can be compared with it. Working material for the rebuild; see [`REFACTOR.md`](../REFACTOR.md). Everything here is deleted when the rebuild is done.

## What to work from

- `closing-pass.md`: what is known to be improvable in the ten built crates, by crate.
- `reference/inventory.md`: the closed sets of the released editor, member by member: commands, lenses, overlays, modules, effects, transforms, edits, protocol requests, flags.

## What to compare against

Each of these was produced by the released editor. The script or tool that produced it runs against a checkout of `191bc75b`, not against this tree.

- `reference/audio-manifest.tsv`: hashes of 405 rendered files, written by `audio.sh <checkout> <outdir>`: every example in full, two stem exports, each factory kit twice, both example takes and the listening-review passages. Renders are byte-identical run to run on one machine. A rebuilt render is compared by ear first; a hash that matches is a bonus.
- `reference/*.transcript.jsonl`: what the editor showed after each step of the recorded sessions in `sessions/`, written by `replay.py <binary> <checkout> <session> <outdir>`. A session holds only user input, so the same file can drive the rebuilt editor once it has a control protocol; only `expand` in the script knows the protocol.

- The renders themselves are not kept here. `tools/render_now` renders the nine example projects with the built crates, reading them with the reader of the released file format that `tools/scores_now` holds (it goes when the committed songs are written in the format `formats` reads), and with `--stems` each rack of one alone. With `--against <directory>` it compares each with the released editor's render of the same thing: how far apart in time the two are, how much is left when one is taken from the other, and how the loudness of one follows the other's over windows of fifty milliseconds; `--profile` says it second by second. The released editor's renders are made as `audio.sh` makes them, from a checkout of `191bc75b`. [`REFACTOR.md`](../REFACTOR.md) says where a render differs from its reference on purpose; loudness follows to within a fraction of a decibel throughout, and what is left over is the phase of oscillators that run free.

`render_now` builds with `cargo run --manifest-path baseline/tools/render_now/Cargo.toml --target-dir target/baseline -- ...`; its header gives its arguments.

- `tools/scene_svg` draws what the scene paints, before anything renders it: the Score lens of the testkit's song of four bars, composed at each interface scale given, dark and light, written as SVG layer by layer with its clips, hatches and the editor's own font. `cargo run --manifest-path baseline/tools/scene_svg/Cargo.toml --target-dir target/baseline -- <directory> [<width> <height>] [<scale>...]`.

Hashes compare only on the same machine.
