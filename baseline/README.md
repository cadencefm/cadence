# Baseline

What the released editor at `191bc75b` does, recorded so the rebuilt one can be compared with it. Working material for the rebuild; see [`REFACTOR.md`](../REFACTOR.md). Everything here is deleted when the rebuild is done.

## What to work from

- `closing-pass.md`: what is known to be improvable in the ten built crates, by crate.
- `reference/inventory.md`: the closed sets of the released editor, member by member: commands, lenses, overlays, modules, effects, transforms, edits, protocol requests, flags.

## What to compare against

Each of these was produced by the released editor. The script or tool that produced it runs against a checkout of `191bc75b`, not against this tree.

- `reference/audio-manifest.tsv`: hashes of 405 rendered files, written by `audio.sh <checkout> <outdir>`: every example in full, two stem exports, each factory kit twice, both example takes and the listening-review passages. Renders are byte-identical run to run on one machine. A rebuilt render is compared by ear first; a hash that matches is a bonus.
- `reference/*.transcript.jsonl`: what the editor showed after each step of the recorded sessions in `sessions/`, written by `replay.py <binary> <checkout> <session> <outdir>`. A session holds only user input, so the same file can drive the rebuilt editor once it has a control protocol; only `expand` in the script knows the protocol.
- `reference/params.tsv`, written by `tools/golden_params.rs`: what every parameter does. `tools/params_now` answers each line with the built crates, and `params_diff.py` compares the two under rules declared in the script. `params-review.md` is the same table laid out for reading.
- `reference/scores/`, written by `tools/golden_scores.rs`: what every committed project and take compiles to. `tools/scores_now` compiles the same files with the built crates and `scores_diff.py` compares. `scores_now` carries its own reader for the released file format; that reader is comparison tooling and goes when `formats` is built.
- `reference/samples.tsv`, written by `tools/golden_samples.rs`: what every committed audio file and every made-up sample decodes to. `tools/samples_now` and `samples_diff.py` compare.

- The renders themselves are not kept here. `tools/render_now` renders the nine example projects with the built crates, reading them with the reader `scores_now` has, and with `--stems` each rack of one alone. With `--against <directory>` it compares each with the released editor's render of the same thing: how far apart in time the two are, how much is left when one is taken from the other, and how the loudness of one follows the other's over windows of fifty milliseconds; `--profile` says it second by second. The released editor's renders are made as `audio.sh` makes them, from a checkout of `191bc75b`. [`REFACTOR.md`](../REFACTOR.md) says where a render differs from its reference on purpose; loudness follows to within a fraction of a decibel throughout, and what is left over is the phase of oscillators that run free.

The `*_now` tools build with `cargo run --manifest-path baseline/tools/<tool>/Cargo.toml --target-dir target/baseline -- ...`; each tool's header gives its arguments.

Hashes compare only on the same machine.
