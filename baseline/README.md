# Baseline

What the reference editor at `191bc75b` does, recorded so a rebuilt editor can be compared with it. Working material for the restructuring; see `REFACTOR-LEDGER.md`.

- `replay.py <binary> <checkout> <session> <outdir>` replays a recorded session headless and writes a transcript: status line, revision, dirty flag, what is under the pointer and a hash of each screenshot, after every step. A session holds only user input (keys, pointer, where to look), so the same file drives the reference and the rebuild. Only `expand` knows the control protocol.
- `sessions/` holds the recorded sessions. `reference/` holds their transcripts from the reference editor.
- `audio.sh <checkout> <outdir>` renders the audio reference set and writes a hash manifest. `reference/audio-manifest.tsv` is the reference's: 405 files.
- `tools/golden_params.rs` writes `reference/params.tsv`: what every parameter does at the reference commit. It runs as a test inside a checkout of that commit; its header says how.
- `tools/params_now` answers each line of that table with the rebuilt crates: `cargo run --manifest-path baseline/tools/params_now/Cargo.toml --target-dir target/baseline -- baseline/reference/params.tsv > now.tsv`. With `--table` it writes `params-review.md`, one row per parameter as now specified.
- `params_diff.py <golden.tsv> <now.tsv>` compares the two. Every difference has to fall under a rule declared in the script; one that does not is printed and the script fails.
- `tools/golden_scores.rs` writes `reference/scores/`: what every committed project and take compiles to at the reference commit, one fact per line, gzipped. It runs as a test inside a checkout of that commit; its header says how.
- `inventory.py <checkout> <data dir> <out.md>` lists the closed sets for the ledger's behaviour inventory.

Hashes compare only on the same machine. Screenshots and renders are byte-identical run to run there.
