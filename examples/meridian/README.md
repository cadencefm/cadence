# Meridian

A 16-bar song for the [Arrangement Space figure](../../docs/spec/arrangement-space-figure.html). One shared chord feeds a sustained pad and an arpeggio. A lead enters two beats before the Chorus. The written Score and the saved take make it possible to hear exactly what the performance adds.

## Listen and edit

Run from the repository root.

```sh
cargo run --release -- --project examples/meridian/project.json
```

- **Bar 5.** Select Arp and open Chord Cell in the Material Rack. Follow its uses to Pad. The two lanes share their musical input and play different instruments.
- **Bar 8, beat 3.** The incoming Chorus lead already uses F major. The tempo waits until bar 9 to change from 124 to 128 BPM.
- **Bars 11–13.** Open `takes/lead.take.jsonl` through File Hub. The lead jumps an octave, then releases at bar 14. [Keep these three bars](../../docs/guide/07-performing-and-takes.md#keep-the-live-lead-in-meridian) to hear the change on the Score and compare with Undo.
- **Bar 14.** An explicit visit Silence stops the hats. The kick fill still plays through the same 909 Kit.

## Reproduce the performance

The [performance script](perform.keys.jsonl) arms a take, launches Motif +12 and releases it. Replaying the script writes the example journal. Render the checked-in take directly to hear the diagram audio without rewriting the journal.

```sh
cargo run --release -- --project examples/meridian/project.json \
  --take examples/meridian/takes/lead.take.jsonl --take-tail-bars 0 \
  --sample-rate 48000 --render meridian.wav
```

For a fresh journal, run the following command from a clean checkout. Keep a copy of any manual edits first.

```sh
cargo run --release -- --silent --sample-roots-only \
  --project examples/meridian/project.json \
  --key-script examples/meridian/perform.keys.jsonl
```

The interactive figure follows the recording clock. Preserve the 4/4 meter, eight-bar sections and tempo change when regenerating its audio, or update the clock and cue points in the figure. The [recording](../../docs/spec/meridian.mp3) uses a 192 kbps stereo MP3 encoded from the 48 kHz WAV.

[License](LICENSE.md)
