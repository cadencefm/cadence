# Baseline

What the reference editor at `191bc75b` does, recorded so a rebuilt editor can be compared with it. Untracked working material for the restructuring; see `REFACTOR-LEDGER.md`.

- `replay.py <binary> <checkout> <session> <outdir>` replays a recorded session headless and writes a transcript: status line, revision, dirty flag, what is under the pointer and a hash of each screenshot, after every step. A session holds only user input (keys, pointer, where to look), so the same file drives the reference and the rebuild. Only `expand` knows the control protocol.
- `sessions/` holds the recorded sessions. `reference/` holds their transcripts from the reference editor.
- `audio.sh <checkout> <outdir>` renders the audio reference set and writes a hash manifest. `reference/audio-manifest.tsv` is the reference's: 405 files.
- `inventory.py <checkout> <data dir> <out.md>` lists the closed sets for the ledger's behaviour inventory.

Hashes compare only on the same machine. Screenshots and renders are byte-identical run to run there.
